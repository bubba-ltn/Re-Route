//! Live engine: owns WASAPI streams, a high-resolution mixer clock, and the core mixer.
//!
//! Signal flow:
//!   inputs (apps, microphones, system audio: one capture stream each)
//!     -> channels (sum of their members; members may be inputs or other channels; then
//!        effects, then channel gain/mute)
//!     -> crosspoints (per channel x output gain) -> outputs (effects, soft limiter, device).
//!
//! Streams are opened lazily: an input only runs while some channel that contains it (directly or
//! through nested channels) has a cable to an output, and an output device only while it has cables.

mod board;
mod record;
pub use board::decode_file;
use board::Board;
mod ring;
pub use record::{RecSummary, Recording};
use record::RecTap;

use reroute_core::{soft_clip, Mixer, MixerHandle, SinkId, SourceId, CHANNELS};
pub use reroute_core::dsp::DuckCfg;
use reroute_core::dsp::Ducker;
pub use reroute_core::{Command, Effect, Meters};
use reroute_wasapi::{find_pid_by_exe, spawn_capture, spawn_render, spawn_ticker, CaptureTarget, StreamHandle};
pub use ring::RingStats;
use ring::{push_slice, AdaptiveReader};
use rtrb::{Producer, RingBuffer};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// A capture input.
#[derive(Clone, Debug)]
pub enum SourceSpec {
    /// A capture device, or (with `loopback`) the mix of an output device.
    Device { device_id: String, loopback: bool },
    /// One app's audio (process loopback). `exe` is the identity; `pid` is a hint that is
    /// re-resolved from `exe` each time the stream opens, so restarting the app keeps working.
    App { exe: String, pid: u32 },
    /// The soundboard: sounds the app plays on demand (there is one).
    Board,
}

/// An output (mix). With no devices it is virtual-only: mixed and metered but it plays nowhere until devices are
/// assigned with `set_sink_devices`. With several devices, every one plays the same mix.
#[derive(Default)]
pub struct SinkSpec { pub devices: Vec<String> }
impl SinkSpec {
    pub fn none() -> Self { SinkSpec { devices: Vec::new() } }
    pub fn one(id: String) -> Self { SinkSpec { devices: vec![id] } }
}

/// Mixer block: 5 ms at 48 kHz.
const BLOCK: usize = 240;
pub const MAX_INPUTS: usize = 64;
pub const MAX_CHANNELS: usize = 64;
pub const MAX_SINKS: usize = 32;
const RING_FRAMES: usize = 16384;
const SRC_TARGET: usize = 720;
const SRC_BAND: usize = 480;
const SMOOTH: f32 = 0.002;

struct FxEntry { id: u32, bypass: bool, fx: Box<dyn Effect> }
/// One ring per device an output plays to, keyed by device id.
struct SinkSlot { outs: Vec<(String, Producer<f32>, Arc<RingStats>)> }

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

/// Mixer-thread view of a channel.
#[derive(Default, Clone)]
struct ChanRt { members_in: Vec<usize>, members_ch: Vec<usize>, gain_t: f32, gain_cur: f32, mute: bool, duck: Option<Ducker> }

struct Slots {
    inputs: Vec<Option<AdaptiveReader>>,
    chans: Vec<ChanRt>,
    /// Channels to compute, members before the channels that contain them.
    order: Vec<usize>,
    sink: Vec<Option<SinkSlot>>,
    /// Insert chains, run in order. Channels: before gain. Outputs: after the mixer.
    chan_fx: Vec<Vec<FxEntry>>,
    sink_fx: Vec<Vec<FxEntry>>,
    /// Recording taps: a channel after its fader, an output after its effects.
    rec_chan: Vec<Option<RecTap>>,
    rec_sink: Vec<Option<RecTap>>,
    /// The soundboard's voices and the input index they are mixed into.
    board: Board,
    board_in: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side { Source, Sink }

/// Identifies an inserted effect for removal/bypass.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FxId(pub u32);

#[derive(Default, Clone)]
struct Chan { used: bool, members_in: Vec<usize>, members_ch: Vec<usize>, duck_trigger: Option<usize> }

struct Inner {
    next_fx: u32,
    inputs: Vec<Option<SourceSpec>>,
    chans: Vec<Chan>,
    sinks: Vec<SinkSpec>,
    free_sinks: Vec<usize>,
    handle: MixerHandle,
    /// Cables: (channel, output).
    xp: HashSet<(usize, usize)>,
    in_streams: HashMap<usize, StreamHandle>,
    /// Process id each app input's stream was opened for.
    in_pid: HashMap<usize, u32>,
    /// Running streams of each output, keyed by device id.
    sink_streams: HashMap<usize, Vec<(String, StreamHandle)>>,
    /// Devices of each output that couldn't be opened last time (unplugged); retried when they show up again.
    sink_failed: HashMap<usize, Vec<String>>,
}

pub struct Engine {
    inner: Mutex<Inner>,
    slots: Arc<Mutex<Slots>>,
    pub meters: Arc<Meters>,
    tick_stats: Arc<TickStats>,
    /// Running recordings, keyed by (is output, index).
    recs: Mutex<HashMap<(bool, usize), Recording>>,
    next_voice: AtomicU32,
    _ticker: StreamHandle,
}

impl Inner {
    fn reachable_inputs(&self, c: usize) -> HashSet<usize> {
        let (mut seen, mut ins, mut stack) = (HashSet::new(), HashSet::new(), vec![c]);
        while let Some(x) = stack.pop() {
            if !seen.insert(x) { continue; }
            ins.extend(self.chans[x].members_in.iter().copied());
            stack.extend(self.chans[x].members_ch.iter().copied());
        }
        ins
    }

