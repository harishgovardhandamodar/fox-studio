import { useCallback, useEffect, useState } from "react";
import { ShieldCheck, KeyRound, FileCheck2, Download, AlertTriangle } from "lucide-react";
import { api } from "../api";
import { getOrCreateOperatorKey, signHicChallenge, type HicAttestation, type OperatorKeyInfo } from "../lib/hicSigner";

/** Control Plane (HIC) — verifiable Human-in-Control manager cockpit.
 *  A: cryptographic approval queue  B: signed autonomy matrix
 *  C: receipt & human-attestation auditor */

interface Overview {
  active_runs: { run_id: string; workflow_name: string; autonomy_tier: string; require_hardware_backed_key: boolean }[];
  pending_approvals: {
    approval_id: string; run_id: string; step_name: string; action: string;
    airlock_summary: string; target_action_hash: string; expires_at: string;
  }[];
  operators: { operator_id: string; key_fingerprint: string; auth_assurance: string; hardware_backed: boolean }[];
  recent_attestations: HicAttestation[];
}

const Panel = ({ icon, title, blurb, children }: { icon: React.ReactNode; title: string; blurb: string; children: React.ReactNode }) => (
  <section className="bg-fox-surface border border-fox-border rounded-xl p-4 space-y-3">
    <h3 className="font-semibold text-sm flex items-center gap-2">{icon} {title}</h3>
    <p className="text-xs text-fox-muted">{blurb}</p>
    {children}
  </section>
);
const btn = "flex items-center gap-1 text-xs bg-fox-alt border border-fox-border rounded px-2 py-1.5 hover:border-fox-accent font-semibold disabled:opacity-50";
const inputCls = "bg-fox-alt border border-fox-border rounded px-2 py-1.5 text-sm text-fox-text";

