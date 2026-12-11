//! Built-in effects for a voice/stream chain: noise suppression, noise gate, EQ, compressor, limiter.
//!
//! Every effect runs on interleaved stereo `f32` at the engine rate (48 kHz), never allocates or locks in
//! `process`, and reads its settings from lock-free [`Params`] so the UI can turn knobs while audio plays.

use crate::Effect;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

pub const SAMPLE_RATE: f32 = 48_000.0;

/// One adjustable setting.
#[derive(Debug, Clone, Copy)]
pub struct ParamSpec {
    pub key: &'static str,
    pub label: &'static str,
    pub min: f32,
    pub max: f32,
    pub default: f32,
    pub unit: &'static str,
}
const fn p(key: &'static str, label: &'static str, min: f32, max: f32, default: f32, unit: &'static str) -> ParamSpec {
    ParamSpec { key, label, min, max, default, unit }
}

/// Settings shared between the UI (writes) and the audio thread (reads).
pub struct Params {
    pub specs: &'static [ParamSpec],
    vals: Vec<AtomicU32>,
}
impl Params {
    pub fn new(specs: &'static [ParamSpec]) -> Arc<Self> {
        Arc::new(Self { specs, vals: specs.iter().map(|s| AtomicU32::new(s.default.to_bits())).collect() })
    }
    #[inline]
    pub fn get(&self, i: usize) -> f32 { f32::from_bits(self.vals[i].load(Ordering::Relaxed)) }
    pub fn set(&self, i: usize, v: f32) {
        let s = &self.specs[i];
        self.vals[i].store(v.clamp(s.min, s.max).to_bits(), Ordering::Relaxed);
    }
    /// Set by key; false if there is no such setting.
    pub fn set_key(&self, key: &str, v: f32) -> bool {
        match self.specs.iter().position(|s| s.key == key) { Some(i) => { self.set(i, v); true } None => false }
    }
    pub fn values(&self) -> Vec<(&'static str, f32)> { self.specs.iter().enumerate().map(|(i, s)| (s.key, self.get(i))).collect() }
}

/// The built-in effect kinds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind { Denoise, Gate, Eq, Compressor, Limiter }

impl Kind {
    pub fn parse(s: &str) -> Option<Kind> {
        Some(match s { "denoise" => Kind::Denoise, "gate" => Kind::Gate, "eq" => Kind::Eq, "compressor" => Kind::Compressor, "limiter" => Kind::Limiter, _ => return None })
    }
    pub fn key(self) -> &'static str {
        match self { Kind::Denoise => "denoise", Kind::Gate => "gate", Kind::Eq => "eq", Kind::Compressor => "compressor", Kind::Limiter => "limiter" }
    }
    pub fn name(self) -> &'static str {
        match self { Kind::Denoise => "Noise suppression", Kind::Gate => "Noise gate", Kind::Eq => "EQ", Kind::Compressor => "Compressor", Kind::Limiter => "Limiter" }
    }
    pub fn specs(self) -> &'static [ParamSpec] {
        match self { Kind::Denoise => DENOISE, Kind::Gate => GATE, Kind::Eq => EQ, Kind::Compressor => COMP, Kind::Limiter => LIMIT }
    }
}

