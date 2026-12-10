import { useEffect, useState } from "react";
import { inTauri } from "../engine";

type Update = { version: string; downloadAndInstall: () => Promise<void> };

/** Checks GitHub Releases on launch (and every 6 h); offers a one-click install + restart. */
export function UpdateBanner() {
  const [update, setUpdate] = useState<Update | null>(null);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);

  useEffect(() => {
    if (!inTauri) return;
    const check = async () => {
      try {
        const { check } = await import("@tauri-apps/plugin-updater");
        const u = await check();
        if (u) setUpdate(u as unknown as Update);
      } catch { /* offline or no release yet: stay quiet */ }
    };
    check();
    const t = setInterval(check, 6 * 60 * 60 * 1000);
    return () => clearInterval(t);
  }, []);

  if (!update) return null;
  const install = async () => {
    setBusy(true); setErr(null);
    try {
      await update.downloadAndInstall();
      const { relaunch } = await import("@tauri-apps/plugin-process");
      await relaunch();
    } catch (e) { setErr(String(e)); setBusy(false); }
  };
  return (
    <span className="update">
      Re-Route {update.version} is available
      <button disabled={busy} onClick={install}>{busy ? "Installing…" : "Update & restart"}</button>
      {err && <em> {err}</em>}
    </span>
  );
}
