// Packs com.reroute.sdPlugin into a double-clickable .streamDeckPlugin (a zip) in dist/.
import { execFileSync } from "node:child_process";
import fs from "node:fs";
fs.mkdirSync("dist", { recursive: true });
const out = "dist/com.reroute.streamDeckPlugin";
fs.rmSync(out, { force: true });
fs.rmSync("com.reroute.sdPlugin/logs", { recursive: true, force: true });
execFileSync(process.env.SystemRoot + "\\System32\\tar.exe", ["--format", "zip", "-cf", out, "com.reroute.sdPlugin"], { stdio: "inherit" });
console.log("packed", out, fs.statSync(out).size, "bytes");
