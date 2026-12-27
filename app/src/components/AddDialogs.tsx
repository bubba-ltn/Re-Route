import { useCallback, useEffect, useRef, useState } from "react";
import { appOutputGet, appOutputSet, AppInfo, Catalog, listApps, listCatalog } from "../engine";
import { findVbCables } from "../cables";
import { dbToPct, pctToDb } from "../levels";
import { describeControl, midiPorts, openMidi, useMidi } from "../midi";
import { nameVbCable, addDefaultChannels, changeMixDevices, eligibleChannels, newChannel, newMix, setMembers, setMonitor, addMonitorDevice, removeMonitorDevice, toggleMixDevice } from "../actions";
import { Member, useStore } from "../store";

export function Modal({ title, onClose, children }: { title: string; onClose: () => void; children: React.ReactNode }) {
  // Fades in and out over 250ms: it mounts hidden, shows on the next frames, and waits for the fade-out before it really closes.
  const [shown, setShown] = useState(false);
  const closing = useRef(false);
  useEffect(() => {
    let r2 = 0;
    const r1 = requestAnimationFrame(() => { r2 = requestAnimationFrame(() => setShown(true)); });
    return () => { cancelAnimationFrame(r1); cancelAnimationFrame(r2); };
  }, []);
  const close = useCallback(() => {
    if (closing.current) return;
    closing.current = true;
    setShown(false);
    setTimeout(onClose, 250);
  }, [onClose]);
  useEffect(() => {
    const h = (e: KeyboardEvent) => e.key === "Escape" && close();
    window.addEventListener("keydown", h);
    return () => window.removeEventListener("keydown", h);
  }, [close]);
  return (
    <div className={`overlay${shown ? " in" : ""}`} onMouseDown={close}>
      <div className="modal" role="dialog" aria-label={title} onMouseDown={e => e.stopPropagation()}>
        <div className="mh"><h3>{title}</h3>
          <button className="closex" aria-label="Close" title="Close" onClick={close}>
            <svg width="14" height="14" viewBox="0 0 14 14" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" aria-hidden="true"><path d="M2 2l10 10M12 2L2 12" /></svg>
          </button>
        </div>
        <div className="mb">{children}</div>
      </div>
    </div>
  );
}

const cap = (s: string) => s.charAt(0).toUpperCase() + s.slice(1);
type InputMember = Extract<Member, { type: "input" }>;
const sameInput = (a: Member, b: InputMember) => a.type === "input" && a.kind === b.kind && a.key === b.key;

/** Where an app's own sound plays. Re-Route copies the app's audio into the channel either way; pointing the original at a device you don't listen to (or an unused cable) leaves only the mixed version audible. */
function AppOwnSound({ exe }: { exe: string }) {
  const [cat, setCat] = useState<Catalog | null>(null);
  const [cur, setCur] = useState<string | null | undefined>(undefined); // undefined = unknown (app not running)
  const [err, setErr] = useState<string | null>(null);
  useEffect(() => { listCatalog().then(setCat).catch(() => {}); appOutputGet(exe).then(setCur).catch(() => setCur(undefined)); }, [exe]);
  if (cur === undefined) return null;
  const change = (v: string) => { setErr(null); appOutputSet(exe, v || null).then(() => setCur(v || null)).catch(e => setErr(String(e))); };
  return (
    <label className="ownsound">Its own sound plays on
      <select value={cur ?? ""} onChange={e => change(e.target.value)}>
        <option value="">Windows default</option>
        {cat?.renders.map(d => <option key={d.id} value={d.id}>{d.name}</option>)}
      </select>
      {err && <em className="bad"> {err}</em>}
    </label>
  );
}

