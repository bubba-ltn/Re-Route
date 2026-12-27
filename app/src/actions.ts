import { addBuiltinFx, listCatalog, renameEndpoint, createChannel, createInput, createMix, inTauri, removeMix, setChannelMembers, setFxBypass, setMixDevices } from "./engine";
import { Device, Member, Node, useStore, uuid } from "./store";
import { windowsName } from "./cables";
import { pctToDb } from "./levels";

export const DEFAULT_CHANNEL_PCT = 80;

/** Built-in effects, in the order a voice chain wants them. */
export const BUILTIN_FX = [
  { kind: "denoise", name: "Noise suppression" },
  { kind: "gate", name: "Noise gate" },
  { kind: "eq", name: "EQ" },
  { kind: "compressor", name: "Compressor" },
  { kind: "limiter", name: "Limiter" },
];

/** Add a built-in effect to a channel's or output's chain. `settings` and `bypass` restore a saved one. */
export async function addBuiltin(side: "source" | "sink", index: number, kind: string, settings?: Record<string, number>, bypass = false) {
  const info = await addBuiltinFx(side, index, kind, settings);
  const k = `${side}:${index}`;
  useStore.getState().addFxSlot(k, { id: info.id, name: info.name, bypass: false, builtin: { kind, params: info.params } });
  if (bypass) { useStore.getState().updateFxSlot(k, info.id, { bypass: true }); await setFxBypass(info.id, true); }
  return info;
}

/** One click: noise suppression, gate, a little EQ, compressor and limiter, tuned for a microphone. */
export async function addVoiceChain(side: "source" | "sink", index: number) {
  await addBuiltin(side, index, "denoise");
  await addBuiltin(side, index, "gate", { threshold: -45 });
  await addBuiltin(side, index, "eq", { low: -3, high: 2 });
  await addBuiltin(side, index, "compressor");
  await addBuiltin(side, index, "limiter");
}

export const DEFAULT_CHANNELS = ["System", "Browser", "Stream", "Music", "Game", "AUX"];

let demoId = 100;

/** Point an engine output at devices; the choice stands even if one won't open yet (that is shown, and retried). */
async function playTo(id: number, deviceIds: string[]) {
  const warning = await setMixDevices(id, deviceIds);
  if (warning) useStore.setState({ error: warning });
}

/** Push a channel's member list to the engine (creating capture inputs as needed). */
export async function syncMembers(id: number): Promise<void> {
  const st = useStore.getState();
  const node = st.sources.find(n => n.id === id);
  if (!node || !inTauri) return;
  const inputs: number[] = [];
  const members = [...(node.members ?? [])];
  for (let i = 0; i < members.length; i++) {
    const m = members[i];
    if (m.type !== "input" || m.missing) continue;
    const inputId = await createInput(m.kind, m.key, m.pid ?? 0);
    inputs.push(inputId);
    if (m.inputId !== inputId) members[i] = { ...m, inputId };
  }
  const channels = members.flatMap(m => (m.type === "channel" ? st.sources.filter(n => n.uid === m.uid).map(n => n.id) : []));
  await setChannelMembers(id, inputs, channels);
  st.patchNode("source", id, { members });
}

/** Create a virtual channel (a strip that mixes whatever you put in it). */
export async function newChannel(name: string, members: Member[] = [], uid: string = uuid()): Promise<Node> {
  const id = inTauri ? await createChannel() : demoId++;
  const node: Node = { id, uid, name, kind: "channel", members };
  useStore.getState().addSource(node);
  useStore.getState().setSrcGain(id, pctToDb(DEFAULT_CHANNEL_PCT)); // new sources start at 80% (restoring a layout overrides this)
  if (members.length) await syncMembers(id);
  return node;
}

/** Replace a channel's members. */
export async function setMembers(id: number, members: Member[]) {
  const prev = useStore.getState().sources.find(n => n.id === id)?.members;
  useStore.getState().patchNode("source", id, { members });
  try { await syncMembers(id); }
  catch (e) { useStore.getState().patchNode("source", id, { members: prev ?? [] }); throw e; }
}

/** Create an output. With no devices it is virtual-only (mixed and metered, plays nowhere yet).
 *  `missing` lists device ids that aren't present right now: kept on the output but not opened. */
