// Runs every checks/*.check.mts: bundled with the esbuild that ships with Vite, because the app's imports have no file extensions.
import { build } from "esbuild";
import { execFileSync } from "node:child_process";
import { mkdtempSync, readdirSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const out = mkdtempSync(join(tmpdir(), "rr-checks-"));
let failed = 0;
try {
  for (const file of readdirSync(import.meta.dirname).filter(f => f.endsWith(".check.mts"))) {
    const outfile = join(out, file.replace(/\.mts$/, ".mjs"));
    try {
      await build({ entryPoints: [join(import.meta.dirname, file)], outfile, bundle: true, platform: "node", format: "esm", logLevel: "error" });
      execFileSync(process.execPath, [outfile], { stdio: "inherit" });
    } catch {
      failed++;
      console.error(`FAILED: ${file}`);
    }
  }
} finally {
  rmSync(out, { recursive: true, force: true });
}
process.exit(failed ? 1 : 0);
