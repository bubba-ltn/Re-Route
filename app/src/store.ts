import { create } from "zustand";
import { Command, inTauri, sendCommand } from "./engine";

export type Kind = "app" | "mic" | "system" | "virtual-out" | "virtual-in" | "physical-out";
export interface Node { id: number; name: string; kind: Kind }

export const key = (s: number, k: number) => `${s}:${k}`;

interface State {
  sources: Node[];
  sinks: Node[];
  xp: Record<string, number>; // present = cable, value = dB
  srcGain: Record<number, number>;
  srcMute: Record<number, boolean>;
  sinkGain: Record<number, number>;
  sinkMute: Record<number, boolean>;
  srcMeter: Record<number, number>; // linear peak 0..1
  sinkMeter: Record<number, number>;
  connect: (s: number, k: number, db?: number) => void;
  disconnect: (s: number, k: number) => void;
  toggle: (s: number, k: number) => void;
  setXp: (s: number, k: number, db: number) => void;
  setSrcGain: (s: number, db: number) => void;
  setSrcMute: (s: number, m: boolean) => void;
  setSinkGain: (k: number, db: number) => void;
  setSinkMute: (k: number, m: boolean) => void;
  error: string | null;
  setTopology: (sources: Node[], sinks: Node[]) => void;
  clearError: () => void;
  addSource: (n: Node) => void;
  setMeters: (src: Record<number, number>, sink: Record<number, number>) => void;
}

const sources: Node[] = [
  { id: 0, name: "Game", kind: "app" },
  { id: 1, name: "Music", kind: "app" },
  { id: 2, name: "Browser", kind: "app" },
  { id: 3, name: "Voice Chat", kind: "app" },
  { id: 4, name: "Microphone", kind: "mic" },
];
const sinks: Node[] = [
  { id: 0, name: "Headphones", kind: "physical-out" },
  { id: 1, name: "Speakers", kind: "physical-out" },
  { id: 2, name: "Stream Mix", kind: "virtual-in" },
  { id: 3, name: "Chat Mic", kind: "virtual-in" },
];

export const useStore = create<State>((set, get) => {
  // Send to the engine; on failure show the error and re-sync the affected cable.
  const fire = (c: Command, revert?: () => void) =>
    sendCommand(c).catch((e: unknown) => { revert?.(); set({ error: String(e) }); });
  return {
  error: null,
  clearError: () => set({ error: null }),
  addSource: n => set(st => st.sources.some(x => x.id === n.id) ? {} : { sources: [...st.sources, n] }),
  setTopology: (sources, sinks) => set({ sources: sources as any, sinks: sinks as any, xp: {}, srcGain: {}, srcMute: {}, sinkGain: {}, sinkMute: {} }),
  sources: inTauri ? [] : sources, sinks: inTauri ? [] : sinks,
  xp: inTauri ? {} : { [key(0, 0)]: 0, [key(1, 0)]: 0, [key(2, 0)]: 0, [key(3, 0)]: 0, [key(4, 3)]: 0, [key(0, 2)]: -6, [key(1, 2)]: -12, [key(4, 2)]: 0 },
  srcGain: {}, srcMute: {}, sinkGain: {}, sinkMute: {}, srcMeter: {}, sinkMeter: {},

  connect: (s, k, db = 0) => {
    set(st => ({ xp: { ...st.xp, [key(s, k)]: db } }));
    fire({ type: "setCrosspoint", src: s, sink: k, db }, () => set(st => { const xp = { ...st.xp }; delete xp[key(s, k)]; return { xp }; }));
  },
  disconnect: (s, k) => {
    set(st => { const xp = { ...st.xp }; delete xp[key(s, k)]; return { xp }; });
    fire({ type: "setCrosspoint", src: s, sink: k, db: null });
  },
  toggle: (s, k) => (key(s, k) in get().xp ? get().disconnect(s, k) : get().connect(s, k)),
  setXp: (s, k, db) => get().connect(s, k, db),
  setSrcGain: (s, db) => { set(st => ({ srcGain: { ...st.srcGain, [s]: db } })); fire({ type: "setSourceGain", src: s, db }); },
  setSrcMute: (s, m) => { set(st => ({ srcMute: { ...st.srcMute, [s]: m } })); fire({ type: "setSourceMute", src: s, mute: m }); },
  setSinkGain: (k, db) => { set(st => ({ sinkGain: { ...st.sinkGain, [k]: db } })); fire({ type: "setSinkGain", sink: k, db }); },
  setSinkMute: (k, m) => { set(st => ({ sinkMute: { ...st.sinkMute, [k]: m } })); fire({ type: "setSinkMute", sink: k, mute: m }); },
  setMeters: (srcMeter, sinkMeter) => set({ srcMeter, sinkMeter }),
  };
});

// Mock meters until the engine streams real ones: random-walk source levels, mix through the matrix.
export function startMockMeters() {
  const lvl: Record<number, number> = {};
  return setInterval(() => {
    const st = useStore.getState();
    const src: Record<number, number> = {}, sink: Record<number, number> = {};
    for (const s of st.sources) {
      lvl[s.id] = Math.max(0.05, Math.min(0.9, (lvl[s.id] ?? 0.4) + (Math.random() - 0.5) * 0.25));
      const g = st.srcMute[s.id] ? 0 : 10 ** ((st.srcGain[s.id] ?? 0) / 20);
      src[s.id] = lvl[s.id] * g;
    }
    for (const k of st.sinks) {
      let sum = 0;
      for (const s of st.sources) {
        const db = st.xp[key(s.id, k.id)];
        if (db !== undefined) sum += src[s.id] * 10 ** (db / 20);
      }
      sink[k.id] = st.sinkMute[k.id] ? 0 : Math.min(1, sum * 10 ** ((st.sinkGain[k.id] ?? 0) / 20));
    }
    st.setMeters(src, sink);
  }, 33);
}
