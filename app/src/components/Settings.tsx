import { useEffect, useState } from "react";
import { inTauri } from "../engine";
import { Modal } from "./AddDialogs";

/** App settings. For now: start Re-Route when you sign in to Windows (on by default). */
export function SettingsDialog({ onClose }: { onClose: () => void }) {
  const [start, setStart] = useState<boolean | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const call = async <T,>(cmd: string, args?: Record<string, unknown>) => (await import("@tauri-apps/api/core")).invoke<T>(cmd, args);
  useEffect(() => { if (inTauri) call<boolean>("autostart_get").then(setStart).catch(e => setErr(String(e))); }, []);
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
          <label className="setrow">
            <input type="checkbox" disabled={start === null} checked={!!start} onChange={e => toggle(e.target.checked)} />
            <span>Start Re-Route when I sign in to Windows<small>It opens in the system tray, so your audio routing is ready without a window in the way.</small></span>
          </label>
        )}
      <div className="mfoot"><span /><button className="primary" onClick={onClose}>Close</button></div>
    </Modal>
  );
}
