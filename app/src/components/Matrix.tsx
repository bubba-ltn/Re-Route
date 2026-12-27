import { useState } from "react";
import { inTauri } from "../engine";
import { key, Node, useStore } from "../store";
import { CreateChannel, CreateMix, MembersDialog, Modal, OutputDialog } from "./AddDialogs";
import { FxPanel } from "./FxPanel";
import { dbToPct, pctToDb } from "../levels";
import { RecButton } from "./RecBar";
import { Soundboard } from "./Soundboard";

const hue = (s: string) => [...s].reduce((h, c) => (h * 31 + c.charCodeAt(0)) % 360, 7);
const isVirtual = (n: string) => /virtual|cable|vb-audio|voicemeeter|elgato/i.test(n);

/** One-line summary of what's in a channel. */
function summary(n: Node, all: Node[]): string {
  const m = n.members ?? [];
  if (m.length === 0) return "Add apps…";
  const name = (x: (typeof m)[number]) => (x.type === "input" ? x.name : all.find(c => c.uid === x.uid)?.name ?? "?");
  return m.length <= 2 ? m.map(name).join(" + ") : `${name(m[0])} + ${m.length - 1} more`;
}

function Avatar({ node }: { node: Node }) {
  const glyph = node.kind === "mix" ? (!node.devices?.length || node.devices.every(d => isVirtual(d.name)) ? "📡" : "🎧") : node.name[0]?.toUpperCase();
  return <div className="avatar" style={{ background: node.kind === "channel" ? `hsl(${hue(node.name)} 50% 40%)` : "#3a3f4d" }}>{glyph}</div>;
}

/** Live level (linear peak) as a 0-100 % bar position over a -60..0 dB scale, and whether it is clipping (above -1 dBFS). */
const lvPct = (v: number) => (v <= 0 ? 0 : Math.max(0, Math.min(100, ((20 * Math.log10(v) + 60) / 60) * 100)));
const clips = (v: number) => v >= 0.891;

/** A 0-100 % volume slider with its value written next to it. `db` in, dB out (the store keeps dB).
 *  `level` draws the live meter behind the bar as a darker shade of the bar's colour (red when clipping). */
function PctSlider({ db, onDb, level, tone }: { db: number; onDb: (db: number) => void; level?: number; tone?: "src" | "out" | "send" }) {
  const p = dbToPct(db);
  return (
    <div className="sl">
      <div className="vbar">
        {level !== undefined && <div className={`lv ${tone ?? ""}${clips(level) ? " clip" : ""}`} style={{ width: `${lvPct(level)}%` }} />}
        <input type="range" min={0} max={100} step={1} value={p} style={{ ["--p" as string]: `${p}%` }} onChange={e => onDb(pctToDb(+e.target.value))} title={`${p}%`} />
      </div>
      <span>{p}</span>
    </div>
  );
}

