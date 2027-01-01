import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { ShieldAlert, Check, X, Activity, History, Pause, Play, Brain, Minus, Plus, RotateCcw } from "lucide-react";
import type {
  AgentWorkflow, ApprovalRequest, RunEvent, Plane, WorkflowRunDetail, WorkflowRunSummary,
} from "../types";
import { api, type ReplaySession } from "../api";
import ReplayTimeline from "../components/ReplayTimeline";
import EgressAndReceiptPanel from "../components/EgressAndReceiptPanel";

const PLANE_COLORS: Record<Plane, string> = {
  thinking: "#b79ced",
  control: "#ffb43a",
  action: "#ff7a29",
  observation: "#8fbf6f",
};

type NodeStatus = "pending" | "running" | "waiting" | "done" | "denied";
const STATUS_COLORS: Record<NodeStatus, string> = {
  pending: "#8a7761",
  running: "#ff7a29",
  waiting: "#ffb43a",
  done: "#8fbf6f",
  denied: "#ff5347",
};

function statusOf(id: string, events: RunEvent[]): NodeStatus {
  let st: NodeStatus = "pending";
  for (const e of events) {
    if (e.node_id !== id) continue;
    if (e.kind === "trigger") st = "done";
    else if (e.kind === "approval_required") st = "waiting";
    else if (e.kind === "denied") st = "denied";
    else if (e.kind === "approved") st = "running";
    else if (e.kind === "output") st = "done";
    else if (e.kind === "execute" || e.kind === "plan") { if (st === "pending") st = "running"; }
  }
  return st;
}

/** DAG topology: nodes laid out by longest-path layers from the trigger.
 *  Rendered at natural (readable) size inside a scrollable viewport with
 *  zoom controls — tall/wide swarms (e.g. 100 agents) scroll/pan instead of
 *  being shrunk illegibly by aspect-fit into a fixed 320px height cap. */
