#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use reroute_core::dsp::{self, Kind as FxKind, Params as FxParams};
use reroute_core::{SinkId, SourceId};
use reroute_engine::{Command as EngineCommand, Engine, FxId, Side, SinkSpec, SourceSpec};
use reroute_vst::{Editor, EditorTarget, PluginInfo, VstEffect};
use reroute_wasapi::{get_app_output, list_app_sessions, list_devices, set_app_output, Flow};
use std::collections::HashMap;
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, State, WindowEvent};

/// Mirrors the TypeScript `Command` in app/src/engine.ts.
#[derive(Deserialize, Debug)]
#[serde(tag = "type", rename_all = "camelCase")]
enum Command {
    SetCrosspoint { src: u32, sink: u32, db: Option<f32> },
    SetSourceGain { src: u32, db: f32 },
    SetSourceMute { src: u32, mute: bool },
    SetSinkGain { sink: u32, db: f32 },
    SetSinkMute { sink: u32, mute: bool },
}

impl From<Command> for EngineCommand {
    fn from(c: Command) -> Self {
        match c {
            Command::SetCrosspoint { src, sink, db } => EngineCommand::SetCrosspoint { src: SourceId(src), sink: SinkId(sink), db },
            Command::SetSourceGain { src, db } => EngineCommand::SetSourceGain { src: SourceId(src), db },
            Command::SetSourceMute { src, mute } => EngineCommand::SetSourceMute { src: SourceId(src), mute },
            Command::SetSinkGain { sink, db } => EngineCommand::SetSinkGain { sink: SinkId(sink), db },
            Command::SetSinkMute { sink, mute } => EngineCommand::SetSinkMute { sink: SinkId(sink), mute },
        }
    }
}

const RESYNC_EVERY: Duration = Duration::from_secs(60 * 60);

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct HealthFrame { underruns: u32, drops: u32, late_ticks: u32, max_work_us: u32 }

#[derive(Serialize, Clone)]
struct MeterFrame { src: Vec<f32>, sink: Vec<f32> }

#[derive(Serialize)]
struct AppInfo { exe: String, pid: u32, active: bool }

#[derive(Serialize)]
struct PluginDto { name: String, vendor: String, category: String, path: String, cid: String }

#[derive(Serialize)]
struct FxDto { id: u32, name: String }

#[derive(Serialize)]
struct ParamDto { key: String, label: String, min: f32, max: f32, value: f32, unit: String }

#[derive(Serialize)]
struct BuiltinFxDto { id: u32, name: String, kind: String, params: Vec<ParamDto> }

fn param_dtos(p: &FxParams) -> Vec<ParamDto> {
    p.specs.iter().enumerate().map(|(i, s)| ParamDto { key: s.key.into(), label: s.label.into(), min: s.min, max: s.max, value: p.get(i), unit: s.unit.into() }).collect()
}

/// COM objects must stay on the UI thread. Sync Tauri commands run there, so state that holds
/// plugin objects is only ever touched from commands; this wrapper just satisfies Send/Sync.
struct UiThread<T>(T);
unsafe impl<T> Send for UiThread<T> {}
unsafe impl<T> Sync for UiThread<T> {}

struct FxRecord { target: EditorTarget, editor: Option<Editor> }

#[derive(Default)]
struct EngineState {
    plugins: Mutex<Vec<PluginInfo>>,
    /// "kind:key" -> input id.
    inputs: Mutex<HashMap<String, u32>>,
    fx: Mutex<Option<UiThread<HashMap<u32, FxRecord>>>>,
    /// Settings handles of the built-in effects, by effect id.
    builtin: Mutex<HashMap<u32, Arc<FxParams>>>,
    /// Decoded soundboard sounds by file path (kept so a pad plays instantly).
    sounds: Mutex<HashMap<String, Arc<Vec<f32>>>>,
    engine: Mutex<Option<Arc<Engine>>>,
}

#[derive(Serialize)]
struct DeviceDto { id: String, name: String }

#[derive(Serialize)]
struct Catalog { captures: Vec<DeviceDto>, renders: Vec<DeviceDto> }

/// Every input and output device currently present (used by the "create channel / output" pickers).
fn catalog() -> Result<Catalog, String> {
    let devs = list_devices()?;
    let pick = |flow| devs.iter().filter(|d| d.flow == flow).map(|d| DeviceDto { id: d.id.clone(), name: d.name.clone() }).collect();
    Ok(Catalog { captures: pick(Flow::Capture), renders: pick(Flow::Render) })
}

#[tauri::command]
fn list_catalog() -> Result<Catalog, String> { catalog() }