export function Matrix() {
  const s = useStore();
  const [dialog, setDialog] = useState<null | { t: "channel" } | { t: "mix" } | { t: "members"; id: number } | { t: "device"; id: number }>(null);
  const [fxOpen, setFxOpen] = useState<string | null>(null);
  const cols = s.sinks.length;
  // An output is "live" when an unmuted channel is sending to it through an unmuted send.
  const sinkLive = (k: number) => !s.sinkMute[k] && s.sources.some(src => !s.srcMute[src.id] && s.xp[key(src.id, k)] !== undefined && !s.xpMute[key(src.id, k)]);

  return (
    <div className="wl">
      {s.sources.length === 0 && s.sinks.length === 0 && (
        <p className="wl-hint">Create a <b>channel</b> and put apps, inputs or other channels in it, then create an <b>output</b>, and click where they cross to connect them.</p>
      )}
      <div className="wl-grid" style={{ gridTemplateColumns: `360px ${"250px ".repeat(cols)}64px` }}>
        <div />
        {s.sinks.map(k => {
          const lost = !!k.devices?.some(d => k.missing?.includes(d.id)); // a "plays to" device (monitors are shown elsewhere)
          return (
          <div key={k.id} className={`colhead${s.sinkMute[k.id] ? " muted" : ""}${sinkLive(k.id) ? " live" : ""}`}>
            <Avatar node={k} />
            <div className="ct">
              <div className="nm" title={k.name}>{!!k.monitors?.length && <span role="img" aria-label="Monitored" title={`Monitored on ${k.monitors.map(d => d.name).join(", ")}`}>🎧 </span>}{k.name}</div>
              <button className={k.devices?.length ? (lost ? "chip bad" : "chip") : "chip dim"} title={k.devices?.map(d => d.name).join("\n") || "Choose output devices"} onClick={() => setDialog({ t: "device", id: k.id })}>
                {k.devices?.length ? `${k.devices[0].name}${k.devices.length > 1 ? ` +${k.devices.length - 1} more` : ""}${lost ? " (not found)" : ""}` : "Virtual only · choose device"}
              </button>
              <PctSlider db={s.sinkGain[k.id] ?? 0} onDb={d => s.setSinkGain(k.id, d)} level={s.sinkMeter[k.id] ?? 0} tone="out" />
            </div>
            <button className={s.sinkMute[k.id] ? "spk off" : "spk"} title={s.sinkMute[k.id] ? "Unmute output" : "Mute output"} onClick={() => s.setSinkMute(k.id, !s.sinkMute[k.id])}>M</button>
            <RecButton side="sink" node={k} />
            <button className="icon" title="Effects" onClick={() => setFxOpen(`sink:${k.id}`)}>〰</button>
            <button className="icon x" title="Remove output" onClick={() => s.removeSink(k.id)}>×</button>
          </div>
          );
        })}
        <button className="addcol" title="Create virtual output" aria-label="Create virtual output" onClick={() => setDialog({ t: "mix" })} />

        {s.sources.map(src => (
          <Row key={src.id} src={src} fxOpen={fxOpen} setFxOpen={setFxOpen} openMembers={() => setDialog({ t: "members", id: src.id })} />
        ))}
        <button className="addrow" title="Create virtual channel" aria-label="Create virtual channel" onClick={() => setDialog({ t: "channel" })} />
      </div>
      <h2 className="wl-sec">Soundboard</h2>
      <Soundboard />
      {fxOpen && (() => {
        const [side, id] = fxOpen.split(":");
        const node = (side === "sink" ? s.sinks : s.sources).find(n => n.id === +id);
        return node ? <Modal title={`Effects · ${node.name}`} onClose={() => setFxOpen(null)}><FxPanel side={side as "source" | "sink"} index={node.id} stepped /></Modal> : null;
      })()}
      {dialog?.t === "channel" && <CreateChannel onClose={() => setDialog(null)} onCreated={id => setDialog({ t: "members", id })} />}
      {dialog?.t === "members" && <MembersDialog id={dialog.id} onClose={() => setDialog(null)} />}
      {dialog?.t === "mix" && <CreateMix onClose={() => setDialog(null)} />}
      {dialog?.t === "device" && <OutputDialog id={dialog.id} onClose={() => setDialog(null)} />}
      {!inTauri && <div className="wl-demo">Demo data (no engine)</div>}
    </div>
  );
}

function Row({ src, fxOpen, setFxOpen, openMembers }: { src: Node; fxOpen: string | null; setFxOpen: (k: string | null) => void; openMembers: () => void }) {
  const s = useStore();
  const muted = !!s.srcMute[src.id];
  const live = !muted && s.sinks.some(k => s.xp[key(src.id, k.id)] !== undefined && !s.xpMute[key(src.id, k.id)]);
  return (
    <>
      <div className={`rowhead${muted ? " muted" : ""}${live ? " live" : ""}`}>
        <Avatar node={src} />
        <div className="ct">
          <div className="nm" title={src.name}>{src.name}</div>
          <button className={(src.members ?? []).length ? "chip" : "chip dim"} title="Add or remove apps, inputs and channels" onClick={openMembers}>{summary(src, s.sources)}</button>
        </div>
        <button className={muted ? "spk off" : "spk"} title={muted ? "Unmute" : "Mute"} onClick={() => s.setSrcMute(src.id, !muted)}>M</button>
        <PctSlider db={s.srcGain[src.id] ?? 0} onDb={d => s.setSrcGain(src.id, d)} level={muted ? 0 : s.srcMeter[src.id] ?? 0} tone="src" />
        <RecButton side="source" node={src} />
        <button className="icon" title="Effects" onClick={() => setFxOpen(`source:${src.id}`)}>〰</button>
        <button className="icon x" title="Remove channel" onClick={() => s.removeSource(src.id)}>×</button>
      </div>
      {s.sinks.map(k => {
        const kk = key(src.id, k.id);
        const db = s.xp[kk];
        const on = db !== undefined;
        const m = !!s.xpMute[kk];
        const dead = m || muted || !!s.sinkMute[k.id]; // this send is silent: its own mute, or its source or output is muted
        if (!on) return <button key={k.id} className="cell empty" title="Click to connect" onClick={() => s.connect(src.id, k.id)} />;
        return (
          <div key={k.id} className={`cell on${dead ? " muted" : " lit"}${m ? " own" : ""}`}>
            <button className="spk" title={m ? "Unmute" : "Mute"} onClick={() => s.toggleXpMute(src.id, k.id)}>M</button>
            <PctSlider db={db} onDb={d => s.setXp(src.id, k.id, d)} tone="send" />
            <button className="icon x" title="Disconnect" onClick={() => s.disconnect(src.id, k.id)}>×</button>
          </div>
        );
      })}
      <div />
    </>
  );
}