export async function newMix(name: string, devices: Device[] = [], uid: string = uuid(), missing: string[] = []): Promise<Node> {
  const live = devices.filter(d => !missing.includes(d.id));
  const id = inTauri ? await createMix(null) : demoId++;
  if (inTauri && live.length) await playTo(id, live.map(d => d.id));
  const node: Node = { id, uid, name, kind: "mix", devices, missing };
  useStore.getState().addSink(node);
  useStore.getState().setSinkGain(id, pctToDb(DEFAULT_CHANNEL_PCT)); // new outputs start at 80% (restoring a layout overrides this)
  return node;
}

const sinkById = (id: number) => useStore.getState().sinks.find(n => n.id === id);

/** Everything an output is chosen to play on: its "plays to" devices and its monitors, each once. */
const chosenIds = (n: Pick<Node, "devices" | "monitors">) => [...new Set([...(n.devices ?? []), ...(n.monitors ?? [])].map(d => d.id))];

/** Give the engine the output's devices and monitors together (absent ones are not opened). Rejects if the engine refuses. */
async function pushDevices(id: number) {
  const n = sinkById(id);
  if (n && inTauri) await playTo(id, chosenIds(n).filter(d => !n.missing?.includes(d)));
}

/** Like `pushDevices`, but a monitor the engine refuses (it would feed back) never stops the "plays to" devices being applied. */
export async function applyDevices(id: number) {
  try { await pushDevices(id); }
  catch (e) {
    const n = sinkById(id);
    if (!n?.monitors?.length) throw e;
    await playTo(id, (n.devices ?? []).map(d => d.id).filter(d => !n.missing?.includes(d)));
    useStore.setState({ error: `"${n.name}" isn't playing on its monitors: ${e}` });
  }
}

/** Set every device an output plays to (empty = virtual only). Its monitors are left as they are. */
export async function changeMixDevices(id: number, devices: Device[]) {
  const node = sinkById(id);
  if (!node) return;
  const chosen = chosenIds({ devices, monitors: node.monitors });
  const missing = (node.missing ?? []).filter(m => chosen.includes(m));
  useStore.getState().patchNode("sink", id, { devices, missing });
  try { await applyDevices(id); }
  catch (e) { useStore.getState().patchNode("sink", id, { devices: node.devices, missing: node.missing }); throw e; }
}

let reviving = false;
/** Devices that weren't there at startup stay chosen: a channel's mic or system audio, an output's device and a
 *  monitor device are all picked up when they show up (call every few seconds). */
export async function reviveMissingDevices() {
  if (!inTauri || reviving) return;
  const { sources, sinks } = useStore.getState();
  if (!sinks.some(n => n.missing?.length) && !sources.some(n => n.members?.some(m => m.type === "input" && m.missing))) return;
  reviving = true;
  try {
    const cat = await listCatalog();
    const captures = new Set(cat.captures.map(d => d.id)), renders = new Set(cat.renders.map(d => d.id));
    const back = (m: Member) => m.type === "input" && !!m.missing && (m.kind === "mic" ? captures.has(m.key) : m.kind === "system" && renders.has(m.key));
    for (const { id } of useStore.getState().sources) {
      const members = useStore.getState().sources.find(n => n.id === id)?.members ?? [];
      // setMembers puts the old list back if it fails, so it is tried again next time
      if (members.some(back)) await setMembers(id, members.map(m => (back(m) ? { ...m, missing: false } : m))).catch(() => {});
    }
    for (const n of useStore.getState().sinks) {
      const miss = n.missing ?? [];
      const still = miss.filter(id => !renders.has(id));
      if (still.length === miss.length) continue;
      useStore.getState().patchNode("sink", n.id, { missing: still });
      await applyDevices(n.id).catch(() => {});
    }
  } finally { reviving = false; }
}

/** Add one device to an output, or remove it if it's already there. */
export async function toggleMixDevice(id: number, device: Device) {
  const node = useStore.getState().sinks.find(n => n.id === id);
  const cur = node?.devices ?? [];
  await changeMixDevices(id, cur.some(d => d.id === device.id) ? cur.filter(d => d.id !== device.id) : [...cur, device]);
}

