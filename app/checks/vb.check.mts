import { findVbCables, planVbCables } from "../src/cables.ts";
// Device names exactly as Windows reported them on this PC.
const L = ["A", "B", "C", "D"];
const renders = [{ id: "m", name: "Speakers (High Definition Audio Device)" }, ...L.flatMap(x => [{ id: `i${x}`, name: `CABLE-${x} Input (VB-Audio Virtual Cable ${x})` }, { id: `i16${x}`, name: `CABLE-${x} In 16ch (VB-Audio Virtual Cable ${x})` }])];
const captures = [{ id: "mic", name: "Microphone (X)" }, ...L.map(x => ({ id: `o${x}`, name: `CABLE-${x} Output (VB-Audio Virtual Cable ${x})` }))];
const v = findVbCables({ renders, captures });
const p = planVbCables(v);
const renamed = findVbCables({ renders: [{ id: "x", name: "Chat Mix | Re-Route (VB-Audio Virtual Cable D)" }, { id: "y", name: "CABLE-D In 16ch (VB-Audio Virtual Cable D)" }], captures: [{ id: "z", name: "Chat Mix | Re-Route (VB-Audio Virtual Cable D)" }] });
const base = findVbCables({ renders: [{ id: "bi", name: "CABLE Input (VB-Audio Virtual Cable)" }], captures: [{ id: "bo", name: "CABLE Output (VB-Audio Virtual Cable)" }] });
const ok = [
  v.length === 4, v.map(c => c.letter).join("") === "ABCD", v[0].input.id === "iA" && v[0].output.id === "oA",   // 16ch ignored
  p.mixes.map(c => c.name).join() === "Headphone Mix,System,HDMI Mix,Chat Mix", p.mixes[0].cable.input.id === "iA",
  base.length === 1 && base[0].letter === "" && planVbCables(base).mixes[0].name === "Personal Mix",
  findVbCables({ renders: [renders[0]], captures: [captures[0]] }).length === 0,
  renamed.length === 1 && renamed[0].letter === "D" && renamed[0].input.id === "x" && renamed[0].output.id === "z",
];
console.log(ok.every(Boolean) ? "vb: all checks passed" : "vb: FAILED " + JSON.stringify(ok));
process.exit(ok.every(Boolean) ? 0 : 1);
