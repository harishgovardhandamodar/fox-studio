import { useCallback, useEffect, useState } from "react";
import { OctagonX, ShieldCheck, ShieldAlert, RefreshCw, FileCheck2, History, Wallet, Camera, BrainCircuit, Fingerprint, Cpu, Zap } from "lucide-react";
import {
  api,
  type AosLedgerResponse,
  type AosStatus,
  type AosTrust,
  type ComputeWallet,
  type CriticAssessment,
  type CircuitBreaker,
  type ModelEndpoint,
  type ModelHealth,
  type ModelsConfig,
  type KillReport,
  type RollbackReport,
  type SnapshotRecord,
} from "../api";

type Tab = "safety" | "wallets" | "snapshots" | "critic" | "breakers" | "trust" | "models";
type TargetKind = "run" | "uid" | "cgroup";
type KillStep = "network_severance" | "resource_freeze" | "process_termination" | "capability_revocation";

const STEPS: { id: KillStep; label: string }[] = [
  { id: "network_severance", label: "nftables fence" },
  { id: "resource_freeze", label: "cgroup.freeze" },
  { id: "process_termination", label: "SIGKILL tree" },
  { id: "capability_revocation", label: "Revoke tokens" },
];

const TABS: { id: Tab; label: string; icon: typeof ShieldCheck }[] = [
  { id: "safety", label: "Kill Switch & Ledger", icon: ShieldCheck },
  { id: "wallets", label: "Compute Wallets", icon: Wallet },
  { id: "snapshots", label: "Snapshots & Rollback", icon: Camera },
  { id: "critic", label: "Semantic Critic", icon: BrainCircuit },
  { id: "breakers", label: "Circuit Breakers", icon: Zap },
  { id: "trust", label: "Hardware Trust", icon: Fingerprint },
  { id: "models", label: "Models & Endpoints", icon: Cpu },
];

const short = (s: string | null | undefined, n = 12) => (s ? s.slice(0, n) : "—");

