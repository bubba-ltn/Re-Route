//! WASAPI access: device enumeration (capture/render). Capture/render streams and
//! process loopback come in later milestones.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flow { Render, Capture }

#[derive(Clone, Debug)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub flow: Flow,
}

#[cfg(windows)]
mod win;
#[cfg(windows)]
pub use win::{get_endpoint_volume, list_devices, set_endpoint_mute, set_endpoint_name, set_endpoint_volume};

#[cfg(not(windows))]
pub fn list_devices() -> Result<Vec<Device>, String> { Err("Windows only".into()) }

#[cfg(windows)]
mod stream;
#[cfg(windows)]
pub use stream::{CaptureTarget, spawn_capture, spawn_render, spawn_ticker, StreamHandle, SAMPLE_RATE};

#[cfg(windows)]
mod apps;
#[cfg(windows)]
pub use apps::{find_pid_by_exe, list_app_sessions, AppSession};
#[cfg(windows)]
mod process;

#[cfg(windows)]
mod policy;
#[cfg(windows)]
pub use policy::{get_app_output, set_app_output};
