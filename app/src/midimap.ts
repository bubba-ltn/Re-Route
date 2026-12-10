// Pure MIDI mapping logic (no UI or engine imports, so it can be tested on its own).
/** Same curve as levels.ts: 0-100 % of full volume to dB. */
const pctToDb = (pct: number) => (pct <= 0 ? -90 : Math.min(0, 20 * Math.log10(pct / 100)));

/** A MIDI control (a fader, knob or button) mapped to an output or channel setting. */
export interface MidiMap {
  /** "cc:<channel>:<number>", "pb:<channel>" (pitch-bend fader) or "note:<channel>:<number>" */
  control: string;
  side: "sink" | "source";
  uid: string;
  what: "volume" | "mute";
}
export interface MidiEvent { port: string; kind: "cc" | "pb" | "note"; ch: number; num: number; value: number }

export const controlKey = (e: Pick<MidiEvent, "kind" | "ch" | "num">) => (e.kind === "pb" ? `pb:${e.ch}` : `${e.kind}:${e.ch}:${e.num}`);
export const describeControl = (c: string) => {
  const [k, ch, n] = c.split(":");
  return k === "cc" ? `CC ${n} (ch ${+ch + 1})` : k === "pb" ? `Fader (ch ${+ch + 1})` : `Note ${n} (ch ${+ch + 1})`;
};

/** What a MIDI event does given the current mappings. Pure, so it can be tested. */
export function applyMidi(e: MidiEvent, maps: MidiMap[], act: { volume: (m: MidiMap, db: number) => void; mute: (m: MidiMap, mute: boolean | "toggle") => void }) {
  const key = controlKey(e);
  for (const m of maps) {
    if (m.control !== key) continue;
    if (m.what === "volume") { if (e.kind !== "note") act.volume(m, pctToDb((e.value / 127) * 100)); }
    else if (e.kind === "note") { if (e.value > 0) act.mute(m, "toggle"); }   // a button press toggles mute
    else act.mute(m, e.value >= 64);                                            // a switch/knob: top half = muted
  }
}

