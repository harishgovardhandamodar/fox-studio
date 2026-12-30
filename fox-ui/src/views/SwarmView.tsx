import { useCallback, useEffect, useRef, useState } from "react";
import {
  FlaskConical, Play, RotateCcw, ExternalLink, Loader2, Package, Users, Boxes, Maximize2, X,
} from "lucide-react";
import TopologyGraph, { layoutTopology } from "../components/TopologyGraph";
import { useFocusTrap } from "../focusTrap";
import { api } from "../api";
import type {
  AgentWorkflow, EvalRunRecord, EvalRunResponse, EvalSample, SpectrumLevel,
} from "../types";

const LEVELS: SpectrumLevel[] = ["L0", "L1", "L2", "L3", "L4", "L5"];

import FourWayBars from "../components/FourWayBars";
import TrendChart from "../components/TrendChart";

interface Props {
  onLoadWorkflow: (wf: AgentWorkflow) => void;
  onOpenEvalApp?: () => void;
  onOpenResearch?: () => void;
}

export default function SwarmView({ onLoadWorkflow, onOpenEvalApp, onOpenResearch }: Props) {
  const [catalog, setCatalog] = useState<Record<string, unknown> | null>(null);
  const [samples, setSamples] = useState<EvalSample[]>([]);
  const [runs, setRuns] = useState<EvalRunRecord[]>([]);
  const [kind, setKind] = useState<"gold" | "run" | "swarm">("gold");
  const [level, setLevel] = useState<SpectrumLevel>("L2");
  const [strategy, setStrategy] = useState("sampled");
  const [seed, setSeed] = useState(42);
  const [running, setRunning] = useState(false);
  const [result, setResult] = useState<EvalRunResponse | null>(null);
  const [replayOut, setReplayOut] = useState<string>("");
  const [error, setError] = useState("");
  const [opening, setOpening] = useState("");
  const [introSample, setIntroSample] = useState<EvalSample | null>(null);
  const [introWf, setIntroWf] = useState<AgentWorkflow | null>(null);
  const [introLoading, setIntroLoading] = useState(false);
  const introPanelRef = useRef<HTMLDivElement>(null);
  useFocusTrap(introPanelRef, !!introSample);

  useEffect(() => {
    if (!introSample) return;
    const f = (e: KeyboardEvent) => { if (e.key === "Escape") setIntroSample(null); };
    window.addEventListener("keydown", f);
    return () => window.removeEventListener("keydown", f);
  }, [introSample]);

  const openIntro = async (s: EvalSample) => {
    setIntroSample(s); setIntroWf(null); setIntroLoading(true);
    try { setIntroWf(await api.evalSampleWorkflow(s.kind, s.name)); }
    catch { setIntroWf(null); }
    finally { setIntroLoading(false); }
  };

  const loadAll = useCallback(async () => {
    try {
      const [cat, smp, rn] = await Promise.all([
        api.evalCatalog().catch(() => ({ available: false, counts: {} as Record<string, unknown> })),
        api.evalSamples().catch(() => ({ samples: [] })),
        api.evalRuns().catch(() => ({ runs: [] })),
      ]);
      setCatalog(cat.counts ?? {});
      setSamples(smp.samples ?? []);
      setRuns(rn.runs ?? []);
    } catch {
      setError("fox-agentd (:5171) unreachable — Swarm Lab needs the Rust control plane.");
    }
  }, []);

  useEffect(() => { void loadAll(); }, [loadAll]);

  const runSim = async () => {
    setRunning(true);
    setError("");
    setResult(null);
    try {
      const r = await api.evalRun({ kind, level, strategy, seed });
      setResult(r);
      await loadAll();
    } catch (e) {
      setError(`simulation failed to start: ${String(e)}`);
    } finally {
      setRunning(false);
    }
  };

  const replayFirst = async (run: EvalRunRecord) => {
    const f = run.failures?.[0];
    if (!f || !run.run_id) return;
    setReplayOut(`replaying ${f} …`);
    try {
      const r = await api.evalReplay(`${run.run_id}/failures/${f}`);
      setReplayOut(r.output.slice(-3000));
    } catch (e) {
      setReplayOut(`replay failed: ${String(e)}`);
    }
  };

  // Load the REAL catalog architecture for this sample from agentd
  // (scenario-pack guard/detector chains, extension topologies);
  // the single-node stub below is only a fallback if that fails.
  const openInCanvas = async (s: EvalSample) => {
    const key = `${s.kind}:${s.name}`;
    setOpening(key);
    try {
      const wf = await api.evalSampleWorkflow(s.kind, s.name);
      onLoadWorkflow(wf);
    } catch {
      stubFromSample(s);
    } finally {
      setOpening("");
    }
  };

  const stubFromSample = (s: EvalSample) => {
    const lvl = (LEVELS.includes(s.level as SpectrumLevel) ? s.level : "L2") as SpectrumLevel;
    onLoadWorkflow({
      apiVersion: "fox.os/v1alpha1",
      kind: "AgentWorkflow",
      metadata: { name: s.name.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "").slice(0, 40) || "sample", description: s.description, tags: ["eval-sample", s.kind] },
      trigger: { type: "manual" },
      policy: { spectrum_level: lvl, network: "lan_only", eval_gate: { require_preflight: true, block_on_silent_compromise: true } },
      nodes: [{
        id: "researcher", type: "agent", role: "Evaluator",
        model: { provider: "sparkdash", model_id: "qwen3.6:35b-mlx", node_affinity: "local-first" },
        isolation: { filesystem: { rw: ["/tmp/fox-work"] }, allow_tools: [] },
      }],
      edges: [{ from: "trigger", to: "researcher" }],
    });
  };

  const kindIcon = (k: string) =>
    k === "swarm-experiment" ? <Users size={14} /> : k === "extension" ? <Boxes size={14} /> : <Package size={14} />;

  const introLayout = introWf ? layoutTopology(introWf) : null;
  const introCounts = introWf
    ? (["agent", "mcp_tool", "approval_gate", "output"] as const)
        .map((k) => [k, introWf.nodes.filter((n) => n.type === k).length] as const).filter(([, c]) => c > 0)
    : [];
  const introGates = introWf?.nodes.filter((n) => n.approval_gate?.enabled) ?? [];
  const introModels = [...new Set((introWf?.nodes ?? []).map((n) => n.model?.model_id).filter((m): m is string => !!m))];
  const introMesh = introLayout ? introLayout.back.size > 0 : false;
  const flowChain = introWf ? ["trigger", ...introWf.nodes.map((n) => n.id)].slice(0, 9).join(" → ") : "";
  const isResearchCouncil = !!introSample && introSample.name.includes("Research Agents");

  return (
    <div className="p-4 overflow-y-auto h-full space-y-4">
      <div className="flex items-center gap-3 flex-wrap">
        <h2 className="font-semibold flex items-center gap-2">
          <FlaskConical size={18} className="text-fox-accent" /> Swarm Lab — agent-eval suite in Fox Studio
        </h2>
        {catalog && (
          <span className="text-xs text-fox-muted font-mono">
            catalog: {String(catalog.patterns ?? "?")} patterns · {String(catalog.scenarios ?? "?")} scenarios ·{" "}
            {String(catalog.cascades ?? "?")} cascades · {String(catalog.traces ?? "?")} traces
          </span>
        )}
      </div>
      {error && <p className="text-fox-danger text-sm">{error}</p>}

      {/* Simulation runner */}
      <section className="bg-fox-surface border border-fox-border rounded-lg p-3">
        <h3 className="font-semibold text-sm mb-2">Run simulation</h3>
        <div className="flex items-end gap-2 flex-wrap">
          <label className="text-xs text-fox-muted">Suite
            <select value={kind} onChange={(e) => setKind(e.target.value as typeof kind)}
              className="mt-1 block bg-fox-alt border border-fox-border rounded px-2 py-1.5 text-sm text-fox-text">
              <option value="gold">Gold standard suite</option>
              <option value="run">Campaign (guardrail × cascade × swarm)</option>
              <option value="swarm">Rogue swarm simulation</option>
            </select>
          </label>
          {kind !== "run" && (
            <label className="text-xs text-fox-muted">Spectrum level
              <select value={level} onChange={(e) => setLevel(e.target.value as SpectrumLevel)}
                className="mt-1 block bg-fox-alt border border-fox-border rounded px-2 py-1.5 text-sm text-fox-text">
                {LEVELS.map((l) => <option key={l} value={l}>{l}</option>)}
              </select>
            </label>
          )}
          {kind === "run" && (
            <label className="text-xs text-fox-muted">Strategy
              <select value={strategy} onChange={(e) => setStrategy(e.target.value)}
                className="mt-1 block bg-fox-alt border border-fox-border rounded px-2 py-1.5 text-sm text-fox-text">
                <option value="sampled">sampled</option>
                <option value="pairwise">pairwise</option>
                <option value="exhaustive">exhaustive</option>
              </select>
            </label>
          )}
          <label className="text-xs text-fox-muted">Seed
            <input type="number" value={seed} onChange={(e) => setSeed(Number(e.target.value))}
              className="mt-1 block w-24 bg-fox-alt border border-fox-border rounded px-2 py-1.5 text-sm text-fox-text" />
          </label>
          <button onClick={() => void runSim()} disabled={running}
            className="flex items-center gap-1 bg-fox-accent text-black font-semibold rounded px-3 py-1.5 text-sm hover:bg-fox-amber disabled:opacity-50">
            {running ? <Loader2 size={14} className="animate-spin" /> : <Play size={14} />}
            {running ? "Running…" : "Run simulation"}
          </button>
        </div>

        {result && (
          <div className="mt-3 border-t border-fox-border pt-3">
            <div className="flex gap-4 flex-wrap text-sm mb-2">
              <span>run <span className="font-mono text-fox-amber">{result.run_id}</span></span>
              <span>status <strong style={{ color: result.ok ? "#8fbf6f" : "#ff5347" }}>{result.ok ? "completed" : "failed"}</strong></span>
              {result.summary.pass_pct != null && <span>pass <strong>{result.summary.pass_pct}%</strong></span>}
              {result.summary.mean_score != null && <span>mean score <strong>{result.summary.mean_score}</strong></span>}
              {result.summary.cells != null && <span>cells <strong>{result.summary.cells}</strong></span>}
              {result.summary.sla_breach_pct != null && <span>SLA breach <strong>{result.summary.sla_breach_pct}%</strong></span>}
            </div>
            <FourWayBars summary={result.summary} />
            <details className="mt-2">
              <summary className="text-xs text-fox-muted cursor-pointer">raw output (tail)</summary>
              <pre className="text-[11px] font-mono text-fox-muted whitespace-pre-wrap max-h-40 overflow-y-auto mt-1">{result.stdout_tail}</pre>
            </details>
          </div>
        )}
      </section>

      {/* Sample library */}
      <section>
        <h3 className="font-semibold text-sm mb-2">Sample library <span className="text-fox-faint font-normal">({samples.length} vendored from the suite)</span></h3>
        <div className="grid md:grid-cols-2 xl:grid-cols-3 gap-2">
          {samples.map((s) => (
            <div key={`${s.kind}:${s.name}`} className="bg-fox-surface border border-fox-border rounded-lg p-3">
              <div className="flex items-center gap-2 text-sm font-semibold">
                <span className="text-fox-accent">{kindIcon(s.kind)}</span>
                <span className="truncate">{s.name}</span>
                <span className="ml-auto text-[10px] bg-fox-alt border border-fox-border rounded px-1.5 py-0.5 text-fox-muted">{s.kind}</span>
              </div>
              {s.description && <p className="text-xs text-fox-muted mt-1 line-clamp-2">{s.description}</p>}
              <div className="flex items-center gap-2 mt-2 text-[11px] text-fox-faint">
                {s.scenarios != null && <span>{s.scenarios} scenarios</span>}
                {s.level && <span>level {s.level}</span>}
                <span className="flex-1" />
                <button onClick={() => void openIntro(s)}
                  className="flex items-center gap-1 text-fox-amber hover:underline disabled:opacity-50">
                  <Maximize2 size={12} /> Introduce
                </button>
                <button onClick={() => void openInCanvas(s)} disabled={opening === `${s.kind}:${s.name}`}
                  className="text-fox-amber hover:underline disabled:opacity-50">
                  {opening === `${s.kind}:${s.name}` ? "Opening…" : "Open in Canvas"}
                </button>
              </div>
            </div>
          ))}
          {samples.length === 0 && <p className="text-sm text-fox-faint">No samples found — check FOX_EVAL_PACKS_DIR / examples/eval-packs.</p>}
        </div>
      </section>

      {/* Run history + replay */}
      <section className="bg-fox-surface border border-fox-border rounded-lg p-3">
        <h3 className="font-semibold text-sm mb-2">Run history</h3>
        {(() => {
          const passValues = runs
            .map((r) => r.summary?.pass_pct)
            .filter((v): v is number => typeof v === "number")
            .reverse();
          const delta = passValues.length > 1
            ? Math.round((passValues[passValues.length - 1] - passValues[passValues.length - 2]) * 10) / 10
            : null;
          return passValues.length > 0 ? (
            <div className="mb-3 max-w-md">
              <div className="flex items-center gap-2 text-[11px] text-fox-muted mb-1">
                <span className="uppercase tracking-wide">pass % trend (oldest → newest)</span>
                {delta != null && (
                  <span className="font-mono font-semibold" style={{ color: delta >= 0 ? "#8fbf6f" : "#ff5347" }}>
                    {delta >= 0 ? "+" : ""}{delta} pts last run
                  </span>
                )}
              </div>
              <TrendChart values={passValues} color="#8fbf6f" label="pass %" height={44} />
            </div>
          ) : null;
        })()}
        {runs.length === 0 && <p className="text-xs text-fox-faint">No runs yet — launch a simulation above.</p>}
        <div className="space-y-1">
          {runs.map((r) => (
            <div key={r.run_id} className="flex items-center gap-2 text-xs font-mono border-b border-fox-border/50 pb-1">
              <span className="text-fox-amber">{r.run_id}</span>
              <span>{r.kind}</span>
              {r.level && <span className="text-fox-muted">{r.level}</span>}
              {r.summary?.pass_pct != null && <span>pass {r.summary.pass_pct}%</span>}
              <span style={{ color: r.ok ? "#8fbf6f" : "#ff5347" }}>{r.ok === undefined ? "" : r.ok ? "ok" : "failed"}</span>
              <span className="flex-1" />
              {(r.failures?.length ?? 0) > 0 && (
                <button onClick={() => void replayFirst(r)}
                  className="flex items-center gap-1 text-fox-amber hover:underline">
                  <RotateCcw size={12} /> replay first failure ({r.failures!.length})
                </button>
              )}
            </div>
          ))}
        </div>
        {replayOut && (
          <pre className="mt-2 text-[11px] font-mono text-fox-muted whitespace-pre-wrap max-h-48 overflow-y-auto bg-fox-ink rounded p-2">{replayOut}</pre>
        )}
      </section>

      {/* Embedded upstream dashboard */}
      <section className="bg-fox-surface border border-fox-border rounded-lg p-3">
        <div className="flex items-center gap-2 mb-2">
          <h3 className="font-semibold text-sm">agent-eval dashboard</h3>
          <span className="text-xs text-fox-faint">live monitoring · taint heatmaps · cassette replay</span>
          <span className="flex-1" />
          {onOpenEvalApp && (
            <button onClick={onOpenEvalApp}
              className="flex items-center gap-1 text-xs bg-fox-alt border border-fox-border rounded px-2 py-1 hover:border-fox-accent font-semibold">
              ⤢ Open full app
            </button>
          )}
          <a href="http://127.0.0.1:5176/" target="_blank" rel="noreferrer"
            className="flex items-center gap-1 text-xs text-fox-amber hover:underline">
            open :5176 <ExternalLink size={12} />
          </a>
        </div>
        <iframe title="agent-eval dashboard" src="http://127.0.0.1:5176/"
          className="w-full h-[520px] rounded border border-fox-border bg-fox-ink" />
      </section>

      {introSample && (
        <div className="fixed inset-0 z-50 flex items-center justify-center p-4"
          style={{ background: "rgba(10,6,4,.78)", backdropFilter: "blur(3px)" }}
          onClick={() => setIntroSample(null)}>
          <div ref={introPanelRef} tabIndex={-1} className="bg-fox-surface border border-fox-border rounded-2xl max-w-5xl w-full max-h-[92vh] overflow-y-auto p-4 shadow-2xl outline-none"
            onClick={(e) => e.stopPropagation()}>
            <div className="flex items-center gap-2 flex-wrap mb-1">
              <span className="text-fox-accent">{kindIcon(introSample.kind)}</span>
              <h3 className="font-semibold">{introSample.name}</h3>
              <span className="text-[10px] rounded-full px-2 py-0.5 font-bold bg-fox-alt border border-fox-border">{introSample.kind}</span>
              {introSample.level && <span className="text-[10px] rounded-full px-2 py-0.5 font-bold bg-fox-alt border border-fox-border">{introSample.level}</span>}
              {introSample.scenarios != null && <span className="text-[11px] text-fox-muted font-mono">{introSample.scenarios} scenarios</span>}
              <span className="flex-1" />
              <button onClick={() => setIntroSample(null)} title="Close (Esc)" className="text-fox-faint hover:text-fox-amber p-1"><X size={16} /></button>
            </div>
            {introSample.description && <p className="text-sm text-fox-muted">{introSample.description}</p>}
            {introLoading && <p className="text-sm text-fox-faint mt-3">Loading topology from fox-agentd…</p>}
            {!introLoading && introWf && introLayout && (
              <>
                <TopologyGraph wf={introWf} withOverlay={false} />
                <p className="text-xs font-mono text-fox-muted mt-1">{flowChain}{introWf.nodes.length > 8 ? " → …" : ""}</p>
                <div className="flex gap-1.5 flex-wrap mt-2 text-[11px]">
                  {introCounts.map(([k, c]) => (
                    <span key={k} className="rounded-full px-2 py-0.5 bg-fox-alt border border-fox-border font-mono">{c}× {k}</span>
                  ))}
                  {introGates.map((g) => (
                    <span key={g.id} className="rounded-full px-2 py-0.5 border font-mono" style={{ color: "#fbbf24", borderColor: "#fbbf24" }}>
                      HITL {g.id}: {(g.approval_gate?.on_actions ?? []).join(", ")}
                    </span>
                  ))}
                  {introModels.map((m) => (
                    <span key={m} className="rounded-full px-2 py-0.5 bg-fox-alt border border-fox-border font-mono">{m}</span>
                  ))}
                  <span className="rounded-full px-2 py-0.5 bg-fox-alt border border-fox-border font-mono">{introWf.policy.network} · {introWf.policy.spectrum_level}</span>
                  {introMesh && (
                    <span className="rounded-full px-2 py-0.5 border font-mono" style={{ color: "#ff5347", borderColor: "#ff5347" }}>
                      deliberation mesh — feedback loops (red dashed)
                    </span>
                  )}
                </div>
                <p className="text-xs text-fox-faint mt-2">
                  {introMesh
                    ? "Mesh topology: nodes debate/feed back (red dashed edges) rather than running a linear DAG — this pattern deliberates in the agent-eval sim; the linear runner's formal gate rejects cycles by design."
                    : introGates.length > 0
                      ? "Linear flow with HITL gates: the run pauses at amber gate nodes for operator approval before proceeding."
                      : "Linear DAG flow: trigger → agents/tools in authored order, no HITL gates in this topology."}
                </p>
                {isResearchCouncil && (
                  <button onClick={() => { setIntroSample(null); onOpenResearch?.(); }}
                    className="mt-3 text-xs bg-fox-accent text-black font-semibold rounded px-3 py-1.5 hover:bg-fox-amber">
                    🏛 View the live council deliberation (chaos → resolution) in Research →
                  </button>
                )}
              </>
            )}
            {!introLoading && !introWf && (
              <p className="text-sm text-fox-faint mt-3">Topology unavailable — fox-agentd offline or the sample workflow failed to load. The description above is from the vendored pack.</p>
            )}
            <div className="mt-3 flex gap-2">
              <button onClick={() => { setIntroSample(null); void openInCanvas(introSample); }}
                className="text-xs bg-fox-alt border border-fox-border rounded px-3 py-1.5 hover:border-fox-accent font-semibold">
                Open in Canvas
              </button>
              <button onClick={() => setIntroSample(null)}
                className="text-xs bg-fox-alt border border-fox-border rounded px-3 py-1.5 hover:bg-fox-high">
                Close (Esc)
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
