import React, { useEffect, useState } from "react";
import ReactDOM from "react-dom/client";
import { Canvas } from "./components/Canvas";
import { Matrix } from "./components/Matrix";
import { Strips } from "./components/Strips";
import { startMockMeters, useStore } from "./store";
import { UpdateBanner } from "./components/UpdateBanner";
import { addAppSource, initEngine, inTauri, listApps, onMeters } from "./engine";
import "./styles.css";

function App() {
  const [version, setVersion] = useState("");
  useEffect(() => { if (inTauri) import("@tauri-apps/api/app").then(m => m.getVersion()).then(setVersion); }, []);
  const [view, setView] = useState<"cables" | "matrix">("cables");
  const { error, clearError, setTopology, setMeters } = useStore();
  const empty = useStore(s => s.sources.length === 0);

  useEffect(() => {
    if (!inTauri) { const t = startMockMeters(); return () => clearInterval(t); }
    let unlisten: (() => void) | undefined;
    let cancelled = false;
    initEngine()
      .then(t => { if (!cancelled) setTopology(t.sources as any, t.sinks as any); })
      .catch(e => useStore.setState({ error: String(e) }));
    onMeters((src, sink) => {
      setMeters(Object.fromEntries(src.map((v, i) => [i, v])), Object.fromEntries(sink.map((v, i) => [i, v])));
    }).then(u => { if (cancelled) u(); else unlisten = u; });
    return () => { cancelled = true; unlisten?.(); };
  }, []);

  // Every app with an audio session becomes a source automatically (and stays, so cables survive it going idle).
  useEffect(() => {
    if (!inTauri || empty) return;
    const known = new Set<string>(useStore.getState().sources.filter(s => s.kind === "app").map(s => s.name));
    let busy = false;
    const sync = async () => {
      if (busy) return;
      busy = true;
      try {
        for (const a of await listApps()) {
          if (known.has(a.exe)) continue;
          known.add(a.exe);
          useStore.getState().addSource(await addAppSource(a.exe, a.pid) as any);
        }
      } catch (e) { useStore.setState({ error: String(e) }); }
      busy = false;
    };
    sync();
    const t = setInterval(sync, 3000);
    return () => clearInterval(t);
  }, [empty]);

  return (
    <div className="shell">
      <header>
        <h1>Re-Route</h1>
        <nav>
          <button className={view === "cables" ? "active" : ""} onClick={() => setView("cables")}>Cables</button>
          <button className={view === "matrix" ? "active" : ""} onClick={() => setView("matrix")}>Matrix</button>
        </nav>
        <UpdateBanner />
        {error && <span className="error" onClick={clearError} title="Click to dismiss">⚠ {error}</span>}
        <span className="badge">{inTauri ? `live engine · v${version}` : "demo (mock meters)"}</span>
      </header>
      <main>{empty && inTauri ? <p className="hint">Loading devices…</p> : view === "cables" ? <Canvas /> : <Matrix />}</main>
      <Strips />
    </div>
  );
}
ReactDOM.createRoot(document.getElementById("root")!).render(<React.StrictMode><App /></React.StrictMode>);