    /// Would any cable now carry a device's own system-audio back into that device?
    fn check_loops(&self) -> Result<(), String> {
        for &(c, k) in &self.xp {
            for dev in &self.sinks[k].devices {
                for i in self.reachable_inputs(c) {
                    if matches!(&self.inputs[i], Some(SourceSpec::Device { device_id, loopback: true }) if device_id == dev) {
                        return Err("that would feed a device's own output back into itself".into());
                    }
                }
            }
        }
        Ok(())
    }

    /// Does `target` (transitively) contain `c`? Adding `c` as a member of `target` would then loop.
    fn contains_channel(&self, target: usize, c: usize) -> bool {
        let (mut seen, mut stack) = (HashSet::new(), vec![target]);
        while let Some(x) = stack.pop() {
            if x == c { return true; }
            if !seen.insert(x) { continue; }
            stack.extend(self.chans[x].members_ch.iter().copied());
        }
        false
    }
}

impl Engine {
    /// `inputs` pre-registers capture inputs (ids 0..n); channels and outputs are added at runtime.
    pub fn new(inputs: Vec<SourceSpec>, sinks: Vec<SinkSpec>) -> Result<Engine, String> {
        if inputs.len() > MAX_INPUTS || sinks.len() > MAX_SINKS { return Err("too many inputs or outputs".into()); }
        let (mut mixer, handle) = Mixer::new(MAX_CHANNELS, MAX_SINKS);
        let meters = handle.meters.clone();
        let slots = Arc::new(Mutex::new(Slots {
            inputs: (0..MAX_INPUTS).map(|_| None).collect(),
            chans: (0..MAX_CHANNELS).map(|_| ChanRt { gain_t: 1.0, gain_cur: 1.0, ..Default::default() }).collect(),
            order: Vec::new(),
            sink: (0..MAX_SINKS).map(|_| None).collect(),
            board: Board::new(),
            board_in: None,
            rec_chan: (0..MAX_CHANNELS).map(|_| None).collect(),
            rec_sink: (0..MAX_SINKS).map(|_| None).collect(),
            chan_fx: (0..MAX_CHANNELS).map(|_| Vec::new()).collect(),
            sink_fx: (0..MAX_SINKS).map(|_| Vec::new()).collect(),
        }));

        let slots2 = slots.clone();
        let mut leaf = vec![vec![0.0f32; BLOCK * CHANNELS]; MAX_INPUTS];
        let mut ch_out = vec![vec![0.0f32; BLOCK * CHANNELS]; MAX_CHANNELS];
        let mut outs = vec![vec![0.0f32; BLOCK * CHANNELS]; MAX_SINKS];
        let tick_meters = meters.clone();
        let mut levels = vec![0.0f32; MAX_CHANNELS]; // each channel's peak last block: what a ducking channel listens to
        let tick_stats = Arc::new(TickStats::default());
        let ts = tick_stats.clone();
        let ticker = spawn_ticker(5_000, move |behind| {
            let began = std::time::Instant::now();
            ts.ticks.fetch_add(1, Ordering::Relaxed);
            if behind > 0 { ts.late.fetch_add(1, Ordering::Relaxed); ts.max_behind.fetch_max(behind, Ordering::Relaxed); }
            let mut guard = slots2.lock().unwrap();
            let s = &mut *guard;

            for (i, r) in s.inputs.iter_mut().enumerate() {
                if let Some(r) = r { r.pull(&mut leaf[i], SRC_TARGET, SRC_BAND); }
            }
            if let Some(bi) = s.board_in { s.board.render(&mut leaf[bi]); }
            for b in ch_out.iter_mut() { b.fill(0.0); }

            // Channels: sum members -> effects -> gain/mute. `order` puts members before their containers.
            for oi in 0..s.order.len() {
                let c = s.order[oi];
                let mut buf = std::mem::take(&mut ch_out[c]);
                for mi in 0..s.chans[c].members_in.len() {
                    let i = s.chans[c].members_in[mi];
                    if s.inputs[i].is_some() || s.board_in == Some(i) { for (d, x) in buf.iter_mut().zip(&leaf[i]) { *d += *x; } }
                }
                for mi in 0..s.chans[c].members_ch.len() {
                    let m = s.chans[c].members_ch[mi];
                    for (d, x) in buf.iter_mut().zip(&ch_out[m]) { *d += *x; }
                }
                for e in s.chan_fx[c].iter_mut().filter(|e| !e.bypass) { e.fx.process(&mut buf); }
                let rt = &mut s.chans[c];
                // Meter at the fader level even while muted, so a muted channel still shows its signal.
                let raw = buf.iter().fold(0.0f32, |m, x| m.max(x.abs()));
                tick_meters.push_source(c, raw * rt.gain_t);
                let t = if rt.mute { 0.0 } else { rt.gain_t };
                let (d0, d1) = match &mut rt.duck { Some(dk) => { let trig = dk.cfg.trigger; dk.block(levels[trig], BLOCK as f32 * 1000.0 / 48_000.0) } None => (1.0, 1.0) };
                let mut g = rt.gain_cur;
                for (i, frame) in buf.chunks_exact_mut(CHANNELS).enumerate() {
                    g += (t - g) * SMOOTH;
                    let d = d0 + (d1 - d0) * (i as f32 / BLOCK as f32);
                    for x in frame.iter_mut() { *x *= g * d; }
                }
                rt.gain_cur = g;
                ch_out[c] = buf;
                if let Some(t) = &mut s.rec_chan[c] { t.push(&ch_out[c]); }
            }

            for &c in s.order.iter() { levels[c] = ch_out[c].iter().fold(0.0f32, |m, x| m.max(x.abs())); }
            mixer.process_n(BLOCK, &ch_out, &mut outs);
            for (k, buf) in outs.iter_mut().enumerate() {
                for e in s.sink_fx[k].iter_mut().filter(|e| !e.bypass) { e.fx.process(buf); }
                if s.sink[k].is_some() || s.rec_sink[k].is_some() { soft_clip(buf); } // last stage: sources summing past full scale must not hard-clip
                if let Some(t) = &mut s.rec_sink[k] { t.push(buf); }
                if let Some(sl) = &mut s.sink[k] {
                    for (_, prod, stats) in sl.outs.iter_mut() { push_slice(prod, buf, stats); }
                }
            }
            ts.max_work_us.fetch_max(began.elapsed().as_micros() as u32, Ordering::Relaxed);
        })?;

        let mut ins: Vec<Option<SourceSpec>> = inputs.into_iter().map(Some).collect();
        ins.resize(MAX_INPUTS, None);
        Ok(Engine {
            slots, meters, tick_stats, _ticker: ticker, recs: Mutex::new(HashMap::new()), next_voice: AtomicU32::new(0),
            inner: Mutex::new(Inner {
                next_fx: 0, inputs: ins, chans: vec![Chan::default(); MAX_CHANNELS], sinks, free_sinks: Vec::new(), handle,
                xp: HashSet::new(), in_streams: HashMap::new(), in_pid: HashMap::new(), sink_streams: HashMap::new(), sink_failed: HashMap::new(),
            }),
        })
    }

