import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  Bot, CheckCircle2, ChevronDown, ChevronRight, CircleDashed, Gauge, RefreshCw,
} from "lucide-react";
import { api, type UsageStats, type UsageSwarm } from "../api";

/**
 * Usage & Swarms cockpit — modeled on subagent-circuit usage dashboards:
 * a PCB-style trace diagram of the selected swarm's subagents (trunk line,
 * orthogonal branches ending in pads), per-swarm token/time rows with
 * waveform sparklines, and a Stats block (model shares, tok/s speed chart,
 * thinking/action/observation/control time lanes).
 *
 * All token figures are estimates (event chars/4 — the same estimator the
 * wallet charger uses); local Ollama/mock nodes have no provider metering.
 */

const TRACE = "#5aa9ff"; // circuit blue (constant across themes, like the reference)
const LIME = "#b8d93a";
const MODEL_COLORS = ["#5aa9ff", "#b8d93a", "#a78bfa", "#f5a623", "#f2708a", "#39c2b8"];

function fmtTok(n: number): string {
  if (n >= 1_000_000) return `${(n / 1_000_000).toFixed(1)}M`;
  if (n >= 10_000) return `${(n / 1_000).toFixed(1)}k`;
  if (n >= 1_000) return `${(n / 1_000).toFixed(2)}k`;
  return String(Math.round(n));
}

function fmtDur(secs: number): string {
  if (!secs || secs <= 0) return "0s";
  if (secs < 60) return `${secs < 10 ? secs.toFixed(1) : Math.round(secs)}s`;
  const m = Math.floor(secs / 60);
  const s = Math.round(secs % 60);
  if (m < 60) return `${m}m${String(s).padStart(2, "0")}s`;
  const h = Math.floor(m / 60);
  return `${h}h${String(m % 60).padStart(2, "0")}m`;
}

function fmtRate(n: number): string {
  return n >= 100 ? String(Math.round(n)) : n.toFixed(1);
}

/** Tiny vertical-bar waveform from a per-event token series. */
function Waveform({ data, width = 120, height = 16, color = TRACE, fluid = false }: { data: number[]; width?: number; height?: number; color?: string; fluid?: boolean }) {
  if (!data.length) return <span className="text-fox-faint">—</span>;
  const max = Math.max(...data, 1);
  // Resample to a fixed slot count so short series (3-4 events) render as a
  // dense waveform like long ones instead of a few giant blocks.
  const SLOTS = 40;
  const step = width / SLOTS;
  const bars = Array.from({ length: SLOTS }, (_, i) => {
    const v = data[Math.floor((i / SLOTS) * data.length)] ?? 0;
    return v / max;
  });
  return (
    <svg
      width={fluid ? undefined : width}
      height={fluid ? undefined : height}
      viewBox={`0 0 ${width} ${height}`}
      preserveAspectRatio={fluid ? "none" : undefined}
      className={fluid ? "block h-4 w-full" : "shrink-0"}
      aria-hidden
    >
      {bars.map((r, i) => {
        const h = Math.max(1, r * height);
        return <rect key={i} x={i * step} y={height - h} width={Math.max(1, step - 0.7)} height={h} fill={color} opacity={0.35 + 0.65 * r} rx={0.5} />;
      })}
    </svg>
  );
}

/** Segmented spark-bar strip (like the reference's ▮▮▮▮ progress glyphs). */
function SparkBars({ data, done }: { data: number[]; done: boolean }) {
  const bars = useMemo(() => {
    const src = data.length ? data : [1];
    const max = Math.max(...src, 1);
    const out: number[] = [];
    const n = 26;
    for (let i = 0; i < n; i++) {
      const v = src[Math.floor((i / n) * src.length)] ?? 0;
      out.push(0.25 + 0.75 * (v / max));
    }
    return out;
  }, [data]);
  return (
    <span className="flex w-full items-end gap-[1.5px]" title={done ? "complete" : "in progress / partial"}>
      {bars.map((h, i) => (
        <span
          key={i}
          className="min-w-[3px] flex-1 rounded-sm"
          style={{ height: `${4 + h * 9}px`, background: done ? TRACE : "#33507a" }}
        />
      ))}
    </span>
  );
}

