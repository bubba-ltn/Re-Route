import { Catalog, addChannel, addMix, inTauri, loadLayout, saveLayout } from "./engine";
import { Kind, useStore } from "./store";

/** What gets saved: identities (not engine ids, which change each launch), levels and cables. */
interface Layout {
  v: 1;
  channels: { kind: "app" | "mic" | "system"; key: string; name: string; gain: number; mute: boolean }[];
  mixes: { deviceId: string; name: string; sub: string; gain: number; mute: boolean }[];
  cables: { ch: string; mix: string; db: number; mute: boolean }[];
}
const chId = (kind: string, k: string) => `${kind}:${k}`;
const empty = (): Layout => ({ v: 1, channels: [], mixes: [], cables: [] });

/** Entries whose device isn't present right now. They're written back untouched so unplugging
 *  something doesn't erase its setup; they come back when the device does. */
let parked: Layout = empty();

function snapshot(): Layout {
  const st = useStore.getState();
  const L = empty();
  const chNodes = new Map<number, string>(), mixNodes = new Map<number, string>();
  for (const n of st.sources) {
    if (n.kind !== "app" && n.kind !== "mic" && n.kind !== "system") continue;
    L.channels.push({ kind: n.kind, key: n.deviceId ?? "", name: n.name, gain: st.srcGain[n.id] ?? 0, mute: !!st.srcMute[n.id] });
    chNodes.set(n.id, chId(n.kind, n.deviceId ?? ""));
  }
  for (const n of st.sinks) {
    L.mixes.push({ deviceId: n.deviceId ?? "", name: n.name, sub: n.sub ?? "", gain: st.sinkGain[n.id] ?? 0, mute: !!st.sinkMute[n.id] });
    mixNodes.set(n.id, n.deviceId ?? "");
  }
  for (const [kk, db] of Object.entries(st.xp)) {
    const [s, k] = kk.split(":").map(Number);
    const ch = chNodes.get(s), mix = mixNodes.get(k);
    if (ch !== undefined && mix !== undefined) L.cables.push({ ch, mix, db, mute: !!st.xpMute[kk] });
  }
  // merge in parked entries that aren't live
  const liveCh = new Set(L.channels.map(c => chId(c.kind, c.key))), liveMix = new Set(L.mixes.map(m => m.deviceId));
  L.channels.push(...parked.channels.filter(c => !liveCh.has(chId(c.kind, c.key))));
  L.mixes.push(...parked.mixes.filter(m => !liveMix.has(m.deviceId)));
  const parkedCh = new Set(parked.channels.map(c => chId(c.kind, c.key))), parkedMix = new Set(parked.mixes.map(m => m.deviceId));
  L.cables.push(...parked.cables.filter(c => (parkedCh.has(c.ch) && !liveCh.has(c.ch)) || (parkedMix.has(c.mix) && !liveMix.has(c.mix))));
  return L;
}

let restoring: Promise<void> | null = null;

/** Rebuild the saved channels, outputs, cables and levels. Runs once (React may mount twice in dev). */
export function restoreLayout(cat: Catalog): Promise<void> {
  restoring ??= (async () => {
    let L: Layout;
    try {
      const raw = await loadLayout();
      if (!raw) return;
      L = JSON.parse(raw) as Layout;
      if (L.v !== 1) return;
    } catch (e) { useStore.setState({ error: `Couldn't read saved layout: ${e}` }); return; }

    const cap = new Set(cat.captures.map(d => d.id)), ren = new Set(cat.renders.map(d => d.id));
    const st = useStore.getState();
    const chIds = new Map<string, number>(), mixIds = new Map<string, number>();
    parked = empty();

    for (const c of L.channels) {
      const present = c.kind === "app" || (c.kind === "mic" && cap.has(c.key)) || (c.kind === "system" && ren.has(c.key));
      if (!present) { parked.channels.push(c); continue; }
      try {
        const n = await addChannel(c.kind, c.key, 0, c.name);
        st.addSource({ id: n.id, name: c.name, kind: c.kind as Kind, deviceId: c.key });
        chIds.set(chId(c.kind, c.key), n.id);
        if (c.gain !== 0) st.setSrcGain(n.id, c.gain);
        if (c.mute) st.setSrcMute(n.id, true);
      } catch { parked.channels.push(c); }
    }
    for (const m of L.mixes) {
      if (!ren.has(m.deviceId)) { parked.mixes.push(m); continue; }
      try {
        const n = await addMix(m.deviceId, m.name);
        st.addSink({ id: n.id, name: m.name, kind: "mix", deviceId: m.deviceId, sub: m.sub });
        mixIds.set(m.deviceId, n.id);
        if (m.gain !== 0) st.setSinkGain(n.id, m.gain);
        if (m.mute) st.setSinkMute(n.id, true);
      } catch { parked.mixes.push(m); }
    }
    for (const c of L.cables) {
      const s = chIds.get(c.ch), k = mixIds.get(c.mix);
      if (s === undefined || k === undefined) { parked.cables.push(c); continue; }
      st.connect(s, k, c.db);
      if (c.mute) st.toggleXpMute(s, k);
    }
  })();
  return restoring;
}

/** Save (debounced) whenever the layout changes. Call after restoreLayout. */
export function startAutosave(): () => void {
  if (!inTauri) return () => {};
  let last = JSON.stringify(snapshot());
  let timer: ReturnType<typeof setTimeout> | undefined;
  const unsub = useStore.subscribe((s, prev) => {
    if (s.sources === prev.sources && s.sinks === prev.sinks && s.xp === prev.xp && s.xpMute === prev.xpMute &&
        s.srcGain === prev.srcGain && s.srcMute === prev.srcMute && s.sinkGain === prev.sinkGain && s.sinkMute === prev.sinkMute) return;
    clearTimeout(timer);
    timer = setTimeout(() => {
      const json = JSON.stringify(snapshot());
      if (json === last) return;
      saveLayout(json).then(() => { last = json; }).catch(e => useStore.setState({ error: `Couldn't save layout: ${e}` }));
    }, 500);
  });
  return () => { unsub(); clearTimeout(timer); };
}