    // ---- soundboard -------------------------------------------------------------------------

    /// Start playing a decoded sound (interleaved stereo, 48 kHz). Returns the voice id. It is heard in whichever channel contains the soundboard input.
    pub fn play_sample(&self, data: Arc<Vec<f32>>, gain: f32, looped: bool) -> u32 {
        let id = self.next_voice.fetch_add(1, Ordering::Relaxed) + 1;
        self.slots.lock().unwrap().board.play(id, data, gain.clamp(0.0, 4.0), looped);
        id
    }
    pub fn stop_voice(&self, id: u32) { self.slots.lock().unwrap().board.stop(id); }
    pub fn stop_all_voices(&self) { self.slots.lock().unwrap().board.stop_all(); }
    /// Voice ids still playing.
    pub fn playing_voices(&self) -> Vec<u32> { self.slots.lock().unwrap().board.playing() }

    // ---- recording --------------------------------------------------------------------------

    /// Record an output (what it plays, after effects and its fader) or a channel (after its fader) to a 24-bit WAV file.
    pub fn start_recording(&self, side: Side, index: usize, path: std::path::PathBuf) -> Result<(), String> {
        let key = (side == Side::Sink, index);
        let mut recs = self.recs.lock().unwrap();
        if recs.contains_key(&key) { return Err("already recording this".into()); }
        {
            let g = self.inner.lock().unwrap();
            let ok = match side { Side::Sink => index < g.sinks.len() && index < MAX_SINKS, Side::Source => index < MAX_CHANNELS && g.chans[index].used };
            if !ok { return Err("unknown channel or output".into()); }
        }
        let (tap, rec) = record::start(path)?;
        let mut s = self.slots.lock().unwrap();
        match side { Side::Sink => s.rec_sink[index] = Some(tap), Side::Source => s.rec_chan[index] = Some(tap) }
        recs.insert(key, rec);
        Ok(())
    }

    /// Stop and finish a recording; returns where it went and how long it is.
    pub fn stop_recording(&self, side: Side, index: usize) -> Result<RecSummary, String> {
        let key = (side == Side::Sink, index);
        let rec = self.recs.lock().unwrap().remove(&key).ok_or("not recording")?;
        { // detach the tap first so the mixer stops writing before the file is finished
            let mut s = self.slots.lock().unwrap();
            match side { Side::Sink => s.rec_sink[index] = None, Side::Source => s.rec_chan[index] = None }
        }
        rec.finish()
    }

    /// Finish every running recording (on quit, restart, shutdown or update).
    pub fn stop_all_recordings(&self) {
        let keys: Vec<(bool, usize)> = self.recs.lock().unwrap().keys().copied().collect();
        for (sink, i) in keys {
            if let Err(e) = self.stop_recording(if sink { Side::Sink } else { Side::Source }, i) { eprintln!("recording: {e}"); }
        }
    }

