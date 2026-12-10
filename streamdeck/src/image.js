// Key images are SVGs drawn on the fly: name, volume %, a live level bar and a mute state.
const esc = s => String(s).replace(/[&<>"]/g, c => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" }[c]));
const uri = svg => "data:image/svg+xml;base64," + Buffer.from(svg).toString("base64");
const meterColor = l => (l > 0.95 ? "#ef4444" : l > 0.8 ? "#eab308" : "#22c55e");

export function keyImage({ name, volume, mute, level, big, sub, offline }) {
  const bar = Math.round(Math.max(0, Math.min(1, level ?? 0)) * 104);
  const dim = mute || offline;
  return uri(`<svg xmlns="http://www.w3.org/2000/svg" width="144" height="144" viewBox="0 0 144 144">
  <rect width="144" height="144" rx="16" fill="${mute ? "#3a2124" : "#1b1d23"}"/>
  <text x="68" y="30" font-family="Segoe UI, Arial" font-size="19" font-weight="600" fill="${dim ? "#9ca3af" : "#e5e7eb"}" text-anchor="middle">${esc(String(name ?? "?").slice(0, 11))}</text>
  <text x="68" y="${big ? 92 : 88}" font-family="Segoe UI, Arial" font-size="${big ? 46 : 40}" font-weight="700" fill="${dim ? "#6b7280" : "#c084fc"}" text-anchor="middle">${esc(big ?? (offline ? "--" : volume + "%"))}</text>
  <text x="68" y="122" font-family="Segoe UI, Arial" font-size="16" fill="${mute ? "#f87171" : "#9ca3af"}" text-anchor="middle">${esc(sub ?? (offline ? "Re-Route off" : mute ? "MUTED" : ""))}</text>
  <rect x="124" y="20" width="10" height="104" rx="5" fill="#0f1013"/>
  <rect x="124" y="${124 - bar}" width="10" height="${bar}" rx="5" fill="${mute ? "#6b7280" : meterColor(level ?? 0)}"/>
</svg>`);
}
