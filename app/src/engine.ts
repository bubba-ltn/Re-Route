// Engine adapter. In Tauri this forwards to the Rust engine; in a plain browser it is a no-op mock.
export type Command =
  | { type: "setCrosspoint"; src: number; sink: number; db: number | null }
  | { type: "setSourceGain"; src: number; db: number }
  | { type: "setSourceMute"; src: number; mute: boolean }
  | { type: "setSinkGain"; sink: number; db: number }
  | { type: "setSinkMute"; sink: number; mute: boolean };

export const inTauri = "__TAURI_INTERNALS__" in window;

/** Rejects with the engine's error message (e.g. a feedback loop or an unavailable device). */
export async function sendCommand(c: Command): Promise<void> {
  if (!inTauri) return;
  const { invoke } = await import("@tauri-apps/api/core");
  await invoke("engine_command", { command: c });
}

export interface NodeInfo { id: number; name: string; kind: string; deviceId: string }
export interface DeviceDto { id: string; name: string }
export interface Catalog { captures: DeviceDto[]; renders: DeviceDto[] }

const invoke = async <T,>(cmd: string, args?: Record<string, unknown>) => (await import("@tauri-apps/api/core")).invoke<T>(cmd, args);

export const initEngine = () => invoke<Catalog>("init_engine");
export const listCatalog = () => invoke<Catalog>("list_catalog");

export async function onMeters(cb: (src: number[], sink: number[]) => void): Promise<() => void> {
  const { listen } = await import("@tauri-apps/api/event");
  return listen<{ src: number[]; sink: number[] }>("meters", e => cb(e.payload.src, e.payload.sink));
}

export interface AppInfo { exe: string; pid: number; active: boolean }
export const listApps = () => invoke<AppInfo[]>("list_apps");
/** kind: "mic" (key = capture device id) | "system" (key = output device id) | "app" (key = exe). */
export const addChannel = (kind: "mic" | "system" | "app", key: string, pid: number, name: string) => invoke<NodeInfo>("add_channel", { kind, key, pid, name });
export const addMix = (deviceId: string, name: string) => invoke<NodeInfo>("add_mix", { deviceId, name });

export interface PluginInfo { name: string; vendor: string; category: string; path: string; cid: string }
export interface FxInfo { id: number; name: string }
const call = async <T,>(cmd: string, args?: Record<string, unknown>) => (await import("@tauri-apps/api/core")).invoke<T>(cmd, args);
export const listPlugins = (rescan = false) => call<PluginInfo[]>("list_plugins", { rescan });
export const addFx = (side: "source" | "sink", index: number, p: PluginInfo) => call<FxInfo>("add_fx", { side, index, path: p.path, cid: p.cid });
export const removeFx = (id: number) => call<void>("remove_fx", { id });
export const setFxBypass = (id: number, bypass: boolean) => call<void>("set_fx_bypass", { id, bypass });
export const openFxEditor = (id: number) => call<void>("open_fx_editor", { id });

export interface Health { underruns: number; drops: number; lateTicks: number; maxWorkUs: number }
export async function onHealth(cb: (h: Health) => void): Promise<() => void> {
  const { listen } = await import("@tauri-apps/api/event");
  return listen<Health>("health", e => cb(e.payload));
}

export const loadLayout = () => invoke<string | null>("load_layout");
export const saveLayout = (json: string) => invoke<void>("save_layout", { json });
