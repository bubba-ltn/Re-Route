import { useEffect, useState } from "react";
import { create } from "zustand";
import { finishRecordings, inTauri, revealFile, startRecording, stopRecording } from "../engine";
import { Node, useStore } from "../store";

/** Recordings in progress (by "sink:3" / "source:1") and the last one that finished. */
interface RecState {
  active: Record<string, { since: number; path: string; name: string }>;
  last: { path: string; seconds: number; dropped: number } | null;
  set: (p: Partial<Pick<RecState, "active" | "last">>) => void;
}
export const useRec = create<RecState>(set => ({ active: {}, last: null, set: p => set(p) }));

const pad = (n: number) => String(n).padStart(2, "0");
const stamp = () => { const d = new Date(); return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}-${pad(d.getMinutes())}-${pad(d.getSeconds())}`; };
const clock = (s: number) => `${pad(Math.floor(s / 60))}:${pad(Math.floor(s % 60))}`;

export async function toggleRecording(side: "source" | "sink", node: Node) {
  const k = `${side}:${node.id}`;
  const { active, set } = useRec.getState();
  try {
    if (active[k]) {
      const res = await stopRecording(side, node.id);
      const { [k]: _gone, ...rest } = useRec.getState().active;
      set({ active: rest, last: res });
    } else {
      const path = await startRecording(side, node.id, `${node.name} ${stamp()}`);
      set({ active: { ...useRec.getState().active, [k]: { since: Date.now(), path, name: node.name } }, last: null });
    }
  } catch (e) { useStore.setState({ error: String(e) }); }
}

/** Download and install an app update, then restart. Installing ends the process abruptly, so recordings are finished first. */
export async function installUpdate(update: { download: () => Promise<void>; install: () => Promise<void> }) {
  await update.download();
  await finishRecordings();
  useRec.getState().set({ active: {} });
  await update.install();
  const { relaunch } = await import("@tauri-apps/plugin-process");
  await relaunch();
}

/** ⏺ on a channel or output header: start or stop recording it to a WAV. */
export function RecButton({ side, node }: { side: "source" | "sink"; node: Node }) {
  const on = useRec(s => !!s.active[`${side}:${node.id}`]);
  if (!inTauri) return null;
  return (
    <button className={on ? "icon recbtn on" : "icon recbtn"} title={on ? "Stop recording" : `Record ${node.name} to a WAV file`} onClick={() => toggleRecording(side, node)}>{on ? "⏹" : "⏺"}</button>
  );
}

/** Shows what is recording (with a clock) and, afterwards, where the file went. */
export function RecBar() {
  const active = useRec(s => s.active), last = useRec(s => s.last), set = useRec(s => s.set);
  const [, tick] = useState(0);
  const running = Object.values(active);
  useEffect(() => { if (!running.length) return; const t = setInterval(() => tick(n => n + 1), 500); return () => clearInterval(t); }, [running.length]);
  if (!running.length && !last) return null;
  return (
    <div className="recbar">
      {running.map(r => <span key={r.path} className="recnow">● REC {r.name} {clock((Date.now() - r.since) / 1000)}</span>)}
      {!running.length && last && (
        <>
          <span>Saved {clock(last.seconds)} to <code>{last.path}</code>{last.dropped > 0 && <b className="bad"> ({last.dropped} blocks dropped: the disk was too slow)</b>}</span>
          <button onClick={() => revealFile(last.path).catch(() => {})}>Show in folder</button>
          <button onClick={() => set({ last: null })}>Dismiss</button>
        </>
      )}
    </div>
  );
}