static DENOISE: &[ParamSpec] = &[p("strength", "Strength", 0.0, 100.0, 100.0, "%")];
static GATE: &[ParamSpec] = &[
    p("threshold", "Threshold", -80.0, 0.0, -50.0, "dB"),
    p("attack", "Attack", 1.0, 50.0, 5.0, "ms"),
    p("release", "Release", 20.0, 1000.0, 200.0, "ms"),
    p("floor", "Reduction", -80.0, 0.0, -60.0, "dB"),
];
static EQ: &[ParamSpec] = &[
    p("low", "Low (120 Hz)", -12.0, 12.0, 0.0, "dB"),
    p("mid", "Mid", -12.0, 12.0, 0.0, "dB"),
    p("midfreq", "Mid frequency", 200.0, 5000.0, 1500.0, "Hz"),
    p("high", "High (8 kHz)", -12.0, 12.0, 0.0, "dB"),
];
static COMP: &[ParamSpec] = &[
    p("threshold", "Threshold", -60.0, 0.0, -18.0, "dB"),
    p("ratio", "Ratio", 1.0, 20.0, 3.0, ":1"),
    p("attack", "Attack", 1.0, 100.0, 10.0, "ms"),
    p("release", "Release", 20.0, 1000.0, 150.0, "ms"),
    p("makeup", "Makeup gain", 0.0, 24.0, 4.0, "dB"),
];
static LIMIT: &[ParamSpec] = &[
    p("ceiling", "Ceiling", -12.0, 0.0, -1.0, "dB"),
    p("release", "Release", 10.0, 500.0, 80.0, "ms"),
];

/// Create a built-in effect and the handle that tunes it.
pub fn create(kind: Kind) -> (Box<dyn Effect>, Arc<Params>) {
    let params = Params::new(kind.specs());
    let fx: Box<dyn Effect> = match kind {
        Kind::Denoise => Box::new(Denoise::new(params.clone())),
        Kind::Gate => Box::new(Gate::new(params.clone())),
        Kind::Eq => Box::new(Eq::new(params.clone())),
        Kind::Compressor => Box::new(Compressor::new(params.clone())),
        Kind::Limiter => Box::new(Limiter::new(params.clone())),
    };
    (fx, params)
}

#[inline]
fn db_lin(db: f32) -> f32 { 10f32.powf(db / 20.0) }
#[inline]
fn lin_db(x: f32) -> f32 { 20.0 * x.max(1e-9).log10() }
/// One-pole smoothing coefficient for a time constant in ms.
#[inline]
fn coef(ms: f32) -> f32 { (-1.0 / (ms.max(0.01) * 0.001 * SAMPLE_RATE)).exp() }

// ---------------------------------------------------------------- noise suppression (RNNoise)

const FRAME: usize = nnnoiseless::FRAME_SIZE; // 480 samples = 10 ms at 48 kHz

struct DenoiseChan {
    state: Box<nnnoiseless::DenoiseState<'static>>,
    inp: [f32; FRAME],
    n: usize,
    out: VecDeque<f32>,
    dry: VecDeque<f32>,
    scratch: [f32; FRAME],
}
impl DenoiseChan {
    fn new() -> Self {
        // Pre-fill one frame of silence so there is always something to read: this is the 10 ms of delay.
        let mut out = VecDeque::with_capacity(FRAME * 4);
        let mut dry = VecDeque::with_capacity(FRAME * 4);
        out.extend(std::iter::repeat(0.0).take(FRAME));
        dry.extend(std::iter::repeat(0.0).take(FRAME));
        Self { state: nnnoiseless::DenoiseState::new(), inp: [0.0; FRAME], n: 0, out, dry, scratch: [0.0; FRAME] }
    }
    #[inline]
    fn push(&mut self, x: f32, strength: f32) -> f32 {
        self.inp[self.n] = x * 32768.0; // RNNoise works in 16-bit units
        self.dry.push_back(x);
        self.n += 1;
        if self.n == FRAME {
            self.state.process_frame(&mut self.scratch, &self.inp);
            for v in self.scratch.iter() { self.out.push_back(v / 32768.0); }
            self.n = 0;
        }
        let wet = self.out.pop_front().unwrap_or(0.0);
        let dry = self.dry.pop_front().unwrap_or(0.0);
        dry + (wet - dry) * strength
    }
}

