//! SPSC sample rings between independently clocked threads, with drift compensation.

use rtrb::{Consumer, Producer};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

/// Health counters for one ring (all monotonically increasing).
#[derive(Default)]
pub struct RingStats {
    /// Times the reader ran dry and had to output silence (each one is an audible dropout).
    pub underruns: AtomicU32,
    /// Blocks stretched/squeezed by one frame for clock-drift correction (harmless; high counts = drifting clocks).
    pub corrections: AtomicU32,
    /// Times the ring was far too full and was trimmed.
    pub trims: AtomicU32,
    /// Packets the producer had to drop because the ring was full.
    pub drops: AtomicU32,
}

/// Push as much of `data` as fits atomically; drops the whole slice if the ring is full.
pub fn push_slice(p: &mut Producer<f32>, data: &[f32], stats: &RingStats) {
    if let Ok(mut c) = p.write_chunk(data.len()) {
        let (a, b) = c.as_mut_slices();
        let n = a.len();
        a.copy_from_slice(&data[..n]);
        b.copy_from_slice(&data[n..]);
        c.commit_all();
    } else {
        stats.drops.fetch_add(1, Ordering::Relaxed);
    }
}

/// Reads fixed-size blocks from a ring whose producer runs on a different clock.
/// Keeps the fill level near `target` by stretching/squeezing a block by one frame
/// (linear interpolation) when the level leaves the `target ± band` window.
pub struct AdaptiveReader {
    cons: Consumer<f32>,
    primed: bool,
    scratch: Vec<f32>,
    pub stats: Arc<RingStats>,
}

impl AdaptiveReader {
    pub fn new(cons: Consumer<f32>, stats: Arc<RingStats>) -> Self {
        Self { cons, primed: false, scratch: vec![0.0; 2 * 16384], stats }
    }

    /// Fill `out` (interleaved stereo). `target`/`band` are in frames. Outputs silence while
    /// (re)priming or on underrun.
    pub fn pull(&mut self, out: &mut [f32], target: usize, band: usize) {
        let n = out.len() / 2;
        let mut level = self.cons.slots() / 2;
        if !self.primed {
            if level >= target { self.primed = true } else { out.fill(0.0); return }
        }
        if level < n || n == 0 {
            self.primed = false;
            self.stats.underruns.fetch_add(1, Ordering::Relaxed);
            out.fill(0.0);
            return;
        }
        // Far too full (e.g. after a stall): discard down to target.
        let limit = target + 4 * band.max(n);
        if level > limit {
            let skip = (level - target) * 2;
            if let Ok(c) = self.cons.read_chunk(skip) { c.commit_all(); }
            level = target;
            self.stats.trims.fetch_add(1, Ordering::Relaxed);
        }
        let d: isize = if level > target + band { 1 } else if level + band < target { -1 } else { 0 };
        let mut inn = (n as isize + d) as usize;
        if inn > level || inn * 2 > self.scratch.len() || n < 2 { inn = n; }
        if inn != n { self.stats.corrections.fetch_add(1, Ordering::Relaxed); }

        let Ok(c) = self.cons.read_chunk(inn * 2) else { out.fill(0.0); return };
        let (a, b) = c.as_slices();
        self.scratch[..a.len()].copy_from_slice(a);
        self.scratch[a.len()..a.len() + b.len()].copy_from_slice(b);
        c.commit_all();

        let s = &self.scratch;
        if inn == n {
            out.copy_from_slice(&s[..n * 2]);
        } else {
            let step = (inn - 1) as f32 / (n - 1) as f32;
            for i in 0..n {
                let pos = i as f32 * step;
                let i0 = pos as usize;
                let fr = pos - i0 as f32;
                let i1 = (i0 + 1).min(inn - 1);
                for ch in 0..2 {
                    out[i * 2 + ch] = s[i0 * 2 + ch] * (1.0 - fr) + s[i1 * 2 + ch] * fr;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn primes_then_passes_audio() {
        let (mut p, c) = rtrb::RingBuffer::new(8192);
        let mut r = AdaptiveReader::new(c, Default::default());
        let mut out = vec![1.0f32; 480];
        r.pull(&mut out, 720, 480);
        assert!(out.iter().all(|&x| x == 0.0), "silent until primed");
        push_slice(&mut p, &vec![0.5; 2 * 1000], &RingStats::default());
        r.pull(&mut out, 720, 480);
        assert!(out.iter().all(|&x| (x - 0.5).abs() < 1e-6));
    }

    #[test]
    fn underrun_re_primes() {
        let (mut p, c) = rtrb::RingBuffer::new(8192);
        let mut r = AdaptiveReader::new(c, Default::default());
        push_slice(&mut p, &vec![0.5; 2 * 800], &RingStats::default());
        let mut out = vec![0.0f32; 2 * 240];
        r.pull(&mut out, 720, 480);
        for _ in 0..10 { r.pull(&mut out, 720, 480); }
        assert!(out.iter().all(|&x| x == 0.0));
    }

    #[test]
    fn over_full_ring_is_squeezed_not_grown() {
        let (mut p, c) = rtrb::RingBuffer::new(32768);
        let mut r = AdaptiveReader::new(c, Default::default());
        push_slice(&mut p, &vec![0.5; 2 * 2000], &RingStats::default()); // above target+band
        let mut out = vec![0.0f32; 2 * 240];
        r.pull(&mut out, 720, 480);
        assert!(r.cons.slots() / 2 < 2000 - 239, "consumed n+1 frames");
    }
}
