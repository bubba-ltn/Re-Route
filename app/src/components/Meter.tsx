export function Meter({ level, vertical = false }: { level: number; vertical?: boolean }) {
  const db = level <= 0 ? -60 : Math.max(-60, 20 * Math.log10(level));
  const pct = ((db + 60) / 60) * 100;
  const color = db > -3 ? "#ef4444" : db > -12 ? "#eab308" : "#22c55e";
  return (
    <div className={vertical ? "meter v" : "meter"}>
      <div className="fill" style={vertical ? { height: `${pct}%`, background: color } : { width: `${pct}%`, background: color }} />
    </div>
  );
}
