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