/**
 * PCB trace diagram for one swarm: horizontal trunk, each subagent node gets
 * an orthogonal branch (up/down alternating, length scaled by token burn)
 * ending in a pad circle. Completed nodes are solid, others hollow/dashed.
 */
function CircuitDiagram({ swarm, activeId, onHover, onSelect }: {
  swarm: UsageSwarm;
  activeId: string | null;
  onHover: (id: string | null) => void;
  onSelect: (id: string) => void;
}) {
  const W = 920, H = 230, MID = H / 2;
  const nodes = swarm.nodes.filter((n) => n.node_id !== "__run__");
  const maxTok = Math.max(1, ...nodes.map((n) => n.tokens_est));
  const xs = nodes.map((_, i) => 46 + (i * (W - 92)) / Math.max(1, nodes.length - 1 || 1));
  const wrapRef = useRef<HTMLDivElement>(null);
  const [tip, setTip] = useState<{ id: string; x: number; y: number; w: number } | null>(null);
  const tipNode = tip ? nodes.find((n) => n.node_id === tip.id) : undefined;
  const track = (id: string) => (e: React.MouseEvent) => {
    const r = wrapRef.current?.getBoundingClientRect();
    if (r) setTip({ id, x: e.clientX - r.left, y: e.clientY - r.top, w: r.width });
  };
  return (
    <div ref={wrapRef} className="relative">
      <svg viewBox={`0 0 ${W} ${H}`} className="w-full" role="img" aria-label={`Subagent circuit for ${swarm.workflow_name}`}>
        <defs>
          <pattern id="fox-dotgrid" width="18" height="18" patternUnits="userSpaceOnUse">
            <circle cx="1.2" cy="1.2" r="1.2" className="fill-fox-border" />
          </pattern>
        </defs>
        <rect width={W} height={H} fill="url(#fox-dotgrid)" />
        {/* trunk */}
        <line x1={16} y1={MID} x2={W - 16} y2={MID} stroke={TRACE} strokeWidth="2.4" opacity={activeId ? 0.45 : 1} />
        {nodes.map((n, i) => {
          const x = xs[i];
          const up = i % 2 === 0;
          const len = 26 + (n.tokens_est / maxTok) * (MID - 52);
          const yEnd = up ? MID - len : MID + len;
          const elbowX = x + 16;
          const dashed = !n.done;
          const isActive = activeId === n.node_id;
          const dim = !!activeId && !isActive;
          const d = `M ${x} ${MID} V ${yEnd} H ${elbowX}`;
          return (
            <g
              key={n.node_id}
              className="cursor-pointer"
              opacity={dim ? 0.28 : 1}
              onMouseEnter={(e) => { onHover(n.node_id); track(n.node_id)(e); }}
              onMouseMove={track(n.node_id)}
              onMouseLeave={() => { onHover(null); setTip(null); }}
              onClick={() => onSelect(n.node_id)}
            >
              <path
                d={d}
                fill="none"
                stroke={isActive ? LIME : TRACE}
                strokeWidth={isActive ? 3.2 : 1.8}
                strokeDasharray={!isActive && dashed ? "5 4" : undefined}
                opacity={!isActive && dashed ? 0.55 : 0.95}
              />
              {isActive && <circle cx={elbowX + 4} cy={yEnd} r="11" fill={LIME} opacity="0.25" />}
              <circle
                cx={elbowX + 4} cy={yEnd} r={isActive ? 6.5 : 4.4}
                fill={isActive ? LIME : n.done ? TRACE : "transparent"}
                stroke={isActive ? "#eaf3ff" : TRACE} strokeWidth={isActive ? 2.2 : 1.8}
              />
              <circle cx={x} cy={MID} r={isActive ? 5 : 3.2} fill={isActive ? LIME : n.done ? "#eaf3ff" : TRACE} stroke={TRACE} strokeWidth="1.4" />
              {/* fat invisible hit areas (trace + pad) for reliable hover/click */}
              <path d={d} fill="none" stroke="transparent" strokeWidth="14" pointerEvents="stroke" />
              <circle cx={elbowX + 4} cy={yEnd} r="13" fill="transparent" pointerEvents="all" />
            </g>
          );
        })}
        <circle cx={W - 16} cy={MID} r="5" fill={TRACE} opacity={activeId ? 0.45 : 1} />
      </svg>
      {tip && tipNode && (
        <div
          className="absolute z-10 pointer-events-none w-56 rounded-lg border bg-fox-high/95 px-3 py-2 shadow-xl backdrop-blur"
          style={{
            borderColor: TRACE,
            left: tip.x > tip.w - 250 ? Math.max(4, tip.x - 238) : tip.x + 14,
            top: Math.min(tip.y + 14, 170),
          }}
        >
          <div className="flex items-center gap-2">
            <span className="font-mono text-xs font-semibold truncate">{tipNode.node_id}</span>
            <span className={`ml-auto text-[10px] px-1.5 py-0.5 rounded border shrink-0 ${tipNode.done ? "border-fox-success text-fox-success" : "border-fox-warn text-fox-warn"}`}>
              {tipNode.done ? "done" : "pending"}
            </span>
          </div>
          <div className="mt-1.5 space-y-0.5 text-[11px] font-mono">
            <div className="flex justify-between"><span className="text-fox-muted">model</span><span>{tipNode.model}</span></div>
            <div className="flex justify-between"><span className="text-fox-muted">tokens est.</span><span>{fmtTok(tipNode.tokens_est)}</span></div>
            <div className="flex justify-between"><span className="text-fox-muted">duration</span><span>{fmtDur(tipNode.duration_secs)}</span></div>
            <div className="flex justify-between"><span className="text-fox-muted">speed</span><span>{tipNode.tok_s > 0 ? `${fmtRate(tipNode.tok_s)} tok/s` : "—"}</span></div>
            <div className="flex justify-between"><span className="text-fox-muted">events</span><span>{tipNode.events}</span></div>
          </div>
          <div className="mt-1 text-[10px] text-fox-faint">click pad to pin · syncs list below</div>
        </div>
      )}
    </div>
  );
}

