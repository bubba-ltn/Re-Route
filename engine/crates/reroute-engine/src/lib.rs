//! Live engine: owns WASAPI streams, a high-resolution mixer clock, and the core mixer.
//!
//! Source/sink indices are the UI's node ids. Streams are opened lazily when the first
//! cable touches a device and closed when the last one is removed.

mod ring;

use reroute_core::{soft_clip, Mixer, MixerHandle, SinkId, SourceId, CHANNELS};
pub use reroute_core::{Command, Effect, Meters};
use reroute_wasapi::{find_pid_by_exe, spawn_capture, spawn_render, spawn_ticker, CaptureTarget, StreamHandle};
pub use ring::RingStats;
use ring::{push_slice, AdaptiveReader};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use rtrb::{Producer, RingBuffer};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

pub enum SourceSpec {
    /// A capture device, or (with `loopback`) the mix of an output device.
    Device { device_id: String, loopback: bool },
    /// One app's audio (process loopback). `exe` is the identity; `pid` is a hint that is
    /// re-resolved from `exe` each time the stream opens, so restarting the app keeps working.
    App { exe: String, pid: u32 },
}
pub struct SinkSpec { pub device_id: String }

/// Mixer block: 5 ms at 48 kHz.
const BLOCK: usize = 240;
/// Upper bound on sources (devices + apps); mixer buffers are preallocated for this many.
pub const MAX_SOURCES: usize = 64;
/// Upper bound on outputs (mixes).
pub const MAX_SINKS: usize = 32;
const RING_FRAMES: usize = 16384;
const SRC_TARGET: usize = 720;
const SRC_BAND: usize = 480;

struct FxEntry { id: u32, bypass: bool, fx: Box<dyn Effect> }

struct SinkSlot { prod: Producer<f32>, stats: Arc<RingStats> }

/// Mixer-thread health.
#[derive(Default)]
struct TickStats {
    ticks: AtomicU64,
    /// Ticks that ran late enough to need catching up.
    late: AtomicU32,
    max_behind: AtomicU32,
    /// Longest time one mixer block took to compute, in microseconds.
    max_work_us: AtomicU32,
}

#[derive(Debug, Clone, Default)]
pub struct RingSnapshot { pub index: usize, pub underruns: u32, pub corrections: u32, pub trims: u32, pub drops: u32 }

#[derive(Debug, Clone, Default)]
pub struct EngineStats {
    pub ticks: u64, pub late_ticks: u32, pub max_behind: u32, pub max_work_us: u32,
    pub sources: Vec<RingSnapshot>, pub sinks: Vec<RingSnapshot>,
}

fn snap(index: usize, s: &RingStats) -> RingSnapshot {
    RingSnapshot { index, underruns: s.underruns.load(Ordering::Relaxed), corrections: s.corrections.load(Ordering::Relaxed),
        trims: s.trims.load(Ordering::Relaxed), drops: s.drops.load(Ordering::Relaxed) }
}