/** Show a VB cable in Windows as "<name> | Re-Route" (both its playback and recording side). Failures are non-fatal. */
export async function nameVbCable(cable: { input: Device; output: Device }, mixName: string) {
  if (!inTauri) return;
  const n = windowsName(mixName);
  await Promise.all([renameEndpoint(cable.input.id, n), renameEndpoint(cable.output.id, n)]).catch(e => useStore.setState({ error: `Couldn't rename the Windows device: ${e}` }));
}

// ---- monitors: each output can also be listened to on any number of devices ----

/** Replace one output's monitors. Adding one the engine refuses changes nothing; removing always takes effect. */
async function setMonitors(uid: string, monitors: Device[], missing?: string[]) {
  const node = useStore.getState().sinks.find(n => n.uid === uid);
  if (!node) return;
  const before = { monitors: node.monitors, monitorMemory: node.monitorMemory, missing: node.missing };
  const chosen = chosenIds({ devices: node.devices, monitors });
  const adding = monitors.some(d => !node.monitors?.some(x => x.id === d.id));
  useStore.getState().patchNode("sink", node.id, {
    monitors,
    monitorMemory: monitors.length ? monitors : node.monitors?.length ? node.monitors : node.monitorMemory,
    missing: (missing ?? node.missing ?? []).filter(m => chosen.includes(m)),
  });
  try { await (adding ? pushDevices(node.id) : applyDevices(node.id)); }
  catch (e) { useStore.getState().patchNode("sink", node.id, before); throw e; }
  useStore.setState(st => ({
    monitorRecent: monitors.length ? { uid, devices: monitors }
      : { uid: st.monitorRecent.uid === uid ? null : st.monitorRecent.uid, devices: st.monitorRecent.devices },
  }));
}

/** Also play an output on a monitor device. Other outputs and its other monitors stay. */
export async function addMonitorDevice(uid: string, device: Device) {
  const node = useStore.getState().sinks.find(n => n.uid === uid);
  if (!node || node.monitors?.some(d => d.id === device.id)) return;
  await setMonitors(uid, [...(node.monitors ?? []), device], (node.missing ?? []).filter(m => m !== device.id)); // picked from the list, so it's here
}

export async function removeMonitorDevice(uid: string, device: Device) {
  const node = useStore.getState().sinks.find(n => n.uid === uid);
  if (node) await setMonitors(uid, (node.monitors ?? []).filter(d => d.id !== device.id));
}

/** Switch one output's monitoring off (remembering the devices) or back on. */
export async function setMonitoring(uid: string, on: boolean) {
  const node = useStore.getState().sinks.find(n => n.uid === uid);
  if (!node || !!node.monitors?.length === on) return;
  if (!on) return setMonitors(uid, []);
  const devices = node.monitorMemory?.length ? node.monitorMemory : useStore.getState().monitorRecent.devices;
  if (!devices.length) throw new Error("no monitor device chosen yet (Output dialog → Monitor)");
  let missing = node.missing ?? [];
  if (inTauri) {
    const here = new Set((await listCatalog()).renders.map(d => d.id));
    missing = [...missing.filter(m => !devices.some(d => d.id === m)), ...devices.filter(d => !here.has(d.id)).map(d => d.id)];
  }
  await setMonitors(uid, devices, missing);
}

export async function stopAllMonitoring() {
  for (const { uid } of useStore.getState().sinks) await setMonitoring(uid, false);
}

/** Add any of the default channels (System, Browser, Stream, Music, Game, AUX) that aren't there yet. */
export async function addDefaultChannels() {
  const have = new Set(useStore.getState().sources.map(n => n.name.toLowerCase()));
  for (const name of DEFAULT_CHANNELS) if (!have.has(name.toLowerCase())) await newChannel(name);
}

/** Channels that may be added to `id` without creating a loop (not itself, nothing that contains it). */
export function eligibleChannels(id: number): Node[] {
  const { sources } = useStore.getState();
  const me = sources.find(n => n.id === id);
  if (!me) return [];
  const byUid = new Map(sources.map(n => [n.uid, n]));
  const contains = (n: Node, target: string, seen = new Set<string>()): boolean => {
    if (n.uid === target) return true;
    if (seen.has(n.uid)) return false;
    seen.add(n.uid);
    return (n.members ?? []).some(m => m.type === "channel" && byUid.get(m.uid) && contains(byUid.get(m.uid)!, target, seen));
  };
  return sources.filter(n => n.id !== id && !contains(n, me.uid));
}
