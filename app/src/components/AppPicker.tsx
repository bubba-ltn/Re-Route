import { useEffect, useState } from "react";
import { AppInfo, addAppSource, listApps } from "../engine";
import { useStore } from "../store";

/** Dropdown of apps with an audio session; picking one adds it as a routable source. */
export function AppPicker() {
  const [open, setOpen] = useState(false);
  const [apps, setApps] = useState<AppInfo[]>([]);
  const sources = useStore(s => s.sources);
  const { addSource } = useStore();

  useEffect(() => {
    if (!open) return;
    const load = () => listApps().then(setApps).catch(e => useStore.setState({ error: String(e) }));
    load();
    const t = setInterval(load, 2000);
    return () => clearInterval(t);
  }, [open]);

  const add = async (a: AppInfo) => {
    try {
      addSource(await addAppSource(a.exe, a.pid) as any);
    } catch (e) { useStore.setState({ error: String(e) }); }
  };
  const added = new Set(sources.filter(s => s.kind === "app").map(s => s.name));

  return (
    <div className="picker">
      <button onClick={() => setOpen(!open)}>+ App</button>
      {open && (
        <div className="menu">
          {apps.length === 0 && <div className="empty">No apps with audio yet. Start playing something.</div>}
          {apps.map(a => (
            <button key={a.exe} disabled={added.has(a.exe)} onClick={() => add(a)}>
              <span className={a.active ? "dot live" : "dot"} />{a.exe}{added.has(a.exe) ? " ✓" : ""}
            </button>
          ))}
        </div>
      )}
    </div>
  );
}
