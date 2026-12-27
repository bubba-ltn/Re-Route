import { inTauri } from "./engine";
import { dbToPct, pctToDb } from "./levels";
import { setMonitoring, stopAllMonitoring } from "./actions";
import { Node, useStore } from "./store";
import { recallScene, saveScene, useScenes } from "./scenes";
import { triggerPad, useBoard } from "./board";

// The local control API (WebSocket, see docs/api.md): this file answers requests and publishes the state.

const pct = (db: number) => dbToPct(db);

/** Everything a controller needs to show or drive: outputs and channels with volume (0-100), mute, devices and cables. */
export function snapshot() {
  const st = useStore.getState();
  const monitored = st.sinks.filter(n => n.monitors?.length);
  // `monitor` is the older single-output view: the most recently monitored output (see outputs[].monitors for all of them)
  const main = monitored.find(n => n.uid === st.monitorRecent.uid) ?? monitored[0];
  const mainDevices = main?.monitors ?? st.monitorRecent.devices;
  return {
    version: 1,
    outputs: st.sinks.map(n => ({ id: n.id, uid: n.uid, name: n.name, volume: pct(st.sinkGain[n.id] ?? 0), mute: !!st.sinkMute[n.id], devices: (n.devices ?? []).map(d => d.name), monitored: !!n.monitors?.length, monitors: (n.monitors ?? []).map(d => d.name) })),
    channels: st.sources.map(n => ({ id: n.id, uid: n.uid, name: n.name, volume: pct(st.srcGain[n.id] ?? 0), mute: !!st.srcMute[n.id] })),
    cables: Object.entries(st.xp).flatMap(([k, db]) => {
      const [s, t] = k.split(":").map(Number);
      const ch = st.sources.find(n => n.id === s), out = st.sinks.find(n => n.id === t);
      return ch && out ? [{ channel: ch.uid, output: out.uid, volume: pct(db), mute: !!st.xpMute[k] }] : [];
    }),
    monitor: { output: main?.uid ?? null, device: mainDevices[0]?.name ?? null, devices: mainDevices.map(d => d.name) },
    sounds: useBoard.getState().pads.map(s => ({ id: s.id, name: s.name })),
    scenes: useScenes.getState().scenes.map(s => ({ id: s.id, name: s.name, active: useScenes.getState().active === s.id })),
  };
}

function find(side: "sink" | "source", p: any): Node {
  const st = useStore.getState();
  const list = side === "sink" ? st.sinks : st.sources;
  const n = (p?.uid && list.find(x => x.uid === p.uid)) || (p?.name && list.find(x => x.name.toLowerCase() === String(p.name).toLowerCase()));
  if (!n) throw new Error(`no ${side === "sink" ? "output" : "channel"} "${p?.uid ?? p?.name ?? ""}"`);
  return n;
}
const num = (v: unknown, what: string) => { if (typeof v !== "number" || Number.isNaN(v)) throw new Error(`${what} must be a number`); return v; };
const clampPct = (v: number) => Math.max(0, Math.min(100, Math.round(v)));

/** Run one API method. Throws on bad input; the message goes back to the client. */
export async function handleApi(method: string, p: any): Promise<unknown> {
  const st = useStore.getState();
  const gainOf = (side: "sink" | "source", n: Node) => (side === "sink" ? st.sinkGain : st.srcGain)[n.id] ?? 0;
  const setGain = (side: "sink" | "source", n: Node, percent: number) => (side === "sink" ? st.setSinkGain : st.setSrcGain)(n.id, pctToDb(clampPct(percent)));
  const setMute = (side: "sink" | "source", n: Node, m: boolean | "toggle") => {
    const cur = !!(side === "sink" ? st.sinkMute : st.srcMute)[n.id];
    (side === "sink" ? st.setSinkMute : st.setSrcMute)(n.id, m === "toggle" ? !cur : !!m);
  };
  const m = method.match(/^(set|adjust)(Output|Channel)(Volume|Mute)$/);
  if (m) {
    const side = m[2] === "Output" ? "sink" : "source";
    const n = find(side, p);
    if (m[1] === "set" && m[3] === "Volume") setGain(side, n, num(p.volume, "volume"));
    else if (m[1] === "adjust" && m[3] === "Volume") setGain(side, n, pct(gainOf(side, n)) + num(p.delta, "delta"));
    else if (m[3] === "Mute" && m[1] === "set") setMute(side, n, p.mute === undefined ? "toggle" : p.mute);
    else throw new Error(`unknown method ${method}`);
    return snapshot();
  }
  if (method === "setMonitorOutput") {
    // output: name/uid to start monitoring, or null to stop (everywhere, or only for `from`). Devices are chosen in the app.
    const want = p?.output ?? p?.from;
    if (want == null) { await stopAllMonitoring(); return snapshot(); }
    await setMonitoring(find("sink", { uid: want, name: want }).uid, p?.output != null);
    return snapshot();
  }
  if (method === "recallScene") {
    const which = String(p?.scene ?? p?.name ?? p?.id ?? "");
    if (!recallScene(which)) throw new Error(`no scene "${which}"`);
    return snapshot();
  }
  if (method === "playSound") {
    const which = String(p?.sound ?? p?.name ?? "").toLowerCase();
    const pad = useBoard.getState().pads.find(x => x.id === which || x.name.toLowerCase() === which);
    if (!pad) throw new Error(`no sound "${which}"`);
    triggerPad(pad.id);
    return snapshot();
  }
  if (method === "saveScene") { saveScene(String(p?.name ?? "")); return snapshot(); }
  throw new Error(`unknown method ${method}`);
}

let started = false;
export async function startApi() {
  if (!inTauri || started) return;
  started = true;
  const { invoke } = await import("@tauri-apps/api/core");
  const { listen } = await import("@tauri-apps/api/event");
  await listen<{ reqId: number; method: string; params: unknown }>("api-request", async ev => {
    const { reqId, method, params } = ev.payload;
    try { await invoke("api_reply", { reqId, ok: true, value: (await handleApi(method, params)) ?? null }); }
    catch (e) { await invoke("api_reply", { reqId, ok: false, value: e instanceof Error ? e.message : String(e) }); }
  });
  let queued = false; // coalesce changes within one tick; no timers, which a hidden/background window throttles
  let last = "";
  const publish = () => {
    const snap = snapshot(), json = JSON.stringify(snap);
    if (json !== last) { last = json; invoke("api_publish", { snapshot: snap }).catch(() => {}); }
  };
  useScenes.subscribe(() => { if (!queued) { queued = true; queueMicrotask(() => { queued = false; publish(); }); } });
  useStore.subscribe(() => { if (queued) return; queued = true; queueMicrotask(() => { queued = false; publish(); }); });
  publish();
}