    /// Running recordings: (is output, index, file, seconds so far, dropped blocks).
    pub fn recordings(&self) -> Vec<(bool, usize, std::path::PathBuf, f64, u32)> {
        self.recs.lock().unwrap().iter().map(|(&(sink, i), r)| (sink, i, r.path.clone(), r.seconds(), r.dropped_blocks())).collect()
    }

    // ---- commands ---------------------------------------------------------------------------

    /// `Err` means the command was rejected and nothing changed. `Ok(Some(warning))` means it was applied, but an
    /// output device wouldn't open yet (busy, held exclusively, audio not ready); it is retried by `refresh_streams`.
    pub fn send(&self, cmd: Command) -> Result<Option<String>, String> {
        let mut g = self.inner.lock().unwrap();
        let mut warning = None;
        match cmd {
            Command::SetCrosspoint { src, sink, db } => {
                let (c, k) = (src.0 as usize, sink.0 as usize);
                if c >= MAX_CHANNELS || !g.chans[c].used || k >= g.sinks.len() { return Err("unknown channel or output".into()); }
                if db.is_some() {
                    let fresh = g.xp.insert((c, k));
                    if let Err(e) = g.check_loops() { if fresh { g.xp.remove(&(c, k)); } return Err(e); }
                    // Only a new cable opens streams (level changes must not retry a busy device on every drag step).
                    if fresh { warning = self.ensure_sink(&mut g, k).err().map(open_warning); }
                    g.handle.send(cmd);
                    self.refresh(&mut g);
                } else {
                    g.xp.remove(&(c, k));
                    g.handle.send(cmd);
                    if !g.xp.iter().any(|&(_, b)| b == k) { self.release_sink(&mut g, k); }
                    self.refresh(&mut g);
                }
            }
            // Channel gain/mute live in the engine (so nested channels see the post-fader level).
            Command::SetSourceGain { src, db } => {
                if let Some(c) = self.slots.lock().unwrap().chans.get_mut(src.0 as usize) { c.gain_t = reroute_core::db_to_linear(db); }
            }
            Command::SetSourceMute { src, mute } => {
                if let Some(c) = self.slots.lock().unwrap().chans.get_mut(src.0 as usize) { c.mute = mute; }
            }
            other => { g.handle.send(other); }
        }
        Ok(warning)
    }

    // ---- inputs -----------------------------------------------------------------------------

    /// Register a capture input (it only runs while a connected channel contains it).
    pub fn add_input(&self, spec: SourceSpec) -> Result<u32, String> {
        let mut g = self.inner.lock().unwrap();
        if matches!(spec, SourceSpec::Board) { // there is only one soundboard input
            if let Some(i) = g.inputs.iter().position(|s| matches!(s, Some(SourceSpec::Board))) { return Ok(i as u32); }
        }
        let i = g.inputs.iter().position(|s| s.is_none()).ok_or("input limit reached")?;
        g.inputs[i] = Some(spec);
        Ok(i as u32)
    }

    /// Open/close input streams to match what's reachable from connected channels.
    /// Returns inputs that couldn't open (typically an app that isn't running).
    fn refresh(&self, g: &mut Inner) -> Vec<usize> {
        let mut active: Vec<usize> = g.xp.iter().map(|&(c, _)| c).collect();
        // A channel that another one ducks for has to run too (its inputs must be live) even with no cable of its own.
        let triggers: Vec<usize> = active.iter().filter_map(|&c| g.chans[c].duck_trigger).collect();
        active.extend(triggers);
        let mut needed = HashSet::new();
        for c in active { needed.extend(g.reachable_inputs(c)); }
        let running: Vec<usize> = g.in_streams.keys().copied().collect();
        for i in running { if !needed.contains(&i) { self.release_input(g, i); } }
        let mut failed = Vec::new();
        for i in needed { if self.ensure_input(g, i).is_err() { failed.push(i); } }
        failed.sort_unstable();
        failed
    }

    /// Periodic maintenance (call every few seconds): reattaches apps that restarted and retries
    /// inputs that failed. Returns the ids of inputs that are still waiting.
    pub fn refresh_streams(&self) -> Vec<u32> {
        let mut g = self.inner.lock().unwrap();
        self.maintain_sinks(&mut g);
        self.refresh(&mut g).into_iter().map(|i| i as u32).collect()
    }

    /// Bring outputs back after their device went away and returned (headphones re-plugged, audio service restarted):
    /// reopen an output whose stream died, or one that has a device that couldn't open and is present again.
    /// Outputs that are healthy are left alone, so nothing glitches while everything is fine.
    fn maintain_sinks(&self, g: &mut Inner) {
        let mut present: Option<HashSet<String>> = None;
        let ks: Vec<usize> = (0..g.sinks.len()).filter(|&k| !g.sinks[k].devices.is_empty() && g.xp.iter().any(|&(_, s)| s == k)).collect();
        for k in ks {
            let died = g.sink_streams.get(&k).is_some_and(|hs| hs.iter().any(|(_, h)| !h.is_alive()));
            let mut back = false;
            if g.sink_failed.get(&k).is_some_and(|f| !f.is_empty()) {
                let set = present.get_or_insert_with(|| reroute_wasapi::list_devices().map(|d| d.into_iter().filter(|x| x.flow == reroute_wasapi::Flow::Render).map(|x| x.id).collect()).unwrap_or_default());
                back = g.sink_failed[&k].iter().any(|id| id == "default" || set.contains(id)); // "default" is never listed
            }
            if died || back { let _ = self.ensure_sink(g, k); }
        }
    }

