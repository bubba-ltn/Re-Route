//! reroute-driver-setup <install <package-dir> | uninstall | status>
use reroute_driver::{install, status, uninstall, DriverStatus};
use std::path::PathBuf;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let code = match a.first().map(String::as_str) {
        Some("status") => {
            match status() {
                DriverStatus::NotInstalled => println!("not installed"),
                DriverStatus::Running => println!("installed and running"),
                DriverStatus::Problem(p) => println!("installed but Windows reports problem code {p}"),
            }
            0
        }
        Some("install") if a.len() >= 2 => match install(&PathBuf::from(&a[1])) {
            Ok(reboot) => { println!("driver installed{}", if reboot { " (reboot required)" } else { "" }); 0 }
            Err(e) => { eprintln!("install failed: {e}"); 1 }
        },
        Some("uninstall") => match uninstall() {
            Ok(()) => { println!("driver removed"); 0 }
            Err(e) => { eprintln!("uninstall failed: {e}"); 1 }
        },
        _ => { eprintln!("usage: reroute-driver-setup install <package-dir> | uninstall | status"); 2 }
    };
    std::process::exit(code);
}