/** Apps with audio, microphones/inputs, and each output's system audio. Calls onPick with the chosen input. */
function SourceList({ taken, onPick }: { taken: (m: InputMember) => boolean; onPick: (m: InputMember) => void }) {
  const [cat, setCat] = useState<Catalog | null>(null);
  const [apps, setApps] = useState<AppInfo[]>([]);
  const [err, setErr] = useState<string | null>(null);
  useEffect(() => {
    Promise.all([listCatalog(), listApps()]).then(([c, a]) => { setCat(c); setApps(a); }).catch(e => setErr(String(e)));
    const t = setInterval(() => listApps().then(setApps).catch(() => {}), 2000);
    return () => clearInterval(t);
  }, []);
  const item = (m: InputMember, label: React.ReactNode) => (
    <button key={m.kind + m.key} className="mitem" disabled={taken(m)} onClick={() => onPick(m)}>{label}{taken(m) && <em> added</em>}</button>
  );
  return (
    <>
      {err && <div className="merr">{err}</div>}
      <h4>Apps <small>currently with audio</small></h4>
      {apps.length === 0 && <div className="mempty">No apps with an audio session. Start playing something.</div>}
      {apps.map(a => item({ type: "input", kind: "app", key: a.exe, name: cap(a.exe), pid: a.pid }, <><span className={a.active ? "dot live" : "dot"} />{cap(a.exe)}</>))}
      <h4>Soundboard <small>sounds you play on demand</small></h4>
      {item({ type: "input", kind: "board", key: "main", name: "Soundboard" }, <>🎹 Soundboard</>)}
      <h4>Inputs</h4>
      {cat?.captures.map(d => item({ type: "input", kind: "mic", key: d.id, name: d.name }, <>🎙 {d.name}</>))}
      <h4>System audio <small>everything an output is playing</small></h4>
      {cat?.renders.map(d => item({ type: "input", kind: "system", key: d.id, name: `${d.name} (system)` }, <>🖥 {d.name}</>))}
    </>
  );
}

/** "+ Create channel": name it, then fill it with apps/inputs/other channels. */
export function CreateChannel({ onClose, onCreated }: { onClose: () => void; onCreated: (id: number) => void }) {
  const n = useStore(s => s.sources.length);
  const [name, setName] = useState("");
  const [err, setErr] = useState<string | null>(null);
  const create = async () => {
    try { const node = await newChannel(name.trim() || `Channel ${n + 1}`); onClose(); onCreated(node.id); }
    catch (e) { setErr(String(e)); }
  };
  return (
    <Modal title="Create virtual channel" onClose={onClose}>
      {err && <div className="merr">{err}</div>}
      <p className="mhelp">A channel mixes whatever you put in it: apps, microphones, system audio, even other channels. Then connect it to any output.</p>
      <label className="mname">Name <input autoFocus value={name} placeholder={`Channel ${n + 1}`} onChange={e => setName(e.target.value)} onKeyDown={e => e.key === "Enter" && create()} /></label>
      <div className="mrow">
        <button className="mbtn primary" onClick={create}>Create and add sources…</button>
        <button className="mbtn" onClick={() => addDefaultChannels().then(onClose).catch(e => setErr(String(e)))} title="System, Browser, Stream, Music, Game, AUX">Add default channels</button>
      </div>
    </Modal>
  );
}

/** What's inside a channel: add/remove apps, inputs and other channels. */
export function MembersDialog({ id, onClose }: { id: number; onClose: () => void }) {
  const node = useStore(s => s.sources.find(n => n.id === id));
  const sources = useStore(s => s.sources);
  const waiting = useStore(s => s.waiting);
  const [err, setErr] = useState<string | null>(null);
  if (!node) return null;
  const members = node.members ?? [];
  const apply = (next: Member[]) => setMembers(id, next).catch(e => setErr(String(e)));
  const label = (m: Member) => (m.type === "input" ? m.name : sources.find(n => n.uid === m.uid)?.name ?? "(removed channel)");

  return (
    <Modal title={node.name} onClose={onClose}>
      {err && <div className="merr">{err}</div>}
      <h4>In this channel</h4>
      {members.length === 0 && <div className="mempty">Empty. Add apps, inputs or other channels below.</div>}
      {members.map((m, i) => (
        <div key={i} className="mmember">
          <span>
            {m.type === "channel" ? "🎚 " : m.kind === "mic" ? "🎙 " : m.kind === "system" ? "🖥 " : m.kind === "board" ? "🎹 " : "▶ "}{label(m)}
            {m.type === "input" && m.missing && <em className="bad"> not found</em>}
            {m.type === "input" && m.inputId !== undefined && waiting[m.inputId] && <em className="wait"> waiting for app</em>}
            {m.type === "input" && m.kind === "app" && <AppOwnSound exe={m.key} />}
          </span>
          <button className="icon" title="Remove" onClick={() => apply(members.filter((_, j) => j !== i))}>×</button>
        </div>
      ))}
      <h4>Add another channel</h4>
      {eligibleChannels(id).filter(c => !members.some(m => m.type === "channel" && m.uid === c.uid)).map(c => (
        <button key={c.uid} className="mitem" onClick={() => apply([...members, { type: "channel", uid: c.uid }])}>🎚 {c.name}</button>
      ))}
      {eligibleChannels(id).length === 0 && <div className="mempty">No other channels yet.</div>}
      <SourceList taken={m => members.some(x => sameInput(x, m))} onPick={m => apply([...members, m])} />
    </Modal>
  );
}

