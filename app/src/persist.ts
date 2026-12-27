import { Catalog, backupLayout, inTauri, loadLayout, preserveLayout, saveLayout } from "./engine";
import { addBuiltin, addDefaultChannels, nameVbCable, newChannel, newMix, setMembers, syncMembers, applyDevices } from "./actions";
import { findCables, findVbCables, planVbCables } from "./cables";
import { Member, useStore } from "./store";
import { MidiMap, openMidi, startMidi, useMidi } from "./midi";
import { startApi } from "./api";
import { startWinLink } from "./winlink";
import { Scene, useScenes } from "./scenes";
import { Hotkey, startHotkeys, useHotkeys } from "./hotkeys";
import { AppPolicy, startAppWatch, useAppWatch } from "./appwatch";
import { DuckSetting, pushAllDuck, useDuck } from "./ducking";
import { Pad, useBoard } from "./board";
import { startTray } from "./tray";

/** What gets saved: stable uids (not engine ids, which change each launch), members, levels and cables. */
interface SavedMember { type: "input"; kind: "app" | "mic" | "system" | "board"; key: string; name: string }
interface SavedChannelRef { type: "channel"; uid: string }
/** A built-in effect in a chain, with its settings (VST3 plugins aren't saved). */
interface SavedFx { kind: string; bypass: boolean; settings: Record<string, number> }
interface Layout {
  v: 3;
  /** Default channels are added once (first run); this stops them coming back after you delete one. */
  defaultsAdded: boolean;
  /** The driver's cables have been attached (default channels read their cables; Stream Mic/Aux Mic outputs exist). */
  driverBound?: boolean;
  /** VB-Audio cables have been attached once (one output per cable). */
  vbBound?: boolean;
  channels: { uid: string; name: string; members: (SavedMember | SavedChannelRef)[]; gain: number; mute: boolean; fx?: SavedFx[]; duck?: DuckSetting }[];
  mixes: { uid: string; name: string; devices?: { id: string; name: string }[]; monitors?: { id: string; name: string }[]; monitorMemory?: { id: string; name: string }[]; /** older layouts: one device */ device?: { id: string; name: string } | null; gain: number; mute: boolean; fx?: SavedFx[] }[];
  cables: { ch: string; mix: string; db: number; mute: boolean }[];
  /** The output monitored most recently and its monitors. */
  monitorRecent?: { uid: string | null; devices: { id: string; name: string }[] };
  /** Older layouts only (read, never written): the single monitored output and its devices. */
  monitor?: { target: string | null; devices?: { id: string; name: string }[]; /** older layouts: one device */ device?: { id: string; name: string } | null };
  /** MIDI controller: the input being listened to and which control drives which volume/mute. */
  midi?: { port: string | null; maps: MidiMap[] };
  /** Saved mixes you can recall. */
  scenes?: Scene[];
  /** Global keyboard shortcuts (work when Re-Route is in the tray). */
  hotkeys?: Hotkey[];
  /** What to do with new apps that start playing, and the ones you chose to ignore. */
  apps?: { policy: AppPolicy; ignored: string[] };
  /** Soundboard buttons (the files stay where they are). */
  pads?: Pad[];
}

const newUid = () => globalThis.crypto?.randomUUID?.() ?? `${Date.now()}-${Math.random().toString(16).slice(2)}`;

const savedFx = (k: string): SavedFx[] =>
  (useStore.getState().fx[k] ?? []).flatMap(f => (f.builtin ? [{ kind: f.builtin.kind, bypass: f.bypass, settings: Object.fromEntries(f.builtin.params.map(p => [p.key, p.value])) }] : []));

