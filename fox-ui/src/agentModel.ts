import type { ComputeWallet, CriticAssessment } from "./api";
import type { ApprovalRequest, WorkflowRunSummary } from "./types";

/** Agent-centered identity model (Ember Den spec §3): an "agent" is the
 *  operator-facing citizen joining a run, its compute wallet, pending
 *  HITL requests, and critic assessments by owner/run id. */
export interface AgentSummary {
  id: string;
  label: string;
  spiffeId: string;
  state: "healthy" | "hitl" | "warn" | "killed" | "idle";
  stateLabel: string;
  wallet: ComputeWallet | null;
  run: WorkflowRunSummary | null;
  pendingApprovals: number;
  criticScore: number | null;
  criticVerdict: string | null;
}

export function deriveAgents(
  wallets: ComputeWallet[],
  runs: WorkflowRunSummary[],
  approvals: ApprovalRequest[],
  assessments: CriticAssessment[],
): AgentSummary[] {
  const byId = new Map<string, AgentSummary>();
  const ensure = (id: string) => {
    let a = byId.get(id);
    if (!a) {
      a = {
        id, label: id, spiffeId: `spiffe://fox-os.local/${id}`,
        state: "idle", stateLabel: "idle", wallet: null, run: null,
        pendingApprovals: 0, criticScore: null, criticVerdict: null,
      };
      byId.set(id, a);
    }
    return a;
  };
  for (const w of wallets) ensure(w.owner || w.id).wallet = w;
  for (const r of runs) {
    const a = ensure(r.run_id);
    a.run = r;
    a.label = r.workflow_name || r.run_id;
  }
  for (const ap of approvals) {
    if (ap.status === "pending") ensure(ap.run_id).pendingApprovals++;
  }
  for (const c of assessments) {
    const a = ensure(c.run_id);
    a.criticScore = c.risk_score;
    a.criticVerdict = c.verdict;
  }
  for (const a of byId.values()) {
    const w = a.wallet;
    if (w?.state === "revoked" || a.run?.status === "killed" || a.run?.status === "denied") {
      a.state = "killed"; a.stateLabel = "killed";
    } else if (a.pendingApprovals > 0) {
      a.state = "hitl"; a.stateLabel = "awaiting HITL";
    } else if (w?.state === "exhausted" || w?.state === "suspended" || (a.criticScore ?? 0) >= 60) {
      a.state = "warn"; a.stateLabel = w?.state ?? "elevated risk";
    } else if (w?.state === "active" || a.run?.status === "running") {
      a.state = "healthy"; a.stateLabel = "healthy";
    }
  }
  return [...byId.values()].sort((x, y) => x.label.localeCompare(y.label));
}

export const STATE_COLORS: Record<AgentSummary["state"], string> = {
  healthy: "#4ade80",
  hitl: "#fbbf24",
  warn: "#ffb43a",
  killed: "#ef4444",
  idle: "#8a7761",
};

export const STATE_GLYPH: Record<AgentSummary["state"], string> = {
  healthy: "●", hitl: "⬢", warn: "▲", killed: "✕", idle: "○",
};
