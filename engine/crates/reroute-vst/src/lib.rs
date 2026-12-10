//! VST3 hosting: scan, load, run as an `Effect`, and show the plugin's editor window.
//!
//! Threading follows the VST3 model: create/destroy plugins and open editors on the UI (main)
//! thread; `VstEffect::process` runs on the audio/mixer thread.
//!
//! Not yet supported: IMessage-based processor<->controller sync, state save/restore,
//! sidechain/multi-bus routing, plugin sandboxing (a misbehaving plugin can crash the app).

#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]

#[cfg(windows)]
mod editor;
#[cfg(windows)]
mod host;
#[cfg(windows)]
mod instance;
#[cfg(windows)]
mod module;

#[cfg(windows)]
pub use editor::Editor;
#[cfg(windows)]
pub use instance::{EditorTarget, VstEffect};
#[cfg(windows)]
pub use module::{scan, scan_all, PluginInfo};