/// RNNoise-based noise suppression (keyboard, fans, hiss). Adds 10 ms of delay.
pub struct Denoise { params: Arc<Params>, ch: [DenoiseChan; 2] }
impl Denoise { fn new(params: Arc<Params>) -> Self { Self { params, ch: [DenoiseChan::new(), DenoiseChan::new()] } } }
impl Effect for Denoise {
    fn process(&mut self, buf: &mut [f32]) {
        let strength = self.params.get(0) / 100.0;
        for f in buf.chunks_exact_mut(2) {
            f[0] = self.ch[0].push(f[0], strength);
            f[1] = self.ch[1].push(f[1], strength);
        }
    }
}

// ---------------------------------------------------------------- noise gate

pub struct Gate { params: Arc<Params>, det: f32, gain: f32, open: bool }
impl Gate { fn new(params: Arc<Params>) -> Self { Self { params, det: 0.0, gain: 0.0, open: false } } }
impl Effect for Gate {
    fn process(&mut self, buf: &mut [f32]) {
        let thr = db_lin(self.params.get(0));
        let close_thr = thr * 0.7; // hysteresis (about 3 dB) so it doesn't chatter around the threshold
        let a_att = coef(self.params.get(1));
        let a_rel = coef(self.params.get(2));
        let floor = db_lin(self.params.get(3));
        let det_rel = coef(40.0);
        for f in buf.chunks_exact_mut(2) {
            let level = f[0].abs().max(f[1].abs());
            self.det = if level > self.det { level } else { level + (self.det - level) * det_rel };
            if self.open { if self.det < close_thr { self.open = false; } } else if self.det > thr { self.open = true; }
            let target = if self.open { 1.0 } else { floor };
            let a = if target > self.gain { a_att } else { a_rel };
            self.gain = target + (self.gain - target) * a;
            f[0] *= self.gain;
            f[1] *= self.gain;
        }
    }
}

// ---------------------------------------------------------------- EQ (low shelf, mid peak, high shelf)

#[derive(Clone, Copy, Default)]
struct Bq { b0: f32, b1: f32, b2: f32, a1: f32, a2: f32, z1: [f32; 2], z2: [f32; 2] }
impl Bq {
    fn set(&mut self, b0: f32, b1: f32, b2: f32, a0: f32, a1: f32, a2: f32) {
        self.b0 = b0 / a0; self.b1 = b1 / a0; self.b2 = b2 / a0; self.a1 = a1 / a0; self.a2 = a2 / a0;
    }
    fn identity() -> Self { Self { b0: 1.0, ..Default::default() } }
    fn peak(&mut self, f: f32, gain_db: f32, q: f32) {
        let a = 10f32.powf(gain_db / 40.0);
        let w = 2.0 * std::f32::consts::PI * f / SAMPLE_RATE;
        let (s, c) = w.sin_cos();
        let al = s / (2.0 * q);
        self.set(1.0 + al * a, -2.0 * c, 1.0 - al * a, 1.0 + al / a, -2.0 * c, 1.0 - al / a);
    }
    fn shelf(&mut self, f: f32, gain_db: f32, high: bool) {
        let a = 10f32.powf(gain_db / 40.0);
        let w = 2.0 * std::f32::consts::PI * f / SAMPLE_RATE;
        let (s, c) = w.sin_cos();
        let al = s / 2.0 * 2f32.sqrt(); // shelf slope 1
        let tsa = 2.0 * a.sqrt() * al;
        if high {
            self.set(a * ((a + 1.0) + (a - 1.0) * c + tsa), -2.0 * a * ((a - 1.0) + (a + 1.0) * c), a * ((a + 1.0) + (a - 1.0) * c - tsa),
                     (a + 1.0) - (a - 1.0) * c + tsa, 2.0 * ((a - 1.0) - (a + 1.0) * c), (a + 1.0) - (a - 1.0) * c - tsa);
        } else {
            self.set(a * ((a + 1.0) - (a - 1.0) * c + tsa), 2.0 * a * ((a - 1.0) - (a + 1.0) * c), a * ((a + 1.0) - (a - 1.0) * c - tsa),
                     (a + 1.0) + (a - 1.0) * c + tsa, -2.0 * ((a - 1.0) + (a + 1.0) * c), (a + 1.0) + (a - 1.0) * c - tsa);
        }
    }
    #[inline]
    fn run(&mut self, ch: usize, x: f32) -> f32 {
        let y = self.b0 * x + self.z1[ch];
        self.z1[ch] = self.b1 * x - self.a1 * y + self.z2[ch];
        self.z2[ch] = self.b2 * x - self.a2 * y;
        y
    }
}

