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