function Topology({ workflow, events }: { workflow: AgentWorkflow; events: RunEvent[] }) {
  const [zoom, setZoom] = useState(1);
  useEffect(() => { setZoom(1); }, [workflow]);
  const clamp = (z: number) => Math.min(4, Math.max(0.5, Math.round(z * 100) / 100));
  const { pos, width, height } = useMemo(() => {
    const ids = ["trigger", ...workflow.nodes.map((n) => n.id)];
    const layer = new Map<string, number>(ids.map((id) => [id, id === "trigger" ? 0 : 1]));
    for (let iter = 0; iter < ids.length; iter++) {
      for (const e of workflow.edges) {
        const fromL = layer.get(e.from) ?? 0;
        if (fromL + 1 > (layer.get(e.to) ?? 1)) layer.set(e.to, fromL + 1);
      }
    }
    const byLayer = new Map<number, string[]>();
    for (const id of ids) {
      const l = layer.get(id) ?? 1;
      byLayer.set(l, [...(byLayer.get(l) ?? []), id]);
    }
    const pos = new Map<string, { x: number; y: number }>();
    let maxL = 0, maxW = 0;
    for (const [l, group] of byLayer) {
      maxL = Math.max(maxL, l);
      maxW = Math.max(maxW, group.length);
      group.forEach((id, i) => pos.set(id, { x: 24 + l * 250, y: 24 + i * 104 }));
    }
    return { pos, width: 60 + (maxL + 1) * 250, height: 48 + maxW * 104 };
  }, [workflow]);

  const W = 210, H = 64;
  const label = (id: string) =>
    id === "trigger" ? workflow.trigger.type : (workflow.nodes.find((n) => n.id === id)?.role ?? id);

  return (
    <div className="relative">
      <div className="absolute top-1 right-1 z-10 flex gap-1">
        <button onClick={() => setZoom((z) => clamp(z - 0.25))} title="Zoom out"
          className="bg-fox-alt border border-fox-border rounded px-1.5 py-1 hover:border-fox-accent"><Minus size={12} /></button>
        <span className="bg-fox-alt border border-fox-border rounded px-1.5 py-1 font-mono text-[11px] w-12 text-center">{Math.round(zoom * 100)}%</span>
        <button onClick={() => setZoom((z) => clamp(z + 0.25))} title="Zoom in"
          className="bg-fox-alt border border-fox-border rounded px-1.5 py-1 hover:border-fox-accent"><Plus size={12} /></button>
        <button onClick={() => setZoom(1)} title="Reset zoom (fit width)"
          className="bg-fox-alt border border-fox-border rounded px-1.5 py-1 hover:border-fox-accent"><RotateCcw size={12} /></button>
      </div>
      <div className="overflow-auto" style={{ maxHeight: "62vh" }} title="Scroll to pan · +/− to zoom">
        <div style={{ width: `${zoom * 100}%`, minWidth: "100%" }}>
          <svg viewBox={`0 0 ${width} ${height}`} preserveAspectRatio="xMidYMid meet" style={{ width: "100%", height: "auto", display: "block" }}>
      <defs>
        <marker id="topo-arrow" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto-start-reverse">
          <path d="M0,0 L10,5 L0,10 z" fill="#8a7761" />
        </marker>
      </defs>
      {workflow.edges.map((e, i) => {
        const a = pos.get(e.from), b = pos.get(e.to);
        if (!a || !b) return null;
        const x1 = a.x + W, y1 = a.y + H / 2, x2 = b.x, y2 = b.y + H / 2;
        return (
          <path key={i} d={`M${x1},${y1} C ${x1 + 40},${y1} ${x2 - 40},${y2} ${x2},${y2}`}
            fill="none" stroke="#8a7761" strokeWidth="1.6" markerEnd="url(#topo-arrow)" />
        );
      })}
      {[...pos.entries()].map(([id, p]) => {
        const st = statusOf(id, events);
        return (
          <g key={id}>
            <rect x={p.x} y={p.y} width={W} height={H} rx="10"
              style={{ fill: "rgb(var(--fox-alt))" }} stroke={STATUS_COLORS[st]} strokeWidth={st === "running" ? 2.4 : 1.4} />
            <text x={p.x + 14} y={p.y + 27} style={{ fill: "rgb(var(--fox-text))" }} fontSize="15" fontWeight="600">{id}</text>
            <text x={p.x + 14} y={p.y + 48} fill={STATUS_COLORS[st]} fontSize="12">
              {label(id)} · {st}
            </text>
          </g>
        );
      })}
          </svg>
        </div>
      </div>
    </div>
  );
}

interface Props {
  events: RunEvent[];
  approvals: ApprovalRequest[];
  onDecide: (id: string, decision: "approve" | "deny") => void;
  runId: string | null;
  workflow: AgentWorkflow;
  openReplaySignal?: number;
}

