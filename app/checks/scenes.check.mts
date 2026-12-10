// Scenes: save a mix, change it, recall it, and check levels, mutes and connections come back.
(globalThis as any).window = {};
(globalThis as any).localStorage = { getItem: () => null };
const { useStore } = await import("../src/store.ts");
const { saveScene, recallScene, updateScene, deleteScene, useScenes } = await import("../src/scenes.ts");
const st = () => useStore.getState();
let bad = 0;
const ok = (c: boolean, m: string) => { console.log(`${c ? "ok  " : "FAIL"} ${m}`); if (!c) bad++; };

useStore.setState({ sources: [], sinks: [], xp: {}, xpMute: {}, srcGain: {}, srcMute: {}, sinkGain: {}, sinkMute: {} });
st().addSource({ id: 1, uid: "chA", name: "Music", kind: "channel", members: [] } as any);
st().addSource({ id: 2, uid: "chB", name: "Game", kind: "channel", members: [] } as any);
st().addSink({ id: 10, uid: "mxA", name: "Stream", kind: "mix" } as any);
st().addSink({ id: 11, uid: "mxB", name: "Headphones", kind: "mix" } as any);

st().connect(1, 10, -3); st().connect(2, 10, -6); st().connect(1, 11, 0);
st().setSrcGain(1, -4); st().setSinkGain(10, -2); st().setSinkMute(11, true);
const a = saveScene("Streaming");
ok(useScenes.getState().active === a.id, "saved scene is active");

// change everything
st().disconnect(2, 10); st().connect(2, 11, -1); st().setXp(1, 10, -20);
st().setSrcMute(1, true); st().setSrcGain(1, -30); st().setSinkMute(11, false); st().setSinkGain(10, 0); st().toggleXpMute(1, 11);
ok(recallScene("streaming"), "recall by name (case-insensitive)");
ok(st().srcGain[1] === -4 && !st().srcMute[1], "channel level and mute restored");
ok(st().sinkGain[10] === -2 && st().sinkMute[11] === true, "output level and mute restored");
ok(st().xp["1:10"] === -3 && st().xp["2:10"] === -6, "send levels and removed connection restored");
ok(st().xp["2:11"] === undefined, "connection added after saving is removed");
ok(!st().xpMute["1:11"], "send mute restored");

// something the scene doesn't know about is left alone
st().addSource({ id: 3, uid: "chC", name: "New", kind: "channel", members: [] } as any);
st().connect(3, 10, -9); st().setSrcGain(3, -12);
recallScene(a.id);
ok(st().xp["3:10"] === -9 && st().srcGain[3] === -12, "channels created later are untouched");

// update and delete
st().setSrcGain(1, -8); updateScene(a.id); st().setSrcGain(1, 0); recallScene(a.id);
ok(st().srcGain[1] === -8, "update overwrites the scene");
deleteScene(a.id);
ok(!recallScene(a.id) && useScenes.getState().active === null, "deleted scene is gone");
console.log(bad ? `${bad} FAILED` : "all scene checks passed");
process.exit(bad ? 1 : 0);
