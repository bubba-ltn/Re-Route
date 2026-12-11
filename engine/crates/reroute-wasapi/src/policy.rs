//! SPIKE: per-app output redirection through the undocumented AudioPolicyConfig WinRT factory
//! (the mechanism behind Windows' per-app output setting; used by EarTrumpet).
//!
//! Layout (Windows 11): IUnknown(3) + IInspectable(3) + 19 reserved slots, then
//! SetPersisted (25), GetPersisted (26), ClearAll (27). Taken from EarTrumpet's
//! IAudioPolicyConfigFactoryVariantFor21H2.cs. Windows 10 uses a different IID and the
//! reference sources disagree on its slot layout, so it is deliberately not attempted.

use std::ffi::c_void;
use windows::core::{h, HRESULT, HSTRING, GUID, PCWSTR};

#[link(name = "runtimeobject")]
extern "system" {
    fn RoGetActivationFactory(class_id: *mut c_void, iid: *const GUID, factory: *mut *mut c_void) -> HRESULT;
}

const RENDER_SUFFIX: &str = "#{e6327cad-dcec-4949-ae8a-991e976a79d2}";
const PREFIX: &str = r"\\?\SWD#MMDEVAPI#";
const RENDER: i32 = 0;
const ROLES: [i32; 3] = [0, 1, 2]; // console, multimedia, communications
const SLOT_SET: usize = 25;
const SLOT_GET: usize = 26;

/// EarTrumpet's published GUID first; the alternate spelling is a fallback.
const IIDS: [GUID; 2] = [
    GUID::from_u128(0xab3d4648_e242_459f_b02f_541c70306324),
    GUID::from_u128(0xab3d4648_e242_459f_b02f_541c7030632d),
];

struct Factory(*mut c_void);

impl Factory {
    fn open() -> Result<Factory, String> {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
            let class = h!("Windows.Media.Internal.AudioPolicyConfig");
            let raw_class: *mut c_void = std::mem::transmute_copy(class);
            let mut last = HRESULT(0);
            for iid in &IIDS {
                let mut out: *mut c_void = std::ptr::null_mut();
                let hr = RoGetActivationFactory(raw_class, iid, &mut out);
                if hr.is_ok() && !out.is_null() { return Ok(Factory(out)); }
                last = hr;
            }
            Err(format!("AudioPolicyConfig factory unavailable on this Windows build ({last:?})"))
        }
    }

    unsafe fn slot(&self, i: usize) -> *const c_void {
        let vtbl = *(self.0 as *const *const *const c_void);
        *vtbl.add(i)
    }
}

impl Drop for Factory {
    fn drop(&mut self) {
        unsafe {
            let release: extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(self.slot(2));
            release(self.0);
        }
    }
}

fn endpoint_string(id: &str) -> HSTRING { HSTRING::from(format!("{PREFIX}{id}{RENDER_SUFFIX}")) }

fn strip(s: &str) -> Option<String> {
    let s = s.strip_prefix(PREFIX)?;
    Some(s.strip_suffix(RENDER_SUFFIX).unwrap_or(s).to_string())
}

/// The output device `pid` is pinned to (endpoint id), or `None` if it follows the system default.
pub fn get_app_output(pid: u32) -> Result<Option<String>, String> {
    let f = Factory::open()?;
    let mut out = HSTRING::new();
    let hr = unsafe {
        let get: extern "system" fn(*mut c_void, u32, i32, i32, *mut HSTRING) -> HRESULT = std::mem::transmute(f.slot(SLOT_GET));
        get(f.0, pid, RENDER, 0, &mut out)
    };
    hr.ok().map_err(|e| format!("GetPersistedDefaultAudioEndpoint: {e}"))?;
    Ok(strip(&out.to_string()))
}

/// Pin `pid`'s output to `endpoint_id`, or with `None` hand it back to the system default.
pub fn set_app_output(pid: u32, endpoint_id: Option<&str>) -> Result<(), String> {
    let f = Factory::open()?;
    let hs = endpoint_id.map(endpoint_string);
    for role in ROLES {
        let raw: *mut c_void = match &hs { Some(h) => unsafe { std::mem::transmute_copy(h) }, None => std::ptr::null_mut() };
        let hr = unsafe {
            let set: extern "system" fn(*mut c_void, u32, i32, i32, *mut c_void) -> HRESULT = std::mem::transmute(f.slot(SLOT_SET));
            set(f.0, pid, RENDER, role, raw)
        };
        hr.ok().map_err(|e| format!("SetPersistedDefaultAudioEndpoint(role {role}): {e}"))?;
    }
    Ok(())
}

#[allow(dead_code)]
fn _unused(_: PCWSTR) {}
