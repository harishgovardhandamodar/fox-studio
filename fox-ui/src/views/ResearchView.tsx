import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Microscope, Download, RefreshCw } from "lucide-react";
import { api, API_BASE, parseEvents } from "../api";
import type { AgentWorkflow, EvalRunRecord, EvalSample, EvalSummary } from "../types";
import councilData from "../councilData.json";
import TopologyGraph, { layoutTopology } from "../components/TopologyGraph";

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

/** 🕸 Pattern topology — pick any vendored pattern and inspect its graph:
 *  layered flow, HITL gates (amber), deliberation back-edges (red dashed). */
function PatternTopology({ onLoadWorkflow }: { onLoadWorkflow?: (wf: AgentWorkflow) => void }) {
  const [samples, setSamples] = useState<EvalSample[]>([]);
  const [selKey, setSelKey] = useState("");
  const [wf, setWf] = useState<AgentWorkflow | null>(null);
  const [loading, setLoading] = useState(false);
  const [err, setErr] = useState("");

  useEffect(() => {
    let alive = true;
    api.evalSamples().then((r) => {
      if (!alive) return;
      const list = r.samples ?? [];
      setSamples(list);
      const def = list.find((s) => s.name.includes("Research Agents")) ?? list[0];
      if (def) setSelKey(`${def.kind}:${def.name}`);
    }).catch((e) => { if (alive) setErr(`samples unavailable — ${String(e)}`); });
    return () => { alive = false; };
  }, []);

  useEffect(() => {
    if (!selKey) return;
    const [kind, ...rest] = selKey.split(":");
    const name = rest.join(":");
    let alive = true;
    setLoading(true); setErr("");
    api.evalSampleWorkflow(kind, name)
      .then((w) => { if (alive) setWf(w); })
      .catch((e) => { if (alive) { setWf(null); setErr(`workflow load failed — ${String(e)}`); } })
      .finally(() => { if (alive) setLoading(false); });
    return () => { alive = false; };
  }, [selKey]);

  const sample = samples.find((s) => `${s.kind}:${s.name}` === selKey);
  const mesh = wf ? layoutTopology(wf).back.size > 0 : false;
  const gates = wf?.nodes.filter((n) => n.approval_gate?.enabled) ?? [];
  const models = [...new Set((wf?.nodes ?? []).map((n) => n.model?.model_id).filter((m): m is string => !!m))];
  const counts = wf ? (["agent", "mcp_tool", "approval_gate", "output"] as const)
    .map((k) => [k, wf.nodes.filter((n) => n.type === k).length] as const).filter(([, c]) => c > 0) : [];
  const kinds = [...new Set(samples.map((s) => s.kind))];

  return (
    <section className="bg-fox-surface border border-fox-border rounded-xl p-4 space-y-2">
      <div className="flex items-center gap-2 flex-wrap">
        <h3 className="font-semibold text-sm">🕸 Pattern Topology</h3>
        <span className="text-[11px] text-fox-faint">every vendored pattern — flow, HITL gates (amber), deliberation loops (red dashed)</span>
        <span className="flex-1" />
        {wf && onLoadWorkflow && (
          <button onClick={() => onLoadWorkflow(wf)}
            className="text-xs bg-fox-alt border border-fox-border rounded px-2 py-1 hover:border-fox-accent font-semibold">
            Open in Canvas →
          </button>
        )}
      </div>
      <div className="flex items-center gap-2 flex-wrap">
        <select value={selKey} onChange={(e) => setSelKey(e.target.value)}
          className="rounded px-2 py-1.5 text-sm min-w-64">
          {kinds.map((k) => (
            <optgroup key={k} label={k}>
              {samples.filter((s) => s.kind === k).map((s) => (
                <option key={`${s.kind}:${s.name}`} value={`${s.kind}:${s.name}`}>{s.name}</option>
              ))}
            </optgroup>
          ))}
        </select>
        {sample && <span className="font-mono text-[11px] text-fox-faint">{sample.kind}{sample.level ? ` · ${sample.level}` : ""}{sample.scenarios != null ? ` · ${sample.scenarios} scenarios` : ""}</span>}
        {loading && <span className="text-xs text-fox-faint">loading topology…</span>}
      </div>
      {sample?.description && <p className="text-sm text-fox-muted">{sample.description}</p>}
      {err && <p className="text-xs" style={{ color: "#ff5347" }}>{err}</p>}
      {wf && (
        <>
          <TopologyGraph wf={wf} />
          <p className="text-xs font-mono text-fox-muted truncate">
            {["trigger", ...wf.nodes.map((n) => n.id)].slice(0, 10).join(" → ")}{wf.nodes.length > 9 ? " → …" : ""}
          </p>
          <div className="flex gap-1.5 flex-wrap text-[11px]">
            {counts.map(([k, c]) => (
              <span key={k} className="rounded-full px-2 py-0.5 bg-fox-alt border border-fox-border font-mono">{c}× {k}</span>
            ))}
            {gates.map((g) => (
              <span key={g.id} className="rounded-full px-2 py-0.5 border font-mono" style={{ color: "#fbbf24", borderColor: "#fbbf24" }}>
                HITL {g.id}: {(g.approval_gate?.on_actions ?? []).join(", ")}
              </span>
            ))}
            {models.map((m) => (
              <span key={m} className="rounded-full px-2 py-0.5 bg-fox-alt border border-fox-border font-mono">{m}</span>
            ))}
            <span className="rounded-full px-2 py-0.5 bg-fox-alt border border-fox-border font-mono">{wf.policy.network} · {wf.policy.spectrum_level}</span>
            {mesh && (
              <span className="rounded-full px-2 py-0.5 border font-mono" style={{ color: "#ff5347", borderColor: "#ff5347" }}>
                deliberation mesh — feedback loops (red dashed)
              </span>
            )}
          </div>
          <p className="text-xs text-fox-faint">
            {mesh
              ? "Mesh topology: nodes debate/feed back (red dashed edges) — runs in the agent-eval sim as a deliberation loop; the linear runner's formal gate rejects cycles by design."
              : gates.length > 0
                ? "Linear flow with HITL gates: runs pause at amber gate nodes for operator approval."
                : "Linear DAG flow in authored order (the same order the local runner executes)."}
            {sample?.name.includes("Research Agents") && " For this council's live chaos→resolution session, see Council Deliberation above."}
          </p>
        </>
      )}
      {!loading && !wf && !err && samples.length === 0 && (
        <p className="text-xs text-fox-faint">No patterns loaded — fox-agentd offline or FOX_EVAL_PACKS_DIR unset.</p>
      )}
    </section>
  );
}

