import { key, useStore } from "../store";
import { Meter } from "./Meter";

export function Matrix() {
  const { sources, sinks, xp, toggle, setXp, srcMeter, sinkMeter } = useStore();
  return (
    <table className="matrix">
      <thead>
        <tr>
          <th />
          {sinks.map(k => (
            <th key={k.id} className={`col ${k.kind}`}>
              <div>{k.name}</div>
              <Meter level={sinkMeter[k.id] ?? 0} />
            </th>
          ))}
        </tr>
      </thead>
      <tbody>
        {sources.map(s => (
          <tr key={s.id}>
            <th className="row">
              <span>{s.name}</span>
              <Meter level={srcMeter[s.id] ?? 0} />
            </th>
            {sinks.map(k => {
              const db = xp[key(s.id, k.id)];
              const on = db !== undefined;
              return (
                <td key={k.id}>
                  <button className={on ? "cell on" : "cell"} onClick={() => toggle(s.id, k.id)}
                    onWheel={e => on && setXp(s.id, k.id, Math.max(-60, Math.min(12, db - Math.sign(e.deltaY) * 1)))}
                    title="Click to connect. Scroll to change gain.">
                    {on ? `${db > 0 ? "+" : ""}${Math.round(db)}` : ""}
                  </button>
                </td>
              );
            })}
          </tr>
        ))}
      </tbody>
    </table>
  );
}
