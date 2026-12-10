# Re-Route for Stream Deck

A Stream Deck plugin that controls Re-Route through its local control API (`docs/api.md`).

**Actions** (Elgato Stream Deck 6.5+, Windows):
* **Volume** – a key or dial for one output or channel. The key shows its name, volume %, a live level meter and a MUTED state. Press = mute/unmute. On a Stream Deck + dial: turn = volume, push or touch = mute.
* **Volume Up / Volume Down** – step the volume by the number of percentage points you choose.
* **Monitor** – listen to one output on your monitor device (only one at a time).

## Install
Double-click `dist/com.reroute.streamDeckPlugin` (after `npm run pack`), then drag the actions from the **Re-Route** category onto keys. In each action's settings pick the output or channel; the lists fill in from the running Re-Route.

## Build
```
npm install
npm run pack        # bundles src/ into com.reroute.sdPlugin/bin and writes dist/com.reroute.streamDeckPlugin
node test/mock-sd.mjs "Personal Mix"   # with Re-Route running: a fake Stream Deck drives the plugin end to end
```
The plugin is Node.js (bundled by the Stream Deck app) and connects to `ws://127.0.0.1:1825`. It reconnects on its own
when Re-Route starts or restarts and shows "Re-Route off" on its keys while Re-Route isn't running.
