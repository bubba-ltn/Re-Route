// Engine adapter. In Tauri this forwards to the Rust engine; in a plain browser it is a no-op mock.
export type Command =
  | { type: "setCrosspoint"; src: number; sink: number; db: number | null }
  | { type: "setSourceGain"; src: number; db: number }
  | { type: "setSourceMute"; src: number; mute: boolean }
  | { type: "setSinkGain"; sink: number; db: number }
  | { type: "setSinkMute"; sink: number; mute: boolean };

export const inTauri = "__TAURI_INTERNALS__" in window;

/** Rejects when the engine refuses the command (e.g. a feedback loop). Resolves to a warning when it was applied
 *  but an output device wouldn't open yet (the engine keeps retrying), otherwise null. */
export async function sendCommand(c: Command): Promise<string | null> {
  if (!inTauri) return null;
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke<string | null>("engine_command", { command: c });
}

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
export interface RecResult { path: string; seconds: number; dropped: number }
/** Record an output or channel to a WAV in Music\\Re-Route Recordings; resolves to the file path. */
export const startRecording = (side: "source" | "sink", index: number, name: string) => invoke<string>("start_recording", { side, index, name });
export const stopRecording = (side: "source" | "sink", index: number) => invoke<RecResult>("stop_recording", { side, index });
export const revealFile = (path: string) => invoke<void>("reveal_file", { path });
/** Soundboard: decode a file (resolves to its length in seconds), play it (resolves to a voice id), stop. */
export const loadSound = (path: string) => invoke<number>("load_sound", { path });
export const playSound = (path: string, gain: number, looped: boolean) => invoke<number>("play_sound", { path, gain, looped });
export const stopSound = (id: number) => invoke<void>("stop_sound", { id });
export const stopAllSounds = () => invoke<void>("stop_all_sounds");
export const playingSounds = () => invoke<number[]>("playing_sounds");
export const forgetSound = (path: string) => invoke<void>("forget_sound", { path });
/** Where an app's own sound plays (device id, or null = Windows default). */
export const appOutputGet = (exe: string) => invoke<string | null>("app_output_get", { exe });
export const appOutputSet = (exe: string, endpoint: string | null) => invoke<void>("app_output_set", { exe, endpoint });
/** Engine ids are reused after removal; the UI keeps its own stable uid per node. */
export const createChannel = () => invoke<number>("create_channel");
/** A capture input (app, microphone, or an output's system audio). Same kind+key always returns the same id. */
export const createInput = (kind: "mic" | "system" | "app" | "board", key: string, pid = 0) => invoke<number>("create_input", { kind, key, pid });
/** What a channel is made of: capture inputs and other channels (engine ids). */
export const setChannelMembers = (id: number, inputs: number[], channels: number[]) => invoke<void>("set_channel_members", { id, inputs, channels });
/** Reattach apps that restarted; returns the input ids still waiting (e.g. app not running). */
export const refreshStreams = () => invoke<number[]>("refresh_streams");
export const removeChannel = (id: number) => invoke<void>("remove_channel", { id });
export const createMix = (deviceId: string | null) => invoke<number>("create_mix", { deviceId });
export const setMixDevice = (id: number, deviceId: string | null) => invoke<string | null>("set_mix_device", { id, deviceId });
/** Every device an output plays to (empty = virtual-only). Resolves like `sendCommand`. */
export const setMixDevices = (id: number, deviceIds: string[]) => invoke<string | null>("set_mix_devices", { id, deviceIds });
/** Rename a Windows audio device; resolves to the name it now shows. */
export const renameEndpoint = (id: string, name: string) => invoke<string>("rename_endpoint", { id, name });
export const removeMix = (id: number) => invoke<void>("remove_mix", { id });

export interface PluginInfo { name: string; vendor: string; category: string; path: string; cid: string }
export interface FxInfo { id: number; name: string }
const call = async <T,>(cmd: string, args?: Record<string, unknown>) => (await import("@tauri-apps/api/core")).invoke<T>(cmd, args);
export const listPlugins = (rescan = false) => call<PluginInfo[]>("list_plugins", { rescan });
export const addFx = (side: "source" | "sink", index: number, p: PluginInfo) => call<FxInfo>("add_fx", { side, index, path: p.path, cid: p.cid });
export interface FxParam { key: string; label: string; min: number; max: number; value: number; unit: string }
export interface BuiltinFxInfo { id: number; name: string; kind: string; params: FxParam[] }
/** Add a built-in effect (denoise, gate, eq, compressor, limiter), optionally with saved settings. */
export const addBuiltinFx = (side: "source" | "sink", index: number, kind: string, settings?: Record<string, number>) => call<BuiltinFxInfo>("add_builtin_fx", { side, index, kind, settings: settings ?? null });
export const setFxParam = (id: number, key: string, value: number) => call<void>("set_fx_param", { id, key, value });
export const removeFx = (id: number) => call<void>("remove_fx", { id });
export const setFxBypass = (id: number, bypass: boolean) => call<void>("set_fx_bypass", { id, bypass });
export const openFxEditor = (id: number) => call<void>("open_fx_editor", { id });

/** Flush the audio buffers and zero the health counters (also happens by itself every hour; a recording postpones that). */
export const resyncAudio = () => invoke<void>("resync_audio");
export interface Health { underruns: number; drops: number; lateTicks: number; maxWorkUs: number }
export async function onHealth(cb: (h: Health) => void): Promise<() => void> {
  const { listen } = await import("@tauri-apps/api/event");
  return listen<Health>("health", e => cb(e.payload));
}

/** Finish every running recording's file. */
export const finishRecordings = () => invoke<void>("finish_recordings");

export const loadLayout = () => invoke<string | null>("load_layout");
/** Keep the layout that just loaded as the previous-good backup. */
export const backupLayout = () => invoke<void>("backup_layout");
/** Copy a layout that couldn't be loaded aside; resolves to the copy's path. */
export const preserveLayout = () => invoke<string>("preserve_layout");
export const saveLayout = (json: string) => invoke<void>("save_layout", { json });

export interface DriverInfo { state: "notInstalled" | "running" | "problem"; problem?: number; packageAvailable: boolean }
export const driverStatus = () => invoke<DriverInfo>("driver_status");
export const driverInstall = () => invoke<string>("driver_install");
export const driverUninstall = () => invoke<void>("driver_uninstall");
