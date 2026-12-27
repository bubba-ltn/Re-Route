import React, { useEffect, useState } from "react";
import ReactDOM from "react-dom/client";
import { Canvas } from "./components/Canvas";
import { Matrix } from "./components/Matrix";
import { Strips } from "./components/Strips";
import { startMockMeters, useStore } from "./store";
import { UpdateBanner } from "./components/UpdateBanner";
import { DriverBanner } from "./components/DriverBanner";
import { SceneBar } from "./components/SceneBar";
import { Unassigned } from "./components/Unassigned";
import { useAppWatch } from "./appwatch";
import { RecBar } from "./components/RecBar";
import { Soundboard } from "./components/Soundboard";
import { SettingsDialog } from "./components/Settings";
import { Health, initEngine, inTauri, onHealth, onMeters, refreshStreams, resyncAudio } from "./engine";
import { reviveMissingDevices } from "./actions";
import { restoreLayout, startAutosave } from "./persist";
import "@fontsource/inter-tight/400.css";
import "@fontsource/inter-tight/500.css";
import "@fontsource/inter-tight/600.css";
import "@fontsource/jetbrains-mono/400.css";
import logo from "./logo.svg";
import "./styles.css";

function App() {
  const [health, setHealth] = useState<Health | null>(null);
  const unassigned = useAppWatch(s => s.pending.length);
  useEffect(() => {
    if (!inTauri) return;
    let un: (() => void) | undefined;
    onHealth(setHealth).then(u => (un = u));
    return () => un?.();
  }, []);
  const [version, setVersion] = useState("");
  useEffect(() => { if (inTauri) import("@tauri-apps/api/app").then(m => m.getVersion()).then(setVersion); }, []);
  const [view, setView] = useState<"cables" | "matrix" | "board" | "unassigned">("matrix");
  const [settings, setSettings] = useState(false);
  const { error, clearError, setMeters } = useStore();

  useEffect(() => {
    if (!inTauri) { const t = startMockMeters(); return () => clearInterval(t); }
    let unlisten: (() => void) | undefined;
    let cancelled = false;
    let stopSave: (() => void) | undefined;
    initEngine()
      .then(cat => restoreLayout(cat))
      .then(() => { if (!cancelled) stopSave = startAutosave(); })
      .catch(e => useStore.setState({ error: String(e) }));
    // Every few seconds: reattach apps that restarted and devices that reappeared, and learn which app inputs are still waiting.
    const revive = setInterval(() => {
      refreshStreams().then(ids => useStore.getState().setWaiting(ids)).catch(() => {});
      reviveMissingDevices().catch(() => {});
    }, 3000);
    onMeters((src, sink) => {
      setMeters(Object.fromEntries(src.map((v, i) => [i, v])), Object.fromEntries(sink.map((v, i) => [i, v])));
    }).then(u => { if (cancelled) u(); else unlisten = u; });
    return () => { cancelled = true; unlisten?.(); stopSave?.(); clearInterval(revive); };
  }, []);

  return (
    <div className="shell">
      <header>
        <h1><img src={logo} alt="" width={22} height={22} />Re-Route</h1>
        <nav>
          <button className={view === "matrix" ? "active" : ""} onClick={() => setView("matrix")}>Matrix</button>
          <button className={view === "cables" ? "active" : ""} onClick={() => setView("cables")}>Cables</button>
          <button className={view === "board" ? "active" : ""} onClick={() => setView("board")}>Soundboard</button>
          <button className={view === "unassigned" ? "active" : ""} onClick={() => setView("unassigned")}>Unassigned{unassigned > 0 && <span className="tabcount">{unassigned}</span>}</button>
        </nav>
        <SceneBar />
        <UpdateBanner />
        <DriverBanner />
        <button className="gear" title="Settings" onClick={() => setSettings(true)}>⚙</button>
        {health && (() => {
          const bad = health.underruns + health.drops + health.lateTicks;
          return (
            <button type="button" className={bad > 0 ? "health bad" : "health"}
              onClick={() => resyncAudio().then(() => setHealth({ underruns: 0, drops: 0, lateTicks: 0, maxWorkUs: 0 })).catch(e => useStore.setState({ error: String(e) }))}
              title={`dropouts ${health.underruns}, dropped packets ${health.drops}, late mixer ticks ${health.lateTicks}, slowest mixer block ${(health.maxWorkUs / 1000).toFixed(1)} ms of 5 ms. Click to re-sync and clear (also happens every hour, after any recording ends).`}>
              {bad > 0 ? `⚠ ${bad} audio glitches` : "● audio OK"} · {(health.maxWorkUs / 1000).toFixed(1)} ms
            </button>
          );
        })()}
        {error && <span className="error" onClick={clearError} title="Click to dismiss">⚠ {error}</span>}
        <span className="badge">{inTauri ? `live engine · v${version}` : "demo (mock meters)"}</span>
      </header>
      <RecBar />
      <main>{view === "cables" ? <Canvas /> : view === "board" ? <Soundboard /> : view === "unassigned" ? <Unassigned /> : <Matrix />}</main>
      {view === "cables" && <Strips />}
      {settings && <SettingsDialog onClose={() => setSettings(false)} />}
    </div>
  );
}
ReactDOM.createRoot(document.getElementById("root")!).render(<React.StrictMode><App /></React.StrictMode>);

// Test hook: lets automated checks drive the app (enabled with localStorage "reroute-debug").
if (localStorage.getItem("reroute-debug")) Promise.all([import("./actions"), import("./hotkeys"), import("./scenes"), import("./appwatch"), import("./board")]).then(([a, h, s, w, b]) => { (window as any).__reroute = { useStore, ...a, useHotkeys: h.useHotkeys, useScenes: s.useScenes, runAction: h.runAction, useAppWatch: w.useAppWatch, scanApps: w.scanApps, addAppToChannel: w.addAppToChannel, board: b, ...{ trayAction: (id: string) => import("./tray").then(t => t.trayAction(id)), trayModel: () => import("./tray").then(t => t.trayModel()) } }; });