struct Slots {
    src: Vec<Option<AdaptiveReader>>,
    sink: Vec<Option<SinkSlot>>,
    /// Insert chains, run in order. Sources: before the mixer. Sinks: after it.
    src_fx: Vec<Vec<FxEntry>>,
    sink_fx: Vec<Vec<FxEntry>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side { Source, Sink }

/// Identifies an inserted effect for removal/bypass.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FxId(pub u32);

struct Inner {
    next_fx: u32,
    sources: Vec<SourceSpec>,
    sinks: Vec<SinkSpec>,
    handle: MixerHandle,
    xp: HashSet<(usize, usize)>,
    src_streams: HashMap<usize, StreamHandle>,
    /// Process id each app source's stream was opened for.
    src_pid: HashMap<usize, u32>,
    sink_streams: HashMap<usize, StreamHandle>,
}

pub struct Engine {
    inner: Mutex<Inner>,
    slots: Arc<Mutex<Slots>>,
    pub meters: Arc<Meters>,
    tick_stats: Arc<TickStats>,
    _ticker: StreamHandle,
}

impl Engine {
    pub fn new(sources: Vec<SourceSpec>, sinks: Vec<SinkSpec>) -> Result<Engine, String> {
        if sources.len() > MAX_SOURCES || sinks.len() > MAX_SINKS { return Err("too many sources or sinks".into()); }
        let (n_src, n_sink) = (MAX_SOURCES, MAX_SINKS);
        let (mut mixer, handle) = Mixer::new(n_src, n_sink);
        let meters = handle.meters.clone();
        let slots = Arc::new(Mutex::new(Slots {
            src: (0..n_src).map(|_| None).collect(),
            sink: (0..n_sink).map(|_| None).collect(),
            src_fx: (0..n_src).map(|_| Vec::new()).collect(),
            sink_fx: (0..n_sink).map(|_| Vec::new()).collect(),
        }));

        let slots2 = slots.clone();
        let mut ins = vec![vec![0.0f32; BLOCK * CHANNELS]; n_src];
        let mut outs = vec![vec![0.0f32; BLOCK * CHANNELS]; n_sink];
        let tick_stats = Arc::new(TickStats::default());
        let ts = tick_stats.clone();
        let ticker = spawn_ticker(5_000, move |behind| {
            let began = std::time::Instant::now();
            ts.ticks.fetch_add(1, Ordering::Relaxed);
            if behind > 0 { ts.late.fetch_add(1, Ordering::Relaxed); ts.max_behind.fetch_max(behind, Ordering::Relaxed); }
            let mut s = slots2.lock().unwrap();
            for (i, buf) in ins.iter_mut().enumerate() {
                match &mut s.src[i] {
                    Some(r) => r.pull(buf, SRC_TARGET, SRC_BAND),
                    None => buf.fill(0.0),
                }
                for e in s.src_fx[i].iter_mut().filter(|e| !e.bypass) { e.fx.process(buf); }
            }
            mixer.process_n(BLOCK, &ins, &mut outs);
            for (k, buf) in outs.iter_mut().enumerate() {
                for e in s.sink_fx[k].iter_mut().filter(|e| !e.bypass) { e.fx.process(buf); }
                if let Some(sl) = &mut s.sink[k] {
                    soft_clip(buf); // last stage: several sources summing past full scale must not hard-clip at the device
                    push_slice(&mut sl.prod, buf, &sl.stats);
                }
            }
            ts.max_work_us.fetch_max(began.elapsed().as_micros() as u32, Ordering::Relaxed);
        })?;

        Ok(Engine {
            slots, meters, tick_stats, _ticker: ticker,
            inner: Mutex::new(Inner { next_fx: 0, sources, sinks, handle, xp: HashSet::new(), src_streams: HashMap::new(), src_pid: HashMap::new(), sink_streams: HashMap::new() }),
        })
    }

    pub fn send(&self, cmd: Command) -> Result<(), String> {
        let mut g = self.inner.lock().unwrap();
        if let Command::SetCrosspoint { src, sink, db } = cmd {
            let (s, k) = (src.0 as usize, sink.0 as usize);
            if s >= g.sources.len() || k >= g.sinks.len() { return Err("unknown source or sink".into()); }
            if db.is_some() {
                if matches!(&g.sources[s], SourceSpec::Device { device_id, loopback: true } if *device_id == g.sinks[k].device_id) {
                    return Err("that would feed a device's own output back into itself".into());
                }
                self.ensure_source(&mut g, s)?;
                self.ensure_sink(&mut g, k)?;
                g.xp.insert((s, k));
                g.handle.send(cmd);
            } else {
                g.xp.remove(&(s, k));
                g.handle.send(cmd);
                if !g.xp.iter().any(|&(a, _)| a == s) { self.release_source(&mut g, s); }
                if !g.xp.iter().any(|&(_, b)| b == k) { self.release_sink(&mut g, k); }
            }
        } else {
            g.handle.send(cmd);
        }
        Ok(())
    }

    fn ensure_source(&self, g: &mut Inner, s: usize) -> Result<(), String> {
        // An app source follows the app: if it quit, stop; if it restarted (new pid), re-attach.
        let app_pid = match &g.sources[s] {
            SourceSpec::App { exe, .. } => match find_pid_by_exe(exe) {
                Some(pid) => Some(pid),
                None => { self.release_source(g, s); return Err("couldn't capture that app (is it running?): not running".into()); }
            },
            _ => None,
        };
        let same_pid = app_pid.is_none() || g.src_pid.get(&s) == app_pid.as_ref();
        if same_pid && g.src_streams.get(&s).is_some_and(|h| h.is_alive()) { return Ok(()); }
        self.release_source(g, s);
        let (prod, cons) = RingBuffer::<f32>::new(RING_FRAMES * CHANNELS);
        let mut prod = prod;
        let stats = Arc::new(RingStats::default());
        let cap_stats = stats.clone();
        let target = match &g.sources[s] {
            SourceSpec::Device { device_id, loopback } => CaptureTarget::Device { id: device_id.clone(), loopback: *loopback },
            SourceSpec::App { pid, .. } => CaptureTarget::Process { pid: app_pid.unwrap_or(*pid) },
        };
        let h = spawn_capture(target, move |d| push_slice(&mut prod, d, &cap_stats))
            .map_err(|e| if matches!(&g.sources[s], SourceSpec::App { .. }) { format!("couldn't capture that app (is it running?): {e}") } else { e })?;
        self.slots.lock().unwrap().src[s] = Some(AdaptiveReader::new(cons, stats));
        g.src_streams.insert(s, h);
        match app_pid { Some(p) => { g.src_pid.insert(s, p); } None => { g.src_pid.remove(&s); } }
        Ok(())
    }

