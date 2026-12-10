import { Node, useStore } from "../store";
import { Meter } from "./Meter";

function Strip({ node, gain, mute, level, onGain, onMute }: {
  node: Node; gain: number; mute: boolean; level: number;
  onGain: (db: number) => void; onMute: (m: boolean) => void;
}) {
  return (
    <div className="strip">
      <Meter level={level} vertical />
      <input className="fader" type="range" min={-60} max={12} step={0.5} value={gain} onChange={e => onGain(+e.target.value)} />
      <div className="db">{gain.toFixed(1)} dB</div>
      <button className={mute ? "mute on" : "mute"} onClick={() => onMute(!mute)}>M</button>
      <div className="name">{node.name}</div>
    </div>
  );
}

export function Strips() {
  const s = useStore();
  return (
    <div className="strips">
      <div className="group"><h4>Sources</h4><div className="row">
        {s.sources.map(n => <Strip key={n.id} node={n} gain={s.srcGain[n.id] ?? 0} mute={!!s.srcMute[n.id]}
          level={s.srcMeter[n.id] ?? 0} onGain={db => s.setSrcGain(n.id, db)} onMute={m => s.setSrcMute(n.id, m)} />)}
      </div></div>
      <div className="group"><h4>Outputs</h4><div className="row">
        {s.sinks.map(n => <Strip key={n.id} node={n} gain={s.sinkGain[n.id] ?? 0} mute={!!s.sinkMute[n.id]}
          level={s.sinkMeter[n.id] ?? 0} onGain={db => s.setSinkGain(n.id, db)} onMute={m => s.setSinkMute(n.id, m)} />)}
      </div></div>
    </div>
  );
}
