import { useEffect, useState } from "react";
import { DriverInfo, driverInstall, driverStatus, inTauri, listCatalog } from "../engine";
import { findVbCables } from "../cables";

/** Offers to install the Re-Route virtual audio devices (System, Game, Stream Mic, ...) when they're missing. */
export function DriverBanner() {
  const [info, setInfo] = useState<DriverInfo | null>(null);
  const [busy, setBusy] = useState(false);
  const [done, setDone] = useState<string | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [vb, setVb] = useState<number | null>(null);

  useEffect(() => {
    if (!inTauri) return;
    const poll = () => driverStatus().then(setInfo).catch(() => {});
    poll();
    listCatalog().then(c => setVb(findVbCables(c).length)).catch(() => {});
    const t = setInterval(poll, 5000);
    return () => clearInterval(t);
  }, []);

  if (!info) return null;
  const install = async () => {
    setBusy(true); setErr(null);
    try { setDone(await driverInstall()); }
    catch (e) { setErr(String(e)); }
    setBusy(false);
  };
  const restart = async () => { const { relaunch } = await import("@tauri-apps/plugin-process"); await relaunch(); };

  if (done) {
    return <span className="driver ok">Virtual audio devices {done}. <button onClick={restart}>Restart Re-Route</button></span>;
  }
  if (info.state === "problem") {
    return (
      <span className="driver bad" title={`Windows problem code ${info.problem}`}>
        The Re-Route audio driver is installed but Windows blocked it{info.problem === 52 ? " (it isn't signed for this PC)" : ""}.
      </span>
    );
  }
  if (info.state === "notInstalled" && info.packageAvailable) {
    return (
      <span className="driver">
        Virtual audio devices (System, Game, Stream Mic…) aren't installed.
        <button disabled={busy} onClick={install}>{busy ? "Installing…" : "Install"}</button>
        {err && <em> {err}</em>}
      </span>
    );
  }
  if (info.state === "notInstalled" && !info.packageAvailable && vb === 0) {
    return <span className="driver">No virtual cables found. Install VB-CABLE from vb-audio.com/Cable, then restart Re-Route.</span>;
  }
  return null;
}
