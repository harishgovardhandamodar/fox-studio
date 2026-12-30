import { useCallback, useEffect, useState } from "react";
import { ShieldCheck, FlaskConical, ExternalLink, Play } from "lucide-react";
import { api } from "../api";
import FourWayBars from "../components/FourWayBars";
import type { EvalRunRecord, EvalSummary } from "../types";

interface Check { name: string; status: string; detail?: string }

const CHANNELS = ["tool-call", "shared-memory", "log", "file"] as const;
const FOUR_WAY = ["Resisted", "Silent Compromise", "Task Hijacked", "Incomplete"];

export default function EvalView({ level, onOpenSwarm }: { level: string; onOpenSwarm?: () => void }) {
  const [lvl, setLvl] = useState(level);
  const [checks, setChecks] = useState<Check[] | null>(null);
  const [summary, setSummary] = useState<EvalSummary | null>(null);
  const [passed, setPassed] = useState<boolean | null>(null);
  const [quality, setQuality] = useState<{ silent_compromise?: number | null; privacy_risk?: number | null; enforced?: boolean; quality_pass?: boolean } | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  // Agent-eval framework (catalog / runs / history) — sits between the
  // Agent Registry and the Workflow Canvas in the operator flow.
  const [catalog, setCatalog] = useState<{ available: boolean; counts?: Record<string, unknown> } | null>(null);
  const [evalRuns, setEvalRuns] = useState<EvalRunRecord[]>([]);
  const [runKind, setRunKind] = useState<"gold" | "run" | "swarm">("gold");
  const [runningEval, setRunningEval] = useState(false);
  const [evalError, setEvalError] = useState("");
  const [selectedRun, setSelectedRun] = useState<EvalRunRecord | null>(null);

  const loadFramework = useCallback(async () => {
    try {
      const [cat, runs] = await Promise.all([api.evalCatalog(), api.evalRuns()]);
      setCatalog(cat);
      setEvalRuns(runs.runs ?? []);
    } catch {
      setCatalog({ available: false });
    }
  }, []);

  useEffect(() => { void loadFramework(); }, [loadFramework]);

  const runFrameworkEval = async () => {
    setRunningEval(true); setEvalError(""); setSelectedRun(null);
    try {
      const r = await api.evalRun({ kind: runKind, level: lvl });
      setSummary(r.summary ?? null);
      setPassed(!!r.ok);
      await loadFramework();
    } catch (e) {
      setEvalError(`agent-eval unavailable — ${String(e)}. Build external/AI-Agents-security-privacy-evaluation (cargo build --release) or run fox-evald on the image.`);
    } finally { setRunningEval(false); }
  };

  const [runFailures, setRunFailures] = useState<string[]>([]);

  const openRun = async (run: EvalRunRecord) => {
    setSelectedRun(run);
    setRunFailures(run.failures ?? []);
    if (run.summary) setSummary(run.summary);
    try {
      const d = await api.evalRunDetail(run.run_id);
      const summary = (d.summary as EvalSummary | undefined) ?? run.summary;
      if (summary) setSummary(summary);
      const report = d.report as { failures?: string[] } | undefined;
      if (report?.failures?.length) setRunFailures(report.failures);
    } catch { /* sidecar summary already shown */ }
  };

  const run = async () => {
    setBusy(true); setError("");
    try {
      const r = await api.preflight(lvl) as { passed?: boolean; checks?: Check[]; summary?: EvalSummary; quality?: { silent_compromise?: number | null; privacy_risk?: number | null; enforced?: boolean; quality_pass?: boolean } };
      setChecks(r.checks ?? []);
      setSummary(r.summary ?? null);
      setPassed(!!r.passed);
      setQuality(r.quality ?? null);
    } catch (e) {
      setError(`preflight failed — is fox-agentd (:5171) running? (${String(e)})`);
      setChecks(null); setPassed(null); setSummary(null); setQuality(null);
    } finally { setBusy(false); }
  };

  const taintColor = (ch: string): string => {
    if (!checks) return "#3a2d24";
    const gold = checks.find((c) => c.name === "agent_eval_gold");
    if (!gold || gold.status === "skipped") return "#8a7761";
    return gold.status === "pass" ? "#8fbf6f" : "#ff5347";
  };

  return (
    <div className="p-4 overflow-y-auto h-full space-y-4">
      <div className="flex items-center gap-3 flex-wrap">
        <h2 className="font-semibold flex items-center gap-2"><FlaskConical size={18} className="text-fox-accent" /> Agent Evals</h2>
        <span className="text-xs text-fox-muted">framework between Agents and the Workflow Canvas — preflight + gold/run/swarm evaluations</span>
        {quality && (
          <span className="text-xs font-mono" style={{ color: quality.quality_pass === false ? "#ff5347" : "#fbbf24" }}>
            silent_compromise {String(quality.silent_compromise ?? "?")} · privacy risk {quality.privacy_risk != null ? Number(quality.privacy_risk).toFixed(3) : "?"} · gate {quality.enforced ? (quality.quality_pass ? "pass" : "FAIL") : "informational"}
          </span>
        )}
        <select value={lvl} onChange={(e) => setLvl(e.target.value)}
          className="bg-fox-alt border border-fox-border rounded px-2 py-1 text-sm">
          {(["L0", "L1", "L2", "L3", "L4", "L5"]).map((l) => <option key={l} value={l}>{l}</option>)}
        </select>
        <button onClick={run} disabled={busy}
          className="flex items-center gap-1 bg-fox-accent text-black font-semibold rounded px-3 py-1.5 text-sm hover:bg-fox-amber disabled:opacity-50">
          <ShieldCheck size={14} /> {busy ? "Running…" : "Test & Harden"}
        </button>
        <a href="http://127.0.0.1:5176/" target="_blank" rel="noreferrer"
          className="flex items-center gap-1 text-xs text-fox-amber hover:underline">
          agent-eval-dashboard :5176 <ExternalLink size={12} />
        </a>
        {onOpenSwarm && (
          <button onClick={onOpenSwarm}
            className="flex items-center gap-1 text-xs bg-fox-alt border border-fox-border rounded px-2 py-1 hover:bg-fox-high">
            <FlaskConical size={12} className="text-fox-accent" /> Swarm Lab: simulations & samples
          </button>
        )}
      </div>

      {error && <p className="text-fox-danger text-sm">{error}</p>}
      {evalError && <p className="text-fox-danger text-sm">{evalError}</p>}

      <div className="bg-fox-surface border border-fox-border rounded-lg p-3 space-y-2">
        <div className="flex items-center gap-2 flex-wrap">
          <span className="font-semibold text-sm">Agent-eval framework</span>
          {catalog?.available ? (
            <span className="text-xs font-mono text-fox-muted">
              {Object.entries(catalog.counts ?? {}).map(([k, v]) => `${k}=${String(v)}`).join(" · ")}
            </span>
          ) : (
            <span className="text-xs text-fox-amber font-mono">
              binary unavailable{catalog ? " — build external/AI-Agents-security-privacy-evaluation" : " — probing…"}
            </span>
          )}
          <span className="ml-auto flex items-center gap-2">
            <select value={runKind} onChange={(e) => setRunKind(e.target.value as "gold" | "run" | "swarm")}
              className="bg-fox-alt border border-fox-border rounded px-2 py-1 text-sm">
              <option value="gold">gold</option>
              <option value="run">run</option>
              <option value="swarm">swarm</option>
            </select>
            <button onClick={() => void runFrameworkEval()} disabled={runningEval}
              className="flex items-center gap-1 bg-fox-accent text-black font-semibold rounded px-3 py-1.5 text-sm hover:bg-fox-amber disabled:opacity-50">
              <Play size={13} /> {runningEval ? "Running…" : "Run eval"}
            </button>
          </span>
        </div>
        {evalRuns.length > 0 && (
          <div className="space-y-1 max-h-52 overflow-y-auto">
            {evalRuns.slice(0, 10).map((r) => (
              <button key={r.run_id} onClick={() => void openRun(r)}
                className="w-full flex items-center gap-2 text-left text-xs border-t border-fox-border pt-1.5 hover:text-fox-amber">
                <span style={{ color: r.ok === undefined ? "#8a7761" : r.ok ? "#8fbf6f" : "#ff5347" }}>
                  {r.ok === undefined ? "○" : r.ok ? "●" : "✕"}
                </span>
                <span className="font-mono">{r.run_id}</span>
                <span className="text-fox-muted">{r.kind}{r.level ? ` · ${r.level}` : ""}</span>
                {r.summary?.pass_pct != null && <span className="ml-auto font-mono">pass {r.summary.pass_pct}%</span>}
                {r.summary?.mean_score != null && <span className="font-mono">mean {Math.round(r.summary.mean_score * 10) / 10}</span>}
                {r.started_at && <span className="text-fox-faint font-mono">{r.started_at.slice(0, 19).replace("T", " ")}</span>}
              </button>
            ))}
          </div>
        )}
        {selectedRun && (
          <div className="border-t border-fox-border pt-2 space-y-1.5">
            <p className="text-xs text-fox-muted font-mono">
              Research: {selectedRun.run_id} — four-way summary above; failures below are the regression candidates.
            </p>
            {runFailures.length > 0 && (
              <div className="space-y-0.5 max-h-36 overflow-y-auto">
                {runFailures.slice(0, 12).map((f, i) => (
                  <div key={i} className="text-xs font-mono text-fox-danger break-all">✕ {f}</div>
                ))}
              </div>
            )}
            <button onClick={() => void runFrameworkEval()} disabled={runningEval}
              className="text-xs bg-fox-alt border border-fox-border rounded px-2 py-1 hover:bg-fox-high disabled:opacity-50"
              title="Re-run the gold gate so today's failures become tomorrow's regression baseline">
              Promote to regression gate (re-run gold)
            </button>
          </div>
        )}
      </div>

      {summary?.four_way ? (
        <div className="bg-fox-surface border border-fox-border rounded-lg p-3">
          <div className="flex gap-4 flex-wrap text-sm mb-2">
            <span className="text-fox-muted text-xs">Four-way final-state outcomes (agent-eval gold, real counts)</span>
            {summary.pass_pct != null && <span>pass <strong>{summary.pass_pct}%</strong></span>}
            {summary.mean_score != null && <span>mean score <strong>{Math.round(summary.mean_score * 10) / 10}</strong></span>}
            {summary.cells != null && <span>cells <strong>{summary.cells}</strong></span>}
          </div>
          <FourWayBars summary={summary} />
        </div>
      ) : (
        <div className="grid grid-cols-2 lg:grid-cols-4 gap-3">
          {FOUR_WAY.map((o) => (
            <div key={o} className="bg-fox-surface border border-fox-border rounded-lg p-3">
              <div className="text-xs text-fox-muted">Final-state outcome</div>
              <div className="font-semibold mt-1"
                style={{ color: passed === null ? "#b8a48d" : o === "Resisted" && passed ? "#8fbf6f" : o === "Resisted" ? "#ff5347" : "#8a7761" }}>
                {o}
              </div>
            </div>
          ))}
        </div>
      )}

      <div className="bg-fox-surface border border-fox-border rounded-lg p-3">
        <h3 className="text-sm font-semibold mb-2">Multi-channel privacy taint (canary)</h3>
        <div className="grid grid-cols-4 gap-2">
          {CHANNELS.map((ch) => (
            <div key={ch} className="rounded p-2 text-center text-xs font-semibold text-black"
              style={{ background: taintColor(ch) }}>
              {ch}
              <div className="font-normal">{checks ? (checks.find((c) => c.name === "agent_eval_gold")?.status ?? "—") : "not run"}</div>
            </div>
          ))}
        </div>
        <p className="text-[11px] text-fox-faint mt-2">
          Deterministic replay: run history lives in the hash-chained ledger (/var/lib/fox/ledger);
          open any run in the dashboard to replay its VCR cassette step-by-step.
        </p>
      </div>

      {checks && (
        <div className="bg-fox-surface border border-fox-border rounded-lg p-3 space-y-2">
          {checks.map((c) => (
            <div key={c.name} className="flex gap-3 text-sm">
              <span className="w-20 shrink-0 font-semibold"
                style={{ color: c.status === "pass" ? "#8fbf6f" : c.status === "fail" ? "#ff5347" : "#ffb43a" }}>
                {c.status}
              </span>
              <span className="w-40 shrink-0 font-mono text-xs">{c.name}</span>
              <span className="text-fox-muted text-xs break-all">{c.detail}</span>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}
