import { useState } from "react";
import { addFx, inTauri, listPlugins, openFxEditor, PluginInfo, removeFx, setFxBypass, setFxParam } from "../engine";
import { addBuiltin, addVoiceChain, BUILTIN_FX } from "../actions";
import { FxSlot, useStore } from "../store";
import { DEFAULT_DUCK, setDuck, useDuck } from "../ducking";

/** "Duck for": this channel lowers itself while another channel (usually the mic) is loud. */
function DuckSection({ id }: { id: number }) {
  const sources = useStore(s => s.sources);
  const me = sources.find(n => n.id === id);
  const c = useDuck(s => (me ? s.cfg[me.uid] : undefined));
  if (!me) return null;
  const others = sources.filter(n => n.uid !== me.uid);
  const row = (label: string, key: "threshold" | "reduction" | "attack" | "release", min: number, max: number, unit: string, flip = false) => {
    const v = c?.[key] ?? DEFAULT_DUCK[key];
    return (
      <label key={key}><span>{label}</span>
        <input type="range" min={min} max={max} step={key === "attack" || key === "release" ? 5 : 1} value={flip ? -v : v} onChange={e => setDuck(me.uid, { [key]: flip ? -+e.target.value : +e.target.value })} />
        <em>{flip ? -v : v} {unit}</em>
      </label>
    );
  };
  return (
    <div className="duck">
      <label className="duckpick">Lower this channel when
        <select value={c?.trigger ?? ""} onChange={e => setDuck(me.uid, { trigger: e.target.value || null })}>
          <option value="">(ducking off)</option>
          {others.map(n => <option key={n.uid} value={n.uid}>{n.name}</option>)}
        </select> is loud
      </label>
      {c && <div className="fxparams">
        {row("Starts at", "threshold", -60, 0, "dB")}
        {row("Lower by", "reduction", 0, 30, "dB", true)}
        {row("Attack", "attack", 5, 200, "ms")}
        {row("Release", "release", 50, 2000, "ms")}
        <span className="mnote">The other channel has to be connected to an output so it is live.</span>
      </div>}
    </div>
  );
}

const fmt = (v: number, unit: string) => `${Math.abs(v) >= 100 ? Math.round(v) : Math.round(v * 10) / 10}${unit === "%" || unit === ":1" ? "" : " "}${unit}`;

/** The settings of one built-in effect: a slider per setting, changing live. */
function Settings({ k, slot }: { k: string; slot: FxSlot }) {
  const params = slot.builtin?.params ?? [];
  const set = (key: string, value: number) => {
    const next = params.map(p => (p.key === key ? { ...p, value } : p));
    useStore.getState().updateFxSlot(k, slot.id, { builtin: { kind: slot.builtin!.kind, params: next } });
    setFxParam(slot.id, key, value).catch(e => useStore.setState({ error: String(e) }));
  };
  return (
    <div className="fxparams">
      {params.map(p => (
        <label key={p.key}>
          <span>{p.label}</span>
          <input type="range" min={p.min} max={p.max} step={p.max - p.min > 100 ? 1 : 0.1} value={p.value} onChange={e => set(p.key, +e.target.value)} />
          <em>{fmt(p.value, p.unit)}</em>
        </label>
      ))}
    </div>
  );
}

/** Insert chain for one source or output: built-in effects and VST3 plugins (bypass / settings / remove) and an add menu. */
export function FxPanel({ side, index, stepped = false }: { side: "source" | "sink"; index: number; stepped?: boolean }) {
  const k = `${side}:${index}`;
  const slots = useStore(s => s.fx[k]) ?? [];
  const [menu, setMenu] = useState<PluginInfo[] | null>(null);
  const [open, setOpen] = useState<number | null>(null);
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
  const addBuiltinSlot = (kind: string) => { setMenu(null); addBuiltin(side, index, kind).then(i => setOpen(i.id)).catch(fail); };

  const menuItems = menu && (
    <>
      <button onClick={() => { setMenu(null); addVoiceChain(side, index).catch(fail); }}>🎙 Voice chain<small> noise suppression, gate, EQ, compressor, limiter</small></button>
      {BUILTIN_FX.map(b => <button key={b.kind} onClick={() => addBuiltinSlot(b.kind)}>{b.name}<small> built-in</small></button>)}
      {menu.length === 0 && <div className="empty">No VST3 effects found in Common Files\VST3.</div>}
      {menu.map(p => <button key={p.path + p.cid} onClick={() => add(p)}>{p.name}<small> {p.vendor}</small></button>)}
      <button onClick={() => listPlugins(true).then(setMenu).catch(fail)}>↻ Rescan</button>
    </>
  );
  // In a window, "add an effect" is the next step of that window rather than a menu floating over it.
  if (stepped && menu) {
    return (
      <div className="fx fxstep">
        <button className="fxback" onClick={() => setMenu(null)}>← Back</button>
        <h4 className="fxsteph">Add an effect</h4>
        <div className="fxlist">{menuItems}</div>
      </div>
    );
  }

  return (
    <div className="fx">
      {slots.map(f => (
        <div key={f.id} className="slotwrap">
          <div className={f.bypass ? "slot off" : "slot"}>
            <button title={f.bypass ? "Enable" : "Bypass"} onClick={() => {
              useStore.getState().updateFxSlot(k, f.id, { bypass: !f.bypass });
              setFxBypass(f.id, !f.bypass).catch(fail);
            }}>⏻</button>
            <span className="fxname" title={f.builtin ? "Show settings" : f.name} onClick={() => (f.builtin ? setOpen(open === f.id ? null : f.id) : openFxEditor(f.id).catch(fail))}>{f.name}</span>
            <button title="Remove" onClick={() => { removeFx(f.id).then(() => useStore.getState().removeFxSlot(k, f.id)).catch(fail); }}>×</button>
          </div>
          {f.builtin && open === f.id && <Settings k={k} slot={f} />}
        </div>
      ))}
      {side === "source" && <DuckSection id={index} />}
      <button className="addfx" onClick={toggleMenu}>+ FX</button>
      {menu && !stepped && <div className="menu fxmenu">{menuItems}</div>}
    </div>
  );
}
