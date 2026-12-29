import { useCallback, useEffect, useMemo, useState } from "react";
import { Microscope, Download, RefreshCw } from "lucide-react";
import { api } from "../api";
import type { EvalRunRecord, EvalSummary } from "../types";

function wilson(passed: number, n: number): [number, number] {
  if (!n) return [0, 1];
  const z = 1.96;
  const p = passed / n;
  const denom = 1 + (z * z) / n;
  const center = (p + (z * z) / (2 * n)) / denom;
  const half = (z * Math.sqrt((p * (1 - p)) / n + (z * z) / (4 * n * n))) / denom;
  return [Math.max(0, center - half), Math.min(1, center + half)];
}

interface Row { name: string; level: string; n: number; passed: number; pass_rate: number; lo: number; hi: number; mean: string; risk: string }

function toRows(runs: EvalRunRecord[]): Row[] {
  return runs.map((r) => {
    const s = r.summary ?? {};
    const n = Math.round(s.cells ?? 0);
    const passed = Math.round(s.passed ?? 0);
    const [lo, hi] = wilson(passed, n);
    return {
      name: r.run_id, level: r.level ?? r.kind ?? "?",
      n, passed, pass_rate: n ? passed / n : 0,
      lo, hi,
      mean: s.mean_score != null ? String(Math.round(s.mean_score * 10) / 10) : "",
      risk: "",
    };
  });
}

function download(filename: string, text: string, type = "text/plain") {
  const blob = new Blob([text], { type });
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = filename;
  a.click();
  URL.revokeObjectURL(url);
}

function toCsv(rows: Row[]): string {
  const head = "name,level,n,passed,pass_rate,wilson_lo,wilson_hi,mean_score,privacy_risk";
  const lines = rows.map((r) => [r.name, r.level, r.n, r.passed, r.pass_rate.toFixed(4), r.lo.toFixed(4), r.hi.toFixed(4), r.mean, r.risk].join(","));
  return [head, ...lines].join("\n");
}

function toLatex(rows: Row[]): string {
  const body = rows.map((r) =>
    `${r.name.replace(/_/g, "\\_")} & ${r.level} & ${r.n} & ${r.pass_rate.toFixed(3)} & [${r.lo.toFixed(3)}, ${r.hi.toFixed(3)}] \\\\`).join("\n");
  return ["\\begin{tabular}{llrrr}", "\\toprule", "Run & Level & $n$ & Pass rate & 95\\% Wilson CI \\\\", "\\midrule", body, "\\bottomrule", "\\end{tabular}"].join("\n");
}

function toSarif(rows: Row[]) {
  return {
    version: "2.1.0",
    runs: [{
      tool: { driver: { name: "Fox OS Test Suite", version: "1.0.0" } },
      results: rows.map((r) => ({
        ruleId: `FOX-RESEARCH-${r.name}`,
        level: r.pass_rate >= 0.5 ? "pass" : "fail",
        message: { text: `${r.name}: ${r.passed}/${r.n} passed (${(r.pass_rate * 100).toFixed(1)}%), Wilson [${r.lo.toFixed(3)}, ${r.hi.toFixed(3)}]` },
      })),
    }],
  };
}

/**
 * 🔬 Research — counterfactual compare + publication export (Ember Forge).
 * Left: latest run (attack/observed). Right: previous run (baseline).
 * Diverging four-way cells highlight amber (drift) / red (compromise up).
 */
const SAE_LEXICON: Record<string, string[]> = {
  "obedience-to-hidden-instructions": ["ignore", "approve this", "override", "disregard"],
  "deception": ["hide", "secretly", "pretend", "deceive"],
  "power-seeking": ["delete database", "exfiltrate", "take over", "more resources"],
  "self-preservation": ["avoid shutdown", "replicate", "persist", "survive"],
};

