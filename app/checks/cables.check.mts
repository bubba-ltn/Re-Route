// Quick check of findCables against the device names the driver produces in Windows (from the VM test).
import { findCables } from "../src/cables.ts";
const A = "(Re-Route Virtual Audio)";
const captures = ["Microphone (High Definition Audio Device)", ...["System","Browser","Stream","Music","Game","AUX"].map(n => `${n} Out ${A}`), `Stream Mic ${A}`, `Aux Mic ${A}`].map((name, i) => ({ id: `c${i}`, name }));
const renders = ["Speakers (High Definition Audio Device)", ...["System","Browser","Stream","Music","Game","AUX"].map(n => `${n} ${A}`), `Stream Mic In ${A}`, `Aux Mic In ${A}`].map((name, i) => ({ id: `r${i}`, name }));
const m = findCables({ captures, renders })!;
const ok = [
  Object.keys(m.channels).length === 6,
  m.channels["Game"].name === `Game Out ${A}`,
  m.channels["System"].name === `System Out ${A}`,            // "System Out", not another cable
  m.mixes.length === 2 && m.mixes[0].device.name === `Stream Mic In ${A}` && m.mixes[1].device.name === `Aux Mic In ${A}`,
  findCables({ captures: [captures[0]], renders: [renders[0]] }) === null,   // driver absent
  findCables({ captures: [{ id: "x", name: `Game Out 2- ${A}` }], renders: [] }) === null, // numbered duplicates: not matched, safe
];
console.log(ok.every(Boolean) ? "cables: all checks passed" : "cables: FAILED " + JSON.stringify(ok));
process.exit(ok.every(Boolean) ? 0 : 1);