function snapshot(defaultsAdded: boolean): Layout {
  const st = useStore.getState();
  const L: Layout = { v: 3, defaultsAdded, driverBound, vbBound, channels: [], mixes: [], cables: [] };
  const chUid = new Map<number, string>(), mixUid = new Map<number, string>();
  for (const n of st.sources) {
    const members = (n.members ?? []).map(m => (m.type === "input" ? { type: "input" as const, kind: m.kind, key: m.key, name: m.name } : { type: "channel" as const, uid: m.uid }));
    L.channels.push({ uid: n.uid, name: n.name, members, gain: st.srcGain[n.id] ?? 0, mute: !!st.srcMute[n.id], fx: savedFx(`source:${n.id}`), duck: useDuck.getState().cfg[n.uid] });
    chUid.set(n.id, n.uid);
  }
  for (const n of st.sinks) {
    L.mixes.push({ uid: n.uid, name: n.name, devices: n.devices ?? [], monitors: n.monitors ?? [], monitorMemory: n.monitorMemory, gain: st.sinkGain[n.id] ?? 0, mute: !!st.sinkMute[n.id], fx: savedFx(`sink:${n.id}`) });
    mixUid.set(n.id, n.uid);
  }
  for (const [kk, db] of Object.entries(st.xp)) {
    const [s, k] = kk.split(":").map(Number);
    const ch = chUid.get(s), mix = mixUid.get(k);
    if (ch && mix) L.cables.push({ ch, mix, db, mute: !!st.xpMute[kk] });
  }
  L.monitorRecent = st.monitorRecent;
  L.midi = { port: useMidi.getState().port, maps: useMidi.getState().maps };
  L.scenes = useScenes.getState().scenes;
  L.hotkeys = useHotkeys.getState().hotkeys;
  L.pads = useBoard.getState().pads;
  L.apps = { policy: useAppWatch.getState().policy, ignored: useAppWatch.getState().ignored };
  return L;
}

/** Layouts written by 0.2.x (one source per channel, outputs always bound to a device). */
function migrateV1(old: any): Layout {
  const chUid = new Map<string, string>(), mixUid = new Map<string, string>();
  const channels = (old.channels ?? []).map((c: any) => {
    const uid = newUid();
    chUid.set(`${c.kind}:${c.key}`, uid);
    return { uid, name: c.name, members: [{ type: "input", kind: c.kind, key: c.key, name: c.name }], gain: c.gain ?? 0, mute: !!c.mute };
  });
  const mixes = (old.mixes ?? []).map((m: any) => {
    const uid = newUid();
    mixUid.set(m.deviceId, uid);
    return { uid, name: m.name, devices: [{ id: m.deviceId, name: m.sub || m.name }], gain: m.gain ?? 0, mute: !!m.mute };
  });
  const cables = (old.cables ?? []).flatMap((c: any) => {
    const ch = chUid.get(c.ch), mix = mixUid.get(c.mix);
    return ch && mix ? [{ ch, mix, db: c.db, mute: !!c.mute }] : [];
  });
  return { v: 3, defaultsAdded: false, channels, mixes, cables };
}

let defaultsAdded = false;
let driverBound = false;
let vbBound = false;
let needsSave = false;
/** Set when a layout failed to load and couldn't be copied aside: saving would destroy it. */
let saveBlocked = false;
let restoring: Promise<void> | null = null;

/** Throws unless `raw` is a layout this version understands. */
function parseLayout(raw: string): Layout {
  const parsed = JSON.parse(raw.replace(/^\uFEFF/, "")); // tolerate a byte-order mark (Notepad/PowerShell add one)
  if (parsed?.v === 1) { needsSave = true; return migrateV1(parsed); }
  if (parsed?.v !== 3) throw new Error(`unknown layout version ${parsed?.v}`);
  if (![parsed.channels, parsed.mixes, parsed.cables].every(Array.isArray)) throw new Error("channels, outputs or cables are missing");
  if (!parsed.channels.every((c: any) => Array.isArray(c?.members))) throw new Error("a channel has no member list");
  return parsed as Layout;
}

/** Put a layout that wouldn't load somewhere safe (or stop saving), and say what happened. */
async function setAsideBadLayout(why: unknown): Promise<string> {
  try {
    const copy = await preserveLayout();
    return `Your saved layout couldn't be loaded, so Re-Route started with defaults. The old file was kept as ${copy} (${why})`;
  } catch (e) {
    saveBlocked = true;
    return `Your saved layout couldn't be loaded or copied aside, so nothing will be saved and the file stays as it is. Restart to try again. (${why}; ${e})`;
  }
}