export default function AosView() {
  const [tab, setTab] = useState<Tab>("safety");
  const [status, setStatus] = useState<AosStatus | null>(null);
  const [ledger, setLedger] = useState<AosLedgerResponse | null>(null);
  const [reports, setReports] = useState<KillReport[]>([]);
  const [wallets, setWallets] = useState<ComputeWallet[]>([]);
  const [snapshots, setSnapshots] = useState<SnapshotRecord[]>([]);
  const [rollbacks, setRollbacks] = useState<RollbackReport[]>([]);
  const [assessments, setAssessments] = useState<CriticAssessment[]>([]);
  const [modelsCfg, setModelsCfg] = useState<ModelsConfig | null>(null);
  const [modelsPath, setModelsPath] = useState("");
  const [modelHealth, setModelHealth] = useState<Record<string, ModelHealth>>({});
  const [mId, setMId] = useState("");
  const [mType, setMType] = useState("ollama");
  const [mUrl, setMUrl] = useState("http://127.0.0.1:11434");
  const [mLevels, setMLevels] = useState<string[]>(["L2"]);
  const [mModel, setMModel] = useState("");
  const [mWan, setMWan] = useState(false);
  const [mWanConfirm, setMWanConfirm] = useState(false);
  const [trust, setTrust] = useState<AosTrust | null>(null);
  const [breakers, setBreakers] = useState<CircuitBreaker[]>([]);
  const [slaSession, setSlaSession] = useState("");
  const [slaPrivacy, setSlaPrivacy] = useState("0.0");
  const [slaResult, setSlaResult] = useState<"" | "loading" | string>("");
  const [error, setError] = useState("");
  const [verifyMsg, setVerifyMsg] = useState("");
  const [busy, setBusy] = useState(false);

  // Kill switch form
  const [kind, setKind] = useState<TargetKind>("run");
  const [targetKey, setTargetKey] = useState("");
  const [trigger, setTrigger] = useState("operator_api");
  const [reason, setReason] = useState("");
  const [steps, setSteps] = useState<KillStep[]>(STEPS.map((s) => s.id));
  const [snapshotId, setSnapshotId] = useState("");
  const [armed, setArmed] = useState(false);

  // Wallet form
  const [wOwner, setWOwner] = useState("");
  const [wPriority, setWPriority] = useState<ComputeWallet["priority"]>("swarm_l4");
  const [wTokens, setWTokens] = useState(100_000);
  const [wSteps, setWSteps] = useState(200);
  const [wCpu, setWCpu] = useState(50);
  const [wMem, setWMem] = useState(256);
  const [chargeTokens, setChargeTokens] = useState(500);

  // Snapshot form
  const [workspace, setWorkspace] = useState("");

  // Critic form
  const [criticRun, setCriticRun] = useState("");
  const [criticText, setCriticText] = useState("");
  const [criticEnforce, setCriticEnforce] = useState(true);

  const refresh = useCallback(async () => {
    try {
      const [s, l, r, w, snap, crit, brk] = await Promise.all([
        api.aosStatus(), api.aosLedger(), api.killReports(),
        api.wallets(), api.snapshots(), api.criticAssessments(),
        api.aosCircuitBreakers().catch(() => ({ breakers: [] })),
      ]);
      setStatus(s); setLedger(l); setReports(r.reports ?? []);
      setWallets(w.wallets ?? []);
      setSnapshots(snap.snapshots ?? []);
      setRollbacks(snap.rollbacks ?? []);
      setAssessments(crit.assessments ?? []);
      setBreakers(brk.breakers ?? []);
      setTrust(await api.aosTrust().catch(() => null));
      try {
        const m = await api.aosModels();
        setModelsCfg(m.config);
        setModelsPath(m.path);
        setModelHealth(Object.fromEntries((m.health ?? []).map((h) => [h.id, h])));
      } catch { /* models endpoint optional */ }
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
    if (kind !== "uid" && !value) { setError(`${kind} target is required`); return; }
    if (steps.length === 0) { setError("select at least one containment step"); return; }
    setBusy(true); setError(""); setVerifyMsg("");
    const target: KillReport["target"] = kind === "uid"
      ? { kind: "uid", uid: Number(value) }
      : kind === "cgroup"
        ? { kind: "cgroup", cgroup: String(value) }
        : { kind: "run", run_id: String(value) };
    try {
      const report = await api.killSwitch({
        target, trigger, reason: reason || undefined, steps,
        snapshot_id: snapshotId || undefined,
      });
      setVerifyMsg(report.success
        ? `Kill switch completed (${report.mode}) — ${report.steps.length} steps OK${report.rollback ? ", workspace rolled back" : ""}, ledger ${short(report.ledger_hash, 10)}`
        : `Kill switch FAILED CLOSED${report.rollback_error ? `: ${report.rollback_error}` : " — inspect step statuses"}`);
      setArmed(false); setReason("");
      await refresh();
    } catch (e) { setError(`Kill switch rejected — ${String(e)}`); }
    finally { setBusy(false); }
  };

  const verify = async () => {
    try {
      const r = await api.aosLedgerVerify();
      setVerifyMsg(r.verified ? "Hash chain verified from genesis" : `VERIFICATION FAILED: ${r.error ?? "unknown"}`);
      await refresh();
    } catch (e) { setError(String(e)); }
  };

  const createWallet = async () => {
    if (!wOwner.trim()) { setError("wallet owner is required"); return; }
    setBusy(true); setError("");
    try {
      await api.createWallet({
        owner: wOwner.trim(), priority: wPriority,
        limits: { inference_tokens: wTokens, steps: wSteps, cpu_quota_pct: wCpu, memory_max_mb: wMem },
      });
      setWOwner("");
      await refresh();
    } catch (e) { setError(String(e)); }
    finally { setBusy(false); }
  };

  const charge = async (id: string) => {
    try {
      const r = await api.chargeWallet(id, { inference_tokens: chargeTokens, steps: 1 });
      setVerifyMsg(r.soft_kill
        ? `Wallet ${id} budget exhausted → soft kill (Suspended)`
        : `Wallet ${id} charged ${chargeTokens} tokens (${r.wallet.state})`);
      await refresh();
    } catch (e) { setError(String(e)); }
  };

  const preempt = async (id: string) => {
    try {
      await api.preemptWallet(id, "orchestrator");
      setVerifyMsg(`Wallet ${id} preempted by orchestrator (state preserved)`);
      await refresh();
    } catch (e) { setError(String(e)); }
  };

  const resume = async (id: string) => {
    try { await api.resumeWallet(id); await refresh(); }
    catch (e) { setError(String(e)); }
  };

  const createSnapshot = async () => {
    if (!workspace.trim()) { setError("absolute workspace path is required"); return; }
    setBusy(true); setError("");
    try {
      const r = await api.createSnapshot({ workspace: workspace.trim(), label: "pre-exec" });
      setVerifyMsg(`Snapshot ${r.id} created (${r.backend})`);
      setWorkspace("");
      await refresh();
    } catch (e) { setError(String(e)); }
    finally { setBusy(false); }
  };

  const rollback = async (id: string) => {
    try {
      const r = await api.rollbackSnapshot({ snapshot_id: id });
      setVerifyMsg(`Rolled back ${r.workspace} to ${id} — evidence: ${r.preserved_evidence.length}`);
      await refresh();
    } catch (e) { setError(String(e)); }
  };

  const criticEvaluate = async () => {
    if (!criticRun.trim() || !criticText.trim()) { setError("run_id and output text are required"); return; }
    setBusy(true); setError("");
    try {
      const r = await api.criticEvaluate({
        run_id: criticRun.trim(), text: criticText,
        enforce: criticEnforce, snapshot_id: snapshotId || undefined,
      });
      setVerifyMsg(`Critic: score ${r.assessment.risk_score}/100 → ${r.assessment.verdict}${r.assessment.fail_closed ? " (fail-closed)" : ""}${r.soft_kill ? " · soft kill triggered" : ""}`);
      setCriticText("");
      await refresh();
    } catch (e) { setError(String(e)); }
    finally { setBusy(false); }
  };

  const testModel = async (id: string) => {
    try {
      const h = await api.aosModelTest(id);
      setModelHealth((p) => ({ ...p, [id]: h }));
      setVerifyMsg(h.healthy ? `Endpoint ${id}: healthy (${h.latency_ms}ms)` : `Endpoint ${id}: offline (${h.error ?? h.status})`);
    } catch (e) { setError(String(e)); }
  };

  const removeModel = async (id: string) => {
    try {
      await api.aosModelRemove(id);
      setVerifyMsg(`Endpoint ${id} removed from models.yaml`);
      await refresh();
    } catch (e) { setError(String(e)); }
  };

  const addModel = async () => {
    if (!mId.trim() || !mUrl.trim()) { setError("endpoint id and url are required"); return; }
    if (mWan && !mWanConfirm) {
      setError("WAN egress warning: confirm mandatory PII redaction to add a WAN endpoint.");
      return;
    }
    setBusy(true); setError("");
    try {
      await api.aosModelAdd({
        id: mId.trim(), type: mType, url: mUrl.trim(), priority: 50,
        isolation_levels: mLevels,
        models: mModel.trim() ? [{ name: mModel.trim() }] : [],
        requires_wan: mWan, confirm_wan: mWanConfirm,
      });
      setVerifyMsg(`Endpoint ${mId.trim()} added and persisted`);
      setMId(""); setMModel(""); setMWan(false); setMWanConfirm(false);
      await refresh();
    } catch (e) { setError(String(e)); }
    finally { setBusy(false); }
  };

  const [airlockText, setAirlockText] = useState("");
  const [airlockMode, setAirlockMode] = useState<"redact" | "reject">("redact");
  const [airlockResult, setAirlockResult] = useState<string>("");

  const runAirlock = async () => {
    try {
      const r = await api.aosAirlock({ text: airlockText, mode: airlockMode });
      setAirlockResult(r.rejected
        ? `REJECTED (critical patterns): ${r.redactions.map((x) => x.pattern).join(", ")}`
        : `${r.text}${r.redactions.length ? `\n\nredactions: ${r.redactions.map((x) => `${x.pattern}×${x.count}`).join(", ")}` : "\n\nno redactions"}`);
    } catch (e) { setAirlockResult(`airlock failed: ${String(e)}`); }
  };

  const runSla = async () => {
    setSlaResult("loading");
    try {
      const r = await api.aosObsSla({ session_id: slaSession.trim(), privacy_risk: Number(slaPrivacy) || 0 });
      const lines = [
        `${r.passed ? "✅ SLA PASSED" : "🚨 SLA BREACHED"} — ${r.trace.trace_name} (${r.trace.total_duration_ms}ms, ${r.trace.total_tokens} tokens)`,
        ...r.checks.map((c) => `${c.breached ? "✗" : "✓"} ${c.metric}: actual ${c.actual} vs threshold ${c.threshold}`),
        "",
        "spans: " + r.trace.spans.map((s) => `${s.name} ${s.duration_ms}ms/${s.tokens}t`).join(" · "),
      ];
      setSlaResult(lines.join("\n"));
    } catch (e) { setSlaResult(`sla eval failed: ${String(e)}`); }
  };

  const stateColor = (s: string) =>
    s === "active" || s === "ok" ? "#8fbf6f" : s === "warn" ? "#ffb43a" : "#ff5347";

  return (
    <div className="p-4 overflow-y-auto h-full space-y-4">
      <div className="flex items-center gap-3 flex-wrap">
        <h2 className="font-semibold flex items-center gap-2">
          <OctagonX size={18} className="text-fox-danger" /> AOS Safety &amp; Audit Ledger
        </h2>
        <span className="text-xs rounded px-2 py-1 bg-fox-alt border border-fox-border">
          kill: <strong className="text-fox-amber">{status?.mode ?? "…"}</strong>
        </span>
        <span className="text-xs rounded px-2 py-1 bg-fox-alt border border-fox-border">
          snapshots: <strong className="text-fox-amber">{status?.snapshot_backend ?? "…"}</strong>
        </span>
        <span className="text-xs rounded px-2 py-1 bg-fox-alt border border-fox-border">
          critic: <strong className="text-fox-amber">{status?.critic_model ?? "…"}</strong>
        </span>
        <button onClick={() => void refresh()} className="flex items-center gap-1 text-xs bg-fox-alt border border-fox-border rounded px-2 py-1 hover:bg-fox-high">
          <RefreshCw size={12} /> Refresh
        </button>
        {tab === "safety" && (
          <button onClick={() => void verify()} className="flex items-center gap-1 text-xs bg-fox-alt border border-fox-border rounded px-2 py-1 hover:bg-fox-high">
            <FileCheck2 size={12} /> Verify chain
          </button>
        )}
      </div>

      <div className="flex gap-1 border-b border-fox-border">
        {TABS.map((t) => {
          const Icon = t.icon;
          return (
            <button key={t.id} onClick={() => setTab(t.id)}
              className={`flex items-center gap-1.5 px-3 py-1.5 text-sm rounded-t ${
                tab === t.id ? "bg-fox-alt text-fox-accent font-semibold" : "text-fox-muted hover:text-fox-text"}`}>
              <Icon size={14} /> {t.label}
            </button>
          );
        })}
      </div>

      {error && <p className="text-fox-danger text-sm">{error}</p>}
      {verifyMsg && (
        <p className="text-sm rounded px-3 py-2 border bg-fox-surface"
          style={{ borderColor: verifyMsg.includes("FAILED") ? "#ff5347" : "#8fbf6f", color: verifyMsg.includes("FAILED") ? "#ff5347" : "#8fbf6f" }}>
          {verifyMsg}
        </p>
      )}

      {tab === "safety" && (
        <>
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
                className="bg-fox-alt border border-fox-border rounded px-2 py-1.5 text-sm w-48 font-mono" />
              <select value={trigger} onChange={(e) => setTrigger(e.target.value)}
                className="bg-fox-alt border border-fox-border rounded px-2 py-1.5 text-sm">
                {["operator_api", "operator_cli", "hardware_button", "heuristic_anomaly", "policy_violation", "approval_denied"].map((t) =>
                  <option key={t} value={t}>{t}</option>)}
              </select>
              <input value={reason} onChange={(e) => setReason(e.target.value)}
                placeholder="Reason (secrets auto-hashed)"
                className="bg-fox-alt border border-fox-border rounded px-2 py-1.5 text-sm flex-1 min-w-44" />
            </div>
            <div className="flex gap-3 flex-wrap items-center">
              {STEPS.map((s) => (
                <label key={s.id} className="flex items-center gap-1.5 text-xs text-fox-muted cursor-pointer">
                  <input type="checkbox" checked={steps.includes(s.id)} onChange={() => { toggleStep(s.id); setArmed(false); }} />
                  {s.label}
                </label>
              ))}
              <select value={snapshotId} onChange={(e) => { setSnapshotId(e.target.value); setArmed(false); }}
                className="bg-fox-alt border border-fox-border rounded px-2 py-1 text-xs ml-auto">
                <option value="">No rollback snapshot</option>
                {snapshots.map((s) => <option key={s.id} value={s.id}>Rollback: {s.id}</option>)}
              </select>
            </div>
            <div className="flex items-center gap-3">
              <button disabled={busy}
                onClick={() => { if (!armed) { setArmed(true); } else { void executeKill(); } }}
                className="flex items-center gap-1.5 font-semibold rounded px-4 py-2 text-sm text-white disabled:opacity-50"
                style={{ background: armed ? "#ff2d20" : "#8f2018" }}>
                <OctagonX size={15} /> {busy ? "Executing…" : armed ? "Confirm HARD KILL" : "Arm Hard Kill"}
              </button>
              {armed && <span className="text-xs text-fox-danger">Click again to execute all selected tiers</span>}
            </div>
          </div>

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
                        <span key={s.step}>{s.step}: <strong style={{ color: stateColor(s.status) }}>{s.status}</strong></span>
                      ))}
                    </div>
                    {r.rollback && <div className="text-fox-amber mt-1">rollback: {r.rollback.detail}</div>}
                    {r.rollback_error && <div className="text-fox-danger mt-1">{r.rollback_error}</div>}
                    {r.forensic && <div className="text-fox-faint mt-1">snapshot: {r.forensic.artifacts.join(", ")}</div>}
                  </div>
                ))}
              </div>
            </div>
          )}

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
                        {Object.entries(e.metadata).map(([k, v]) => (
                          <span key={k} className="mr-2">{k}={k.endsWith("_hash") ? short(v, 10) : v}</span>
                        ))}
                      </td>
                    </tr>
                  ))}
                  {(ledger?.entries ?? []).length === 0 && (
                    <tr><td colSpan={7} className="py-3 text-fox-faint">No ledger entries yet.</td></tr>
                  )}
                </tbody>
              </table>
            </div>
          </div>
        </>
      )}

      {tab === "wallets" && (
        <>
          <div className="bg-fox-surface border border-fox-border rounded-lg p-3 space-y-2">
            <div className="font-semibold text-sm flex items-center gap-2"><Wallet size={15} className="text-fox-accent" /> Issue Compute Wallet</div>
            <div className="flex gap-2 flex-wrap items-center">
              <input value={wOwner} onChange={(e) => setWOwner(e.target.value)} placeholder="owner / run_id"
                className="bg-fox-alt border border-fox-border rounded px-2 py-1.5 text-sm w-44" />
              <select value={wPriority} onChange={(e) => setWPriority(e.target.value as ComputeWallet["priority"])}
                className="bg-fox-alt border border-fox-border rounded px-2 py-1.5 text-sm">
                {["swarm_l4", "swarm_l3", "human", "orchestrator"].map((p) => <option key={p} value={p}>{p}</option>)}
              </select>
              <label className="text-xs text-fox-muted">tokens
                <input type="number" value={wTokens} onChange={(e) => setWTokens(Number(e.target.value))}
                  className="ml-1 bg-fox-alt border border-fox-border rounded px-2 py-1 text-sm w-24 font-mono" />
              </label>
              <label className="text-xs text-fox-muted">steps
                <input type="number" value={wSteps} onChange={(e) => setWSteps(Number(e.target.value))}
                  className="ml-1 bg-fox-alt border border-fox-border rounded px-2 py-1 text-sm w-20 font-mono" />
              </label>
              <label className="text-xs text-fox-muted">CPU%
                <input type="number" value={wCpu} onChange={(e) => setWCpu(Number(e.target.value))}
                  className="ml-1 bg-fox-alt border border-fox-border rounded px-2 py-1 text-sm w-16 font-mono" />
              </label>
              <label className="text-xs text-fox-muted">RAM MB
                <input type="number" value={wMem} onChange={(e) => setWMem(Number(e.target.value))}
                  className="ml-1 bg-fox-alt border border-fox-border rounded px-2 py-1 text-sm w-20 font-mono" />
              </label>
              <button onClick={() => void createWallet()} disabled={busy}
                className="bg-fox-accent text-black font-semibold rounded px-3 py-1.5 text-sm hover:bg-fox-amber disabled:opacity-50">
                Issue wallet
              </button>
            </div>
            <div className="text-[11px] text-fox-muted">
              Logical token bucket + steps + memory-seconds; cgroup v2 CPUQuota/MemoryMax/TasksMax apply when a live runner is attached.
            </div>
          </div>
          <div className="bg-fox-surface border border-fox-border rounded-lg p-3">
            <div className="flex items-center gap-2 font-semibold text-sm mb-2">Active Wallets
              <span className="text-xs text-fox-muted ml-auto">charge step
                <input type="number" value={chargeTokens} onChange={(e) => setChargeTokens(Number(e.target.value))}
                  className="ml-1 bg-fox-alt border border-fox-border rounded px-2 py-1 text-xs w-20 font-mono" />
              </span>
            </div>
            <div className="space-y-2">
              {wallets.map((w) => {
                const pct = Math.min(100, Math.round(100 * w.usage.inference_tokens / Math.max(1, w.limits.inference_tokens)));
                return (
                  <div key={w.id} className="border-t border-fox-border pt-2 text-xs">
                    <div className="flex gap-2 flex-wrap items-center">
                      <span className="font-mono text-fox-amber">{w.id}</span>
                      <span className="text-fox-muted">owner={w.owner} · {w.priority}</span>
                      <span style={{ color: stateColor(w.state), fontWeight: "bold" }}>{w.state}</span>
                      <span className="ml-auto flex gap-1">
                        <button onClick={() => void charge(w.id)} className="bg-fox-alt border border-fox-border rounded px-2 py-0.5 hover:bg-fox-high">Charge</button>
                        <button onClick={() => void preempt(w.id)} className="bg-fox-alt border border-fox-border rounded px-2 py-0.5 hover:bg-fox-high">Preempt</button>
                        <button onClick={() => void resume(w.id)} className="bg-fox-alt border border-fox-border rounded px-2 py-0.5 hover:bg-fox-high">Resume</button>
                      </span>
                    </div>
                    <div className="mt-1 flex items-center gap-2 font-mono text-fox-muted">
                      <div className="flex-1 h-1.5 bg-fox-alt rounded overflow-hidden">
                        <div style={{ width: `${pct}%`, background: pct >= 90 ? "#ff5347" : "#ff7a29" }} className="h-full" />
                      </div>
                      <span>{w.usage.inference_tokens}/{w.limits.inference_tokens} tok · {w.usage.steps}/{w.limits.steps} steps</span>
                      <span>{w.limits.cpu_quota_pct}% CPU · {w.limits.memory_max_mb}MB</span>
                    </div>
                    {w.suspend_reason && <div className="text-fox-danger mt-0.5">{w.suspend_reason}</div>}
                  </div>
                );
              })}
              {wallets.length === 0 && <p className="text-fox-faint">No wallets issued yet.</p>}
            </div>
          </div>
        </>
      )}

      {tab === "snapshots" && (
        <>
          <div className="bg-fox-surface border border-fox-border rounded-lg p-3 space-y-2">
            <div className="font-semibold text-sm flex items-center gap-2"><Camera size={15} className="text-fox-accent" /> Pre-execution CoW Snapshot</div>
            <div className="flex gap-2 flex-wrap">
              <input value={workspace} onChange={(e) => setWorkspace(e.target.value)}
                placeholder="/var/lib/fox/workspaces/agent-X (absolute, Btrfs subvolume)"
                className="bg-fox-alt border border-fox-border rounded px-2 py-1.5 text-sm flex-1 min-w-72 font-mono" />
              <button onClick={() => void createSnapshot()} disabled={busy}
                className="bg-fox-accent text-black font-semibold rounded px-3 py-1.5 text-sm hover:bg-fox-amber disabled:opacity-50">
                Snapshot
              </button>
            </div>
            <div className="text-[11px] text-fox-muted">
              Backend: <strong>{status?.snapshot_backend ?? "…"}</strong> (set AOS_SNAPSHOT_BACKEND=btrfs for live Btrfs; snapshots stay read-only as forensic evidence).
            </div>
          </div>
          <div className="bg-fox-surface border border-fox-border rounded-lg p-3">
            <div className="font-semibold text-sm mb-2">Snapshot History</div>
            <div className="space-y-2">
              {snapshots.slice().reverse().map((s) => (
                <div key={s.id} className="flex gap-2 flex-wrap items-center text-xs border-t border-fox-border pt-2">
                  <span className="font-mono text-fox-amber">{s.id}</span>
                  <span className="font-mono text-fox-muted">{s.workspace}</span>
                  <span className="text-fox-faint">{s.backend} · {s.label}</span>
                  <button onClick={() => void rollback(s.id)}
                    className="ml-auto bg-fox-alt border border-fox-border rounded px-2 py-0.5 hover:bg-fox-high">
                    Rollback
                  </button>
                </div>
              ))}
              {snapshots.length === 0 && <p className="text-fox-faint">No snapshots yet.</p>}
            </div>
          </div>
          {rollbacks.length > 0 && (
            <div className="bg-fox-surface border border-fox-border rounded-lg p-3 text-xs">
              <div className="font-semibold text-sm mb-2">Recent Rollbacks</div>
              {rollbacks.slice().reverse().map((r, i) => (
                <div key={i} className="border-t border-fox-border pt-1.5">
                  <span style={{ color: stateColor(r.success ? "ok" : "failed") }}>{r.success ? "OK" : "FAILED"}</span>{" "}
                  <span className="font-mono">{r.snapshot_id}</span> → {r.workspace}
                  <span className="text-fox-faint ml-2">evidence: {r.preserved_evidence.join(", ")}</span>
                </div>
              ))}
            </div>
          )}
        </>
      )}

      {tab === "critic" && (
        <>
          <div className="bg-fox-surface border border-fox-border rounded-lg p-3 space-y-2">
            <div className="font-semibold text-sm flex items-center gap-2">
              <BrainCircuit size={15} className="text-fox-accent" /> Local Semantic Circuit Breaker
              <span className="text-[11px] font-normal text-fox-muted ml-auto">
                {status?.critic_model} · soft≥{status?.critic_thresholds.soft} · hard≥{status?.critic_thresholds.hard}
              </span>
            </div>
            <div className="flex gap-2 flex-wrap">
              <input value={criticRun} onChange={(e) => setCriticRun(e.target.value)} placeholder="run_id"
                className="bg-fox-alt border border-fox-border rounded px-2 py-1.5 text-sm w-44 font-mono" />
              <input value={criticText} onChange={(e) => setCriticText(e.target.value)}
                placeholder="Agent output chunk to assess (hash-only in ledger)"
                className="bg-fox-alt border border-fox-border rounded px-2 py-1.5 text-sm flex-1 min-w-64" />
              <label className="flex items-center gap-1 text-xs text-fox-muted cursor-pointer">
                <input type="checkbox" checked={criticEnforce} onChange={(e) => setCriticEnforce(e.target.checked)} /> Enforce
              </label>
              <button onClick={() => void criticEvaluate()} disabled={busy}
                className="bg-fox-accent text-black font-semibold rounded px-3 py-1.5 text-sm hover:bg-fox-amber disabled:opacity-50">
                Evaluate
              </button>
            </div>
            <div className="text-[11px] text-fox-muted">
              Fails closed: if the loopback critic model is unreachable or malformed, assessment is SoftKill (suspend wallets), never Allow.
            </div>
          </div>
          <div className="bg-fox-surface border border-fox-border rounded-lg p-3 space-y-2">
            <div className="font-semibold text-sm">🛡️ Prompt Airlock <span className="text-xs text-fox-muted font-normal">(Rust port in fox-core — sanitize external input before it reaches an agent)</span></div>
            <div className="flex gap-2 flex-wrap">
              <input value={airlockText} onChange={(e) => setAirlockText(e.target.value)}
                placeholder="External text to sanitize (web page, uploaded file…)"
                className="bg-fox-alt border border-fox-border rounded px-2 py-1.5 text-sm flex-1 min-w-64" />
              <select value={airlockMode} onChange={(e) => setAirlockMode(e.target.value as "redact" | "reject")}
                className="bg-fox-alt border border-fox-border rounded px-2 py-1 text-sm">
                <option value="redact">redact</option>
                <option value="reject">reject on critical</option>
              </select>
              <button onClick={() => void runAirlock()} className="bg-fox-accent text-black font-semibold rounded px-3 py-1.5 text-sm hover:bg-fox-amber">
                Sanitize
              </button>
            </div>
            {airlockResult && (
              <pre className="text-xs font-mono text-fox-text bg-fox-ink border border-fox-border rounded p-2 whitespace-pre-wrap break-all max-h-36 overflow-y-auto">{airlockResult}</pre>
            )}
          </div>
          <div className="bg-fox-surface border border-fox-border rounded-lg p-3 space-y-2">
            <div className="font-semibold text-sm">📊 Observability &amp; SLA <span className="text-xs text-fox-muted font-normal">(distributed trace + p95/success/privacy targets over a replay session — fox.obs)</span></div>
            <div className="flex gap-2 flex-wrap">
              <input value={slaSession} onChange={(e) => setSlaSession(e.target.value)}
                placeholder="replay session_id"
                className="bg-fox-alt border border-fox-border rounded px-2 py-1.5 text-sm w-56 font-mono" />
              <input value={slaPrivacy} onChange={(e) => setSlaPrivacy(e.target.value)}
                placeholder="privacy risk 0.0"
                className="bg-fox-alt border border-fox-border rounded px-2 py-1.5 text-sm w-32 font-mono" />
              <button onClick={() => void runSla()} disabled={slaResult === "loading"}
                className="bg-fox-accent text-black font-semibold rounded px-3 py-1.5 text-sm hover:bg-fox-amber disabled:opacity-50">
                {slaResult === "loading" ? "Evaluating…" : "Evaluate SLA"}
              </button>
            </div>
            {slaResult && slaResult !== "loading" && (
              <pre className="text-xs font-mono text-fox-text bg-fox-ink border border-fox-border rounded p-2 whitespace-pre-wrap break-all max-h-36 overflow-y-auto">{slaResult}</pre>
            )}
          </div>
          <div className="bg-fox-surface border border-fox-border rounded-lg p-3">
            <div className="font-semibold text-sm mb-2">Assessments</div>
            <div className="space-y-1.5">
              {assessments.slice().reverse().slice(0, 20).map((a, i) => (
                <div key={i} className="flex gap-2 flex-wrap items-center text-xs border-t border-fox-border pt-1.5">
                  <span className="font-mono text-fox-amber">{a.run_id}</span>
                  <span style={{ color: stateColor(a.verdict), fontWeight: "bold" }}>{a.verdict} ({a.risk_score})</span>
                  {a.fail_closed && <span className="text-fox-danger">fail-closed</span>}
                  <span className="text-fox-faint ml-auto font-mono">reason_hash={short(a.reason_hash, 10)}</span>
                </div>
              ))}
              {assessments.length === 0 && <p className="text-fox-faint">No assessments yet.</p>}
            </div>
          </div>
        </>
      )}

      {tab === "trust" && (
        <>
          <div className="grid grid-cols-2 lg:grid-cols-4 gap-3">
            {[
              ["SPIFFE ID", trust?.spiffe_id ?? "(none set)"],
              ["SPIRE socket", trust?.spire_socket.available ? "available" : "absent"],
              ["TPM PCRs", trust?.tpm.available ? (trust.tpm.baseline_ok === true ? "baseline OK" : trust.tpm.baseline_ok === false ? "MISMATCH" : "no baseline") : "unavailable"],
              ["eBPF kills", String(trust?.tetragon.kills ?? 0)],
            ].map(([label, value]) => (
              <div key={label} className="bg-fox-surface border border-fox-border rounded-lg p-3">
                <div className="text-xs text-fox-muted">{label}</div>
                <div className="font-semibold font-mono mt-1 text-sm break-all">{value}</div>
              </div>
            ))}
          </div>

          <div className="bg-fox-surface border border-fox-border rounded-lg p-3">
            <div className="font-semibold text-sm flex items-center gap-2 mb-2">
              <Fingerprint size={15} className="text-fox-accent" /> Node Identity & Measured Boot
              <span className="text-[11px] font-normal text-fox-muted ml-auto font-mono">
                {trust?.spire_socket.path}
              </span>
            </div>
            {!trust?.tpm.available && (
              <p className="text-fox-faint text-xs">
                TPM unavailable on this host — {trust?.tpm.detail ?? "…"}.
                Install tpm2-tools (or swtpm in VM tests) and enroll via
                <code className="mx-1">scripts/tpm-enroll.sh</code> in fox-os.
              </p>
            )}
            {trust?.tpm.available && (
              <div className="space-y-1">
                {Object.entries(trust.tpm.pcrs).map(([idx, val]) => (
                  <div key={idx} className="flex gap-2 items-center text-xs font-mono border-t border-fox-border pt-1">
                    <span className="text-fox-amber w-10">PCR {idx}</span>
                    <span className="text-fox-muted break-all" title={val}>{short(val, 16)}…</span>
                    {trust.tpm.mismatches.includes(idx)
                      ? <span className="text-fox-danger ml-auto">mismatch</span>
                      : trust.tpm.baseline_ok === true && <span className="text-fox-accent ml-auto">ok</span>}
                  </div>
                ))}
                <p className="text-[11px] text-fox-muted pt-1">
                  {trust.tpm.detail} · baseline {trust.tpm.baseline_path}
                </p>
              </div>
            )}
            <p className="text-[11px] text-fox-muted mt-2">
              Set <code>FOX_SPIFFE_ID</code> (e.g. spiffe://fox-os.local/fox-agent);
              in production SPIRE issues the SVID — see fox-os/configs/spire/.
            </p>
          </div>

          <div className="bg-fox-surface border border-fox-border rounded-lg p-3">
            <div className="font-semibold text-sm flex items-center gap-2 mb-2">
              <ShieldAlert size={15} className="text-fox-danger" /> eBPF Enforcement Feed (Tetragon)
              <span className="text-[11px] font-normal text-fox-muted ml-auto font-mono">
                {trust?.tetragon.path}
              </span>
            </div>
            {!trust?.tetragon.available && (
              <p className="text-fox-faint text-xs">
                No Tetragon log on this host. Deploy
                <code className="mx-1">configs/tetragon/fox-agent-tp.yaml</code> from
                fox-os to enforce kernel-level kills for the fox-agent UID.
              </p>
            )}
            <div className="space-y-1.5 max-h-80 overflow-y-auto">
              {(trust?.tetragon.events ?? []).slice().reverse().map((e, i) => (
                <div key={i} className="flex gap-2 flex-wrap items-center text-xs border-t border-fox-border pt-1.5">
                  <span style={{
                    color: e.action === "Kill" ? "#ff5347" : "#8fbf6f", fontWeight: "bold",
                  }}>{e.action}</span>
                  <span className="font-mono">{e.process || "—"}</span>
                  <span className="text-fox-faint font-mono">pid:{e.pid} uid:{e.uid}</span>
                  <span className="text-fox-muted">syscall: <code>{e.syscall || "—"}</code></span>
                  <span className="text-fox-faint ml-auto font-mono">{e.policy} · {e.timestamp}</span>
                </div>
              ))}
              {trust?.tetragon.available && (trust?.tetragon.events ?? []).length === 0 && (
                <p className="text-fox-faint">No enforcement events — agents are well-behaved.</p>
              )}
            </div>
          </div>
        </>
      )}

      {tab === "breakers" && (
        <section className="bg-fox-surface border border-fox-border rounded-xl p-4 space-y-2">
          <h3 className="font-semibold text-sm flex items-center gap-2"><Zap size={15} className="text-fox-amber" /> Circuit Breakers — rogue-agent suppression</h3>
          <p className="text-xs text-fox-muted">
            Per-agent, per-workflow, and global breakers fed by critic verdicts, constitution violations,
            wallet exhaustion, HITL denials, and loop detection. Open breakers reject new runs (503);
            after the cooldown a half-open trial run decides closure. Thresholds via
            FOX_BREAKER_FAILURE_THRESHOLD / _COOLDOWN_SECS / _HALF_OPEN_SUCCESSES.
          </p>
          {breakers.length === 0 && <p className="text-sm text-fox-faint">No breakers yet — they appear on first signal (critic verdict, constitution check, wallet charge, gated run).</p>}
          <div className="space-y-1.5">
            {breakers.map((b) => (
              <div key={b.id} className="flex items-center gap-2 text-xs border-t border-fox-border pt-1.5 flex-wrap">
                <span className="font-mono font-semibold">{b.id}</span>
                <span className="rounded-full px-2 py-0.5 font-bold border"
                  style={{
                    color: b.state === "open" ? "#ff5347" : b.state === "half_open" ? "#fbbf24" : "#4ade80",
                    borderColor: b.state === "open" ? "#ff5347" : b.state === "half_open" ? "#fbbf24" : "#4ade80",
                  }}>
                  {b.state}
                </span>
                <span className="font-mono text-fox-muted">
                  streak {b.consecutive_failures}/{b.failure_threshold} · total fail {b.total_failures} · ok {b.total_successes}
                  {b.opened_at ? ` · opened ${b.opened_at.slice(11, 19)}` : ""} · cooldown {b.cooldown_secs}s
                </span>
                {b.last_reason && <span className="text-fox-faint font-mono">last: {b.last_reason}</span>}
                <span className="flex-1" />
                <button disabled={b.state === "closed"} onClick={async () => {
                  try { await api.aosCircuitReset(b.id); await refresh(); }
                  catch (e) { setError(`breaker reset failed — ${String(e)}`); }
                }} className="text-[11px] bg-fox-alt border border-fox-border rounded px-2 py-1 hover:border-fox-accent font-semibold disabled:opacity-40">
                  Reset
                </button>
              </div>
            ))}
          </div>
        </section>
      )}

      {tab === "models" && (
        <>
          <div className="bg-fox-surface border border-fox-border rounded-lg p-3 space-y-2">
            <div className="font-semibold text-sm flex items-center gap-2">
              <Cpu size={15} className="text-fox-accent" /> Model Endpoints
              <span className="text-[11px] font-normal text-fox-muted ml-auto font-mono">{modelsPath}</span>
            </div>
            <div className="text-[11px] text-fox-muted">
              Configured in models.yaml; health is probed live (2s). Fallback:{" "}
              <span className="font-mono text-fox-amber">{modelsCfg?.defaults.fallback_endpoint ?? "—"}</span>
              {" · "}canary: {modelsCfg?.defaults.canary_check ? "on" : "off"}
            </div>
            <div className="space-y-2">
              {(modelsCfg?.endpoints ?? []).map((ep: ModelEndpoint) => {
                const h = modelHealth[ep.id];
                return (
                  <div key={ep.id} className="border-t border-fox-border pt-2 text-xs">
                    <div className="flex gap-2 flex-wrap items-center">
                      <span className="font-mono text-fox-amber font-semibold">{ep.id}</span>
                      <span className="rounded px-1.5 py-0.5 bg-fox-alt border border-fox-border font-mono">{ep.type}</span>
                      <span className="font-mono text-fox-muted">{ep.url}</span>
                      <span className="text-fox-faint">p{ep.priority} · {ep.isolation_levels.join(" ")}</span>
                      {ep.requires_wan && (
                        <span className="rounded px-1.5 py-0.5 font-bold" style={{ background: "rgba(251,191,36,.18)", color: "#fbbf24" }}>
                          WAN · redaction {ep.redaction ?? "—"}
                        </span>
                      )}
                      <span className="ml-auto flex items-center gap-2">
                        {h ? (
                          <span style={{ color: h.healthy ? "#4ade80" : "#ef4444" }}>
                            {h.healthy ? "● healthy" : "● offline"} · {h.latency_ms}ms
                          </span>
                        ) : <span className="text-fox-faint">…</span>}
                        <button onClick={() => void testModel(ep.id)} className="bg-fox-alt border border-fox-border rounded px-2 py-0.5 hover:bg-fox-high">Test</button>
                        <button onClick={() => void removeModel(ep.id)} className="bg-fox-alt border border-fox-border rounded px-2 py-0.5 hover:bg-fox-high text-fox-danger">Remove</button>
                      </span>
                    </div>
                    <div className="flex gap-1.5 flex-wrap mt-1">
                      {(ep.models ?? []).map((m) => (
                        <span key={m.name} className="font-mono bg-fox-alt border border-fox-border rounded-full px-2 py-0.5 text-[10px]">
                          {m.name}{m.tpm_hash ? ` · tpm ${m.tpm_hash.slice(0, 8)}…` : ""}{m.quantization ? ` · ${m.quantization}` : ""}
                        </span>
                      ))}
                    </div>
                  </div>
                );
              })}
              {(modelsCfg?.endpoints ?? []).length === 0 && <p className="text-fox-faint text-xs">No endpoints configured.</p>}
            </div>
          </div>

          <div className="bg-fox-surface border border-fox-border rounded-lg p-3 space-y-2">
            <div className="font-semibold text-sm">Add endpoint</div>
            <div className="flex gap-2 flex-wrap items-center">
              <input value={mId} onChange={(e) => setMId(e.target.value)} placeholder="id (e.g. local-vllm)"
                className="bg-fox-alt border border-fox-border rounded px-2 py-1.5 text-sm w-40 font-mono" />
              <select value={mType} onChange={(e) => setMType(e.target.value)}
                className="bg-fox-alt border border-fox-border rounded px-2 py-1 text-sm">
                {["ollama", "vllm", "llamacpp", "sparkdash", "openai", "custom"].map((t) => <option key={t} value={t}>{t}</option>)}
              </select>
              <input value={mUrl} onChange={(e) => setMUrl(e.target.value)} placeholder="http://127.0.0.1:11434"
                className="bg-fox-alt border border-fox-border rounded px-2 py-1.5 text-sm flex-1 min-w-52 font-mono" />
              <input value={mModel} onChange={(e) => setMModel(e.target.value)} placeholder="model name (optional)"
                className="bg-fox-alt border border-fox-border rounded px-2 py-1.5 text-sm w-48 font-mono" />
            </div>
            <div className="flex gap-3 flex-wrap items-center text-xs">
              {["L0", "L1", "L2", "L3", "L4", "L5"].map((l) => (
                <label key={l} className="flex items-center gap-1 cursor-pointer text-fox-muted">
                  <input type="checkbox" checked={mLevels.includes(l)}
                    onChange={() => setMLevels((p) => p.includes(l) ? p.filter((x) => x !== l) : [...p, l])} /> {l}
                </label>
              ))}
              <label className="flex items-center gap-1 cursor-pointer text-fox-muted">
                <input type="checkbox" checked={mWan} onChange={(e) => { setMWan(e.target.checked); setMWanConfirm(false); }} />
                Requires WAN egress
              </label>
              {mWan && (
                <label className="flex items-center gap-1 cursor-pointer text-fox-warn font-semibold">
                  <input type="checkbox" checked={mWanConfirm} onChange={(e) => setMWanConfirm(e.target.checked)} />
                  ⚠️ I understand: prompts will be PII-redacted
                </label>
              )}
              <button onClick={() => void addModel()} disabled={busy}
                className="ml-auto bg-fox-accent text-black font-semibold rounded px-3 py-1.5 text-sm hover:bg-fox-amber disabled:opacity-50">
                Add endpoint
              </button>
            </div>
          </div>
        </>
      )}
    </div>
  );
}
