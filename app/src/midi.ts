import { create } from "zustand";
import { inTauri } from "./engine";
import { useStore } from "./store";

export type { MidiMap, MidiEvent } from "./midimap";
import { applyMidi, controlKey, describeControl, type MidiEvent, type MidiMap } from "./midimap";
export { applyMidi, controlKey, describeControl };

interface MidiState {
  port: string | null;
  maps: MidiMap[];
  /** Waiting for the next control you move, to map it to this. */
  learning: { side: "sink" | "source"; uid: string; what: "volume" | "mute" } | null;
  last: string | null;
  set: (p: Partial<Pick<MidiState, "port" | "maps" | "learning" | "last">>) => void;
}
export const useMidi = create<MidiState>(set => ({ port: null, maps: [], learning: null, last: null, set: p => set(p) }));

function setMapping(map: MidiMap) {
  const { maps, set } = useMidi.getState();
  set({ maps: [...maps.filter(m => !(m.side === map.side && m.uid === map.uid && m.what === map.what) && !(m.control === map.control && m.what === map.what)), map] });
}

function handle(e: MidiEvent) {
  const mi = useMidi.getState();
  mi.set({ last: `${describeControl(controlKey(e))} = ${e.value}` });
  if (mi.learning) {
    // For learning, ignore button releases and wait for a real move.
    if (e.kind === "note" && e.value === 0) return;
    setMapping({ control: controlKey(e), ...mi.learning });
    mi.set({ learning: null });
    return;
  }
  const st = useStore.getState();
  const node = (m: MidiMap) => (m.side === "sink" ? st.sinks : st.sources).find(n => n.uid === m.uid);
  applyMidi(e, mi.maps, {
    volume: (m, db) => { const n = node(m); if (n) (m.side === "sink" ? st.setSinkGain : st.setSrcGain)(n.id, db); },
    mute: (m, v) => {
      const n = node(m); if (!n) return;
      const cur = m.side === "sink" ? !!st.sinkMute[n.id] : !!st.srcMute[n.id];
      (m.side === "sink" ? st.setSinkMute : st.setSrcMute)(n.id, v === "toggle" ? !cur : v);
    },
  });
}

let started = false;
/** Listen for MIDI events from the backend (once). */
export async function startMidi() {
  if (!inTauri || started) return;
  started = true;
  const { listen } = await import("@tauri-apps/api/event");
  await listen<MidiEvent>("midi", ev => handle(ev.payload));
}

export const midiPorts = async () => (inTauri ? (await import("@tauri-apps/api/core")).invoke<string[]>("midi_ports") : []);
/** Listen to a MIDI input (null = stop). Remembers the choice. */
export async function openMidi(port: string | null) {
  if (inTauri) await (await import("@tauri-apps/api/core")).invoke("midi_open", { name: port });
  useMidi.getState().set({ port });
}