    fn release_source(&self, g: &mut Inner, s: usize) {
        self.slots.lock().unwrap().src[s] = None;
        g.src_streams.remove(&s); // drop joins the thread
    }

    fn ensure_sink(&self, g: &mut Inner, k: usize) -> Result<(), String> {
        if g.sink_streams.get(&k).is_some_and(|h| h.is_alive()) { return Ok(()); }
        self.release_sink(g, k);
        let (prod, cons) = RingBuffer::<f32>::new(RING_FRAMES * CHANNELS);
        let stats = Arc::new(RingStats::default());
        let mut reader = AdaptiveReader::new(cons, stats.clone());
        let h = spawn_render(g.sinks[k].device_id.clone(), move |buf| {
            let n = buf.len() / CHANNELS;
            reader.pull(buf, n + n / 2 + BLOCK / 2, n);
        })?;
        self.slots.lock().unwrap().sink[k] = Some(SinkSlot { prod, stats });
        g.sink_streams.insert(k, h);
        Ok(())
    }

    fn release_sink(&self, g: &mut Inner, k: usize) {
        self.slots.lock().unwrap().sink[k] = None;
        g.sink_streams.remove(&k);
    }

    /// Add a source at runtime (e.g. a newly seen app). Returns its id.
    pub fn add_source(&self, spec: SourceSpec) -> Result<u32, String> {
        let mut g = self.inner.lock().unwrap();
        if g.sources.len() >= MAX_SOURCES { return Err("source limit reached".into()); }
        g.sources.push(spec);
        Ok(g.sources.len() as u32 - 1)
    }

    /// Append an effect to a source's or sink's insert chain.
    pub fn add_fx(&self, side: Side, index: usize, fx: Box<dyn Effect>) -> Result<FxId, String> {
        let mut g = self.inner.lock().unwrap();
        g.next_fx += 1;
        let id = g.next_fx;
        let mut s = self.slots.lock().unwrap();
        let chain = match side { Side::Source => s.src_fx.get_mut(index), Side::Sink => s.sink_fx.get_mut(index) }
            .ok_or("unknown source or sink")?;
        chain.push(FxEntry { id, bypass: false, fx });
        Ok(FxId(id))
    }

    /// Remove an effect and hand it back so the caller can tear it down on the right thread.
    pub fn remove_fx(&self, id: FxId) -> Option<Box<dyn Effect>> {
        let mut guard = self.slots.lock().unwrap();
        let s = &mut *guard;
        for chain in s.src_fx.iter_mut().chain(s.sink_fx.iter_mut()) {
            if let Some(pos) = chain.iter().position(|e| e.id == id.0) { return Some(chain.remove(pos).fx); }
        }
        None
    }

    pub fn set_fx_bypass(&self, id: FxId, bypass: bool) {
        let mut guard = self.slots.lock().unwrap();
        let s = &mut *guard;
        for e in s.src_fx.iter_mut().chain(s.sink_fx.iter_mut()).flat_map(|c| c.iter_mut()) {
            if e.id == id.0 { e.bypass = bypass; }
        }
    }

    /// Health counters since start (for diagnostics and the CLI `--stats`).
    pub fn stats(&self) -> EngineStats {
        let t = &self.tick_stats;
        let s = self.slots.lock().unwrap();
        EngineStats {
            ticks: t.ticks.load(Ordering::Relaxed),
            late_ticks: t.late.load(Ordering::Relaxed),
            max_behind: t.max_behind.load(Ordering::Relaxed),
            max_work_us: t.max_work_us.load(Ordering::Relaxed),
            sources: s.src.iter().enumerate().filter_map(|(i, r)| r.as_ref().map(|r| snap(i, &r.stats))).collect(),
            sinks: s.sink.iter().enumerate().filter_map(|(i, r)| r.as_ref().map(|r| snap(i, &r.stats))).collect(),
        }
    }

    /// Add an output at runtime. Returns its id.
    pub fn add_sink(&self, spec: SinkSpec) -> Result<u32, String> {
        let mut g = self.inner.lock().unwrap();
        if g.sinks.len() >= MAX_SINKS { return Err("output limit reached".into()); }
        g.sinks.push(spec);
        Ok(g.sinks.len() as u32 - 1)
    }

    pub fn sink_count(&self) -> usize { self.inner.lock().unwrap().sinks.len() }

    pub fn source_count(&self) -> usize { self.inner.lock().unwrap().sources.len() }

    /// Ids of streams that are currently open (for diagnostics/UI).
    pub fn active(&self) -> (Vec<usize>, Vec<usize>) {
        let g = self.inner.lock().unwrap();
        (g.src_streams.keys().copied().collect(), g.sink_streams.keys().copied().collect())
    }
}

pub fn src(i: u32) -> SourceId { SourceId(i) }
pub fn sink(i: u32) -> SinkId { SinkId(i) }
