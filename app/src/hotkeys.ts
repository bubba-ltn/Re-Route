import { create } from "zustand";
import { inTauri } from "./engine";
import { useStore } from "./store";
import { recallScene } from "./scenes";
import { triggerPad, useBoard } from "./board";

/** What a hotkey does. Targets are stable uids, so renaming a channel doesn't break its hotkey. */
export type HotkeyAction =
  | { type: "muteChannel"; uid: string }
  | { type: "muteOutput"; uid: string }
  | { type: "scene"; id: string }
  | { type: "pad"; id: string }
  | { type: "muteAllOutputs" };
export interface Hotkey { id: string; accel: string; action: HotkeyAction }

interface HotkeyState {
  hotkeys: Hotkey[];
  /** Hotkeys Windows refused (another app already owns that combination), by id. */
  errors: Record<string, string>;
  set: (p: Partial<Pick<HotkeyState, "hotkeys" | "errors">>) => void;
}
export const useHotkeys = create<HotkeyState>(set => ({ hotkeys: [], errors: {}, set: p => set(p) }));

/** Run an action (also used by tests). */
export function runAction(a: HotkeyAction) {
  const st = useStore.getState();
  if (a.type === "muteChannel") { const n = st.sources.find(x => x.uid === a.uid); if (n) st.setSrcMute(n.id, !st.srcMute[n.id]); }
  else if (a.type === "muteOutput") { const n = st.sinks.find(x => x.uid === a.uid); if (n) st.setSinkMute(n.id, !st.sinkMute[n.id]); }
  else if (a.type === "scene") recallScene(a.id);
  else if (a.type === "pad") triggerPad(a.id);
  else if (a.type === "muteAllOutputs") {
    // If anything is audible, mute everything; if everything is already muted, unmute everything.
    const anyOn = st.sinks.some(n => !st.sinkMute[n.id]);
    for (const n of st.sinks) st.setSinkMute(n.id, anyOn);
  }
}

export function describeAction(a: HotkeyAction): string {
  const st = useStore.getState();
  if (a.type === "muteChannel") return `Mute channel ${st.sources.find(n => n.uid === a.uid)?.name ?? "?"}`;
  if (a.type === "muteOutput") return `Mute output ${st.sinks.find(n => n.uid === a.uid)?.name ?? "?"}`;
  if (a.type === "scene") return "Recall scene";
  if (a.type === "pad") return `Play ${useBoard.getState().pads.find(p => p.id === a.id)?.name ?? "sound"}`;
  return "Mute / unmute all outputs";
}

/** Turn a key press into a Tauri accelerator like "CommandOrControl+Shift+M", or null if it isn't a usable combination yet. */
export function accelFromEvent(e: { code: string; key: string; ctrlKey: boolean; altKey: boolean; shiftKey: boolean; metaKey: boolean }): string | null {
  const c = e.code;
  let k: string | null = null;
  if (/^Key[A-Z]$/.test(c)) k = c.slice(3);
  else if (/^Digit[0-9]$/.test(c)) k = c.slice(5);
  else if (/^F([1-9]|1[0-9]|2[0-4])$/.test(c)) k = c;
  else if (/^Numpad[0-9]$/.test(c)) k = `Num${c.slice(6)}`;
  else if (["Space", "Enter", "Tab", "Backspace", "Delete", "Insert", "Home", "End", "PageUp", "PageDown", "ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight"].includes(c)) k = c;
  else if (c === "Minus") k = "-"; else if (c === "Equal") k = "="; else if (c === "Comma") k = ","; else if (c === "Period") k = ".";
  if (!k) return null;
  const mods = [e.ctrlKey && "Ctrl", e.altKey && "Alt", e.shiftKey && "Shift", e.metaKey && "Super"].filter(Boolean) as string[];
  const isF = /^F\d+$/.test(k);
  if (!mods.length && !isF) return null; // a bare letter would steal normal typing everywhere
  return [...mods, k].join("+");
}

let registered: string[] = [];
let cleared = false;
let busy: Promise<void> = Promise.resolve();

/** Register the saved hotkeys with Windows (replacing whatever was registered before). */
export function syncHotkeys(): Promise<void> {
  busy = busy.then(async () => {
    if (!inTauri) return;
    const gs = await import("@tauri-apps/plugin-global-shortcut");
    // First run: drop anything a previous page load registered (the page can reload; Windows keeps the old registrations).
    if (!cleared) { await gs.unregisterAll().catch(() => {}); cleared = true; }
    for (const a of registered) await gs.unregister(a).catch(() => {});
    registered = [];
    const errors: Record<string, string> = {};
    const seen = new Set<string>();
    for (const h of useHotkeys.getState().hotkeys) {
      if (!h.accel) continue;
      if (seen.has(h.accel)) { errors[h.id] = "Already used by another hotkey here."; continue; }
      seen.add(h.accel);
      try {
        await gs.register(h.accel, ev => { if (ev.state === "Pressed") runAction(h.action); });
        registered.push(h.accel);
      } catch (e) { errors[h.id] = `Couldn't register ${h.accel} (${String(e)}). Another app may be using it.`; }
    }
    useHotkeys.getState().set({ errors });
  }).catch(() => {});
  return busy;
}

export function startHotkeys() {
  useHotkeys.subscribe((s, prev) => { if (s.hotkeys !== prev.hotkeys) void syncHotkeys(); });
  return syncHotkeys();
}
