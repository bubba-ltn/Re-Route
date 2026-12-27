// Saved layout: a file that won't load is never overwritten, and devices absent at startup are kept and picked up.
// Drives the real restore/autosave code against a fake backend. It imports app code, so bundle it first:
//   npx esbuild checks/layout.check.mts --bundle --platform=node --format=esm --outfile=node_modules/.cache/layout.mjs && node node_modules/.cache/layout.mjs
import { spawnSync } from "node:child_process";

const SCENARIOS = ["devices", "corrupt", "newer", "locked"];
const scenario = process.argv[2];
if (!scenario) {
  const failed = SCENARIOS.filter(s => spawnSync(process.execPath, [process.argv[1], s], { stdio: "inherit" }).status !== 0);
  console.log(failed.length ? `FAILED: ${failed.join(", ")}` : "all layout checks passed");
  process.exit(failed.length ? 1 : 0);
}

const captures = [{ id: "mic1", name: "Mic" }], renders = [{ id: "spk", name: "Speakers" }];
const saved = {
  v: 3, defaultsAdded: true, cables: [],
  channels: [{ uid: "c1", name: "Voice", gain: 0, mute: false, members: [
    { type: "input", kind: "mic", key: "usbmic", name: "USB mic" },
    { type: "input", kind: "system", key: "hdmi", name: "HDMI" },
  ] }],
  mixes: [{ uid: "m1", name: "Stream", devices: [], gain: 0, mute: false }],
  monitor: { target: "m1", devices: [{ id: "spk", name: "Speakers" }, { id: "phones", name: "Headphones" }] },
};
const file = scenario === "devices" ? JSON.stringify(saved) : scenario === "newer" ? JSON.stringify({ ...saved, v: 9 }) : "{ \"v\": 3, \"chan";
const writes: any[] = [], calls: [string, any][] = [];
let ids = 0;
const backend: Record<string, (a: any) => unknown> = {
  load_layout: () => file,
  preserve_layout: () => { if (scenario === "locked") throw "access denied"; return "layout.json.1.bad"; },
  save_layout: a => { writes.push(JSON.parse(a.json)); return null; },
  list_catalog: () => ({ captures, renders }),
  list_apps: () => [], midi_ports: () => [],
  create_mix: () => ids++, create_channel: () => ids++, create_input: () => ids++,
};
(globalThis as any).window = { __TAURI_INTERNALS__: {
  invoke: async (cmd: string, args: any) => { calls.push([cmd, args]); return backend[cmd]?.(args) ?? null; },
  transformCallback: () => 0,
}, addEventListener: () => {} };
(globalThis as any).localStorage = { getItem: () => null };

const { restoreLayout, startAutosave } = await import("../src/persist.ts");
const { reviveMissingDevices } = await import("../src/actions.ts");
const { useStore } = await import("../src/store.ts");
let bad = 0;
const ok = (c: boolean, m: string) => { console.log(`${c ? "ok  " : "FAIL"} ${scenario}: ${m}`); if (!c) bad++; };
const settle = () => new Promise(r => setTimeout(r, 700));
const opened = () => calls.filter(c => c[0] === "set_mix_devices").at(-1)?.[1].deviceIds.join();

await restoreLayout({ captures, renders });
const error = useStore.getState().error ?? "";
startAutosave();
useStore.getState().patchNode("sink", useStore.getState().sinks[0]?.id ?? 0, { name: "Renamed" });
useStore.getState().addSink({ id: 99, uid: "extra", name: "Extra", kind: "mix", devices: [] });
await settle();
const called = (cmd: string) => calls.some(c => c[0] === cmd);

if (scenario === "locked") {
  ok(writes.length === 0, "nothing is saved when the bad file can't be copied aside");
  ok(error.includes("nothing will be saved"), "and the error says so");
} else if (scenario !== "devices") {
  ok(called("preserve_layout") && !called("backup_layout"), "the bad file is copied aside, and doesn't replace the backup");
  ok(error.includes("layout.json.1.bad"), "the error says where the copy is");
  ok(writes.length > 0, "then saving works again");
} else {
  ok(called("backup_layout") && !called("preserve_layout"), "a good layout is backed up");
  const last = () => writes.at(-1);
  ok(last().monitor.target === "m1" && last().monitor.devices.length === 2, "monitor target and both devices survive a save");
  ok(opened() === "spk", "only the present monitor device is opened");
  const members = () => useStore.getState().sources[0].members as any[];
  ok(members().every(m => m.missing), "absent mic and system audio are flagged");
  captures.push({ id: "usbmic", name: "USB mic" });
  renders.push({ id: "hdmi", name: "HDMI" }, { id: "phones", name: "Headphones" });
  await reviveMissingDevices();
  ok(members().every(m => !m.missing && m.inputId !== undefined), "they are picked up when they appear");
  ok(opened() === "spk,phones", "the returning monitor device is attached");

  // nothing present at startup: the target must still be there
  renders.length = 0;
  useStore.getState().setMonitorState({ missing: ["spk", "phones"] });
  useStore.getState().patchNode("sink", useStore.getState().sinks[0].id, { name: "Again" });
  await settle();
  ok(last().monitor.target === "m1" && last().monitor.devices.length === 2, "target kept with no monitor device present");
}
process.exit(bad ? 1 : 0);
