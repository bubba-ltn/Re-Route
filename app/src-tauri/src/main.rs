#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use reroute_core::{SinkId, SourceId};
use reroute_engine::{Command as EngineCommand, Engine, FxId, Side, SinkSpec, SourceSpec};
use reroute_vst::{Editor, EditorTarget, PluginInfo, VstEffect};
use reroute_wasapi::{list_app_sessions, list_devices, Flow};
use std::collections::HashMap;
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State};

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

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct NodeInfo { id: u32, name: String, kind: &'static str, device_id: String }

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

/// COM objects must stay on the UI thread. Sync Tauri commands run there, so state that holds
/// plugin objects is only ever touched from commands; this wrapper just satisfies Send/Sync.
struct UiThread<T>(T);
unsafe impl<T> Send for UiThread<T> {}
unsafe impl<T> Sync for UiThread<T> {}

struct FxRecord { target: EditorTarget, editor: Option<Editor> }

#[derive(Default)]
struct EngineState {
    plugins: Mutex<Vec<PluginInfo>>,
    fx: Mutex<Option<UiThread<HashMap<u32, FxRecord>>>>,
    engine: Mutex<Option<Arc<Engine>>>,
    /// "kind:key" -> source id, so re-adding the same input returns the same node.
    channels: Mutex<HashMap<String, u32>>,
    /// device id -> sink id.
    mixes: Mutex<HashMap<String, u32>>,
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
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(1));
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
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_millis(33));
        let frame = MeterFrame {
            src: (0..meter_engine.source_count()).map(|i| meters.take_source(i)).collect(),
            sink: (0..meter_engine.sink_count()).map(|i| meters.take_sink(i)).collect(),
        };
        if app.emit("meters", frame).is_err() { break; }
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

#[tauri::command]
fn remove_fx(id: u32, state: State<EngineState>) -> Result<(), String> {
    let engine = state.engine.lock().unwrap().clone().ok_or("engine not started")?;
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

/// Write the layout atomically (temp file + rename) so a crash mid-save can't corrupt it.
#[tauri::command]
fn save_layout(app: AppHandle, json: String) -> Result<(), String> {
    let p = layout_path(&app)?;
    let tmp = p.with_extension("json.tmp");
    std::fs::write(&tmp, json).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &p).map_err(|e| e.to_string())
}

/// Async so opening/closing streams (which can take 100 ms+) never stalls the UI thread.
#[tauri::command]
async fn engine_command(command: Command, state: State<'_, EngineState>) -> Result<(), String> {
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

/// Create a channel (input). `kind`: "mic" (key = capture device id), "system" (key = output device id,
/// captures what that output plays) or "app" (key = exe name). Idempotent per (kind, key).
#[tauri::command]
fn add_channel(kind: String, key: String, pid: u32, name: String, state: State<EngineState>) -> Result<NodeInfo, String> {
    let engine = state.engine.lock().unwrap().clone().ok_or("engine not started")?;
    let mut map = state.channels.lock().unwrap();
    let map_key = format!("{kind}:{key}");
    let (spec, kind_static) = match kind.as_str() {
        "mic" => (SourceSpec::Device { device_id: key.clone(), loopback: false }, "mic"),
        "system" => (SourceSpec::Device { device_id: key.clone(), loopback: true }, "system"),
        "app" => (SourceSpec::App { exe: key.clone(), pid }, "app"),
        _ => return Err("unknown channel kind".into()),
    };
    let id = match map.get(&map_key) {
        Some(&id) => id,
        None => { let id = engine.add_source(spec)?; map.insert(map_key, id); id }
    };
    Ok(NodeInfo { id, name, kind: kind_static, device_id: key })
}

/// Create an output (mix) that plays to a device. Idempotent per device.
#[tauri::command]
fn add_mix(device_id: String, name: String, state: State<EngineState>) -> Result<NodeInfo, String> {
    let engine = state.engine.lock().unwrap().clone().ok_or("engine not started")?;
    let mut map = state.mixes.lock().unwrap();
    let id = match map.get(&device_id) {
        Some(&id) => id,
        None => { let id = engine.add_sink(SinkSpec { device_id: device_id.clone() })?; map.insert(device_id.clone(), id); id }
    };
    Ok(NodeInfo { id, name, kind: "mix", device_id })
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .manage(EngineState::default())
        .invoke_handler(tauri::generate_handler![load_layout, save_layout, init_engine, list_catalog, engine_command, list_apps, add_channel, add_mix, list_plugins, add_fx, remove_fx, set_fx_bypass, open_fx_editor])
        .run(tauri::generate_context!())
        .expect("error running Re-Route");
}