pub struct Eq { params: Arc<Params>, low: Bq, mid: Bq, high: Bq, last: [f32; 4] }
impl Eq {
    fn new(params: Arc<Params>) -> Self { Self { params, low: Bq::identity(), mid: Bq::identity(), high: Bq::identity(), last: [f32::NAN; 4] } }
}
impl Effect for Eq {
    fn process(&mut self, buf: &mut [f32]) {
        let now = [self.params.get(0), self.params.get(1), self.params.get(2), self.params.get(3)];
        if now != self.last {
            if now[0] != self.last[0] { self.low.shelf(120.0, now[0], false); }
            if now[1] != self.last[1] || now[2] != self.last[2] { self.mid.peak(now[2], now[1], 1.0); }
            if now[3] != self.last[3] { self.high.shelf(8000.0, now[3], true); }
            self.last = now;
        }
        for f in buf.chunks_exact_mut(2) {
            for ch in 0..2 {
                let x = self.low.run(ch, f[ch]);
                let x = self.mid.run(ch, x);
                f[ch] = self.high.run(ch, x);
            }
        }
    }
}

// ---------------------------------------------------------------- compressor

pub struct Compressor { params: Arc<Params>, env_db: f32 }
impl Compressor { fn new(params: Arc<Params>) -> Self { Self { params, env_db: 0.0 } } }
impl Effect for Compressor {
    fn process(&mut self, buf: &mut [f32]) {
        let thr = self.params.get(0);
        let ratio = self.params.get(1);
        let a_att = coef(self.params.get(2));
        let a_rel = coef(self.params.get(3));
        let makeup = db_lin(self.params.get(4));
        const KNEE: f32 = 6.0;
        for f in buf.chunks_exact_mut(2) {
            let lvl = lin_db(f[0].abs().max(f[1].abs()));
            // gain computer with a soft knee: how many dB over the threshold we are, scaled by (1 - 1/ratio)
            let over = lvl - thr;
            let red = if over <= -KNEE / 2.0 { 0.0 } else if over >= KNEE / 2.0 { over * (1.0 - 1.0 / ratio) } else {
                let x = over + KNEE / 2.0; (1.0 - 1.0 / ratio) * x * x / (2.0 * KNEE)
            };
            // smooth the reduction: attack when it grows, release when it shrinks
            let a = if red > self.env_db { a_att } else { a_rel };
            self.env_db = red + (self.env_db - red) * a;
            let g = db_lin(-self.env_db) * makeup;
            f[0] *= g;
            f[1] *= g;
        }
    }
}

// ---------------------------------------------------------------- limiter

