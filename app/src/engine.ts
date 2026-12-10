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
export interface Topology { sources: NodeInfo[]; sinks: NodeInfo[] }

export async function initEngine(): Promise<Topology> {
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke<Topology>("init_engine");
}

export async function onMeters(cb: (src: number[], sink: number[]) => void): Promise<() => void> {
  const { listen } = await import("@tauri-apps/api/event");
  return listen<{ src: number[]; sink: number[] }>("meters", e => cb(e.payload.src, e.payload.sink));
}

export interface AppInfo { exe: string; pid: number; active: boolean }
export async function listApps(): Promise<AppInfo[]> {
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke<AppInfo[]>("list_apps");
}
export async function addAppSource(exe: string, pid: number): Promise<NodeInfo> {
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke<NodeInfo>("add_app_source", { exe, pid });
}
