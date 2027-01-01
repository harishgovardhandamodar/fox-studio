import { useEffect, useMemo, useState } from "react";
import { ShieldCheck, Download, KeyRound } from "lucide-react";
import { api } from "../api";
import type { RunEvent } from "../types";

/** Zero-trust egress mediation stream + signed governance receipt for a run.
 *  Egress events arrive as RunEvents (kind "egress_mediation", JSON message)
 *  over the same stream the Theater already renders; the receipt is fetched
 *  once the run is terminal and verified via POST /api/aos/receipts/verify. */

interface EgressEvent {
  run_id: string;
  timestamp_ms: number;
  method: string;
  host: string;
  path: string;
  decision: string;
  injected_secret_ref?: string | null;
  action_hash: string;
  reason?: string | null;
}

interface Receipt {
  run_id: string;
  outcome: string;
  spiffe_id: string;
  hardware_attestation: { platform: string; sandbox_mode: string; keychain_attested: boolean; tpm_pcr_digest?: string | null };
  ledger_proof: { entry_count: number; chain_verified: boolean };
  cognitive_summary: {
    critic_evaluations: number; max_critic_risk_score: number;
    egress_allowed: number; egress_denied: number; constitution_violations: number;
  };
  signature: { algorithm: string; key_id: string; payload_sha256: string };
}

export default function EgressAndReceiptPanel({ runId, runStatus, events }: { runId: string; runStatus: string; events: RunEvent[] }) {
  const egressEvents = useMemo<EgressEvent[]>(() => {
    const out: EgressEvent[] = [];
    for (const e of events) {
      if (e.kind !== "egress_mediation" || e.run_id !== runId) continue;
      try { out.push(JSON.parse(e.message) as EgressEvent); } catch { /* ignore malformed */ }
    }
    return out.reverse();
  }, [events, runId]);

  const terminal = runStatus !== "running" && runStatus !== "pending";
  const [receipt, setReceipt] = useState<Receipt | null>(null);
  const [verified, setVerified] = useState<boolean | null>(null);
  const [receiptErr, setReceiptErr] = useState("");

  useEffect(() => {
    if (!terminal || !runId) return;
    let alive = true;
    setReceiptErr("");
    api.runReceipt(runId)
      .then(async (r) => {
        if (!alive) return;
        const rec = r as unknown as Receipt;
        setReceipt(rec);
        try {
          const v = await api.verifyReceipt(rec);
          if (alive) setVerified(v.valid);
        } catch {
          if (alive) setVerified(false);
        }
      })
      .catch((e) => { if (alive) setReceiptErr(String(e)); });
    return () => { alive = false; };
  }, [runId, terminal]);

  const download = () => {
    if (!receipt) return;
    const blob = new Blob([JSON.stringify(receipt, null, 2)], { type: "application/json" });
    const href = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = href;
    a.download = `fox-governance-receipt-${runId}.json`;
    a.click();
    URL.revokeObjectURL(href);
  };

  const allowed = egressEvents.filter((e) => e.decision === "ALLOWED").length;
  const denied = egressEvents.length - allowed;

  return (
    <div className="px-4 py-2 border-b border-fox-border space-y-1.5" style={{ background: "rgba(255,150,50,.05)" }}>
      <div className="flex items-center gap-2 flex-wrap">
        <ShieldCheck size={14} style={{ color: "#ff7a29" }} />
        <h3 className="text-[11px] font-semibold uppercase tracking-wide" style={{ color: "#ff7a29" }}>
          Zero-trust egress &amp; governance receipt
        </h3>
        <span className="text-[11px] font-mono text-fox-muted">
          {allowed} mediated · <span style={denied > 0 ? { color: "#ff5347" } : undefined}>{denied} blocked</span>
        </span>
        <span className="flex-1" />
        {terminal && verified != null && (
          <span className="text-[10px] font-bold rounded-full px-2 py-0.5 border"
            style={verified ? { color: "#4ade80", borderColor: "#4ade80" } : { color: "#ff5347", borderColor: "#ff5347" }}>
            {verified ? "✓ Signature & ledger verified" : "✕ Receipt invalid"}
          </span>
        )}
        {terminal && (
          <button onClick={download} disabled={!receipt}
            className="flex items-center gap-1 text-[11px] bg-fox-alt border border-fox-border rounded px-2 py-1 hover:border-fox-accent disabled:opacity-40">
            <Download size={11} /> Governance receipt
          </button>
        )}
      </div>
      {egressEvents.length === 0 ? (
        <p className="text-[11px] text-fox-faint">
          No mediated egress yet for this run — outbound calls from command nodes appear here as allow/block/injection decisions.
        </p>
      ) : (
        <div className="space-y-1 max-h-44 overflow-y-auto pr-1">
          {egressEvents.slice(0, 30).map((ev, i) => {
            const ok = ev.decision === "ALLOWED";
            return (
              <div key={i} className="flex items-center gap-2 text-[11px] font-mono border border-fox-border rounded px-2 py-1 bg-fox-alt/40">
                <span className="rounded px-1.5 py-0.5 text-[10px] font-bold border shrink-0"
                  style={ok ? { color: "#4ade80", borderColor: "#4ade80" } : { color: "#ff5347", borderColor: "#ff5347" }}>
                  {ev.decision}
                </span>
                <span className="text-fox-text shrink-0">{ev.method}</span>
                <span className="text-fox-muted truncate">{ev.host}<span className="text-fox-faint">{ev.path}</span></span>
                <span className="flex-1" />
                {ev.injected_secret_ref ? (
                  <span className="flex items-center gap-1 shrink-0" style={{ color: "#fbbf24" }} title="real secret injected in flight (never held by the agent)">
                    <KeyRound size={10} /> {ev.injected_secret_ref}
                  </span>
                ) : ev.reason ? (
                  <span className="truncate max-w-56" style={{ color: "#ff5347" }} title={ev.reason}>{ev.reason}</span>
                ) : null}
                <span className="text-fox-faint shrink-0">#{ev.action_hash.slice(0, 8)}</span>
              </div>
            );
          })}
        </div>
      )}
      {receipt && (
        <div className="grid grid-cols-2 sm:grid-cols-4 gap-2 text-[11px] text-fox-muted border border-fox-border rounded p-2 bg-fox-alt/40">
          <div><div className="text-fox-faint">Sandbox</div>{receipt.hardware_attestation.sandbox_mode} · {receipt.hardware_attestation.platform}</div>
          <div><div className="text-fox-faint">Ledger proof</div>{receipt.ledger_proof.entry_count} entries ({receipt.ledger_proof.chain_verified ? "chain OK" : "BROKEN"})</div>
          <div><div className="text-fox-faint">Max critic risk</div>{receipt.cognitive_summary.max_critic_risk_score}/100 · {receipt.cognitive_summary.critic_evaluations} evals</div>
          <div><div className="text-fox-faint">Signature</div>{receipt.signature.algorithm} · {receipt.signature.payload_sha256.slice(0, 12)}…</div>
        </div>
      )}
      {receiptErr && <p className="text-[11px] text-fox-faint">Receipt unavailable: {receiptErr}</p>}
    </div>
  );
}
