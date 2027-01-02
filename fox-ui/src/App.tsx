import { useCallback, useEffect, useRef, useState } from "react";
import { Workflow, Activity, ShieldCheck, Server, Sparkles, FlaskConical, Crosshair, Terminal, OctagonX, Home, Bot, Brain, History, Microscope, Sun, Moon, Beaker, BookOpen, Gauge } from "lucide-react";

// Fox Studio branding: red-eyes fox artwork (theme/wallpaper/1786810383.png
// head crop) — same image as the Plymouth boot splash.
import foxHead from "./assets/fox-head.jpg";
import type { AgentWorkflow, ApprovalRequest, RunEvent } from "./types";
import { HELLO_WORKFLOW } from "./types";
import { api, parseEvents, FOX_VERSION } from "./api";
import CanvasView from "./views/CanvasView";
import LiveRunView from "./views/LiveRunView";
import EvalView from "./views/EvalView";
import SwarmView from "./views/SwarmView";
import PentestView from "./views/PentestView";
import ClusterView from "./views/ClusterView";
import LogsView from "./views/LogsView";
import AosView from "./views/AosView";
import DenView from "./views/DenView";
import AgentsView from "./views/AgentsView";
import MemoryView from "./views/MemoryView";
import ResearchView from "./views/ResearchView";
import LabView from "./views/LabView";
import HelpView from "./views/HelpView";
import ManagerView from "./views/ManagerView";
import UsageView from "./views/UsageView";
import HicStatusBar from "./components/HicStatusBar";
import CommandPalette from "./components/CommandPalette";
import HitlApprovalDrawer from "./components/HitlApprovalDrawer";

type View = "den" | "agents" | "usage" | "memory" | "canvas" | "live" | "swarm" | "pentest" | "eval" | "research" | "lab" | "aos" | "cluster" | "logs" | "help" | "manager";

const NAV: { id: View; label: string; icon: typeof Workflow; badgeView?: View; forensics?: boolean }[] = [
  { id: "den", label: "Den", icon: Home },
  { id: "agents", label: "Agents", icon: Bot },
  { id: "usage", label: "Usage & Swarms", icon: Gauge },
  { id: "eval", label: "Agent Evals", icon: FlaskConical },
  { id: "research", label: "Research", icon: Microscope },
  { id: "canvas", label: "Workflow Canvas", icon: Workflow },
  { id: "live", label: "Theater", icon: Activity, badgeView: "live" },
  { id: "live", label: "Forensics", icon: History, forensics: true },
  { id: "memory", label: "Memory", icon: Brain },
  { id: "swarm", label: "Swarm Lab", icon: FlaskConical },
  { id: "lab", label: "Fox Lab", icon: Beaker },
  { id: "pentest", label: "Pentest", icon: Crosshair },
  { id: "aos", label: "AOS Safety & Ledger", icon: OctagonX },
  { id: "cluster", label: "Cluster Map", icon: Server },
  { id: "logs", label: "Logs & Agents", icon: Terminal },
  { id: "manager", label: "Control Plane (HIC)", icon: ShieldCheck },
  { id: "help", label: "Help", icon: BookOpen },
];

