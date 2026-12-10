import { build } from "esbuild";
import fs from "node:fs";
await build({
  entryPoints: ["src/plugin.js"], bundle: true, platform: "node", target: "node20", format: "cjs",
  outfile: "com.reroute.sdPlugin/bin/plugin.js", sourcemap: false, minify: false,
  external: ["bufferutil", "utf-8-validate"],
  tsconfigRaw: { compilerOptions: { experimentalDecorators: true } },
});
fs.writeFileSync("com.reroute.sdPlugin/bin/package.json", JSON.stringify({ type: "commonjs" }));
console.log("built com.reroute.sdPlugin/bin/plugin.js");
