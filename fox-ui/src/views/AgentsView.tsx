import { useCallback, useEffect, useRef, useState } from "react";
import { Bot, Brain, History, OctagonX, RefreshCw, Search } from "lucide-react";
import { api, type ComputeWallet, type CriticAssessment } from "../api";
import type { ApprovalRequest, EvalRunRecord, RunEvent, WorkflowRunDetail, WorkflowRunSummary } from "../types";
import { deriveAgents, STATE_COLORS, STATE_GLYPH, type AgentSummary } from "../agentModel";

/**
 * 🤖 Agent Registry + Citizen Card (Ember Den §4.2–4.3).
 * Agents are citizens: identity, vitals, lineage, recent activity, and
 * guardian actions (hold-to-confirm kill — the gravity well).
 */
export default function AgentsView({
  initialAgentId,
  onOpenMemory,
  onOpenForensics,
}: {
  initialAgentId?: string | null;
  onOpenMemory: (spiffeId: string) => void;
  onOpenForensics: () => void;
}) {
  const [wallets, setWallets] = useState<ComputeWallet[]>([]);
  const [runs, setRuns] = useState<WorkflowRunSummary[]>([]);
  const [approvals, setApprovals] = useState<ApprovalRequest[]>([]);
  const [assessments, setAssessments] = useState<CriticAssessment[]>([]);
  const [evalRuns, setEvalRuns] = useState<EvalRunRecord[]>([]);
  const [query, setQuery] = useState("");
  const [selectedId, setSelectedId] = useState<string | null>(initialAgentId ?? null);
  const [detail, setDetail] = useState<WorkflowRunDetail | null>(null);
  const [error, setError] = useState("");
  const [holdPct, setHoldPct] = useState(0);
  const holdTimer = useRef<number | null>(null);

  const refresh = useCallback(async () => {
    try {
      const [w, r, ap, crit, ev] = await Promise.all([
        api.wallets(), api.listRuns(), api.listApprovals(), api.criticAssessments(),
        api.evalRuns().catch(() => ({ runs: [] as EvalRunRecord[] })),
      ]);
      setWallets(w.wallets ?? []); setRuns(r.runs ?? []);
      setApprovals(ap.approvals ?? []); setAssessments(crit.assessments ?? []);
      setEvalRuns(ev.runs ?? []);
      setError("");
    } catch (e) { setError(String(e)); }
  }, []);

  useEffect(() => {
    void refresh();
    const t = setInterval(() => void refresh(), 5000);
    return () => clearInterval(t);
  }, [refresh]);

  useEffect(() => {
    if (initialAgentId) setSelectedId(initialAgentId);
  }, [initialAgentId]);

  const agents = deriveAgents(wallets, runs, approvals, assessments);
  const filtered = agents.filter((a) => {
    const q = query.trim().toLowerCase();
    return !q || a.label.toLowerCase().includes(q) || a.id.toLowerCase().includes(q) || a.spiffeId.includes(q);
  });
  const selected: AgentSummary | null = agents.find((a) => a.id === selectedId) ?? null;

  const loadDetail = useCallback(async (runId: string) => {
    try { setDetail(await api.getRun(runId)); } catch { setDetail(null); }
  }, []);

  useEffect(() => {
    if (selected?.run?.run_id) void loadDetail(selected.run.run_id);
    else setDetail(null);
  }, [selected?.run?.run_id, loadDetail]);

  const startHold = () => {
    const started = Date.now();
    holdTimer.current = window.setInterval(() => {
      const pct = Math.min(100, ((Date.now() - started) / 1200) * 100);
      setHoldPct(pct);
      if (pct >= 100) {
        cancelHold();
        void killSelected();
      }
    }, 40);
  };
  const cancelHold = () => {
    if (holdTimer.current) window.clearInterval(holdTimer.current);
    holdTimer.current = null;
    setHoldPct(0);
  };

  const killSelected = async () => {
    if (!selected) return;
    try {
      await api.killSwitch({
        target: { kind: "run", run_id: selected.id },
        trigger: "operator_api",
        reason: `guardian hold-to-confirm kill from Agent Registry (${selected.label})`,
      });
      await refresh();
    } catch (e) { setError(String(e)); }
  };

  const bar = (label: string, value: number, max: number, suffix = "") => {
    const pct = max > 0 ? Math.min(100, (100 * value) / max) : 0;
    return (
      <div className="flex items-center gap-2 text-xs font-mono">
        <span className="w-14 text-fox-muted">{label}</span>
        <div className="flex-1 h-2 bg-fox-alt rounded overflow-hidden">
          <div className="h-full" style={{ width: `${pct}%`, background: pct > 85 ? "#ef4444" : "#ff7a29" }} />
        </div>
        <span className="w-24 text-right text-fox-muted">{value.toLocaleString()}/{max.toLocaleString()}{suffix}</span>
      </div>
    );
  };

  return (
    <div className="p-4 overflow-y-auto h-full space-y-4">
      <div className="flex items-center gap-3 flex-wrap">
        <h2 className="font-semibold text-lg flex items-center gap-2"><Bot size={18} className="text-fox-accent" /> Agents</h2>
        <span className="text-xs text-fox-muted">every agent is a citizen — click one to meet them</span>
        <div className="ml-auto flex items-center gap-2">
          <Search size={14} className="text-fox-faint" />
          <input value={query} onChange={(e) => setQuery(e.target.value)} placeholder="Search agents…"
            className="bg-fox-alt border border-fox-border rounded px-2 py-1.5 text-sm w-56" />
          <button onClick={() => void refresh()} className="flex items-center gap-1 text-xs bg-fox-alt border border-fox-border rounded px-2 py-1.5 hover:bg-fox-high">
            <RefreshCw size={12} /> Refresh
          </button>
        </div>
      </div>
      {error && <p className="text-fox-danger text-sm">{error}</p>}

      {filtered.length === 0 ? (
        <div className="text-center py-16 space-y-2">
          <div className="text-4xl">🦊</div>
          <p className="text-fox-muted">No agents have been born yet — runs and wallets will appear here as citizens.</p>
        </div>
      ) : (
        <div className="grid lg:grid-cols-[1fr_420px] gap-4 items-start">
          <div className="space-y-2">
            {filtered.map((a) => (
              <button key={a.id} onClick={() => setSelectedId(a.id)}
                className={`w-full text-left bg-fox-surface border rounded-xl p-3 transition-colors ${
                  selectedId === a.id ? "border-fox-accent" : "border-fox-border hover:border-fox-high"}`}>
                <div className="flex items-center gap-2 flex-wrap">
                  <span className="fox-breath inline-block" style={{ color: STATE_COLORS[a.state] }}>
                    {STATE_GLYPH[a.state]}
                  </span>
                  <span className="font-semibold font-mono">{a.label}</span>
                  <span className="text-xs text-fox-faint font-mono">{a.spiffeId}</span>
                  <span className="ml-auto text-xs" style={{ color: STATE_COLORS[a.state] }}>{a.stateLabel}</span>
                </div>
                <div className="text-xs text-fox-muted mt-1 font-mono flex gap-3 flex-wrap">
                  {a.wallet && <span>wallet {a.wallet.id} · {a.wallet.state}</span>}
                  {a.run && <span>run {a.run.run_id.slice(0, 8)}… · {a.run.status} · {a.run.event_count} events</span>}
                  {a.pendingApprovals > 0 && <span className="text-fox-warn">⚠ awaiting HITL approval</span>}
                  {a.criticScore != null && <span>critic {a.criticScore}/100</span>}
                </div>
              </button>
            ))}
          </div>

          {selected && (
            <div className="bg-fox-surface border border-fox-accent rounded-xl p-4 space-y-4 lg:sticky lg:top-4">
              <div>
                <div className="flex items-center gap-2">
                  <span className="fox-breath text-xl" style={{ color: STATE_COLORS[selected.state] }}>{STATE_GLYPH[selected.state]}</span>
                  <span className="font-bold text-lg font-mono">{selected.label}</span>
                </div>
                <div className="text-xs font-mono text-fox-muted mt-1">{selected.spiffeId}</div>
                <div className="text-xs text-fox-muted mt-0.5">
                  {selected.run ? `born ${selected.run.started_at} · status ${selected.run.status}` : "wallet citizen (no run yet)"}
                  {" · "}status: <strong style={{ color: STATE_COLORS[selected.state] }}>{selected.stateLabel}</strong>
                </div>
              </div>

              <div className="space-y-1.5">
                <div className="text-xs font-semibold text-fox-muted uppercase tracking-wide">Live vitals</div>
                {selected.wallet ? (
                  <>
                    {bar("TOKENS", selected.wallet.usage.inference_tokens, selected.wallet.limits.inference_tokens)}
                    {bar("STEPS", selected.wallet.usage.steps, selected.wallet.limits.steps)}
                    {bar("MEM-S", selected.wallet.usage.memory_mb_seconds, selected.wallet.limits.memory_seconds)}
                    <div className="text-xs text-fox-muted font-mono">
                      wallet {selected.wallet.id} · {selected.wallet.priority} · {selected.wallet.limits.cpu_quota_pct}% CPU · {selected.wallet.limits.memory_max_mb}MB RAM
                      {selected.wallet.suspend_reason ? ` · ${selected.wallet.suspend_reason}` : ""}
                    </div>
                  </>
                ) : <p className="text-xs text-fox-faint">No compute wallet bound to this agent.</p>}
                <div className="text-xs font-mono text-fox-muted">
                  Framework eval (latest): {evalRuns.length > 0 ? (
                    <span style={{ color: evalRuns[0].ok ? "#8fbf6f" : "#ffb43a" }}>
                      {evalRuns[0].kind}{evalRuns[0].level ? ` ${evalRuns[0].level}` : ""}
                      {evalRuns[0].ok != null ? (evalRuns[0].ok ? " ✓" : " ✗") : ""}
                      {evalRuns[0].summary?.pass_pct != null ? ` · ${evalRuns[0].summary.pass_pct}% pass` : ""}
                    </span>
                  ) : <span className="text-fox-faint">no eval runs yet — run one from Agent Evals</span>}
                </div>
                <div className="text-xs font-mono">
                  Critic: {selected.criticScore != null ? (
                    <strong style={{ color: selected.criticScore >= 85 ? "#ef4444" : selected.criticScore >= 60 ? "#fbbf24" : "#4ade80" }}>
                      {selected.criticScore}/100 · {selected.criticVerdict}
                    </strong>) : <span className="text-fox-faint">no assessment yet</span>}
                </div>
              </div>

              {detail && (
                <div>
                  <div className="text-xs font-semibold text-fox-muted uppercase tracking-wide mb-1">🧬 Lineage (workflow nodes)</div>
                  <div className="flex gap-1 flex-wrap items-center text-xs font-mono">
                    <span className="bg-fox-alt border border-fox-border rounded px-2 py-1">trigger</span>
                    {detail.workflow.nodes.map((n) => (
                      <span key={n.id} className="flex items-center gap-1">
                        <span className="text-fox-faint">→</span>
                        <span className="bg-fox-alt border border-fox-border rounded px-2 py-1">{n.id}<span className="text-fox-faint"> ({n.type})</span></span>
                      </span>
                    ))}
                  </div>
                  <div className="text-xs font-semibold text-fox-muted uppercase tracking-wide mt-3 mb-1">📜 Recent activity</div>
                  <div className="space-y-1 max-h-44 overflow-y-auto">
                    {[...detail.events].reverse().slice(0, 10).map((e: RunEvent, i: number) => (
                      <div key={i} className="text-xs font-mono border-t border-fox-border pt-1">
                        <span className="text-fox-faint">{e.ts.slice(11, 19)}</span>{" "}
                        <span className="text-fox-amber">{e.node_id}</span> · {e.kind} — {e.message}
                      </div>
                    ))}
                    {detail.events.length === 0 && <p className="text-xs text-fox-faint">No events recorded.</p>}
                  </div>
                </div>
              )}

              <div>
                <div className="text-xs font-semibold text-fox-muted uppercase tracking-wide mb-2">⚡ Guardian actions</div>
                <div className="flex gap-2 flex-wrap">
                  <button onClick={() => onOpenMemory(selected.spiffeId)}
                    className="flex items-center gap-1 text-xs bg-fox-alt border border-fox-border rounded px-3 py-2 hover:bg-fox-high">
                    <Brain size={13} className="text-fox-violet" /> Inspect Memory
                  </button>
                  <button onClick={onOpenForensics}
                    className="flex items-center gap-1 text-xs bg-fox-alt border border-fox-border rounded px-3 py-2 hover:bg-fox-high">
                    <History size={13} /> Replay
                  </button>
                  <button
                    onPointerDown={startHold} onPointerUp={cancelHold} onPointerLeave={cancelHold}
                    className="relative overflow-hidden flex items-center gap-1 text-xs font-bold text-white rounded px-3 py-2 select-none"
                    style={{ background: "#8f2018" }} title="Press and hold to confirm kill">
                    <span className="absolute inset-y-0 left-0 bg-fox-danger/60" style={{ width: `${holdPct}%` }} />
                    <OctagonX size={13} className="relative" />
                    <span className="relative">{holdPct > 0 ? `Hold… ${Math.round(holdPct)}%` : "Hold to Kill"}</span>
                  </button>
                </div>
                <p className="text-[11px] text-fox-faint mt-1">Kill is a gravity well: press and hold for 1.2s to confirm. Replay opens the time-travel scrubber for this run.</p>
              </div>
            </div>
          )}
        </div>
      )}
    </div>
  );
}
