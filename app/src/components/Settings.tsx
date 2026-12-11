import { useEffect, useState } from "react";
import { inTauri } from "../engine";
import { Modal } from "./AddDialogs";
import { HotkeysEditor } from "./HotkeysEditor";
import { useAppWatch } from "../appwatch";
import { useStore } from "../store";

/** What to do when an app that isn't in any channel starts playing. */
function NewAppsSetting() {
  const { policy, ignored, set } = useAppWatch();
  const channels = useStore(s => s.sources);
  const value = policy.mode === "auto" && policy.channel ? `auto:${policy.channel}` : policy.mode;
  const change = (v: string) => set({ policy: v.startsWith("auto:") ? { mode: "auto", channel: v.slice(5) } : { mode: v as "ask" | "off", channel: policy.channel } });
  return (
    <div className="setrow upd">
      <span>New apps
        <small>When an app that isn't in any channel starts playing audio.{ignored.length > 0 && <> <a href="#" onClick={e => { e.preventDefault(); set({ ignored: [] }); }}>Forget {ignored.length} ignored</a></>}</small>
      </span>
      <select value={value} onChange={e => change(e.target.value)}>
        <option value="ask">List them under Unassigned</option>
        {channels.map(c => <option key={c.uid} value={`auto:${c.uid}`}>Add to {c.name}</option>)}
        <option value="off">Don't track them</option>
      </select>
    </div>
  );
}

/** App settings. For now: start Re-Route when you sign in to Windows (on by default). */
export function SettingsDialog({ onClose }: { onClose: () => void }) {
  const [start, setStart] = useState<boolean | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const call = async <T,>(cmd: string, args?: Record<string, unknown>) => (await import("@tauri-apps/api/core")).invoke<T>(cmd, args);
  useEffect(() => { if (inTauri) call<boolean>("autostart_get").then(setStart).catch(e => setErr(String(e))); }, []);
  const [version, setVersion] = useState("");
  const [upd, setUpd] = useState<{ state: "idle" | "checking" | "none" | "found" | "installing" | "error"; update?: { version: string; downloadAndInstall: () => Promise<void> }; msg?: string }>({ state: "idle" });
  useEffect(() => { if (inTauri) import("@tauri-apps/api/app").then(a => a.getVersion()).then(setVersion).catch(() => {}); }, []);
  const checkUpdates = async () => {
    setUpd({ state: "checking" });
    try {
      const { check } = await import("@tauri-apps/plugin-updater");
      const u = await check();
      setUpd(u ? { state: "found", update: u as unknown as { version: string; downloadAndInstall: () => Promise<void> } } : { state: "none" });
    } catch (e) { setUpd({ state: "error", msg: String(e) }); }
  };
  const install = async () => {
    const update = upd.update; if (!update) return;
    setUpd({ state: "installing", update });
    try {
      await update.downloadAndInstall();
      const { relaunch } = await import("@tauri-apps/plugin-process");
      await relaunch();
    } catch (e) { setUpd({ state: "error", msg: String(e) }); }
  };
  const toggle = async (on: boolean) => {
    setErr(null);
    try { await call("autostart_set", { enabled: on }); setStart(await call<boolean>("autostart_get")); }
    catch (e) { setErr(String(e)); }
  };
  return (
    <Modal title="Settings" onClose={onClose}>
      {err && <div className="merr">{err}</div>}
      {!inTauri
        ? <p className="mnote">Settings are available in the desktop app.</p>
        : (
          <>
          <label className="setrow">
            <input type="checkbox" disabled={start === null} checked={!!start} onChange={e => toggle(e.target.checked)} />
            <span>Start Re-Route when I sign in to Windows<small>It opens in the system tray, so your audio routing is ready without a window in the way.</small></span>
          </label>
          <div className="setrow upd">
            <span>Re-Route {version}
              <small>
                {upd.state === "idle" && "Updates are also checked automatically."}
                {upd.state === "checking" && "Checking for updates…"}
                {upd.state === "none" && "You have the latest version."}
                {upd.state === "found" && `Version ${upd.update?.version} is available.`}
                {upd.state === "installing" && "Downloading and installing…"}
                {upd.state === "error" && `Could not check for updates: ${upd.msg}`}
              </small>
            </span>
            {upd.state === "found" || upd.state === "installing"
              ? <button className="primary" disabled={upd.state === "installing"} onClick={install}>{upd.state === "installing" ? "Installing…" : "Update & restart"}</button>
              : <button disabled={upd.state === "checking"} onClick={checkUpdates}>Check for updates</button>}
          </div>
          <NewAppsSetting />
          <HotkeysEditor />
          </>
        )}
      <div className="mfoot"><span /><button className="primary" onClick={onClose}>Close</button></div>
    </Modal>
  );
}
