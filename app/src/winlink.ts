import { inTauri, listCatalog } from "./engine";
import { findVbCables } from "./cables";
import { dbToPct, pctToDb } from "./levels";
import { useStore } from "./store";

// Hardware panels (PCPanel and similar) change a device's Windows volume and mute. Each output that plays into a Re-Route virtual
// cable is linked to that cable's playback device: moving the knob moves the output's volume, and changing the output's volume
// (in the app, Stream Deck, MIDI or the API) moves the Windows volume, so both always agree. Only the cable's playback side is
// linked: it does not scale the audio passing through the cable, so nothing is attenuated twice.

interface Ev { id: string; volume: number; mute: boolean }

let started = false;
/** Start the link (once, after the layout is loaded). */
export async function startWinLink() {
  if (!inTauri || started) return;
  started = true;
  const core = await import("@tauri-apps/api/core");
  const { listen } = await import("@tauri-apps/api/event");

  let byEndpoint = new Map<string, string>(); // endpoint id -> output uid
  let watching = "";
  const seen = new Set<string>(); // endpoints whose first reading has arrived

  /** Which outputs are linked: those playing into the playback side of a VB cable. */
  const refresh = async () => {
    try {
      const cat = await listCatalog();
      const cableIn = new Set(findVbCables(cat).map(c => c.input.id));
      const next = new Map<string, string>();
      for (const n of useStore.getState().sinks) for (const d of n.devices ?? []) if (cableIn.has(d.id)) next.set(d.id, n.uid);
      byEndpoint = next;
      const key = [...next.keys()].sort().join("|");
      if (key !== watching) { watching = key; seen.clear(); await core.invoke("watch_endpoints", { ids: [...next.keys()] }); }
    } catch { /* catalog not ready; try again on the next change */ }
  };

  /** Re-Route -> Windows: write an output's volume/mute to its linked device. */
  const push = (uid: string) => {
    const st = useStore.getState();
    const n = st.sinks.find(x => x.uid === uid);
    if (!n) return;
    const vol = dbToPct(st.sinkGain[n.id] ?? 0) / 100, mute = !!st.sinkMute[n.id];
    for (const [ep, u] of byEndpoint) if (u === uid) core.invoke("set_endpoint_volume", { id: ep, volume: vol, mute }).catch(() => {});
  };

  await listen<Ev>("endpoint-volume", ev => {
    const { id, volume, mute } = ev.payload;
    const uid = byEndpoint.get(id);
    if (!uid) return;
    const st = useStore.getState();
    const n = st.sinks.find(x => x.uid === uid);
    if (!n) return;
    if (!seen.has(id)) { seen.add(id); push(uid); return; } // first reading: Re-Route's saved level wins; bring Windows in line with it
    const pct = Math.round(volume * 100);
    if (dbToPct(st.sinkGain[n.id] ?? 0) !== pct) st.setSinkGain(n.id, pctToDb(pct));
    if (!!st.sinkMute[n.id] !== mute) st.setSinkMute(n.id, mute);
  });

  let lastGain = useStore.getState().sinkGain, lastMute = useStore.getState().sinkMute, lastSinks = useStore.getState().sinks;
  useStore.subscribe(s => {
    if (s.sinks !== lastSinks) { lastSinks = s.sinks; void refresh(); }
    if (s.sinkGain !== lastGain || s.sinkMute !== lastMute) {
      const changed = new Set<number>();
      for (const k of new Set([...Object.keys(s.sinkGain), ...Object.keys(lastGain)])) if (s.sinkGain[+k] !== lastGain[+k]) changed.add(+k);
      for (const k of new Set([...Object.keys(s.sinkMute), ...Object.keys(lastMute)])) if (!!s.sinkMute[+k] !== !!lastMute[+k]) changed.add(+k);
      lastGain = s.sinkGain; lastMute = s.sinkMute;
      for (const id of changed) { const n = s.sinks.find(x => x.id === id); if (n) push(n.uid); }
    }
  });
  await refresh();
}
