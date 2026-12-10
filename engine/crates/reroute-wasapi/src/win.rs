use crate::{Device, Flow};
use windows::core::{PCWSTR, PROPVARIANT, PWSTR};
use windows::Win32::Devices::FunctionDiscovery::{PKEY_Device_DeviceDesc, PKEY_Device_FriendlyName};
use windows::Win32::Media::Audio::{
    eCapture, eRender, IMMDeviceEnumerator, MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_MULTITHREADED, STGM_READ, STGM_WRITE,
};

/// Raw PROPVARIANT (x64) holding a VT_LPWSTR. (windows-core's PROPVARIANT::from(&str) makes a VT_BSTR, which Windows stores
/// as an unreadable blob in the endpoint's properties and leaves the device without a name.)
#[repr(C)]
struct WStrVariant { vt: u16, r1: u16, r2: u16, r3: u16, p: *const u16, _pad: usize }

/// Rename an audio endpoint in Windows (what Sound settings → device properties → rename does).
/// Needs administrator rights. The device shows up as "<name> (<adapter>)".
pub fn set_endpoint_name(id: &str, name: &str) -> Result<String, String> {
    let e = |e: windows::core::Error| e.to_string();
    let wide: Vec<u16> = id.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let enumr: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(e)?;
        let dev = enumr.GetDevice(PCWSTR(wide.as_ptr())).map_err(e)?;
        let props = dev.OpenPropertyStore(STGM_WRITE).map_err(|er| format!("can't open the device for writing (run as administrator): {er}"))?;
        let wname: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        let pv = WStrVariant { vt: 31, r1: 0, r2: 0, r3: 0, p: wname.as_ptr(), _pad: 0 }; // 31 = VT_LPWSTR
        props.SetValue(&PKEY_Device_DeviceDesc, &*(&pv as *const WStrVariant as *const PROPVARIANT)).map_err(e)?;
        props.Commit().map_err(e)?;
        let back = dev.OpenPropertyStore(STGM_READ).map_err(e)?;
        Ok(back.GetValue(&PKEY_Device_FriendlyName).map_err(e)?.to_string())
    }
}

pub fn list_devices() -> Result<Vec<Device>, String> {
    let e = |e: windows::core::Error| e.to_string();
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let enumr: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(e)?;
        let mut out = Vec::new();
        for (flow, dir) in [(Flow::Render, eRender), (Flow::Capture, eCapture)] {
            let coll = enumr.EnumAudioEndpoints(dir, DEVICE_STATE_ACTIVE).map_err(e)?;
            for i in 0..coll.GetCount().map_err(e)? {
                let dev = coll.Item(i).map_err(e)?;
                let id_p: PWSTR = dev.GetId().map_err(e)?;
                let id = id_p.to_string().unwrap_or_default();
                CoTaskMemFree(Some(id_p.0 as _));
                let props = dev.OpenPropertyStore(STGM_READ).map_err(e)?;
                let v = props.GetValue(&PKEY_Device_FriendlyName).map_err(e)?;
                let name = v.to_string();
                out.push(Device { id, name, flow });
            }
        }
        Ok(out)
    }
}

// ---- Windows endpoint volume/mute (what Sound settings and hardware panels like PCPanel change) ----

use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;

fn endpoint_volume(id: &str) -> Result<IAudioEndpointVolume, String> {
    let e = |e: windows::core::Error| e.to_string();
    let wide: Vec<u16> = id.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let enumr: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(e)?;
        let dev = enumr.GetDevice(PCWSTR(wide.as_ptr())).map_err(e)?;
        dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None).map_err(e)
    }
}

/// A device's Windows volume (0.0-1.0) and mute state.
pub fn get_endpoint_volume(id: &str) -> Result<(f32, bool), String> {
    let v = endpoint_volume(id)?;
    unsafe { Ok((v.GetMasterVolumeLevelScalar().map_err(|e| e.to_string())?, v.GetMute().map_err(|e| e.to_string())?.as_bool())) }
}

pub fn set_endpoint_volume(id: &str, scalar: f32) -> Result<(), String> {
    let v = endpoint_volume(id)?;
    unsafe { v.SetMasterVolumeLevelScalar(scalar.clamp(0.0, 1.0), std::ptr::null()).map_err(|e| e.to_string()) }
}

pub fn set_endpoint_mute(id: &str, mute: bool) -> Result<(), String> {
    let v = endpoint_volume(id)?;
    unsafe { v.SetMute(mute, std::ptr::null()).map_err(|e| e.to_string()) }
}