    fn ensure_input(&self, g: &mut Inner, i: usize) -> Result<(), String> {
        let Some(spec) = g.inputs[i].clone() else { return Ok(()) };
        if matches!(spec, SourceSpec::Board) { self.slots.lock().unwrap().board_in = Some(i); return Ok(()); } // no stream: the mixer plays the voices itself
        // An app input follows the app: if it quit, stop; if it restarted (new pid), re-attach.
        let app_pid = match &spec {
            SourceSpec::App { exe, .. } => match find_pid_by_exe(exe) {
                Some(pid) => Some(pid),
                None => { self.release_input(g, i); return Err("app not running".into()); }
            },
            _ => None,
        };
        let same_pid = app_pid.is_none() || g.in_pid.get(&i) == app_pid.as_ref();
        if same_pid && g.in_streams.get(&i).is_some_and(|h| h.is_alive()) { return Ok(()); }
        self.release_input(g, i);
        let (prod, cons) = RingBuffer::<f32>::new(RING_FRAMES * CHANNELS);
        let mut prod = prod;
        let stats = Arc::new(RingStats::default());
        let cap_stats = stats.clone();
        let target = match &spec {
            SourceSpec::Device { device_id, loopback } => CaptureTarget::Device { id: device_id.clone(), loopback: *loopback },
            SourceSpec::App { pid, .. } => CaptureTarget::Process { pid: app_pid.unwrap_or(*pid) },
            SourceSpec::Board => unreachable!("handled above"),
        };
        let h = spawn_capture(target, move |d| push_slice(&mut prod, d, &cap_stats))?;
        self.slots.lock().unwrap().inputs[i] = Some(AdaptiveReader::new(cons, stats));
        g.in_streams.insert(i, h);
        match app_pid { Some(p) => { g.in_pid.insert(i, p); } None => { g.in_pid.remove(&i); } }
        Ok(())
    }

    fn release_input(&self, g: &mut Inner, i: usize) {
        self.slots.lock().unwrap().inputs[i] = None;
        g.in_streams.remove(&i); // drop joins the thread
    }

    // ---- channels ---------------------------------------------------------------------------

    pub fn add_channel(&self) -> Result<u32, String> {
        let mut g = self.inner.lock().unwrap();
        let c = g.chans.iter().position(|c| !c.used).ok_or("channel limit reached")?;
        g.chans[c] = Chan { used: true, ..Default::default() };
        let mut s = self.slots.lock().unwrap();
        s.chans[c] = ChanRt { gain_t: 1.0, gain_cur: 1.0, ..Default::default() };
        self.rebuild_order(&g, &mut s);
        Ok(c as u32)
    }

    /// Set what a channel is made of: capture inputs and other channels. Rejects loops.
    pub fn set_members(&self, id: u32, inputs: Vec<u32>, channels: Vec<u32>) -> Result<(), String> {
        let mut g = self.inner.lock().unwrap();
        let c = id as usize;
        if c >= MAX_CHANNELS || !g.chans[c].used { return Err("unknown channel".into()); }
        let ins: Vec<usize> = inputs.iter().map(|&i| i as usize).collect();
        let chs: Vec<usize> = channels.iter().map(|&i| i as usize).collect();
        if ins.iter().any(|&i| i >= MAX_INPUTS || g.inputs[i].is_none()) { return Err("unknown input".into()); }
        if chs.iter().any(|&m| m >= MAX_CHANNELS || !g.chans[m].used) { return Err("unknown channel".into()); }
        if chs.iter().any(|&m| m == c || g.contains_channel(m, c)) { return Err("a channel can't contain itself".into()); }
        let duck_trigger = g.chans[c].duck_trigger;
        let old = std::mem::replace(&mut g.chans[c], Chan { used: true, members_in: ins.clone(), members_ch: chs.clone(), duck_trigger });
        if let Err(e) = g.check_loops() { g.chans[c] = old; return Err(e); }
        {
            let mut s = self.slots.lock().unwrap();
            s.chans[c].members_in = ins;
            s.chans[c].members_ch = chs;
            self.rebuild_order(&g, &mut s);
        }
        self.refresh(&mut g);
        Ok(())
    }

    /// Make a channel lower itself while another channel is loud (or stop doing so with `None`).
    pub fn set_duck(&self, id: u32, cfg: Option<DuckCfg>) -> Result<(), String> {
        let mut g = self.inner.lock().unwrap();
        let c = id as usize;
        if c >= MAX_CHANNELS || !g.chans[c].used { return Err("unknown channel".into()); }
        if let Some(cfg) = &cfg {
            if cfg.trigger >= MAX_CHANNELS || !g.chans[cfg.trigger].used { return Err("unknown trigger channel".into()); }
            if cfg.trigger == c { return Err("a channel can't duck for itself".into()); }
        }
        g.chans[c].duck_trigger = cfg.map(|c| c.trigger);
        self.slots.lock().unwrap().chans[c].duck = cfg.map(Ducker::new);
        self.refresh(&mut g);
        Ok(())
    }

