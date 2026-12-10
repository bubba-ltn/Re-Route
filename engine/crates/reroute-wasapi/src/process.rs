//! Per-process loopback activation (Windows 10 2004+ / Windows 11).

use std::sync::mpsc;
use windows::core::{implement, Interface, PCWSTR, HRESULT};
use windows::Win32::Media::Audio::{
    ActivateAudioInterfaceAsync, IActivateAudioInterfaceAsyncOperation, IActivateAudioInterfaceCompletionHandler,
    IActivateAudioInterfaceCompletionHandler_Impl, IAudioClient, AUDIOCLIENT_ACTIVATION_PARAMS,
    AUDIOCLIENT_ACTIVATION_PARAMS_0, AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
    AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS, PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
};
use windows::Win32::System::Com::{IAgileObject, IAgileObject_Impl};
use windows::core::PROPVARIANT;

#[implement(IActivateAudioInterfaceCompletionHandler, IAgileObject)]
struct Handler(mpsc::Sender<()>);

impl IActivateAudioInterfaceCompletionHandler_Impl for Handler_Impl {
    fn ActivateCompleted(&self, _op: Option<&IActivateAudioInterfaceAsyncOperation>) -> windows::core::Result<()> {
        let _ = self.0.send(());
        Ok(())
    }
}
impl IAgileObject_Impl for Handler_Impl {}

/// Raw PROPVARIANT layout (x64) holding a VT_BLOB, since windows-core's PROPVARIANT can't build one.
#[repr(C)]
struct BlobVariant { vt: u16, r1: u16, r2: u16, r3: u16, cb: u32, _pad: u32, data: *mut u8 }

/// Activate an IAudioClient that captures the mix of `pid` and its child processes.
pub(crate) unsafe fn activate_process_loopback(pid: u32) -> Result<IAudioClient, String> {
    let mut params = AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                TargetProcessId: pid,
                ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
            },
        },
    };
    let pv = BlobVariant {
        vt: 65, // VT_BLOB
        r1: 0, r2: 0, r3: 0,
        cb: std::mem::size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>() as u32,
        _pad: 0,
        data: &mut params as *mut _ as *mut u8,
    };
    let (tx, rx) = mpsc::channel();
    let handler: IActivateAudioInterfaceCompletionHandler = Handler(tx).into();
    // "VAD\Process_Loopback"
    let path: Vec<u16> = r"VAD\Process_Loopback".encode_utf16().chain(std::iter::once(0)).collect();
    let op = ActivateAudioInterfaceAsync(
        PCWSTR(path.as_ptr()),
        &IAudioClient::IID,
        Some(&pv as *const BlobVariant as *const PROPVARIANT),
        &handler,
    ).map_err(|e| e.to_string())?;
    rx.recv_timeout(std::time::Duration::from_secs(5)).map_err(|_| "process loopback activation timed out".to_string())?;
    let mut hr = HRESULT(0);
    let mut unk = None;
    op.GetActivateResult(&mut hr, &mut unk).map_err(|e| e.to_string())?;
    hr.ok().map_err(|e| format!("process loopback activation failed: {e}"))?;
    unk.ok_or("no audio client returned")?.cast::<IAudioClient>().map_err(|e| e.to_string())
}
