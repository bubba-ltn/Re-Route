#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use reroute_core::{SinkId, SourceId};
use reroute_engine::{Command as EngineCommand, Engine, SinkSpec, SourceSpec};
use reroute_wasapi::{list_app_sessions, list_devices, Flow};
use std::collections::HashMap;
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter, State};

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

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct NodeInfo { id: u32, name: String, kind: &'static str, device_id: String }

#[derive(Serialize)]
struct Topology { sources: Vec<NodeInfo>, sinks: Vec<NodeInfo> }

#[derive(Serialize, Clone)]
struct MeterFrame { src: Vec<f32>, sink: Vec<f32> }

#[derive(Serialize)]
struct AppInfo { exe: String, pid: u32, active: bool }

#[derive(Default)]
struct EngineState {
    engine: Mutex<Option<Arc<Engine>>>,
    /// exe name -> source id, so adding the same app twice returns the same node.
    apps: Mutex<HashMap<String, u32>>,
}

/// Enumerate devices, start the engine (streams open lazily as cables are made) and the meter feed.
/// Sources: every capture device plus a loopback of every output. Sinks: every output.
#[tauri::command]
fn init_engine(app: AppHandle, state: State<EngineState>) -> Result<Topology, String> {
    let mut slot = state.engine.lock().unwrap();
    if slot.is_some() { return Err("engine already started".into()); }

    let devs = list_devices()?;
    let captures = devs.iter().filter(|d| d.flow == Flow::Capture);
    let renders: Vec<_> = devs.iter().filter(|d| d.flow == Flow::Render).collect();

    let (mut sources, mut specs) = (Vec::new(), Vec::new());
    for d in captures {
        sources.push(NodeInfo { id: sources.len() as u32, name: d.name.clone(), kind: "mic", device_id: d.id.clone() });
        specs.push(SourceSpec::Device { device_id: d.id.clone(), loopback: false });
    }
    for d in &renders {
        sources.push(NodeInfo { id: sources.len() as u32, name: format!("{} (system)", d.name), kind: "system", device_id: d.id.clone() });
        specs.push(SourceSpec::Device { device_id: d.id.clone(), loopback: true });
    }
    let sinks: Vec<NodeInfo> = renders.iter().enumerate()
        .map(|(i, d)| NodeInfo { id: i as u32, name: d.name.clone(), kind: "physical-out", device_id: d.id.clone() }).collect();
    let sink_specs = renders.iter().map(|d| SinkSpec { device_id: d.id.clone() }).collect();

    let engine = Arc::new(Engine::new(specs, sink_specs)?);
    let n_sink = sinks.len();
    let meters = engine.meters.clone();
    let meter_engine = engine.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_millis(33));
        let frame = MeterFrame {
            src: (0..meter_engine.source_count()).map(|i| meters.take_source(i)).collect(),
            sink: (0..n_sink).map(|i| meters.take_sink(i)).collect(),
        };
        if app.emit("meters", frame).is_err() { break; }
    });
    *slot = Some(engine);
    Ok(Topology { sources, sinks })
}

#[tauri::command]
fn engine_command(command: Command, state: State<EngineState>) -> Result<(), String> {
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

/// Add an app as a routable source (idempotent per exe).
#[tauri::command]
fn add_app_source(exe: String, pid: u32, state: State<EngineState>) -> Result<NodeInfo, String> {
    let engine = state.engine.lock().unwrap().clone().ok_or("engine not started")?;
    let mut apps = state.apps.lock().unwrap();
    let id = match apps.get(&exe) {
        Some(&id) => id,
        None => {
            let id = engine.add_source(SourceSpec::App { exe: exe.clone(), pid })?;
            apps.insert(exe.clone(), id);
            id
        }
    };
    Ok(NodeInfo { id, name: exe, kind: "app", device_id: String::new() })
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .manage(EngineState::default())
        .invoke_handler(tauri::generate_handler![init_engine, engine_command, list_apps, add_app_source])
        .run(tauri::generate_context!())
        .expect("error running Re-Route");
}
