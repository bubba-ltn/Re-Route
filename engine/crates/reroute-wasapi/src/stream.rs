//! Event-driven WASAPI shared-mode streams, always 48 kHz stereo f32 (Windows converts via
//! AUTOCONVERTPCM). Each stream owns a thread with MMCSS "Pro Audio" priority.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread::JoinHandle;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::{
    IAudioCaptureClient, IAudioClient, IAudioRenderClient, IMMDeviceEnumerator, MMDeviceEnumerator,
    AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_LOOPBACK, WAVEFORMATEX,
};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED};
use windows::Win32::System::Threading::{AvSetMmThreadCharacteristicsW, CreateEventW, WaitForSingleObject};

pub const SAMPLE_RATE: u32 = 48_000;
const AUTOCONVERTPCM: u32 = 0x8000_0000;
const SRC_DEFAULT_QUALITY: u32 = 0x0800_0000;
const BUFFERFLAGS_SILENT: u32 = 0x2;

/// A running stream thread. Dropping it stops and joins the thread.
pub struct StreamHandle {
    stop: Arc<AtomicBool>,
    alive: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl StreamHandle {
    /// False once the thread has exited (e.g. the device was unplugged).
    pub fn is_alive(&self) -> bool { self.alive.load(Ordering::Relaxed) }
}

impl Drop for StreamHandle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(j) = self.join.take() { let _ = j.join(); }
    }
}

struct Opened { client: IAudioClient, event: HANDLE }

unsafe fn thread_setup() {
    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    let mut idx = 0u32;
    let _ = AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut idx);
}

unsafe fn init_client(client: IAudioClient, extra_flags: u32, duration: i64) -> Result<Opened, String> {
    let e = |e: windows::core::Error| e.to_string();
    let fmt = WAVEFORMATEX {
        wFormatTag: 3, // WAVE_FORMAT_IEEE_FLOAT
        nChannels: 2,
        nSamplesPerSec: SAMPLE_RATE,
        nAvgBytesPerSec: SAMPLE_RATE * 8,
        nBlockAlign: 8,
        wBitsPerSample: 32,
        cbSize: 0,
    };
    let flags = AUDCLNT_STREAMFLAGS_EVENTCALLBACK | AUTOCONVERTPCM | SRC_DEFAULT_QUALITY | extra_flags;
    client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, duration, 0, &fmt, None).map_err(e)?;
    let event = CreateEventW(None, false, false, None).map_err(e)?;
    client.SetEventHandle(event).map_err(e)?;
    Ok(Opened { client, event })
}

unsafe fn open(device_id: &str, extra_flags: u32) -> Result<Opened, String> {
    let e = |e: windows::core::Error| e.to_string();
    thread_setup();
    let enumr: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(e)?;
    let wide: Vec<u16> = device_id.encode_utf16().chain(std::iter::once(0)).collect();
    // "default" opens the current default playback device the way a normal app does (per-app output settings apply to it).
    let dev = if device_id == "default" { enumr.GetDefaultAudioEndpoint(windows::Win32::Media::Audio::eRender, windows::Win32::Media::Audio::eConsole).map_err(e)? } else { enumr.GetDevice(PCWSTR(wide.as_ptr())).map_err(e)? };
    let client: IAudioClient = dev.Activate(CLSCTX_ALL, None).map_err(e)?;
    init_client(client, extra_flags, 200_000)
}

fn spawn<F>(run: F) -> Result<StreamHandle, String>
where
    F: FnOnce(Arc<AtomicBool>, mpsc::Sender<Result<(), String>>) -> Result<(), String> + Send + 'static,
{
    let stop = Arc::new(AtomicBool::new(false));
    let alive = Arc::new(AtomicBool::new(true));
    let (tx, rx) = mpsc::channel();
    let (stop2, alive2) = (stop.clone(), alive.clone());
    let join = std::thread::spawn(move || {
        let tx2 = tx.clone();
        if let Err(e) = run(stop2, tx) { let _ = tx2.send(Err(e)); }
        alive2.store(false, Ordering::Relaxed);
    });
    match rx.recv().map_err(|e| e.to_string())? {
        Ok(()) => Ok(StreamHandle { stop, alive, join: Some(join) }),
        Err(e) => { let _ = join.join(); Err(e) }
    }
}

pub enum CaptureTarget {
    /// A capture device, or with `loopback` the mix of a *render* device.
    Device { id: String, loopback: bool },
    /// Everything played by a process and its children (Windows 10 2004+).
    Process { pid: u32 },
}

