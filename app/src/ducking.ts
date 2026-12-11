import { create } from "zustand";
import { inTauri } from "./engine";
import { useStore } from "./store";

/** Ducking settings of one channel: it lowers itself while the trigger channel is loud (music under a microphone). */
export interface DuckSetting { trigger: string; threshold: number; reduction: number; attack: number; release: number }
export const DEFAULT_DUCK: Omit<DuckSetting, "trigger"> = { threshold: -40, reduction: -12, attack: 20, release: 400 };

interface DuckState {
  /** By the ducked channel's uid; trigger is another channel's uid. */
  cfg: Record<string, DuckSetting>;
  set: (cfg: Record<string, DuckSetting>) => void;
}
export const useDuck = create<DuckState>(set => ({ cfg: {}, set: cfg => set({ cfg }) }));

const call = async <T,>(cmd: string, args: Record<string, unknown>) => (await import("@tauri-apps/api/core")).invoke<T>(cmd, args);

/** Tell the engine what a channel ducks for (or turn it off). */
export async function pushDuck(uid: string) {
  if (!inTauri) return;
  const st = useStore.getState();
  const node = st.sources.find(n => n.uid === uid);
  if (!node) return;
  const c = useDuck.getState().cfg[uid];
  const trig = c && st.sources.find(n => n.uid === c.trigger);
  await call("set_duck", trig ? { id: node.id, trigger: trig.id, threshold: c.threshold, reduction: c.reduction, attack: c.attack, release: c.release } : { id: node.id, trigger: null, threshold: 0, reduction: 0, attack: 1, release: 1 });
}

/** Change a channel's ducking (null trigger = off). */
export function setDuck(uid: string, patch: Partial<Omit<DuckSetting, "trigger">> & { trigger?: string | null }) {
  const cfg = { ...useDuck.getState().cfg };
  if (patch.trigger === null || (patch.trigger === undefined && !cfg[uid])) { delete cfg[uid]; }
  else cfg[uid] = { ...DEFAULT_DUCK, ...cfg[uid], ...patch, trigger: (patch.trigger ?? cfg[uid]?.trigger) as string };
  useDuck.getState().set(cfg);
  void pushDuck(uid).catch(e => useStore.setState({ error: String(e) }));
}

/** After a layout is restored: send every saved ducking setting to the engine. */
export async function pushAllDuck() {
  for (const uid of Object.keys(useDuck.getState().cfg)) await pushDuck(uid).catch(() => {});
}