/** Rebuild the saved channels, outputs, cables and levels. Runs once (React may mount twice in dev). */
export function restoreLayout(cat: Catalog): Promise<void> {
  restoring ??= (async () => {
    let L: Layout | null = null;
    let loadFailure: string | null = null;
    try {
      const raw = await loadLayout();
      if (raw !== null) {
        L = parseLayout(raw);
      }
    } catch (e) { useStore.setState({ error: (loadFailure = await setAsideBadLayout(e)) }); }

    if (!L) { defaultsAdded = false; needsSave = true; }
    else {
      defaultsAdded = L.defaultsAdded;
      driverBound = !!L.driverBound;
      vbBound = !!L.vbBound;
      const cap = new Set(cat.captures.map(d => d.id)), ren = new Set(cat.renders.map(d => d.id));
      const st = useStore.getState();
      const byUid = new Map<string, number>(), mixByUid = new Map<string, number>();

      // 1. create every channel first (members may refer to other channels by uid)
      for (const c of L.channels) {
        const members: Member[] = c.members.map(m =>
          m.type === "channel" ? m : { ...m, missing: !(m.kind === "app" || m.kind === "board" || (m.kind === "mic" && cap.has(m.key)) || (m.kind === "system" && ren.has(m.key))) });
        const n = await newChannel(c.name, [], c.uid);
        st.patchNode("source", n.id, { members });
        byUid.set(c.uid, n.id);
        st.setSrcGain(n.id, c.gain); // always: a saved 0 dB (100%) must override the 80% default
        if (c.mute) st.setSrcMute(n.id, true);
        for (const f of c.fx ?? []) await addBuiltin("source", n.id, f.kind, f.settings, f.bypass).catch(e => useStore.setState({ error: String(e) }));
      }
      // 1b. ducking needs every channel to exist
      useDuck.getState().set(Object.fromEntries(L.channels.flatMap(c => (c.duck ? [[c.uid, c.duck] as const] : []))));
      // 2. now wire up members (inputs, nested channels)
      for (const c of L.channels) {
        const id = byUid.get(c.uid)!;
        if (c.members.length) await syncMembers(id).catch(e => useStore.setState({ error: String(e) }));
      }
      // 3. outputs (a device that isn't present stays recorded but unconnected)
      // Older layouts monitored a single output: its devices become that output's monitors.
      const old = L.monitor;
      const oldDevs = old ? (old.devices ?? (old.device ? [old.device] : [])) : [];
      for (const m of L.mixes) {
        const devs = m.devices ?? (m.device ? [m.device] : []);
        const monitors = m.monitors ?? (old?.target === m.uid ? oldDevs : []);
        await newMix(m.name, devs, m.uid, devs.filter(d => !ren.has(d.id)).map(d => d.id));
        const n = useStore.getState().sinks.find(x => x.uid === m.uid)!;
        mixByUid.set(m.uid, n.id);
        st.patchNode("sink", n.id, {
          monitors,
          monitorMemory: m.monitorMemory ?? (monitors.length ? monitors : undefined),
          missing: [...new Set([...devs, ...monitors].map(d => d.id).filter(d => !ren.has(d)))],
        });
        st.setSinkGain(n.id, m.gain); // always: a saved 0 dB (100%) must override the 80% default
        if (m.mute) st.setSinkMute(n.id, true);
        for (const f of m.fx ?? []) await addBuiltin("sink", n.id, f.kind, f.settings, f.bypass).catch(e => useStore.setState({ error: String(e) }));
      }
      if (L.monitorRecent) useStore.setState({ monitorRecent: L.monitorRecent });
      else if (oldDevs.length) useStore.setState({ monitorRecent: { uid: old?.target && mixByUid.has(old.target) ? old.target : null, devices: oldDevs } });
      // 4. cables
      for (const c of L.cables) {
        const s = byUid.get(c.ch), k = mixByUid.get(c.mix);
        if (s === undefined || k === undefined) continue;
        st.connect(s, k, c.db);
        if (c.mute) st.toggleXpMute(s, k);
      }
      // 5. monitors, after the cables: one that would feed back is refused by itself and never costs a saved cable
      for (const n of useStore.getState().sinks) {
        if (n.monitors?.length) await applyDevices(n.id).catch(e => useStore.setState({ error: String(e) }));
      }
      await pushAllDuck();
      if (L.scenes) useScenes.getState().set({ scenes: L.scenes });
      if (L.hotkeys) useHotkeys.getState().set({ hotkeys: L.hotkeys });
      if (L.pads) useBoard.getState().set({ pads: L.pads });
      if (L.apps) useAppWatch.getState().set({ policy: L.apps.policy, ignored: L.apps.ignored });
      if (L.midi) { useMidi.getState().set({ maps: L.midi.maps }); if (L.midi.port) await openMidi(L.midi.port).catch(() => useMidi.getState().set({ port: L.midi!.port })); }
      // Only now is the file known to restore, so only now may it replace the last good backup.
      await backupLayout().catch(e => useStore.setState({ error: `Couldn't back up the layout: ${e}` }));
    }
    if (!defaultsAdded) { await addDefaultChannels(); defaultsAdded = true; needsSave = true; }

    // The Re-Route driver is installed: make its cables the default sources/outputs (once).
    const cables = findCables(cat);
    if (cables && !driverBound) {
      const st = useStore.getState();
      for (const [name, dev] of Object.entries(cables.channels)) {
        const ch = st.sources.find(n => n.name.toLowerCase() === name.toLowerCase());
        if (ch && (ch.members ?? []).length === 0) {
          await setMembers(ch.id, [{ type: "input", kind: "mic", key: dev.id, name: `${name} cable` }]).catch(e => useStore.setState({ error: String(e) }));
        }
      }
      for (const m of cables.mixes) {
        if (!st.sinks.some(n => n.devices?.some(d => d.id === m.device.id))) {
          await newMix(m.name, [m.device]).catch(e => useStore.setState({ error: String(e) }));
        }
      }
      driverBound = true;
      needsSave = true;
    }

    // No Re-Route driver: create an output for each VB-Audio cable (once) so other apps can record the mixes.
    const vb = findVbCables(cat);
    if (!cables && vb.length && !vbBound) {
      const st = useStore.getState();
      const plan = planVbCables(vb);
      for (const { name, cable } of plan.mixes) {
        if (!st.sinks.some(n => n.devices?.some(d => d.id === cable.input.id))) {
          await newMix(name, [cable.input]).catch(e => useStore.setState({ error: String(e) }));
          await nameVbCable(cable, name);
        }
      }
      vbBound = true;
      needsSave = true;
    }
    if (loadFailure) useStore.setState({ error: loadFailure }); // later startup messages mustn't hide this one
  })();
  return restoring;
}

