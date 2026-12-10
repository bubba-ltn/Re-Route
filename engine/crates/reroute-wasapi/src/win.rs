use crate::{Device, Flow};
use windows::core::PWSTR;
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::{
    eCapture, eRender, IMMDeviceEnumerator, MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_MULTITHREADED, STGM_READ,
};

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
