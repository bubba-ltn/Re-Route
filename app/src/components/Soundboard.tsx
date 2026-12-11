import { useEffect } from "react";
import { playingSounds } from "../engine";
import { addPadsFromDialog, isPlaying, playPad, refreshPlaying, removePad, stopEverything, stopPad, updatePad, useBoard } from "../board";
import { setMembers } from "../actions";
import { useStore } from "../store";

/** Sound pads: click to play a file into whichever channel has the Soundboard in it. */
export function Soundboard() {
  const pads = useBoard(s => s.pads);
  const voices = useBoard(s => s.voices);
  const sources = useStore(s => s.sources);
  const homes = sources.filter(n => (n.members ?? []).some(m => m.type === "input" && m.kind === "board"));
  useEffect(() => {
    const t = setInterval(() => { if (Object.keys(useBoard.getState().voices).length) playingSounds().then(refreshPlaying).catch(() => {}); }, 250);
    return () => clearInterval(t);
  }, []);
  const addTo = (uid: string) => {
    const n = sources.find(x => x.uid === uid);
    if (n) setMembers(n.id, [...(n.members ?? []), { type: "input", kind: "board", key: "main", name: "Soundboard" }]).catch(e => useStore.setState({ error: String(e) }));
  };
  return (
    <div className="sb">
      <div className="sbtop">
        <button className="primary" onClick={() => addPadsFromDialog().catch(e => useStore.setState({ error: String(e) }))}>+ Add sounds…</button>
        <button onClick={stopEverything} disabled={!Object.keys(voices).length}>⏹ Stop all</button>
        <span className="sbhome">
          {homes.length > 0
            ? <>Plays through: <b>{homes.map(h => h.name).join(", ")}</b> (connect that channel to an output to hear it)</>
            : <>Not heard yet. Add the Soundboard to a channel: <select defaultValue="" onChange={e => e.target.value && addTo(e.target.value)}><option value="">choose a channel…</option>{sources.map(n => <option key={n.uid} value={n.uid}>{n.name}</option>)}</select></>}
        </span>
      </div>
      {pads.length === 0 && <p className="mnote">No sounds yet. Add wav, mp3, flac, ogg or m4a files (up to 5 minutes each).</p>}
      <div className="sbgrid">
        {pads.map(p => {
          const on = (voices[p.id] ?? []).length > 0;
          return (
            <div key={p.id} className={on ? "pad on" : "pad"}>
              <button className="padbtn" title={p.path} onClick={() => (on && p.loop ? stopPad(p.id) : void playPad(p.id))}><span className="padglyph">{on ? "▶" : "▷"}</span> {p.name}</button>
              <div className="padrow">
                <input type="range" min={0} max={100} value={p.volume} title={`${p.volume}%`} onChange={e => updatePad(p.id, { volume: +e.target.value })} />
                <span>{p.volume}%</span>
                <label title="Repeat until stopped"><input type="checkbox" checked={p.loop} onChange={e => updatePad(p.id, { loop: e.target.checked })} /> loop</label>
                <button className="icon padstop" title="Stop" aria-hidden={!on} tabIndex={on ? 0 : -1} style={{ visibility: on ? "visible" : "hidden" }} onClick={() => stopPad(p.id)}>⏹</button>
                <button className="icon x" style={{ opacity: 1 }} title="Remove" onClick={() => removePad(p.id)}>×</button>
              </div>
            </div>
          );
        })}
        {Array.from({ length: Math.max(1, 6 - pads.length) }, (_, i) => (
          <button key={`empty${i}`} className="pad empty" title="Add a sound" onClick={() => addPadsFromDialog().catch(e => useStore.setState({ error: String(e) }))} />
        ))}
      </div>
    </div>
  );
}
export { isPlaying };