/// Start the engine (idempotent: the UI may mount twice in dev). It starts EMPTY: channels and
/// outputs are created by the user; streams open lazily when a cable is first made.
#[tauri::command]
fn init_engine(app: AppHandle, state: State<EngineState>) -> Result<Catalog, String> {
    let mut slot = state.engine.lock().unwrap();
    if slot.is_some() { return catalog(); }

    let engine = Arc::new(Engine::new(Vec::new(), Vec::new())?);
    let meters = engine.meters.clone();
    let meter_engine = engine.clone();
    let health_engine = engine.clone();
    let health_app = app.clone();
    let mut last_resync = Instant::now();
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(1));
        // Re-sync and clear once an hour, so small drifts and old warnings don't pile up. Runs here so it also happens while the window is in the tray.
        // A recording postpones it (it would leave a gap in the file); it then happens as soon as recording stops.
        if last_resync.elapsed() >= RESYNC_EVERY && health_engine.resync_if_idle() { last_resync = Instant::now(); }
        let st = health_engine.stats();
        let sum = |v: &[reroute_engine::RingSnapshot], f: fn(&reroute_engine::RingSnapshot) -> u32| v.iter().map(f).sum::<u32>();
        let frame = HealthFrame {
            underruns: sum(&st.sources, |r| r.underruns) + sum(&st.sinks, |r| r.underruns),
            drops: sum(&st.sources, |r| r.drops) + sum(&st.sinks, |r| r.drops),
            late_ticks: st.late_ticks,
            max_work_us: st.max_work_us,
        };
        if health_app.emit("health", frame).is_err() { break; }
    });
    std::thread::spawn(move || {
        let mut tick = 0u32;
        loop {
            std::thread::sleep(Duration::from_millis(33));
            let frame = MeterFrame {
                src: (0..meter_engine.source_count()).map(|i| meters.take_source(i)).collect(),
                sink: (0..meter_engine.sink_count()).map(|i| meters.take_sink(i)).collect(),
            };
            tick += 1;
            if tick % 2 == 0 {
                // ~15 updates a second to API clients, on the app's own -60..0 dB display scale
                let scale = |v: &Vec<f32>| -> serde_json::Value {
                    v.iter().enumerate().map(|(i, &x)| (i.to_string(), serde_json::json!(if x <= 0.0 { 0.0 } else { ((20.0 * x.log10() + 60.0) / 60.0).clamp(0.0, 1.0) }))).collect::<serde_json::Map<_, _>>().into()
                };
                api::push_meters(&app, || serde_json::json!({"outputs": scale(&frame.sink), "channels": scale(&frame.src)}));
            }
            if app.emit("meters", frame).is_err() { break; }
        }
    });
    *slot = Some(engine);
    catalog()
}

fn hex(b: &[u8]) -> String { b.iter().map(|x| format!("{x:02x}")).collect() }
fn unhex(s: &str) -> Option<[u8; 16]> {
    if s.len() != 32 { return None; }
    let mut out = [0u8; 16];
    for i in 0..16 { out[i] = u8::from_str_radix(&s[2 * i..2 * i + 2], 16).ok()?; }
    Some(out)
}

/// Installed VST3 effects. Scanning loads plugin DLLs, so it runs on a worker thread; results are cached.
#[tauri::command]
async fn list_plugins(rescan: bool, state: State<'_, EngineState>) -> Result<Vec<PluginDto>, String> {
    if rescan || state.plugins.lock().unwrap().is_empty() {
        let found = tauri::async_runtime::spawn_blocking(reroute_vst::scan).await.map_err(|e| e.to_string())?;
        *state.plugins.lock().unwrap() = found;
    }
    Ok(state.plugins.lock().unwrap().iter().map(|p| PluginDto {
        name: p.name.clone(), vendor: p.vendor.clone(), category: p.category.clone(),
        path: p.path.to_string_lossy().into_owned(), cid: hex(&p.cid),
    }).collect())
}

/// Insert a plugin at the end of a source's or output's chain. (Sync command = UI thread, as VST3 wants.)
#[tauri::command]
fn add_fx(side: String, index: usize, path: String, cid: String, state: State<EngineState>) -> Result<FxDto, String> {
    let engine = state.engine.lock().unwrap().clone().ok_or("engine not started")?;
    let cid = unhex(&cid).ok_or("bad plugin id")?;
    let info = state.plugins.lock().unwrap().iter().find(|p| p.cid == cid && p.path.to_string_lossy() == path).cloned()
        .ok_or("plugin not found; rescan")?;
    let fx = VstEffect::load(&info, 48_000.0)?;
    let target = fx.editor_target();
    let name = fx.name.clone();
    let side = if side == "sink" { Side::Sink } else { Side::Source };
    let id = engine.add_fx(side, index, Box::new(fx))?;
    state.fx.lock().unwrap().get_or_insert_with(|| UiThread(HashMap::new())).0.insert(id.0, FxRecord { target, editor: None });
    Ok(FxDto { id: id.0, name })
}

