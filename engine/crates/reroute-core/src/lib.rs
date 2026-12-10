//! Re-Route core: routing model + real-time mixer.
//!
//! Audio is interleaved stereo `f32`. The audio thread never allocates or locks:
//! all state is preallocated at construction and edits arrive through a
//! lock-free command queue.

pub mod dsp;
mod meters;
mod mixer;
mod routing;

pub use meters::Meters;
pub use mixer::{Command, Mixer, MixerHandle, CHANNELS};
pub use routing::{db_to_linear, linear_to_db, Routing, SinkId, SourceId};

/// An audio insert (e.g. a VST3 plugin). Runs in place on interleaved stereo f32,
/// on the mixer thread, so `process` must not block.
pub trait Effect: Send {
    fn process(&mut self, interleaved_stereo: &mut [f32]);
}

/// Gentle output safety: leaves signals below ±0.8 untouched and rounds anything above smoothly
/// toward ±1.0, instead of the harsh hard-clipping the audio device would otherwise apply when
/// several sources add up past full scale.
pub fn soft_clip(buf: &mut [f32]) {
    const T: f32 = 0.8;
    const R: f32 = 1.0 - T;
    for x in buf.iter_mut() {
        let a = x.abs();
        if a > T {
            let y = T + R * ((a - T) / R).tanh();
            *x = y.copysign(*x);
        }
    }
}

#[cfg(test)]
mod clip_tests {
    use super::soft_clip;

    #[test]
    fn untouched_below_threshold_and_bounded_above() {
        let mut quiet = [0.0, 0.5, -0.79, 0.8];
        let orig = quiet;
        soft_clip(&mut quiet);
        assert_eq!(quiet, orig);
        let mut loud = [0.9, 1.5, -3.0, 100.0];
        soft_clip(&mut loud);
        assert!(loud.iter().all(|v| v.abs() <= 1.0 + 1e-6));
        assert!(loud[0] > 0.8 && loud[0] < 0.9, "monotonic and compressive");
        assert!(loud[2] < -0.99, "sign preserved");
    }

    #[test]
    fn continuous_through_threshold() {
        let mut a = [0.7999f32, 0.8001];
        soft_clip(&mut a);
        assert!((a[1] - a[0]).abs() < 0.001);
    }
}
