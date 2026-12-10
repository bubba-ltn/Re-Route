use crate::meters::Meters;
use crate::routing::{db_to_linear, SinkId, SourceId};
use std::sync::Arc;

pub const CHANNELS: usize = 2;
/// Per-sample smoothing coefficient to avoid zipper noise on gain changes.
const SMOOTH: f32 = 0.002;

#[derive(Clone, Copy, Debug)]
pub enum Command {
    /// `None` removes the cable.
    SetCrosspoint { src: SourceId, sink: SinkId, db: Option<f32> },
    SetSourceGain { src: SourceId, db: f32 },
    SetSourceMute { src: SourceId, mute: bool },
    SetSinkGain { sink: SinkId, db: f32 },
    SetSinkMute { sink: SinkId, mute: bool },
}

/// Control-thread side: send commands, read meters.
pub struct MixerHandle {
    tx: rtrb::Producer<Command>,
    pub meters: Arc<Meters>,
}

impl MixerHandle {
    /// Returns false if the queue is full (command dropped).
    pub fn send(&mut self, c: Command) -> bool { self.tx.push(c).is_ok() }
}

/// Audio-thread side. All buffers preallocated; `process` is allocation- and lock-free.
pub struct Mixer {
    rx: rtrb::Consumer<Command>,
    meters: Arc<Meters>,
    n_src: usize,
    n_sink: usize,
    // Target / current linear gains. Crosspoint matrix is src-major.
    xp_target: Vec<f32>,
    xp_cur: Vec<f32>,
    src_target: Vec<f32>,
    src_cur: Vec<f32>,
    sink_target: Vec<f32>,
    sink_cur: Vec<f32>,
    src_mute: Vec<bool>,
    sink_mute: Vec<bool>,
}

impl Mixer {
    pub fn new(max_sources: usize, max_sinks: usize) -> (Mixer, MixerHandle) {
        let (tx, rx) = rtrb::RingBuffer::new(1024);
        let meters = Arc::new(Meters::new(max_sources, max_sinks));
        let m = Mixer {
            rx,
            meters: meters.clone(),
            n_src: max_sources,
            n_sink: max_sinks,
            xp_target: vec![0.0; max_sources * max_sinks],
            xp_cur: vec![0.0; max_sources * max_sinks],
            src_target: vec![1.0; max_sources],
            src_cur: vec![1.0; max_sources],
            sink_target: vec![1.0; max_sinks],
            sink_cur: vec![1.0; max_sinks],
            src_mute: vec![false; max_sources],
            sink_mute: vec![false; max_sinks],
        };
        (m, MixerHandle { tx, meters })
    }

    fn apply(&mut self, c: Command) {
        match c {
            Command::SetCrosspoint { src, sink, db } => {
                let (s, k) = (src.0 as usize, sink.0 as usize);
                if s < self.n_src && k < self.n_sink {
                    self.xp_target[s * self.n_sink + k] = db.map_or(0.0, db_to_linear);
                }
            }
            Command::SetSourceGain { src, db } => if let Some(g) = self.src_target.get_mut(src.0 as usize) { *g = db_to_linear(db) },
            Command::SetSourceMute { src, mute } => if let Some(m) = self.src_mute.get_mut(src.0 as usize) { *m = mute },
            Command::SetSinkGain { sink, db } => if let Some(g) = self.sink_target.get_mut(sink.0 as usize) { *g = db_to_linear(db) },
            Command::SetSinkMute { sink, mute } => if let Some(m) = self.sink_mute.get_mut(sink.0 as usize) { *m = mute },
        }
    }

    /// Mix one block. `inputs[i]` / `outputs[k]` are interleaved stereo; the frame count is
    /// taken from the first output. Missing inputs are treated as silence. Outputs are overwritten.
    pub fn process(&mut self, inputs: &[&[f32]], outputs: &mut [&mut [f32]]) {
        let frames = outputs.first().map_or(0, |o| o.len() / CHANNELS);
        self.process_n(frames, inputs, outputs);
    }