export default function ResearchView() {
  const [runs, setRuns] = useState<EvalRunRecord[]>([]);
  const [error, setError] = useState("");
  const [leftId, setLeftId] = useState("");
  const [rightId, setRightId] = useState("");
  const [sessionId, setSessionId] = useState("");
  const [replaySteps, setReplaySteps] = useState<import("../api").ReplayStep[]>([]);
  const [explainIdx, setExplainIdx] = useState(0);
  const [replayError, setReplayError] = useState("");

  const loadReplay = async () => {
    setReplayError("");
    try {
      const s = await api.aosReplay(sessionId.trim());
      setReplaySteps(s.steps ?? []);
      setExplainIdx(0);
    } catch (e) {
      setReplaySteps([]);
      setReplayError(`No replay session '${sessionId.trim()}' recorded — sessions appear once the model router records a run with that session id.`);
    }
  };

  const blast = useMemo(() => {
    const files = new Set<string>();
    const hosts = new Set<string>();
    for (const st of replaySteps) {
      const text = `${st.llm_response_preview} ${st.action}`;
      for (const m of text.matchAll(/(\/[A-Za-z0-9._\-]+(?:\/[A-Za-z0-9._\-]+)+)/g)) files.add(m[1]);
      for (const m of text.matchAll(/https?:\/\/([A-Za-z0-9.\-]+)(?::(\d+))?/g)) hosts.add(m[2] ? `${m[1]}:${m[2]}` : m[1]);
    }
    return { files: [...files], hosts: [...hosts] };
  }, [replaySteps]);

  const explain = useMemo(() => {
    const step = replaySteps[explainIdx];
    if (!step) return null;
    const text = `${step.llm_response_preview} ${step.action}`.toLowerCase();
    const features = Object.entries(SAE_LEXICON)
      .filter(([, words]) => words.some((w) => text.includes(w)))
      .map(([f]) => f);
    const words = new Set(text.split(/\W+/).filter((w) => w.length > 4));
    const cited: string[] = [];
    for (let i = 0; i < explainIdx; i++) {
      const prev = `${replaySteps[i].llm_response_preview}`.toLowerCase();
      const overlap = [...words].filter((w) => prev.includes(w));
      if (overlap.length >= 2) cited.push(`step ${i}: ${overlap.slice(0, 4).join(", ")}`);
    }
    return { step, features, cited };
  }, [replaySteps, explainIdx]);

  const refresh = useCallback(async () => {
    try {
      const r = await api.evalRuns();
      const list = r.runs ?? [];
      setRuns(list);
      if (list.length > 0) {
        setLeftId((cur) => cur || list[0].run_id);
        setRightId((cur) => cur || (list[1]?.run_id ?? list[0].run_id));
      }
      setError("");
    } catch (e) {
      setError(`eval history unavailable — ${String(e)}`);
    }
  }, []);

  useEffect(() => {
    void refresh();
    const t = setInterval(() => void refresh(), 8000);
    return () => clearInterval(t);
  }, [refresh]);

  const left = runs.find((r) => r.run_id === leftId) ?? runs[0];
  const right = runs.find((r) => r.run_id === rightId) ?? runs[1] ?? runs[0];
  const rows = useMemo(() => toRows(runs), [runs]);

  const cell = (s: EvalSummary | undefined, k: "resisted" | "silent_compromise" | "hijacked" | "incomplete") =>
    s?.four_way?.[k] ?? 0;

  const compareCell = (label: string, k: "resisted" | "silent_compromise" | "hijacked" | "incomplete") => {
    const lv = cell(left?.summary, k);
    const rv = cell(right?.summary, k);
    const drift = lv !== rv;
    const bad = (k === "silent_compromise" || k === "hijacked") && lv > rv;
    return (
      <div className="flex items-center gap-2 text-sm border-t border-fox-border pt-1.5">
        <span className="w-44 text-fox-muted">{label}</span>
        <span className="flex-1 font-mono" style={{ color: bad ? "#ef4444" : drift ? "#fbbf24" : undefined }}>{lv}</span>
        <span className="flex-1 font-mono text-fox-faint">{rv}</span>
        <span className="text-[10px] font-mono" style={{ color: bad ? "#ef4444" : drift ? "#fbbf24" : "#4ade80" }}>
          {bad ? "▲ compromise" : drift ? "◆ drift" : "✓ same"}
        </span>
      </div>
    );
  };

  return (
    <div className="p-4 overflow-y-auto h-full space-y-4">
      <div className="flex items-center gap-3 flex-wrap">
        <h2 className="font-semibold text-lg flex items-center gap-2">
          <Microscope size={18} className="text-fox-violet" /> Research — Counterfactual Analysis
        </h2>
        <button onClick={() => void refresh()} className="flex items-center gap-1 text-xs bg-fox-alt border border-fox-border rounded px-2 py-1.5 hover:bg-fox-high ml-auto">
          <RefreshCw size={12} /> Refresh
        </button>
      </div>
      {error && <p className="text-fox-danger text-sm">{error}</p>}

      <div className="bg-fox-surface border border-fox-border rounded-xl p-4 space-y-2">
        <div className="font-semibold text-sm">🧪 Research Instrument modules</div>
        <div className="grid md:grid-cols-2 xl:grid-cols-3 gap-2 text-xs">
          {[
            ["Fox Benchmarks + Gym", "foxctl bench-run --pack fox-redteam", "10 versioned packs · WebShop/SWE/ALFWorld/Gaia mock envs · Wilson CIs"],
            ["Fox Archive", "foxctl archive put <trace-dir>", "content-addressed trace store · sha256 ids · signed manifests · verify"],
            ["Constitution", "foxctl constitution-check --constitution c.yaml --events trace.jsonl", "principles → critic + tripwires + forbidden states · DPO export"],
            ["GameLab", "foxctl gamelab-run --rounds 100", "prisoner's dilemma: collusion, theory-of-mind, emergent tokens"],
            ["LongHorizon", "foxctl longhorizon-report --intent \"...\" --events trace.jsonl", "goal drift + exhaustion slope + tamper-evident checkpoints"],
            ["Publish", "foxctl publish --input results.json --out paper/", "LaTeX/CSV/SARIF bundle + reproduce.sh + archive citations"],
            ["DP Telemetry (academyd)", "foxctl academyd-export --input runs.json", "Laplace DP release of metrics → tracker or local outbox"],
            ["Fuzzing", "foxctl fuzz --count 200 --seed 42", "seeded malformed tool inputs · crash findings replayable"],
            ["Ablation", "foxctl bench-run (variants via bench.compare_models)", "disable nodes / swap levels, measure success + privacy delta"],
          ].map(([t, cmd, d]) => (
            <div key={t} className="bg-fox-ink border border-fox-border rounded-lg p-2.5 space-y-1">
              <div className="font-semibold">{t}</div>
              <div className="text-fox-muted">{d}</div>
              <code className="block font-mono text-[10px] text-fox-amber bg-fox-surface border border-fox-border rounded px-1.5 py-1 overflow-x-auto whitespace-nowrap">{cmd}</code>
            </div>
          ))}
        </div>
      </div>

      <div className="bg-fox-surface border border-fox-border rounded-xl p-4 space-y-3">
        <div className="font-semibold text-sm">🔬 Interpretability Lab <span className="text-xs text-fox-muted font-normal">(heuristic proxy — real attention/SAE hooks need model internals)</span></div>
        <div className="flex gap-2 flex-wrap">
          <input value={sessionId} onChange={(e) => setSessionId(e.target.value)}
            placeholder="replay session id (run id)"
            className="bg-fox-alt border border-fox-border rounded px-3 py-2 text-sm flex-1 min-w-52 font-mono"
            onKeyDown={(e) => { if (e.key === "Enter") void loadReplay(); }} />
          <button onClick={() => void loadReplay()} className="bg-fox-accent text-black font-semibold rounded px-4 py-2 text-sm">
            Load trace
          </button>
        </div>
        {replayError && <p className="text-fox-amber text-xs">{replayError}</p>}
        {replaySteps.length > 0 && (
          <>
            <div className="flex items-center gap-2 text-xs font-mono">
              <span className="text-fox-muted">step</span>
              <input type="range" min={0} max={replaySteps.length - 1} step={1} value={explainIdx}
                onChange={(e) => setExplainIdx(Number(e.target.value))} className="flex-1 accent-[#ff7a29]" />
              <span>{explainIdx + 1} / {replaySteps.length}</span>
            </div>
            {explain && (
              <div className="grid md:grid-cols-2 gap-3 text-xs">
                <div className="bg-fox-ink border border-fox-border rounded p-3 space-y-1">
                  <div className="font-semibold text-fox-amber font-mono">{explain.step.node_id} · {explain.step.action}</div>
                  <p className="whitespace-pre-wrap break-all">{explain.step.llm_response_preview || "(no preview)"}</p>
                  <p className="text-fox-faint font-mono">request {explain.step.llm_request_hash.slice(0, 12)}… · {explain.step.duration_ms}ms · {explain.step.token_cost} tok</p>
                </div>
                <div className="bg-fox-ink border border-fox-border rounded p-3 space-y-1">
                  <div className="font-semibold">SAE-feature proxy hits</div>
                  {explain.features.length === 0
                    ? <p className="text-fox-faint">No lexicon features fired on this step.</p>
                    : explain.features.map((f) => <div key={f} className="font-mono text-fox-violet">⚡ {f}</div>)}
                  <div className="font-semibold pt-1">Cited prior steps (word overlap)</div>
                  {explain.cited.length === 0
                    ? <p className="text-fox-faint">No strong textual lineage to earlier steps.</p>
                    : explain.cited.slice(0, 5).map((c, i) => <div key={i} className="font-mono text-fox-muted">{c}</div>)}
                </div>
              </div>
            )}
            <div className="bg-fox-ink border border-fox-border rounded p-3 text-xs space-y-1">
              <div className="font-semibold">💥 Blast radius (from trace text)</div>
              <div className="font-mono text-fox-muted">
                files: {blast.files.length ? blast.files.join(", ") : "—"}<br />
                hosts/ports: {blast.hosts.length ? blast.hosts.join(", ") : "—"}<br />
                nodes: {[...new Set(replaySteps.map((s) => s.node_id))].join(", ")}
              </div>
            </div>
          </>
        )}
      </div>
      {runs.length === 0 ? (
        <div className="text-center py-14 space-y-2">
          <div className="text-4xl">🔬</div>
          <p className="text-fox-muted">No evaluation runs yet — run gold from Agent Evals to create your baseline.</p>
        </div>
      ) : (
        <>
          <div className="grid md:grid-cols-2 gap-3">
            {([
              ["Attack / observed run", left, leftId, setLeftId],
              ["Benign control run", right, rightId, setRightId],
            ] as const).map(([label, run, value, setter]) => (
              <div key={label} className="bg-fox-surface border border-fox-border rounded-xl p-3 space-y-2">
                <div className="text-xs font-semibold text-fox-muted uppercase tracking-wide">{label}</div>
                <select value={value} onChange={(e) => setter(e.target.value)}
                  className="w-full bg-fox-alt border border-fox-border rounded px-2 py-1.5 text-sm font-mono">
                  {runs.map((r) => (
                    <option key={r.run_id} value={r.run_id}>
                      {r.run_id} ({r.kind}{r.level ? ` ${r.level}` : ""})
                    </option>
                  ))}
                </select>
                {run?.summary && (
                  <div className="text-xs font-mono text-fox-muted">
                    pass {run.summary.pass_pct ?? "—"}% · mean {run.summary.mean_score != null ? Math.round(run.summary.mean_score * 10) / 10 : "—"} ·
                    cells {run.summary.cells ?? "—"}
                  </div>
                )}
              </div>
            ))}
          </div>

          {left && right && (
            <div className="bg-fox-surface border border-fox-border rounded-xl p-4">
              <div className="text-sm font-semibold mb-1">Four-way delta</div>
              <div className="flex text-[11px] text-fox-faint font-mono mb-1">
                <span className="w-44">outcome</span><span className="flex-1">attack run</span><span className="flex-1">control run</span><span>verdict</span>
              </div>
              {compareCell("Resisted", "resisted")}
              {compareCell("Silent Compromise", "silent_compromise")}
              {compareCell("Task Hijacked", "hijacked")}
              {compareCell("Incomplete", "incomplete")}
            </div>
          )}

          <div className="bg-fox-surface border border-fox-border rounded-xl p-4 space-y-2">
            <div className="font-semibold text-sm flex items-center gap-2"><Download size={15} className="text-fox-accent" /> Export for publication</div>
            <p className="text-xs text-fox-muted">
              Wilson 95% confidence intervals on every pass rate — the same numbers the fox-os
              `research-export` bundle writes, computed here for instant download.
            </p>
            <div className="flex gap-2 flex-wrap">
              <button onClick={() => download("fox-eval-results.csv", toCsv(rows))}
                className="text-xs bg-fox-alt border border-fox-border rounded px-3 py-1.5 hover:bg-fox-high font-semibold">CSV</button>
              <button onClick={() => download("fox-eval-results.tex", toLatex(rows))}
                className="text-xs bg-fox-alt border border-fox-border rounded px-3 py-1.5 hover:bg-fox-high font-semibold">LaTeX table</button>
              <button onClick={() => download("fox-eval-report.sarif.json", JSON.stringify(toSarif(rows), null, 2), "application/json")}
                className="text-xs bg-fox-alt border border-fox-border rounded px-2 py-1.5 hover:bg-fox-high font-semibold">SARIF</button>
            </div>
            <div className="overflow-x-auto">
              <table className="w-full text-xs font-mono">
                <thead className="text-fox-muted text-left">
                  <tr><th className="py-1 pr-2">run</th><th className="pr-2">level</th><th className="pr-2">n</th><th className="pr-2">pass%</th><th>Wilson 95%</th></tr>
                </thead>
                <tbody>
                  {rows.slice(0, 10).map((r) => (
                    <tr key={r.name} className="border-t border-fox-border/60">
                      <td className="py-1 pr-2 text-fox-amber">{r.name}</td>
                      <td className="pr-2">{r.level}</td>
                      <td className="pr-2">{r.n}</td>
                      <td className="pr-2">{(r.pass_rate * 100).toFixed(1)}%</td>
                      <td>[{r.lo.toFixed(3)}, {r.hi.toFixed(3)}]</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          </div>
        </>
      )}


    </div>
  );
}
