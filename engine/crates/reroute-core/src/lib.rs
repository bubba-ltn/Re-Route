//! Re-Route core: routing model + real-time mixer.
//!
//! Audio is interleaved stereo `f32`. The audio thread never allocates or locks:
//! all state is preallocated at construction and edits arrive through a
//! lock-free command queue.

mod meters;
mod mixer;
mod routing;

pub use meters::Meters;
pub use mixer::{Command, Mixer, MixerHandle, CHANNELS};
pub use routing::{db_to_linear, linear_to_db, Routing, SinkId, SourceId};
