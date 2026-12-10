use std::sync::atomic::{AtomicU32, Ordering};

/// Peak meters written by the audio thread, read (and reset) by the UI thread.
pub struct Meters {
    sources: Vec<AtomicU32>,
    sinks: Vec<AtomicU32>,
}

impl Meters {
    pub(crate) fn new(sources: usize, sinks: usize) -> Self {
        let mk = |n| (0..n).map(|_| AtomicU32::new(0)).collect();
        Self { sources: mk(sources), sinks: mk(sinks) }
    }
    pub(crate) fn push_source(&self, i: usize, peak: f32) { Self::push(&self.sources[i], peak) }
    pub(crate) fn push_sink(&self, i: usize, peak: f32) { Self::push(&self.sinks[i], peak) }

    fn push(slot: &AtomicU32, peak: f32) {
        // Peak-hold: only raise; UI resets on read. Non-negative floats order like their bits.
        slot.fetch_max(peak.to_bits(), Ordering::Relaxed);
    }
    /// Read and reset the peak (linear) of a source.
    pub fn take_source(&self, i: usize) -> f32 { f32::from_bits(self.sources[i].swap(0, Ordering::Relaxed)) }
    /// Read and reset the peak (linear) of a sink.
    pub fn take_sink(&self, i: usize) -> f32 { f32::from_bits(self.sinks[i].swap(0, Ordering::Relaxed)) }
}
