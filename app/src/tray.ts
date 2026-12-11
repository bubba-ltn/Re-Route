import { inTauri } from "./engine";
import { useStore } from "./store";
import { recallScene, useScenes } from "./scenes";
import { runAction } from "./hotkeys";
import { stopEverything, useBoard } from "./board";

/** What the tray menu should show right now. */
export function trayModel() {
  const st = useStore.getState();
  const active = useScenes.getState().active;
  return {
    allMuted: st.sinks.length > 0 && st.sinks.every(n => !!st.sinkMute[n.id]),
    scenes: useScenes.getState().scenes.map(s => ({ id: s.id, name: s.name, on: s.id === active })),
    outputs: st.sinks.map(n => ({ id: n.uid, name: n.name, on: !!st.sinkMute[n.id] })),
    channels: st.sources.map(n => ({ id: n.uid, name: n.name, on: !!st.srcMute[n.id] })),
    soundsPlaying: Object.keys(useBoard.getState().voices).length > 0,
  };
}

/** A tray menu click: the id says what (muteall, scene:<id>, out:<uid>, ch:<uid>, stopsounds). */
export function trayAction(id: string) {
  if (id === "muteall") runAction({ type: "muteAllOutputs" });
  else if (id === "stopsounds") stopEverything();
  else if (id.startsWith("scene:")) recallScene(id.slice(6));
  else if (id.startsWith("out:")) runAction({ type: "muteOutput", uid: id.slice(4) });
  else if (id.startsWith("ch:")) runAction({ type: "muteChannel", uid: id.slice(3) });
}

let started = false;
/** Keep the tray's right-click menu in step with the app, and carry out what you pick there. */
export async function startTray() {
  if (!inTauri || started) return;
  started = true;
  const { invoke } = await import("@tauri-apps/api/core");
  const { listen } = await import("@tauri-apps/api/event");
  await listen<string>("tray-action", e => trayAction(e.payload));
  let last = "", queued = false;
  const push = () => {
    queued = false;
    const m = trayModel(), json = JSON.stringify(m);
    if (json !== last) { last = json; invoke("set_tray_menu", { model: m }).catch(() => { last = ""; }); }
  };
  const schedule = () => { if (!queued) { queued = true; queueMicrotask(push); } }; // no timers: a hidden window throttles them
  useStore.subscribe(schedule); useScenes.subscribe(schedule); useBoard.subscribe(schedule);
  push();
}
