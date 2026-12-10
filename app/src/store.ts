import { create } from "zustand";
import { Command, inTauri, removeFx, sendCommand } from "./engine";

export type Kind = "app" | "mic" | "system" | "mix" | "virtual-in" | "physical-out";
export interface Node {
  id: number;
  name: string;
  kind: Kind;
  /** Device id (mic / system / mix) or exe name (app): identifies what the node is bound to. */
  deviceId?: string;
  /** Secondary line, e.g. the output device a mix plays to. */
  sub?: string;
}
export interface FxSlot { id: number; name: string; bypass: boolean }

export const key = (s: number, k: number) => `${s}:${k}`;
const MUTE_DB = -90;

interface State {
  sources: Node[]; // "channels" (inputs)
  sinks: Node[]; // "mixes" (outputs)
  xp: Record<string, number>; // present = connected; value = send gain in dB
  xpMute: Record<string, boolean>;
  /** Cables to an app that isn't running right now; retried automatically (see revive). */
  pending: Record<string, boolean>;
  srcGain: Record<number, number>;
  srcMute: Record<number, boolean>;
  sinkGain: Record<number, number>;
  sinkMute: Record<number, boolean>;
  srcMeter: Record<number, number>;
  sinkMeter: Record<number, number>;
  fx: Record<string, FxSlot[]>; // "source:3" / "sink:1" -> insert chain
  error: string | null;

  addSource: (n: Node) => void;
  addSink: (n: Node) => void;
  removeSource: (id: number) => void;
  removeSink: (id: number) => void;
  connect: (s: number, k: number, db?: number) => void;
  disconnect: (s: number, k: number) => void;
  toggle: (s: number, k: number) => void;
  setXp: (s: number, k: number, db: number) => void;
  toggleXpMute: (s: number, k: number) => void;
  /** Re-send cables from app channels so streams (re)attach when the app starts or restarts. */
  revive: () => void;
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
const demoSources: Node[] = [
  { id: 0, name: "Game", kind: "app" }, { id: 1, name: "Music", kind: "app" },
  { id: 2, name: "Browser", kind: "app" }, { id: 3, name: "Microphone", kind: "mic" },
];
const demoSinks: Node[] = [
  { id: 0, name: "Headphones", kind: "mix", sub: "Headphones" }, { id: 1, name: "Stream Mix", kind: "mix", sub: "Virtual cable" },
];

export const useStore = create<State>((set, get) => {
  // Send to the engine; on failure show the error and run `revert`.
  const fire = (c: Command, revert?: () => void) =>
    sendCommand(c).catch((e: unknown) => { revert?.(); set({ error: String(e) }); });
  const effective = (s: number, k: number) => (get().xpMute[key(s, k)] ? MUTE_DB : get().xp[key(s, k)] ?? 0);
  const dropCable = (s: number, k: number) => set(st => {
    const xp = { ...st.xp }, xpMute = { ...st.xpMute }, pending = { ...st.pending };
    delete xp[key(s, k)]; delete xpMute[key(s, k)]; delete pending[key(s, k)];
    return { xp, xpMute, pending };
  });

  return {
    sources: inTauri ? [] : demoSources,
    sinks: inTauri ? [] : demoSinks,
    xp: inTauri ? {} : { [key(0, 0)]: 0, [key(1, 0)]: -6, [key(2, 0)]: 0, [key(3, 1)]: 0, [key(0, 1)]: -6 },
    xpMute: {}, pending: {}, srcGain: {}, srcMute: {}, sinkGain: {}, sinkMute: {}, srcMeter: {}, sinkMeter: {}, fx: {}, error: null,

    clearError: () => set({ error: null }),
    addSource: n => set(st => (st.sources.some(x => x.id === n.id) ? {} : { sources: [...st.sources, n] })),
    addSink: n => set(st => (st.sinks.some(x => x.id === n.id) ? {} : { sinks: [...st.sinks, n] })),

    removeSource: id => {
      const st = get();
      for (const k of Object.keys(st.xp)) { const [s, t] = k.split(":").map(Number); if (s === id) get().disconnect(s, t); }
      for (const f of st.fx[`source:${id}`] ?? []) removeFx(f.id).catch(() => {});
      fire({ type: "setSourceGain", src: id, db: 0 }); fire({ type: "setSourceMute", src: id, mute: false });
      set(s => {
        const fx = { ...s.fx }; delete fx[`source:${id}`];
        const srcGain = { ...s.srcGain }, srcMute = { ...s.srcMute }; delete srcGain[id]; delete srcMute[id];
        return { sources: s.sources.filter(n => n.id !== id), fx, srcGain, srcMute };
      });
    },
    removeSink: id => {
      const st = get();
      for (const k of Object.keys(st.xp)) { const [s, t] = k.split(":").map(Number); if (t === id) get().disconnect(s, t); }
      for (const f of st.fx[`sink:${id}`] ?? []) removeFx(f.id).catch(() => {});
      fire({ type: "setSinkGain", sink: id, db: 0 }); fire({ type: "setSinkMute", sink: id, mute: false });
      set(s => {
        const fx = { ...s.fx }; delete fx[`sink:${id}`];
        const sinkGain = { ...s.sinkGain }, sinkMute = { ...s.sinkMute }; delete sinkGain[id]; delete sinkMute[id];
        return { sinks: s.sinks.filter(n => n.id !== id), fx, sinkGain, sinkMute };
      });
    },

    connect: (s, k, db = 0) => {
      set(st => ({ xp: { ...st.xp, [key(s, k)]: db }, xpMute: { ...st.xpMute, [key(s, k)]: false } }));
      sendCommand({ type: "setCrosspoint", src: s, sink: k, db }).catch((e: unknown) => {
        // An app that isn't running yet isn't an error: keep the cable and wait for it.
        if (get().sources.find(n => n.id === s)?.kind === "app") set(st => ({ pending: { ...st.pending, [key(s, k)]: true } }));
        else { dropCable(s, k); set({ error: String(e) }); }
      });
    },
    revive: () => {
      const st = get();
      for (const kk of Object.keys(st.xp)) {
        const [s, k] = kk.split(":").map(Number);
        if (st.sources.find(n => n.id === s)?.kind !== "app") continue;
        sendCommand({ type: "setCrosspoint", src: s, sink: k, db: effective(s, k) })
          .then(() => { if (get().pending[kk]) set(p => { const pending = { ...p.pending }; delete pending[kk]; return { pending }; }); })
          .catch(() => { if (!get().pending[kk]) set(p => ({ pending: { ...p.pending, [kk]: true } })); });
      }
    },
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
