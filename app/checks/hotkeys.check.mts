(globalThis as any).window = {};
(globalThis as any).localStorage = { getItem: () => null };
const { accelFromEvent, runAction } = await import("../src/hotkeys.ts");
const { useStore } = await import("../src/store.ts");
const { saveScene } = await import("../src/scenes.ts");
let bad = 0;
const ok = (c: boolean, m: string) => { console.log(`${c ? "ok  " : "FAIL"} ${m}`); if (!c) bad++; };
const ev = (code: string, mods: any = {}) => ({ code, key: code, ctrlKey: false, altKey: false, shiftKey: false, metaKey: false, ...mods });

ok(accelFromEvent(ev("KeyM", { ctrlKey: true, altKey: true })) === "Ctrl+Alt+M", "Ctrl+Alt+M");
ok(accelFromEvent(ev("Digit1", { ctrlKey: true, shiftKey: true })) === "Ctrl+Shift+1", "Ctrl+Shift+1");
ok(accelFromEvent(ev("F9")) === "F9", "bare F-key allowed");
ok(accelFromEvent(ev("KeyM")) === null, "bare letter refused");
ok(accelFromEvent(ev("ControlLeft", { ctrlKey: true })) === null, "modifier alone ignored");

useStore.setState({ sources: [], sinks: [], xp: {}, xpMute: {}, srcGain: {}, srcMute: {}, sinkGain: {}, sinkMute: {} });
const st = () => useStore.getState();
st().addSource({ id: 1, uid: "chA", name: "Mic", kind: "channel", members: [] } as any);
st().addSink({ id: 10, uid: "mxA", name: "Stream", kind: "mix" } as any);
st().addSink({ id: 11, uid: "mxB", name: "Phones", kind: "mix" } as any);
runAction({ type: "muteChannel", uid: "chA" }); ok(!!st().srcMute[1], "mute channel");
runAction({ type: "muteChannel", uid: "chA" }); ok(!st().srcMute[1], "unmute channel");
runAction({ type: "muteOutput", uid: "mxA" }); ok(!!st().sinkMute[10] && !st().sinkMute[11], "mute one output");
runAction({ type: "muteAllOutputs" }); ok(!!st().sinkMute[10] && !!st().sinkMute[11], "mute-all mutes the rest");
runAction({ type: "muteAllOutputs" }); ok(!st().sinkMute[10] && !st().sinkMute[11], "mute-all again unmutes all");
const sc = saveScene("X"); st().setSrcGain(1, -20); runAction({ type: "scene", id: sc.id }); ok(st().srcGain[1] === 0 || st().srcGain[1] === undefined, "scene action recalls");
console.log(bad ? `${bad} FAILED` : "all hotkey checks passed"); process.exit(bad ? 1 : 0);
