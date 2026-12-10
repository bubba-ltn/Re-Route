import { useState } from "react";
import { inTauri } from "../engine";
import { key, Node, useStore } from "../store";
import { AddChannel, AddMix } from "./AddDialogs";
import { FxPanel } from "./FxPanel";

const hue = (s: string) => [...s].reduce((h, c) => (h * 31 + c.charCodeAt(0)) % 360, 7);
const isVirtual = (n: string) => /virtual|cable|vb-audio|voicemeeter|elgato/i.test(n);

function Avatar({ node }: { node: Node }) {
  const glyph = node.kind === "mic" ? "🎙" : node.kind === "system" ? "🖥" : node.kind === "mix" ? (isVirtual(node.sub ?? node.name) ? "📡" : "🎧") : node.name[0]?.toUpperCase();
  return <div className="avatar" style={{ background: node.kind === "app" ? `hsl(${hue(node.name)} 55% 42%)` : "#3a3f4d" }}>{glyph}</div>;
}

function Level({ v }: { v: number }) {
  const db = v <= 0 ? -60 : Math.max(-60, 20 * Math.log10(v));
  return <div className="lvl"><div style={{ width: `${((db + 60) / 60) * 100}%`, background: db > -3 ? "#ef4444" : db > -12 ? "#eab308" : "#22c55e" }} /></div>;
}

export function Matrix() {
  const s = useStore();
  const [dialog, setDialog] = useState<null | "channel" | "mix">(null);
  const [fxOpen, setFxOpen] = useState<string | null>(null);
  const cols = s.sinks.length;

  return (
    <div className="wl">
      {s.sources.length === 0 && s.sinks.length === 0 && (
        <p className="wl-hint">Create a <b>channel</b> (an input: an app, a microphone or system audio), then an <b>output</b> (a mix that plays to a device), and click where they cross to connect them.</p>
      )}
      <div className="wl-grid" style={{ gridTemplateColumns: `330px repeat(${cols}, 250px) 64px` }}>
        <div />
        {s.sinks.map(k => (
          <div key={k.id} className="colhead">
            <Avatar node={k} />
            <div className="ct">
              <div className="nm" title={k.name}>{k.name}</div>
              <div className="sub" title={k.sub}>{k.sub}</div>
            </div>
            <button className="icon" title="Effects" onClick={() => setFxOpen(fxOpen === `sink:${k.id}` ? null : `sink:${k.id}`)}>〰</button>
            <button className="icon x" title="Remove output" onClick={() => s.removeSink(k.id)}>×</button>
            <Level v={s.sinkMeter[k.id] ?? 0} />
            {fxOpen === `sink:${k.id}` && <div className="pop"><FxPanel side="sink" index={k.id} /></div>}
          </div>
        ))}
        <button className="addcol" title="Create output" onClick={() => setDialog("mix")}>+</button>

        {s.sources.map(src => (
          <Row key={src.id} src={src} fxOpen={fxOpen} setFxOpen={setFxOpen} />
        ))}
        <button className="addrow" onClick={() => setDialog("channel")}>＋ Create channel</button>
      </div>
      {dialog === "channel" && <AddChannel onClose={() => setDialog(null)} />}
      {dialog === "mix" && <AddMix onClose={() => setDialog(null)} />}
      {!inTauri && <div className="wl-demo">Demo data (no engine)</div>}
    </div>
  );
}

function Row({ src, fxOpen, setFxOpen }: { src: Node; fxOpen: string | null; setFxOpen: (k: string | null) => void }) {
  const s = useStore();
  const muted = !!s.srcMute[src.id];
  return (
    <>
      <div className="rowhead">
        <Avatar node={src} />
        <span className="nm" title={src.name}>{src.name}</span>
        <button className={muted ? "spk off" : "spk"} title={muted ? "Unmute" : "Mute"} onClick={() => s.setSrcMute(src.id, !muted)}>{muted ? "🔇" : "🔊"}</button>
        <input type="range" min={-60} max={12} step={0.5} value={s.srcGain[src.id] ?? 0} onChange={e => s.setSrcGain(src.id, +e.target.value)} title={`${(s.srcGain[src.id] ?? 0).toFixed(1)} dB`} />
        <button className="icon" title="Effects" onClick={() => setFxOpen(fxOpen === `source:${src.id}` ? null : `source:${src.id}`)}>〰</button>
        <button className="icon x" title="Remove channel" onClick={() => s.removeSource(src.id)}>×</button>
        <Level v={s.srcMeter[src.id] ?? 0} />
        {fxOpen === `source:${src.id}` && <div className="pop"><FxPanel side="source" index={src.id} /></div>}
      </div>
      {s.sinks.map(k => {
        const kk = key(src.id, k.id);
        const db = s.xp[kk];
        const on = db !== undefined;
        const m = !!s.xpMute[kk];
        if (!on) return <button key={k.id} className="cell empty" title="Click to connect" onClick={() => s.connect(src.id, k.id)} />;
        return (
          <div key={k.id} className={`cell on${m ? " muted" : ""}${s.pending[kk] ? " waiting" : ""}`} title={s.pending[kk] ? "Waiting for the app to start playing" : undefined}>
            <button className="spk" title={m ? "Unmute" : "Mute"} onClick={() => s.toggleXpMute(src.id, k.id)}>{m ? "🔇" : "🔊"}</button>
            <input type="range" min={-60} max={12} step={0.5} value={db} onChange={e => s.setXp(src.id, k.id, +e.target.value)} title={`${db.toFixed(1)} dB`} />
            <button className="icon x" title="Disconnect" onClick={() => s.disconnect(src.id, k.id)}>×</button>
          </div>
        );
      })}
      <div />
    </>
  );
}
