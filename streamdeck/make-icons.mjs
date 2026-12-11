// OBSOLETE: the plugin icons are now the Re-Route logo (branding/logo.svg), resized from app/src-tauri/icons/icon.png. Running this would bring back the old meter-bars tiles.
import fs from "node:fs";
import zlib from "node:zlib";
const crc = (() => { const t = new Uint32Array(256).map((_, n) => { let c = n; for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1; return c >>> 0; }); return b => { let c = ~0; for (const x of b) c = t[(c ^ x) & 255] ^ (c >>> 8); return ~c >>> 0; }; })();
const chunk = (type, data) => { const len = Buffer.alloc(4); len.writeUInt32BE(data.length); const td = Buffer.concat([Buffer.from(type), data]); const c = Buffer.alloc(4); c.writeUInt32BE(crc(td)); return Buffer.concat([len, td, c]); };
function png(size, fn) {
  const raw = Buffer.alloc((size * 4 + 1) * size);
  for (let y = 0; y < size; y++) { raw[y * (size * 4 + 1)] = 0; for (let x = 0; x < size; x++) { const [r, g, b, a] = fn(x / size, y / size); raw.set([r, g, b, a], y * (size * 4 + 1) + 1 + x * 4); } }
  const ihdr = Buffer.alloc(13); ihdr.writeUInt32BE(size, 0); ihdr.writeUInt32BE(size, 4); ihdr.set([8, 6, 0, 0, 0], 8);
  return Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk("IHDR", ihdr), chunk("IDAT", zlib.deflateSync(raw)), chunk("IEND", Buffer.alloc(0))]);
}
const inRound = (u, v, r) => { const x = Math.abs(u - 0.5) - (0.5 - r), y = Math.abs(v - 0.5) - (0.5 - r); return Math.hypot(Math.max(x, 0), Math.max(y, 0)) <= r; };
const tile = (bg, fg) => (u, v) => {
  if (!inRound(u, v, 0.18)) return [0, 0, 0, 0];
  for (const [x0, h] of [[0.22, 0.30], [0.43, 0.52], [0.64, 0.38]]) if (u >= x0 && u <= x0 + 0.14 && v >= 0.78 - h && v <= 0.78) return fg;
  return bg;
};
const out = (p, size, bg, fg) => { fs.mkdirSync(p.split("/").slice(0, -1).join("/"), { recursive: true }); fs.writeFileSync(p, png(size, tile(bg, fg))); };
const purple = [192, 132, 252, 255], dark = [27, 29, 35, 255], white = [240, 240, 245, 255];
for (const [name, bg, fg] of [["plugin", dark, purple]]) { out(`com.reroute.sdPlugin/imgs/${name}.png`, 256, bg, fg); out(`com.reroute.sdPlugin/imgs/${name}@2x.png`, 512, bg, fg); }
// action list icons (white glyph on transparent is the Stream Deck convention; a purple tile reads fine on both themes)
for (const n of ["volume", "volume-up", "volume-down", "monitor"]) { out(`com.reroute.sdPlugin/imgs/${n}.png`, 20, dark, purple); out(`com.reroute.sdPlugin/imgs/${n}@2x.png`, 40, dark, purple); out(`com.reroute.sdPlugin/imgs/${n}-key.png`, 72, dark, purple); out(`com.reroute.sdPlugin/imgs/${n}-key@2x.png`, 144, dark, purple); }
console.log("icons written");
