// Saved layout: a file that won't load is never overwritten, and devices absent at startup are kept and picked up.
// Also the per-output monitors: migrating the old single-monitor layout, and adding/removing without touching anything else.
// Drives the real restore/autosave code against a fake backend. It imports app code, so bundle it first:
//   npx esbuild checks/layout.check.mts --bundle --platform=node --format=esm --outfile=node_modules/.cache/layout.mjs && node node_modules/.cache/layout.mjs
import { spawnSync } from "node:child_process";

const SCENARIOS = ["devices", "monitors", "stopped", "corrupt", "newer", "locked"];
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
// the current format: two outputs, each with its own monitors; "loop" stands for a monitor the engine refuses (feedback)
const current = {
  v: 3, defaultsAdded: true,
  channels: [{ uid: "c1", name: "Voice", gain: 0, mute: false, members: [] }],
  mixes: [
    { uid: "a", name: "A", devices: [{ id: "cable", name: "Cable" }], monitors: [{ id: "loop", name: "Looping" }], gain: 0, mute: false },
    { uid: "b", name: "B", devices: [], monitors: [], gain: 0, mute: false },
  ],
  cables: [{ ch: "c1", mix: "a", db: -6, mute: false }],
};
// an old layout where monitoring had been switched off: the devices were still remembered
const stopped = { ...saved, monitor: { target: null, device: { id: "spk", name: "Speakers" } } };
if (scenario === "monitors") renders.push({ id: "cable", name: "Cable" }, { id: "phones", name: "Headphones" }, { id: "loop", name: "Looping" });
const file = scenario === "devices" ? JSON.stringify(saved) : scenario === "monitors" ? JSON.stringify(current) : scenario === "stopped" ? JSON.stringify(stopped) : scenario === "newer" ? JSON.stringify({ ...saved, v: 9 }) : "{ \"v\": 3, \"chan";
const writes: any[] = [], calls: [string, any][] = [];
let ids = 0;
const backend: Record<string, (a: any) => unknown> = {
  load_layout: () => file,
  preserve_layout: () => { if (scenario === "locked") throw "access denied"; return "layout.json.1.bad"; },
  save_layout: a => { writes.push(JSON.parse(a.json)); return null; },
  list_catalog: () => ({ captures, renders }),
  list_apps: () => [], midi_ports: () => [],
  set_mix_devices: a => { if (a.deviceIds.includes("loop")) throw "feeds itself"; return null; },
  create_mix: () => ids++, create_channel: () => ids++, create_input: () => ids++,
};
(globalThis as any).window = { __TAURI_INTERNALS__: {
  invoke: async (cmd: string, args: any) => { calls.push([cmd, args]); return backend[cmd]?.(args) ?? null; },
  transformCallback: () => 0,
}, addEventListener: () => {} };
(globalThis as any).localStorage = { getItem: () => null };

