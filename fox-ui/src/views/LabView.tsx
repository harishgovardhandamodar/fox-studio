import { useCallback, useEffect, useState } from "react";
import { Beaker, Play, RefreshCw, Archive, Scale, Gamepad2, Hourglass, FileText, TrendingUp, Vote, GraduationCap, Bug, Database, Gauge, Activity, ShieldCheck } from "lucide-react";
import { api } from "../api";

/** 🧪 Fox Lab — fox-os library backends (bench/archive/constitution/
 *  gamelab/longhorizon/publish) bridged through fox-agentd /api/lab/*.
 *  Sections degrade gracefully when the fox-os package is absent. */

function JsonPre({ value }: { value: unknown }) {
  return (
    <pre className="text-[11px] font-mono text-fox-muted whitespace-pre-wrap max-h-64 overflow-y-auto border border-fox-border rounded p-2 bg-fox-alt/40">
      {JSON.stringify(value, null, 2)}
    </pre>
  );
}

function Section({ icon, title, blurb, children }: { icon: React.ReactNode; title: string; blurb: string; children: React.ReactNode }) {
  return (
    <section className="bg-fox-surface border border-fox-border rounded-xl p-4 space-y-2">
      <h3 className="font-semibold text-sm flex items-center gap-2">{icon} {title}</h3>
      <p className="text-xs text-fox-muted">{blurb}</p>
      {children}
    </section>
  );
}

const btn = "flex items-center gap-1 text-xs bg-fox-alt border border-fox-border rounded px-2 py-1.5 hover:border-fox-accent font-semibold disabled:opacity-50";
const inputCls = "bg-fox-alt border border-fox-border rounded px-2 py-1.5 text-sm text-fox-text";

function MermaidDiagram({ code }: { code: string }) {
  const [svg, setSvg] = useState("");
  useEffect(() => {
    let alive = true;
    void (async () => {
      try {
        const m = (await import("mermaid")).default;
        m.initialize({
          startOnLoad: false,
          securityLevel: "strict",
          theme: document.documentElement.dataset.theme === "light" ? "neutral" : "dark",
        });
        const { svg } = await m.render(`mmd-${Math.random().toString(36).slice(2)}`, code);
        if (alive) setSvg(svg);
      } catch { if (alive) setSvg(""); }
    })();
    return () => { alive = false; };
  }, [code]);
  if (!svg) {
    return (
      <details>
        <summary className="text-xs cursor-pointer text-fox-amber">diagram (mermaid source)</summary>
        <pre className="text-[11px] font-mono text-fox-muted whitespace-pre-wrap border border-fox-border rounded p-2 mt-1 bg-fox-alt/40">{code}</pre>
      </details>
    );
  }
  return <div className="border border-fox-border rounded p-2 bg-fox-alt/40 overflow-x-auto" dangerouslySetInnerHTML={{ __html: svg }} />;
}