export default function ManagerView() {
  const [ov, setOv] = useState<Overview | null>(null);
  const [keyInfo, setKeyInfo] = useState<OperatorKeyInfo | null>(null);
  const [busy, setBusy] = useState("");
  const [err, setErr] = useState("");
  const [receiptText, setReceiptText] = useState("");
  const [verifyOut, setVerifyOut] = useState<Record<string, unknown> | null>(null);

  const load = useCallback(() => {
    api.hicOverview().then((r) => setOv(r as unknown as Overview)).catch(() => {});
    getOrCreateOperatorKey().then(setKeyInfo).catch(() => {});
  }, []);
  useEffect(() => {
    load();
    const t = setInterval(load, 4000);
    return () => clearInterval(t);
  }, [load]);

  const decide = async (id: string, hash: string, runId: string, decision: string) => {
    setErr(""); setBusy(id + decision);
    try {
      const att = await signHicChallenge(runId, hash, decision);
      await api.hicApprovalDecide(id, att);
      load();
    } catch (e) { setErr(String(e)); }
    finally { setBusy(""); }
  };

  const changeTier = async (runId: string, newTier: string) => {
    setErr(""); setBusy(runId);
    try {
      // The backend verifies sha256("autonomy:{run_id}:{new_tier}") against
      // the attestation's target_action_hash; compute via WebCrypto.
      const payload = new TextEncoder().encode(`autonomy:${runId}:${newTier}`);
      const digest = new Uint8Array(await crypto.subtle.digest("SHA-256", payload));
      const hash = Array.from(digest).map((b) => b.toString(16).padStart(2, "0")).join("");
      const att = await signHicChallenge(runId, hash, "downgrade_autonomy");
      await api.hicSetAutonomy(runId, { new_tier: newTier, attestation: att });
      load();
    } catch (e) { setErr(String(e)); }
    finally { setBusy(""); }
  };

  const verifyReceipt = async () => {
    setErr(""); setVerifyOut(null);
    try {
      const parsed = JSON.parse(receiptText);
      setVerifyOut(await api.verifyReceipt(parsed));
    } catch (e) { setErr(`receipt parse/verify failed — ${String(e)}`); }
  };

  return (
    <div className="p-4 space-y-4 max-w-6xl mx-auto">
      <div className="flex items-center gap-2 flex-wrap">
        <ShieldCheck size={18} className="text-fox-accent" />
        <h2 className="text-lg font-bold">Control Plane (HIC)</h2>
        <span className="flex-1" />
        {keyInfo && (
          <span className="text-[11px] font-mono border border-fox-border rounded-full px-2 py-0.5 text-fox-muted">
            <KeyRound size={10} className="inline mr-1" />{keyInfo.auth_assurance} · {keyInfo.key_fingerprint.slice(0, 12)}…
          </span>
        )}
      </div>
      {err && <p className="text-xs" style={{ color: "#ff5347" }}>{err}</p>}

      <Panel icon={<AlertTriangle size={15} className="text-fox-amber" />} title="A · Cryptographic Approval Queue"
        blurb="Each decision is signed by Touch ID / WebAuthn over the canonical fox.os/hic/v1 hash-only payload and appended to the SHA-256 ledger.">
        {(ov?.pending_approvals ?? []).length === 0 ? (
          <p className="text-xs text-fox-faint">No pending approval challenges. Timeout auto-denies (silence is never consent).</p>
        ) : (
          <div className="space-y-2">
            {ov!.pending_approvals.map((a) => (
              <div key={a.approval_id} className="border border-fox-border rounded-lg p-3 space-y-1.5 text-xs">
                <div className="flex items-center gap-2 flex-wrap">
                  <strong className="text-fox-text">{a.step_name}</strong>
                  <span className="font-mono text-fox-muted">{a.action}</span>
                  <span className="flex-1" />
                  <span className="font-mono text-fox-faint">{a.approval_id.slice(0, 8)} · {a.run_id.slice(0, 8)}</span>
                </div>
                <div className="font-mono text-[11px] text-fox-faint break-all">target_action_hash: {a.target_action_hash}</div>
                <div className="text-[11px] text-fox-muted">airlock: {a.airlock_summary}</div>
                <div className="flex gap-2 flex-wrap pt-1">
                  <button className={btn} disabled={!!busy} onClick={() => void decide(a.approval_id, a.target_action_hash, a.run_id, "approve")}>Sign &amp; Approve</button>
                  <button className={btn} disabled={!!busy} onClick={() => void decide(a.approval_id, a.target_action_hash, a.run_id, "deny")}>Sign &amp; Deny</button>
                  <button className={btn} disabled={!!busy} style={{ color: "#ff5347" }} onClick={() => void decide(a.approval_id, a.target_action_hash, a.run_id, "deny_and_kill")}>Deny &amp; Hard Kill</button>
                </div>
              </div>
            ))}
          </div>
        )}
      </Panel>

      <Panel icon={<ShieldCheck size={15} className="text-fox-accent" />} title="B · Live Fleet Autonomy & Budget Matrix"
        blurb="Signed 3-step tier changes (Supervised ↔ Bounded Autonomy ↔ Guardrailed) require an operator signature.">
        {(ov?.active_runs ?? []).length === 0 ? (
          <p className="text-xs text-fox-faint">No active runs.</p>
        ) : (
          <div className="space-y-1.5">
            {ov!.active_runs.map((r) => (
              <div key={r.run_id} className="flex items-center gap-2 flex-wrap border border-fox-border rounded px-2 py-1.5 text-xs">
                <span className="font-mono text-fox-amber">{r.run_id.slice(0, 8)}</span>
                <span className="text-fox-text">{r.workflow_name}</span>
                <span className="font-mono text-fox-muted border border-fox-border rounded-full px-2 py-0.5">{r.autonomy_tier}</span>
                <span className="flex-1" />
                {["supervised", "bounded_autonomy", "guardrailed"].map((t) => (
                  <button key={t} disabled={!!busy || t === r.autonomy_tier}
                    onClick={() => void changeTier(r.run_id, t)}
                    className="text-[11px] rounded border border-fox-border px-2 py-0.5 hover:border-fox-accent disabled:opacity-40">
                    {t}
                  </button>
                ))}
              </div>
            ))}
          </div>
        )}
      </Panel>

      <Panel icon={<FileCheck2 size={15} className="text-fox-accent" />} title="C · Receipt & Attestation Auditor"
        blurb="Paste or upload any fox.os/receipt/v1 JSON bundle to verify its HMAC signature, operator attestations, and ledger hash links.">
        <textarea value={receiptText} onChange={(e) => setReceiptText(e.target.value)} rows={5}
          placeholder='{"schema_version":"fox.os/receipt/v1", ... }'
          className={inputCls + " w-full font-mono text-xs"} />
        <div className="flex gap-2 flex-wrap">
          <button className={btn} disabled={!receiptText.trim()} onClick={() => void verifyReceipt()}><FileCheck2 size={12} /> Verify receipt</button>
          <label className={btn + " cursor-pointer"}><Download size={12} /> Load .json
            <input type="file" accept=".json,application/json" className="hidden"
              onChange={(e) => { const f = e.target.files?.[0]; if (f) void f.text().then(setReceiptText); }} />
          </label>
        </div>
        {verifyOut && (
          <div className="space-y-1 text-xs font-mono">
            <div style={{ color: verifyOut.valid ? "#4ade80" : "#ff5347" }}>
              {verifyOut.valid ? "✓ VALID" : "✕ INVALID"} · payload_digest_ok={String(verifyOut.payload_digest_ok)} · hic_attestations_valid={String(verifyOut.hic_attestations_valid)}
            </div>
            {Array.isArray(verifyOut.hic_attestations) && (verifyOut.hic_attestations as Record<string, unknown>[]).map((a, i) => (
              <div key={i} className="border border-fox-border rounded px-2 py-1 text-fox-muted">
                {String(a.attestation_id)} · {String(a.decision)} · {String(a.auth_assurance)} · signature_valid={String(a.signature_valid)} · ledger_linked={String(a.ledger_linked)}
              </div>
            ))}
          </div>
        )}
        {(ov?.recent_attestations ?? []).length > 0 && (
          <div className="border-t border-fox-border pt-2 space-y-1 text-[11px] font-mono text-fox-muted">
            <div className="text-fox-faint">Recent verified HIC attestations</div>
            {ov!.recent_attestations.slice(0, 8).map((a) => (
              <div key={a.attestation_id}>{a.attestation_id.slice(0, 8)} · {a.decision} · {a.auth_assurance} · {a.target_action_hash.slice(0, 12)}…</div>
            ))}
          </div>
        )}
      </Panel>
    </div>
  );
}