const { restoreLayout, startAutosave } = await import("../src/persist.ts");
const { reviveMissingDevices, addMonitorDevice, removeMonitorDevice, changeMixDevices } = await import("../src/actions.ts");
const { handleApi, snapshot } = await import("../src/api.ts");
const { useStore } = await import("../src/store.ts");
let bad = 0;
const ok = (c: boolean, m: string) => { console.log(`${c ? "ok  " : "FAIL"} ${scenario}: ${m}`); if (!c) bad++; };
const settle = () => new Promise(r => setTimeout(r, 700));
const opened = (name?: string) => {
  const id = name === undefined ? undefined : useStore.getState().sinks.find(n => n.uid === name)!.id;
  return calls.filter(c => c[0] === "set_mix_devices" && (id === undefined || c[1].id === id)).at(-1)?.[1].deviceIds.join();
};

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
} else if (scenario === "monitors") {
  const last = () => writes.at(-1);
  const mix = (uid: string) => useStore.getState().sinks.find(n => n.uid === uid)!;
  const mons = (uid: string) => (mix(uid).monitors ?? []).map(d => d.id).join();
  const plays = (uid: string) => (mix(uid).devices ?? []).map(d => d.id).join();
  const spk = { id: "spk", name: "Speakers" }, phones = { id: "phones", name: "Headphones" };
  ok(Object.keys(useStore.getState().xp).length === 1 && mons("a") === "loop" && opened("a") === "cable", "a refused monitor stays saved and costs neither the cable nor the plays-to device");
  await removeMonitorDevice("a", { id: "loop", name: "Looping" });

  await addMonitorDevice("a", phones);
  await addMonitorDevice("a", spk);
  await addMonitorDevice("b", phones);
  ok(mons("a") === "phones,spk" && mons("b") === "phones", "each output keeps its own monitors, several each");
  ok(opened("a") === "cable,phones,spk" && opened("b") === "phones", "the engine gets plays-to and monitors together");
  await addMonitorDevice("a", spk);
  ok(mons("a") === "phones,spk", "adding the same one again changes nothing");
  await removeMonitorDevice("a", phones);
  ok(mons("a") === "spk" && mons("b") === "phones" && plays("a") === "cable", "removing one removes only that one");

  await changeMixDevices(mix("a").id, [spk]);
  ok(plays("a") === "spk" && mons("a") === "spk" && opened("a") === "spk", "changing plays-to keeps monitors (a shared device is opened once)");
  await removeMonitorDevice("a", spk);
  ok(plays("a") === "spk" && opened("a") === "spk", "removing a monitor keeps plays-to");

  const refused = await addMonitorDevice("b", { id: "loop", name: "Looping" }).then(() => false, () => true);
  ok(refused && mons("b") === "phones", "a monitor the engine refuses is not added");

  await addMonitorDevice("a", spk);
  await handleApi("setMonitorOutput", { output: null, from: "a" });
  ok(mons("a") === "" && mons("b") === "phones", "API: stop for one output only");
  await handleApi("setMonitorOutput", { output: "a" });
  ok(mons("a") === "spk" && mons("b") === "phones", "API: switching on restores its devices, others keep theirs");
  ok(snapshot().monitor.output === "a" && snapshot().monitor.device === "Speakers" && snapshot().outputs.filter(o => o.monitored).map(o => o.uid).join() === "a,b", "API: monitors are reported per output");
  await handleApi("setMonitorOutput", { output: null });
  ok(mons("a") === "" && mons("b") === "" && snapshot().monitor.output === null, "API: stop everywhere");
  await handleApi("setMonitorOutput", { output: "b" });
  ok(mons("b") === "phones", "stopping remembered the devices");
  await settle();
  const b = last().mixes.find((m: any) => m.uid === "b"), a = last().mixes.find((m: any) => m.uid === "a");
  ok(b.monitors.length === 1 && a.monitors.length === 0 && a.monitorMemory[0].id === "spk" && last().monitorRecent.uid === "b" && !("monitor" in last()), "saved per output");
} else if (scenario === "stopped") {
  const last = () => writes.at(-1);
  ok(useStore.getState().sinks.every(n => !n.monitors?.length), "nothing is monitored");
  ok(last().monitorRecent.devices[0].id === "spk", "the remembered device survives migration");
  await handleApi("setMonitorOutput", { output: "m1" });
  ok(useStore.getState().sinks[0].monitors?.[0].id === "spk", "and is used when monitoring is switched on");
} else if (scenario !== "devices") {
  ok(called("preserve_layout") && !called("backup_layout"), "the bad file is copied aside, and doesn't replace the backup");
  ok(error.includes("layout.json.1.bad"), "the error says where the copy is");
  ok(writes.length > 0, "then saving works again");
} else {
  ok(called("backup_layout") && !called("preserve_layout"), "a good layout is backed up");
  const last = () => writes.at(-1);
  const kept = () => last().mixes[0].monitors.map((d: any) => d.id).join();
  ok(kept() === "spk,phones" && last().monitorRecent.uid === "m1" && !("monitor" in last()), "the old single monitor becomes that output's monitors, nothing lost");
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
  useStore.getState().patchNode("sink", useStore.getState().sinks[0].id, { name: "Again", missing: ["spk", "phones"] });
  await settle();
  ok(kept() === "spk,phones", "monitors kept with no monitor device present");
}
process.exit(bad ? 1 : 0);