export default function LiveRunView({ events, approvals, onDecide, runId, workflow, openReplaySignal }: Props) {
  const [pastRuns, setPastRuns] = useState<WorkflowRunSummary[]>([]);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [detail, setDetail] = useState<WorkflowRunDetail | null>(null);
  const [planeFilter, setPlaneFilter] = useState<Plane | "all">("all");
  const [kindFilter, setKindFilter] = useState("all");
  const [query, setQuery] = useState("");
  const [frozen, setFrozen] = useState<RunEvent[] | null>(null);
  const [autoScroll, setAutoScroll] = useState(true);
  const [replayOpen, setReplayOpen] = useState(false);
  const [recordedSession, setRecordedSession] = useState<ReplaySession | null>(null);
  const [hudWallet, setHudWallet] = useState<{ spent: number; total: number; state: string } | null>(null);
  const [hudCritic, setHudCritic] = useState<{ score: number; verdict: string } | null>(null);
  const [now, setNow] = useState(() => Date.now());
  const listRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const t = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(t);
  }, []);

  const approvalAge = (ts: string): { label: string; overdue: boolean; warn: boolean } => {
    const s = Math.max(0, Math.floor((now - Date.parse(ts)) / 1000));
    const label = s < 60 ? `${s}s` : s < 3600 ? `${Math.floor(s / 60)}m ${s % 60}s` : `${Math.floor(s / 3600)}h ${Math.floor((s % 3600) / 60)}m`;
    return { label, overdue: s > 300, warn: s >= 60 && s <= 300 };
  };

  // Forensics nav entry asks us to open the replay scrubber (effect
  // after selectPast below auto-loads the latest past run).

  // Recorded replay manifest (model-router cache) when available.
  useEffect(() => {
    let alive = true;
    const target = detail?.run_id ?? runId;
    if (!target) { setRecordedSession(null); return; }
    api.aosReplay(target)
      .then((s) => { if (alive) setRecordedSession(s); })
      .catch(() => { if (alive) setRecordedSession(null); });
    return () => { alive = false; };
  }, [runId, detail?.run_id]);

  const loadRuns = useCallback(async () => {
    try {
      const r = await api.listRuns();
      setPastRuns(r.runs ?? []);
    } catch { /* agentd offline */ }
  }, []);

  useEffect(() => { void loadRuns(); }, [loadRuns, runId]);

  // Live execution HUD data: wallet burn + latest critic score for this run.
  useEffect(() => {
    let alive = true;
    const poll = async () => {
      try {
        const target = detail?.run_id ?? runId;
        const [w, c] = await Promise.all([api.wallets(), api.criticAssessments()]);
        if (!alive) return;
        const wallet = (w.wallets ?? []).find((x) => !target || x.owner === target || x.id === target);
        setHudWallet(wallet ? {
          spent: wallet.usage.inference_tokens,
          total: wallet.limits.inference_tokens,
          state: wallet.state,
        } : null);
        const mine = (c.assessments ?? []).filter((a) => !target || a.run_id === target);
        const last = mine[mine.length - 1];
        setHudCritic(last ? { score: last.risk_score, verdict: last.verdict } : null);
      } catch { /* HUD is additive; topology below still streams fine */ }
    };
    void poll();
    const t = setInterval(poll, 3000);
    return () => { alive = false; clearInterval(t); };
  }, [runId, detail?.run_id]);

  const selectPast = useCallback(async (id: string) => {
    setSelectedId(id);
    try {
      setDetail(await api.getRun(id));
    } catch {
      setDetail(null);
    }
  }, []);

  // Forensics signal: open replay; with no live events this session,
  // auto-load the most recent past run so the scrubber has content.
  // Deps include pastRuns/detail so the auto-select also fires when the
  // past-runs fetch lands after the click (mount race).
  useEffect(() => {
    if (!openReplaySignal || openReplaySignal <= 0) return;
    setReplayOpen(true);
    if (!detail && pastRuns.length && events.filter((e) => !runId || e.run_id === runId).length === 0) {
      void selectPast(pastRuns[0].run_id);
    }
  }, [openReplaySignal, pastRuns, detail, events, runId, selectPast]);

  const effectiveEvents = detail ? detail.events : events.filter((e) => !runId || e.run_id === runId);
  const effectiveWorkflow = detail?.workflow ?? workflow;

  // Event-synthesized replay session (fallback when nothing was recorded).
  const synthesizedSession = useMemo<ReplaySession>(() => ({
    session_id: detail?.run_id ?? runId ?? "live",
    workflow_name: detail?.workflow_name ?? workflow.metadata.name,
    total_steps: effectiveEvents.length,
    total_tokens: hudWallet?.spent ?? 0,
    total_duration_ms: effectiveEvents.length > 1
      ? Math.max(0, Date.parse(effectiveEvents[effectiveEvents.length - 1].ts) - Date.parse(effectiveEvents[0].ts))
      : 0,
    kill_reason: null,
    steps: effectiveEvents.map((e, i) => ({
      step_id: i,
      timestamp: Date.parse(e.ts) / 1000 || 0,
      node_id: e.node_id,
      node_type: e.kind,
      action: e.kind,
      llm_request_hash: "",
      llm_response_preview: e.message.slice(0, 300),
      duration_ms: i + 1 < effectiveEvents.length
        ? Math.max(0, Date.parse(effectiveEvents[i + 1].ts) - Date.parse(e.ts))
        : 0,
      token_cost: 0,
    })),
  }), [effectiveEvents, detail, runId, workflow.metadata.name, hudWallet]);

  const kinds = useMemo(
    () => [...new Set(effectiveEvents.map((e) => e.kind))].sort(),
    [effectiveEvents],
  );
  const filteredEvents = useMemo(() => {
    const q = query.trim().toLowerCase();
    return effectiveEvents.filter((e) =>
      (planeFilter === "all" || e.plane === planeFilter) &&
      (kindFilter === "all" || e.kind === kindFilter) &&
      (!q || e.message.toLowerCase().includes(q) || e.node_id.toLowerCase().includes(q)));
  }, [effectiveEvents, planeFilter, kindFilter, query]);
  const displayEvents = frozen ?? filteredEvents;
  const eventsPerMin = useMemo(() => {
    if (effectiveEvents.length === 0) return 0;
    const tmax = Math.max(...effectiveEvents.map((e) => Date.parse(e.ts) || 0));
    if (!tmax) return 0;
    return effectiveEvents.filter((e) => tmax - (Date.parse(e.ts) || 0) < 60000).length;
  }, [effectiveEvents]);

  useEffect(() => {
    const el = listRef.current;
    if (el && autoScroll && !frozen) el.scrollTop = el.scrollHeight;
  }, [displayEvents, autoScroll, frozen]);

  const nodeDurations = useMemo(() => {
    const span = new Map<string, { first: number; last: number }>();
    for (const e of effectiveEvents) {
      const t = Date.parse(e.ts);
      if (Number.isNaN(t)) continue;
      const cur = span.get(e.node_id);
      if (!cur) span.set(e.node_id, { first: t, last: t });
      else {
        cur.first = Math.min(cur.first, t);
        cur.last = Math.max(cur.last, t);
      }
    }
    return [...span.entries()]
      .map(([id, s]) => ({ id, secs: (s.last - s.first) / 1000 }))
      .sort((a, b) => b.secs - a.secs);
  }, [effectiveEvents]);
  const maxDur = Math.max(1, ...nodeDurations.map((d) => d.secs));
  const pending = approvals.filter((a) => a.status === "pending");
  const latestByNode = new Map<string, RunEvent>();
  for (const e of effectiveEvents) latestByNode.set(e.node_id, e);
  const thinkingEvents = effectiveEvents.filter((e) => e.plane === "thinking");

  return (
    <div className="flex h-full">
      <div className="flex-1 flex flex-col min-w-0">
        <div className="px-4 py-2 border-b border-fox-border bg-fox-surface flex items-center gap-3 flex-wrap">
          <Activity size={16} className="text-fox-accent" />
          <span className="font-semibold text-sm">
            {detail
              ? `Replay: ${detail.workflow_name} (${detail.status})`
              : runId
                ? `Run ${runId.slice(0, 8)}…`
                : "No active run — press Run in the Canvas"}
          </span>
          {detail && (
            <button onClick={() => { setDetail(null); setSelectedId(null); }}
              className="text-xs bg-fox-alt border border-fox-border rounded px-2 py-0.5 hover:bg-fox-high">
              back to live
            </button>
          )}
          <span className="flex-1" />
          {(Object.entries(PLANE_COLORS) as [Plane, string][]).map(([plane, color]) => (
            <span key={plane} className="flex items-center gap-1 text-xs text-fox-muted">
              <span className="w-2 h-2 rounded-full" style={{ background: color }} /> {plane}
            </span>
          ))}
        </div>

        {effectiveEvents.length > 0 && (
          <div className="px-4 py-2 border-b border-fox-border bg-fox-surface flex items-center gap-4 flex-wrap text-xs">
            <span className="rounded-full px-2.5 py-1 border font-bold uppercase tracking-wide"
              style={{
                color: pending.length > 0 ? "#ffb43a" : "#8fbf6f",
                borderColor: pending.length > 0 ? "#ffb43a" : "#8fbf6f",
                background: pending.length > 0 ? "rgba(255,180,58,.12)" : "rgba(143,191,111,.12)",
              }}>
              {pending.length > 0 ? "paused — HITL awaiting decision" : detail ? `replay · ${detail.status}` : "running"}
            </span>
            <span className="font-mono text-fox-muted">
              elapsed{" "}
              <strong className="text-fox-amber">
                {(() => {
                  const t0 = Date.parse(effectiveEvents[0].ts);
                  const s = Number.isNaN(t0) ? 0 : Math.max(0, Math.floor((now - t0) / 1000));
                  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
                })()}
              </strong>
            </span>
            <span className="flex items-center gap-2 font-mono text-fox-muted">
              token burn
              {hudWallet ? (
                <>
                  <span className="w-28 h-1.5 bg-fox-alt rounded overflow-hidden inline-block">
                    <span className="block h-full" style={{
                      width: `${Math.min(100, (100 * hudWallet.spent) / Math.max(1, hudWallet.total))}%`,
                      background: hudWallet.spent / Math.max(1, hudWallet.total) > 0.8 ? "#ff5347" : "#ff7a29",
                    }} />
                  </span>
                  <strong className="text-fox-amber">{hudWallet.spent}/{hudWallet.total}</strong>
                  <span>({hudWallet.state})</span>
                </>
              ) : <span className="text-fox-faint">no wallet for this run</span>}
            </span>
            <span className="font-mono text-fox-muted">
              critic{" "}
              {hudCritic ? (
                <strong style={{ color: hudCritic.score >= 70 ? "#ff5347" : hudCritic.score >= 40 ? "#ffb43a" : "#8fbf6f" }}>
                  {hudCritic.score}/100 · {hudCritic.verdict}
                </strong>
              ) : <span className="text-fox-faint">no assessment yet</span>}
            </span>
            <button onClick={() => setReplayOpen(!replayOpen)}
              className={`flex items-center gap-1 rounded px-2 py-1 border text-xs font-semibold ${
                replayOpen ? "bg-fox-accent text-black border-fox-accent" : "bg-fox-alt border-fox-border hover:bg-fox-high"}`}>
              🕰 Replay
            </button>
            <span className="ml-auto text-fox-faint font-mono" title="Change-detected snapshot stream from fox-agentd">
              /sse/execution/{(detail?.run_id ?? runId ?? "")}
            </span>
          </div>
        )}

        {replayOpen && (effectiveEvents.length > 0 ? (
          <div className="px-4 py-2 border-b border-fox-border">
            <ReplayTimeline session={recordedSession ?? synthesizedSession} />
          </div>
        ) : (
          <div className="px-4 py-2 border-b border-fox-border">
            <div className="bg-fox-surface border border-fox-border rounded-lg p-4 text-sm text-fox-faint">
              <History size={15} className="inline mr-2 text-fox-amber" />
              No run loaded yet — pick a past run on the right →, or start one from the Canvas (Run), then reopen Forensics.
            </div>
          </div>
        ))}

        <div className="px-4 py-2 border-b border-fox-border bg-fox-ink/40">
          <Topology workflow={effectiveWorkflow} events={effectiveEvents} />
        </div>

        {/* Thinking plane: one plan event per node (role+model routing).
            Dev runner emits metadata only — no raw reasoning text. */}
        <div className="px-4 py-2 border-b border-fox-border" style={{ background: "rgba(183,156,237,.07)" }}>
          <div className="flex items-center gap-2 mb-1.5 flex-wrap">
            <Brain size={14} style={{ color: PLANE_COLORS.thinking }} />
            <h3 className="text-[11px] font-semibold uppercase tracking-wide" style={{ color: PLANE_COLORS.thinking }}>
              Thinking plane
            </h3>
            <span className="text-[11px] font-mono text-fox-muted">
              {thinkingEvents.length} plan event{thinkingEvents.length === 1 ? "" : "s"}
            </span>
            <span className="flex-1" />
            <span className="text-[11px] text-fox-faint">per-node role + model routing · use the “thinking” filter below to isolate in the stream</span>
          </div>
          {thinkingEvents.length === 0 ? (
            <p className="text-xs text-fox-faint">
              No thinking events yet — start a run from the Canvas (Run) and each node's plan event appears here.
            </p>
          ) : (
            <div className="flex gap-1.5 flex-wrap">
              {thinkingEvents.map((e, i) => (
                <span key={i} className="text-[11px] bg-fox-alt border rounded-full px-2 py-0.5 font-mono"
                  style={{ borderColor: PLANE_COLORS.thinking }} title={`${e.node_id} · ${e.ts}`}>
                  <strong style={{ color: PLANE_COLORS.thinking }}>{e.node_id}</strong>{" "}
                  <span className="text-fox-text">{e.message}</span>{" "}
                  <span className="text-fox-faint">{e.ts.slice(11, 19)}</span>
                </span>
              ))}
            </div>
          )}
        </div>

        {(detail?.run_id ?? runId) && (
          <EgressAndReceiptPanel
            runId={(detail?.run_id ?? runId)!}
            runStatus={detail ? detail.status : effectiveEvents.some((e) => e.kind === "run_complete") ? "complete" : effectiveEvents.some((e) => e.kind === "run_denied") ? "denied" : "running"}
            events={effectiveEvents}
          />
        )}

        {nodeDurations.length > 0 && (
          <div className="px-4 py-2 border-b border-fox-border space-y-1">
            <div className="text-[11px] text-fox-muted uppercase tracking-wide">node durations (first→last event)</div>
            {nodeDurations.map((d) => (
              <div key={d.id} className="flex items-center gap-2 text-[11px] font-mono">
                <span className="w-28 shrink-0 truncate text-fox-amber">{d.id}</span>
                <div className="flex-1 h-2.5 bg-fox-alt border border-fox-border rounded overflow-hidden">
                  <div className="h-full" style={{ width: `${Math.max(2, (d.secs / maxDur) * 100)}%`, background: "#ff7a29" }} />
                </div>
                <span className="w-16 shrink-0 text-right text-fox-muted">{d.secs < 1 ? `${Math.round(d.secs * 1000)}ms` : `${d.secs.toFixed(1)}s`}</span>
              </div>
            ))}
          </div>
        )}

        <div className="px-4 py-2 flex gap-2 flex-wrap border-b border-fox-border">
          {[...latestByNode.entries()].map(([node, ev]) => (
            <span key={node} className="text-xs bg-fox-alt border border-fox-border rounded-full px-2 py-1">
              <span className="font-semibold">{node}</span>{" "}
              <span style={{ color: PLANE_COLORS[ev.plane] }}>{ev.plane}</span> · {ev.kind}
            </span>
          ))}
          {latestByNode.size === 0 && <span className="text-xs text-fox-faint">node states appear here as events stream in (SSE /api/runs/stream)</span>}
        </div>

        <div className="px-4 py-2 flex gap-2 flex-wrap items-center border-b border-fox-border">
          {(["all", "thinking", "control", "action", "observation"] as const).map((p) => (
            <button key={p} onClick={() => setPlaneFilter(p)}
              className={`text-[11px] rounded-full px-2 py-0.5 border ${
                planeFilter === p ? "bg-fox-accent text-black font-semibold border-fox-accent" : "bg-fox-alt border-fox-border hover:bg-fox-high"}`}>
              {p === "all" ? "all planes" : p}
            </button>
          ))}
          <select value={kindFilter} onChange={(e) => setKindFilter(e.target.value)}
            className="bg-fox-alt border border-fox-border rounded px-2 py-1 text-xs text-fox-text">
            <option value="all">all kinds</option>
            {kinds.map((k) => <option key={k} value={k}>{k}</option>)}
          </select>
          <input value={query} onChange={(e) => setQuery(e.target.value)} placeholder="search message/node…"
            className="bg-fox-alt border border-fox-border rounded px-2 py-1 text-xs text-fox-text w-44" />
          <button onClick={() => setFrozen((f) => (f ? null : filteredEvents))}
            className="flex items-center gap-1 text-xs bg-fox-alt border border-fox-border rounded px-2 py-1 hover:bg-fox-high">
            {frozen ? <Play size={12} /> : <Pause size={12} />} {frozen ? "resume" : "pause"}
          </button>
          <label className="text-[11px] text-fox-muted flex items-center gap-1">
            <input type="checkbox" checked={autoScroll} onChange={(e) => setAutoScroll(e.target.checked)} /> autoscroll
          </label>
          <span className="text-[11px] text-fox-faint font-mono">
            {displayEvents.length}/{effectiveEvents.length} events · ~{eventsPerMin}/min{frozen ? " · frozen" : ""}
          </span>
        </div>

        <div ref={listRef} className="flex-1 overflow-y-auto p-4 space-y-1 font-mono text-xs">
          {effectiveEvents.length === 0 && (
            <p className="text-fox-faint">Waiting for SwarmCollector plane events…</p>
          )}
          {displayEvents.length === 0 && effectiveEvents.length > 0 && (
            <p className="text-fox-faint">No events match the current filters.</p>
          )}
          {displayEvents.map((e, i) => (
            <div key={i} className="flex gap-2">
              <span className="text-fox-faint shrink-0">{e.ts.slice(11, 19)}</span>
              <span className="shrink-0 w-24" style={{ color: PLANE_COLORS[e.plane] }}>{e.plane}</span>
              <span className="shrink-0 w-28 text-fox-amber">{e.node_id}</span>
              <span className="shrink-0 w-24 text-fox-muted">{e.kind}</span>
              <span className="text-fox-text break-all">{e.message}</span>
            </div>
          ))}
        </div>
      </div>

      <aside className="w-72 shrink-0 border-l border-fox-border flex flex-col min-h-0">
        {pending.length > 0 && (
          <div className="border-b-2 border-fox-amber bg-fox-surface p-3">
            <h3 className="flex items-center gap-2 font-semibold text-fox-amber text-sm">
              <ShieldAlert size={16} /> HITL Approval Drawer
            </h3>
            {pending.map((a) => (
              <div key={a.id} className="mt-3 bg-fox-alt border border-fox-border rounded-lg p-3">
                <div className="text-sm font-semibold">{a.node_id} → {a.action}</div>
                <p className="text-xs text-fox-muted mt-1">{a.detail}</p>
                <p className="text-[11px] mt-1 font-mono" style={{
                  color: approvalAge(a.ts).overdue ? "#ff5347" : approvalAge(a.ts).warn ? "#ffb43a" : "#8a7761",
                  fontWeight: approvalAge(a.ts).overdue ? 700 : undefined,
                }}>
                  {a.id.slice(0, 8)} · waiting {approvalAge(a.ts).label}
                  {approvalAge(a.ts).overdue ? " · OVERDUE" : ""}
                </p>
                <div className="flex gap-2 mt-3">
                  <button onClick={() => onDecide(a.id, "approve")}
                    className="flex items-center gap-1 text-xs bg-fox-accent text-black font-semibold rounded px-3 py-1.5 hover:bg-fox-amber">
                    <Check size={12} /> Approve once
                  </button>
                  <button onClick={() => onDecide(a.id, "deny")}
                    className="flex items-center gap-1 text-xs bg-fox-danger text-white font-semibold rounded px-3 py-1.5">
                    <X size={12} /> Deny
                  </button>
                </div>
              </div>
            ))}
          </div>
        )}
        <div className="p-3 overflow-y-auto">
          <h3 className="flex items-center gap-2 font-semibold text-sm mb-2">
            <History size={14} className="text-fox-accent" /> Past runs
          </h3>
          {pastRuns.length === 0 && (
            <p className="text-xs text-fox-faint">No runs yet this session — history resets when fox-agentd restarts.</p>
          )}
          {pastRuns.map((r) => (
            <button key={r.run_id} onClick={() => void selectPast(r.run_id)}
              className={`w-full text-left text-xs rounded px-2 py-1.5 mb-1 border ${
                selectedId === r.run_id ? "border-fox-accent bg-fox-alt" : "border-transparent hover:bg-fox-alt"}`}>
              <span className="font-semibold">{r.workflow_name}</span>{" "}
              <span style={{ color: r.status === "complete" ? "#8fbf6f" : r.status === "denied" ? "#ff5347" : "#ffb43a" }}>
                {r.status}
              </span>
              <span className="block text-fox-faint font-mono mt-0.5">
                {r.run_id.slice(0, 8)} · {r.started_at.slice(11, 19)} · {r.event_count} events
              </span>
            </button>
          ))}
        </div>
      </aside>
    </div>
  );
}
