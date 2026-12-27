import { create } from "zustand";
import { Command, inTauri, removeChannel, removeFx, removeMix, sendCommand } from "./engine";
import { pctToDb } from "./levels";

/** A new connection (a source's send into an output) starts at 80%. */
const DEFAULT_SEND_DB = pctToDb(80);

/** A channel is a virtual strip that mixes its members: capture inputs (apps, mics, system audio) and other channels. */
export type Member =
  | { type: "input"; kind: "app" | "mic" | "system" | "board"; key: string; name: string; pid?: number; inputId?: number; missing?: boolean }
  | { type: "channel"; uid: string };
export interface Device { id: string; name: string }

export interface Node {
  id: number; // engine id (reused after removal)
  uid: string; // stable identity, used for saving
  name: string;
  kind: "channel" | "mix";
  /** Channels: what it is made of. */
  members?: Member[];
  /** Mixes: the devices it plays to (empty = virtual only). Every device plays the same mix. */
  devices?: Device[];
  /** Mixes: devices this output is also monitored on (headphones, speakers…), kept apart from `devices`. It plays on both. */
  monitors?: Device[];
  /** Mixes: the monitors it last had, so monitoring that was stopped can be switched back on. */
  monitorMemory?: Device[];
  /** Mixes: ids of chosen devices (plays-to or monitor) that aren't present right now (kept so they come back when plugged in). */
  missing?: string[];
}
export interface FxSlot {
  id: number; name: string; bypass: boolean;
  /** Built-in effects carry their kind and live settings (VST plugins keep theirs inside the plugin). */
  builtin?: { kind: string; params: { key: string; label: string; min: number; max: number; value: number; unit: string }[] };
}

export const key = (s: number, k: number) => `${s}:${k}`;
const MUTE_DB = -90;
export const uuid = () => (globalThis.crypto?.randomUUID?.() ?? `${Date.now()}-${Math.random().toString(16).slice(2)}`);

interface State {
  sources: Node[]; // "channels" (inputs)
  sinks: Node[]; // "mixes" (outputs)
  xp: Record<string, number>; // present = connected; value = send gain in dB
  xpMute: Record<string, boolean>;
  /** Engine input ids that couldn't start (an app that isn't running); retried every few seconds. */
  waiting: Record<number, boolean>;
  srcGain: Record<number, number>;
  srcMute: Record<number, boolean>;
  sinkGain: Record<number, number>;
  sinkMute: Record<number, boolean>;
  srcMeter: Record<number, number>;
  sinkMeter: Record<number, number>;
  fx: Record<string, FxSlot[]>; // "source:3" / "sink:1" -> insert chain
  error: string | null;
  /** The output monitored most recently and its monitors: what the API's `monitor` field reports, and what an
   *  output with no monitors of its own gets when a controller switches monitoring on. */
  monitorRecent: { uid: string | null; devices: Device[] };

  addSource: (n: Node) => void;
  addSink: (n: Node) => void;
  patchNode: (side: "source" | "sink", id: number, patch: Partial<Node>) => void;
  removeSource: (id: number) => void;
  removeSink: (id: number) => void;
  connect: (s: number, k: number, db?: number) => void;
  disconnect: (s: number, k: number) => void;
  toggle: (s: number, k: number) => void;
  setXp: (s: number, k: number, db: number) => void;
  toggleXpMute: (s: number, k: number) => void;
  setWaiting: (ids: number[]) => void;
  setSrcGain: (s: number, db: number) => void;
  setSrcMute: (s: number, m: boolean) => void;
  setSinkGain: (k: number, db: number) => void;
  setSinkMute: (k: number, m: boolean) => void;
  setMeters: (src: Record<number, number>, sink: Record<number, number>) => void;
  addFxSlot: (k: string, f: FxSlot) => void;
  updateFxSlot: (k: string, id: number, patch: Partial<FxSlot>) => void;
  removeFxSlot: (k: string, id: number) => void;
  clearError: () => void;
}