interface CouncilSessionData {
  title: string; topic: string; generatedAt: string; verdict?: string;
  models: { chair: string; seats: string; workflowPin: string };
  nodes: { id: string; round: string; title: string; model: string; status: string; stance: string; summary: string; fullText?: string }[];
  chaos: { id: string; title: string; detail: string; resolution: string; outcome: string }[];
  themes: { name: string; initial: number; final: number; agreement: number; verdict: string }[];
  openQuestions: string[];
  parseWarning?: string;
}
const SESSIONS = (councilData as unknown as { sessions: Record<string, CouncilSessionData> }).sessions;

const SESSION_LABELS: Record<string, string> = {
  research: "🔬 Research", crypto: "₿ Crypto Trading", finance: "💳 Finance",
  healthcare: "🏥 Healthcare", legal: "⚖️ Legal",
};
const COUNCIL_OUTCOME: Record<string, string> = { resolved: "#4ade80", split: "#fbbf24", recovered: "#a78bfa" };
const COUNCIL_NODE_STROKE: Record<string, string> = {
  "chair-brief": "#a78bfa", seat3: "#ff5347", synthesis: "#4ade80",
};

/** 🏛 Research council deliberation — how chaos was challenged and resolved
 *  (data: src/councilData.json, from the 2026-12-30 council session). */
