import { create } from "zustand";
import { AppInfo, inTauri, listApps } from "./engine";
import { setMembers } from "./actions";
import { Node, useStore } from "./store";

/** What to do when an app that isn't in any channel starts playing audio. */
export interface AppPolicy {
  /** ask: show a bar offering to add it. auto: add it to `channel` straight away. off: do nothing. */
  mode: "ask" | "auto" | "off";
  /** uid of the channel used by "auto". */
  channel: string | null;
}

interface AppWatchState {
  policy: AppPolicy;
  /** Apps you chose not to be asked about again (exe names). */
  ignored: string[];
  /** Apps playing right now that aren't in any channel and aren't ignored. */
  pending: AppInfo[];
  set: (p: Partial<Pick<AppWatchState, "policy" | "ignored" | "pending">>) => void;
}
export const useAppWatch = create<AppWatchState>(set => ({ policy: { mode: "ask", channel: null }, ignored: [], pending: [], set: p => set(p) }));

export const prettyApp = (exe: string) => exe.charAt(0).toUpperCase() + exe.slice(1);

/** Apps that are playing audio but are not a member of any channel and not ignored. */
export function pendingApps(apps: AppInfo[], sources: Node[], ignored: string[]): AppInfo[] {
  const assigned = new Set(sources.flatMap(n => (n.members ?? []).flatMap(m => (m.type === "input" && m.kind === "app" ? [m.key.toLowerCase()] : []))));
  const skip = new Set(ignored.map(x => x.toLowerCase()));
  const seen = new Set<string>();
  return apps.filter(a => {
    const k = a.exe.toLowerCase();
    if (!a.active || assigned.has(k) || skip.has(k) || seen.has(k)) return false;
    seen.add(k);
    return true;
  });
}

/** Put an app into a channel (it then stays there: members are saved, and the app is picked up whenever it runs). */
export async function addAppToChannel(app: AppInfo, channelUid: string) {
  const node = useStore.getState().sources.find(n => n.uid === channelUid);
  if (!node) throw new Error("that channel no longer exists");
  await setMembers(node.id, [...(node.members ?? []), { type: "input", kind: "app", key: app.exe, name: prettyApp(app.exe), pid: app.pid }]);
  useAppWatch.getState().set({ pending: useAppWatch.getState().pending.filter(p => p.exe !== app.exe) });
}

export function ignoreApp(exe: string) {
  const { ignored, pending, set } = useAppWatch.getState();
  set({ ignored: [...new Set([...ignored, exe.toLowerCase()])], pending: pending.filter(p => p.exe !== exe) });
}

let busy = false;
export async function scanApps() {
  if (busy) return;
  busy = true;
  try {
    const w = useAppWatch.getState();
    if (w.policy.mode === "off") { if (w.pending.length) w.set({ pending: [] }); return; }
    const st = useStore.getState();
    const pending = pendingApps(await listApps(), st.sources, w.ignored);
    if (w.policy.mode === "auto" && w.policy.channel && st.sources.some(n => n.uid === w.policy.channel)) {
      for (const a of pending) await addAppToChannel(a, w.policy.channel).catch(e => useStore.setState({ error: String(e) }));
      w.set({ pending: [] });
    } else {
      const same = pending.length === w.pending.length && pending.every((p, i) => p.exe === w.pending[i].exe);
      if (!same) w.set({ pending });
    }
  } catch { /* the engine may not be ready yet */ }
  finally { busy = false; }
}

let timer: ReturnType<typeof setInterval> | undefined;
export function startAppWatch() {
  if (!inTauri || timer) return;
  timer = setInterval(scanApps, 3000);
  void scanApps();
}