// Browser-only demo content so the UI can be developed without the engine.
const demoSources: Node[] = ["System", "Browser", "Stream", "Music", "Game", "AUX"].map((name, id) => ({ id, uid: `d${id}`, name, kind: "channel" as const, members: id === 1 ? [{ type: "input" as const, kind: "app" as const, key: "brave", name: "Brave" }] : [] }));
const demoSinks: Node[] = [
  { id: 0, uid: "m0", name: "Monitor", kind: "mix", devices: [{ id: "x", name: "Headphones" }] },
  { id: 1, uid: "m1", name: "Stream Mix", kind: "mix", devices: [] },
];

export const useStore = create<State>((set, get) => {
  // Send to the engine; if it refuses, show the error and run `revert`.
  const fire = (c: Command, revert?: () => void) =>
    sendCommand(c)
      .then(warning => { if (warning) set({ error: warning }); }) // applied; a device is still being retried
      .catch((e: unknown) => { revert?.(); set({ error: String(e) }); });
  const effective = (s: number, k: number) => (get().xpMute[key(s, k)] ? MUTE_DB : get().xp[key(s, k)] ?? 0);
  const dropCable = (s: number, k: number) => set(st => {
    const xp = { ...st.xp }, xpMute = { ...st.xpMute };
    delete xp[key(s, k)]; delete xpMute[key(s, k)];
    return { xp, xpMute };
  });

  return {
    sources: inTauri ? [] : demoSources,
    sinks: inTauri ? [] : demoSinks,
    xp: inTauri ? {} : { [key(3, 0)]: 0, [key(1, 0)]: -6, [key(4, 1)]: 0 },
    xpMute: {}, waiting: {}, srcGain: {}, srcMute: {}, sinkGain: {}, sinkMute: {}, srcMeter: {}, sinkMeter: {}, fx: {}, error: null,
    monitorRecent: { uid: null, devices: [] },

    clearError: () => set({ error: null }),
    addSource: n => set(st => (st.sources.some(x => x.id === n.id) ? {} : { sources: [...st.sources, n] })),
    addSink: n => set(st => (st.sinks.some(x => x.id === n.id) ? {} : { sinks: [...st.sinks, n] })),
    patchNode: (side, id, patch) => set(st => {
      const f = (list: Node[]) => list.map(n => (n.id === id ? { ...n, ...patch } : n));
      return side === "source" ? { sources: f(st.sources) } : { sinks: f(st.sinks) };
    }),

    removeSource: id => {
      const st = get();
      for (const k of Object.keys(st.xp)) { const [s, t] = k.split(":").map(Number); if (s === id) get().disconnect(s, t); }
      for (const f of st.fx[`source:${id}`] ?? []) removeFx(f.id).catch(() => {});
      if (inTauri) { fire({ type: "setSourceGain", src: id, db: 0 }); fire({ type: "setSourceMute", src: id, mute: false }); removeChannel(id).catch(() => {}); }
      set(s => {
        const gone = s.sources.find(n => n.id === id);
        const fx = { ...s.fx }; delete fx[`source:${id}`];
        const srcGain = { ...s.srcGain }, srcMute = { ...s.srcMute }; delete srcGain[id]; delete srcMute[id];
        const rest = s.sources.filter(n => n.id !== id).map(n =>
          gone && n.members?.some(m => m.type === "channel" && m.uid === gone.uid)
            ? { ...n, members: n.members.filter(m => !(m.type === "channel" && m.uid === gone.uid)) } : n);
        return { sources: rest, fx, srcGain, srcMute };
      });
    },
    removeSink: id => {
      const st = get();
      for (const k of Object.keys(st.xp)) { const [s, t] = k.split(":").map(Number); if (t === id) get().disconnect(s, t); }
      for (const f of st.fx[`sink:${id}`] ?? []) removeFx(f.id).catch(() => {});
      if (inTauri) { fire({ type: "setSinkGain", sink: id, db: 0 }); fire({ type: "setSinkMute", sink: id, mute: false }); removeMix(id).catch(() => {}); }
      set(s => {
        const fx = { ...s.fx }; delete fx[`sink:${id}`];
        const sinkGain = { ...s.sinkGain }, sinkMute = { ...s.sinkMute }; delete sinkGain[id]; delete sinkMute[id];
        return { sinks: s.sinks.filter(n => n.id !== id), fx, sinkGain, sinkMute };
      });
    },

    connect: (s, k, db = DEFAULT_SEND_DB) => {
      set(st => ({ xp: { ...st.xp, [key(s, k)]: db }, xpMute: { ...st.xpMute, [key(s, k)]: false } }));
      fire({ type: "setCrosspoint", src: s, sink: k, db }, () => dropCable(s, k));
    },
    setWaiting: ids => set(st => {
      const next = Object.fromEntries(ids.map(i => [i, true]));
      const same = Object.keys(next).length === Object.keys(st.waiting).length && ids.every(i => st.waiting[i]);
      return same ? {} : { waiting: next };
    }),
    disconnect: (s, k) => {
      dropCable(s, k);
      fire({ type: "setCrosspoint", src: s, sink: k, db: null });
    },
    toggle: (s, k) => (key(s, k) in get().xp ? get().disconnect(s, k) : get().connect(s, k)),
    setXp: (s, k, db) => {
      set(st => ({ xp: { ...st.xp, [key(s, k)]: db }, xpMute: { ...st.xpMute, [key(s, k)]: false } }));
      fire({ type: "setCrosspoint", src: s, sink: k, db });
    },
    toggleXpMute: (s, k) => {
      set(st => ({ xpMute: { ...st.xpMute, [key(s, k)]: !st.xpMute[key(s, k)] } }));
      fire({ type: "setCrosspoint", src: s, sink: k, db: effective(s, k) });
    },

    setSrcGain: (s, db) => { set(st => ({ srcGain: { ...st.srcGain, [s]: db } })); fire({ type: "setSourceGain", src: s, db }); },
    setSrcMute: (s, m) => { set(st => ({ srcMute: { ...st.srcMute, [s]: m } })); fire({ type: "setSourceMute", src: s, mute: m }); },
    setSinkGain: (k, db) => { set(st => ({ sinkGain: { ...st.sinkGain, [k]: db } })); fire({ type: "setSinkGain", sink: k, db }); },
    setSinkMute: (k, m) => { set(st => ({ sinkMute: { ...st.sinkMute, [k]: m } })); fire({ type: "setSinkMute", sink: k, mute: m }); },
    setMeters: (srcMeter, sinkMeter) => set({ srcMeter, sinkMeter }),

    addFxSlot: (k, f) => set(st => ({ fx: { ...st.fx, [k]: [...(st.fx[k] ?? []), f] } })),
    updateFxSlot: (k, id, patch) => set(st => ({ fx: { ...st.fx, [k]: (st.fx[k] ?? []).map(f => (f.id === id ? { ...f, ...patch } : f)) } })),
    removeFxSlot: (k, id) => set(st => ({ fx: { ...st.fx, [k]: (st.fx[k] ?? []).filter(f => f.id !== id) } })),
  };
});

// Mock meters for the browser-only demo.
export function startMockMeters() {
  const lvl: Record<number, number> = {};
  return setInterval(() => {
    const st = useStore.getState();
    const src: Record<number, number> = {}, sink: Record<number, number> = {};
    for (const s of st.sources) {
      lvl[s.id] = Math.max(0.05, Math.min(0.9, (lvl[s.id] ?? 0.4) + (Math.random() - 0.5) * 0.25));
      src[s.id] = st.srcMute[s.id] ? 0 : lvl[s.id] * 10 ** ((st.srcGain[s.id] ?? 0) / 20);
    }
    for (const k of st.sinks) {
      let sum = 0;
      for (const s of st.sources) {
        const db = st.xp[key(s.id, k.id)];
        if (db !== undefined && !st.xpMute[key(s.id, k.id)]) sum += src[s.id] * 10 ** (db / 20);
      }
      sink[k.id] = st.sinkMute[k.id] ? 0 : Math.min(1, sum * 10 ** ((st.sinkGain[k.id] ?? 0) / 20));
    }
    st.setMeters(src, sink);
  }, 33);
}
