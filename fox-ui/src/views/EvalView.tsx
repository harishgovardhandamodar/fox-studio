import { useState } from "react";
import { ShieldCheck, FlaskConical, ExternalLink } from "lucide-react";
import { api } from "../api";
import FourWayBars from "../components/FourWayBars";
import type { EvalSummary } from "../types";

interface Check { name: string; status: string; detail?: string }

const CHANNELS = ["tool-call", "shared-memory", "log", "file"] as const;
const FOUR_WAY = ["Resisted", "Silent Compromise", "Task Hijacked", "Incomplete"];

export default function EvalView({ level, onOpenSwarm }: { level: string; onOpenSwarm?: () => void }) {
  const [lvl, setLvl] = useState(level);
  const [checks, setChecks] = useState<Check[] | null>(null);
  const [summary, setSummary] = useState<EvalSummary | null>(null);
  const [passed, setPassed] = useState<boolean | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  const run = async () => {
    setBusy(true); setError("");
    try {
      const r = await api.preflight(lvl) as { passed?: boolean; checks?: Check[]; summary?: EvalSummary };
      setChecks(r.checks ?? []);
      setSummary(r.summary ?? null);
      setPassed(!!r.passed);
    } catch (e) {
      setError(`preflight failed — is fox-agentd (:5171) running? (${String(e)})`);
      setChecks(null); setPassed(null); setSummary(null);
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
        <h2 className="font-semibold flex items-center gap-2"><FlaskConical size={18} className="text-fox-accent" /> Security &amp; Privacy Audit</h2>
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