    /// Free a channel. Its cables and effects should already be removed by the caller.
    pub fn remove_channel(&self, id: u32) {
        let mut g = self.inner.lock().unwrap();
        let c = id as usize;
        if c >= MAX_CHANNELS || !g.chans[c].used { return; }
        g.xp.retain(|&(a, _)| a != c);
        g.chans[c] = Chan::default();
        for ch in g.chans.iter_mut() { ch.members_ch.retain(|&m| m != c); if ch.duck_trigger == Some(c) { ch.duck_trigger = None; } }
        {
            let mut s = self.slots.lock().unwrap();
            s.chans[c] = ChanRt { gain_t: 1.0, gain_cur: 1.0, ..Default::default() };
            for (i, ch) in g.chans.iter().enumerate() { s.chans[i].members_ch = ch.members_ch.clone(); if ch.duck_trigger.is_none() { s.chans[i].duck = None; } }
            self.rebuild_order(&g, &mut s);
        }
        self.refresh(&mut g);
    }

    /// Topological order of used channels (members first).
    fn rebuild_order(&self, g: &Inner, s: &mut Slots) {
        fn visit(g: &Inner, c: usize, seen: &mut HashSet<usize>, out: &mut Vec<usize>) {
            if !seen.insert(c) { return; }
            for &m in &g.chans[c].members_ch { visit(g, m, seen, out); }
            out.push(c);
        }
        let (mut seen, mut out) = (HashSet::new(), Vec::new());
        for c in 0..g.chans.len() { if g.chans[c].used { visit(g, c, &mut seen, &mut out); } }
        s.order = out;
    }

    // ---- outputs ----------------------------------------------------------------------------

    /// Open a stream for each of the output's devices that doesn't have a working one; healthy streams keep playing.
    /// A device that can't open (unplugged) doesn't stop the others; the error is only returned when none is open.
    fn ensure_sink(&self, g: &mut Inner, k: usize) -> Result<(), String> {
        let devices = g.sinks[k].devices.clone();
        let (mut handles, gone): (Vec<_>, Vec<_>) = g.sink_streams.remove(&k).unwrap_or_default()
            .into_iter().partition(|(d, h)| h.is_alive() && devices.contains(d));
        if let Some(sl) = &mut self.slots.lock().unwrap().sink[k] { sl.outs.retain(|(d, ..)| handles.iter().any(|(x, _)| x == d)); }
        drop(gone); // joins their threads, outside the mixer's lock
        let (mut outs, mut first_err, mut failed) = (Vec::new(), None, Vec::new());
        for device_id in &devices {
            if handles.iter().any(|(d, _)| d == device_id) { continue; }
            let (prod, cons) = RingBuffer::<f32>::new(RING_FRAMES * CHANNELS);
            let stats = Arc::new(RingStats::default());
            let mut reader = AdaptiveReader::new(cons, stats.clone());
            match spawn_render(device_id.clone(), move |buf| {
                let n = buf.len() / CHANNELS;
                reader.pull(buf, n + n / 2 + BLOCK / 2, n);
            }) {
                Ok(h) => { outs.push((device_id.clone(), prod, stats)); handles.push((device_id.clone(), h)); }
                Err(e) => { first_err.get_or_insert(e); failed.push(device_id.clone()); }
            }
        }
        g.sink_failed.insert(k, failed);
        {
            let mut s = self.slots.lock().unwrap();
            if handles.is_empty() { s.sink[k] = None; } else { s.sink[k].get_or_insert_with(|| SinkSlot { outs: Vec::new() }).outs.extend(outs); }
        }
        if handles.is_empty() {
            return match devices.is_empty() { // virtual-only mix: nothing to play to
                true => Ok(()),
                false => Err(first_err.unwrap_or_else(|| "no output device could be opened".into())),
            };
        }
        g.sink_streams.insert(k, handles);
        Ok(())
    }

    fn release_sink(&self, g: &mut Inner, k: usize) {
        self.slots.lock().unwrap().sink[k] = None;
        g.sink_streams.remove(&k);
        g.sink_failed.remove(&k);
    }

    /// Add an output at runtime. Returns its id.
    pub fn add_sink(&self, spec: SinkSpec) -> Result<u32, String> {
        let mut g = self.inner.lock().unwrap();
        if let Some(i) = g.free_sinks.pop() { g.sinks[i] = spec; return Ok(i as u32); }
        if g.sinks.len() >= MAX_SINKS { return Err("output limit reached".into()); }
        g.sinks.push(spec);
        Ok(g.sinks.len() as u32 - 1)
    }

