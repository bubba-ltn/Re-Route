use crate::{HARDWARE_ID, INF_NAME};
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use windows::core::{GUID, PCWSTR, PWSTR};
use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::Foundation::{CloseHandle, BOOL, HWND, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{WaitForSingleObject, GetExitCodeProcess, INFINITE};
use windows::Win32::UI::Shell::{IsUserAnAdmin, ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;

/// {4d36e96c-e325-11ce-bfc1-08002be10318}: the "MEDIA" device class.
const CLASS_MEDIA: GUID = GUID::from_u128(0x4d36e96c_e325_11ce_bfc1_08002be10318);

fn wide(s: impl AsRef<OsStr>) -> Vec<u16> { s.as_ref().encode_wide().chain(std::iter::once(0)).collect() }

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DriverStatus {
    /// No Re-Route device exists.
    NotInstalled,
    /// Present and working.
    Running,
    /// Present but Windows reports a problem (CM_PROB_* code), e.g. 52 = unsigned driver.
    Problem(u32),
}

pub fn is_admin() -> bool { unsafe { IsUserAnAdmin().as_bool() } }

/// Find the first present device whose hardware id is ours. Returns its devinst for CM queries.
unsafe fn find_device() -> Option<(HDEVINFO, SP_DEVINFO_DATA)> {
    let set = SetupDiGetClassDevsW(Some(&CLASS_MEDIA), PCWSTR::null(), HWND::default(), DIGCF_PRESENT).ok()?;
    let mut i = 0;
    loop {
        let mut info = SP_DEVINFO_DATA { cbSize: std::mem::size_of::<SP_DEVINFO_DATA>() as u32, ..Default::default() };
        if SetupDiEnumDeviceInfo(set, i, &mut info).is_err() { break; }
        i += 1;
        let mut buf = vec![0u8; 1024];
        let mut need = 0u32;
        if SetupDiGetDeviceRegistryPropertyW(set, &info, SPDRP_HARDWAREID, None, Some(&mut buf), Some(&mut need)).is_ok() {
            let wide_ids: Vec<u16> = buf[..(need as usize).min(buf.len())].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
            let ids = String::from_utf16_lossy(&wide_ids);
            if ids.split('\0').any(|id| id.eq_ignore_ascii_case(HARDWARE_ID)) { return Some((set, info)); }
        }
    }
    let _ = SetupDiDestroyDeviceInfoList(set);
    None
}

pub fn status() -> DriverStatus {
    unsafe {
        let Some((set, info)) = find_device() else { return DriverStatus::NotInstalled };
        let (mut st, mut problem) = (CM_DEVNODE_STATUS_FLAGS(0), CM_PROB(0));
        let cr = CM_Get_DevNode_Status(&mut st, &mut problem, info.DevInst, 0);
        let _ = SetupDiDestroyDeviceInfoList(set);
        if cr != CR_SUCCESS { return DriverStatus::Problem(u32::MAX); }
        if problem.0 == 0 { DriverStatus::Running } else { DriverStatus::Problem(problem.0) }
    }
}

/// Create the device (if needed) and install/update the driver from `package_dir` (contains the INF, SYS and CAT).
/// Returns true if Windows wants a reboot. Needs administrator rights.
pub fn install(package_dir: &Path) -> Result<bool, String> {
    let inf = package_dir.join(INF_NAME);
    if !inf.is_file() { return Err(format!("driver package not found: {}", inf.display())); }
    if !is_admin() { return Err("administrator rights are required to install the driver".into()); }
    let inf = std::fs::canonicalize(&inf).map_err(|e| e.to_string())?;
    // canonicalize adds a \\?\ prefix that SetupAPI rejects
    let inf_str = inf.to_string_lossy().trim_start_matches(r"\\?\").to_string();

    unsafe {
        if status() == DriverStatus::NotInstalled {
            let set = SetupDiCreateDeviceInfoList(Some(&CLASS_MEDIA), HWND::default()).map_err(|e| e.to_string())?;
            let mut info = SP_DEVINFO_DATA { cbSize: std::mem::size_of::<SP_DEVINFO_DATA>() as u32, ..Default::default() };
            let r = (|| -> Result<(), String> {
                let class_name = wide("MEDIA");
                let desc = wide("Re-Route Virtual Audio");
                SetupDiCreateDeviceInfoW(set, PCWSTR(class_name.as_ptr()), &CLASS_MEDIA, PCWSTR(desc.as_ptr()), HWND::default(), DICD_GENERATE_ID, Some(&mut info))
                    .map_err(|e| format!("create device: {e}"))?;
                // hardware id: multi-sz (double NUL terminated)
                let mut hw: Vec<u16> = HARDWARE_ID.encode_utf16().collect();
                hw.extend([0, 0]);
                let bytes: Vec<u8> = hw.iter().flat_map(|w| w.to_le_bytes()).collect();
                SetupDiSetDeviceRegistryPropertyW(set, &mut info, SPDRP_HARDWAREID, Some(&bytes)).map_err(|e| format!("set hardware id: {e}"))?;
                SetupDiCallClassInstaller(DIF_REGISTERDEVICE, set, Some(&info)).map_err(|e| format!("register device: {e}"))?;
                Ok(())
            })();
            let _ = SetupDiDestroyDeviceInfoList(set);
            r?;
        }
        let hwid = wide(HARDWARE_ID);
        let inf_w = wide(&inf_str);
        let mut reboot = BOOL(0);
        UpdateDriverForPlugAndPlayDevicesW(HWND::default(), PCWSTR(hwid.as_ptr()), PCWSTR(inf_w.as_ptr()), INSTALLFLAG_FORCE, Some(&mut reboot))
            .map_err(|e| format!("install driver: {e}  (if this says the driver isn't signed, it needs a Microsoft-signed package)"))?;
        Ok(reboot.as_bool())
    }
}

/// Remove the device and delete the driver package from the driver store. Needs administrator rights.
pub fn uninstall() -> Result<(), String> {
    if !is_admin() { return Err("administrator rights are required to remove the driver".into()); }
    unsafe {
        if let Some((set, info)) = find_device() {
            let r = SetupDiCallClassInstaller(DIF_REMOVE, set, Some(&info));
            let _ = SetupDiDestroyDeviceInfoList(set);
            r.map_err(|e| format!("remove device: {e}"))?;
        }
    }
    // Delete the staged package (oemNN.inf) whose original name is ours.
    let out = std::process::Command::new("pnputil").arg("/enum-drivers").output().map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    let mut published: Option<String> = None;
    for block in text.split("\r\n\r\n").flat_map(|b| b.split("\n\n")) {
        let mut pn = None; let mut orig = false;
        for l in block.lines() {
            let (k, v) = match l.split_once(':') { Some(x) => x, None => continue };
            let v = v.trim();
            if v.to_ascii_lowercase().starts_with("oem") && v.to_ascii_lowercase().ends_with(".inf") { pn = Some(v.to_string()); }
            if v.eq_ignore_ascii_case(INF_NAME) && k.to_ascii_lowercase().contains("original") { orig = true; }
        }
        if orig { if let Some(p) = pn { published = Some(p); break; } }
    }
    if let Some(inf) = published {
        let st = std::process::Command::new("pnputil").args(["/delete-driver", &inf, "/uninstall", "/force"]).status().map_err(|e| e.to_string())?;
        if !st.success() { return Err(format!("couldn't delete the staged driver {inf}")); }
    }
    Ok(())
}

/// Re-run `exe args` with administrator rights (shows the Windows permission prompt) and wait. Returns its exit code,
/// or Err if the user declined the prompt.
pub fn run_elevated_and_wait(exe: &Path, args: &str) -> Result<u32, String> {
    unsafe {
        let verb = wide("runas");
        let file = wide(exe);
        let params = wide(args);
        let mut sei = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS,
            lpVerb: PCWSTR(verb.as_ptr()),
            lpFile: PCWSTR(file.as_ptr()),
            lpParameters: PCWSTR(params.as_ptr()),
            nShow: SW_HIDE.0,
            ..Default::default()
        };
        ShellExecuteExW(&mut sei).map_err(|e| format!("administrator permission was not granted ({e})"))?;
        let h = sei.hProcess;
        let w = WaitForSingleObject(h, INFINITE);
        let mut code = 0u32;
        let _ = GetExitCodeProcess(h, &mut code);
        let _ = CloseHandle(h);
        if w != WAIT_OBJECT_0 { return Err("waiting for the installer failed".into()); }
        Ok(code)
    }
}

#[allow(dead_code)]
fn _unused(_: PWSTR) {}
