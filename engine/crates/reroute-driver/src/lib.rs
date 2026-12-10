//! Installs, queries and removes the Re-Route virtual audio driver (a root-enumerated device).
//!
//! `install` needs administrator rights; `status` doesn't. Everything goes through SetupAPI, so no
//! WDK tools (devcon/devgen) have to be shipped.

#[cfg(windows)]
mod win;
#[cfg(windows)]
pub use win::{install, is_admin, run_elevated_and_wait, status, uninstall, DriverStatus};

/// Hardware id of the driver's root device (matches the INF).
pub const HARDWARE_ID: &str = r"root\reroute_audio";
/// File name of the driver's INF inside the package folder.
pub const INF_NAME: &str = "reroute-audio.inf";
