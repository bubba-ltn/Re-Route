use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct SourceId(pub u32);
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct SinkId(pub u32);

pub fn db_to_linear(db: f32) -> f32 {
    if db <= -90.0 { 0.0 } else { 10f32.powf(db / 20.0) }
}

pub fn linear_to_db(lin: f32) -> f32 {
    if lin <= 0.0 { -90.0 } else { (20.0 * lin.log10()).max(-90.0) }
}

/// Serializable routing state shared by the matrix and cable views.
/// A crosspoint's presence is a "cable"; its value is the send gain in dB.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Routing {
    pub crosspoints: BTreeMap<(SourceId, SinkId), f32>,
    pub source_gain_db: BTreeMap<SourceId, f32>,
    pub source_mute: BTreeMap<SourceId, bool>,
    pub sink_gain_db: BTreeMap<SinkId, f32>,
    pub sink_mute: BTreeMap<SinkId, bool>,
}

impl Routing {
    pub fn connect(&mut self, s: SourceId, k: SinkId, db: f32) {
        self.crosspoints.insert((s, k), db);
    }
    pub fn disconnect(&mut self, s: SourceId, k: SinkId) -> bool {
        self.crosspoints.remove(&(s, k)).is_some()
    }
    pub fn is_connected(&self, s: SourceId, k: SinkId) -> bool {
        self.crosspoints.contains_key(&(s, k))
    }
}