/** Dotted-fill area chart of per-run tok/s (reference "Speed" panel). */
function SpeedChart({ series }: { series: { ts: string; tok_s: number }[] }) {
  const W = 920, H = 150, PAD = 40;
  const vals = series.map((s) => s.tok_s);
  const max = Math.max(1, ...vals) * 1.15;
  const pts = series.map((s, i) => {
    const x = PAD + (i * (W - PAD * 2)) / Math.max(1, series.length - 1);
    const y = H - 12 - (s.tok_s / max) * (H - 32);
    return [x, y] as const;
  });
  const line = pts.map(([x, y], i) => `${i === 0 ? "M" : "L"} ${x.toFixed(1)} ${y.toFixed(1)}`).join(" ");
  const area = pts.length ? `${line} L ${pts[pts.length - 1][0].toFixed(1)} ${H - 12} L ${pts[0][0].toFixed(1)} ${H - 12} Z` : "";
  return (
    <svg viewBox={`0 0 ${W} ${H}`} className="w-full" role="img" aria-label="Speed chart">
      <defs>
        <pattern id="fox-speeddots" width="7" height="7" patternUnits="userSpaceOnUse">
          <circle cx="1.4" cy="1.4" r="1.3" fill={TRACE} opacity="0.55" />
        </pattern>
      </defs>
      <line x1={PAD} y1={H - 12} x2={W - PAD} y2={H - 12} className="stroke-fox-border" strokeWidth="1" />
      <line x1={PAD} y1={H / 2} x2={W - PAD} y2={H / 2} className="stroke-fox-border" strokeWidth="0.6" strokeDasharray="3 4" />
      <text x={W - PAD + 4} y={18} fontSize="11" className="fill-fox-faint">{fmtRate(max / 1.15)}</text>
      <text x={W - PAD + 4} y={H / 2 + 4} fontSize="11" className="fill-fox-faint">{fmtRate(max / 2)}</text>
      {pts.length > 1 && <path d={area} fill="url(#fox-speeddots)" stroke="none" />}
      {pts.length > 1 && <path d={line} fill="none" strokeWidth="1.6" className="stroke-fox-text" opacity="0.85" />}
      {pts.length === 1 && <circle cx={pts[0][0]} cy={pts[0][1]} r="3.5" fill={TRACE} />}
    </svg>
  );
}