/** "+ output": a named output, optionally linked to a physical (or virtual) playback device. */
export function CreateMix({ onClose }: { onClose: () => void }) {
  const n = useStore(s => s.sinks.length);
  const [cat, setCat] = useState<Catalog | null>(null);
  const [name, setName] = useState("");
  const [err, setErr] = useState<string | null>(null);
  useEffect(() => { listCatalog().then(setCat).catch(e => setErr(String(e))); }, []);
  const pick = async (device: { id: string; name: string } | null) => {
    try { await newMix(name.trim() || device?.name || `Output ${n + 1}`, device ? [device] : []); onClose(); }
    catch (e) { setErr(String(e)); }
  };
  return (
    <Modal title="Create virtual output" onClose={onClose}>
      {err && <div className="merr">{err}</div>}
      <label className="mname">Name <input autoFocus value={name} placeholder={`Output ${n + 1}`} onChange={e => setName(e.target.value)} /></label>
      <h4>Play to <small>optional: you can change this any time</small></h4>
      <button className="mitem" onClick={() => pick(null)}>◌ No physical output <small>(virtual only)</small></button>
      {cat?.renders.map(d => <button key={d.id} className="mitem" onClick={() => pick(d)}>🔈 {d.name}</button>)}
    </Modal>
  );
}

/** Open an output: rename it, set its volume, choose the physical device it plays to, and choose whether it is the one you monitor. */
export function OutputDialog({ id, onClose }: { id: number; onClose: () => void }) {
  const node = useStore(s => s.sinks.find(n => n.id === id));
  const st = useStore();
  const [tab, setTab] = useState<"out" | "mon" | "midi">("out");
  const [cat, setCat] = useState<Catalog | null>(null);
  const [err, setErr] = useState<string | null>(null);
  useEffect(() => { listCatalog().then(setCat).catch(e => setErr(String(e))); }, []);
  if (!node) return null;
  const gain = st.sinkGain[id] ?? 0;
  const monitored = st.monitor.target === node.uid;
  const monitoredOther = st.monitor.target && !monitored ? st.sinks.find(n => n.uid === st.monitor.target)?.name : null;
  const onMon = (d: { id: string }) => monitored && st.monitor.devices.some(x => x.id === d.id);
  const fail = (e: unknown) => setErr(String(e));
  const devs = node.devices ?? [];
  const has = (d: { id: string }) => devs.some(x => x.id === d.id);
  return (
    <Modal title="Output" onClose={onClose}>
      {err && <div className="merr">{err}</div>}
      <input className="oname" value={node.name} onChange={e => st.patchNode("sink", id, { name: e.target.value })}
        onBlur={() => { if (cat) for (const c of findVbCables(cat)) if (devs.some(d => d.id === c.input.id)) void nameVbCable(c, node.name); }} />
      <label className="mvol">Volume
        <input type="range" min={0} max={100} step={1} value={dbToPct(gain)} onChange={e => st.setSinkGain(id, pctToDb(+e.target.value))} />
        <span>{dbToPct(gain)}%</span>
      </label>
      <div className="tabs">
        <button className={tab === "out" ? "on" : ""} onClick={() => setTab("out")}>Audio output</button>
        <button className={tab === "mon" ? "on" : ""} onClick={() => setTab("mon")}>Monitor{monitored ? " 🎧" : ""}</button>
        <button className={tab === "midi" ? "on" : ""} onClick={() => setTab("midi")}>Controller</button>
      </div>
      {tab === "out" && (
        <>
          <h4>Plays to <small>pick as many devices as you like; all play this mix</small></h4>
          <button className="mitem" disabled={devs.length === 0} onClick={() => changeMixDevices(id, []).catch(fail)}>◌ No physical output <small>(virtual only)</small></button>
          {cat?.renders.map(d => (
            <button key={d.id} className={`mitem${has(d) ? " sel" : ""}`} onClick={() => toggleMixDevice(id, d).catch(fail)}>
              {has(d) ? "☑" : "☐"} {d.name}{has(d) && node.missing?.includes(d.id) && <em className="bad"> not found</em>}
            </button>
          ))}
          {devs.filter(d => !cat?.renders.some(r => r.id === d.id)).map(d => (
            <button key={d.id} className="mitem sel" onClick={() => toggleMixDevice(id, d).catch(fail)}>☑ {d.name}<em className="bad"> not found</em></button>
          ))}
        </>
      )}
      {tab === "mon" && (
        <>
          <h4>Monitor <small>pick as many devices as you like; only one output is monitored at a time</small></h4>
          <button className="mitem" disabled={!monitored} onClick={() => setMonitor(null).catch(fail)}>{monitored ? "◌ Stop monitoring this output" : "◌ Not monitored"}</button>
          {monitoredOther && <p className="mnote">Currently monitoring <b>{monitoredOther}</b>. Choosing a device below moves monitoring here.</p>}
          <h4>Listen on</h4>
          {cat?.renders.map(d => (
            <button key={d.id} className={`mitem${onMon(d) ? " sel" : ""}`} onClick={() => (onMon(d) ? removeMonitorDevice(d) : addMonitorDevice(node.uid, d)).catch(fail)}>
              {onMon(d) ? "☑" : "☐"} 🎧 {d.name}{onMon(d) && st.monitor.missing?.includes(d.id) && <em className="bad"> not found</em>}
            </button>
          ))}
          {monitored && st.monitor.devices.filter(d => !cat?.renders.some(r => r.id === d.id)).map(d => (
            <button key={d.id} className="mitem sel" onClick={() => removeMonitorDevice(d).catch(fail)}>☑ 🎧 {d.name}<em className="bad"> not found</em></button>
          ))}
        </>
      )}
      {tab === "midi" && <MidiTab uid={node.uid} />}
      <div className="mfoot"><button className="danger" onClick={() => { st.removeSink(id); onClose(); }}>Delete output</button><button className="primary" onClick={onClose}>Close</button></div>
    </Modal>
  );
}

