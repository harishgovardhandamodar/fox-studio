import { useCallback, useEffect, useState } from "react";
import { OctagonX, ShieldCheck, ShieldAlert, RefreshCw, FileCheck2, History } from "lucide-react";
import { api, type AosLedgerResponse, type AosStatus, type KillReport } from "../api";

interface LedgerMeta extends Record<string, string> {}

type TargetKind = "run" | "uid" | "cgroup";
type KillStep = "network_severance" | "resource_freeze" | "process_termination" | "capability_revocation";

const STEPS: { id: KillStep; label: string }[] = [
  { id: "network_severance", label: "nftables fence" },
  { id: "resource_freeze", label: "cgroup.freeze" },
  { id: "process_termination", label: "SIGKILL tree" },
  { id: "capability_revocation", label: "Revoke tokens" },
];

const short = (s: string | null | undefined, n = 12) => (s ? s.slice(0, n) : "—");

export default function AosView() {
  const [status, setStatus] = useState<AosStatus | null>(null);
  const [ledger, setLedger] = useState<AosLedgerResponse | null>(null);
  const [reports, setReports] = useState<KillReport[]>([]);
  const [error, setError] = useState("");
  const [verifyMsg, setVerifyMsg] = useState("");
  const [busy, setBusy] = useState(false);

  const [kind, setKind] = useState<TargetKind>("run");
  const [targetKey, setTargetKey] = useState("");
  const [trigger, setTrigger] = useState("operator_api");
  const [reason, setReason] = useState("");
  const [steps, setSteps] = useState<KillStep[]>(STEPS.map((s) => s.id));
  const [armed, setArmed] = useState(false);

  const refresh = useCallback(async () => {
    try {
      const [s, l, r] = await Promise.all([
        api.aosStatus(), api.aosLedger(), api.killReports(),
      ]);
      setStatus(s); setLedger(l); setReports(r.reports ?? []);
      setError("");
    } catch (e) {
      setError(`AOS control plane unreachable (:5171) — ${String(e)}`);
    }
  }, []);

  useEffect(() => {
    void refresh();
    const t = setInterval(() => void refresh(), 5000);
    return () => clearInterval(t);
  }, [refresh]);

  const toggleStep = (id: KillStep) =>
    setSteps((prev) => prev.includes(id) ? prev.filter((s) => s !== id) : [...prev, id]);

  const executeKill = async () => {
    const value = kind === "uid" ? Number(targetKey) : targetKey.trim();
    if (kind === "uid" && (!Number.isInteger(value) || Number(value) <= 0)) {
      setError("uid must be a positive integer (UID 0 is refused)");
      return;
    }
    if (kind !== "uid" && !value) {
      setError(`${kind} target is required`);
      return;
    }
    if (steps.length === 0) { setError("select at least one containment step"); return; }
    setBusy(true); setError(""); setVerifyMsg("");
    const target: KillReport["target"] = kind === "uid"
      ? { kind: "uid", uid: Number(value) }
      : kind === "cgroup"
        ? { kind: "cgroup", cgroup: String(value) }
        : { kind: "run", run_id: String(value) };
    try {
      const report = await api.killSwitch({ target, trigger, reason: reason || undefined, steps });
      setVerifyMsg(report.success
        ? `Kill switch completed (${report.mode}) — ${report.steps.length} steps OK, ledger ${short(report.ledger_hash, 10)}`
        : `Kill switch FAILED CLOSED (${report.mode}) — inspect step statuses`);
      setArmed(false);
      setReason("");
      await refresh();
    } catch (e) {
      setError(`Kill switch rejected — ${String(e)}`);
    } finally { setBusy(false); }
  };

  const verify = async () => {
    try {
      const r = await api.aosLedgerVerify();
      setVerifyMsg(r.verified ? "Hash chain verified from genesis" : `VERIFICATION FAILED: ${r.error ?? "unknown"}`);
      await refresh();
    } catch (e) { setError(String(e)); }
  };

  return (
    <div className="p-4 overflow-y-auto h-full space-y-4">
      <div className="flex items-center gap-3 flex-wrap">
        <h2 className="font-semibold flex items-center gap-2">
          <OctagonX size={18} className="text-fox-danger" /> AOS Safety &amp; Audit Ledger
        </h2>
        <span className="text-xs rounded px-2 py-1 bg-fox-alt border border-fox-border">
          mode: <strong className="text-fox-amber">{status?.mode ?? "…"}</strong>
        </span>
        <button onClick={() => void refresh()} className="flex items-center gap-1 text-xs bg-fox-alt border border-fox-border rounded px-2 py-1 hover:bg-fox-high">
          <RefreshCw size={12} /> Refresh
        </button>
        <button onClick={() => void verify()} className="flex items-center gap-1 text-xs bg-fox-alt border border-fox-border rounded px-2 py-1 hover:bg-fox-high">
          <FileCheck2 size={12} /> Verify chain
        </button>
      </div>

      {error && <p className="text-fox-danger text-sm">{error}</p>}
      {verifyMsg && (
        <p className="text-sm rounded px-3 py-2 border bg-fox-surface"
          style={{ borderColor: verifyMsg.includes("FAILED") ? "#ff5347" : "#8fbf6f", color: verifyMsg.includes("FAILED") ? "#ff5347" : "#8fbf6f" }}>
          {verifyMsg}
        </p>
      )}

      <div className="grid grid-cols-2 lg:grid-cols-4 gap-3">
        {[
          ["Ledger status", ledger?.verified ? "VERIFIED" : "offline"],
          ["Entries", String(ledger?.count ?? status?.ledger_entries ?? 0)],
          ["Tip hash", short(status?.ledger_tip_hash ?? ledger?.tip_hash, 14)],
          ["Revoked targets", String(status?.revoked_targets ?? 0)],
        ].map(([label, value]) => (
          <div key={label} className="bg-fox-surface border border-fox-border rounded-lg p-3">
            <div className="text-xs text-fox-muted">{label}</div>
            <div className="font-semibold font-mono mt-1">{value}</div>
          </div>
        ))}
      </div>

      {/* Hard kill switch: atomic 4-tier containment */}
      <div className="bg-fox-surface border border-fox-border rounded-lg p-3 space-y-3">
        <div className="flex items-center gap-2 font-semibold text-sm">
          <ShieldAlert size={15} className="text-fox-danger" /> Atomic Hard Kill Switch
          <span className="text-[11px] font-normal text-fox-muted ml-auto">
            fence · freeze · kill · revoke (concurrent, fail-closed)
          </span>
        </div>
        <div className="flex gap-2 flex-wrap items-center">
          <select value={kind} onChange={(e) => { setKind(e.target.value as TargetKind); setArmed(false); }}
            className="bg-fox-alt border border-fox-border rounded px-2 py-1.5 text-sm">
            <option value="run">run_id</option>
            <option value="uid">uid</option>
            <option value="cgroup">cgroup</option>
          </select>
          <input value={targetKey} onChange={(e) => { setTargetKey(e.target.value); setArmed(false); }}
            placeholder={kind === "uid" ? "1001" : kind === "cgroup" ? "aos.slice/run.slice" : "run-…"}
            className="bg-fox-alt border border-fox-border rounded px-2 py-1.5 text-sm w-56 font-mono" />
          <select value={trigger} onChange={(e) => setTrigger(e.target.value)}
            className="bg-fox-alt border border-fox-border rounded px-2 py-1.5 text-sm">
            {["operator_api", "operator_cli", "hardware_button", "heuristic_anomaly", "policy_violation", "approval_denied"].map((t) =>
              <option key={t} value={t}>{t}</option>)}
          </select>
          <input value={reason} onChange={(e) => setReason(e.target.value)}
            placeholder="Reason (secrets auto-hashed)"
            className="bg-fox-alt border border-fox-border rounded px-2 py-1.5 text-sm flex-1 min-w-48" />
        </div>
        <div className="flex gap-3 flex-wrap items-center">
          {STEPS.map((s) => (
            <label key={s.id} className="flex items-center gap-1.5 text-xs text-fox-muted cursor-pointer">
              <input type="checkbox" checked={steps.includes(s.id)} onChange={() => { toggleStep(s.id); setArmed(false); }} />
              {s.label}
            </label>
          ))}
        </div>
        <div className="flex items-center gap-3">
          <button
            disabled={busy}
            onClick={() => { if (!armed) { setArmed(true); } else { void executeKill(); } }}
            className="flex items-center gap-1.5 font-semibold rounded px-4 py-2 text-sm text-white disabled:opacity-50"
            style={{ background: armed ? "#ff2d20" : "#8f2018" }}>
            <OctagonX size={15} /> {busy ? "Executing…" : armed ? "Confirm HARD KILL" : "Arm Hard Kill"}
          </button>
          {armed && <span className="text-xs text-fox-danger">Click again within form state to execute all selected tiers</span>}
        </div>
      </div>

      {/* Kill reports */}
      {reports.length > 0 && (
        <div className="bg-fox-surface border border-fox-border rounded-lg p-3">
          <div className="flex items-center gap-2 font-semibold text-sm mb-2">
            <History size={15} className="text-fox-amber" /> Recent Kill Reports
          </div>
          <div className="space-y-2 max-h-56 overflow-y-auto">
            {[...reports].reverse().slice(0, 6).map((r, i) => (
              <div key={i} className="text-xs border-t border-fox-border pt-2">
                <div className="flex gap-2 flex-wrap">
                  <span style={{ color: r.success ? "#8fbf6f" : "#ff5347", fontWeight: "bold" }}>
                    {r.success ? "OK" : "FAILED"}
                  </span>
                  <span className="font-mono">{r.target.kind}:{r.target.run_id ?? r.target.uid ?? r.target.cgroup}</span>
                  <span className="text-fox-muted">{r.trigger} · {r.mode} · {r.total_duration_ms}ms</span>
                  <span className="text-fox-faint ml-auto font-mono" title={r.ledger_hash ?? undefined}>ledger {short(r.ledger_hash, 10)}</span>
                </div>
                <div className="text-fox-muted mt-1 flex gap-3 flex-wrap">
                  {r.steps.map((s) => (
                    <span key={s.step}>
                      {s.step}: <strong style={{ color: s.status === "ok" ? "#8fbf6f" : "#ff5347" }}>{s.status}</strong>
                    </span>
                  ))}
                </div>
                {r.forensic && <div className="text-fox-faint mt-1">snapshot: {r.forensic.artifacts.join(", ")}</div>}
              </div>
            ))}
          </div>
        </div>
      )}

      {/* Hash-chained audit ledger */}
      <div className="bg-fox-surface border border-fox-border rounded-lg p-3">
        <div className="flex items-center gap-2 font-semibold text-sm mb-2">
          <ShieldCheck size={15} className="text-fox-accent" /> Append-only Audit Ledger
          <span className="text-[11px] font-normal text-fox-muted ml-auto font-mono">{status?.ledger_path}</span>
        </div>
        <div className="overflow-x-auto max-h-96">
          <table className="w-full text-xs text-left">
            <thead className="text-fox-muted border-b border-fox-border">
              <tr><th className="py-1 pr-2">Seq</th><th className="pr-2">Event</th><th className="pr-2">Actor</th>
                <th className="pr-2">action_hash</th><th className="pr-2">prev_hash</th><th className="pr-2">hash</th><th>Metadata (hash-only)</th></tr>
            </thead>
            <tbody className="font-mono">
              {(ledger?.entries ?? []).slice().reverse().map((e) => (
                <tr key={e.seq} className="border-b border-fox-border/50 align-top">
                  <td className="py-1 pr-2">{e.seq}</td>
                  <td className="pr-2" style={{ color: e.event_type === "kill_switch" ? "#ff5347" : "#8fbf6f" }}>{e.event_type}</td>
                  <td className="pr-2">{e.actor}</td>
                  <td className="pr-2 text-fox-faint" title={e.action_hash}>{short(e.action_hash, 10)}</td>
                  <td className="pr-2 text-fox-faint" title={e.prev_hash}>{short(e.prev_hash, 10)}</td>
                  <td className="pr-2 text-fox-amber" title={e.hash}>{short(e.hash, 10)}</td>
                  <td className="text-fox-muted">
                    {Object.entries(e.metadata as LedgerMeta).map(([k, v]) => (
                      <span key={k} className="mr-2">{k}={k.endsWith("_hash") ? short(v, 10) : v}</span>
                    ))}
                  </td>
                </tr>
              ))}
              {(ledger?.entries ?? []).length === 0 && (
                <tr><td colSpan={7} className="py-3 text-fox-faint">No ledger entries yet. Execute a kill switch to append the first hash-chained records.</td></tr>
              )}
            </tbody>
          </table>
        </div>
      </div>
    </div>
  );
}