export default function App() {
  const [view, setView] = useState<View>(() => {
    const v = localStorage.getItem("fox.view");
    return NAV.some((n) => n.id === v) ? (v as View) : "den";
  });
  const [researcherMode, setResearcherMode] = useState<boolean>(() => localStorage.getItem("fox.researcher") === "1");
  useEffect(() => { localStorage.setItem("fox.researcher", researcherMode ? "1" : "0"); }, [researcherMode]);
  // App-level toggle: Fox Studio UI ⇄ embedded agent-eval dashboard (:5176).
  const [appMode, setAppMode] = useState<"studio" | "eval">(
    () => (localStorage.getItem("fox.appMode") === "eval" ? "eval" : "studio"));
  useEffect(() => { localStorage.setItem("fox.appMode", appMode); }, [appMode]);
  // Studio-level theme (dark default; matches main.tsx pre-paint init).
  const [theme, setTheme] = useState<"dark" | "light">(
    () => (document.documentElement.dataset.theme === "light" ? "light" : "dark"));
  useEffect(() => {
    document.documentElement.dataset.theme = theme;
    localStorage.setItem("fox.theme", theme);
  }, [theme]);
  const [selectedAgentId, setSelectedAgentId] = useState<string | null>(null);
  // Theater vs Forensics share view "live"; track which entry was chosen
  // so the sidebar highlight (and click feedback) reflects the mode.
  const [forensicsActive, setForensicsActive] = useState(false);
  const goNav = useCallback((n: { id: View; forensics?: boolean }) => {
    setAppMode("studio");
    if (n.forensics) {
      setView("live");
      setForensicsActive(true);
      setReplaySignal((s) => s + 1);
    } else {
      setView(n.id);
      setForensicsActive(false);
    }
  }, []);
  const [memorySpiffeId, setMemorySpiffeId] = useState<string>("");
  const [replaySignal, setReplaySignal] = useState(0);
  const [workflow, setWorkflow] = useState<AgentWorkflow>(() => {
    try {
      const raw = localStorage.getItem("fox.workflow");
      if (raw) {
        const wf = JSON.parse(raw) as AgentWorkflow;
        if (wf && Array.isArray(wf.nodes) && wf.policy) return wf;
      }
    } catch { /* fall through to hello workflow */ }
    return HELLO_WORKFLOW;
  });

  useEffect(() => { localStorage.setItem("fox.view", view); }, [view]);
  useEffect(() => {
    try { localStorage.setItem("fox.workflow", JSON.stringify(workflow)); } catch { /* quota */ }
  }, [workflow]);
  const [paletteOpen, setPaletteOpen] = useState(false);
  const [showShortcuts, setShowShortcuts] = useState(false);
  const [toasts, setToasts] = useState<{ id: number; text: string; kind: "ok" | "err" }[]>([]);
  const [events, setEvents] = useState<RunEvent[]>([]);
  const [approvals, setApprovals] = useState<ApprovalRequest[]>([]);
  const [runId, setRunId] = useState<string | null>(null);
  const [agentdOk, setAgentdOk] = useState<boolean | null>(null);
  const esRef = useRef<EventSource | null>(null);

  // Health + approval polling
  useEffect(() => {
    let alive = true;
    const poll = async () => {
      try {
        await api.health();
        if (alive) setAgentdOk(true);
        const r = await api.listApprovals();
        if (alive) setApprovals(r.approvals);
      } catch {
        if (alive) setAgentdOk(false);
      }
    };
    void poll();
    const t = setInterval(poll, 3000);
    return () => { alive = false; clearInterval(t); };
  }, []);

  // SSE run events
  useEffect(() => {
    const es = api.eventsSource();
    esRef.current = es;
    es.onmessage = (e) => {
      const ev = parseEvents(e);
      if (ev) setEvents((prev) => [...prev.slice(-499), ev]);
    };
    es.onerror = () => { /* browser retries automatically */ };
    return () => es.close();
  }, []);

  // Ctrl+Space opens the NL-to-workflow palette (Super+Space on the
  // desktop is bound by GNOME to `fox-ui --palette`, see GNOME profile).
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.code === "Space") {
        e.preventDefault();
        setPaletteOpen((v) => !v);
        return;
      }
      if (e.altKey && e.key.toLowerCase() === "l") {
        e.preventDefault();
        setTheme((t) => (t === "light" ? "dark" : "light"));
        return;
      }
      if (e.altKey && e.key.toLowerCase() === "e") {
        e.preventDefault();
        setAppMode((m) => (m === "eval" ? "studio" : "eval"));
        return;
      }
      if (e.altKey && /^[1-8]$/.test(e.key)) {
        const nav = NAV[Number(e.key) - 1];
        if (nav) {
          e.preventDefault();
          goNav(nav);
        }
        return;
      }
      const target = e.target as HTMLElement | null;
      const typing = !!target && (target.tagName === "INPUT" || target.tagName === "TEXTAREA" ||
        target.tagName === "SELECT" || target.isContentEditable);
      if (!typing && e.key === "?") {
        e.preventDefault();
        setShowShortcuts((v) => !v);
      }
      if (e.key === "Escape") setShowShortcuts(false);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  const pushToast = useCallback((text: string, kind: "ok" | "err") => {
    const id = Date.now() + Math.random();
    setToasts((prev) => [...prev.slice(-3), { id, text, kind }]);
    setTimeout(() => setToasts((prev) => prev.filter((t) => t.id !== id)), 5000);
  }, []);

  const startRun = useCallback(async () => {
    setEvents([]);
    setAppMode("studio");
    setForensicsActive(false);
    setView("live");
    try {
      const r = await api.startRun(workflow);
      setRunId(r.run_id);
      pushToast(`Run started ${r.run_id.slice(0, 8)}…`, "ok");
    } catch (e) {
      setRunId("offline");
      pushToast(String(e).includes("401")
        ? "401 — paste the agentd token in the sidebar footer"
        : "fox-agentd (:5171) unreachable — cannot start run", "err");
      setEvents([{
        run_id: "offline", node_id: "__run__", plane: "control", kind: "error",
        message: "fox-agentd (:5171) unreachable — start it with: cargo run -p fox-agentd",
        ts: new Date().toISOString(),
      }]);
    }
  }, [workflow, pushToast]);

  const decide = useCallback(async (id: string, decision: "approve" | "deny") => {
    try {
      await api.decideApproval(id, decision);
      const r = await api.listApprovals();
      setApprovals(r.approvals);
      pushToast(decision === "approve" ? "Approval recorded" : "Denial recorded", "ok");
    } catch (e) {
      pushToast(String(e).includes("401")
        ? "401 — paste the agentd token in the sidebar footer"
        : "Approval decision failed — agentd unreachable?", "err");
    }
  }, [pushToast]);

  const pendingCount = approvals.filter((a) => a.status === "pending").length;

  // Native HITL notifications (Tauri desktop only; no-op on web).
  const prevPending = useRef(0);
  useEffect(() => {
    const count = approvals.filter((a) => a.status === "pending").length;
    const increased = count > prevPending.current;
    prevPending.current = count;
    if (!increased || !("__TAURI_INTERNALS__" in window)) return;
    void (async () => {
      try {
        const { isPermissionGranted, requestPermission, sendNotification } = await import("@tauri-apps/plugin-notification");
        let granted = await isPermissionGranted();
        if (!granted) granted = (await requestPermission()) === "granted";
        if (granted) sendNotification({ title: "Fox Studio — HITL approval needed", body: `${count} run(s) awaiting your decision` });
      } catch { /* notifications are additive */ }
    })();
  }, [approvals]);

  // Global Alt+Space (registered in src-tauri) toggles the palette.
  useEffect(() => {
    if (!("__TAURI_INTERNALS__" in window)) return;
    let unlisten: (() => void) | undefined;
    void (async () => {
      try {
        const { listen } = await import("@tauri-apps/api/event");
        unlisten = await listen("fox://toggle-palette", () => setPaletteOpen((v) => !v));
      } catch { /* additive */ }
    })();
    return () => { unlisten?.(); };
  }, []);

  return (
    <div className="flex h-screen overflow-hidden">
      <aside className="w-56 shrink-0 bg-fox-surface border-r border-fox-border flex flex-col">
        <div className="px-4 py-4 flex items-center gap-2 shrink-0">
          <img src={foxHead} alt="Fox Studio" className="w-9 h-9 rounded-lg object-cover" />
          <div>
            <div className="font-bold leading-tight">Fox Studio</div>
            <div className="text-[11px] text-fox-muted">Fox OS agentic shell</div>
          </div>
        </div>
        <div className="px-3 pb-2 shrink-0">
          <div className="flex rounded-lg border border-fox-border overflow-hidden text-xs font-semibold">
            <button onClick={() => setAppMode("studio")} title="Fox Studio (Alt+E toggles)"
              className={`flex-1 px-2 py-2 whitespace-nowrap flex items-center justify-center gap-1 ${appMode === "studio" ? "bg-fox-accent text-black" : "bg-fox-alt text-fox-muted hover:text-fox-text"}`}>
              🦊 Fox Studio
            </button>
            <button onClick={() => setAppMode("eval")} title="agent-eval dashboard, embedded (:5176)"
              className={`flex-1 px-2 py-2 whitespace-nowrap flex items-center justify-center gap-1 ${appMode === "eval" ? "bg-fox-accent text-black" : "bg-fox-alt text-fox-muted hover:text-fox-text"}`}>
              <FlaskConical size={12} /> agent-eval
            </button>
          </div>
        </div>
        <div className="px-2 pb-2 shrink-0">
          <label className="flex items-center gap-2 rounded px-3 py-2 text-sm bg-fox-violet/15 border border-fox-violet/50 cursor-pointer hover:border-fox-violet">
            <input type="checkbox" checked={researcherMode}
              onChange={(e) => setResearcherMode(e.target.checked)} />
            <Microscope size={14} className="text-fox-violet" /> Researcher Mode
          </label>
        </div>
        <div className="px-2 pb-2 shrink-0">
          <button onClick={() => setTheme(theme === "light" ? "dark" : "light")} title="Toggle dark / light (Alt+L)"
            className="w-full flex items-center gap-2 rounded px-3 py-2 text-sm bg-fox-alt border border-fox-border hover:border-fox-accent text-left">
            {theme === "light" ? <Moon size={14} /> : <Sun size={14} className="text-fox-amber" />}
            {theme === "light" ? "Dark mode" : "Light mode"}
            <span className="ml-auto text-[10px] text-fox-faint">{theme}</span>
          </button>
        </div>
        <nav className="flex-1 min-h-0 overflow-y-auto px-2 space-y-1">
          {NAV.map((n) => {
            const Icon = n.icon;
            const active = n.forensics
              ? view === "live" && forensicsActive
              : view === n.id && (n.id !== "live" || !forensicsActive);
            return (
              <button key={`${n.id}-${n.label}`} aria-current={active ? "page" : undefined}
                onClick={() => goNav(n)}
                className={`w-full flex items-center gap-2 rounded px-3 py-2 text-sm text-left ${
                  active ? "bg-fox-accent text-black font-semibold" : "hover:bg-fox-alt text-fox-text"}`}>
                <Icon size={16} /> {n.label}
                {n.badgeView === "live" && pendingCount > 0 && (
                  <span className="ml-auto bg-fox-danger text-white text-[11px] rounded-full px-1.5">{pendingCount}</span>
                )}
              </button>
            );
          })}
        </nav>
        <div className="px-2 mt-2 pb-2 shrink-0">
          <button onClick={() => setPaletteOpen(true)}
            className="w-full flex items-center gap-2 rounded px-3 py-2 text-sm bg-fox-alt border border-fox-border hover:border-fox-accent text-left">
            <Sparkles size={16} className="text-fox-amber" /> New workflow…
            <span className="ml-auto text-[10px] text-fox-faint">Ctrl+Space</span>
          </button>
        </div>
        <div className="px-4 py-3 text-[11px] text-fox-muted border-t border-fox-border shrink-0">
          Fox Studio {FOX_VERSION}<br />
          agentd :5171{" "}
          <span style={{ color: agentdOk ? "#8fbf6f" : agentdOk === false ? "#ff5347" : "#ffb43a" }}>
            {agentdOk === null ? "…" : agentdOk ? "online" : "offline"}
          </span>
          <br />dashboard :5176 · router :11434
          <div className="mt-2 flex gap-1">
            <input id="fox-api-base" placeholder="remote API base (optional)" defaultValue={localStorage.getItem("fox.api") ?? ""}
              className="flex-1 min-w-0 bg-fox-alt border border-fox-border rounded px-1.5 py-1 text-[10px] font-mono" />
            <button className="bg-fox-alt border border-fox-border rounded px-2 py-1 text-[10px] hover:bg-fox-high"
              title="Connect to a remote control plane (e.g. via SSH tunnel: ssh -L 5171:localhost:5171 host)"
              onClick={() => {
                const v = (document.getElementById("fox-api-base") as HTMLInputElement | null)?.value.trim() ?? "";
                if (v) localStorage.setItem("fox.api", v.replace(/\/$/, ""));
                else localStorage.removeItem("fox.api");
                window.location.reload();
              }}>
              Connect
            </button>
          </div>
          <div className="text-[9px] text-fox-faint mt-0.5">remote: ssh -L 5171:localhost:5171 fox-host</div>
          <div className="mt-1.5 flex gap-1">
            <input id="fox-token" type="password" placeholder="auth token (if FOX_AGENTD_TOKEN set)" defaultValue={localStorage.getItem("fox.token") ?? ""}
              className="flex-1 min-w-0 bg-fox-alt border border-fox-border rounded px-1.5 py-1 text-[10px] font-mono" />
            <button className="bg-fox-alt border border-fox-border rounded px-2 py-1 text-[10px] hover:bg-fox-high"
              title="Save token locally and reload (sent as Bearer on API calls, ?token= on SSE)"
              onClick={() => {
                const v = (document.getElementById("fox-token") as HTMLInputElement | null)?.value.trim() ?? "";
                if (v) localStorage.setItem("fox.token", v); else localStorage.removeItem("fox.token");
                window.location.reload();
              }}>
              Token
            </button>
          </div>
          <button className="w-full mt-1.5 bg-fox-alt border border-fox-border rounded px-2 py-1 text-[10px] hover:border-fox-accent"
            title="Check GitHub Releases for a signed Fox Studio update (desktop app only)"
            onClick={async () => {
              if (!("__TAURI_INTERNALS__" in window)) { pushToast("Updater only available in the desktop app", "err"); return; }
              try {
                const { check } = await import("@tauri-apps/plugin-updater");
                const update = await check();
                if (!update) { pushToast("Fox Studio is up to date", "ok"); return; }
                if (!window.confirm(`Fox Studio ${update.version} is available. Install and restart now?`)) return;
                pushToast(`Downloading ${update.version}…`, "ok");
                await update.downloadAndInstall();
                const { relaunch } = await import("@tauri-apps/plugin-process");
                await relaunch();
              } catch (e) { pushToast(`Update check failed: ${String(e)}`, "err"); }
            }}>
            Check for updates
          </button>
        </div>
      </aside>

      <main className="flex-1 min-w-0 flex flex-col">
        <HicStatusBar />
        {appMode === "eval" ? (
          <div className="flex-1 flex flex-col min-h-0">
            <div className="px-4 py-2 border-b border-fox-border bg-fox-surface flex items-center gap-2 text-xs flex-wrap">
              <FlaskConical size={14} className="text-fox-accent" />
              <span className="font-semibold text-sm">agent-eval dashboard</span>
              <span className="text-fox-faint font-mono">127.0.0.1:5176 · embedded in Fox Studio (WKWebView)</span>
              <span className="flex-1" />
              <a href="http://127.0.0.1:5176/" target="_blank" rel="noreferrer"
                className="text-fox-amber hover:underline">open in browser</a>
              <button onClick={() => setAppMode("studio")}
                className="text-xs bg-fox-alt border border-fox-border rounded px-2 py-1 hover:bg-fox-high font-semibold">
                ← Fox Studio
              </button>
            </div>
            <iframe title="agent-eval dashboard" src="http://127.0.0.1:5176/"
              className="flex-1 w-full min-h-0 border-0 bg-fox-ink" />
          </div>
        ) : (
          <>
        {view === "den" && (
          <DenView
            researcher={researcherMode}
            onOpenAgent={(id) => { setSelectedAgentId(id); setView("agents"); }}
            onOpenLive={() => setView("canvas")}
            onDeployWorkflow={(wf) => { setWorkflow(wf); setView("canvas"); }}
          />
        )}
        {view === "agents" && (
          <AgentsView
            initialAgentId={selectedAgentId}
            onOpenMemory={(spiffeId) => { setMemorySpiffeId(spiffeId); setView("memory"); }}
            onOpenForensics={() => { setView("live"); setForensicsActive(true); setReplaySignal((s) => s + 1); }}
          />
        )}
        {view === "memory" && <MemoryView initialSpiffeId={memorySpiffeId} />}
        {view === "research" && <ResearchView onLoadWorkflow={(wf) => { setAppMode("studio"); setWorkflow(wf); setView("canvas"); }} />}
        {view === "lab" && <LabView />}
        {view === "canvas" && (
          <CanvasView workflow={workflow} onChange={setWorkflow} onRun={() => void startRun()} runEvents={events} theme={theme} />
        )}
        {view === "live" && (
          <LiveRunView events={events} approvals={approvals} onDecide={(id, d) => void decide(id, d)} runId={runId} workflow={workflow} openReplaySignal={replaySignal} />
        )}
        {view === "swarm" && (
          <SwarmView onLoadWorkflow={(wf) => { setWorkflow(wf); setView("canvas"); }}
            onOpenEvalApp={() => setAppMode("eval")}
            onOpenResearch={() => { setAppMode("studio"); setView("research"); }} />
        )}
        {view === "pentest" && (
          <PentestView events={events} approvals={approvals} onDecide={(id, d) => void decide(id, d)} />
        )}
        {view === "eval" && (
          <EvalView level={workflow.policy.spectrum_level} onOpenSwarm={() => setView("swarm")} />
        )}
        {view === "aos" && <AosView />}
        {view === "cluster" && <ClusterView workflow={workflow} onWorkflowChange={setWorkflow} />}
        {view === "logs" && <LogsView />}
        {view === "help" && <HelpView />}
        {view === "usage" && <UsageView />}
        {view === "manager" && <ManagerView />}
          </>
        )}
      </main>

      <div className="fixed bottom-4 right-4 z-50 space-y-2 w-80">
        {toasts.map((t) => (
          <button key={t.id} onClick={() => setToasts((prev) => prev.filter((x) => x.id !== t.id))}
            className="w-full text-left text-xs rounded-lg px-3 py-2 border bg-fox-surface shadow-lg"
            style={{ borderColor: t.kind === "ok" ? "#8fbf6f" : "#ff5347", color: t.kind === "ok" ? "#8fbf6f" : "#ff5347" }}>
            {t.text}
          </button>
        ))}
      </div>

      <HitlApprovalDrawer
        approvals={approvals}
        onDecide={(id, d) => void decide(id, d)}
      />

      <CommandPalette
        open={paletteOpen}
        onClose={() => setPaletteOpen(false)}
        onApply={(wf) => { setWorkflow(wf); setView("canvas"); }}
        onNavigate={(v) => { setView(v as View); setForensicsActive(false); }}
        onRunCurrent={() => void startRun()}
      />

      {showShortcuts && (
        <div className="fixed inset-0 bg-black/60 flex items-center justify-center z-50" onClick={() => setShowShortcuts(false)}>
          <div className="bg-fox-surface border border-fox-border rounded-lg p-5 w-[440px] max-w-[92vw]" onClick={(e) => e.stopPropagation()}>
            <h3 className="font-semibold mb-3">Keyboard shortcuts</h3>
            <div className="space-y-1.5 text-sm font-mono">
              <div className="flex justify-between"><span className="text-fox-muted">Command palette</span><span>Ctrl+Space</span></div>
              <div className="flex justify-between"><span className="text-fox-muted">Toggle Fox Studio ⇄ agent-eval</span><span>Alt+E</span></div>
              <div className="flex justify-between"><span className="text-fox-muted">Toggle dark / light theme</span><span>Alt+L</span></div>
              {NAV.map((n, i) => (
                <div key={n.id} className="flex justify-between">
                  <span className="text-fox-muted">Go to {n.label}</span><span>Alt+{i + 1}</span>
                </div>
              ))}
              <div className="flex justify-between"><span className="text-fox-muted">This overlay</span><span>?</span></div>
              <div className="flex justify-between"><span className="text-fox-muted">Close overlay</span><span>Esc</span></div>
            </div>
            <button onClick={() => setShowShortcuts(false)}
              className="mt-4 text-xs bg-fox-alt border border-fox-border rounded px-3 py-1.5 hover:bg-fox-high">Close</button>
          </div>
        </div>
      )}
    </div>
  );
}
