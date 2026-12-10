// Key images are SVGs drawn on the fly: just the name of the output or channel.
const esc = s => String(s).replace(/[&<>"]/g, c => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" }[c]));
const uri = svg => "data:image/svg+xml;base64," + Buffer.from(svg).toString("base64");

/** Split a name over up to three lines of at most `max` characters, breaking at spaces where possible. */
function lines(name, max) {
  const words = String(name).split(/\s+/).filter(Boolean), out = [];
  let cur = "";
  for (const w of words) {
    if (!cur) cur = w;
    else if ((cur + " " + w).length <= max) cur += " " + w;
    else { out.push(cur); cur = w; }
  }
  if (cur) out.push(cur);
  return out.slice(0, 3).map(l => (l.length > max ? l.slice(0, max - 1) + "…" : l));
}

export function nameImage(name) {
  const longest = Math.max(...String(name).split(/\s+/).map(w => w.length), 1);
  const size = longest <= 5 ? 34 : longest <= 7 ? 28 : longest <= 9 ? 23 : 19;
  const max = Math.max(6, Math.floor(130 / (size * 0.58)));
  const ls = lines(name, max), lh = size * 1.2, y0 = 72 - ((ls.length - 1) * lh) / 2 + size * 0.35;
  return uri(`<svg xmlns="http://www.w3.org/2000/svg" width="144" height="144" viewBox="0 0 144 144">
  <rect width="144" height="144" rx="16" fill="#1b1d23"/>
  ${ls.map((l, i) => `<text x="72" y="${(y0 + i * lh).toFixed(1)}" font-family="Segoe UI, Arial" font-size="${size}" font-weight="600" fill="#e5e7eb" text-anchor="middle">${esc(l)}</text>`).join("\n  ")}
</svg>`);
}

const meterColor = l => (l > 0.95 ? "#ef4444" : l > 0.8 ? "#eab308" : "#22c55e");

/** The touch-strip section above a Stream Deck + dial (200x100): volume % on top, the name, a live level meter along the bottom,
 *  and a red background when muted (meter turns grey). */
export function stripImage({ name, volume, mute, level }) {
  const w = Math.round(Math.max(0, Math.min(1, level ?? 0)) * 176);
  const n = String(name);
  const size = n.length <= 9 ? 26 : n.length <= 13 ? 21 : 17;
  const max = Math.floor(188 / (size * 0.56));
  const shown = n.length > max ? n.slice(0, max - 1) + "…" : n;
  const pct = volume === undefined || volume === null ? "" : `<text x="100" y="26" font-family="Segoe UI, Arial" font-size="22" font-weight="700" fill="${mute ? "#fecaca" : "#c4b5fd"}" text-anchor="middle">${esc(volume)}%</text>`;
  return uri(`<svg xmlns="http://www.w3.org/2000/svg" width="200" height="100" viewBox="0 0 200 100">
  <rect width="200" height="100" fill="${mute ? "#b91c1c" : "#1b1d23"}"/>
  ${pct}
  <text x="100" y="${(56 + size * 0.1).toFixed(1)}" font-family="Segoe UI, Arial" font-size="${size}" font-weight="700" fill="#ffffff" text-anchor="middle">${esc(shown)}</text>
  <rect x="12" y="74" width="176" height="14" rx="7" fill="${mute ? "#7f1d1d" : "#0f1013"}"/>
  <rect x="12" y="74" width="${w}" height="14" rx="7" fill="${mute ? "#9ca3af" : meterColor(level ?? 0)}"/>
</svg>`);
}