pub struct Limiter { params: Arc<Params>, gain: f32 }
impl Limiter { fn new(params: Arc<Params>) -> Self { Self { params, gain: 1.0 } } }
impl Effect for Limiter {
    fn process(&mut self, buf: &mut [f32]) {
        let ceil = db_lin(self.params.get(0));
        let a_rel = coef(self.params.get(1));
        for f in buf.chunks_exact_mut(2) {
            let peak = f[0].abs().max(f[1].abs());
            let need = if peak > ceil { ceil / peak } else { 1.0 };
            // instant attack, smooth release
            self.gain = if need < self.gain { need } else { need + (self.gain - need) * a_rel };
            f[0] = (f[0] * self.gain).clamp(-ceil, ceil);
            f[1] = (f[1] * self.gain).clamp(-ceil, ceil);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(freq: f32, amp: f32, frames: usize) -> Vec<f32> {
        (0..frames).flat_map(|i| { let v = amp * (2.0 * std::f32::consts::PI * freq * i as f32 / SAMPLE_RATE).sin(); [v, v] }).collect()
    }
    fn rms(b: &[f32]) -> f32 { (b.iter().map(|x| x * x).sum::<f32>() / b.len() as f32).sqrt() }
    fn run(fx: &mut dyn Effect, buf: &mut [f32]) { for c in buf.chunks_mut(480) { fx.process(c); } }

    #[test]
    fn gate_closes_on_quiet_and_opens_on_loud() {
        let (mut g, _) = create(Kind::Gate);
        let mut quiet = sine(300.0, 0.001, 48_000); // -60 dB, below the -50 dB threshold
        run(g.as_mut(), &mut quiet);
        assert!(rms(&quiet[quiet.len() / 2..]) < 0.0001, "quiet signal is gated");
        let mut loud = sine(300.0, 0.3, 48_000);
        run(g.as_mut(), &mut loud);
        assert!((rms(&loud[loud.len() / 2..]) - 0.3 / 2f32.sqrt()).abs() < 0.01, "loud signal passes");
    }

    #[test]
    fn compressor_reduces_a_loud_signal_by_the_expected_amount() {
        let (mut c, params) = create(Kind::Compressor);
        params.set_key("makeup", 0.0);
        // threshold -18 dB, ratio 3: a -6 dB sine peak is 12 dB over -> 8 dB of reduction
        let mut buf = sine(440.0, db_lin(-6.0), 48_000);
        run(c.as_mut(), &mut buf);
        let out_db = lin_db(rms(&buf[buf.len() / 2..]) * 2f32.sqrt());
        assert!((out_db - (-14.0)).abs() < 1.0, "expected about -14 dB, got {out_db}");
        // below the threshold nothing changes
        let (mut c2, p2) = create(Kind::Compressor);
        p2.set_key("makeup", 0.0);
        let mut quiet = sine(440.0, db_lin(-30.0), 48_000);
        run(c2.as_mut(), &mut quiet);
        assert!((lin_db(rms(&quiet[quiet.len() / 2..]) * 2f32.sqrt()) - (-30.0)).abs() < 0.3);
    }

    #[test]
    fn eq_boosts_and_cuts_where_asked() {
        let (mut e, params) = create(Kind::Eq);
        params.set_key("mid", 9.0);
        params.set_key("midfreq", 1500.0);
        let mut at = sine(1500.0, 0.1, 48_000);
        run(e.as_mut(), &mut at);
        let gain = lin_db(rms(&at[at.len() / 2..]) / rms(&sine(1500.0, 0.1, 4800)));
        assert!((gain - 9.0).abs() < 0.7, "mid boost ~9 dB at its centre, got {gain}");
        let (mut e2, p2) = create(Kind::Eq);
        p2.set_key("low", -9.0);
        let mut low = sine(40.0, 0.1, 48_000);
        run(e2.as_mut(), &mut low);
        assert!(lin_db(rms(&low[low.len() / 2..]) / rms(&sine(40.0, 0.1, 4800))) < -6.0, "low shelf cut");
        let mut hi = sine(1500.0, 0.1, 48_000);
        run(e2.as_mut(), &mut hi);
        assert!(lin_db(rms(&hi[hi.len() / 2..]) / rms(&sine(1500.0, 0.1, 4800))).abs() < 0.7, "mid untouched by the low shelf");
    }

    #[test]
    fn limiter_never_exceeds_its_ceiling() {
        let (mut l, params) = create(Kind::Limiter);
        params.set_key("ceiling", -6.0);
        let mut buf = sine(200.0, 1.5, 48_000);
        run(l.as_mut(), &mut buf);
        let max = buf.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(max <= db_lin(-6.0) + 1e-4, "peak {max}");
        assert!(max > db_lin(-6.0) * 0.95, "but doesn't squash far below the ceiling");
    }

    /// Speech-like test signal (voiced harmonics with formants, 333 ms on / 333 ms off) over steady hiss.
    fn speech_with_hiss(secs: usize) -> Vec<f32> {
        let sr = SAMPLE_RATE as usize;
        let mut seed = 777u32;
        let mut buf = Vec::new();
        for i in 0..sr * secs {
            let t = i as f32 / sr as f32;
            let on = ((t * 3.0) as usize) % 2 == 0;
            let f0 = 140.0 + 20.0 * (2.0 * std::f32::consts::PI * 2.0 * t).sin();
            let mut v = 0.0;
            if on {
                for h in 1..=20 {
                    let fh = f0 * h as f32;
                    let formant = (-((fh - 700.0) / 400.0).powi(2)).exp() + 0.6 * (-((fh - 1800.0) / 600.0).powi(2)).exp();
                    v += formant / h as f32 * (2.0 * std::f32::consts::PI * fh * t).sin();
                }
                v *= 0.25;
            }
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let n = ((seed >> 8) as f32 / 8_388_608.0 - 1.0) * 0.02;
            buf.push(v + n);
            buf.push(v + n);
        }
        buf
    }

    #[test]
    fn denoise_keeps_speech_and_cuts_the_hiss_between_words() {
        let (mut d, _) = create(Kind::Denoise);
        let orig = speech_with_hiss(6);
        let mut buf = orig.clone();
        run(d.as_mut(), &mut buf);
        let sr = SAMPLE_RATE as usize;
        let (mut sp_i, mut sp_o, mut ga_i, mut ga_o) = (vec![], vec![], vec![], vec![]);
        for i in sr..sr * 6 {
            let t = i as f32 / sr as f32;
            let phase = (t * 3.0).fract();
            if phase < 0.25 || phase > 0.9 { continue; } // skip the edges of each segment
            let on = ((t * 3.0) as usize) % 2 == 0;
            let (inp, out) = (orig[(i - 480) * 2], buf[i * 2]); // compare against the input 10 ms earlier
            if on { sp_i.push(inp); sp_o.push(out); } else { ga_i.push(inp); ga_o.push(out); }
        }
        let speech_db = lin_db(rms(&sp_o) / rms(&sp_i));
        let gap_db = lin_db(rms(&ga_o) / rms(&ga_i));
        assert!(speech_db > -4.0, "speech preserved, got {speech_db} dB");
        assert!(gap_db < -12.0, "hiss between words cut by more than 12 dB, got {gap_db} dB");
    }

    #[test]
    fn denoise_at_zero_strength_is_the_dry_signal_ten_ms_late() {
        let (mut d0, p0) = create(Kind::Denoise);
        p0.set_key("strength", 0.0);
        let orig = speech_with_hiss(1);
        let mut buf0 = orig.clone();
        run(d0.as_mut(), &mut buf0);
        let delay = 480 * 2;
        assert!(buf0[delay..].iter().zip(orig.iter()).all(|(a, b)| (a - b).abs() < 1e-6));
    }

    #[test]
    fn params_clamp_and_report() {
        let (_, p) = create(Kind::Gate);
        assert!(p.set_key("threshold", -500.0));
        assert_eq!(p.values()[0], ("threshold", -80.0));
        assert!(!p.set_key("nope", 1.0));
    }
}


// ---------------------------------------------------------------- ducking

/// "Lower this channel while another one is loud" (music under a microphone).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DuckCfg {
    /// The channel to listen to (engine channel index).
    pub trigger: usize,
    /// Ducking starts when the trigger's level goes above this.
    pub threshold_db: f32,
    /// How far to lower the channel while ducked (a negative number of dB).
    pub reduction_db: f32,
    pub attack_ms: f32,
    pub release_ms: f32,
}

/// Follows the trigger level block by block and returns the gain to apply across each block.
#[derive(Debug, Clone)]
pub struct Ducker { pub cfg: DuckCfg, gain: f32, hold_ms_left: f32 }

/// How long ducking stays on after the trigger drops below the threshold, so speech pauses between words don't pump the music.
const DUCK_HOLD_MS: f32 = 250.0;

impl Ducker {
    pub fn new(cfg: DuckCfg) -> Self { Self { cfg, gain: 1.0, hold_ms_left: 0.0 } }
    /// `trigger_peak` is the trigger's linear peak over the last block; `block_ms` the block length.
    /// Returns (gain at the start of the block, gain at its end) for a linear ramp.
    pub fn block(&mut self, trigger_peak: f32, block_ms: f32) -> (f32, f32) {
        let c = &self.cfg;
        if lin_db(trigger_peak) > c.threshold_db { self.hold_ms_left = DUCK_HOLD_MS; } else { self.hold_ms_left = (self.hold_ms_left - block_ms).max(0.0); }
        let target = if self.hold_ms_left > 0.0 { db_lin(c.reduction_db.min(0.0)) } else { 1.0 };
        let ms = if target < self.gain { c.attack_ms } else { c.release_ms };
        let a = (-block_ms / ms.max(0.1)).exp();
        let start = self.gain;
        self.gain = target + (self.gain - target) * a;
        (start, self.gain)
    }
}

#[cfg(test)]
mod duck_tests {
    use super::*;
    fn cfg() -> DuckCfg { DuckCfg { trigger: 0, threshold_db: -40.0, reduction_db: -12.0, attack_ms: 20.0, release_ms: 400.0 } }

