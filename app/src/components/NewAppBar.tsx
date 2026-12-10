import { useState } from "react";
import { addAppToChannel, ignoreApp, prettyApp, useAppWatch } from "../appwatch";
import { useStore } from "../store";

/** Offers to put an app that just started playing audio into a channel (shown only while one is waiting). */
export function NewAppBar() {
  const app = useAppWatch(s => s.pending[0]);
  const more = useAppWatch(s => s.pending.length - 1);
  const channels = useStore(s => s.sources);
  const [choice, setChoice] = useState<string>("");
  if (!app || channels.length === 0) return null;
  const target = channels.some(c => c.uid === choice) ? choice : channels[0].uid;
  return (
    <div className="newapp">
      <span>🔊 <b>{prettyApp(app.exe)}</b> is playing audio{more > 0 ? ` (+${more} more)` : ""} and isn't in a channel. Add it to</span>
      <select value={target} onChange={e => setChoice(e.target.value)}>{channels.map(c => <option key={c.uid} value={c.uid}>{c.name}</option>)}</select>
      <button className="primary" onClick={() => addAppToChannel(app, target).catch(e => useStore.setState({ error: String(e) }))}>Add</button>
      <button title="Don't ask about this app again" onClick={() => ignoreApp(app.exe)}>Ignore</button>
    </div>
  );
}
