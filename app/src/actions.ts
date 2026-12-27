import { addBuiltinFx, listCatalog, renameEndpoint, createChannel, createInput, createMix, inTauri, removeMix, setChannelMembers, setFxBypass, setMixDevice, setMixDevices } from "./engine";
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

/** Set every device an output plays to (empty = virtual only). Devices that were missing and are still listed stay missing. */
export async function changeMixDevices(id: number, devices: Device[]) {
  const node = useStore.getState().sinks.find(n => n.id === id);
  const missing = (node?.missing ?? []).filter(m => devices.some(d => d.id === m));
  const live = devices.filter(d => !missing.includes(d.id));
  if (inTauri) await playTo(id, live.map(d => d.id));
  useStore.getState().patchNode("sink", id, { devices, missing });
}

let reviving = false;
/** Devices that weren't there at startup stay chosen: a channel's mic or system audio, an output's device and a
 *  monitor device are all picked up when they show up (call every few seconds). */
export async function reviveMissingDevices() {
  if (!inTauri || reviving) return;
  const { sources, sinks, monitor } = useStore.getState();
  const stalled = !!monitor.target && monitor.id === null && monitor.devices.length > 0; // couldn't start at startup
  if (!stalled && !monitor.missing?.length && !sinks.some(n => n.missing?.length) && !sources.some(n => n.members?.some(m => m.type === "input" && m.missing))) return;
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
      const live = (n.devices ?? []).filter(d => !still.includes(d.id));
      await playTo(n.id, live.map(d => d.id)).catch(() => {});
      useStore.getState().patchNode("sink", n.id, { missing: still });
    }
    const mon = useStore.getState().monitor;
    const miss = mon.missing ?? [];
    const still = miss.filter(id => !renders.has(id));
    if (still.length !== miss.length) {
      if (mon.id !== null) await playTo(mon.id, mon.devices.filter(d => !still.includes(d.id)).map(d => d.id)).catch(() => {});
      useStore.getState().setMonitorState({ missing: still });
    }
    const now = useStore.getState().monitor;
    if (now.target && now.id === null && now.devices.length) await setMonitor(now.target).catch(() => {});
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

// ---- monitor: one output at a time is mirrored to a monitor device (headphones) ----

/** Make the hidden monitor output match the monitored output's cables and level. Cheap; safe to call often. */
export function syncMonitor() {
  const st = useStore.getState();
  const { target, id } = st.monitor;
  if (id === null) return;
  const node = target ? st.sinks.find(n => n.uid === target) : undefined;
  if (!node) { void setMonitor(null); return; }
  const want = new Map<number, number>();
  for (const [kk, db] of Object.entries(st.xp)) {
    const [s, k] = kk.split(":").map(Number);
    if (k === node.id) want.set(s, st.xpMute[kk] ? -90 : db);
  }
  for (const kk of Object.keys(st.xp)) {
    const [s, k] = kk.split(":").map(Number);
    if (k === id && !want.has(s)) st.disconnect(s, id);
  }
  for (const [s, db] of want) {
    if (st.xp[`${s}:${id}`] !== db) st.connect(s, id, db);
  }
  const g = st.sinkGain[node.id] ?? 0, m = !!st.sinkMute[node.id];
  if ((st.sinkGain[id] ?? 0) !== g) st.setSinkGain(id, g);
  if (!!st.sinkMute[id] !== m) st.setSinkMute(id, m);
}

/** Monitor `target` (an output's uid) on its monitor devices; null target = stop monitoring (the devices are remembered). Only one output is monitored at a time. */
export async function setMonitor(target: string | null, devices?: Device[]) {
  const st = useStore.getState();
  const devs = devices ?? st.monitor.devices;
  let id = st.monitor.id;
  // devices that aren't present stay chosen (and saved) but aren't opened
  const missing = (st.monitor.missing ?? []).filter(m => devs.some(d => d.id === m));
  const live = devs.map(d => d.id).filter(d => !missing.includes(d));
  if (target === null || devs.length === 0) {
    if (id !== null) {
      for (const kk of Object.keys(st.xp)) { const [s, k] = kk.split(":").map(Number); if (k === id) st.disconnect(s, id); }
      st.setMonitorState({ target: null, id: null, devices: devs, missing });
      if (inTauri) await removeMix(id).catch(() => {});
    } else st.setMonitorState({ target: null, devices: devs, missing });
    return;
  }
  const open = st.monitor.devices.map(d => d.id).filter(d => !st.monitor.missing?.includes(d));
  const same = open.length === live.length && open.every(d => live.includes(d));
  if (id === null) {
    id = inTauri ? await createMix(null) : demoId++;
    if (inTauri) {
      try { await playTo(id, live); }
      catch (e) { await removeMix(id).catch(() => {}); throw e; }
    }
    st.setMonitorState({ target, devices: devs, id, missing });
  } else {
    if (!same && inTauri) await playTo(id, live);
    st.setMonitorState({ target, devices: devs, missing });
  }
  syncMonitor();
}

/** Also play `target` on `device`. If another output was being monitored, monitoring moves to `target` with just this device. */
export async function addMonitorDevice(target: string, device: Device) {
  const st = useStore.getState().monitor;
  const cur = st.target === target ? st.devices : [];
  if (cur.some(d => d.id === device.id)) return;
  await setMonitor(target, [...cur, device]);
}

/** Stop playing the monitored output on `device`; monitoring stops when none are left. */
export async function removeMonitorDevice(device: Device) {
  const rest = useStore.getState().monitor.devices.filter(d => d.id !== device.id);
  await setMonitor(rest.length ? useStore.getState().monitor.target : null, rest);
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

// Keep the monitor mirror current as cables/levels/outputs change.
useStore.subscribe((s, p) => {
  if (s.monitor.id === null) return;
  if (s.xp !== p.xp || s.xpMute !== p.xpMute || s.sinkGain !== p.sinkGain || s.sinkMute !== p.sinkMute || s.sinks !== p.sinks) syncMonitor();
});
