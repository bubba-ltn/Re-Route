// End-to-end check without Stream Deck hardware: a fake Stream Deck app drives the built plugin, which talks to a running Re-Route.
// Usage: start Re-Route, then `node test/mock-sd.mjs "<output name>"`.
import { WebSocketServer, WebSocket } from "ws";
import { spawn } from "node:child_process";
const name = process.argv[2] || "Personal Mix";
const sleep = ms => new Promise(r => setTimeout(r, ms));

// -- talk to Re-Route directly, to read and set up state
const rr = new WebSocket("ws://127.0.0.1:1825"); const rrMsgs = [];
rr.on("message", d => rrMsgs.push(JSON.parse(d.toString())));
await new Promise(r => rr.on("open", r));
let nid = 100;
const call = async (method, params) => { const id = nid++; rr.send(JSON.stringify({ jsonrpc: "2.0", id, method, params })); for (let i = 0; i < 60; i++) { const m = rrMsgs.find(x => x.id === id); if (m) return m.result ?? m.error; await sleep(50); } };
const out = async () => (await call("getState")).outputs.find(o => o.name === name);
const target = await out();
if (!target) throw new Error(`Re-Route has no output called "${name}"`);
await call("setOutputVolume", { uid: target.uid, volume: 50 });
await call("setOutputMute", { uid: target.uid, mute: false });

// -- fake Stream Deck
const wss = new WebSocketServer({ port: 0, host: "127.0.0.1" });
await new Promise(r => wss.on("listening", r));
const port = wss.address().port;
const got = [];
let sd;
wss.on("connection", ws => { sd = ws; ws.on("message", d => got.push(JSON.parse(d.toString()))); });
const info = { application: { font: "Segoe UI", language: "en", platform: "windows", platformVersion: "10.0", version: "6.5.0" }, plugin: { uuid: "com.reroute.streamdeck", version: "0.1.0.0" }, devicePixelRatio: 1, colors: {}, devices: [{ id: "DEV", name: "Mock", size: { columns: 5, rows: 3 }, type: 0 }] };
const plugin = spawn(process.execPath, ["bin/plugin.js", "-port", String(port), "-pluginUUID", "UUID1", "-registerEvent", "registerPlugin", "-info", JSON.stringify(info)], { cwd: "com.reroute.sdPlugin", stdio: ["ignore", "inherit", "inherit"] });
for (let i = 0; i < 60 && !sd; i++) await sleep(100);
if (!sd) throw new Error("plugin never connected");
const send = o => sd.send(JSON.stringify(o));
const settings = { kind: "output", ref: target.uid, step: 5 };
const base = { device: "DEV", payload: { coordinates: { column: 0, row: 0 }, isInMultiAction: false, settings, state: 0 } };
send({ event: "deviceDidConnect", device: "DEV", deviceInfo: info.devices[0] });
send({ event: "willAppear", action: "com.reroute.streamdeck.volume", context: "KEY1", ...base, payload: { ...base.payload, controller: "Keypad" } });
send({ event: "willAppear", action: "com.reroute.streamdeck.volume", context: "DIAL1", ...base, payload: { ...base.payload, controller: "Encoder" } });
send({ event: "willAppear", action: "com.reroute.streamdeck.volume-up", context: "UP1", ...base, payload: { ...base.payload, controller: "Keypad" } });
send({ event: "willAppear", action: "com.reroute.streamdeck.monitor", context: "MON1", ...base, payload: { ...base.payload, controller: "Keypad" } });
await sleep(2500);

const svgOf = ctx => { const m = [...got].reverse().find(g => g.event === "setImage" && g.context === ctx); return m ? Buffer.from(m.payload.image.split(",")[1], "base64").toString() : null; };
const results = {};
const key = svgOf("KEY1");
results["register sent"] = got.some(g => g.event === "registerPlugin");
const onlyName = svg => !!svg && (svg.match(/<text/g) || []).length === name.split(" ").length && !svg.includes("%") && !svg.includes("<rect x=\"124\"");
results["key image shows just the name"] = !!key && key.includes(name.split(" ")[0]) && onlyName(key);
const stripOf = () => { const m = [...got].reverse().find(g => g.event === "setFeedback" && g.context === "DIAL1" && g.payload.canvas); return m ? Buffer.from(m.payload.canvas.split(",")[1], "base64").toString() : ""; };
results["dial strip shows the name on the normal (dark) background"] = stripOf().includes(name.split(" ")[0]) && stripOf().includes('fill="#1b1d23"') && !stripOf().includes("#b91c1c");
results["dial strip shows 50% above the name"] = (() => { const v = stripOf(); const i = v.indexOf(">50%<"), j = v.indexOf(name.split(" ")[0]); return i > 0 && j > i; })();
results["volume-up key shows just the name"] = onlyName(svgOf("UP1"));

send({ event: "keyDown", action: "com.reroute.streamdeck.volume", context: "KEY1", ...base, payload: { ...base.payload, controller: "Keypad" } });
await sleep(800);
results["key press mutes the output"] = (await out()).mute === true;
results["dial strip turns red when muted, meter grey"] = stripOf().includes('fill="#b91c1c"') && stripOf().includes('fill="#9ca3af"');
send({ event: "keyDown", action: "com.reroute.streamdeck.volume", context: "KEY1", ...base, payload: { ...base.payload, controller: "Keypad" } });
await sleep(800);
results["dial strip goes back to normal when unmuted"] = stripOf().includes('fill="#1b1d23"') && !stripOf().includes("#b91c1c");
send({ event: "dialRotate", action: "com.reroute.streamdeck.volume", context: "DIAL1", ...base, payload: { ...base.payload, controller: "Encoder", pressed: false, ticks: 2 } });
await sleep(800);
results["dial +2 clicks raises 50 -> 60"] = (await out()).volume === 60;
send({ event: "keyDown", action: "com.reroute.streamdeck.volume-up", context: "UP1", ...base, payload: { ...base.payload, controller: "Keypad" } });
await sleep(800);
results["volume-up key raises 60 -> 65"] = (await out()).volume === 65;
send({ event: "keyDown", action: "com.reroute.streamdeck.monitor", context: "MON1", ...base, payload: { ...base.payload, controller: "Keypad" } });
await sleep(800);
const mon = got.filter(g => g.event === "showAlert" && g.context === "MON1").length;
const after = (await call("getState")).monitor;
if (after.device) { results["monitor key turns monitoring on for the output"] = after.output === target.uid; await call("setMonitorOutput", { output: null }); }
else results["monitor key with no monitor device gives an alert (not a crash)"] = mon >= 1;

await call("setOutputVolume", { uid: target.uid, volume: 100 }); await call("setOutputMute", { uid: target.uid, mute: false });
plugin.kill(); wss.close(); rr.close();
console.log(JSON.stringify(results, null, 1));
process.exit(Object.values(results).every(Boolean) ? 0 : 1);
