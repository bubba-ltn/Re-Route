//! Live engine: owns WASAPI streams, a high-resolution mixer clock, and the core mixer.
//!
//! Source/sink indices are the UI's node ids. Streams are opened lazily when the first
//! cable touches a device and closed when the last one is removed.

mod ring;

use reroute_core::{Mixer, MixerHandle, SinkId, SourceId, CHANNELS};
pub use reroute_core::{Command, Meters};
use reroute_wasapi::{find_pid_by_exe, spawn_capture, spawn_render, spawn_ticker, CaptureTarget, StreamHandle};
use ring::{push_slice, AdaptiveReader};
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
const RING_FRAMES: usize = 16384;
const SRC_TARGET: usize = 720;
const SRC_BAND: usize = 480;

struct Slots {
    src: Vec<Option<AdaptiveReader>>,
    sink: Vec<Option<Producer<f32>>>,
}

struct Inner {
    sources: Vec<SourceSpec>,
    handle: MixerHandle,
    xp: HashSet<(usize, usize)>,
    src_streams: HashMap<usize, StreamHandle>,
    sink_streams: HashMap<usize, StreamHandle>,
}

pub struct Engine {
    sinks: Vec<SinkSpec>,
    inner: Mutex<Inner>,
    slots: Arc<Mutex<Slots>>,
    pub meters: Arc<Meters>,
    _ticker: StreamHandle,
}

impl Engine {
    pub fn new(sources: Vec<SourceSpec>, sinks: Vec<SinkSpec>) -> Result<Engine, String> {
        if sources.len() > MAX_SOURCES { return Err("too many sources".into()); }
        let (n_src, n_sink) = (MAX_SOURCES, sinks.len());
        let (mut mixer, handle) = Mixer::new(n_src, n_sink);
        let meters = handle.meters.clone();
        let slots = Arc::new(Mutex::new(Slots {
            src: (0..n_src).map(|_| None).collect(),
            sink: (0..n_sink).map(|_| None).collect(),
        }));

        let slots2 = slots.clone();
        let mut ins = vec![vec![0.0f32; BLOCK * CHANNELS]; n_src];
        let mut outs = vec![vec![0.0f32; BLOCK * CHANNELS]; n_sink];
        let ticker = spawn_ticker(5, move || {
            let mut s = slots2.lock().unwrap();
            for (i, buf) in ins.iter_mut().enumerate() {
                match &mut s.src[i] {
                    Some(r) => r.pull(buf, SRC_TARGET, SRC_BAND),
                    None => buf.fill(0.0),
                }
            }
            mixer.process_n(BLOCK, &ins, &mut outs);
            for (k, buf) in outs.iter().enumerate() {
                if let Some(p) = &mut s.sink[k] { push_slice(p, buf); }
            }
        })?;

        Ok(Engine {
            sinks, slots, meters, _ticker: ticker,
            inner: Mutex::new(Inner { sources, handle, xp: HashSet::new(), src_streams: HashMap::new(), sink_streams: HashMap::new() }),
        })
    }

    pub fn send(&self, cmd: Command) -> Result<(), String> {
        let mut g = self.inner.lock().unwrap();
        if let Command::SetCrosspoint { src, sink, db } = cmd {
            let (s, k) = (src.0 as usize, sink.0 as usize);
            if s >= g.sources.len() || k >= self.sinks.len() { return Err("unknown source or sink".into()); }
            if db.is_some() {
                if matches!(&g.sources[s], SourceSpec::Device { device_id, loopback: true } if *device_id == self.sinks[k].device_id) {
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
        if g.src_streams.get(&s).is_some_and(|h| h.is_alive()) { return Ok(()); }
        self.release_source(g, s);
        let (prod, cons) = RingBuffer::<f32>::new(RING_FRAMES * CHANNELS);
        let mut prod = prod;
        let target = match &g.sources[s] {
            SourceSpec::Device { device_id, loopback } => CaptureTarget::Device { id: device_id.clone(), loopback: *loopback },
            SourceSpec::App { exe, pid } => {
                let pid = find_pid_by_exe(exe).unwrap_or(*pid);
                CaptureTarget::Process { pid }
            }
        };
        let h = spawn_capture(target, move |d| push_slice(&mut prod, d))
            .map_err(|e| if matches!(&g.sources[s], SourceSpec::App { .. }) { format!("couldn't capture that app (is it running?): {e}") } else { e })?;
        self.slots.lock().unwrap().src[s] = Some(AdaptiveReader::new(cons));
        g.src_streams.insert(s, h);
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
        let mut reader = AdaptiveReader::new(cons);
        let h = spawn_render(self.sinks[k].device_id.clone(), move |buf| {
            let n = buf.len() / CHANNELS;
            reader.pull(buf, n + n / 2 + BLOCK / 2, n);
        })?;
        self.slots.lock().unwrap().sink[k] = Some(prod);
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

    pub fn source_count(&self) -> usize { self.inner.lock().unwrap().sources.len() }

    /// Ids of streams that are currently open (for diagnostics/UI).
    pub fn active(&self) -> (Vec<usize>, Vec<usize>) {
        let g = self.inner.lock().unwrap();
        (g.src_streams.keys().copied().collect(), g.sink_streams.keys().copied().collect())
    }
}

pub fn src(i: u32) -> SourceId { SourceId(i) }
pub fn sink(i: u32) -> SinkId { SinkId(i) }
