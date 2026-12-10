import { create } from "zustand";
import { key, useStore } from "./store";

/**
 * A scene is a saved mix: which channels feed which outputs, and every level and mute.
 * It doesn't change what exists (channels, outputs, their apps and devices), only how it is mixed,
 * so recalling one never breaks routing. Things a scene doesn't know about are left alone,
 * except that connections between known channels and outputs follow the scene.
 */
export interface Scene {
  id: string;
  name: string;
  channels: { uid: string; gain: number; mute: boolean }[];
  mixes: { uid: string; gain: number; mute: boolean }[];
  cables: { ch: string; mix: string; db: number; mute: boolean }[];
}

interface ScenesState {
  scenes: Scene[];
  /** The scene last recalled or saved (shown in the picker). Cleared when you change the mix by hand. */
  active: string | null;
  set: (p: Partial<Pick<ScenesState, "scenes" | "active">>) => void;
}
export const useScenes = create<ScenesState>(set => ({ scenes: [], active: null, set: p => set(p) }));

const newId = () => globalThis.crypto?.randomUUID?.() ?? `${Date.now()}-${Math.random().toString(16).slice(2)}`;

/** The current mix, by stable uids. */
export function captureMix(): Pick<Scene, "channels" | "mixes" | "cables"> {
  const st = useStore.getState();
  const chUid = new Map(st.sources.map(n => [n.id, n.uid])), mixUid = new Map(st.sinks.map(n => [n.id, n.uid]));
  const cables: Scene["cables"] = [];
  for (const [kk, db] of Object.entries(st.xp)) {
    const [s, k] = kk.split(":").map(Number);
    const ch = chUid.get(s), mix = mixUid.get(k);
    if (ch && mix) cables.push({ ch, mix, db, mute: !!st.xpMute[kk] });
  }
  return {
    channels: st.sources.map(n => ({ uid: n.uid, gain: st.srcGain[n.id] ?? 0, mute: !!st.srcMute[n.id] })),
    mixes: st.sinks.map(n => ({ uid: n.uid, gain: st.sinkGain[n.id] ?? 0, mute: !!st.sinkMute[n.id] })),
    cables,
  };
}

/** Save the current mix as a new scene. */
export function saveScene(name: string): Scene {
  const scene: Scene = { id: newId(), name: name.trim() || `Scene ${useScenes.getState().scenes.length + 1}`, ...captureMix() };
  const { scenes, set } = useScenes.getState();
  set({ scenes: [...scenes, scene], active: scene.id });
  return scene;
}

/** Overwrite a scene with the current mix (keeps its name). */
export function updateScene(id: string) {
  const { scenes, set } = useScenes.getState();
  set({ scenes: scenes.map(s => (s.id === id ? { ...s, ...captureMix() } : s)), active: id });
}

export function renameScene(id: string, name: string) {
  const { scenes, set } = useScenes.getState();
  if (name.trim()) set({ scenes: scenes.map(s => (s.id === id ? { ...s, name: name.trim() } : s)) });
}

export function deleteScene(id: string) {
  const { scenes, active, set } = useScenes.getState();
  set({ scenes: scenes.filter(s => s.id !== id), active: active === id ? null : active });
}

/** Find a scene by id or (case-insensitive) name. */
export const findScene = (idOrName: string) => {
  const { scenes } = useScenes.getState();
  return scenes.find(s => s.id === idOrName) ?? scenes.find(s => s.name.toLowerCase() === idOrName.toLowerCase());
};

/** Recall a scene: set every known level and mute, and make the connections match. Returns false if it doesn't exist. */
export function recallScene(idOrName: string): boolean {
  const scene = findScene(idOrName);
  if (!scene) return false;
  const st = useStore.getState();
  const src = new Map(st.sources.map(n => [n.uid, n.id])), sink = new Map(st.sinks.map(n => [n.uid, n.id]));

  for (const c of scene.channels) {
    const id = src.get(c.uid); if (id === undefined) continue;
    st.setSrcGain(id, c.gain);
    if (!!useStore.getState().srcMute[id] !== c.mute) st.setSrcMute(id, c.mute);
  }
  for (const m of scene.mixes) {
    const id = sink.get(m.uid); if (id === undefined) continue;
    st.setSinkGain(id, m.gain);
    if (!!useStore.getState().sinkMute[id] !== m.mute) st.setSinkMute(id, m.mute);
  }

  // Connections: only between channels and outputs the scene knows about; others are left as they are.
  const known = (s: number, k: number) => scene.channels.some(c => src.get(c.uid) === s) && scene.mixes.some(m => sink.get(m.uid) === k);
  const want = new Map<string, Scene["cables"][number]>();
  for (const c of scene.cables) {
    const s = src.get(c.ch), k = sink.get(c.mix);
    if (s !== undefined && k !== undefined) want.set(key(s, k), c);
  }
  for (const kk of Object.keys(useStore.getState().xp)) {
    const [s, k] = kk.split(":").map(Number);
    if (known(s, k) && !want.has(kk)) useStore.getState().disconnect(s, k);
  }
  for (const [kk, c] of want) {
    const [s, k] = kk.split(":").map(Number);
    const cur = useStore.getState();
    if (cur.xp[kk] === undefined) cur.connect(s, k, c.db); else cur.setXp(s, k, c.db);
    if (!!useStore.getState().xpMute[kk] !== c.mute) useStore.getState().toggleXpMute(s, k);
  }
  useScenes.getState().set({ active: scene.id });
  return true;
}
