import { useCallback, useEffect, useState } from "react";
import { Bot, Bell, ShieldCheck, Wallet, RefreshCw } from "lucide-react";
import { api, type AosTrust, type ComputeWallet, type CriticAssessment } from "../api";
import type { ApprovalRequest, WorkflowRunSummary } from "../types";
import { deriveAgents, STATE_COLORS, STATE_GLYPH } from "../agentModel";

/**
 * 🏠 The Den — fleet overview ("Is my swarm healthy?").
 * Cards answer one question each; the attention panel lists exactly what
 * needs the operator now. Constellation click drills into the registry.
 */
export default function DenView({
  onOpenAgent,
  onOpenLive,
}: {
  onOpenAgent: (agentId: string) => void;
  onOpenLive: () => void;
}) {
  const [wallets, setWallets] = useState<ComputeWallet[]>([]);
  const [runs, setRuns] = useState<WorkflowRunSummary[]>([]);
  const [approvals, setApprovals] = useState<ApprovalRequest[]>([]);
  const [assessments, setAssessments] = useState<CriticAssessment[]>([]);
  const [trust, setTrust] = useState<AosTrust | null>(null);
  const [ledger, setLedger] = useState<{ count: number; verified: boolean } | null>(null);
  const [error, setError] = useState("");
  const [agentdOk, setAgentdOk] = useState(false);

  const refresh = useCallback(async () => {
    try {
      const [w, r, ap, crit, tr, led] = await Promise.all([
        api.wallets(), api.listRuns(), api.listApprovals(),
        api.criticAssessments(), api.aosTrust().catch(() => null), api.aosLedger().catch(() => null),
      ]);
      setWallets(w.wallets ?? []);
      setRuns(r.runs ?? []);
      setApprovals(ap.approvals ?? []);
      setAssessments(crit.assessments ?? []);
      setTrust(tr);
      setLedger(led ? { count: led.count, verified: led.verified } : null);
      setAgentdOk(true);
      setError("");
    } catch (e) {
      setAgentdOk(false);
      setError(`Den offline — fox-agentd (:5171) unreachable: ${String(e)}`);
    }
  }, []);

  useEffect(() => {
    void refresh();
    const t = setInterval(() => void refresh(), 5000);
    return () => clearInterval(t);
  }, [refresh]);

  const agents = deriveAgents(wallets, runs, approvals, assessments);
  const healthy = agents.filter((a) => a.state === "healthy").length;
  const hitl = agents.filter((a) => a.state === "hitl").length;
  const killed = agents.filter((a) => a.state === "killed").length;
  const burnSpent = wallets.reduce((s, w) => s + w.usage.inference_tokens, 0);
  const burnTotal = wallets.reduce((s, w) => s + w.limits.inference_tokens, 0);
  const burnPct = burnTotal > 0 ? (100 * burnSpent) / burnTotal : 0;

  const attention: { level: string; text: string; agentId: string }[] = [];
  for (const a of approvals.filter((x) => x.status === "pending")) {
    attention.push({ level: "#fbbf24", text: `${a.run_id.slice(0, 12)}… HITL: ${a.action} on ${a.node_id}`, agentId: a.run_id });
  }
  for (const a of agents) {
    if (a.state === "killed") attention.push({ level: "#ef4444", text: `${a.label} killed (${a.stateLabel})`, agentId: a.id });
    else if ((a.criticScore ?? 0) >= 85) attention.push({ level: "#ef4444", text: `${a.label} critic ${a.criticScore}/100 (${a.criticVerdict})`, agentId: a.id });
    else if (a.wallet && a.wallet.limits.inference_tokens > 0
      && a.wallet.usage.inference_tokens / a.wallet.limits.inference_tokens > 0.8) {
      attention.push({ level: "#ffb43a", text: `${a.label} budget ${Math.round(100 * a.wallet.usage.inference_tokens / a.wallet.limits.inference_tokens)}% consumed`, agentId: a.id });
    }
  }

  const now = new Date();
  const greetingHour = now.getHours();
  const greeting = greetingHour < 12 ? "Good morning" : greetingHour < 18 ? "Good afternoon" : "Good evening";
  const dateStr = now.toLocaleDateString(undefined, { weekday: "long", month: "long", day: "numeric", year: "numeric" });

  return (
    <div className="p-4 overflow-y-auto h-full space-y-4">
      <div className="flex items-center gap-3 flex-wrap">
        <h2 className="font-semibold text-lg">🦊 {greeting}, guardian. <span className="text-sm text-fox-muted font-normal">{dateStr}</span></h2>
        <span className="text-xs rounded px-2 py-1 bg-fox-alt border border-fox-border">
          agentd: <strong style={{ color: agentdOk ? "#4ade80" : "#ef4444" }}>{agentdOk ? "online" : "offline"}</strong>
        </span>
        <button onClick={() => void refresh()} className="flex items-center gap-1 text-xs bg-fox-alt border border-fox-border rounded px-2 py-1 hover:bg-fox-high ml-auto">
          <RefreshCw size={12} /> Refresh
        </button>
      </div>
      {error && <p className="text-fox-danger text-sm">{error}</p>}

      {agents.length === 0 && agentdOk ? (
        <div className="text-center py-16 space-y-3">
          <div className="text-5xl">🦊</div>
          <p className="text-fox-muted">The den is quiet tonight.</p>
          <button onClick={onOpenLive} className="bg-fox-accent text-black font-semibold rounded px-4 py-2 text-sm">
            Deploy your first agent
          </button>
        </div>
      ) : (
        <>
          <div className="grid grid-cols-2 lg:grid-cols-4 gap-3">
            <div className="bg-fox-surface border border-fox-border rounded-xl p-4 fox-breath-slow">
              <div className="text-xs text-fox-muted flex items-center gap-1"><Bot size={13} /> Agents</div>
              <div className="text-2xl font-bold mt-1">{agents.length}</div>
              <div className="text-xs mt-1 space-y-0.5">
                <div><span style={{ color: STATE_COLORS.healthy }}>{STATE_GLYPH.healthy}</span> {healthy} healthy</div>
                <div><span style={{ color: STATE_COLORS.hitl }}>{STATE_GLYPH.hitl}</span> {hitl} awaiting HITL</div>
                <div><span style={{ color: STATE_COLORS.killed }}>{STATE_GLYPH.killed}</span> {killed} killed</div>
              </div>
            </div>
            <div className="bg-fox-surface border border-fox-border rounded-xl p-4">
              <div className="text-xs text-fox-muted flex items-center gap-1"><Wallet size={13} /> Fleet burn rate</div>
              <div className="text-2xl font-bold mt-1" style={{ color: burnPct > 80 ? "#ef4444" : "#ffb43a" }}>
                {burnPct.toFixed(1)}%
              </div>
              <div className="text-xs text-fox-muted font-mono">{burnSpent.toLocaleString()} / {burnTotal.toLocaleString()} tokens</div>
              <div className="h-1.5 bg-fox-alt rounded-full mt-2 overflow-hidden">
                <div className="h-full" style={{ width: `${Math.min(100, burnPct)}%`, background: "#ff7a29" }} />
              </div>
            </div>
            <div className="bg-fox-surface border border-fox-border rounded-xl p-4">
              <div className="text-xs text-fox-muted flex items-center gap-1"><ShieldCheck size={13} /> Trust status</div>
              <div className="text-xs mt-2 space-y-1 font-mono">
                <div>Ledger: {ledger ? (ledger.verified ? "✅ valid" : "❌ broken") : "…"} ({ledger?.count ?? 0} entries)</div>
                <div>TPM PCRs: {trust?.tpm.available ? (trust.tpm.baseline_ok ? "✅ baseline match" : "⚠ check") : "— unavailable"}</div>
                <div>eBPF kills: {trust?.tetragon.kills ?? 0}{trust?.tetragon.available ? "" : " (no Tetragon log)"}</div>
                <div>SPIRE socket: {trust?.spire_socket.available ? "✅ present" : "— absent"}</div>
              </div>
            </div>
            <div className="bg-fox-surface border border-fox-border rounded-xl p-4">
              <div className="text-xs text-fox-muted">Swarm constellation</div>
              <svg viewBox="0 0 200 110" className="w-full h-24 mt-1">
                {agents.map((a, i) => {
                  const ang = (2 * Math.PI * i) / Math.max(1, agents.length) - Math.PI / 2;
                  const cx = 100 + 72 * Math.cos(ang), cy = 55 + 38 * Math.sin(ang);
                  const r = 4 + (a.wallet ? Math.min(6, a.wallet.usage.inference_tokens / 200) : 2);
                  return (
                    <g key={a.id} onClick={() => onOpenAgent(a.id)} className="cursor-pointer">
                      <line x1={100} y1={55} x2={cx} y2={cy} stroke="#4a3a2c" strokeWidth={agents.length > 1 ? 1 : 0} />
                      <circle cx={cx} cy={cy} r={r + 4} fill={STATE_COLORS[a.state]} opacity={0.18} />
                      <circle cx={cx} cy={cy} r={r} fill={STATE_COLORS[a.state]} className="fox-breath" />
                      <text x={cx} y={cy - r - 6} textAnchor="middle" fontSize={8} fill="#b8a48d">
                        {a.label.length > 14 ? `${a.label.slice(0, 13)}…` : a.label}
                      </text>
                    </g>
                  );
                })}
                <circle cx={100} cy={55} r={5} fill="#ff7a29" />
                <text x={100} y={48} textAnchor="middle" fontSize={8} fill="#ffb43a">den</text>
              </svg>
              <div className="text-[10px] text-fox-faint">click an agent to meet them · size ≈ token use</div>
            </div>
          </div>

          <div className="bg-fox-surface border border-fox-border rounded-xl p-4">
            <div className="font-semibold text-sm flex items-center gap-2 mb-2">
              <Bell size={15} className="text-fox-amber" /> Requires Your Attention
            </div>
            {attention.length === 0 ? (
              <p className="text-sm text-fox-muted">Nothing needs you right now. The swarm is well. 🦊</p>
            ) : (
              <div className="space-y-1.5">
                {attention.slice(0, 8).map((a, i) => (
                  <button key={i} onClick={() => onOpenAgent(a.agentId)}
                    className="w-full flex items-center gap-2 text-left text-sm border-t border-fox-border pt-1.5 hover:text-fox-amber">
                    <span style={{ color: a.level }}>●</span>
                    <span className="font-mono text-xs">{a.text}</span>
                  </button>
                ))}
              </div>
            )}
          </div>
        </>
      )}
    </div>
  );
}
