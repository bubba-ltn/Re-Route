//! Local control API (like Wave Link's): a WebSocket on 127.0.0.1:1825 speaking JSON-RPC 2.0.
//! Apps and hardware-panel software connect, read the state, push changes and get live updates.
//! The UI process owns the real state, so requests are handed to the web UI and its answer is sent back.
//! See docs/api.md.

use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::ErrorKind;
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State};
use tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tungstenite::{accept_hdr, http, Message};

pub const PORT: u16 = 1825;

struct Client { tx: mpsc::Sender<String>, meters: Arc<AtomicBool> }

#[derive(Default)]
pub struct ApiState {
    clients: Mutex<Vec<Client>>,
    pending: Mutex<HashMap<u64, mpsc::Sender<Result<Value, String>>>>,
    state: Mutex<Value>,
    next: Mutex<u64>,
}

/// Start listening (does nothing if the port is taken, e.g. a second copy of the app).
pub fn start(app: AppHandle) {
    let Ok(listener) = TcpListener::bind(("127.0.0.1", PORT)) else { return };
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let app = app.clone();
            std::thread::spawn(move || serve(app, stream));
        }
    });
}

fn serve(app: AppHandle, stream: TcpStream) {
    // Web pages can reach localhost too; only native programs (no Origin header) may control Re-Route.
    let check = |req: &Request, resp: Response| -> Result<Response, ErrorResponse> {
        if req.headers().contains_key("origin") {
            Err(http::Response::builder().status(403).body(Some("browsers are not allowed to control Re-Route".to_string())).unwrap())
        } else { Ok(resp) }
    };
    let _ = stream.set_nodelay(true);
    let Ok(mut ws) = accept_hdr(stream, check) else { return };
    let _ = ws.get_ref().set_read_timeout(Some(Duration::from_millis(30)));
    let api = app.state::<ApiState>();
    let (tx, rx) = mpsc::channel::<String>();
    let wants_meters = Arc::new(AtomicBool::new(false));
    api.clients.lock().unwrap().push(Client { tx, meters: wants_meters.clone() });
    let first = api.state.lock().unwrap().clone();
    if !first.is_null() { let _ = ws.send(Message::Text(notify(&first))); }
    loop {
        match ws.read() {
            Ok(Message::Text(t)) => {
                let reply = match serde_json::from_str::<Value>(&t) {
                    // Per-connection setting, so it is handled here rather than in the UI.
                    Ok(v) if v.get("method").and_then(Value::as_str) == Some("subscribeMeters") => {
                        let on = v.pointer("/params/enabled").and_then(Value::as_bool).unwrap_or(true);
                        wants_meters.store(on, Ordering::Relaxed);
                        json!({"jsonrpc": "2.0", "id": v.get("id").cloned().unwrap_or(Value::Null), "result": {"meters": on}}).to_string()
                    }
                    _ => respond(&app, &t),
                };
                if ws.send(Message::Text(reply)).is_err() { break; }
            }
            Ok(Message::Close(_)) => break,
            Ok(_) => {}
            Err(tungstenite::Error::Io(e)) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(_) => break,
        }
        for m in rx.try_iter() { if ws.send(Message::Text(m)).is_err() { return; } }
    }
}

fn notify(state: &Value) -> String { json!({"jsonrpc": "2.0", "method": "stateChanged", "params": state}).to_string() }

/// Handle one request and build the JSON-RPC response text.
fn respond(app: &AppHandle, text: &str) -> String {
    let Ok(req) = serde_json::from_str::<Value>(text) else {
        return json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": "invalid JSON"}}).to_string();
    };
    let id = req.get("id").cloned().unwrap_or(Value::Null);
    let method = req.get("method").and_then(Value::as_str).unwrap_or("").to_string();
    let params = req.get("params").cloned().unwrap_or(Value::Null);
    let api = app.state::<ApiState>();
    let result: Result<Value, String> = if method == "getState" {
        Ok(api.state.lock().unwrap().clone())
    } else {
        let n = { let mut g = api.next.lock().unwrap(); *g += 1; *g };
        let (tx, rx) = mpsc::channel();
        api.pending.lock().unwrap().insert(n, tx);
        if app.emit("api-request", json!({"reqId": n, "method": method, "params": params})).is_err() {
            api.pending.lock().unwrap().remove(&n);
            Err("Re-Route's window isn't available".into())
        } else {
            let r = rx.recv_timeout(Duration::from_secs(3)).unwrap_or_else(|_| Err("timed out".into()));
            api.pending.lock().unwrap().remove(&n);
            r
        }
    };
    match result {
        Ok(v) => json!({"jsonrpc": "2.0", "id": id, "result": v}),
        Err(e) => json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32000, "message": e}}),
    }.to_string()
}

/// The UI's answer to an `api-request`.
#[tauri::command]
pub fn api_reply(req_id: u64, ok: bool, value: Value, state: State<ApiState>) {
    if let Some(tx) = state.pending.lock().unwrap().remove(&req_id) {
        let _ = tx.send(if ok { Ok(value) } else { Err(value.as_str().unwrap_or("failed").to_string()) });
    }
}

/// The UI publishes its current state; it is kept for `getState` and pushed to every connected client.
#[tauri::command]
pub fn api_publish(snapshot: Value, state: State<ApiState>) {
    let msg = notify(&snapshot);
    *state.state.lock().unwrap() = snapshot;
    state.clients.lock().unwrap().retain(|c| c.tx.send(msg.clone()).is_ok());
}

/// Send live levels to the clients that asked for them (`subscribeMeters`). Levels are 0..1 on the same -60..0 dB scale the app's
/// meters use, keyed by the `id` of each output/channel in the state. `build` is only called when someone is listening.
pub fn push_meters(app: &AppHandle, build: impl FnOnce() -> Value) {
    let api = app.state::<ApiState>();
    let mut clients = api.clients.lock().unwrap();
    if !clients.iter().any(|c| c.meters.load(Ordering::Relaxed)) { return; }
    let msg = json!({"jsonrpc": "2.0", "method": "meters", "params": build()}).to_string();
    clients.retain(|c| !c.meters.load(Ordering::Relaxed) || c.tx.send(msg.clone()).is_ok());
}
