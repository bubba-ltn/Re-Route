//! Audio-session enumeration (the apps in the Windows volume mixer) and process lookup.

use std::collections::{BTreeMap, HashSet};
use windows::core::{Interface, PWSTR};
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::Media::Audio::{
    eRender, IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator, MMDeviceEnumerator,
    DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};

#[derive(Clone, Debug)]
pub struct AppSession {
    pub pid: u32,
    /// Lower-case executable name without ".exe" — the stable identity of the app.
    pub exe: String,
    /// True if the app is playing right now (session state Active).
    pub active: bool,
    /// Every process of this app that owns an audio session (per-app routing is per process).
    pub pids: Vec<u32>,
}

fn exe_of(pid: u32) -> Option<String> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 520];
        let mut len = buf.len() as u32;
        let r = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
        let _ = CloseHandle(h);
        r.ok()?;
        let path = String::from_utf16_lossy(&buf[..len as usize]);
        let file = path.rsplit(|c| c == '\\' || c == '/').next()?;
        Some(file.trim_end_matches(".exe").trim_end_matches(".EXE").to_lowercase())
    }
}

/// Apps with an audio session on any active output, de-duplicated by executable.
pub fn list_app_sessions() -> Result<Vec<AppSession>, String> {
    let e = |e: windows::core::Error| e.to_string();
    let mut by_exe: BTreeMap<String, AppSession> = BTreeMap::new();
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let enumr: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(e)?;
        let coll = enumr.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE).map_err(e)?;
        for i in 0..coll.GetCount().map_err(e)? {
            let dev = coll.Item(i).map_err(e)?;
            let Ok(mgr) = dev.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else { continue };
            let Ok(sessions) = mgr.GetSessionEnumerator() else { continue };
            for j in 0..sessions.GetCount().unwrap_or(0) {
                let Ok(ctl) = sessions.GetSession(j) else { continue };
                let Ok(ctl2) = ctl.cast::<IAudioSessionControl2>() else { continue };
                let pid = ctl2.GetProcessId().unwrap_or(0);
                if pid == 0 { continue; }
                let Some(exe) = exe_of(pid) else { continue };
                let active = ctl.GetState().map(|s| s.0 == 1).unwrap_or(false);
                by_exe.entry(exe.clone())
                    .and_modify(|a| { a.active |= active; if !a.pids.contains(&pid) { a.pids.push(pid); } })
                    .or_insert(AppSession { pid, exe, active, pids: vec![pid] });
            }
        }
    }
    Ok(by_exe.into_values().collect())
}

/// Root process (the one whose parent isn't the same executable) of the app named `exe`.
pub fn find_pid_by_exe(exe: &str) -> Option<u32> {
    let want = format!("{}.exe", exe.to_lowercase());
    let mut matches: Vec<(u32, u32)> = Vec::new(); // (pid, parent)
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let mut pe = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut ok = Process32FirstW(snap, &mut pe).is_ok();
        while ok {
            let len = pe.szExeFile.iter().position(|&c| c == 0).unwrap_or(pe.szExeFile.len());
            if String::from_utf16_lossy(&pe.szExeFile[..len]).to_lowercase() == want {
                matches.push((pe.th32ProcessID, pe.th32ParentProcessID));
            }
            ok = Process32NextW(snap, &mut pe).is_ok();
        }
        let _ = CloseHandle(snap);
    }
    let pids: HashSet<u32> = matches.iter().map(|m| m.0).collect();
    matches.iter().filter(|(_, parent)| !pids.contains(parent)).map(|m| m.0).min()
}
