import { dbToPct, pctToDb } from "../levels";
import { Node, useStore } from "../store";
import { Meter } from "./Meter";
import { FxPanel } from "./FxPanel";

function Strip({ node, side, gain, mute, level, onGain, onMute }: {
  node: Node; side: "source" | "sink"; gain: number; mute: boolean; level: number;
  onGain: (db: number) => void; onMute: (m: boolean) => void;
}) {
  return (
    <div className="strip">
      <Meter level={level} vertical />
      <input className="fader" type="range" min={0} max={100} step={1} value={dbToPct(gain)} onChange={e => onGain(pctToDb(+e.target.value))} />
      <div className="db">{dbToPct(gain)}%</div>
      <button className={mute ? "mute on" : "mute"} onClick={() => onMute(!mute)}>M</button>
      <div className="name" title={node.name}>{node.name}</div>
      <FxPanel side={side} index={node.id} />
    </div>
  );
}

export function Strips() {
  const s = useStore();
  return (
    <div className="strips">
      <div className="group"><h4>Sources</h4><div className="row">
        {s.sources.map(n => <Strip key={n.id} side="source" node={n} gain={s.srcGain[n.id] ?? 0} mute={!!s.srcMute[n.id]}
          level={s.srcMeter[n.id] ?? 0} onGain={db => s.setSrcGain(n.id, db)} onMute={m => s.setSrcMute(n.id, m)} />)}
      </div></div>
      <div className="group"><h4>Outputs</h4><div className="row">
        {s.sinks.map(n => <Strip key={n.id} side="sink" node={n} gain={s.sinkGain[n.id] ?? 0} mute={!!s.sinkMute[n.id]}
          level={s.sinkMeter[n.id] ?? 0} onGain={db => s.setSinkGain(n.id, db)} onMute={m => s.setSinkMute(n.id, m)} />)}
      </div></div>
    </div>
  );
}
