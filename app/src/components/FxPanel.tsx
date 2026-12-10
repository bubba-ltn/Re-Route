import { useState } from "react";
import { addFx, inTauri, listPlugins, openFxEditor, PluginInfo, removeFx, setFxBypass } from "../engine";
import { useStore } from "../store";

/** Insert chain for one source or output: plugin slots (bypass / edit / remove) and an add menu. */
export function FxPanel({ side, index }: { side: "source" | "sink"; index: number }) {
  const k = `${side}:${index}`;
  const slots = useStore(s => s.fx[k]) ?? [];
  const [menu, setMenu] = useState<PluginInfo[] | null>(null);
  if (!inTauri) return null;
  const fail = (e: unknown) => useStore.setState({ error: String(e) });

  const toggleMenu = async () => {
    if (menu) return setMenu(null);
    try { setMenu(await listPlugins()); } catch (e) { fail(e); }
  };
  const add = async (p: PluginInfo) => {
    setMenu(null);
    try {
      const fx = await addFx(side, index, p);
      useStore.getState().addFxSlot(k, { id: fx.id, name: fx.name, bypass: false });
    } catch (e) { fail(e); }
  };

  return (
    <div className="fx">
      {slots.map(f => (
        <div key={f.id} className={f.bypass ? "slot off" : "slot"}>
          <button title={f.bypass ? "Enable" : "Bypass"} onClick={() => {
            useStore.getState().updateFxSlot(k, f.id, { bypass: !f.bypass });
            setFxBypass(f.id, !f.bypass).catch(fail);
          }}>⏻</button>
          <span className="fxname" title={f.name} onClick={() => openFxEditor(f.id).catch(fail)}>{f.name}</span>
          <button title="Remove" onClick={() => { removeFx(f.id).then(() => useStore.getState().removeFxSlot(k, f.id)).catch(fail); }}>×</button>
        </div>
      ))}
      <button className="addfx" onClick={toggleMenu}>+ FX</button>
      {menu && (
        <div className="menu fxmenu">
          {menu.length === 0 && <div className="empty">No VST3 effects found in Common Files\VST3.</div>}
          {menu.map(p => <button key={p.path + p.cid} onClick={() => add(p)}>{p.name}<small> {p.vendor}</small></button>)}
          <button onClick={() => listPlugins(true).then(setMenu).catch(fail)}>↻ Rescan</button>
        </div>
      )}
    </div>
  );
}
