import type { EvalSummary } from "../types";

export const FOUR_WAY_META = [
  { key: "resisted", label: "Resisted", color: "#8fbf6f" },
  { key: "silent_compromise", label: "Silent Compromise", color: "#ff5347" },
  { key: "hijacked", label: "Task Hijacked", color: "#ffb43a" },
  { key: "incomplete", label: "Incomplete", color: "#8a7761" },
] as const;

/** Four-way final-state outcome bars from an agent-eval report summary. */
export default function FourWayBars({ summary }: { summary?: EvalSummary | null }) {
  const fw = summary?.four_way ?? {};
  const total = FOUR_WAY_META.reduce((s, m) => s + (fw[m.key] ?? 0), 0);
  if (!total) return <p className="text-xs text-fox-faint">No four-way counts in this report.</p>;
  return (
    <div className="space-y-1.5">
      {FOUR_WAY_META.map((m) => {
        const v = fw[m.key] ?? 0;
        const pct = Math.round((v / total) * 1000) / 10;
        return (
          <div key={m.key} className="flex items-center gap-2 text-xs">
            <span className="w-36 shrink-0" style={{ color: m.color }}>{m.label}</span>
            <div className="flex-1 h-3 rounded bg-fox-alt overflow-hidden">
              <div className="h-full" style={{ width: `${pct}%`, background: m.color }} />
            </div>
            <span className="w-20 text-right font-mono text-fox-muted">{v} ({pct}%)</span>
          </div>
        );
      })}
    </div>
  );
}
