import type { Catalog, DeviceDto } from "./engine";

/** Names of the Re-Route virtual audio driver's devices (see driver/tools/gen-cables.mjs). */
export const CABLE_ADAPTER = "(Re-Route Virtual Audio)";

/** Channel cables: apps play into "<Name>"; Re-Route records "<Name> Out". */
export const CHANNEL_CABLES = ["System", "Browser", "Stream", "Music", "Game", "AUX"];
/** Mic cables: Re-Route plays into "<Name> In"; other apps (OBS, Discord) record "<Name>". */
export const MIC_CABLES = ["Stream Mic", "Aux Mic"];

export interface CableMap {
  /** channel name -> the recording device Re-Route reads that channel's audio from */
  channels: Record<string, DeviceDto>;
  /** mic cable name -> the playback device Re-Route writes that mix to */
  mixes: { name: string; device: DeviceDto }[];
}

const startsWithName = (deviceName: string, base: string) =>
  deviceName.toLowerCase().startsWith(`${base} ${CABLE_ADAPTER}`.toLowerCase());

/** The driver's devices in `cat`, or null when the driver isn't installed. */
export function findCables(cat: Catalog): CableMap | null {
  const channels: CableMap["channels"] = {};
  for (const name of CHANNEL_CABLES) {
    const d = cat.captures.find(c => startsWithName(c.name, `${name} Out`));
    if (d) channels[name] = d;
  }
  const mixes: CableMap["mixes"] = [];
  for (const name of MIC_CABLES) {
    const d = cat.renders.find(r => startsWithName(r.name, `${name} In`));
    if (d) mixes.push({ name, device: d });
  }
  return Object.keys(channels).length === 0 && mixes.length === 0 ? null : { channels, mixes };
}

// ---- VB-Audio's virtual cables (CABLE, CABLE-A ... CABLE-D): signed by VB-Audio, installed by the user ----
export interface VbCable {
  /** "" for the base VB-CABLE, otherwise "A".."D" */
  letter: string;
  /** Apps play into this (Windows "playback" device). */
  input: DeviceDto;
  /** Apps record from this; Re-Route also reads here to hear what was played into the input. */
  output: DeviceDto;
}

/** Installed VB cables, ordered base, A, B, C, D. Recognised by the adapter name "(VB-Audio Virtual Cable X)" so a cable still
 *  matches after it has been renamed in Windows. Ignores the "16ch" variants. Empty when none are installed. */
export function findVbCables(cat: Catalog): VbCable[] {
  const adapter = /\(VB-Audio Virtual Cable(?: ([A-D]))?\)\s*$/i;
  const letterOf = (name: string) => name.match(adapter)?.[1]?.toUpperCase() ?? "";
  const out: VbCable[] = [];
  for (const r of cat.renders) {
    if (!adapter.test(r.name) || /16ch/i.test(r.name)) continue;
    const letter = letterOf(r.name);
    const o = cat.captures.find(c => adapter.test(c.name) && letterOf(c.name) === letter);
    if (o) out.push({ letter, input: r, output: o });
  }
  return out.sort((a, b) => a.letter.localeCompare(b.letter));
}

/** What a cable is called in Windows once it carries an output: "Personal Mix | Re-Route". */
export const windowsName = (mixName: string) => `${mixName} | Re-Route`;

/** The output each VB cable carries (fixed by cable, so it doesn't depend on which others are installed). */
export const VB_MIX_FOR: Record<string, string> = { "": "Personal Mix", A: "Headphone Mix", B: "System", C: "HDMI Mix", D: "Chat Mix" };

/** First-run plan for VB cables: an output per installed cable. Re-Route plays the mix into the cable's Input; other apps record its Output. */
export function planVbCables(cables: VbCable[]): { mixes: { name: string; cable: VbCable }[] } {
  return { mixes: cables.flatMap(cable => (VB_MIX_FOR[cable.letter] ? [{ name: VB_MIX_FOR[cable.letter], cable }] : [])) };
}