/// Capture from `target`. `push` receives interleaved stereo f32 as packets arrive.
pub fn spawn_capture(
    target: CaptureTarget,
    mut push: impl FnMut(&[f32]) + Send + 'static,
) -> Result<StreamHandle, String> {
    spawn(move |stop, ready| unsafe {
        let e = |e: windows::core::Error| e.to_string();
        let Opened { client, event } = match &target {
            CaptureTarget::Device { id, loopback } => open(id, if *loopback { AUDCLNT_STREAMFLAGS_LOOPBACK } else { 0 })?,
            CaptureTarget::Process { pid } => {
                thread_setup();
                init_client(crate::process::activate_process_loopback(*pid)?, AUDCLNT_STREAMFLAGS_LOOPBACK, 0)?
            }
        };
        let cap: IAudioCaptureClient = client.GetService().map_err(e)?;
        client.Start().map_err(e)?;
        let _ = ready.send(Ok(()));
        let mut silence = vec![0.0f32; 8192];
        while !stop.load(Ordering::Relaxed) {
            if WaitForSingleObject(event, 20) != WAIT_OBJECT_0 { continue; }
            loop {
                let n = cap.GetNextPacketSize().map_err(e)?;
                if n == 0 { break; }
                let mut data = std::ptr::null_mut();
                let (mut frames, mut flags) = (0u32, 0u32);
                cap.GetBuffer(&mut data, &mut frames, &mut flags, None, None).map_err(e)?;
                let samples = frames as usize * 2;
                if flags & BUFFERFLAGS_SILENT != 0 {
                    if silence.len() < samples { silence.resize(samples, 0.0); }
                    push(&silence[..samples]);
                } else {
                    push(std::slice::from_raw_parts(data as *const f32, samples));
                }
                cap.ReleaseBuffer(frames).map_err(e)?;
            }
        }
        let _ = client.Stop();
        let _ = CloseHandle(event);
        Ok(())
    })
}

/// Render to `device_id`. `fill` is called on the device thread with a stereo f32 buffer to fill.
pub fn spawn_render(
    device_id: String,
    mut fill: impl FnMut(&mut [f32]) + Send + 'static,
) -> Result<StreamHandle, String> {
    spawn(move |stop, ready| unsafe {
        let e = |e: windows::core::Error| e.to_string();
        let Opened { client, event } = open(&device_id, 0)?;
        let render: IAudioRenderClient = client.GetService().map_err(e)?;
        let total = client.GetBufferSize().map_err(e)?;
        // Prefill with silence so the first period doesn't underrun.
        let _ = render.GetBuffer(total).map_err(e)?;
        render.ReleaseBuffer(total, BUFFERFLAGS_SILENT).map_err(e)?;
        client.Start().map_err(e)?;
        let _ = ready.send(Ok(()));
        while !stop.load(Ordering::Relaxed) {
            if WaitForSingleObject(event, 20) != WAIT_OBJECT_0 { continue; }
            let padding = client.GetCurrentPadding().map_err(e)?;
            let avail = total - padding;
            if avail == 0 { continue; }
            let p = render.GetBuffer(avail).map_err(e)?;
            fill(std::slice::from_raw_parts_mut(p as *mut f32, avail as usize * 2));
            render.ReleaseBuffer(avail, 0).map_err(e)?;
        }
        let _ = client.Stop();
        let _ = CloseHandle(event);
        Ok(())
    })
}

/// High-resolution ticker thread (the mixer clock). `tick(behind)` runs once per elapsed `period_us`
/// of wall-clock time; if the thread was delayed it runs several times in a row to catch up, so the
/// long-run rate is exact (a plain periodic timer would silently drop the missed ticks).
/// `behind` is how many periods late this tick is (0 = on time).
pub fn spawn_ticker(period_us: u64, mut tick: impl FnMut(u32) + Send + 'static) -> Result<StreamHandle, String> {
    use windows::Win32::System::Threading::{CreateWaitableTimerExW, SetWaitableTimer};
    spawn(move |stop, ready| unsafe {
        let e = |e: windows::core::Error| e.to_string();
        let mut idx = 0u32;
        let _ = AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut idx);
        // CREATE_WAITABLE_TIMER_HIGH_RESOLUTION = 2, TIMER_ALL_ACCESS = 0x1F0003
        let timer = CreateWaitableTimerExW(None, None, 2u32, 0x1F0003).map_err(e)?;
        let wake_ms = 1; // wake every ~1 ms and run whatever is due
        let due: i64 = -10_000;
        SetWaitableTimer(timer, &due, wake_ms, None, None, false).map_err(e)?;
        let _ = ready.send(Ok(()));
        let t0 = std::time::Instant::now();
        let mut done: u64 = 0;
        while !stop.load(Ordering::Relaxed) {
            if WaitForSingleObject(timer, 20) != WAIT_OBJECT_0 { continue; }
            let due_now = t0.elapsed().as_micros() as u64 / period_us;
            if due_now > done + 200 { done = due_now - 1; } // stalled for > 1 s: skip ahead rather than burst
            while done < due_now {
                tick((due_now - done - 1) as u32);
                done += 1;
            }
        }
        let _ = CloseHandle(timer);
        Ok(())
    })
}
