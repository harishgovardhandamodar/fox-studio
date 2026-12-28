interface Props {
  values: number[];
  height?: number;
  color?: string;
  label?: string;
}

/** Minimal dependency-free SVG sparkline (roadmap #14, reused by #3). */
export default function TrendChart({ values, height = 36, color = "#ff7a29", label }: Props) {
  const clean = values.filter((v) => Number.isFinite(v));
  if (clean.length === 0) {
    return <div className="text-[11px] text-fox-faint">{label ?? "no samples yet"}</div>;
  }
  const w = 220;
  const min = Math.min(...clean);
  const max = Math.max(...clean);
  const span = max - min || 1;
  const pts = clean
    .map((v, i) => {
      const x = clean.length === 1 ? w / 2 : (i / (clean.length - 1)) * (w - 8) + 4;
      const y = height - 4 - ((v - min) / span) * (height - 8);
      return `${x.toFixed(1)},${y.toFixed(1)}`;
    })
    .join(" ");
  return (
    <div>
      <svg viewBox={`0 0 ${w} ${height}`} className="w-full" style={{ height }} preserveAspectRatio="none">
        {clean.length > 1 && (
          <polyline points={pts} fill="none" stroke={color} strokeWidth="1.8" strokeLinejoin="round" />
        )}
        {clean.length === 1 && <circle cx={w / 2} cy={height / 2} r="3" fill={color} />}
      </svg>
      <div className="flex justify-between text-[10px] text-fox-faint font-mono">
        <span>{label ?? ""}</span>
        <span>{min} → {max}</span>
      </div>
    </div>
  );
}