/** Map hardware faders/knobs/buttons (MIDI) to an output's volume and mute: pick the device, press Learn, move the control. */
function MidiTab({ uid }: { uid: string }) {
  const mi = useMidi();
  const [ports, setPorts] = useState<string[]>([]);
  const [err, setErr] = useState<string | null>(null);
  const refresh = () => midiPorts().then(setPorts).catch(e => setErr(String(e)));
  useEffect(() => { refresh(); }, []);
  const row = (what: "volume" | "mute", label: string) => {
    const m = mi.maps.find(x => x.side === "sink" && x.uid === uid && x.what === what);
    const learning = mi.learning?.uid === uid && mi.learning.what === what;
    return (
      <div className="midirow">
        <span>{label}</span>
        <em>{learning ? "move a control now…" : m ? describeControl(m.control) : "not mapped"}</em>
        <button disabled={!mi.port} onClick={() => mi.set({ learning: learning ? null : { side: "sink", uid, what } })}>{learning ? "Cancel" : "Learn"}</button>
        {m && <button onClick={() => mi.set({ maps: mi.maps.filter(x => x !== m) })}>Clear</button>}
      </div>
    );
  };
  return (
    <>
      {err && <div className="merr">{err}</div>}
      <h4>MIDI device <small>faders, knobs or buttons that send MIDI</small></h4>
      <select className="midisel" value={mi.port ?? ""} onChange={e => openMidi(e.target.value || null).catch(x => setErr(String(x)))} onFocus={refresh}>
        <option value="">None</option>
        {mi.port && !ports.includes(mi.port) && <option value={mi.port}>{mi.port} (not connected)</option>}
        {ports.map(p => <option key={p} value={p}>{p}</option>)}
      </select>
      <h4>This output</h4>
      {row("volume", "Volume")}
      {row("mute", "Mute")}
      <p className="mnote">{mi.last ? `Last message: ${mi.last}` : "Move a control on your device to see it here."}</p>
    </>
  );
}