const LANE_COLORS: Record<string, string> = {
  thinking: "#a78bfa",
  action: TRACE,
  observation: LIME,
  control: "#8a8f98",
};

export default function UsageView() {
  const [stats, setStats] = useState<UsageStats | null>(null);
  const [error, setError] = useState("");
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [expanded, setExpanded] = useState<Set<string>>(new Set());
  // Circuit <-> list highlight sync: hover is transient, click pins.
  const [hoverNode, setHoverNode] = useState<string | null>(null);
  const [pinnedNode, setPinnedNode] = useState<string | null>(null);
  // Stats scope: aggregate totals vs the selected swarm only.
  // Selecting a swarm row or a circuit pad switches to "selected";
  // the Stats header toggle switches back to totals.
  const [statsScope, setStatsScope] = useState<"totals" | "selected">("totals");
  const activeNodeId = hoverNode ?? pinnedNode;
  const rowRefs = useRef(new Map<string, HTMLDivElement>());
  useEffect(() => { setHoverNode(null); setPinnedNode(null); }, [selectedId]);

  const refresh = useCallback(async () => {
    try {
      const s = await api.usageStats(40);
      setStats(s);
      setError("");
      setSelectedId((prev) => prev ?? s.swarms[0]?.run_id ?? null);
      setExpanded((prev) => (prev.size ? prev : new Set(s.swarms[0] ? [s.swarms[0].run_id] : [])));
    } catch (e) {
      setError(String(e));
    }
  }, []);

  useEffect(() => {
    void refresh();
    const t = setInterval(() => void refresh(), 8000);
    return () => clearInterval(t);
  }, [refresh]);

  const totals = stats?.totals;
  const selected = stats?.swarms.find((s) => s.run_id === selectedId) ?? stats?.swarms[0] ?? null;
  const completePct = totals && totals.sessions > 0
    ? Math.round(((totals.by_status.complete ?? 0) / totals.sessions) * 100)
    : 0;
  // Scoped stats view: aggregate totals vs the selected swarm only.
  const view = useMemo(() => {
    if (statsScope === "selected" && selected) {
      const byModel = new Map<string, { model: string; calls: number; tokens_est: number; secs: number }>();
      for (const n of selected.nodes) {
        const e = byModel.get(n.model) ?? { model: n.model, calls: 0, tokens_est: 0, secs: 0 };
        e.calls += 1;
        e.tokens_est += n.tokens_est;
        e.secs += n.duration_secs;
        byModel.set(n.model, e);
      }
      const models = [...byModel.values()]
        .map((m) => ({
          ...m,
          tok_s: m.secs >= 0.5 ? m.tokens_est / m.secs : 0,
          pct: selected.tokens_est > 0 ? (m.tokens_est / selected.tokens_est) * 100 : 0,
        }))
        .sort((a, b) => b.tokens_est - a.tokens_est);
      const series = selected.nodes
        .filter((n) => n.node_id !== "__run__")
        .map((n) => ({ ts: n.node_id, tok_s: n.tok_s }));
      const pos = series.map((s) => s.tok_s).filter((v) => v > 0);
      return {
        tokens: selected.tokens_est,
        sessionsLabel: `1 session · ${selected.run_id.slice(0, 8)}`,
        events: selected.events,
        byStatus: { [selected.status]: 1 } as Record<string, number>,
        sessions: 1,
        wallSpan: selected.duration_secs,
        models,
        speedNow: [...series].reverse().find((s) => s.tok_s > 0)?.tok_s ?? 0,
        speedAvg: pos.length ? pos.reduce((a, b) => a + b, 0) / pos.length : 0,
        speedMax: pos.length ? Math.max(...pos) : 0,
        series,
        lanesSrc: selected.lanes_secs,
        chip: selected.status === "complete" ? "100% complete" : selected.status,
        modelsNote: "×N = subagents on this model in the selected swarm · speed = per-node tok/s",
      };
    }
    return {
      tokens: totals?.tokens_est ?? 0,
      sessionsLabel: `${totals?.sessions ?? 0} sessions`,
      events: totals?.events ?? 0,
      byStatus: totals?.by_status ?? {},
      sessions: totals?.sessions ?? 0,
      wallSpan: totals?.wall_span_secs ?? 0,
      models: stats?.models ?? [],
      speedNow: stats?.speed.now ?? 0,
      speedAvg: stats?.speed.avg ?? 0,
      speedMax: stats?.speed.max ?? 0,
      series: stats?.speed.series ?? [],
      lanesSrc: totals?.lanes_secs ?? {},
      chip: `${completePct}% complete`,
      modelsNote: "",
    };
  }, [stats, statsScope, selected, totals, completePct]);

  const lanes = useMemo(() => {
    const entries = Object.entries(view.lanesSrc).filter(([, v]) => v > 0);
    const sum = entries.reduce((a, [, v]) => a + v, 0);
    return { entries: entries.sort((a, b) => b[1] - a[1]), sum };
  }, [view]);

  const selectNode = (nodeId: string) => {
    setStatsScope("selected");
    setPinnedNode((prev) => (prev === nodeId ? null : nodeId));
    if (pinnedNode !== nodeId && selected) {
      const runId = selected.run_id;
      setExpanded((prev) => (prev.has(runId) ? prev : new Set(prev).add(runId)));
      window.setTimeout(() => {
        rowRefs.current.get(`${runId}:${nodeId}`)?.scrollIntoView({ block: "nearest", behavior: "smooth" });
      }, 80);
    }
  };

  const toggleExpand = (id: string) =>
    setExpanded((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });

  return (
    <div className="flex-1 min-h-0 overflow-y-auto px-5 py-4">
      <div className="flex items-center gap-2 flex-wrap">
        <Gauge size={18} className="text-fox-accent" />
        <h2 className="font-bold text-lg">Usage &amp; Swarms</h2>
        <span className="text-xs text-fox-muted">subagent circuits · token burn · model speed</span>
        <span className="flex-1" />
        {stats && <span className="text-[11px] text-fox-faint font-mono">updated {new Date(stats.generated_at).toLocaleTimeString()}</span>}
        <button
          onClick={() => void refresh()}
          className="flex items-center gap-1 text-xs bg-fox-alt border border-fox-border rounded px-2 py-1 hover:border-fox-accent font-semibold"
        >
          <RefreshCw size={12} /> Refresh
        </button>
      </div>
      {error && <div className="mt-3 text-xs text-fox-danger">fox-agentd unreachable: {error}</div>}

      {!stats ? (
        <p className="mt-6 text-sm text-fox-muted">{error ? "Start fox-agentd on :5171, then Refresh." : "Loading usage stats…"}</p>
      ) : (
        <div className="mt-4 w-full space-y-5">
          {/* ── Subagents ─────────────────────────────────────────────── */}
          <section className="bg-fox-surface border border-fox-border rounded-xl overflow-hidden">
            <header className="flex items-center gap-2 px-4 py-3 border-b border-fox-border">
              <Bot size={15} className="text-fox-accent" />
              <span className="font-semibold text-sm">Subagents</span>
              <span className="text-[11px] text-fox-faint">{selected ? `${selected.workflow_name} · circuit` : ""}</span>
              <span className="flex-1" />
              <span className="font-mono text-sm">{fmtTok(totals?.tokens_est ?? 0)}<span className="text-fox-muted text-xs"> est tok</span></span>
              <span className="font-mono text-sm text-fox-muted">{totals?.nodes_done ?? 0}/{totals?.nodes_total ?? 0}</span>
              <span className="w-2 h-2 rounded-full" style={{ background: completePct >= 50 ? LIME : "#f5a623" }} title={`${completePct}% of sessions complete`} />
            </header>
            {selected ? (
              <div className="px-2 pt-2 pb-1">
                <CircuitDiagram swarm={selected} activeId={activeNodeId} onHover={setHoverNode} onSelect={selectNode} />
                <div className="px-2 pb-2 flex items-center gap-3 text-[11px] text-fox-muted flex-wrap">
                  <span className="font-mono text-fox-text">{selected.workflow_name}</span>
                  <span>{selected.nodes_done}/{selected.nodes_total} nodes done</span>
                  <span>{fmtTok(selected.tokens_est)} est tok</span>
                  <span>{fmtDur(selected.duration_secs)}</span>
                  <span className={`px-1.5 py-0.5 rounded border ${selected.status === "complete" ? "border-fox-success text-fox-success" : "border-fox-danger text-fox-danger"}`}>
                    {selected.status}
                  </span>
                  <span className="ml-auto hidden sm:inline">hover/click a pad to inspect · click a swarm below to rewire</span>
                </div>
              </div>
            ) : (
              <p className="px-4 py-6 text-sm text-fox-muted">No runs yet — start a workflow run and its subagent circuit appears here.</p>
            )}

            <div className="border-t border-fox-border divide-y divide-fox-border/60">
              {stats.swarms.slice(0, 12).map((sw) => {
                const open = expanded.has(sw.run_id);
                const isSel = selected?.run_id === sw.run_id;
                return (
                  <div key={sw.run_id} className={isSel ? "bg-fox-alt/60" : ""}>
                    <button
                      className="w-full flex items-center gap-3 px-4 py-2 text-left hover:bg-fox-alt/80"
                      onClick={() => { setSelectedId(sw.run_id); setStatsScope("selected"); }}
                    >
                      <span
                        className="text-fox-muted shrink-0"
                        role="button"
                        aria-label={open ? "Collapse" : "Expand"}
                        onClick={(e) => { e.stopPropagation(); toggleExpand(sw.run_id); }}
                      >
                        {open ? <ChevronDown size={14} /> : <ChevronRight size={14} />}
                      </span>
                      <span className="min-w-[90px] max-w-[280px] flex-1">
                        <SparkBars data={sw.spark} done={sw.status === "complete"} />
                      </span>
                      <span className="flex-1 min-w-0 truncate text-sm font-mono" title={`${sw.workflow_name} · ${sw.run_id}`}>
                        {sw.workflow_name}
                        <span className="text-fox-faint"> · {sw.run_id.slice(0, 8)}</span>
                      </span>
                      <span className="font-mono text-xs text-fox-muted shrink-0">{sw.nodes_done}/{sw.nodes_total}</span>
                      <span className="font-mono text-xs shrink-0 w-14 text-right">{fmtTok(sw.tokens_est)}</span>
                      <span className="font-mono text-xs text-fox-muted shrink-0 w-16 text-right hidden sm:inline">{fmtDur(sw.duration_secs)}</span>
                    </button>
                    {open && (
                      <div className="px-4 pb-3 pl-11 space-y-1">
                        {sw.nodes.map((n) => (
                          <div
                            key={n.node_id}
                            ref={(el) => { if (el) rowRefs.current.set(`${sw.run_id}:${n.node_id}`, el); }}
                            className={`flex items-center gap-3 text-xs rounded px-1 -mx-1 cursor-pointer ${sw.run_id === selected?.run_id && n.node_id === activeNodeId ? "bg-fox-alt outline outline-1 outline-fox-accent/70" : "hover:bg-fox-alt/60"}`}
                            title="click to pin highlight on the circuit"
                            onMouseEnter={() => { if (sw.run_id === selected?.run_id) setHoverNode(n.node_id); }}
                            onMouseLeave={() => setHoverNode(null)}
                            onClick={() => { if (sw.run_id !== selected?.run_id) setSelectedId(sw.run_id); selectNode(n.node_id); }}
                          >
                            {n.done
                              ? <CheckCircle2 size={14} className="text-fox-success shrink-0" />
                              : <CircleDashed size={14} className="text-fox-faint shrink-0" />}
                            <span className="w-44 min-w-0 truncate font-mono lg:w-64" title={n.node_id}>{n.node_id}</span>
                            <span className="min-w-[80px] flex-1">
                              <Waveform fluid data={n.spark} />
                            </span>
                            <span className="font-mono text-fox-muted w-36 text-right truncate hidden md:inline lg:w-52">{n.model}</span>
                            <span className="font-mono w-14 text-right">{fmtTok(n.tokens_est)}</span>
                            <span className="font-mono text-fox-muted w-20 text-right hidden sm:inline">
                              {n.tok_s > 0 ? `${fmtRate(n.tok_s)} tok/s` : "—"}
                            </span>
                            <span className="font-mono text-fox-muted w-14 text-right">{fmtDur(n.duration_secs)}</span>
                          </div>
                        ))}
                        {sw.nodes.length === 0 && <p className="text-fox-faint">no node events recorded</p>}
                      </div>
                    )}
                  </div>
                );
              })}
            </div>
          </section>

          {/* ── Stats ─────────────────────────────────────────────────── */}
          <section className="bg-fox-surface border border-fox-border rounded-xl p-4">
            <header className="flex items-center gap-2 flex-wrap">
              <Gauge size={15} className="text-fox-accent" />
              <span className="font-semibold text-sm">Stats</span>
              {statsScope === "selected" && selected && (
                <span className="text-[11px] text-fox-faint font-mono truncate">{selected.workflow_name} · {selected.run_id.slice(0, 8)}</span>
              )}
              <span className="flex-1" />
              <div className="flex rounded-lg border border-fox-border overflow-hidden text-[11px] font-semibold" role="group" aria-label="Stats scope">
                {(["totals", "selected"] as const).map((s) => (
                  <button
                    key={s}
                    onClick={() => setStatsScope(s)}
                    disabled={s === "selected" && !selected}
                    title={s === "totals" ? "Aggregate across all sampled runs" : "Only the selected swarm — click a swarm row above or a circuit pad"}
                    className={`px-2.5 py-1 ${statsScope === s ? "bg-fox-accent text-black" : "bg-fox-alt text-fox-muted hover:text-fox-text"} disabled:opacity-40`}
                  >
                    {s === "totals" ? "Totals" : "Selected"}
                  </button>
                ))}
              </div>
              <span className="font-mono text-xs" style={{ color: LIME }}>{view.chip}</span>
            </header>

            <div className="mt-3 flex items-end gap-3 flex-wrap">
              <span className="text-4xl font-bold leading-none tabular-nums">{fmtTok(view.tokens)}</span>
              <span className="text-sm text-fox-muted pb-0.5">tokens est. · {view.sessionsLabel} · {view.events} events</span>
            </div>

            {/* status mix bar */}
            {view.sessions > 0 && (
              <div className="mt-3">
                <div className="flex h-2 rounded-full overflow-hidden bg-fox-high">
                  {Object.entries(view.byStatus).map(([st, c], i) => (
                    <div
                      key={st}
                      title={`${st}: ${c} (${Math.round((c / view.sessions) * 100)}%)`}
                      style={{
                        width: `${(c / view.sessions) * 100}%`,
                        background: st === "complete" ? TRACE : st === "denied" ? "#f2708a" : st === "killed" ? "#f5a623" : MODEL_COLORS[(i + 3) % MODEL_COLORS.length],
                      }}
                    />
                  ))}
                </div>
                <div className="mt-1 flex gap-3 text-[11px] text-fox-muted flex-wrap">
                  {Object.entries(view.byStatus).map(([st, c]) => (
                    <span key={st}>{st} {c} ({Math.round((c / view.sessions) * 100)}%)</span>
                  ))}
                </div>
              </div>
            )}

            {/* models */}
            <div className="mt-5">
              <div className="flex items-baseline text-xs text-fox-muted">
                <span className="flex-1 font-semibold text-fox-text text-sm">Models</span>
                <span className="w-16 text-right">tok/s</span>
                <span className="w-16 text-right">tokens</span>
                <span className="w-10 text-right">%</span>
              </div>
              {view.models.length === 0 && <p className="mt-2 text-xs text-fox-faint">no model-attributed node activity in this scope</p>}
              {view.models.slice(0, 8).map((m, i) => (
                <div key={m.model} className="flex items-baseline mt-1.5 text-sm">
                  <span className="w-2 h-2 rounded-full shrink-0 self-center mr-2" style={{ background: MODEL_COLORS[i % MODEL_COLORS.length] }} />
                  <span className="flex-1 min-w-0 truncate font-mono text-[13px]" title={m.model}>
                    {m.model} <span className="text-fox-faint">×{m.calls}</span>
                  </span>
                  <span className="w-16 text-right font-mono text-xs">{m.tok_s > 0 ? fmtRate(m.tok_s) : "—"}</span>
                  <span className="w-16 text-right font-mono text-xs">{fmtTok(m.tokens_est)}</span>
                  <span className="w-10 text-right font-mono text-xs text-fox-muted">{Math.round(m.pct)}</span>
                </div>
              ))}
              {view.modelsNote && <p className="mt-1 text-[10px] text-fox-faint">{view.modelsNote}</p>}
            </div>

            {/* speed */}
            <div className="mt-5">
              <div className="flex items-baseline flex-wrap gap-x-3">
                <span className="font-semibold text-sm">Speed</span>
                <span className="flex-1" />
                <span className="text-xs font-mono text-fox-muted">
                  now <span className="text-fox-text">{fmtRate(view.speedNow)}</span>{" "}
                  avg <span className="text-fox-text">{fmtRate(view.speedAvg)}</span>{" "}
                  max <span className="text-fox-text">{fmtRate(view.speedMax)}</span> tok/s
                </span>
              </div>
              <SpeedChart series={view.series} />
              {view.speedMax === 0 && (
                <p className="text-[11px] text-fox-faint -mt-1">
                  {statsScope === "selected"
                    ? "Flat here means this swarm's nodes were sub-second; LLM nodes with seconds of generation register speed."
                    : "Flat here means the sampled runs were sub-second mock nodes; real LLM runs (seconds of generation) register speed."}
                </p>
              )}
            </div>

            {/* time lanes */}
            <div className="mt-5">
              <div className="flex items-baseline flex-wrap gap-x-3">
                <span className="font-semibold text-sm">Time, {view.sessionsLabel}</span>
                <span className="flex-1" />
                <span className="text-xs font-mono text-fox-muted">wall clock <span className="text-fox-text">{fmtDur(view.wallSpan)}</span></span>
              </div>
              {lanes.sum > 0 ? (
                <>
                  <div className="mt-2 flex h-2.5 rounded-full overflow-hidden bg-fox-high">
                    {lanes.entries.map(([lane, secs]) => (
                      <div
                        key={lane}
                        title={`${lane}: ${fmtDur(secs)}`}
                        style={{ width: `${(secs / lanes.sum) * 100}%`, background: LANE_COLORS[lane] ?? "#8a8f98" }}
                      />
                    ))}
                  </div>
                  <div className="mt-1.5 flex gap-4 text-[11px] font-mono text-fox-muted flex-wrap">
                    {lanes.entries.map(([lane, secs]) => (
                      <span key={lane} className="flex items-center gap-1.5">
                        <span className="w-2 h-2 rounded-sm inline-block" style={{ background: LANE_COLORS[lane] ?? "#8a8f98" }} />
                        {lane} <span className="text-fox-text">{fmtDur(secs)}</span>
                      </span>
                    ))}
                  </div>
                </>
              ) : (
                <p className="mt-2 text-xs text-fox-faint">no inter-event gaps recorded in this scope (all sub-second)</p>
              )}
            </div>

            <p className="mt-5 text-[11px] text-fox-faint leading-relaxed">
              Token burn is estimated per event (chars/4, the same estimator used for wallet charging) because local
              Ollama and mock nodes expose no provider metering. Model attribution comes from each node&apos;s plan event;
              <span className="font-mono">tool-use</span> nodes ran tools/commands/mocks without an LLM call. Durations are first→last event per run/node.
            </p>
          </section>
        </div>
      )}
    </div>
  );
}
