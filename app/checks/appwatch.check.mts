(globalThis as any).window = {};
(globalThis as any).localStorage = { getItem: () => null };
const { pendingApps } = await import("../src/appwatch.ts");
let bad = 0;
const ok = (c: boolean, m: string) => { console.log(`${c ? "ok  " : "FAIL"} ${m}`); if (!c) bad++; };
const ch = (members: any[]) => ({ id: 1, uid: "c", name: "Music", kind: "channel", members }) as any;
const app = (exe: string, active = true, pid = 1) => ({ exe, pid, active });

ok(pendingApps([app("discord")], [ch([])], []).length === 1, "an unassigned playing app is pending");
ok(pendingApps([app("discord", false)], [ch([])], []).length === 0, "an app that isn't playing is not");
ok(pendingApps([app("Spotify")], [ch([{ type: "input", kind: "app", key: "spotify", name: "Spotify" }])], []).length === 0, "an app already in a channel is not (case-insensitive)");
ok(pendingApps([app("discord")], [ch([])], ["Discord"]).length === 0, "an ignored app is not");
ok(pendingApps([app("chrome", true, 1), app("chrome", true, 2)], [ch([])], []).length === 1, "several sessions of one app count once");
ok(pendingApps([app("obs")], [ch([{ type: "input", kind: "mic", key: "obs", name: "x" }])], []).length === 1, "a mic with the same key doesn't count as the app");
console.log(bad ? `${bad} FAILED` : "all app-watch checks passed"); process.exit(bad ? 1 : 0);
