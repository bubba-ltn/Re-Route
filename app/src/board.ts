import { create } from "zustand";
import { forgetSound, inTauri, loadSound, playSound, stopAllSounds, stopSound } from "./engine";
import { useStore } from "./store";

/** One soundboard button. */
export interface Pad { id: string; name: string; path: string; /** 0-100 */ volume: number; loop: boolean }

interface BoardState {
  pads: Pad[];
  /** Voices playing now, by pad id. */
  voices: Record<string, number[]>;
  set: (p: Partial<Pick<BoardState, "pads" | "voices">>) => void;
}
export const useBoard = create<BoardState>(set => ({ pads: [], voices: {}, set: p => set(p) }));

const newId = () => globalThis.crypto?.randomUUID?.() ?? `${Date.now()}-${Math.random().toString(16).slice(2)}`;
const fileStem = (p: string) => (p.split(/[\\/]/).pop() ?? p).replace(/\.[^.]+$/, "");
const fail = (e: unknown) => useStore.setState({ error: String(e) });

/** Ask for sound files and add a pad for each. */
export async function addPadsFromDialog() {
  if (!inTauri) return;
  const { open } = await import("@tauri-apps/plugin-dialog");
  const picked = await open({ multiple: true, title: "Add sounds", filters: [{ name: "Audio", extensions: ["wav", "mp3", "flac", "ogg", "m4a", "aac"] }] });
  if (!picked) return;
  await addPads(Array.isArray(picked) ? picked : [picked]);
}

export async function addPads(paths: string[]) {
  const { pads, set } = useBoard.getState();
  const added: Pad[] = [];
  for (const path of paths) {
    if (pads.some(p => p.path === path) || added.some(p => p.path === path)) continue;
    try { await loadSound(path); added.push({ id: newId(), name: fileStem(path), path, volume: 100, loop: false }); }
    catch (e) { fail(`${fileStem(path)}: ${e}`); }
  }
  if (added.length) set({ pads: [...useBoard.getState().pads, ...added] });
}

export const updatePad = (id: string, patch: Partial<Omit<Pad, "id" | "path">>) =>
  useBoard.getState().set({ pads: useBoard.getState().pads.map(p => (p.id === id ? { ...p, ...patch } : p)) });

export function removePad(id: string) {
  const { pads, voices, set } = useBoard.getState();
  const pad = pads.find(p => p.id === id);
  (voices[id] ?? []).forEach(v => stopSound(v).catch(() => {}));
  if (pad && !pads.some(p => p.id !== id && p.path === pad.path)) forgetSound(pad.path).catch(() => {});
  const { [id]: _gone, ...rest } = voices;
  set({ pads: pads.filter(p => p.id !== id), voices: rest });
}

export const isPlaying = (id: string) => (useBoard.getState().voices[id] ?? []).length > 0;

export async function playPad(id: string) {
  const pad = useBoard.getState().pads.find(p => p.id === id);
  if (!pad) return;
  try {
    const v = await playSound(pad.path, pad.volume / 100, pad.loop);
    const { voices, set } = useBoard.getState();
    set({ voices: { ...voices, [id]: [...(voices[id] ?? []), v] } });
  } catch (e) { fail(`${pad.name}: ${e}`); }
}

export function stopPad(id: string) {
  const { voices, set } = useBoard.getState();
  (voices[id] ?? []).forEach(v => stopSound(v).catch(() => {}));
  const { [id]: _gone, ...rest } = voices;
  set({ voices: rest });
}

/** A hotkey or API call: starts the pad; a looping pad that is already playing is stopped instead. */
export function triggerPad(id: string) {
  const pad = useBoard.getState().pads.find(p => p.id === id);
  if (pad?.loop && isPlaying(id)) stopPad(id); else void playPad(id);
}

export function stopEverything() { useBoard.getState().set({ voices: {} }); stopAllSounds().catch(fail); }

/** Drop finished voices from the "playing" list (the engine reports which are still going). */
export async function refreshPlaying(playing: number[]) {
  const { voices, set } = useBoard.getState();
  const live = new Set(playing);
  let changed = false;
  const next: Record<string, number[]> = {};
  for (const [id, vs] of Object.entries(voices)) {
    const keep = vs.filter(v => live.has(v));
    if (keep.length !== vs.length) changed = true;
    if (keep.length) next[id] = keep;
  }
  if (changed) set({ voices: next });
}