/// Add a built-in effect (noise suppression, gate, EQ, compressor, limiter) to the end of a chain, with optional saved settings.
#[tauri::command]
fn add_builtin_fx(side: String, index: usize, kind: String, settings: Option<HashMap<String, f32>>, state: State<EngineState>) -> Result<BuiltinFxDto, String> {
    let engine = state.engine.lock().unwrap().clone().ok_or("engine not started")?;
    let k = FxKind::parse(&kind).ok_or("unknown effect")?;
    let (fx, params) = dsp::create(k);
    for (key, v) in settings.unwrap_or_default() { params.set_key(&key, v); }
    let side = if side == "sink" { Side::Sink } else { Side::Source };
    let id = engine.add_fx(side, index, fx)?;
    let dto = BuiltinFxDto { id: id.0, name: k.name().into(), kind: kind.clone(), params: param_dtos(&params) };
    state.builtin.lock().unwrap().insert(id.0, params);
    Ok(dto)
}

/// Change one setting of a built-in effect while it runs.
#[tauri::command]
fn set_fx_param(id: u32, key: String, value: f32, state: State<EngineState>) -> Result<(), String> {
    let map = state.builtin.lock().unwrap();
    let p = map.get(&id).ok_or("not a built-in effect")?;
    if p.set_key(&key, value) { Ok(()) } else { Err(format!("no setting {key}")) }
}

#[tauri::command]
fn remove_fx(id: u32, state: State<EngineState>) -> Result<(), String> {
    let engine = state.engine.lock().unwrap().clone().ok_or("engine not started")?;
    state.builtin.lock().unwrap().remove(&id);
    // Close the editor first, then tear the plugin down, all on this (UI) thread.
    let rec = state.fx.lock().unwrap().as_mut().and_then(|m| m.0.remove(&id));
    drop(rec);
    drop(engine.remove_fx(FxId(id)));
    Ok(())
}

#[tauri::command]
fn set_fx_bypass(id: u32, bypass: bool, state: State<EngineState>) -> Result<(), String> {
    let engine = state.engine.lock().unwrap().clone().ok_or("engine not started")?;
    engine.set_fx_bypass(FxId(id), bypass);
    Ok(())
}

#[tauri::command]
fn open_fx_editor(id: u32, state: State<EngineState>) -> Result<(), String> {
    let mut guard = state.fx.lock().unwrap();
    let rec = guard.as_mut().and_then(|m| m.0.get_mut(&id)).ok_or("unknown effect")?;
    match &rec.editor {
        Some(e) => e.show(),
        None => rec.editor = Some(Editor::open(&rec.target)?),
    }
    Ok(())
}

fn layout_path(app: &AppHandle) -> Result<std::path::PathBuf, String> {
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir.join("layout.json"))
}

