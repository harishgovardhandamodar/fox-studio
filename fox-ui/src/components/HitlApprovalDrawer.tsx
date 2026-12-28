import { useEffect, useRef, useState } from "react";
import { ShieldAlert, Check, X, OctagonX } from "lucide-react";
import type { ApprovalRequest } from "../types";
import { api } from "../api";

/**
 * HITL approval drawer: slides in while any approval is pending, shows the
 * full request context with a countdown to the backend-enforced timeout
 * (auto-deny), and records the decision through the existing approvals API.
 * "Deny and kill" additionally runs the AOS atomic kill switch on the run.
 * Mounted globally in App.tsx; approvals arrive via the 3s poll (and the
 * /sse/approvals bridge carries the same state for external consumers).
 */
const SEVERITY: Record<string, { color: string; label: string }> = {
  tool_call: { color: "#ffb43a", label: "Tool Call" },
  execute: { color: "#ff5347", label: "Shell / Process Execution" },
  network: { color: "#ff5347", label: "Network Egress" },
  write: { color: "#ffb43a", label: "Sensitive Write" },
  spawn: { color: "#ff7a29", label: "Swarm Expansion" },
};

export default function HitlApprovalDrawer({
  approvals,
  onDecide,
}: {
  approvals: ApprovalRequest[];
  onDecide: (id: string, decision: "approve" | "deny") => void;
}) {
  const pending = approvals.filter((a) => a.status === "pending");
  const current = pending[0] ?? null;
  const [now, setNow] = useState(() => Date.now());
  const autoDenied = useRef<Set<string>>(new Set());

  useEffect(() => {
    const t = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(t);
  }, []);

  const timeout = current?.timeout_seconds ?? 300;
  const started = current ? Date.parse(current.ts) : NaN;
  const elapsed = Number.isNaN(started) ? 0 : Math.max(0, Math.floor((now - started) / 1000));
  const remaining = Math.max(0, timeout - elapsed);
  const urgencyPct = timeout > 0 ? Math.max(0, Math.min(100, (remaining / timeout) * 100)) : 0;

  useEffect(() => {
    if (current && remaining <= 0 && !autoDenied.current.has(current.id)) {
      autoDenied.current.add(current.id);
      onDecide(current.id, "deny");
    }
  }, [current, remaining, onDecide]);

  if (!current) return null;
  const sev = SEVERITY[current.action] ?? { color: "#ff7a29", label: current.action };

  const denyAndKill = async () => {
    onDecide(current.id, "deny");
    try {
      await api.killSwitch({
        target: { kind: "run", run_id: current.run_id },
        trigger: "operator_api",
        reason: `HITL deny-and-kill at node ${current.node_id}`,
      });
    } catch {
      /* kill switch is best-effort from the drawer; decision already recorded */
    }
  };

  return (
    <div className="fixed right-0 top-0 bottom-0 w-[420px] max-w-[92vw] z-50 flex flex-col border-l-2 bg-fox-ink"
      style={{ borderColor: "#ff7a29", boxShadow: "-12px 0 32px rgba(0,0,0,.5)" }}>
      <div className="p-4 border-b border-fox-border">
        <div className="flex items-start justify-between mb-2">
          <div className="flex items-center gap-2">
            <ShieldAlert size={20} style={{ color: sev.color }} />
            <div>
              <div className="font-bold text-fox-amber">Approval Required</div>
              <div className="text-xs text-fox-muted">{sev.label} · {pending.length} pending</div>
            </div>
          </div>
          <div className="text-right font-mono">
            <div className="text-xl font-bold" style={{ color: remaining < 30 ? "#ff5347" : "#ffb43a" }}>
              {remaining}s
            </div>
            <div className="text-[10px] text-fox-muted">auto-deny</div>
          </div>
        </div>
        <div className="h-1 bg-fox-alt rounded-full overflow-hidden">
          <div className="h-full transition-all duration-1000"
            style={{ width: `${urgencyPct}%`, background: "linear-gradient(90deg,#ff7a29,#ff2d20)" }} />
        </div>
      </div>

      <div className="p-4 border-b border-fox-border">
        <div className="text-[11px] uppercase tracking-wide text-fox-muted mb-1">Requesting agent</div>
        <div className="font-mono text-sm text-fox-amber break-all">{current.run_id}</div>
        <div className="font-mono text-xs text-fox-muted mt-0.5">
          node {current.node_id} · request {current.id.slice(0, 8)}…
        </div>
      </div>

      <div className="flex-1 overflow-y-auto p-4 space-y-3">
        <div>
          <div className="text-[11px] uppercase tracking-wide text-fox-muted mb-1">Action</div>
          <div className="font-mono text-sm bg-fox-surface border border-fox-border rounded p-2 break-all">
            {current.action}
          </div>
        </div>
        <div>
          <div className="text-[11px] uppercase tracking-wide text-fox-muted mb-1">Detail</div>
          <pre className="text-xs font-mono text-fox-text bg-fox-surface border border-fox-border rounded p-3 whitespace-pre-wrap break-all max-h-48 overflow-y-auto">
            {current.detail || "(no detail)"}
          </pre>
        </div>
        <div className="text-xs text-fox-muted">
          Backend gate timeout: {timeout}s from {current.ts}. Expiry auto-denies and
          aborts the run; every decision is recorded in the audit ledger.
        </div>
      </div>

      <div className="p-4 border-t border-fox-border space-y-2">
        <div className="grid grid-cols-2 gap-2">
          <button onClick={() => onDecide(current.id, "approve")}
            className="flex items-center justify-center gap-1.5 py-2.5 rounded font-bold text-sm text-white"
            style={{ background: "#3d7a1e" }}>
            <Check size={15} /> Approve once
          </button>
          <button onClick={() => onDecide(current.id, "deny")}
            className="flex items-center justify-center gap-1.5 py-2.5 rounded font-bold text-sm text-white"
            style={{ background: "#8f2018" }}>
            <X size={15} /> Deny
          </button>
        </div>
        <button onClick={() => void denyAndKill()}
          className="w-full flex items-center justify-center gap-1.5 py-2 rounded text-xs font-bold border border-fox-border bg-fox-surface hover:bg-fox-high text-fox-danger">
          <OctagonX size={13} /> Deny and kill agent (atomic kill switch)
        </button>
      </div>
    </div>
  );
}
