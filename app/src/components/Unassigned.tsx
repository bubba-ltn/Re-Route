import { useState } from "react";
import { addAppToChannel, ignoreApp, prettyApp, useAppWatch } from "../appwatch";
import { useStore } from "../store";

/** Every app that is playing audio right now but isn't in a channel. Pick a channel for it, or ignore it. */
export function Unassigned() {
  const pending = useAppWatch(s => s.pending);
  const ignored = useAppWatch(s => s.ignored);
  const mode = useAppWatch(s => s.policy.mode);
  const set = useAppWatch(s => s.set);
  const channels = useStore(s => s.sources);
  const [choice, setChoice] = useState<Record<string, string>>({});
  const pick = (exe: string) => (channels.some(c => c.uid === choice[exe]) ? choice[exe] : channels[0]?.uid ?? "");
  return (
    <div className="un">
      <h2 className="wl-sec" style={{ marginTop: 0 }}>Unassigned</h2>
      <p className="mnote" style={{ margin: "10px 0 18px" }}>Apps that are playing audio right now but aren't in any channel.</p>
      {mode === "off" && <p className="mnote">Tracking is off. Turn it on under Settings → New apps.</p>}
      {mode !== "off" && pending.length === 0 && <p className="mnote">Nothing here. Every app that is playing sound is already in a channel.</p>}
      {channels.length === 0 && pending.length > 0 && <p className="mnote">Create a channel on the Matrix page first, then come back to put these in it.</p>}
      {pending.map(app => (
        <div key={app.exe} className="unrow">
          <div className="uninfo"><div className="nm">{prettyApp(app.exe)}</div><div className="sub">{app.exe}</div></div>
          <select value={pick(app.exe)} onChange={e => setChoice({ ...choice, [app.exe]: e.target.value })} disabled={channels.length === 0}>
            {channels.map(c => <option key={c.uid} value={c.uid}>{c.name}</option>)}
          </select>
          <button className="mbtn primary" disabled={channels.length === 0} onClick={() => addAppToChannel(app, pick(app.exe)).catch(e => useStore.setState({ error: String(e) }))}>Add to channel</button>
          <button className="mbtn" title="Don't list this app again" onClick={() => ignoreApp(app.exe)}>Ignore</button>
        </div>
      ))}
      {ignored.length > 0 && (
        <>
          <h3 className="unh">Ignored</h3>
          {ignored.map(exe => (
            <div key={exe} className="unrow dim">
              <div className="uninfo"><div className="nm">{prettyApp(exe)}</div></div>
              <button className="mbtn" onClick={() => set({ ignored: ignored.filter(x => x !== exe) })}>Stop ignoring</button>
            </div>
          ))}
        </>
      )}
    </div>
  );
}