    /// Set the devices an output plays to (empty = virtual-only). Every device plays the same mix.
    /// Returns a warning, as `send` does, when the choice is kept but no device would open yet.
    pub fn set_sink_devices(&self, id: u32, devices: Vec<String>) -> Result<Option<String>, String> {
        let mut g = self.inner.lock().unwrap();
        let k = id as usize;
        if k >= g.sinks.len() { return Err("unknown output".into()); }
        let mut seen = HashSet::new();
        let devices: Vec<String> = devices.into_iter().filter(|d| seen.insert(d.clone())).collect();
        let old = std::mem::replace(&mut g.sinks[k].devices, devices);
        if let Err(e) = g.check_loops() { g.sinks[k].devices = old; return Err(e); }
        if g.xp.iter().any(|&(_, b)| b == k) { return Ok(self.ensure_sink(&mut g, k).err().map(open_warning)); }
        self.release_sink(&mut g, k);
        Ok(None)
    }

    /// Free an output for reuse. Its cables must already be removed.
    pub fn remove_sink(&self, id: u32) {
        let mut g = self.inner.lock().unwrap();
        let k = id as usize;
        if k >= g.sinks.len() { return; }
        g.xp.retain(|&(_, b)| b != k);
        self.release_sink(&mut g, k);
        g.sinks[k].devices.clear();
        if !g.free_sinks.contains(&k) { g.free_sinks.push(k); }
        self.refresh(&mut g);
    }

    // ---- effects ----------------------------------------------------------------------------

    /// Append an effect to a channel's or output's insert chain.
    pub fn add_fx(&self, side: Side, index: usize, fx: Box<dyn Effect>) -> Result<FxId, String> {
        let mut g = self.inner.lock().unwrap();
        g.next_fx += 1;
        let id = g.next_fx;
        let mut s = self.slots.lock().unwrap();
        let chain = match side { Side::Source => s.chan_fx.get_mut(index), Side::Sink => s.sink_fx.get_mut(index) }
            .ok_or("unknown channel or output")?;
        chain.push(FxEntry { id, bypass: false, fx });
        Ok(FxId(id))
    }

    /// Remove an effect and hand it back so the caller can tear it down on the right thread.
    pub fn remove_fx(&self, id: FxId) -> Option<Box<dyn Effect>> {
        let mut guard = self.slots.lock().unwrap();
        let s = &mut *guard;
        for chain in s.chan_fx.iter_mut().chain(s.sink_fx.iter_mut()) {
            if let Some(pos) = chain.iter().position(|e| e.id == id.0) { return Some(chain.remove(pos).fx); }
        }
        None
    }

    pub fn set_fx_bypass(&self, id: FxId, bypass: bool) {
        let mut guard = self.slots.lock().unwrap();
        let s = &mut *guard;
        for e in s.chan_fx.iter_mut().chain(s.sink_fx.iter_mut()).flat_map(|c| c.iter_mut()) {
            if e.id == id.0 { e.bypass = bypass; }
        }
    }

    // ---- diagnostics ------------------------------------------------------------------------

    /// Health counters since start or the last re-sync.
    pub fn stats(&self) -> EngineStats {
        let t = &self.tick_stats;
        let s = self.slots.lock().unwrap();
        EngineStats {
            ticks: t.ticks.load(Ordering::Relaxed),
            late_ticks: t.late.load(Ordering::Relaxed),
            max_behind: t.max_behind.load(Ordering::Relaxed),
            max_work_us: t.max_work_us.load(Ordering::Relaxed),
            sources: s.inputs.iter().enumerate().filter_map(|(i, r)| r.as_ref().map(|r| snap(i, &r.stats))).collect(),
            sinks: s.sink.iter().enumerate().filter_map(|(i, r)| r.as_ref().and_then(|r| r.outs.first().map(|(_, _, st)| snap(i, st)))).collect(),
        }
    }

    /// Flush every buffer so inputs and outputs line up again, and zero the health counters.
    /// Devices stay open; each stream is silent for a few milliseconds while it refills.
    pub fn resync(&self) {
        let s = self.slots.lock().unwrap();
        for r in s.inputs.iter().flatten() { r.stats.resync(); }
        for (_, _, stats) in s.sink.iter().flatten().flat_map(|sl| sl.outs.iter()) { stats.resync(); }
        let t = &self.tick_stats;
        t.late.store(0, Ordering::Relaxed);
        t.max_behind.store(0, Ordering::Relaxed);
        t.max_work_us.store(0, Ordering::Relaxed);
    }

    /// The automatic re-sync: like `resync`, but does nothing (returns false) while anything is being recorded,
    /// because flushing the buffers would put a gap in the file.
    pub fn resync_if_idle(&self) -> bool {
        let recs = self.recs.lock().unwrap(); // held so a recording can't start in between
        if !recs.is_empty() { return false; }
        self.resync();
        true
    }

    pub fn sink_count(&self) -> usize { self.inner.lock().unwrap().sinks.len() }

    /// One past the highest channel id in use (bound for iterating channel meters).
    pub fn source_count(&self) -> usize {
        self.inner.lock().unwrap().chans.iter().rposition(|c| c.used).map_or(0, |i| i + 1)
    }
}

fn open_warning(e: String) -> String { format!("Couldn't open the output device yet. The cable is kept and it will be retried. ({e})") }

pub fn src(i: u32) -> SourceId { SourceId(i) }
pub fn sink(i: u32) -> SinkId { SinkId(i) }

#[cfg(test)]
mod tests {
    use super::*;