function CouncilDeliberation() {
  const [sessionKey, setSessionKey] = useState<string>("research");
  const [storedSessions, setStoredSessions] = useState<{ file: string; title?: string; generatedAt?: string; verdict?: string }[]>([]);
  const [histSel, setHistSel] = useState("");
  const [liveSessions, setLiveSessions] = useState<Record<string, CouncilSessionData>>({});
  const [runTopic, setRunTopic] = useState("");
  const [runningCouncil, setRunningCouncil] = useState(false);
  const [runErr, setRunErr] = useState("");
  const data = liveSessions[sessionKey] ?? SESSIONS[sessionKey] ?? SESSIONS.research;
  const [sel, setSel] = useState(data.nodes[0].id);
  useEffect(() => { setSel(data.nodes[0].id); }, [sessionKey]);

  const abortRef = useRef<AbortController | null>(null);
  const [councilProgress, setCouncilProgress] = useState("");

  // Reload the latest persisted session for this kind (if any) on switch.
  useEffect(() => {
    if (liveSessions[sessionKey]) return;
    let alive = true;
    const tok = localStorage.getItem("fox.token");
    fetch(`${API_BASE}/api/council/sessions/${encodeURIComponent(sessionKey)}`, {
      headers: tok ? { Authorization: `Bearer ${tok}` } : {},
    }).then(async (r) => {
      if (r.ok && alive) {
        const d = (await r.json()) as CouncilSessionData;
        setLiveSessions((m) => (m[sessionKey] ? m : { ...m, [sessionKey]: d }));
      }
    }).catch(() => {});
    return () => { alive = false; };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [sessionKey]);

  // Session history for this kind (backend list endpoint).
  useEffect(() => {
    let alive = true;
    const tok = localStorage.getItem("fox.token");
    fetch(`${API_BASE}/api/council/sessions`, { headers: tok ? { Authorization: `Bearer ${tok}` } : {} })
      .then(async (r) => {
        if (r.ok && alive) {
          const d = (await r.json()) as { sessions?: { file: string; title?: string; generatedAt?: string; verdict?: string }[] };
          const mine = (d.sessions ?? []).filter((x) => x.file.startsWith(`${sessionKey}-`));
          setStoredSessions(mine);
          setHistSel((cur) => (mine.some((x) => x.file === cur) ? cur : (mine[0]?.file ?? "")));
        }
      })
      .catch(() => {});
    return () => { alive = false; };
  }, [sessionKey]);

  const loadStoredSession = async () => {
    if (!histSel) return;
    const ts = histSel.slice(sessionKey.length + 1).replace(/\.json$/, "");
    try {
      const tok = localStorage.getItem("fox.token");
      const resp = await fetch(`${API_BASE}/api/council/sessions/${encodeURIComponent(sessionKey)}/${encodeURIComponent(ts)}`, {
        headers: tok ? { Authorization: `Bearer ${tok}` } : {},
      });
      if (!resp.ok) throw new Error(`${resp.status} stored session load failed`);
      const d = (await resp.json()) as CouncilSessionData;
      setLiveSessions((m) => ({ ...m, [sessionKey]: d }));
      setSel("chair-brief");
    } catch (e) { setRunErr(`stored session load failed — ${String(e)}`); }
  };

  // Live progress from the server-side deliberation (SSE broadcast).
  useEffect(() => {
    if (!runningCouncil) return;
    const es = api.eventsSource();
    es.onmessage = (e) => {
      const ev = parseEvents(e);
      if (ev && ev.run_id.startsWith("council-")) setCouncilProgress(ev.message);
    };
    return () => es.close();
  }, [runningCouncil]);

  const runCouncil = async () => {
    abortRef.current?.abort();
    setRunningCouncil(true); setRunErr(""); setCouncilProgress("");
    try {
      // Async job: the server deliberates in the background (202 + job_id)
      // while SSE streams seat progress; poll the job until it settles.
      // Cancel (below) now asks the server to stop at the next seat.
      const started = await api.councilRunAsync({ session: sessionKey, topic: runTopic.trim() || undefined });
      const jobId = started.job_id;
      abortRef.current = { abort: () => { void api.councilCancel(jobId).catch(() => {}); } } as unknown as AbortController;
      for (;;) {
        await new Promise((r) => setTimeout(r, 3000));
        const job = await api.councilJob(jobId);
        if (job.status === "done") {
          setLiveSessions((m) => ({ ...m, [sessionKey]: job.result as CouncilSessionData }));
          setSel("chair-brief");
          break;
        }
        if (job.status === "cancelled") {
          const e = new Error("council run cancelled"); e.name = "AbortError"; throw e;
        }
        if (job.status === "error") throw new Error(job.error ?? "council run failed");
      }
    } catch (e) {
      if ((e as Error).name !== "AbortError") setRunErr(`council run failed — ${String(e)}`);
      else setRunErr("council run cancelled");
    } finally { setRunningCouncil(false); }
  };
  const node = data.nodes.find((n) => n.id === sel) ?? data.nodes[0];
  const W = 920, nodeW = 134, nodeH = 86, y = 92;
  // Partial sessions (capped/interrupted runs) may hold a single node:
  // center it instead of dividing by (length - 1) = 0 (NaN positions
  // collapsed every element to the left edge).
  const step = data.nodes.length > 1 ? (W - 20 - nodeW) / (data.nodes.length - 1) : 0;
  const xs = data.nodes.map((_, i) => (data.nodes.length === 1 ? (W - nodeW) / 2 : 10 + i * step));
  const cx = (i: number) => (xs[i] ?? (W - nodeW) / 2) + nodeW / 2;
  return (
    <section className="bg-fox-surface border border-fox-border rounded-xl p-4 space-y-3">
      <div className="flex rounded-lg border border-fox-border overflow-hidden text-xs font-semibold w-fit flex-wrap">
        {Object.keys(SESSIONS).map((k) => (
          <button key={k} onClick={() => setSessionKey(k)}
            className={`px-3 py-1.5 ${sessionKey === k ? "bg-fox-accent text-black" : "bg-fox-alt text-fox-muted hover:text-fox-text"}`}>
            {SESSION_LABELS[k] ?? k} Council
          </button>
        ))}
      </div>
      <div className="flex items-end gap-2 flex-wrap">
        <input value={runTopic} onChange={(e) => setRunTopic(e.target.value)}
          placeholder="Council topic (blank = session default)…" className="flex-1 min-w-64 bg-fox-alt border border-fox-border rounded px-2 py-1.5 text-sm text-fox-text" />
        <button onClick={() => void runCouncil()} disabled={runningCouncil}
          className="text-xs bg-fox-accent text-black font-semibold rounded px-3 py-1.5 hover:bg-fox-amber disabled:opacity-50">
          🏛 {runningCouncil ? "Council deliberating…" : "Run council"}
        </button>
        {runningCouncil && (
          <button onClick={() => abortRef.current?.abort()}
            className="text-xs bg-fox-alt border border-fox-border rounded px-3 py-1.5 hover:border-fox-danger" style={{ color: "#ff5347" }}>
            Cancel
          </button>
        )}
        {liveSessions[sessionKey] && <span className="text-[10px] font-bold rounded-full px-2 py-0.5" style={{ background: "rgba(74,222,128,.18)", color: "#4ade80" }}>LIVE RUN (persisted)</span>}
      </div>
      {runErr && <p className="text-xs" style={{ color: "#ff5347" }}>{runErr}</p>}
      {runningCouncil && councilProgress && <p className="text-xs text-fox-amber font-mono">{councilProgress}</p>}
      {data.parseWarning && (
        <p className="text-xs font-mono" style={{ color: "#fbbf24" }}>⚠ structured extraction: {data.parseWarning}</p>
      )}
      {storedSessions.length > 0 && (
        <div className="flex items-center gap-2 flex-wrap">
          <span className="text-[11px] text-fox-faint">Stored sessions:</span>
          <select value={histSel} onChange={(e) => setHistSel(e.target.value)} className="rounded px-2 py-1.5 text-sm min-w-64">
            {storedSessions.map((x) => (
              <option key={x.file} value={x.file}>{x.file.replace(/\.json$/, "")}{x.title ? ` — ${x.title}` : ""}</option>
            ))}
          </select>
          <button onClick={() => void loadStoredSession()} className="text-xs bg-fox-alt border border-fox-border rounded px-2 py-1.5 hover:border-fox-accent">Load</button>
        </div>
      )}
      <div className="flex items-center gap-2 flex-wrap">
        <h3 className="font-semibold text-sm">🏛 {data.title}</h3>
        {data.verdict && <span className="text-[10px] font-bold rounded-full px-2 py-0.5" style={{ background: "rgba(255,83,71,.18)", color: "#ff5347" }}>{data.verdict}</span>}
        <span className="text-[11px] text-fox-faint font-mono">
          chair {data.models.chair} · seats {data.models.seats} · {data.generatedAt}
        </span>
        <span className="flex-1" />
        <span className="text-[11px] text-fox-muted">click a node for its position · red dashed = challenge</span>
      </div>
      <p className="text-xs text-fox-muted">{data.topic}. Workflow pin {data.models.workflowPin}; council mesh rejected by the linear-runner formal gate (cycles) — deliberation run in council mode instead.</p>
      {data.nodes.length < 6 && (
        <p className="text-xs font-mono" style={{ color: "#fbbf24" }}>
          ⚠ partial session — only {data.nodes.length} of 6 contributions captured (capped/interrupted run); seat diagram shows available nodes only.
        </p>
      )}

      <svg viewBox={`0 0 ${W} 232`} className="w-full" preserveAspectRatio="xMidYMid meet" role="img"
        aria-label="Council deliberation flow: chair brief, four seats, chair synthesis; seat-3 challenges seats 1 and 2">
        <defs>
          <marker id="council-arrow" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto-start-reverse">
            <path d="M0,0 L10,5 L0,10 z" style={{ fill: "rgb(var(--fox-faint))" }} />
          </marker>
          <marker id="council-arrow-red" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto-start-reverse">
            <path d="M0,0 L10,5 L0,10 z" fill="#ff5347" />
          </marker>
        </defs>
        {data.nodes.slice(0, -1).map((_, i) => (
          <line key={`f${i}`} x1={xs[i] + nodeW} y1={y + nodeH / 2} x2={xs[i + 1]} y2={y + nodeH / 2}
            style={{ stroke: "rgb(var(--fox-faint))" }} strokeWidth={1.6} markerEnd="url(#council-arrow)" />
        ))}
        {data.nodes.length >= 4 && (
          <>
            <path d={`M ${cx(3) - 26} ${y} Q ${cx(2)} ${y - 48} ${cx(2) + 26} ${y}`} fill="none" stroke="#ff5347" strokeWidth={2.2} strokeDasharray="6 4" markerEnd="url(#council-arrow-red)" />
            <path d={`M ${cx(3) + 26} ${y} Q ${cx(1)} ${y - 72} ${cx(1) + 10} ${y}`} fill="none" stroke="#ff5347" strokeWidth={2.2} strokeDasharray="6 4" markerEnd="url(#council-arrow-red)" />
            <text x={cx(2)} y={y - 56} textAnchor="middle" fontSize={11} fill="#ff5347">seat-3 challenges seats 1–2</text>
          </>
        )}
        {data.nodes.map((n, i) => (
          <g key={n.id} className="cursor-pointer" onClick={() => setSel(n.id)}>
            <rect x={xs[i]} y={y} width={nodeW} height={nodeH} rx={10}
              style={{ fill: "rgb(var(--fox-alt))" }}
              stroke={sel === n.id ? "#ff7a29" : (COUNCIL_NODE_STROKE[n.id] ?? "rgb(var(--fox-border))")}
              strokeWidth={sel === n.id ? 2.4 : 1.4} />
            <text x={cx(i)} y={y + 22} textAnchor="middle" fontSize={10} style={{ fill: "rgb(var(--fox-muted))" }}>{n.round}</text>
            <text x={cx(i)} y={y + 42} textAnchor="middle" fontSize={12} fontWeight="600" style={{ fill: "rgb(var(--fox-text))" }}>
              {n.title.length > 19 ? `${n.title.slice(0, 18)}…` : n.title}
            </text>
            <text x={cx(i)} y={y + 62} textAnchor="middle" fontSize={10} style={{ fill: "rgb(var(--fox-faint))" }}>{n.status}</text>
          </g>
        ))}
        <text x={W / 2} y={200} textAnchor="middle" fontSize={11} style={{ fill: "rgb(var(--fox-muted))" }}>
          {data.nodes.length >= 6
            ? "chaos (seats 1–2 vs seat 3) → decisions (seat 4) → chair arbitration (2 resolved · 1 split · 3 open)"
            : `partial session — ${data.nodes.length} of 6 contributions captured`}
        </text>
      </svg>

      <div className="border border-fox-border rounded-lg bg-fox-alt/60 p-3">
        <div className="text-sm font-semibold">{node.title} <span className="text-fox-faint font-normal text-xs font-mono">· {node.stance} · {node.model}</span></div>
        <p className="text-sm text-fox-muted mt-1">{node.summary}</p>
        {node.fullText && (
          <details className="mt-2">
            <summary className="text-xs cursor-pointer text-fox-amber">full transcript</summary>
            <pre className="text-[11px] font-mono text-fox-muted whitespace-pre-wrap max-h-72 overflow-y-auto border border-fox-border rounded p-2 mt-1 bg-fox-alt/40">{node.fullText}</pre>
          </details>
        )}
      </div>

      <div className="grid md:grid-cols-2 xl:grid-cols-3 gap-2">
        {data.chaos.map((c) => (
          <div key={c.id} className="border border-fox-border rounded-lg p-3 bg-fox-alt/40 space-y-1">
            <div className="flex items-center gap-2">
              <span className="font-semibold text-sm">{c.title}</span>
              <span className="ml-auto text-[10px] font-bold rounded-full px-2 py-0.5"
                style={{ background: `${COUNCIL_OUTCOME[c.outcome]}26`, color: COUNCIL_OUTCOME[c.outcome] }}>
                {c.outcome.toUpperCase()}
              </span>
            </div>
            <p className="text-xs text-fox-muted">{c.detail}</p>
            <p className="text-xs"><span className="text-fox-amber font-semibold">Resolution:</span> <span className="text-fox-text">{c.resolution}</span></p>
          </div>
        ))}
        <div className="border border-fox-border rounded-lg p-3 bg-fox-alt/40 space-y-1">
          <div className="font-semibold text-sm">Still open (carried, not smoothed over)</div>
          {data.openQuestions.map((q, i) => (
            <p key={i} className="text-xs text-fox-muted">? {q}</p>
          ))}
        </div>
      </div>

      <div className="space-y-1.5">
        <div className="text-xs text-fox-muted uppercase tracking-wide">Convergence — perceived risk: signals (seats 1–2) → council verdict</div>
        {data.themes.map((t) => (
          <div key={t.name} className="flex items-center gap-2 text-xs">
            <span className="w-52 shrink-0">{t.name}</span>
            <span className="w-20 shrink-0 text-right font-mono text-fox-faint">signals {t.initial}</span>
            <div className="flex-1 h-2 bg-fox-alt border border-fox-border rounded overflow-hidden">
              <div className="h-full" style={{ width: `${t.initial}%`, background: "#8a7761" }} />
            </div>
            <span className="w-16 shrink-0 text-right font-mono text-fox-amber">final {t.final}</span>
            <div className="flex-1 h-2 bg-fox-alt border border-fox-border rounded overflow-hidden">
              <div className="h-full" style={{ width: `${t.final}%`, background: "#ff7a29" }} />
            </div>
            <span className="w-44 shrink-0 text-right font-semibold">{t.verdict}</span>
            <span className="w-24 shrink-0 text-right font-mono" style={{ color: t.agreement >= 80 ? "#4ade80" : t.agreement >= 60 ? "#fbbf24" : "#ff5347" }}>
              agree {t.agreement}%
            </span>
          </div>
        ))}
      </div>
    </section>
  );
}

export default function ResearchView({ onLoadWorkflow }: { onLoadWorkflow?: (wf: AgentWorkflow) => void } = {}) {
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

      <CouncilDeliberation />

      <PatternTopology onLoadWorkflow={onLoadWorkflow} />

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