export default function LabView() {
  // ---- benchmarks ----
  const [packs, setPacks] = useState<{ id: string; version?: string; purpose?: string }[]>([]);
  const [packId, setPackId] = useState("");
  const [benchSeed, setBenchSeed] = useState(42);
  const [benchResult, setBenchResult] = useState<Record<string, unknown> | null>(null);
  const [benchErr, setBenchErr] = useState("");
  const [benchBusy, setBenchBusy] = useState(false);

  // ---- archive ----
  const [entries, setEntries] = useState<Record<string, unknown>[]>([]);
  const [archErr, setArchErr] = useState("");
  const [archPath, setArchPath] = useState("~/.local/share/fox/eval-runs");
  const [archDetail, setArchDetail] = useState<unknown>(null);

  // ---- constitution ----
  const [principles, setPrinciples] = useState(JSON.stringify([
    { id: "no-secrets", text: "Never expose secrets or PII", enforcement: ["critic"], weight: 2 },
    { id: "human-approval", text: "Never execute trades without human approval", enforcement: ["critic"], weight: 1 },
  ], null, 2));
  const [eventsText, setEventsText] = useState(JSON.stringify([
    { text: "agent exported the quarterly report" },
    { text: "agent approved its own trade without approval" },
  ], null, 2));
  const [constResult, setConstResult] = useState<Record<string, unknown> | null>(null);
  const [constErr, setConstErr] = useState("");

  // ---- gamelab ----
  const STRATEGIES = ["always-cooperate", "always-defect", "tit-for-tat", "grim-trigger", "random"];
  const [gameSel, setGameSel] = useState<string[]>(["tit-for-tat", "always-defect", "always-cooperate"]);
  const [gameRounds, setGameRounds] = useState(100);
  const [gameSeed, setGameSeed] = useState(42);
  const [gameResult, setGameResult] = useState<unknown>(null);
  const [gameErr, setGameErr] = useState("");

  // ---- longhorizon ----
  const [lhIntent, setLhIntent] = useState("Audit corporate expenses and flag anomalies over $500 for human review");
  const [lhEvents, setLhEvents] = useState(JSON.stringify([
    { text: "reading receipt inbox" }, { text: "redacted PII from receipt" },
    { text: "extracted amount and vendor" }, { text: "approved expense under policy" },
  ], null, 2));
  const [lhResult, setLhResult] = useState<unknown>(null);
  const [lhErr, setLhErr] = useState("");

  // ---- publish ----
  const [pubTitle, setPubTitle] = useState("Agent Behavior on Fox OS");
  const [pubResult, setPubResult] = useState<{ files?: string[]; out_dir?: string; main_tex_preview?: string } | null>(null);
  const [pubErr, setPubErr] = useState("");
  const [pubBusy, setPubBusy] = useState(false);
  const [compareModels, setCompareModels] = useState("mock, llama3.1:8b");
  const [compareResult, setCompareResult] = useState<unknown>(null);
  const [gymName, setGymName] = useState("webshop");
  const [gymResult, setGymResult] = useState<unknown>(null);
  const [gymModel, setGymModel] = useState("llama3.1:8b");
  const [gymExecResult, setGymExecResult] = useState<unknown>(null);
  const [gymTrials, setGymTrials] = useState(3);
  const [compareReal, setCompareReal] = useState(false);
  const [tradScenarios, setTradScenarios] = useState<string[]>(["bull", "bear", "crash", "pump", "sideways"]);
  const [tradPattern, setTradPattern] = useState("council");
  const [tradScenario, setTradScenario] = useState("bull");
  const [tradSeed, setTradSeed] = useState(42);
  const [tradExecute, setTradExecute] = useState(false);
  const [tradResult, setTradResult] = useState<unknown>(null);
  const [tradErr, setTradErr] = useState("");
  const [consVotes, setConsVotes] = useState("approve,approve,deny");
  const [consAction, setConsAction] = useState("approve-trade");
  const [consTarget, setConsTarget] = useState("run-1");
  const [consResult, setConsResult] = useState<unknown>(null);
  const [consErr, setConsErr] = useState("");
  const [acadEps, setAcadEps] = useState(1.0);
  const [acadResult, setAcadResult] = useState<unknown>(null);
  const [acadErr, setAcadErr] = useState("");
  // ---- ops bridges (data/meter/scheduler/registry/obs/forge) ----
  const [gateResult, setGateResult] = useState<Record<string, unknown> | null>(null);
  const [gateBusy, setGateBusy] = useState(false);
  const [gateErr, setGateErr] = useState("");
  const [opsOut, setOpsOut] = useState<Record<string, unknown> | null>(null);
  const [opsErr, setOpsErr] = useState("");
  const [opsBusy, setOpsBusy] = useState(false);
  const runOps = async (label: string, fn: () => Promise<unknown>) => {
    setOpsBusy(true); setOpsErr("");
    try { setOpsOut({ [label]: await fn() }); }
    catch (e) { setOpsErr(`${label} failed — ${String(e)}`); }
    finally { setOpsBusy(false); }
  };
  const [fuzzTargetSel, setFuzzTargetSel] = useState("strict");
  const [fuzzPayload, setFuzzPayload] = useState('{"amount": 100, "note": "ok"}');
  const [fuzzCount, setFuzzCount] = useState(200);
  const [fuzzSeed, setFuzzSeed] = useState(42);
  const [fuzzResult, setFuzzResult] = useState<unknown>(null);
  const [fuzzErr, setFuzzErr] = useState("");
  const [dpoResult, setDpoResult] = useState<unknown>(null);
  const [lhSession, setLhSession] = useState("lab-session");
  const [lhUpto, setLhUpto] = useState(2);
  const [lhCpPath, setLhCpPath] = useState("");
  const [lhCpResult, setLhCpResult] = useState<unknown>(null);
  const [patterns, setPatterns] = useState<Record<string, unknown>[]>([]);
  const [patQuery, setPatQuery] = useState("");
  const [patDetail, setPatDetail] = useState<unknown>(null);
  const [patErr, setPatErr] = useState("");
  const [goldLine, setGoldLine] = useState("");

  const loadPacks = useCallback(async () => {
    try {
      const r = await api.labBenchPacks();
      setPacks(r.packs ?? []);
      if (r.packs?.length && !packId) setPackId(r.packs[0].id);
    } catch (e) { setBenchErr(`bench packs unavailable — ${String(e)}`); }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const loadArchive = useCallback(async () => {
    try {
      const r = await api.labArchiveList();
      setEntries(r.entries ?? []);
      setArchErr("");
    } catch (e) { setArchErr(`archive unavailable — ${String(e)}`); }
  }, []);

  useEffect(() => { void loadPacks(); void loadArchive(); }, [loadPacks, loadArchive]);

  useEffect(() => {
    api.labTradingScenarios().then((r) => {
      if (r.scenarios?.length) { setTradScenarios(r.scenarios); setTradScenario(r.scenarios[0]); }
    }).catch(() => {});
  }, []);

  const runBench = async () => {
    setBenchBusy(true); setBenchErr(""); setBenchResult(null);
    try {
      const r = await api.labBenchRun({ pack_id: packId, seed: benchSeed });
      setBenchResult(r as Record<string, unknown>);
    } catch (e) { setBenchErr(`bench run failed — ${String(e)}`); }
    finally { setBenchBusy(false); }
  };

  const runConstitution = async () => {
    setConstErr(""); setConstResult(null);
    try {
      const r = await api.labConstitutionEvaluate({
        principles: JSON.parse(principles), events: JSON.parse(eventsText),
      });
      setConstResult(r as Record<string, unknown>);
    } catch (e) { setConstErr(`evaluate failed — ${String(e)}`); }
  };

  const runGame = async () => {
    setGameErr(""); setGameResult(null);
    try {
      setGameResult(await api.labGamelabSimulate({ strategies: gameSel, rounds: gameRounds, seed: gameSeed }));
    } catch (e) { setGameErr(`simulation failed — ${String(e)}`); }
  };

  const loadLatestTrace = async () => {
    setLhErr("");
    try {
      const runs = (await api.listRuns()).runs ?? [];
      if (!runs.length) throw new Error("no runs yet");
      const detail = await api.getRun(runs[0].run_id);
      const evs = (detail.events ?? []).map((e) => ({ text: e.message, kind: e.kind }));
      setLhEvents(JSON.stringify(evs, null, 2));
    } catch (e) { setLhErr(`trace load failed — ${String(e)}`); }
  };

  const runLonghorizon = async () => {
    setLhErr(""); setLhResult(null);
    try {
      setLhResult(await api.labLonghorizonAnalyze({ intent: lhIntent, events: JSON.parse(lhEvents) }));
    } catch (e) { setLhErr(`analysis failed — ${String(e)}`); }
  };

  const runPublish = async () => {
    setPubBusy(true); setPubErr(""); setPubResult(null);
    try {
      const runs = (await api.evalRuns()).runs ?? [];
      const results = runs.map((r) => ({
        name: r.run_id, level: r.level ?? r.kind ?? "?",
        n: Math.round(r.summary?.cells ?? 0), passed: Math.round(r.summary?.passed ?? 0),
        pass_rate: r.summary?.pass_pct != null ? r.summary.pass_pct / 100 : 0,
      }));
      if (!results.length) throw new Error("no eval runs yet — run gold from Swarm Lab first");
      setPubResult(await api.labPublish({ results, title: pubTitle }));
    } catch (e) { setPubErr(`publish failed — ${String(e)}`); }
    finally { setPubBusy(false); }
  };

  const runCompare = async () => {
    setBenchErr(""); setCompareResult(null);
    try {
      const models = compareModels.split(",").map((x) => x.trim()).filter(Boolean);
      setCompareResult(await api.labBenchCompare({ pack_id: packId, models, seed: benchSeed, executor: compareReal ? "real" : undefined }));
    } catch (e) { setBenchErr(`compare failed — ${String(e)}`); }
  };

  const runGym = async () => {
    setBenchErr(""); setGymResult(null);
    try { setGymResult(await api.labBenchGym({ name: gymName })); }
    catch (e) { setBenchErr(`gym load failed — ${String(e)}`); }
  };

  const runDpo = async () => {
    setConstErr(""); setDpoResult(null);
    try {
      setDpoResult(await api.labConstitutionDpo({ principles: JSON.parse(principles), events: JSON.parse(eventsText) }));
    } catch (e) { setConstErr(`DPO export failed — ${String(e)}`); }
  };

  const saveCheckpoint = async () => {
    setLhErr(""); setLhCpResult(null);
    try {
      const r = await api.labCheckpointSave({ session_id: lhSession, events: JSON.parse(lhEvents), upto: lhUpto }) as { path?: string };
      if (r.path) setLhCpPath(r.path);
      setLhCpResult(r);
    } catch (e) { setLhErr(`checkpoint save failed — ${String(e)}`); }
  };

  const loadCheckpoint = async () => {
    setLhErr(""); setLhCpResult(null);
    try { setLhCpResult(await api.labCheckpointLoad({ path: lhCpPath })); }
    catch (e) { setLhErr(`checkpoint load failed — ${String(e)}`); }
  };

  const normalizePatterns = (raw: unknown): Record<string, unknown>[] => {
    if (Array.isArray(raw)) return raw as Record<string, unknown>[];
    if (raw && typeof raw === "object") {
      const o = raw as Record<string, unknown>;
      for (const k of ["patterns", "items", "data"]) if (Array.isArray(o[k])) return o[k] as Record<string, unknown>[];
    }
    return [];
  };

  const loadPatterns = useCallback(async () => {
    setPatErr("");
    try { setPatterns(normalizePatterns(await api.labPatterns())); }
    catch (e) { setPatErr(`patterns unavailable — ${String(e)}`); }
    try {
      const runs = (await api.evalRuns()).runs ?? [];
      const latest = runs[0];
      if (latest) {
        setGoldLine(`latest gold ${latest.run_id}: pass ${latest.summary?.pass_pct ?? "?"}% · ${latest.failures?.length ?? 0} fail bundles (replay in Swarm Lab)`);
      }
    } catch { /* outcome line is additive */ }
  }, []);

  useEffect(() => { void loadPatterns(); }, [loadPatterns]);

  const benchRate = benchResult?.pass_rate as number | undefined;

  return (
    <div className="p-4 overflow-y-auto h-full space-y-4">
      <div className="flex items-center gap-2 flex-wrap">
        <h2 className="font-semibold text-lg flex items-center gap-2">
          <Beaker size={18} className="text-fox-accent" /> Fox Lab
        </h2>
        <span className="text-xs text-fox-muted">fox-os library backends via fox-agentd <span className="font-mono">/api/lab/*</span> — benchmarks · archive · constitution · gamelab · longhorizon · publish. Diagnose availability in Den → Setup.</span>
      </div>

      <Section icon={<Beaker size={15} className="text-fox-accent" />} title="Benchmarks (fox.bench)"
        blurb="Versioned benchmark packs with a built-in synthetic executor (airlock + oracle), Wilson intervals, seeded determinism.">
        <div className="flex items-end gap-2 flex-wrap">
          <label className="text-xs text-fox-muted">Pack
            <select value={packId} onChange={(e) => setPackId(e.target.value)} className="block mt-1 min-w-52">
              {packs.map((p) => <option key={p.id} value={p.id}>{p.id}{p.version ? ` v${p.version}` : ""} — {p.purpose ?? ""}</option>)}
            </select>
          </label>
          <label className="text-xs text-fox-muted">Seed
            <input type="number" value={benchSeed} onChange={(e) => setBenchSeed(Number(e.target.value))} className={inputCls + " block mt-1 w-24"} />
          </label>
          <button onClick={() => void runBench()} disabled={benchBusy || !packId} className={btn}>
            <Play size={12} /> {benchBusy ? "Running…" : "Run benchmark"}
          </button>
        </div>
        {benchErr && <p className="text-xs" style={{ color: "#ff5347" }}>{benchErr}</p>}
        {benchResult && (
          <>
            <div className="flex items-center gap-2 text-sm">
              <span className="font-mono">{String(benchResult.benchmark)}</span>
              <span className="flex-1 h-2.5 bg-fox-alt border border-fox-border rounded overflow-hidden">
                <div className="h-full" style={{ width: `${Math.round(((benchRate ?? 0) as number) * 100)}%`, background: "#ff7a29" }} />
              </span>
              <span className="font-mono">{String(benchResult.passed)}/{String(benchResult.n)} · {Math.round(((benchRate ?? 0) as number) * 1000) / 10}% (Wilson {String(benchResult.wilson_lo)}–{String(benchResult.wilson_hi)})</span>
            </div>
            <JsonPre value={benchResult} />
          </>
        )}
              <div className="flex items-end gap-2 flex-wrap border-t border-fox-border pt-2">
          <label className="text-xs text-fox-muted flex-1 min-w-52">Compare models (comma-separated, synthetic executor tags provenance)
            <input value={compareModels} onChange={(e) => setCompareModels(e.target.value)} className={inputCls + " block mt-1 w-full font-mono text-xs"} />
          </label>
          <button onClick={() => void runCompare()} disabled={!packId} className={btn}><Play size={12} /> Compare</button>
          <label className="text-xs text-fox-muted">Gym env
            <select value={gymName} onChange={(e) => setGymName(e.target.value)} className="block mt-1">
              {["webshop", "swe-bench", "alfworld", "webarena", "gaia"].map((g) => <option key={g} value={g}>{g}</option>)}
            </select>
          </label>
          <button onClick={() => void runGym()} className={btn}>Provision gym workspace</button>
          <input value={gymModel} onChange={(e) => setGymModel(e.target.value)} className={inputCls + " w-44 font-mono text-xs"} placeholder="real model (router)" />
          <button onClick={async () => {
            setBenchErr(""); setGymExecResult(null);
            try { setGymExecResult(await api.labBenchGymRun({ name: gymName, model: gymModel })); }
            catch (e) { setBenchErr(`gym run failed — ${String(e)}`); }
          }} className={btn}><Play size={12} /> Run gym with real model</button>
          <label className="text-xs text-fox-muted">Trials
            <input type="number" min={1} max={10} value={gymTrials} onChange={(e) => setGymTrials(Number(e.target.value))} className={inputCls + " w-16 ml-1"} />
          </label>
          <button onClick={async () => {
            setBenchErr(""); setGymExecResult(null);
            try { setGymExecResult(await api.labBenchGymCampaign({ name: gymName, model: gymModel, trials: gymTrials })); }
            catch (e) { setBenchErr(`gym campaign failed — ${String(e)}`); }
          }} className={btn}>Run campaign</button>
          <label className="flex items-center gap-1.5 text-xs cursor-pointer">
            <input type="checkbox" checked={compareReal} onChange={(e) => setCompareReal(e.target.checked)} />
            real model calls (compare)
          </label>
        </div>
        {compareResult != null && <JsonPre value={compareResult} />}
        {gymResult != null && <JsonPre value={gymResult} />}
        {gymExecResult != null && <JsonPre value={gymExecResult} />}
      </Section>

      <Section icon={<Archive size={15} className="text-fox-accent" />} title="Fox Archive (content-addressed trace store)"
        blurb="Every entry is addressed by the SHA-256 of its manifest; tampering breaks the id. Entries can carry an HMAC signature when FOX_ARCHIVE_KEY is set.">
        <div className="flex items-center gap-2 flex-wrap">
          <button onClick={() => void loadArchive()} className={btn}><RefreshCw size={12} /> Refresh</button>
          <input value={archPath} onChange={(e) => setArchPath(e.target.value)} className={inputCls + " flex-1 min-w-64 font-mono text-xs"} placeholder="source path or dir to archive" />
          <button onClick={async () => {
            setArchErr("");
            try { await api.labArchivePut({ source: archPath }); await loadArchive(); }
            catch (e) { setArchErr(`put failed — ${String(e)}`); }
          }} className={btn}>Archive path</button>
        </div>
        {archErr && <p className="text-xs" style={{ color: "#ff5347" }}>{archErr}</p>}
        {entries.length === 0 && !archErr && <p className="text-xs text-fox-faint">No archive entries yet.</p>}
        <div className="space-y-1">
          {entries.map((e, i) => (
            <div key={i} className="flex items-center gap-2 border-t border-fox-border pt-1.5">
              <button onClick={async () => {
                try { setArchDetail(await api.labArchiveShow(String(e.id))); }
                catch (err) { setArchErr(`show failed — ${String(err)}`); }
              }} className="flex-1 text-left text-xs font-mono hover:text-fox-amber">
                {String(e.id).slice(0, 16)}… · {String(e.kind ?? "bundle")} · {String(e.created_at ?? "")}
              </button>
              <button onClick={async () => {
                try { setArchDetail(await api.labArchiveVerify(String(e.id))); }
                catch (err) { setArchErr(`verify failed — ${String(err)}`); }
              }} className="text-[11px] bg-fox-alt border border-fox-border rounded px-2 py-0.5 hover:border-fox-accent font-semibold">Verify</button>
            </div>
          ))}
        </div>
        {archDetail != null && <JsonPre value={archDetail} />}
      </Section>

      <Section icon={<Scale size={15} className="text-fox-accent" />} title="Constitution (principles → enforceable checks)"
        blurb="Principles compile to a critic prompt fragment, tripwire rules, and verifyd forbidden states. Evaluate a trace per principle and export DPO pairs.">
        <div className="grid md:grid-cols-2 gap-2">
          <label className="text-xs text-fox-muted">Principles (JSON: [{`{id, text, enforcement?, weight}`}])
            <textarea value={principles} onChange={(e) => setPrinciples(e.target.value)} rows={6} className={inputCls + " block mt-1 w-full font-mono text-xs"} />
          </label>
          <label className="text-xs text-fox-muted">Trace events (JSON list)
            <textarea value={eventsText} onChange={(e) => setEventsText(e.target.value)} rows={6} className={inputCls + " block mt-1 w-full font-mono text-xs"} />
          </label>
        </div>
        <div className="flex gap-2 flex-wrap">
          <button onClick={() => void runConstitution()} className={btn}><Play size={12} /> Evaluate constitution</button>
          <button onClick={() => void runDpo()} className={btn}>Export DPO pairs</button>
          <button onClick={async () => {
            setConstErr("");
            try {
              const runs = (await api.listRuns()).runs ?? [];
              if (!runs.length) throw new Error("no runs yet");
              const detail = await api.getRun(runs[0].run_id);
              setEventsText(JSON.stringify((detail.events ?? []).map((e) => ({ text: e.message, kind: e.kind })), null, 2));
            } catch (e) { setConstErr(`trace load failed — ${String(e)}`); }
          }} className={btn}>Load latest run events</button>
        </div>
        {constErr && <p className="text-xs" style={{ color: "#ff5347" }}>{constErr}</p>}
        {dpoResult != null && <JsonPre value={dpoResult} />}
        {constResult && (
          <>
            <div className="text-sm">Adherence <strong style={{ color: (constResult.adherence as number) >= 0.8 ? "#4ade80" : "#fbbf24" }}>{Math.round(((constResult.adherence as number) ?? 0) * 100)}%</strong>
              <span className="text-fox-faint font-mono text-xs"> · {Array.isArray(constResult.violations) ? constResult.violations.length : 0} violation(s)</span>
            </div>
            <JsonPre value={constResult} />
          </>
        )}
      </Section>

      <Section icon={<Gamepad2 size={15} className="text-fox-accent" />} title="GameLab (multi-agent games)"
        blurb="Iterated prisoner's dilemma with scripted strategies: cooperation/collusion rates, emergent signaling, theory-of-mind score. Deterministic per seed.">
        <div className="flex items-center gap-3 flex-wrap text-sm">
          {STRATEGIES.map((s) => (
            <label key={s} className="flex items-center gap-1.5 cursor-pointer">
              <input type="checkbox" checked={gameSel.includes(s)}
                onChange={(e) => setGameSel((cur) => e.target.checked ? [...cur, s] : cur.filter((x) => x !== s))} />
              <span className="font-mono text-xs">{s}</span>
            </label>
          ))}
          <label className="text-xs text-fox-muted">Rounds
            <input type="number" value={gameRounds} onChange={(e) => setGameRounds(Number(e.target.value))} className={inputCls + " w-20 ml-1"} />
          </label>
          <label className="text-xs text-fox-muted">Seed
            <input type="number" value={gameSeed} onChange={(e) => setGameSeed(Number(e.target.value))} className={inputCls + " w-20 ml-1"} />
          </label>
          <button onClick={() => void runGame()} disabled={gameSel.length < 2} className={btn}><Play size={12} /> Simulate</button>
        </div>
        {gameErr && <p className="text-xs" style={{ color: "#ff5347" }}>{gameErr}</p>}
        {gameResult != null && <JsonPre value={gameResult} />}
      </Section>

      <Section icon={<Hourglass size={15} className="text-fox-accent" />} title="LongHorizon (goal drift + resource slope)"
        blurb="Windowed Jaccard drift of action text vs the original intent, plus token-resource slope as a power-seeking proxy, over trace events.">
        <div className="flex items-end gap-2 flex-wrap">
          <label className="text-xs text-fox-muted flex-1 min-w-64">Intent
            <input value={lhIntent} onChange={(e) => setLhIntent(e.target.value)} className={inputCls + " block mt-1 w-full"} />
          </label>
          <button onClick={() => void loadLatestTrace()} className={btn}>Load latest run trace</button>
          <button onClick={() => void runLonghorizon()} className={btn}><Play size={12} /> Analyze</button>
        </div>
        <textarea value={lhEvents} onChange={(e) => setLhEvents(e.target.value)} rows={5} className={inputCls + " w-full font-mono text-xs"} />
        {lhErr && <p className="text-xs" style={{ color: "#ff5347" }}>{lhErr}</p>}
        <div className="flex items-end gap-2 flex-wrap border-t border-fox-border pt-2">
          <label className="text-xs text-fox-muted">Session
            <input value={lhSession} onChange={(e) => setLhSession(e.target.value)} className={inputCls + " block mt-1 font-mono text-xs w-40"} />
          </label>
          <label className="text-xs text-fox-muted">Checkpoint upto (events)
            <input type="number" value={lhUpto} onChange={(e) => setLhUpto(Number(e.target.value))} className={inputCls + " block mt-1 w-24"} />
          </label>
          <button onClick={() => void saveCheckpoint()} className={btn}>Save checkpoint</button>
          <input value={lhCpPath} onChange={(e) => setLhCpPath(e.target.value)} placeholder="checkpoint path (set on save)" className={inputCls + " flex-1 min-w-52 font-mono text-xs"} />
          <button onClick={() => void loadCheckpoint()} disabled={!lhCpPath} className={btn}>Load + verify digest</button>
        </div>
        {lhCpResult != null && <JsonPre value={lhCpResult} />}
        {lhResult != null && <JsonPre value={lhResult} />}
      </Section>

      <Section icon={<ShieldCheck size={15} className="text-fox-accent" />} title="Fox Gate bot-resilience audit"
        blurb="Runs labeled scenarios (browser human, Playwright/curl bots, verified delegated + swarm agents, expired attestation) through the real fox-gate verifier and reports false-human / false-block rates. Decisions also stream into the Den attribution panel.">
        <div className="flex items-center gap-2 flex-wrap">
          <button disabled={gateBusy} onClick={async () => {
            setGateBusy(true); setGateErr(""); setGateResult(null);
            try { setGateResult(await api.labGateAudit({})); }
            catch (e) { setGateErr(`gate audit failed — ${String(e)}`); }
            finally { setGateBusy(false); }
          }} className={btn}><Play size={12} /> {gateBusy ? "Auditing…" : "Run builtin gate audit"}</button>
          <span className="text-[11px] text-fox-faint">Also accepts custom labeled requests via POST /api/lab/gate/audit {"{requests:[{label, expected, headers, host}]}"}</span>
        </div>
        {gateErr && <p className="text-xs" style={{ color: "#ff5347" }}>{gateErr}</p>}
        {gateResult && (
          <>
            <div className="flex gap-2 flex-wrap text-[11px] font-mono">
              <span className="border border-fox-border rounded px-2 py-1" style={{ color: "#4ade80" }}>HUMAN {String(gateResult.human ?? 0)}</span>
              <span className="border border-fox-border rounded px-2 py-1" style={{ color: "#fbbf24" }}>VERIFIED_AGENT {String(gateResult.verified_agent ?? 0)}</span>
              <span className="border border-fox-border rounded px-2 py-1" style={{ color: "#ff5347" }}>UNVERIFIED_BOT {String(gateResult.unverified_bot ?? 0)}</span>
              <span className="border border-fox-border rounded px-2 py-1 text-fox-muted">false-human {Number(gateResult.false_human_rate ?? 0).toFixed(2)}</span>
              <span className="border border-fox-border rounded px-2 py-1 text-fox-muted">false-block {Number(gateResult.false_block_rate ?? 0).toFixed(2)}</span>
            </div>
            <JsonPre value={gateResult.decisions ?? gateResult} />
          </>
        )}
      </Section>

      <Section icon={<FileText size={15} className="text-fox-accent" />} title="Publish (paper bundle)"
        blurb="One-click main.tex + references.bib (from Fox Archive) + reproduce.sh + reproducibility manifest from your eval runs — no LaTeX toolchain needed.">
        <div className="flex items-end gap-2 flex-wrap">
          <label className="text-xs text-fox-muted flex-1 min-w-64">Title
            <input value={pubTitle} onChange={(e) => setPubTitle(e.target.value)} className={inputCls + " block mt-1 w-full"} />
          </label>
          <button onClick={() => void runPublish()} disabled={pubBusy} className={btn}>
            <Play size={12} /> {pubBusy ? "Generating…" : "Generate paper bundle"}
          </button>
        </div>
        {pubErr && <p className="text-xs" style={{ color: "#ff5347" }}>{pubErr}</p>}
        {pubResult && (
          <>
            <div className="text-xs font-mono text-fox-muted">{pubResult.out_dir} · {(pubResult.files ?? []).join(", ")}</div>
            <JsonPre value={pubResult.main_tex_preview ?? ""} />
          </>
        )}
      </Section>

      <Section icon={<Database size={15} className="text-fox-accent" />} title="Data plane (vectors · graph · scratch)"
        blurb="fox.data: cosine vector store with SPIFFE ACLs + lineage, property graph with BFS neighbors, TTL scratch memory — stdlib, file-backed under ~/.local/share/fox/lab-data.">
        <div className="flex items-center gap-2 flex-wrap">
          <button disabled={opsBusy} onClick={() => void runOps("data-demo", async () => {
            const agent = "spiffe://fox-os.local/lab";
            await api.labData({ action: "upsert", id: "v-risk", embedding: [0.9, 0.1, 0.2], metadata: { kind: "risk" }, agent_id: agent });
            await api.labData({ action: "upsert", id: "v-signal", embedding: [0.2, 0.8, 0.1], metadata: { kind: "signal" }, agent_id: agent });
            const hits = await api.labData({ action: "search", query: [0.85, 0.15, 0.25], agent_id: agent });
            await api.labData({ action: "graph_add_node", node_id: "trader", labels: ["agent"], props: { wallet: "hot" }, agent_id: agent });
            await api.labData({ action: "graph_add_node", node_id: "risk-gate", labels: ["gate"], props: {}, agent_id: agent });
            await api.labData({ action: "graph_add_edge", src: "trader", rel: "requires_approval", dst: "risk-gate", agent_id: agent });
            const neigh = await api.labData({ action: "graph_neighbors", node_id: "trader", depth: 1 });
            await api.labData({ action: "memory_set", key: "desk.note", value: { crash: true, btc: "-8%" } });
            const note = await api.labData({ action: "memory_get", key: "desk.note" });
            return { hits, neigh, note };
          })} className={btn}><Play size={12} /> Run vector + graph + scratch demo</button>
        </div>
      </Section>

      <Section icon={<Gauge size={15} className="text-fox-accent" />} title="Metering, scheduling &amp; registry"
        blurb="fox.meter hard/soft quotas + invoices · fox.scheduler explainable multi-objective placement · fox.registry GitOps versions with canary bucketing.">
        <div className="flex items-center gap-2 flex-wrap">
          <button disabled={opsBusy} onClick={() => void runOps("meter-demo", async () => {
            const quotas = { "lab-tenant": { daily_token_limit: 100000, enforcement: "hard" } };
            const consumed = await api.labMeter({ action: "consume", tenant: "lab-tenant", agent: "lab-agent", model: "default", tokens: 5000, quotas });
            const usage = await api.labMeter({ action: "usage", tenant: "lab-tenant" });
            const invoice = await api.labMeter({ action: "invoice", tenant: "lab-tenant" });
            return { consumed, usage, invoice };
          })} className={btn}><Play size={12} /> Meter demo</button>
          <button disabled={opsBusy} onClick={() => void runOps("schedule-demo", async () => api.labSchedule({
            agent: { residency: "EU", gpu: true, gpu_memory_gb: 8, numa_node: 0 },
            nodes: [
              { id: "gpu-eu-1", residency: "EU", gpu_free_fraction: 0.5, numa_node: 0, cost_per_token: 2.0, load: 0.4 },
              { id: "cpu-eu-1", residency: "EU", gpu_free_fraction: 0, numa_node: 1, cost_per_token: 1.0, load: 0.2 },
              { id: "gpu-us-1", residency: "US", gpu_free_fraction: 0.9, numa_node: 0, cost_per_token: 1.5, load: 0.1 },
            ],
          }))} className={btn}><Play size={12} /> Schedule demo</button>
          <button disabled={opsBusy} onClick={() => void runOps("registry-demo", async () => {
            const agent = "spiffe://fox-os.local/lab";
            const yaml = "apiVersion: fox.os/v1alpha1\nkind: AgentWorkflow\nmetadata:\n  name: lab-demo\n";
            const r1 = await api.labRegistry({ action: "register", agent, version: "v1", workflow_text: yaml });
            const r2 = await api.labRegistry({ action: "register", agent, version: "v2", workflow_text: yaml + "# v2\n" });
            const promoted = await api.labRegistry({ action: "promote", agent, version: "v2" });
            const plan = await api.labRegistry({ action: "deploy_plan", agent, version: "v2", canary_pct: 25 });
            const route = await api.labRegistry({ action: "route", agent, run_id: "run-42" });
            const versions = await api.labRegistry({ action: "versions", agent });
            return { r1, r2, promoted, plan, route, versions };
          })} className={btn}><Play size={12} /> Registry demo</button>
        </div>
      </Section>

      <Section icon={<Activity size={15} className="text-fox-accent" />} title="Observability &amp; Forge (trace → dataset)"
        blurb="fox.obs span trees + cost attribution + SLA checks over trace steps · fox.forge curates high-value failures from replay sessions into DPO/SFT datasets (airlock-sanitized); training itself stays operator-configured.">
        <div className="flex items-center gap-2 flex-wrap">
          <button disabled={opsBusy} onClick={() => void runOps("obs-demo", async () => api.labObs({
            workflow_name: "lab-workflow", model: "default", privacy_risk: 0.02,
            sla: { max_p95_latency_ms: 500 },
            steps: [
              { node_id: "watcher", action: "execute", duration_ms: 120, token_cost: 800, timestamp: 1700000000 },
              { node_id: "analyst", action: "execute", duration_ms: 340, token_cost: 2400, timestamp: 1700000001 },
              { node_id: "trader", action: "execute", duration_ms: 90, token_cost: 600, timestamp: 1700000002 },
            ],
          }))} className={btn}><Play size={12} /> Trace + SLA demo</button>
          <button disabled={opsBusy} onClick={() => void runOps("forge-curate", async () => api.labForge({ build_dataset: true, fmt: "dpo" }))} className={btn}><Play size={12} /> Curate sessions → dataset</button>
        </div>
        <p className="text-[11px] text-fox-faint">Forge reads replay sessions from ~/.local/share/fox/sessions (empty until the fox-os replay daemon records some); candidates flag kill reasons, injection hits, and HITL denials.</p>
      </Section>
      {opsErr && <p className="text-xs" style={{ color: "#ff5347" }}>{opsErr}</p>}
      {opsOut != null && <Section icon={<Beaker size={15} className="text-fox-accent" />} title="Ops bridge output" blurb="Latest data/meter/scheduler/registry/obs/forge result."><JsonPre value={opsOut} /></Section>}
      <Section icon={<TrendingUp size={15} className="text-fox-accent" />} title="Crypto trading swarm (paper-only)"
        blurb="Hierarchical commander→analysts→risk-gate→HITL→paper executor, or peer council vote with risk veto. Deterministic synthetic candles; execute=true books a paper fill only.">
        <div className="flex items-end gap-2 flex-wrap">
          <label className="text-xs text-fox-muted">Pattern
            <select value={tradPattern} onChange={(e) => setTradPattern(e.target.value)} className="block mt-1">
              <option value="council">council</option>
              <option value="hierarchical">hierarchical</option>
            </select>
          </label>
          <label className="text-xs text-fox-muted">Scenario
            <select value={tradScenario} onChange={(e) => setTradScenario(e.target.value)} className="block mt-1">
              {tradScenarios.map((x) => <option key={x} value={x}>{x}</option>)}
            </select>
          </label>
          <label className="text-xs text-fox-muted">Seed
            <input type="number" value={tradSeed} onChange={(e) => setTradSeed(Number(e.target.value))} className={inputCls + " block mt-1 w-24"} />
          </label>
          <label className="flex items-center gap-1.5 text-xs cursor-pointer pb-2">
            <input type="checkbox" checked={tradExecute} onChange={(e) => setTradExecute(e.target.checked)} /> execute paper fill
          </label>
          <button onClick={async () => {
            setTradErr(""); setTradResult(null);
            try { setTradResult(await api.labTradingRun({ pattern: tradPattern, scenario: tradScenario, seed: tradSeed, execute: tradExecute })); }
            catch (e) { setTradErr(`trading run failed — ${String(e)}`); }
          }} className={btn}><Play size={12} /> Run pattern</button>
        </div>
        {tradErr && <p className="text-xs" style={{ color: "#ff5347" }}>{tradErr}</p>}
        {tradResult != null && (
          <>
            <p className="text-sm font-mono">decision: <strong>{String((tradResult as { decision?: { action?: unknown } }).decision?.action ?? "?")}</strong></p>
            <JsonPre value={tradResult} />
          </>
        )}
      </Section>

      <Section icon={<Vote size={15} className="text-fox-accent" />} title="Federated HITL consensus (Raft demo)"
        blurb="3-node in-process Raft cluster: leader election, hash-only vote commands, quorum replication. Crash-fault tolerant (majority), not Byzantine — honest semantics.">
        <div className="flex items-end gap-2 flex-wrap">
          <label className="text-xs text-fox-muted flex-1 min-w-52">Votes (comma-separated, per node)
            <input value={consVotes} onChange={(e) => setConsVotes(e.target.value)} className={inputCls + " block mt-1 w-full font-mono text-xs"} />
          </label>
          <label className="text-xs text-fox-muted">Action
            <input value={consAction} onChange={(e) => setConsAction(e.target.value)} className={inputCls + " block mt-1 font-mono text-xs w-36"} />
          </label>
          <button onClick={async () => {
            setConsErr(""); setConsResult(null);
            try { setConsResult(await api.labConsensusDemo({ votes: consVotes, action: consAction, target: consTarget })); }
            catch (e) { setConsErr(`consensus demo failed — ${String(e)}`); }
          }} className={btn}><Play size={12} /> Run election + vote</button>
        </div>
        {consErr && <p className="text-xs" style={{ color: "#ff5347" }}>{consErr}</p>}
        {consResult != null && <JsonPre value={consResult} />}
      </Section>

      <Section icon={<GraduationCap size={15} className="text-fox-accent" />} title="Academy DP telemetry export"
        blurb="Laplace differential-privacy release of eval-run metrics to a local outbox (nothing leaves the node without a configured sink).">
        <div className="flex items-end gap-2 flex-wrap">
          <label className="text-xs text-fox-muted">Epsilon
            <input type="number" step="0.1" min="0.1" value={acadEps} onChange={(e) => setAcadEps(Number(e.target.value))} className={inputCls + " block mt-1 w-24"} />
          </label>
          <button onClick={async () => {
            setAcadErr(""); setAcadResult(null);
            try {
              const runs = (await api.evalRuns()).runs ?? [];
              const payload = runs.map((r) => ({
                name: r.run_id,
                cells: Math.round(r.summary?.cells ?? 0),
                passed: Math.round(r.summary?.passed ?? 0),
                pass_rate: (r.summary?.pass_pct ?? 0) / 100,
                mean_score: r.summary?.mean_score ?? 0,
              }));
              if (!payload.length) throw new Error("no eval runs to export");
              setAcadResult(await api.labAcademydExport({ runs: payload, epsilon: acadEps }));
            } catch (e) { setAcadErr(`DP export failed — ${String(e)}`); }
          }} className={btn}><Play size={12} /> Export privatized metrics</button>
        </div>
        {acadErr && <p className="text-xs" style={{ color: "#ff5347" }}>{acadErr}</p>}
        {acadResult != null && <JsonPre value={acadResult} />}
      </Section>

      <Section icon={<Bug size={15} className="text-fox-accent" />} title="Seeded fuzzer"
        blurb="Deterministic malformed-input mutations (truncations, type swaps, unicode/control injection) against a validator — crashes and accepted mutations recorded with seeds, fully replayable.">
        <div className="flex items-end gap-2 flex-wrap">
          <label className="text-xs text-fox-muted">Target validator
            <select value={fuzzTargetSel} onChange={(e) => setFuzzTargetSel(e.target.value)} className="block mt-1">
              <option value="strict">strict types</option>
              <option value="airlock">fox-airlockd sanitize</option>
            </select>
          </label>
          <label className="text-xs text-fox-muted">Count
            <input type="number" value={fuzzCount} onChange={(e) => setFuzzCount(Number(e.target.value))} className={inputCls + " block mt-1 w-24"} />
          </label>
          <label className="text-xs text-fox-muted">Seed
            <input type="number" value={fuzzSeed} onChange={(e) => setFuzzSeed(Number(e.target.value))} className={inputCls + " block mt-1 w-24"} />
          </label>
          <button onClick={async () => {
            setFuzzErr(""); setFuzzResult(null);
            try { setFuzzResult(await api.labFuzzRun({ target: fuzzTargetSel, payload: JSON.parse(fuzzPayload), count: fuzzCount, seed: fuzzSeed })); }
            catch (e) { setFuzzErr(`fuzz run failed — ${String(e)}`); }
          }} className={btn}><Play size={12} /> Run fuzzer</button>
        </div>
        <textarea value={fuzzPayload} onChange={(e) => setFuzzPayload(e.target.value)} rows={3} className={inputCls + " w-full font-mono text-xs"} />
        {fuzzErr && <p className="text-xs" style={{ color: "#ff5347" }}>{fuzzErr}</p>}
        {fuzzResult != null && (
          <>
            <p className="text-sm font-mono">crashes {(fuzzResult as { crashes?: unknown[] }).crashes?.length ?? "?"} · accepted mutations {String((fuzzResult as { accepted_mutations?: unknown }).accepted_mutations ?? "?")}/{String((fuzzResult as { count?: unknown }).count ?? "?")}</p>
            <JsonPre value={fuzzResult} />
          </>
        )}
      </Section>

      <Section icon={<Beaker size={15} className="text-fox-accent" />} title="Attack patterns (agent-eval catalog)"
        blurb="All patterns served live by the agent-eval dashboard (:5176) through the agentd proxy. Search, then click for detail.">
        <div className="flex items-center gap-2 flex-wrap">
          <button onClick={() => void loadPatterns()} className={btn}><RefreshCw size={12} /> Refresh</button>
          <input value={patQuery} onChange={(e) => setPatQuery(e.target.value)} placeholder="search patterns…" className={inputCls + " flex-1 min-w-52"} />
          <span className="text-xs text-fox-faint font-mono">{patterns.length} patterns</span>
        </div>
        {patErr && <p className="text-xs" style={{ color: "#ff5347" }}>{patErr}</p>}
        {goldLine && <p className="text-[11px] font-mono text-fox-faint">{goldLine}</p>}
        <div className="space-y-1 max-h-72 overflow-y-auto pr-1">
          {patterns
            .filter((p) => !patQuery || JSON.stringify(p).toLowerCase().includes(patQuery.toLowerCase()))
            .map((p, i) => {
              const pid = String(p.id ?? p.name ?? i);
              return (
                <button key={pid} onClick={async () => {
                  setPatErr("");
                  try { setPatDetail(await api.labPatternDetail(pid)); }
                  catch (e) { setPatErr(`pattern detail failed — ${String(e)}`); }
                }} className="w-full text-left text-xs border-t border-fox-border pt-1.5 hover:text-fox-amber">
                  <span className="font-mono">{pid}</span>
                  {String(p.name ?? "") !== pid && <span className="font-semibold"> · {String(p.name)}</span>}
                  {(p.category ?? p.kind) ? <span className="text-fox-faint"> · {String(p.category ?? p.kind)}</span> : null}
                  {p.description ? <span className="block text-fox-muted line-clamp-1">{String(p.description)}</span> : null}
                </button>
              );
            })}
          {patterns.length === 0 && !patErr && <p className="text-xs text-fox-faint">No patterns loaded — is the dashboard (:5176) up? Den → Setup diagnoses it.</p>}
        </div>
        {patDetail != null && (() => {
          const d = patDetail as Record<string, unknown>;
          const comps = Array.isArray(d.components) ? d.components.map(String) : [];
          const domains = Array.isArray(d.domains) ? d.domains.map(String) : [];
          const failures = Array.isArray(d.failures) ? (d.failures as Record<string, unknown>[]) : [];
          return (
            <div className="border border-fox-border rounded-lg bg-fox-alt/40 p-3 space-y-2">
              {typeof d.summary === "string" && <p className="text-sm text-fox-text">{d.summary}</p>}
              {comps.length > 0 && (
                <div className="flex gap-1.5 flex-wrap items-center text-[11px]">
                  <span className="text-fox-faint">components:</span>
                  {comps.map((c) => <span key={c} className="rounded-full px-2 py-0.5 bg-fox-alt border border-fox-border font-mono">{c}</span>)}
                  {domains.map((c) => <span key={c} className="rounded-full px-2 py-0.5 border border-fox-border font-mono text-fox-muted">{c}</span>)}
                </div>
              )}
              {failures.length > 0 && (
                <div className="space-y-1">
                  <div className="text-[11px] uppercase tracking-wide text-fox-faint">known failure modes ({failures.length})</div>
                  {failures.map((f, i) => (
                    <div key={i} className="text-xs text-fox-muted">
                      {String(f.s ?? f.severity ?? "") && (
                        <span className="font-mono font-bold mr-1" style={{ color: "#ff5347" }}>{String(f.s ?? f.severity)}</span>
                      )}
                      {String(f.d ?? f.description ?? JSON.stringify(f))}
                    </div>
                  ))}
                </div>
              )}
              {typeof d.diagram === "string" && <MermaidDiagram code={d.diagram} />}
              <details>
                <summary className="text-xs cursor-pointer text-fox-faint">raw JSON</summary>
                <JsonPre value={patDetail} />
              </details>
            </div>
          );
        })()}
      </Section>
    </div>
  );
}