/// The saved layout (channels, outputs, cables, levels) as JSON, or null on first run.
#[tauri::command]
fn load_layout(app: AppHandle) -> Result<Option<String>, String> {
    let p = layout_path(&app)?;
    match std::fs::read_to_string(&p) {
        Ok(s) => Ok(Some(s)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

/// Write the layout atomically (temp file + flush + rename) so a crash mid-save can't corrupt it.
#[tauri::command]
fn save_layout(app: AppHandle, json: String) -> Result<(), String> {
    layout::write(&layout_path(&app)?, json.as_bytes()).map_err(|e| e.to_string())
}

/// Keep the layout that just loaded successfully as layout.json.bak.
#[tauri::command]
fn backup_layout(app: AppHandle) -> Result<(), String> {
    layout::backup(&layout_path(&app)?).map_err(|e| e.to_string())
}

/// Copy a layout that couldn't be loaded aside before anything is saved over it; returns where it went.
#[tauri::command]
fn preserve_layout(app: AppHandle) -> Result<String, String> {
    layout::preserve(&layout_path(&app)?).map(|p| p.to_string_lossy().into_owned()).map_err(|e| e.to_string())
}

/// Async so opening/closing streams (which can take 100 ms+) never stalls the UI thread.
#[tauri::command]
async fn engine_command(command: Command, state: State<'_, EngineState>) -> Result<Option<String>, String> {
    let engine = state.engine.lock().unwrap().clone().ok_or("engine not started")?;
    engine.send(command.into())
}

/// Apps that currently have an audio session (the Windows volume-mixer list), excluding Re-Route itself.
#[tauri::command]
fn list_apps() -> Result<Vec<AppInfo>, String> {
    let me = std::env::current_exe().ok()
        .and_then(|p| p.file_stem().map(|s| s.to_string_lossy().to_lowercase()));
    Ok(list_app_sessions()?
        .into_iter()
        .filter(|a| Some(&a.exe) != me.as_ref())
        .map(|a| AppInfo { exe: a.exe, pid: a.pid, active: a.active })
        .collect())
}

/// Where Windows plays an app's own sound: a device id, or None for the system default. Needs the app to have an audio session.
#[tauri::command]
fn app_output_get(exe: String) -> Result<Option<String>, String> {
    let a = list_app_sessions()?.into_iter().find(|a| a.exe.eq_ignore_ascii_case(&exe)).ok_or("that app has no audio session right now")?;
    get_app_output(a.pids.first().copied().unwrap_or(a.pid))
}

/// Pin an app's own sound to a playback device (None = back to the system default). Windows remembers it per app.
#[tauri::command]
fn app_output_set(exe: String, endpoint: Option<String>) -> Result<(), String> {
    let a = list_app_sessions()?.into_iter().find(|a| a.exe.eq_ignore_ascii_case(&exe)).ok_or("that app has no audio session right now")?;
    for pid in &a.pids { set_app_output(*pid, endpoint.as_deref())?; }
    Ok(())
}

/// What the tray's right-click menu shows (the UI sends it whenever something changes).
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct TrayModel {
    #[serde(default)] all_muted: bool,
    #[serde(default)] scenes: Vec<TrayItem>,
    #[serde(default)] outputs: Vec<TrayItem>,
    #[serde(default)] channels: Vec<TrayItem>,
    #[serde(default)] sounds_playing: bool,
}
#[derive(Deserialize)]
struct TrayItem { id: String, name: String, #[serde(default)] on: bool }

fn build_tray_menu(app: &AppHandle, m: &TrayModel) -> tauri::Result<Menu<tauri::Wry>> {
    let menu = Menu::new(app)?;
    menu.append(&MenuItem::with_id(app, "show", "Show Re-Route", true, None::<&str>)?)?;
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&CheckMenuItem::with_id(app, "muteall", "Mute all outputs", true, m.all_muted, None::<&str>)?)?;
    let sub = |title: &str, prefix: &str, items: &[TrayItem]| -> tauri::Result<()> {
        if items.is_empty() { return Ok(()); }
        let s = Submenu::new(app, title, true)?;
        for it in items {
            let id = format!("{prefix}:{}", it.id);
            s.append(&CheckMenuItem::with_id(app, id, &it.name, true, it.on, None::<&str>)?)?; // checked = active scene / muted
        }
        menu.append(&s)
    };
    sub("Scenes", "scene", &m.scenes)?;
    sub("Mute output", "out", &m.outputs)?;
    sub("Mute channel", "ch", &m.channels)?;
    if m.sounds_playing { menu.append(&MenuItem::with_id(app, "stopsounds", "Stop all sounds", true, None::<&str>)?)?; }
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&MenuItem::with_id(app, "quit", "Quit Re-Route", true, None::<&str>)?)?;
    Ok(menu)
}

/// Rebuild the tray menu from what the UI currently shows.
#[tauri::command]
fn set_tray_menu(app: AppHandle, model: TrayModel) -> Result<(), String> {
    let tray = app.tray_by_id("main").ok_or("no tray icon")?;
    let menu = build_tray_menu(&app, &model).map_err(|e| e.to_string())?;
    tray.set_menu(Some(menu)).map_err(|e| e.to_string())
}

#[derive(Serialize)]
struct RecDto { path: String, seconds: f64, dropped: u32 }

/// Start recording an output (what it plays) or a channel to a 24-bit WAV in Music\\Re-Route Recordings. `name` is the file's name without extension.
#[tauri::command]
fn start_recording(app: AppHandle, side: String, index: usize, name: String, state: State<EngineState>) -> Result<String, String> {
    let engine = state.engine.lock().unwrap().clone().ok_or("engine not started")?;
    let dir = app.path().audio_dir().map_err(|e| e.to_string())?.join("Re-Route Recordings");
    let stem: String = name.chars().map(|c| if c.is_alphanumeric() || " -_().,".contains(c) { c } else { '_' }).collect();
    let stem = stem.trim().trim_matches('.').to_string();
    let stem = if stem.is_empty() { "Recording".to_string() } else { stem };
    let mut path = dir.join(format!("{stem}.wav"));
    let mut n = 2;
    while path.exists() { path = dir.join(format!("{stem} ({n}).wav")); n += 1; }
    let s = if side == "sink" { Side::Sink } else { Side::Source };
    engine.start_recording(s, index, path.clone())?;
    Ok(path.to_string_lossy().into_owned())
}

/// Stop a recording and finish its file.
#[tauri::command]
fn stop_recording(side: String, index: usize, state: State<EngineState>) -> Result<RecDto, String> {
    let engine = state.engine.lock().unwrap().clone().ok_or("engine not started")?;
    let s = if side == "sink" { Side::Sink } else { Side::Source };
    let sum = engine.stop_recording(s, index)?;
    Ok(RecDto { path: sum.path.to_string_lossy().into_owned(), seconds: sum.frames as f64 / 48_000.0, dropped: sum.dropped_blocks })
}

/// Finish every running recording (before an update installs, which ends the process without an exit event).
#[tauri::command]
fn finish_recordings(state: State<EngineState>) {
    finish_all_recordings(&state);
}

fn finish_all_recordings(state: &EngineState) {
    if let Some(engine) = state.engine.lock().unwrap().clone() { engine.stop_all_recordings(); }
}

/// Show a file in Explorer.
#[tauri::command]
fn reveal_file(path: String) -> Result<(), String> {
    { use std::os::windows::process::CommandExt; std::process::Command::new("explorer").raw_arg(format!("/select,\"{}\"", path.replace('/', "\\"))).spawn() }.map(|_| ()).map_err(|e| e.to_string())
}

/// Decode (or fetch from the cache) a sound file. Sounds are kept in memory, so they're limited to 5 minutes.
fn load_sound_data(state: &EngineState, path: &str) -> Result<Arc<Vec<f32>>, String> {
    if let Some(d) = state.sounds.lock().unwrap().get(path) { return Ok(d.clone()); }
    let data = Arc::new(reroute_engine::decode_file(std::path::Path::new(path), 300.0)?);
    state.sounds.lock().unwrap().insert(path.to_string(), data.clone());
    Ok(data)
}

/// Load a sound for the soundboard; returns its length in seconds.
#[tauri::command]
async fn load_sound(path: String, state: State<'_, EngineState>) -> Result<f64, String> {
    let d = load_sound_data(&state, &path)?;
    Ok(d.len() as f64 / 2.0 / 48_000.0)
}

/// Play a sound now (it can overlap others). Returns the voice id.
#[tauri::command]
async fn play_sound(path: String, gain: f32, looped: bool, state: State<'_, EngineState>) -> Result<u32, String> {
    let engine = state.engine.lock().unwrap().clone().ok_or("engine not started")?;
    let d = load_sound_data(&state, &path)?;
    Ok(engine.play_sample(d, gain, looped))
}

#[tauri::command]
fn stop_sound(id: u32, state: State<EngineState>) -> Result<(), String> {
    state.engine.lock().unwrap().clone().ok_or("engine not started")?.stop_voice(id);
    Ok(())
}

#[tauri::command]
fn stop_all_sounds(state: State<EngineState>) -> Result<(), String> {
    state.engine.lock().unwrap().clone().ok_or("engine not started")?.stop_all_voices();
    Ok(())
}

/// Voice ids still playing.
#[tauri::command]
fn playing_sounds(state: State<EngineState>) -> Result<Vec<u32>, String> {
    Ok(state.engine.lock().unwrap().clone().ok_or("engine not started")?.playing_voices())
}

/// Free a sound's memory (when its pad is removed).
#[tauri::command]
fn forget_sound(path: String, state: State<EngineState>) {
    state.sounds.lock().unwrap().remove(&path);
}

/// Make a channel lower itself while another one is loud (`trigger` = None turns it off).
#[tauri::command]
fn set_duck(id: u32, trigger: Option<u32>, threshold: f32, reduction: f32, attack: f32, release: f32, state: State<EngineState>) -> Result<(), String> {
    let engine = state.engine.lock().unwrap().clone().ok_or("engine not started")?;
    let cfg = trigger.map(|t| reroute_engine::DuckCfg { trigger: t as usize, threshold_db: threshold, reduction_db: reduction, attack_ms: attack, release_ms: release });
    engine.set_duck(id, cfg)
}

/// Create a channel: a virtual strip that mixes its members (apps, devices, other channels).
#[tauri::command]
fn create_channel(state: State<EngineState>) -> Result<u32, String> {
    state.engine.lock().unwrap().clone().ok_or("engine not started")?.add_channel()
}

/// Register a capture input and return its id (shared: the same app/device always maps to one input).
/// `kind`: "mic" (key = capture device id), "system" (key = output device id; captures what it plays)
/// or "app" (key = exe name).
#[tauri::command]
fn create_input(kind: String, key: String, pid: u32, state: State<EngineState>) -> Result<u32, String> {
    let engine = state.engine.lock().unwrap().clone().ok_or("engine not started")?;
    let mut map = state.inputs.lock().unwrap();
    let map_key = format!("{kind}:{key}");
    if let Some(&id) = map.get(&map_key) { return Ok(id); }
    let spec = match kind.as_str() {
        "mic" => SourceSpec::Device { device_id: key, loopback: false },
        "system" => SourceSpec::Device { device_id: key, loopback: true },
        "app" => SourceSpec::App { exe: key, pid },
        "board" => SourceSpec::Board,
        _ => return Err("unknown input kind".into()),
    };
    let id = engine.add_input(spec)?;
    map.insert(map_key, id);
    Ok(id)
}

/// Set what a channel is made of.
#[tauri::command]
fn set_channel_members(id: u32, inputs: Vec<u32>, channels: Vec<u32>, state: State<EngineState>) -> Result<(), String> {
    state.engine.lock().unwrap().clone().ok_or("engine not started")?.set_members(id, inputs, channels)
}

/// Reattach inputs whose app restarted; returns input ids still waiting (e.g. app not running).
#[tauri::command]
fn refresh_streams(state: State<EngineState>) -> Result<Vec<u32>, String> {
    Ok(state.engine.lock().unwrap().clone().ok_or("engine not started")?.refresh_streams())
}

/// The manual version of the hourly re-sync (clicking the health readout).
#[tauri::command]
fn resync_audio(state: State<EngineState>) -> Result<(), String> {
    state.engine.lock().unwrap().clone().ok_or("engine not started")?.resync();
    Ok(())
}

#[tauri::command]
fn remove_channel(id: u32, state: State<EngineState>) -> Result<(), String> {
    let engine = state.engine.lock().unwrap().clone().ok_or("engine not started")?;
    let _ = engine.stop_recording(Side::Source, id as usize); // a freed slot must not keep recording whatever reuses it
    engine.remove_channel(id);
    Ok(())
}

/// Create an output (mix). With no device it is virtual-only until one is assigned.
#[tauri::command]
fn create_mix(device_id: Option<String>, state: State<EngineState>) -> Result<u32, String> {
    let engine = state.engine.lock().unwrap().clone().ok_or("engine not started")?;
    engine.add_sink(SinkSpec { devices: device_id.into_iter().collect() })
}

#[tauri::command]
fn set_mix_device(id: u32, device_id: Option<String>, state: State<EngineState>) -> Result<Option<String>, String> {
    state.engine.lock().unwrap().clone().ok_or("engine not started")?.set_sink_devices(id, device_id.into_iter().collect())
}

/// Set every device an output plays to (empty = virtual-only).
#[tauri::command]
fn set_mix_devices(id: u32, device_ids: Vec<String>, state: State<EngineState>) -> Result<Option<String>, String> {
    state.engine.lock().unwrap().clone().ok_or("engine not started")?.set_sink_devices(id, device_ids)
}

/// Rename an audio device in Windows (like Sound settings → properties → rename). Returns the name it now shows.
#[tauri::command]
fn rename_endpoint(id: String, name: String) -> Result<String, String> {
    reroute_wasapi::set_endpoint_name(&id, &name)
}

// ---- MIDI input (hardware faders / knobs / buttons) ----------------------------------------------

#[derive(Default)]
struct MidiState { conn: Mutex<Option<midir::MidiInputConnection<()>>> }

#[derive(Serialize, Clone)]
struct MidiEvent { port: String, kind: &'static str, ch: u8, num: u8, value: u8 }

/// Turn a raw MIDI message into a simple event: control change ("cc"), pitch bend ("pb", used by motorised faders) or note ("note", value 0 = released).
fn parse_midi(port: &str, m: &[u8]) -> Option<MidiEvent> {
    let (status, d1, d2) = (*m.first()?, m.get(1).copied().unwrap_or(0), m.get(2).copied().unwrap_or(0));
    let ch = status & 0x0F;
    let (kind, num, value) = match status & 0xF0 {
        0xB0 => ("cc", d1, d2),
        0xE0 => ("pb", 0, d2), // most significant 7 bits of the 14-bit position
        0x90 => ("note", d1, d2),
        0x80 => ("note", d1, 0),
        _ => return None,
    };
    Some(MidiEvent { port: port.to_string(), kind, ch, num, value })
}

#[tauri::command]
fn midi_ports() -> Result<Vec<String>, String> {
    let input = midir::MidiInput::new("Re-Route").map_err(|e| e.to_string())?;
    Ok(input.ports().iter().filter_map(|p| input.port_name(p).ok()).collect())
}

/// Listen to one MIDI input (or stop with None). Each message is sent to the UI as a "midi" event.
#[tauri::command]
fn midi_open(name: Option<String>, app: AppHandle, state: State<MidiState>) -> Result<(), String> {
    *state.conn.lock().unwrap() = None; // closes the previous connection
    let Some(name) = name else { return Ok(()) };
    let input = midir::MidiInput::new("Re-Route").map_err(|e| e.to_string())?;
    let port = input.ports().into_iter().find(|p| input.port_name(p).is_ok_and(|n| n == name)).ok_or("that MIDI device isn't connected")?;
    let pname = name.clone();
    let conn = input.connect(&port, "re-route-in", move |_, msg, _| {
        if let Some(ev) = parse_midi(&pname, msg) { let _ = app.emit("midi", ev); }
    }, ()).map_err(|e| e.to_string())?;
    *state.conn.lock().unwrap() = Some(conn);
    Ok(())
}

// ---- start with Windows ----------------------------------------------------------------------------

#[tauri::command]
fn autostart_get(app: AppHandle) -> bool {
    use tauri_plugin_autostart::ManagerExt;
    app.autolaunch().is_enabled().unwrap_or(false)
}

#[tauri::command]
fn autostart_set(enabled: bool, app: AppHandle) -> Result<(), String> {
    use tauri_plugin_autostart::ManagerExt;
    let l = app.autolaunch();
    (if enabled { l.enable() } else { l.disable() }).map_err(|e| e.to_string())
}

// ---- Windows device volume link (hardware panels like PCPanel change a device's Windows volume/mute) ----

#[derive(Default)]
struct EndpointWatch { ids: Mutex<Vec<String>>, epoch: std::sync::atomic::AtomicU32 }

#[derive(Serialize, Clone)]
struct EndpointEvent { id: String, volume: f32, mute: bool }

/// Watch these devices' Windows volume and mute. Changes (and the first reading) are sent to the UI as "endpoint-volume" events.
#[tauri::command]
fn watch_endpoints(ids: Vec<String>, state: State<EndpointWatch>) {
    *state.ids.lock().unwrap() = ids;
    state.epoch.fetch_add(1, std::sync::atomic::Ordering::SeqCst); // makes the watcher report every device's current state again
}

#[tauri::command]
fn set_endpoint_volume(id: String, volume: f32, mute: bool) -> Result<(), String> {
    reroute_wasapi::set_endpoint_volume(&id, volume)?;
    reroute_wasapi::set_endpoint_mute(&id, mute)
}

fn start_endpoint_watch(app: AppHandle) {
    std::thread::spawn(move || {
        let mut last: HashMap<String, (f32, bool)> = HashMap::new();
        let mut epoch = 0;
        loop {
            std::thread::sleep(Duration::from_millis(100));
            let watch = app.state::<EndpointWatch>();
            let now = watch.epoch.load(std::sync::atomic::Ordering::SeqCst);
            if now != epoch { epoch = now; last.clear(); }
            let ids = watch.ids.lock().unwrap().clone();
            last.retain(|k, _| ids.contains(k));
            for id in ids {
                let Ok((v, m)) = reroute_wasapi::get_endpoint_volume(&id) else { continue };
                if last.get(&id).is_some_and(|&(lv, lm)| (lv - v).abs() < 0.004 && lm == m) { continue; }
                last.insert(id.clone(), (v, m));
                let _ = app.emit("endpoint-volume", EndpointEvent { id, volume: v, mute: m });
            }
        }
    });
}

#[tauri::command]
fn remove_mix(id: u32, state: State<EngineState>) -> Result<(), String> {
    let engine = state.engine.lock().unwrap().clone().ok_or("engine not started")?;
    let _ = engine.stop_recording(Side::Sink, id as usize);
    engine.remove_sink(id);
    Ok(())
}

// ---- virtual audio driver install/uninstall ------------------------------------------------------
// The app re-launches itself elevated as `reroute-app.exe --driver <install DIR | uninstall | status>`.
// That mode never opens a window; it reports through its exit code and a log in %TEMP%.
// Exit codes: status 0 running / 10 not installed / 11 problem; install 0 ok / 3 ok, reboot needed / 1 failed;
// uninstall 0 / 1; 2 = bad arguments.

mod api;
mod layout;

fn driver_log(line: &str) {
    use std::io::Write;
    let path = std::env::temp_dir().join("reroute-driver-setup.log");
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) { let _ = writeln!(f, "{line}"); }
}

fn driver_cli(args: &[String]) -> Option<i32> {
    let i = args.iter().position(|a| a == "--driver")?;
    Some(match args.get(i + 1).map(String::as_str) {
        Some("status") => match reroute_driver::status() {
            reroute_driver::DriverStatus::Running => 0,
            reroute_driver::DriverStatus::NotInstalled => 10,
            reroute_driver::DriverStatus::Problem(_) => 11,
        },
        Some("install") => match args.get(i + 2) {
            Some(dir) => match reroute_driver::install(std::path::Path::new(dir)) {
                Ok(reboot) => { driver_log(&format!("install ok from {dir} (reboot: {reboot})")); if reboot { 3 } else { 0 } }
                Err(e) => { driver_log(&format!("install FAILED from {dir}: {e}")); 1 }
            },
            None => 2,
        },
        Some("uninstall") => match reroute_driver::uninstall() {
            Ok(()) => { driver_log("uninstall ok"); 0 }
            Err(e) => { driver_log(&format!("uninstall FAILED: {e}")); 1 }
        },
        _ => 2,
    })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DriverInfo {
    /// "notInstalled" | "running" | "problem"
    state: &'static str,
    problem: Option<u32>,
    /// A driver package ships with this build (or REROUTE_DRIVER_PACKAGE points at one).
    package_available: bool,
}

/// Where the driver package lives: REROUTE_DRIVER_PACKAGE (testing), else the bundled `driver-package` resource folder.
fn driver_package_dir(app: &AppHandle) -> std::path::PathBuf {
    if let Ok(p) = std::env::var("REROUTE_DRIVER_PACKAGE") { return p.into(); }
    app.path().resource_dir().map(|d| d.join("driver-package")).unwrap_or_else(|_| "driver-package".into())
}

#[tauri::command]
fn driver_status(app: AppHandle) -> DriverInfo {
    let package_available = driver_package_dir(&app).join(reroute_driver::INF_NAME).is_file();
    match reroute_driver::status() {
        reroute_driver::DriverStatus::Running => DriverInfo { state: "running", problem: None, package_available },
        reroute_driver::DriverStatus::NotInstalled => DriverInfo { state: "notInstalled", problem: None, package_available },
        reroute_driver::DriverStatus::Problem(p) => DriverInfo { state: "problem", problem: Some(p), package_available },
    }
}

/// Install the bundled driver (shows the Windows administrator prompt). Blocks until done, so it runs on a worker thread.
#[tauri::command]
async fn driver_install(app: AppHandle) -> Result<String, String> {
    let dir = driver_package_dir(&app);
    if !dir.join(reroute_driver::INF_NAME).is_file() { return Err("this build doesn't include the driver package".into()); }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let args = format!("--driver install \"{}\"", dir.display());
    let code = tauri::async_runtime::spawn_blocking(move || reroute_driver::run_elevated_and_wait(&exe, &args))
        .await.map_err(|e| e.to_string())??;
    match code {
        0 => Ok("installed".into()),
        3 => Ok("installed; restart Windows to finish".into()),
        _ => Err("Windows rejected the driver. It may not be signed for this PC; details are in %TEMP%\\reroute-driver-setup.log".into()),
    }
}

#[tauri::command]
async fn driver_uninstall() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let code = tauri::async_runtime::spawn_blocking(move || reroute_driver::run_elevated_and_wait(&exe, "--driver uninstall"))
        .await.map_err(|e| e.to_string())??;
    if code == 0 { Ok(()) } else { Err("couldn't remove the driver; details are in %TEMP%\\reroute-driver-setup.log".into()) }
}

fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

fn main() {
    // Elevated helper mode: no window, just do the driver work and exit.
    if let Some(code) = driver_cli(&std::env::args().collect::<Vec<_>>()) { std::process::exit(code); }

    tauri::Builder::default()
        // Only one Re-Route at a time: starting another just brings the running one to the front.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.show();
                let _ = w.unminimize();
                let _ = w.set_focus();
            }
        }))
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        // Windows starts Re-Route with --minimized so it opens in the tray, not on top of whatever you're doing.
        .plugin(tauri_plugin_autostart::init(tauri_plugin_autostart::MacosLauncher::LaunchAgent, Some(vec!["--minimized"])))
        .manage(EngineState::default())
        .manage(MidiState::default())
        .manage(api::ApiState::default())
        .manage(EndpointWatch::default())
        .setup(|app| {
            api::start(app.handle().clone());
            start_endpoint_watch(app.handle().clone());
            // First run: start with Windows by default (the Settings button turns it off; the choice is remembered).
            if let Ok(dir) = app.path().app_data_dir() {
                let marker = dir.join("startup-initialised");
                if !marker.exists() {
                    use tauri_plugin_autostart::ManagerExt;
                    let _ = app.autolaunch().enable();
                    let _ = std::fs::create_dir_all(&dir);
                    let _ = std::fs::write(&marker, "1");
                }
            }
            // Closing the window hides it to the tray; audio keeps running. "Quit" in the tray menu exits.
            let show = MenuItem::with_id(app, "show", "Show Re-Route", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Quit Re-Route", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show, &quit])?;
            let mut tray = TrayIconBuilder::with_id("main")
                .tooltip("Re-Route")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, ev| match ev.id.as_ref() {
                    "show" => show_main(app),
                    "quit" => app.exit(0),
                    other => { let _ = app.emit("tray-action", other.to_string()); } // muteall, scene:…, out:…, ch:…, stopsounds: the UI does the work
                })
                .on_tray_icon_event(|tray, ev| {
                    if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = ev {
                        show_main(tray.app_handle());
                    }
                });
            if let Some(icon) = app.default_window_icon() { tray = tray.icon(icon.clone()); }
            tray.build(app)?;
            // The window is created hidden; show it unless Windows started us at sign-in (--minimized).
            if !std::env::args().any(|a| a == "--minimized") { show_main(app.handle()); }
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == "main" {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![watch_endpoints, set_endpoint_volume, autostart_get, autostart_set, resync_audio, finish_recordings, backup_layout, preserve_layout, api::api_reply, api::api_publish, midi_ports, midi_open, rename_endpoint, set_mix_devices, driver_status, driver_install, driver_uninstall, load_layout, save_layout, init_engine, list_catalog, engine_command, list_apps, set_tray_menu, load_sound, play_sound, stop_sound, stop_all_sounds, playing_sounds, forget_sound, set_duck, start_recording, stop_recording, reveal_file, app_output_get, app_output_set, create_channel, create_input, set_channel_members, refresh_streams, remove_channel, create_mix, set_mix_device, remove_mix, list_plugins, add_fx, add_builtin_fx, set_fx_param, remove_fx, set_fx_bypass, open_fx_editor])
        .build(tauri::generate_context!())
        .expect("error running Re-Route")
        // Exit covers tray Quit, restart and Windows sign-out/shutdown: finish WAV files before the process ends.
        .run(|app, event| if let tauri::RunEvent::Exit = event { finish_all_recordings(&app.state::<EngineState>()); });
}
