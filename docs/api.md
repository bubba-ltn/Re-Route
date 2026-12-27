# Re-Route control API

Like Wave Link's, Re-Route has a local API so hardware-panel software, Stream Deck plugins, scripts and other apps can read
the mixer and change it, with live updates. (Wave Link's own control path is its Stream Deck plugin; this is the same idea
as an open API.)

* **Transport:** WebSocket on `ws://127.0.0.1:1825`, JSON-RPC 2.0, one JSON object per text message.
* **Local only:** it listens on the loopback address and **rejects connections from web pages** (any request carrying an
  `Origin` header gets HTTP 403). Native programs and scripts connect fine.
* Re-Route must be running (it can sit in the tray). The app's window process answers requests, so a request made before
  the layout has loaded may time out; retry.

## State (pushed and readable)

`getState` returns, and the server pushes `{"method":"stateChanged","params": <state>}` after every change (and once on connect):

```json
{
  "version": 1,
  "outputs":  [{ "uid": "…", "name": "Personal Mix", "volume": 80, "mute": false, "devices": ["Headphones (…)"], "monitored": true, "monitors": ["Speakers (…)"] }],
  "channels": [{ "uid": "…", "name": "Game", "volume": 100, "mute": false }],
  "cables":   [{ "channel": "<uid>", "output": "<uid>", "volume": 100, "mute": false }],
  "monitor":  { "output": "<uid or null>", "device": "<name or null>" }
}
```
`devices` is what an output plays to; `monitors` is what it is monitored on. Every output can have its own monitors. The top-level
`monitor` describes only the most recently monitored output and is kept for older clients.

Volumes are percentages 0-100 (100 = full volume). Targets are chosen by `uid` (stable) or `name` (case-insensitive).

## Methods

| Method | Params | Effect |
|---|---|---|
| `getState` | none | the state above |
| `setOutputVolume` | `{uid\|name, volume}` | set an output's volume, 0-100 |
| `adjustOutputVolume` | `{uid\|name, delta}` | add `delta` percentage points (negative to lower), clamped to 0-100 |
| `setOutputMute` | `{uid\|name, mute: true\|false\|"toggle"}` | mute / unmute / toggle (default toggle) |
| `setChannelVolume`, `adjustChannelVolume`, `setChannelMute` | same, for a channel | |
| `setMonitorOutput` | `{output: uid\|name}`, `{output: null, from: uid\|name}` or `{output: null}` | start monitoring that output (others keep theirs), stop for `from` only, or stop everywhere. Monitor devices are chosen in the app; stopping remembers them. |
| `recallScene` | `{scene: name\|id}` | recall a saved scene: levels, mutes and connections. |
| `saveScene` | `{name}` | save the current mix as a new scene. |

Every successful call returns the new state. Errors come back as `{"error":{"code":-32000,"message":"…"}}`.

## Example (Node 22+)

```js
const ws = new WebSocket("ws://127.0.0.1:1825");
ws.onopen = () => ws.send(JSON.stringify({ jsonrpc: "2.0", id: 1, method: "setOutputVolume", params: { name: "Personal Mix", volume: 40 } }));
ws.onmessage = e => console.log(JSON.parse(e.data));
```

## Not included (yet)
Live level meters, creating/deleting outputs and channels, effects, and changing which devices an output plays to.

## Hardware panels that control Windows device volume (PCPanel and similar)
Re-Route links each output that plays into a VB-Audio virtual cable to that cable's **playback device** in Windows. Moving a panel
knob mapped to "Device volume" (or a mute button mapped to "Mute device") on e.g. `Personal Mix | Re-Route` moves that output's volume
and mute in Re-Route, and changing the output in Re-Route (app, Stream Deck, MIDI, API) moves the Windows volume, so both agree.
Only the playback side is linked: it doesn't scale the audio passing through the cable, so nothing is attenuated twice. (The
recording side, e.g. the microphone entry apps record from, does scale the audio and is left alone.)


The state returned by `getState` and every method also lists `scenes` (`{id, name, active}`), so a controller can show them as buttons.