/** Save (debounced) whenever the layout changes. Call after restoreLayout. */
export function startAutosave(): () => void {
  if (!inTauri) return () => {};
  let last = "";
  let timer: ReturnType<typeof setTimeout> | undefined;
  const write = () => {
    if (saveBlocked) return;
    const json = JSON.stringify(snapshot(defaultsAdded));
    if (json === last) return;
    saveLayout(json).then(() => { last = json; }).catch(e => useStore.setState({ error: `Couldn't save layout: ${e}` }));
  };
  void startMidi();
  void startApi();
  void startWinLink();
  void startHotkeys();
  startAppWatch();
  void startTray();
  const unsubScenes = useScenes.subscribe((s, prev) => { if (s.scenes !== prev.scenes) { clearTimeout(timer); timer = setTimeout(write, 500); } });
  const unsubHotkeys = useHotkeys.subscribe((s, prev) => { if (s.hotkeys !== prev.hotkeys) { clearTimeout(timer); timer = setTimeout(write, 500); } });
  const unsubApps = useAppWatch.subscribe((s, prev) => { if (s.policy !== prev.policy || s.ignored !== prev.ignored) { clearTimeout(timer); timer = setTimeout(write, 500); } });
  const unsubDuck = useDuck.subscribe((s, prev) => { if (s.cfg !== prev.cfg) { clearTimeout(timer); timer = setTimeout(write, 500); } });
  const unsubBoard = useBoard.subscribe((s, prev) => { if (s.pads !== prev.pads) { clearTimeout(timer); timer = setTimeout(write, 500); } });
  const unsubMidi = useMidi.subscribe((s, prev) => { if (s.maps !== prev.maps || s.port !== prev.port) { clearTimeout(timer); timer = setTimeout(write, 500); } });
  if (needsSave) write(); else last = JSON.stringify(snapshot(defaultsAdded));
  const unsub = useStore.subscribe((s, prev) => {
    if (s.sources === prev.sources && s.sinks === prev.sinks && s.xp === prev.xp && s.xpMute === prev.xpMute &&
        s.srcGain === prev.srcGain && s.srcMute === prev.srcMute && s.sinkGain === prev.sinkGain && s.sinkMute === prev.sinkMute && s.fx === prev.fx && s.monitorRecent === prev.monitorRecent) return;
    clearTimeout(timer);
    timer = setTimeout(write, 500);
  });
  return () => { unsub(); unsubMidi(); unsubScenes(); unsubHotkeys(); unsubApps(); unsubDuck(); unsubBoard(); clearTimeout(timer); };
}