    /// Like [`process`], but over preallocated buffers of at least `frames * CHANNELS` samples,
    /// so the caller never has to build slice lists on the audio thread.
    pub fn process_n<I: AsRef<[f32]>, O: AsMut<[f32]>>(&mut self, frames: usize, inputs: &[I], outputs: &mut [O]) {
        while let Ok(c) = self.rx.pop() { self.apply(c); }
        let n = frames * CHANNELS;
        let n_sink = self.n_sink;

        for out in outputs.iter_mut().take(n_sink) { out.as_mut()[..n].fill(0.0); }

        for (s, input) in inputs.iter().enumerate().take(self.n_src) {
            let input = &input.as_ref()[..n];
            let mut peak = 0.0f32;
            for &x in input.iter() { peak = peak.max(x.abs()); }
            let src_gain_t = if self.src_mute[s] { 0.0 } else { self.src_target[s] };
            self.meters.push_source(s, peak * self.src_cur[s]);

            for (k, out) in outputs.iter_mut().enumerate().take(n_sink) {
                let out = &mut out.as_mut()[..n];
                let idx = s * n_sink + k;
                let xp_t = self.xp_target[idx];
                if xp_t == 0.0 && self.xp_cur[idx] < 1e-6 { self.xp_cur[idx] = 0.0; continue; }
                let mut sg = self.src_cur[s];
                let mut xg = self.xp_cur[idx];
                for f in 0..frames {
                    sg += (src_gain_t - sg) * SMOOTH;
                    xg += (xp_t - xg) * SMOOTH;
                    let g = sg * xg;
                    for c in 0..CHANNELS {
                        out[f * CHANNELS + c] += input[f * CHANNELS + c] * g;
                    }
                }
                self.xp_cur[idx] = xg;
            }
            // Advance source gain once per source.
            let mut sg = self.src_cur[s];
            for _ in 0..frames { sg += (src_gain_t - sg) * SMOOTH; }
            self.src_cur[s] = sg;
        }

        for (k, out) in outputs.iter_mut().enumerate().take(n_sink) {
            let out = &mut out.as_mut()[..n];
            let gt = if self.sink_mute[k] { 0.0 } else { self.sink_target[k] };
            let mut g = self.sink_cur[k];
            let (mut peak, mut raw) = (0.0f32, 0.0f32);
            for frame in out.chunks_exact_mut(CHANNELS) {
                g += (gt - g) * SMOOTH;
                for x in frame.iter_mut() { raw = raw.max(x.abs()); *x *= g; peak = peak.max(x.abs()); }
            }
            self.sink_cur[k] = g;
            // The meter shows the level the output would have at its fader even while muted (so a muted output still "lives").
            self.meters.push_sink(k, peak.max(raw * self.sink_target[k]));
        }
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::routing::linear_to_db;

    const N: usize = 4800 * CHANNELS;

    fn run(m: &mut Mixer, ins: &[Vec<f32>], n_out: usize, blocks: usize) -> Vec<Vec<f32>> {
        let mut outs = vec![vec![0.0; N]; n_out];
        for _ in 0..blocks {
            let refs: Vec<&[f32]> = ins.iter().map(|v| v.as_slice()).collect();
            let mut mrefs: Vec<&mut [f32]> = outs.iter_mut().map(|v| v.as_mut_slice()).collect();
            m.process(&refs, &mut mrefs);
        }
        outs
    }
    fn tail(v: &[f32]) -> f32 { v[v.len() - 1] }

    #[test]
    fn unrouted_is_silent() {
        let (mut m, _h) = Mixer::new(2, 2);
        let outs = run(&mut m, &[vec![0.5; N], vec![0.5; N]], 2, 2);
        assert!(outs[0].iter().all(|&x| x == 0.0));
    }

    #[test]
    fn unity_cable_passes_signal_and_sums() {
        let (mut m, mut h) = Mixer::new(2, 2);
        h.send(Command::SetCrosspoint { src: SourceId(0), sink: SinkId(0), db: Some(0.0) });
        h.send(Command::SetCrosspoint { src: SourceId(1), sink: SinkId(0), db: Some(0.0) });
        let outs = run(&mut m, &[vec![0.25; N], vec![0.25; N]], 2, 4);
        assert!((tail(&outs[0]) - 0.5).abs() < 1e-3);
        assert!(outs[1].iter().all(|&x| x == 0.0), "sink 1 has no cables");
    }

    #[test]
    fn gain_and_mute() {
        let (mut m, mut h) = Mixer::new(1, 1);
        h.send(Command::SetCrosspoint { src: SourceId(0), sink: SinkId(0), db: Some(-6.0) });
        let outs = run(&mut m, &[vec![1.0; N]], 1, 4);
        assert!((tail(&outs[0]) - db_to_linear(-6.0)).abs() < 1e-3);
        h.send(Command::SetSourceMute { src: SourceId(0), mute: true });
        let outs = run(&mut m, &[vec![1.0; N]], 1, 4);
        assert!(tail(&outs[0]).abs() < 1e-3);
    }

    #[test]
    fn a_muted_sink_still_meters() {
        let (mut m, mut h) = Mixer::new(1, 1);
        h.send(Command::SetCrosspoint { src: SourceId(0), sink: SinkId(0), db: Some(0.0) });
        h.send(Command::SetSinkMute { sink: SinkId(0), mute: true });
        let outs = run(&mut m, &[vec![0.5; N]], 1, 40);
        assert!(tail(&outs[0]).abs() < 1e-3, "audio is silent");
        assert!(h.meters.take_sink(0) > 0.4, "but the meter still shows the level");
    }

    #[test]
    fn meters_report_and_reset() {
        let (mut m, mut h) = Mixer::new(1, 1);
        h.send(Command::SetCrosspoint { src: SourceId(0), sink: SinkId(0), db: Some(0.0) });
        run(&mut m, &[vec![0.5; N]], 1, 4);
        let p = h.meters.take_sink(0);
        assert!(linear_to_db(p) > -7.0 && p <= 0.51);
        assert_eq!(h.meters.take_sink(0), 0.0);
    }
}
