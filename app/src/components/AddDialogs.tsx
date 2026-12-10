import { useEffect, useState } from "react";
import { AppInfo, Catalog, addChannel, addMix, listApps, listCatalog } from "../engine";
import { useStore } from "../store";

function Modal({ title, onClose, children }: { title: string; onClose: () => void; children: React.ReactNode }) {
  useEffect(() => {
    const h = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    window.addEventListener("keydown", h);
    return () => window.removeEventListener("keydown", h);
  }, [onClose]);
  return (
    <div className="overlay" onMouseDown={onClose}>
      <div className="modal" onMouseDown={e => e.stopPropagation()}>
        <div className="mh"><h3>{title}</h3><button className="icon" onClick={onClose}>×</button></div>
        <div className="mb">{children}</div>
      </div>
    </div>
  );
}

const cap = (s: string) => s.charAt(0).toUpperCase() + s.slice(1);

/** Pick what the new channel listens to: a running app, a microphone/input, or what an output is playing. */
export function AddChannel({ onClose }: { onClose: () => void }) {
  const { sources, addSource } = useStore();
  const [cat, setCat] = useState<Catalog | null>(null);
  const [apps, setApps] = useState<AppInfo[]>([]);
  const [err, setErr] = useState<string | null>(null);

  useEffect(() => {
    const load = () => Promise.all([listCatalog(), listApps()]).then(([c, a]) => { setCat(c); setApps(a); }).catch(e => setErr(String(e)));
    load();
    const t = setInterval(() => listApps().then(setApps).catch(() => {}), 2000);
    return () => clearInterval(t);
  }, []);

  const taken = (kind: string, id: string) => sources.some(n => n.kind === kind && n.deviceId === id);
  const pick = async (kind: "mic" | "system" | "app", key: string, name: string, pid = 0) => {
    try {
      const n = await addChannel(kind, key, pid, name);
      addSource({ id: n.id, name: n.name, kind: n.kind as any, deviceId: n.deviceId });
      onClose();
    } catch (e) { setErr(String(e)); }
  };

  return (
    <Modal title="Create channel" onClose={onClose}>
      {err && <div className="merr">{err}</div>}
      <h4>Apps <small>currently with audio</small></h4>
      {apps.length === 0 && <div className="mempty">No apps with an audio session. Start playing something.</div>}
      {apps.map(a => (
        <button key={a.exe} className="mitem" disabled={taken("app", a.exe)} onClick={() => pick("app", a.exe, cap(a.exe), a.pid)}>
          <span className={a.active ? "dot live" : "dot"} />{cap(a.exe)}{taken("app", a.exe) && <em> added</em>}
        </button>
      ))}
      <h4>Inputs</h4>
      {cat?.captures.map(d => (
        <button key={d.id} className="mitem" disabled={taken("mic", d.id)} onClick={() => pick("mic", d.id, d.name)}>🎙 {d.name}{taken("mic", d.id) && <em> added</em>}</button>
      ))}
      <h4>System audio <small>everything an output is playing</small></h4>
      {cat?.renders.map(d => (
        <button key={d.id} className="mitem" disabled={taken("system", d.id)} onClick={() => pick("system", d.id, `${d.name} (system)`)}>🖥 {d.name}{taken("system", d.id) && <em> added</em>}</button>
      ))}
    </Modal>
  );
}

/** Create an output (mix) and link it to a real or virtual playback device. */
export function AddMix({ onClose }: { onClose: () => void }) {
  const { sinks, addSink } = useStore();
  const [cat, setCat] = useState<Catalog | null>(null);
  const [name, setName] = useState("");
  const [err, setErr] = useState<string | null>(null);
  useEffect(() => { listCatalog().then(setCat).catch(e => setErr(String(e))); }, []);

  const pick = async (id: string, devName: string) => {
    try {
      const n = await addMix(id, name.trim() || devName);
      addSink({ id: n.id, name: n.name, kind: "mix", deviceId: id, sub: devName });
      onClose();
    } catch (e) { setErr(String(e)); }
  };

  return (
    <Modal title="Create output" onClose={onClose}>
      {err && <div className="merr">{err}</div>}
      <label className="mname">Name <input autoFocus value={name} placeholder="defaults to the device name" onChange={e => setName(e.target.value)} /></label>
      <h4>Play to <small>hardware or virtual device</small></h4>
      {cat?.renders.map(d => {
        const taken = sinks.some(n => n.deviceId === d.id);
        return <button key={d.id} className="mitem" disabled={taken} onClick={() => pick(d.id, d.name)}>🔈 {d.name}{taken && <em> added</em>}</button>;
      })}
    </Modal>
  );
}
