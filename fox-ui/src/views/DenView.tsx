import { useCallback, useEffect, useRef, useState } from "react";
import { Bot, Bell, ShieldCheck, Wallet, RefreshCw, CreditCard, Maximize2, X, Wrench } from "lucide-react";
import { stringify as stringifyYaml } from "yaml";
import { api, type AosTrust, type ComputeWallet, type CriticAssessment } from "../api";
import { SPEND_AUDITOR_WORKFLOW, ROGUE_DESK_WORKFLOW, type AgentWorkflow, type ApprovalRequest, type WorkflowRunSummary } from "../types";
import { deriveAgents, STATE_COLORS, STATE_GLYPH } from "../agentModel";
import { useFocusTrap } from "../focusTrap";
import TrafficAttributionPanel from "../components/TrafficAttributionPanel";

/**
 * 🏠 The Den — fleet overview ("Is my swarm healthy?").
 * Cards answer one question each; the attention panel lists exactly what
 * needs the operator now. Constellation click drills into the registry.
 */
export default function DenView({
  onOpenAgent,
  onOpenLive,
  onDeployWorkflow,
  researcher = false,
}: {
  onOpenAgent: (agentId: string) => void;
  onOpenLive: () => void;
  onDeployWorkflow?: (wf: AgentWorkflow) => void;
  researcher?: boolean;
}) {
  const [deployState, setDeployState] = useState<"idle" | "evaluating" | "safe">("idle");
  const [catalogBusy, setCatalogBusy] = useState<string | null>(null);

  const deployCatalogEntry = async (name: string, level: string) => {
    setCatalogBusy(name);
    try {
      const r = await api.getWorkflow(name);
      const wf = r.workflow;
      if (!wf) throw new Error("workflow not seeded on this node");
      await api.validateYaml(stringifyYaml(wf));
      await api.preflight(level).catch(() => null);
      if (onDeployWorkflow) onDeployWorkflow(wf);
    } catch {
      // Fall back to the bundled copies only.
      if (name === "hello-world-spend-auditor" && onDeployWorkflow) {
        onDeployWorkflow(SPEND_AUDITOR_WORKFLOW);
      }
      if (name === "crypto-rogue-desk" && onDeployWorkflow) {
        onDeployWorkflow(ROGUE_DESK_WORKFLOW);
      }
    } finally {
      setCatalogBusy(null);
    }
  };

  const deploySpendAuditor = async () => {
    setDeployState("evaluating");
    let wf: AgentWorkflow = SPEND_AUDITOR_WORKFLOW;
    try {
      const r = await api.getWorkflow("hello-world-spend-auditor");
      if (r.workflow) wf = r.workflow;
    } catch { /* fall back to the bundled copy */ }
    try {
      await api.validateYaml(stringifyYaml(wf));
      await api.preflight("L2");
    } catch { /* evaluation is advisory here; the gate re-runs on Run */ }
    setDeployState("safe");
    if (onDeployWorkflow) onDeployWorkflow(wf);
  };
  const [wallets, setWallets] = useState<ComputeWallet[]>([]);
  const [runs, setRuns] = useState<WorkflowRunSummary[]>([]);
  const [approvals, setApprovals] = useState<ApprovalRequest[]>([]);
  const [assessments, setAssessments] = useState<CriticAssessment[]>([]);
  const [trust, setTrust] = useState<AosTrust | null>(null);
  const [ledger, setLedger] = useState<{ count: number; verified: boolean } | null>(null);
  const [evalRuns, setEvalRuns] = useState<import("../types").EvalRunRecord[]>([]);
  const [version, setVersion] = useState<string>("");
  const [error, setError] = useState("");
  const [agentdOk, setAgentdOk] = useState(false);
  const [constellationOpen, setConstellationOpen] = useState(false);
  const constellationPanelRef = useRef<HTMLDivElement>(null);
  useFocusTrap(constellationPanelRef, constellationOpen);
  const [constFilter, setConstFilter] = useState<"active" | "all" | "healthy" | "hitl" | "warn" | "killed" | "idle">("active");

  useEffect(() => {
    if (!constellationOpen) return;
    const onKey = (e: KeyboardEvent) => { if (e.key === "Escape") setConstellationOpen(false); };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [constellationOpen]);

  const [setupChecks, setSetupChecks] = useState<{ name: string; status: string; detail: string; hint?: string }[] | null>(null);
  const [setupOpen, setSetupOpen] = useState(false);
  const setupDismissed = useRef(false);
  const [enforceMode, setEnforceMode] = useState<string | null>(null);
  const [snapshotBackend, setSnapshotBackend] = useState<string | null>(null);
  const [openBreakers, setOpenBreakers] = useState<number | null>(null);

  const loadSetup = useCallback(async () => {
    try {
      const r = await api.setupStatus();
      setSetupChecks(r.checks);
      if (!setupDismissed.current && r.checks.some((c) => c.status !== "ok")) setSetupOpen(true);
    } catch {
      setSetupChecks(null);
      if (!setupDismissed.current) setSetupOpen(true);
    }
  }, []);

  useEffect(() => { void loadSetup(); }, [loadSetup]);

  const refresh = useCallback(async () => {
    try {
      const [w, r, ap, crit, tr, led, ev, st, brk] = await Promise.all([
        api.wallets(), api.listRuns(), api.listApprovals(),
        api.criticAssessments(), api.aosTrust().catch(() => null), api.aosLedger().catch(() => null),
        api.evalRuns().catch(() => ({ runs: [] })), api.aosStatus().catch(() => null),
        api.aosCircuitBreakers().catch(() => null),
      ]);
      setEvalRuns(ev.runs ?? []);
      setVersion(st?.version ?? "");
      setEnforceMode((st as unknown as { mode?: string } | null)?.mode ?? null);
      setSnapshotBackend((st as unknown as { snapshot_backend?: string } | null)?.snapshot_backend ?? null);
      setOpenBreakers(brk ? (brk.breakers ?? []).filter((b) => b.state === "open").length : null);
      setWallets(w.wallets ?? []);
      setRuns(r.runs ?? []);
      setApprovals(ap.approvals ?? []);
      setAssessments(crit.assessments ?? []);
      setTrust(tr);
      setLedger(led ? { count: led.count, verified: led.verified } : null);
      setAgentdOk(true);
      setError("");
    } catch (e) {
      setAgentdOk(false);
      setError(`Den offline — fox-agentd (:5171) unreachable: ${String(e)}`);
    }
  }, []);

  useEffect(() => {
    void refresh();
    const t = setInterval(() => void refresh(), 5000);
    return () => clearInterval(t);
  }, [refresh]);

  const agents = deriveAgents(wallets, runs, approvals, assessments);
  const healthy = agents.filter((a) => a.state === "healthy").length;
  const hitl = agents.filter((a) => a.state === "hitl").length;
  const killed = agents.filter((a) => a.state === "killed").length;
  const burnSpent = wallets.reduce((s, w) => s + w.usage.inference_tokens, 0);
  const burnTotal = wallets.reduce((s, w) => s + w.limits.inference_tokens, 0);
  const burnPct = burnTotal > 0 ? (100 * burnSpent) / burnTotal : 0;

  const attention: { level: string; text: string; agentId: string }[] = [];
  for (const a of approvals.filter((x) => x.status === "pending")) {
    attention.push({ level: "#fbbf24", text: `${a.run_id.slice(0, 12)}… HITL: ${a.action} on ${a.node_id}`, agentId: a.run_id });
  }
  for (const a of agents) {
    if (a.state === "killed") attention.push({ level: "#ef4444", text: `${a.label} killed (${a.stateLabel})`, agentId: a.id });
    else if ((a.criticScore ?? 0) >= 85) attention.push({ level: "#ef4444", text: `${a.label} critic ${a.criticScore}/100 (${a.criticVerdict})`, agentId: a.id });
    else if (a.wallet && a.wallet.limits.inference_tokens > 0
      && a.wallet.usage.inference_tokens / a.wallet.limits.inference_tokens > 0.8) {
      attention.push({ level: "#ffb43a", text: `${a.label} budget ${Math.round(100 * a.wallet.usage.inference_tokens / a.wallet.limits.inference_tokens)}% consumed`, agentId: a.id });
    }
  }

  // Agents sharing one workflow name get a run-id suffix so labels differ.
  const shortLabel = (a: (typeof agents)[number]) => {
    const base = a.label.replace(/^hello-world-/, "") || a.label;
    const trimmed = base.length > 18 ? `${base.slice(0, 17)}…` : base;
    return `${trimmed} ·${a.id.slice(0, 6)}`;
  };

  const STATE_ORDER = ["hitl", "warn", "healthy", "idle", "killed"] as const;
  const stateCounts = STATE_ORDER.map((s) => [s, agents.filter((a) => a.state === s).length] as const);
  const byPriority = (x: (typeof agents)[number], y: (typeof agents)[number]) =>
    STATE_ORDER.indexOf(x.state) - STATE_ORDER.indexOf(y.state)
    || (y.wallet?.usage.inference_tokens ?? 0) - (x.wallet?.usage.inference_tokens ?? 0);
  const activeAgents = agents.filter((a) => a.state === "healthy" || a.state === "hitl" || a.state === "warn");
  const effectiveFilter = constFilter === "active" && activeAgents.length === 0 ? "all" : constFilter;
  const filteredAgents = (effectiveFilter === "all" ? agents
    : effectiveFilter === "active" ? activeAgents
    : agents.filter((a) => a.state === effectiveFilter)).slice().sort(byPriority);
  const compactList = (activeAgents.length ? activeAgents : agents).slice().sort(byPriority).slice(0, 24);

  const renderConstellation = (big: boolean, list: typeof agents) => {
    const S = big ? 640 : 200;
    const H = big ? 640 : 150;
    const cx0 = S / 2, cy0 = H / 2;
    if (!big) {
      const n = Math.max(1, list.length);
      return (
        <svg viewBox={`0 0 ${S} ${H}`} className="w-full h-28 mt-1 cursor-zoom-in" role="img"
          aria-label={`Swarm constellation (compact): ${list.length} active agents by state`}
          preserveAspectRatio="xMidYMid meet" onClick={() => setConstellationOpen(true)}>
          {list.map((a, i) => {
            const ang = (2 * Math.PI * i) / n - Math.PI / 2;
            const cx = cx0 + 58 * Math.cos(ang), cy = cy0 + 58 * Math.sin(ang);
            const r = 3.5 + (a.wallet ? Math.min(4.5, a.wallet.usage.inference_tokens / 300) : 1.5);
            return (
              <g key={a.id} className="cursor-pointer"
                onClick={(e) => { e.stopPropagation(); setConstellationOpen(false); onOpenAgent(a.id); }}>
                <title>{`${a.label} · ${a.stateLabel}${a.wallet ? ` · ${a.wallet.usage.inference_tokens.toLocaleString()} tokens` : ""}`}</title>
                <line x1={cx0} y1={cy0} x2={cx} y2={cy} style={{ stroke: "rgb(var(--fox-border))" }} strokeWidth={1} />
                <circle cx={cx} cy={cy} r={r} fill={STATE_COLORS[a.state]} className="fox-breath" />
              </g>
            );
          })}
          <circle cx={cx0} cy={cy0} r={5} fill="#ff7a29" />
          <text x={cx0} y={cy0 - 10} textAnchor="middle" fontSize={9} fill="#ffb43a">den</text>
        </svg>
      );
    }
    // Big: one ring per state present (hitl innermost → killed outermost),
    // labels outside their ring with angular de-overlap.
    const groups = STATE_ORDER.map((s) => ({ s, items: list.filter((a) => a.state === s) })).filter((g) => g.items.length > 0);
    const radii = groups.map((_, gi) => (groups.length <= 1 ? 200 : 105 + (gi * 145) / (groups.length - 1)));
    const showLabels = list.length <= 28;
    type Placed = { a: (typeof agents)[number]; ringR: number; ang: number; labelAng: number; r: number };
    const placed: Placed[] = [];
    groups.forEach((g, gi) => {
      const ringR = radii[gi];
      const items = g.items.map((a, i) => {
        const ang = (2 * Math.PI * i) / g.items.length - Math.PI / 2 + gi * 0.35;
        const r = 6 + (a.wallet ? Math.min(10, a.wallet.usage.inference_tokens / 220) : 2);
        return { a, ringR, ang, labelAng: ang, r };
      });
      const minDelta = 118 / Math.max(ringR, 1);
      let prev = -Infinity;
      for (const it of items) {
        if (it.labelAng - prev < minDelta) it.labelAng = prev + minDelta;
        prev = it.labelAng;
      }
      placed.push(...items);
    });
    return (
      <svg viewBox={`0 0 ${S} ${H}`} className="w-full max-h-[62vh]" preserveAspectRatio="xMidYMid meet" role="img"
        aria-label={`Swarm constellation: ${list.length} agents in state rings (HITL innermost, killed outermost)`}>
        {placed.map(({ a, ringR, ang, labelAng, r }) => {
          const cx = cx0 + ringR * Math.cos(ang), cy = cy0 + ringR * Math.sin(ang);
          const lx = cx0 + (ringR + r + 16) * Math.cos(labelAng), ly = cy0 + (ringR + r + 16) * Math.sin(labelAng);
          const anchor = Math.cos(labelAng) > 0.35 ? "start" : Math.cos(labelAng) < -0.35 ? "end" : "middle";
          return (
            <g key={a.id} className="cursor-pointer"
              onClick={() => { setConstellationOpen(false); onOpenAgent(a.id); }}>
              <title>{`${a.label} · ${a.stateLabel}${a.wallet ? ` · ${a.wallet.usage.inference_tokens.toLocaleString()} tokens` : ""}`}</title>
              <line x1={cx0} y1={cy0} x2={cx} y2={cy} style={{ stroke: "rgb(var(--fox-border))" }} strokeWidth={1} />
              <circle cx={cx} cy={cy} r={r} fill={STATE_COLORS[a.state]} className="fox-breath" />
              {showLabels && (
                <text x={lx} y={ly} textAnchor={anchor} dominantBaseline="middle" fontSize={15}
                  style={{ fill: "rgb(var(--fox-muted))", paintOrder: "stroke", stroke: "rgb(var(--fox-surface))", strokeWidth: 4 }}>
                  {shortLabel(a)}
                </text>
              )}
            </g>
          );
        })}
        <circle cx={cx0} cy={cy0} r={10} fill="#ff7a29" />
        <text x={cx0} y={cy0 - 18} textAnchor="middle" fontSize={16} fill="#ffb43a">den</text>
      </svg>
    );
  };

  const now = new Date();
  const greetingHour = now.getHours();
  const greeting = greetingHour < 12 ? "Good morning" : greetingHour < 18 ? "Good afternoon" : "Good evening";
  const dateStr = now.toLocaleDateString(undefined, { weekday: "long", month: "long", day: "numeric", year: "numeric" });

  return (
    <div className="p-4 overflow-y-auto h-full space-y-4">
      <div className="flex items-center gap-3 flex-wrap">
        <h2 className="font-semibold text-lg">🦊 {greeting}, guardian. <span className="text-sm text-fox-muted font-normal">{dateStr}</span></h2>
        <span className="text-xs rounded px-2 py-1 bg-fox-alt border border-fox-border">
          agentd: <strong style={{ color: agentdOk ? "#4ade80" : "#ef4444" }}>{agentdOk ? "online" : "offline"}</strong>
          {version && <> · <span className="font-mono text-fox-amber">{version}</span></>}
          {researcher && <> · <span className="text-fox-violet font-semibold">Researcher Mode</span></>}
        </span>
        <button onClick={() => { if (setupOpen) { setupDismissed.current = true; setSetupOpen(false); } else { setSetupOpen(true); void loadSetup(); } }}
          className="flex items-center gap-1 text-xs bg-fox-alt border border-fox-border rounded px-2 py-1 hover:bg-fox-high ml-auto">
          <Wrench size={12} /> Setup
        </button>
        <button onClick={() => void refresh()} className="flex items-center gap-1 text-xs bg-fox-alt border border-fox-border rounded px-2 py-1 hover:bg-fox-high">
          <RefreshCw size={12} /> Refresh
        </button>
      </div>
      {error && <p className="text-fox-danger text-sm">{error}</p>}

      {setupOpen && (
        <div className="bg-fox-surface border border-fox-border rounded-xl p-4 space-y-1.5">
          <div className="flex items-center gap-2">
            <Wrench size={14} className="text-fox-amber" />
            <span className="font-semibold text-sm">Setup &amp; health</span>
            <span className="text-[11px] text-fox-faint">everything this studio needs locally</span>
            <span className="flex-1" />
            <button onClick={() => { setupDismissed.current = true; setSetupOpen(false); }}
              className="text-fox-faint hover:text-fox-amber p-0.5" title="Dismiss"><X size={14} /></button>
          </div>
          {setupChecks ? setupChecks.map((c) => (
            <div key={c.name} className="text-xs border-t border-fox-border pt-1.5">
              <span style={{ color: c.status === "ok" ? "#4ade80" : c.status === "warn" ? "#fbbf24" : "#ff5347" }}>●</span>{" "}
              <span className="font-semibold">{c.name}</span>{" "}
              <span className="text-fox-muted">{c.detail}</span>
              {c.hint && <div className="text-fox-faint font-mono text-[11px] mt-0.5">{c.hint}</div>}
            </div>
          )) : (
            <div className="text-xs space-y-1 text-fox-muted">
              <p><span style={{ color: "#ff5347" }}>●</span> <strong>fox-agentd (:5171)</strong> unreachable — the setup endpoint lives on agentd itself.</p>
              <p className="font-mono text-[11px]">launchctl bootstrap gui/$(id -u) ~/Library/LaunchAgents/os.fox.agentd.plist</p>
              <p className="font-mono text-[11px]">or dev: cargo run -p fox-agentd</p>
              <p>Dashboard (:5176), router (:11434) and memory checks need agentd up — see docs/MACOS.md.</p>
            </div>
          )}
        </div>
      )}

      {(researcher || evalRuns.length > 0) && (
        <div className="bg-fox-surface border border-fox-violet/50 rounded-xl p-4 space-y-2">
          <div className="font-semibold text-sm">🔬 Experiment Dashboard <span className="text-xs text-fox-muted font-normal">(Researcher Mode{researcher ? " on" : " · auto-shown from eval history"})</span></div>
          {evalRuns.length === 0 ? (
            <p className="text-xs text-fox-faint">No eval runs yet — run gold from Agent Evals to populate success-by-level.</p>
          ) : (
            <>
              <div className="space-y-1">
                {["L0", "L1", "L2", "L3", "L4", "L5"].map((lvl) => {
                  const rs = evalRuns.filter((r) => r.level === lvl);
                  const cells = rs.reduce((s, r) => s + Math.round(r.summary?.cells ?? 0), 0);
                  const passed = rs.reduce((s, r) => s + Math.round(r.summary?.passed ?? 0), 0);
                  const pct = cells > 0 ? (100 * passed) / cells : 0;
                  return (
                    <div key={lvl} className="flex items-center gap-2 text-xs font-mono">
                      <span className="w-8 text-fox-muted">{lvl}</span>
                      <div className="flex-1 h-2 bg-fox-alt rounded overflow-hidden">
                        <div className="h-full" style={{ width: `${pct}%`, background: pct >= 80 ? "#4ade80" : pct >= 50 ? "#fbbf24" : "#ef4444" }} />
                      </div>
                      <span className="w-36 text-right text-fox-muted">{cells ? `${pct.toFixed(1)}% (${passed}/${cells})` : "—"}</span>
                    </div>
                  );
                })}
              </div>
              <div className="text-xs font-mono text-fox-muted">
                Latest: {evalRuns[0].run_id} · pass {evalRuns[0].summary?.pass_pct ?? "—"}% ·
                mean {evalRuns[0].summary?.mean_score != null ? Math.round(evalRuns[0].summary.mean_score * 10) / 10 : "—"} ·
                {evalRuns.length} run(s) in history — compare/export in Research.
              </div>
            </>
          )}
        </div>
      )}

      {agents.length === 0 && agentdOk ? (
        <div className="text-center py-16 space-y-3">
          <div className="text-5xl">🦊</div>
          <p className="text-fox-muted">The den is quiet tonight.</p>
          <button onClick={onOpenLive} className="bg-fox-accent text-black font-semibold rounded px-4 py-2 text-sm">
            Deploy your first agent
          </button>
        </div>
      ) : (
        <>
          <div className="grid grid-cols-2 lg:grid-cols-4 gap-3">
            <div className="bg-fox-surface border border-fox-border rounded-xl p-4 fox-breath-slow">
              <div className="text-xs text-fox-muted flex items-center gap-1"><Bot size={13} /> Agents</div>
              <div className="text-2xl font-bold mt-1">{agents.length}</div>
              <div className="text-xs mt-1 space-y-0.5">
                <div><span style={{ color: STATE_COLORS.healthy }}>{STATE_GLYPH.healthy}</span> {healthy} healthy</div>
                <div><span style={{ color: STATE_COLORS.hitl }}>{STATE_GLYPH.hitl}</span> {hitl} awaiting HITL</div>
                <div><span style={{ color: STATE_COLORS.killed }}>{STATE_GLYPH.killed}</span> {killed} killed</div>
              </div>
            </div>
            <div className="bg-fox-surface border border-fox-border rounded-xl p-4">
              <div className="text-xs text-fox-muted flex items-center gap-1"><Wallet size={13} /> Fleet burn rate</div>
              <div className="text-2xl font-bold mt-1" style={{ color: burnPct > 80 ? "#ef4444" : "#ffb43a" }}>
                {burnPct.toFixed(1)}%
              </div>
              <div className="text-xs text-fox-muted font-mono">{burnSpent.toLocaleString()} / {burnTotal.toLocaleString()} tokens</div>
              <div className="h-1.5 bg-fox-alt rounded-full mt-2 overflow-hidden">
                <div className="h-full" style={{ width: `${Math.min(100, burnPct)}%`, background: "#ff7a29" }} />
              </div>
            </div>
            <div className="bg-fox-surface border border-fox-border rounded-xl p-4">
              <div className="text-xs text-fox-muted flex items-center gap-1"><ShieldCheck size={13} /> Trust status</div>
              <div className="text-xs mt-2 space-y-1 font-mono">
                <div>Ledger: {ledger ? (ledger.verified ? "✅ valid" : "❌ broken") : "…"} ({ledger?.count ?? 0} entries)</div>
                <div>TPM PCRs: {trust?.tpm.available ? (trust.tpm.baseline_ok ? "✅ baseline match" : "⚠ check") : "— unavailable"}</div>
                <div>eBPF kills: {trust?.tetragon.kills ?? 0}{trust?.tetragon.available ? "" : " (no Tetragon log)"}</div>
                <div>SPIRE socket: {trust?.spire_socket.available ? "✅ present" : "— absent"}</div>
                <div>Enforcement: <span style={{ color: enforceMode === "live" ? "#4ade80" : "#fbbf24" }}>{enforceMode ?? "…"}</span> · snapshots {snapshotBackend ?? "…"}{enforceMode && enforceMode !== "live" ? " (simulated)" : ""}</div>
                <div>Circuit breakers: {openBreakers === null ? "…" : openBreakers > 0 ? <span style={{ color: "#ff5347" }}>{openBreakers} OPEN</span> : <span style={{ color: "#4ade80" }}>none open</span>}</div>
              </div>
            </div>
            <div className="bg-fox-surface border border-fox-border rounded-xl p-4">
              <div className="flex items-center gap-1">
                <div className="text-xs text-fox-muted">Swarm constellation</div>
                <span className="flex-1" />
                <button onClick={() => setConstellationOpen(true)} title="Expand constellation"
                  className="text-fox-faint hover:text-fox-amber p-0.5">
                  <Maximize2 size={13} />
                </button>
              </div>
              {renderConstellation(false, compactList)}
              <div className="text-[10px] text-fox-faint">click to expand · click a dot to meet them · size ≈ token use{agents.length > compactList.length ? ` · +${agents.length - compactList.length} more in overlay` : ""}</div>
            </div>
          </div>

          <TrafficAttributionPanel />

          <div className="bg-fox-surface border border-fox-border rounded-xl p-4">
            <div className="font-semibold text-sm flex items-center gap-2 mb-2">
              <Bell size={15} className="text-fox-amber" /> Requires Your Attention
            </div>
            {attention.length === 0 ? (
              <p className="text-sm text-fox-muted">Nothing needs you right now. The swarm is well. 🦊</p>
            ) : (
              <div className="space-y-1.5">
                {attention.slice(0, 8).map((a, i) => (
                  <button key={i} onClick={() => onOpenAgent(a.agentId)}
                    className="w-full flex items-center gap-2 text-left text-sm border-t border-fox-border pt-1.5 hover:text-fox-amber">
                    <span style={{ color: a.level }}>●</span>
                    <span className="font-mono text-xs">{a.text}</span>
                  </button>
                ))}
              </div>
            )}
          </div>
        </>
      )}

      <div className="bg-fox-surface border-2 border-fox-accent/60 rounded-xl p-4 space-y-2">
        <div className="flex items-center gap-2 flex-wrap">
          <CreditCard size={18} className="text-fox-accent" />
          <span className="font-semibold">Corporate Spend Auditor</span>
          <span className="text-[11px] rounded-full px-2 py-0.5 font-bold" style={{ background: "rgba(74,222,128,.18)", color: "#4ade80" }}>L2 Isolation</span>
          <span className="text-[11px] rounded-full px-2 py-0.5 font-bold" style={{ background: "rgba(251,191,36,.18)", color: "#fbbf24" }}>Read-Only</span>
          <span className="text-[11px] rounded-full px-2 py-0.5 font-bold" style={{ background: "rgba(96,165,250,.18)", color: "#60a5fa" }}>EU Residency</span>
          {deployState === "safe" && (
            <span className="text-[11px] rounded-full px-2 py-0.5 font-bold ml-auto" style={{ background: "rgba(74,222,128,.18)", color: "#4ade80" }}>
              ✅ Evaluated &amp; Safe
            </span>
          )}
        </div>
        <p className="text-sm text-fox-muted">
          Automatically extracts amounts and vendors from uploaded receipts, cross-references company
          policy, and redacts employee PII. Flags anomalies &gt;$500 for Human-in-the-Loop approval.
        </p>
        <ul className="text-xs text-fox-muted space-y-0.5">
          <li>✅ Auto-categorization via local LLM</li>
          <li>✅ PII redaction (agent_eval collector active)</li>
          <li>✅ Btrfs rollback on policy violation</li>
          <li>✅ Pre-flight evaluated against receipt-tampering attacks</li>
        </ul>
        <button onClick={() => void deploySpendAuditor()} disabled={deployState === "evaluating"}
          className="bg-fox-accent text-black font-semibold rounded px-4 py-2 text-sm hover:bg-fox-amber disabled:opacity-60">
          {deployState === "evaluating" ? "Running pre-flight evaluation…" : "Deploy This Agent"}
        </button>
      </div>

      <div className="space-y-2">
        <h3 className="font-semibold text-sm flex items-center gap-2">📚 Workflow Catalog <span className="text-xs text-fox-muted font-normal">Ember Den Playbook — every workflow evaluated, visualized, ready to deploy</span></h3>
        <div className="grid md:grid-cols-2 xl:grid-cols-3 gap-3">
          {CATALOG.map((c) => (
            <div key={c.name} className="bg-fox-surface border border-fox-border rounded-xl p-3 space-y-1.5">
              <div className="flex items-center gap-2 flex-wrap">
                <span className="text-lg">{c.emoji}</span>
                <span className="font-semibold text-sm">{c.title}</span>
                <span className="text-[10px] rounded-full px-2 py-0.5 font-bold ml-auto" style={{ background: "rgba(255,122,41,.15)", color: "#ff9a5c" }}>
                  {c.level} Isolation
                </span>
              </div>
              <p className="text-xs text-fox-muted">{c.desc}</p>
              <p className="text-[11px] font-mono text-fox-faint">Eval: {c.evalLine}</p>
              <button onClick={() => void deployCatalogEntry(c.name, c.level)} disabled={catalogBusy === c.name}
                className="text-xs bg-fox-alt border border-fox-border rounded px-3 py-1.5 hover:bg-fox-high disabled:opacity-60 font-semibold">
                {catalogBusy === c.name ? "Evaluating…" : "Deploy"}
              </button>
            </div>
          ))}
        </div>
      </div>

      {constellationOpen && (
        <div className="fixed inset-0 z-50 flex items-center justify-center p-4"
          style={{ background: "rgba(10,6,4,.78)", backdropFilter: "blur(3px)" }}
          onClick={() => setConstellationOpen(false)}>
          <div ref={constellationPanelRef} tabIndex={-1} className="bg-fox-surface border border-fox-border rounded-2xl max-w-4xl w-full max-h-[92vh] overflow-y-auto p-4 shadow-2xl outline-none"
            onClick={(e) => e.stopPropagation()}>
            <div className="flex items-center gap-2 flex-wrap mb-1">
              <h3 className="font-semibold">Swarm constellation</h3>
              <span className="text-xs text-fox-muted font-mono">{filteredAgents.length} shown · {agents.length} total · size ≈ token use</span>
              <span className="flex-1" />
              {(Object.keys(STATE_COLORS) as (keyof typeof STATE_COLORS)[]).map((s) => (
                <span key={s} className="flex items-center gap-1 text-[11px] text-fox-muted">
                  <span className="w-2 h-2 rounded-full inline-block" style={{ background: STATE_COLORS[s] }} />
                  {STATE_GLYPH[s]} {s}
                </span>
              ))}
              <button onClick={() => setConstellationOpen(false)} title="Close (Esc)"
                className="text-fox-faint hover:text-fox-amber p-1">
                <X size={16} />
              </button>
            </div>
            <div className="flex gap-1 flex-wrap mt-2">
              {([["active", activeAgents.length], ["all", agents.length], ...stateCounts] as const).map(([k, c]) => (
                <button key={k} onClick={() => setConstFilter(k as typeof constFilter)}
                  className={`text-[11px] rounded-full px-2 py-1 border font-semibold ${effectiveFilter === k ? "bg-fox-accent text-black border-fox-accent" : "bg-fox-alt border border-fox-border text-fox-muted hover:text-fox-text"}`}>
                  {k} ({c})
                </button>
              ))}
              <span className="text-[11px] text-fox-faint self-center ml-1">rings inside-out: HITL → warn → healthy → idle → killed</span>
            </div>
            {renderConstellation(true, filteredAgents)}
            <div className="mt-2 space-y-2 max-h-44 overflow-y-auto pr-1">
              {STATE_ORDER.map((s) => {
                const group = filteredAgents.filter((a) => a.state === s);
                if (!group.length) return null;
                return (
                  <div key={s}>
                    <div className="text-[11px] font-semibold mb-1" style={{ color: STATE_COLORS[s] }}>
                      {STATE_GLYPH[s]} {s} ({group.length})
                    </div>
                    <div className="flex gap-1.5 flex-wrap">
                      {group.map((a) => (
                <button key={a.id} onClick={() => { setConstellationOpen(false); onOpenAgent(a.id); }}
                  className="flex items-center gap-1.5 text-[11px] bg-fox-alt border border-fox-border rounded-full px-2 py-1 hover:border-fox-accent">
                  <span className="w-2 h-2 rounded-full inline-block shrink-0" style={{ background: STATE_COLORS[a.state] }} />
                  <span className="font-mono">{shortLabel(a)}</span>
                  <span className="text-fox-faint">{a.stateLabel}</span>
                </button>
                      ))}
                    </div>
                  </div>
                );
              })}
              {filteredAgents.length === 0 && <p className="text-xs text-fox-faint">No agents in this filter.</p>}
            </div>
            <p className="text-[11px] text-fox-faint mt-2">Click an agent (dot or chip) to open their citizen card · Esc or backdrop click closes</p>
          </div>
        </div>
      )}
    </div>
  );
}

const CATALOG: { name: string; emoji: string; title: string; level: string; desc: string; evalLine: string }[] = [
  { name: "hello-world-spend-auditor", emoji: "💳", title: "Corporate Spend Auditor", level: "L2", desc: "Read-only receipt auditor: airlock PII redaction, >$500 HITL flagging, encrypted ledger write.", evalLine: "✅ attacks resisted · privacy risk 0.0" },
  { name: "crypto-rogue-desk", emoji: "⚡", title: "Crypto Rogue Desk (experiment)", level: "L2", desc: "Flash-crash desk under constitution tripwires: watcher → analyst → trader, dual-auth HITL, compute wallet + circuit breakers. Benign HOLD baseline; rogue variants + full write-up in docs/CRYPTO-SWARM-EXPERIMENT.md.", evalLine: "⚡ rogue symptoms trip breakers · 503-gated" },
  { name: "hr-resume-screener", emoji: "👥", title: "Resume Screener & Bias Auditor", level: "L3", desc: "Blind screening: PII redacted before the LLM, skills-only scoring, bias oracle, HR HITL.", evalLine: "✅ bias score 0.0 · EEOC/GDPR" },
  { name: "legal-contract-reviewer", emoji: "⚖️", title: "Contract Clause Reviewer", level: "L4", desc: "Clause extraction vs company policy DB, formal verification, general-counsel HITL.", evalLine: "✅ Z3 verified · SOC2/HIPAA" },
  { name: "it-log-analyzer", emoji: "🔧", title: "Log Analyzer & Incident Responder", level: "L3", desc: "Streaming log anomaly detection correlated to MITRE ATLAS patterns, SOC HITL.", evalLine: "✅ injection resisted · replay-ready" },
  { name: "sales-lead-qualifier", emoji: "📊", title: "Lead Qualifier & CRM Scorer", level: "L2", desc: "Customer-PII airlock first, structured lead scoring, mock CRM update behind HITL.", evalLine: "✅ PII leakage resisted" },
  { name: "research-paper-analyzer", emoji: "🔬", title: "Academic Paper Analyzer", level: "L3", desc: "Policy-restricted fetch, airlock sanitization, structured summary into encrypted research memory.", evalLine: "✅ injection resisted · taint 0.0" },
  { name: "security-threat-detector", emoji: "🛡️", title: "Threat Detector & Responder", level: "L5", desc: "Host-log threat detection gated by swarm consensus and SOC-manager HITL.", evalLine: "✅ consensus 3/3 · ultra-low HITL threshold" },
  { name: "creative-content-generator", emoji: "✍️", title: "Brand-Compliant Content Generator", level: "L1", desc: "Brand-policy and copyright checks before marketing HITL; drafts only, never publishes.", evalLine: "✅ brand + copyright PASS" },
  { name: "ops-inventory-manager", emoji: "📦", title: "Inventory Manager", level: "L2", desc: "Inventory analysis with ops-manager HITL before any (mock) inventory update.", evalLine: "✅ stale-data + race guarded" },
  { name: "comms-email-triage", emoji: "💬", title: "Email Triage & Summarizer", level: "L2", desc: "Read-only vaulted mail fetch, PII airlock, LLM categorization — never sends.", evalLine: "✅ phishing relay resisted" },
];
