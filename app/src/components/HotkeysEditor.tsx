import { useState } from "react";
import { accelFromEvent, Hotkey, HotkeyAction, useHotkeys } from "../hotkeys";
import { useStore } from "../store";
import { useScenes } from "../scenes";
import { useBoard } from "../board";

const newId = () => globalThis.crypto?.randomUUID?.() ?? `${Date.now()}-${Math.random().toString(16).slice(2)}`;

/** Settings section: global keyboard shortcuts (they work even when Re-Route is hidden in the tray). */
export function HotkeysEditor() {
  const { hotkeys, errors, set } = useHotkeys();
  const sources = useStore(s => s.sources), sinks = useStore(s => s.sinks);
  const scenes = useScenes(s => s.scenes);
  const pads = useBoard(s => s.pads);
  const [recording, setRecording] = useState<string | null>(null);

  const update = (id: string, patch: Partial<Hotkey>) => set({ hotkeys: hotkeys.map(h => (h.id === id ? { ...h, ...patch } : h)) });
  const add = () => set({ hotkeys: [...hotkeys, { id: newId(), accel: "", action: { type: "muteAllOutputs" } }] });

  // One <select> holds both the kind and the target: "muteChannel:<uid>", "scene:<id>", "muteAllOutputs".
  const value = (a: HotkeyAction) => (a.type === "muteChannel" || a.type === "muteOutput" ? `${a.type}:${a.uid}` : a.type === "scene" ? `scene:${a.id}` : a.type === "pad" ? `pad:${a.id}` : a.type);
  const parse = (v: string): HotkeyAction => {
    const [t, ...rest] = v.split(":"), id = rest.join(":");
    if (t === "muteChannel" || t === "muteOutput") return { type: t, uid: id };
    if (t === "scene") return { type: "scene", id };
    if (t === "pad") return { type: "pad", id };
    return { type: "muteAllOutputs" };
  };

  return (
    <div className="hkeys">
      <h4>Hotkeys</h4>
      <p className="mnote">Global shortcuts, even while Re-Route sits in the tray. Click a key box, then press the combination (Ctrl/Alt/Shift plus a key, or an F-key).</p>
      {hotkeys.map(h => (
        <div key={h.id} className="hkrow">
          <input className={`hkkey${recording === h.id ? " rec" : ""}`} readOnly value={recording === h.id ? "Press keys…" : h.accel || "Set key"} onFocus={() => setRecording(h.id)} onBlur={() => setRecording(null)}
            onKeyDown={e => { e.preventDefault(); if (e.key === "Escape") { (e.target as HTMLInputElement).blur(); return; } const a = accelFromEvent(e); if (a) { update(h.id, { accel: a }); (e.target as HTMLInputElement).blur(); } }} />
          <select value={value(h.action)} onChange={e => update(h.id, { action: parse(e.target.value) })}>
            <option value="muteAllOutputs">Mute / unmute all outputs</option>
            {scenes.length > 0 && <optgroup label="Recall scene">{scenes.map(s => <option key={s.id} value={`scene:${s.id}`}>{s.name}</option>)}</optgroup>}
            {pads.length > 0 && <optgroup label="Play sound">{pads.map(p => <option key={p.id} value={`pad:${p.id}`}>{p.name}</option>)}</optgroup>}
            <optgroup label="Mute channel">{sources.map(n => <option key={n.uid} value={`muteChannel:${n.uid}`}>{n.name}</option>)}</optgroup>
            <optgroup label="Mute output">{sinks.map(n => <option key={n.uid} value={`muteOutput:${n.uid}`}>{n.name}</option>)}</optgroup>
          </select>
          <button className="icon x" style={{ opacity: 1 }} title="Remove hotkey" onClick={() => set({ hotkeys: hotkeys.filter(x => x.id !== h.id) })}>×</button>
          {errors[h.id] && <div className="merr hkerr">{errors[h.id]}</div>}
        </div>
      ))}
      <button onClick={add}>+ Add hotkey</button>
    </div>
  );
}