    fn engine() -> Engine { Engine::new(vec![], vec![SinkSpec::none()]).unwrap() }

    #[test]
    fn channels_nest_and_loops_are_rejected() {
        let e = engine();
        let (a, b, c) = (e.add_channel().unwrap(), e.add_channel().unwrap(), e.add_channel().unwrap());
        assert!(e.set_members(a, vec![], vec![b]).is_ok(), "a contains b");
        assert!(e.set_members(b, vec![], vec![c]).is_ok(), "b contains c");
        assert!(e.set_members(c, vec![], vec![a]).is_err(), "c containing a would loop");
        assert!(e.set_members(a, vec![], vec![a]).is_err(), "self-containment");
        assert!(e.set_members(a, vec![9], vec![]).is_err(), "unknown input");
    }

    #[test]
    fn removing_a_channel_detaches_it_from_containers() {
        let e = engine();
        let (a, b) = (e.add_channel().unwrap(), e.add_channel().unwrap());
        e.set_members(a, vec![], vec![b]).unwrap();
        e.remove_channel(b);
        // b is free again and can be re-created without being a member of a
        let b2 = e.add_channel().unwrap();
        assert_eq!(b, b2);
        assert!(e.set_members(b2, vec![], vec![a]).is_ok(), "no stale a->b edge, so b can now contain a");
    }

    #[test]
    fn cables_need_real_channels() {
        let e = engine();
        let bad = Command::SetCrosspoint { src: src(5), sink: sink(0), db: Some(0.0) };
        assert!(e.send(bad).is_err());
        let a = e.add_channel().unwrap();
        let ok = Command::SetCrosspoint { src: src(a), sink: sink(0), db: Some(0.0) };
        assert!(e.send(ok).is_ok(), "virtual-only output needs no device");
    }

    fn cable(e: &Engine, c: u32, db: Option<f32>) -> Result<Option<String>, String> {
        e.send(Command::SetCrosspoint { src: src(c), sink: sink(0), db })
    }

    #[test]
    fn a_device_that_wont_open_keeps_its_cable_and_is_retried() {
        let e = Engine::new(vec![], vec![SinkSpec::one("no-such-device".into())]).unwrap();
        let c = e.add_channel().unwrap();
        assert!(cable(&e, c, Some(0.0)).unwrap().is_some(), "applied, with a warning");
        assert!(e.inner.lock().unwrap().xp.contains(&(c as usize, 0)));
        e.refresh_streams();
        assert!(e.inner.lock().unwrap().xp.contains(&(c as usize, 0)));
        assert_eq!(e.inner.lock().unwrap().sink_failed[&0], ["no-such-device"]);
        assert!(e.set_sink_devices(0, vec!["other-missing".into()]).unwrap().is_some());
        assert_eq!(cable(&e, c, None).unwrap(), None);
        assert!(e.inner.lock().unwrap().sink_failed.is_empty());
    }

    /// Uses the real default playback device (it only ever plays silence); skipped on a machine without one.
    #[test]
    fn a_healthy_stream_survives_changes_while_another_device_is_unavailable() {
        let e = Engine::new(vec![], vec![SinkSpec::one("default".into())]).unwrap();
        let (a, b) = (e.add_channel().unwrap(), e.add_channel().unwrap());
        if cable(&e, a, Some(0.0)).unwrap().is_some() { eprintln!("skipped: no default playback device"); return; }
        let stats = |e: &Engine| e.slots.lock().unwrap().sink[0].as_ref().map(|s| s.outs.iter().map(|(_, _, st)| st.clone()).collect::<Vec<_>>()).unwrap();
        let first = stats(&e).remove(0);
        assert_eq!(e.set_sink_devices(0, vec!["default".into(), "no-such-device".into()]).unwrap(), None);
        cable(&e, b, Some(0.0)).unwrap();
        cable(&e, b, Some(-6.0)).unwrap();
        e.refresh_streams();
        let now = stats(&e);
        assert_eq!(now.len(), 1);
        assert!(Arc::ptr_eq(&first, &now[0]), "the stream was not reopened");
        e.set_sink_devices(0, vec!["no-such-device".into()]).unwrap();
        assert!(e.slots.lock().unwrap().sink[0].is_none(), "removed device is closed");
    }

    #[test]
    fn the_automatic_resync_waits_for_recordings_and_quitting_finishes_them() {
        let e = engine();
        let c = e.add_channel().unwrap() as usize;
        let path = std::env::temp_dir().join(format!("rr-quit-test-{}.wav", std::process::id()));
        e.start_recording(Side::Source, c, path.clone()).unwrap();
        assert!(!e.resync_if_idle(), "postponed while recording");
        std::thread::sleep(std::time::Duration::from_millis(200));
        e.stop_all_recordings();
        assert!(e.recordings().is_empty());
        assert!(e.resync_if_idle());
        let b = std::fs::read(&path).unwrap();
        let data = u32::from_le_bytes(b[40..44].try_into().unwrap()) as usize;
        assert!(data > 0 && b.len() == 44 + data, "header length matches the file");
        let _ = std::fs::remove_file(&path);
    }
}