    #[test]
    fn ducks_while_the_trigger_is_loud_and_recovers_after_a_hold() {
        let mut d = Ducker::new(cfg());
        let mut g = 1.0;
        for _ in 0..400 { g = d.block(0.2, 5.0).1; } // 2 s of speech
        assert!((lin_db(g) - (-12.0)).abs() < 0.3, "settles at the reduction, got {} dB", lin_db(g));
        // speech stops: held for 250 ms, then released over ~400 ms
        for _ in 0..40 { g = d.block(0.0, 5.0).1; } // 200 ms: still held
        assert!(lin_db(g) < -11.0, "still ducked during the hold, got {}", lin_db(g));
        for _ in 0..600 { g = d.block(0.0, 5.0).1; } // 3 s later
        assert!(lin_db(g) > -0.2, "back to unity, got {}", lin_db(g));
    }

    #[test]
    fn quiet_triggers_never_duck_and_attack_is_faster_than_release() {
        let mut d = Ducker::new(cfg());
        for _ in 0..200 { assert_eq!(d.block(0.001, 5.0).1, 1.0); } // -60 dB, below the -40 threshold
        let mut a = Ducker::new(cfg());
        let mut n_attack = 0;
        while lin_db(a.block(0.5, 5.0).1) > -11.0 { n_attack += 1; if n_attack > 1000 { break; } }
        let mut r = Ducker::new(cfg());
        for _ in 0..300 { r.block(0.5, 5.0); }
        for _ in 0..60 { r.block(0.0, 5.0); } // past the hold
        let mut n_release = 0;
        while lin_db(r.block(0.0, 5.0).1) < -1.0 { n_release += 1; if n_release > 2000 { break; } }
        assert!(n_attack < n_release, "attack {n_attack} blocks, release {n_release} blocks");
    }

    #[test]
    fn the_ramp_is_continuous_between_blocks() {
        let mut d = Ducker::new(cfg());
        let mut prev_end = 1.0;
        for i in 0..100 { let (s, e) = d.block(if i % 10 < 5 { 0.3 } else { 0.0 }, 5.0); assert!((s - prev_end).abs() < 1e-6); prev_end = e; }
    }
}
