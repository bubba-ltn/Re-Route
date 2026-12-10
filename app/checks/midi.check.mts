import { applyMidi, controlKey } from "../src/midimap.ts";
const calls: string[] = [];
const act = { volume: (m: any, db: number) => calls.push(`vol ${m.uid} ${db.toFixed(1)}`), mute: (m: any, v: any) => calls.push(`mute ${m.uid} ${v}`) };
const maps: any[] = [
  { control: "cc:0:7", side: "sink", uid: "A", what: "volume" },
  { control: "pb:1", side: "sink", uid: "B", what: "volume" },
  { control: "note:0:16", side: "sink", uid: "A", what: "mute" },
  { control: "cc:0:20", side: "sink", uid: "B", what: "mute" },
];
applyMidi({ port: "p", kind: "cc", ch: 0, num: 7, value: 127 }, maps, act);   // full
applyMidi({ port: "p", kind: "cc", ch: 0, num: 7, value: 0 }, maps, act);     // silent
applyMidi({ port: "p", kind: "pb", ch: 1, num: 0, value: 64 }, maps, act);    // ~50 %
applyMidi({ port: "p", kind: "note", ch: 0, num: 16, value: 100 }, maps, act); // press -> toggle
applyMidi({ port: "p", kind: "note", ch: 0, num: 16, value: 0 }, maps, act);   // release -> nothing
applyMidi({ port: "p", kind: "cc", ch: 0, num: 20, value: 127 }, maps, act);  // switch on -> mute
applyMidi({ port: "p", kind: "cc", ch: 2, num: 7, value: 50 }, maps, act);    // other channel -> nothing
const want = ["vol A 0.0", "vol A -90.0", "vol B -6.0", "mute A toggle", "mute B true"];
const ok = JSON.stringify(calls) === JSON.stringify(want) && controlKey({ kind: "pb", ch: 3, num: 0 }) === "pb:3";
console.log(ok ? "midi: all checks passed" : "midi: FAILED " + JSON.stringify(calls));
process.exit(ok ? 0 : 1);
