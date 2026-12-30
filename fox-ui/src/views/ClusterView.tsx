import { useEffect, useState } from "react";
import { Server, RefreshCw, BrainCircuit } from "lucide-react";
import { api, type ClusterViewPayload, type Metrics } from "../api";
import type { AgentWorkflow } from "../types";
import TrendChart from "../components/TrendChart";

function fmtUptime(s: number): string {
  if (s < 60) return `${s}s`;
  if (s < 3600) return `${Math.floor(s / 60)}m ${s % 60}s`;
  return `${Math.floor(s / 3600)}h ${Math.floor((s % 3600) / 60)}m`;
}
const sumObj = (o: Record<string, number>) => Object.values(o).reduce((a, b) => a + b, 0);

interface ModelInfo { id: string; owned_by?: string }

export default function ClusterView({
  workflow, onWorkflowChange,
}: {
  workflow?: AgentWorkflow;
  onWorkflowChange?: (wf: AgentWorkflow) => void;
}) {
  const [data, setData] = useState<Record<string, unknown> | null>(null);
  const [error, setError] = useState("");
  const [affinity, setAffinity] = useState<Record<string, string>>({});
  const [metrics, setMetrics] = useState<Metrics | null>(null);
  const [histEvents, setHistEvents] = useState<number[]>([]);
  const [histPass, setHistPass] = useState<number[]>([]);
  const [cluster, setCluster] = useState<ClusterViewPayload | null>(null);
  const [clusterMsg, setClusterMsg] = useState("");
  const [clusterBusy, setClusterBusy] = useState(false);
  const [clusterName, setClusterName] = useState("ember-cluster-01");

  const loadCluster = async () => {
    try { setCluster(await api.aosClusterView()); }
    catch (e) { setClusterMsg(`cluster view failed: ${String(e)}`); }
  };

  const discoverCluster = async () => {
    setClusterBusy(true);
    try {
      const r = await api.aosClusterDiscover({ timeout: 3 });
      setClusterMsg(`discovery: ${r.peers.length} peer(s) found via mDNS/FoxDash` +
        (r.notes.length ? ` — ${r.notes.join(" · ")}` : ""));
      await loadCluster();
    } catch (e) { setClusterMsg(`discovery failed: ${String(e)}`); }
    finally { setClusterBusy(false); }
  };

  const formCluster = async () => {
    setClusterBusy(true);
    try {
      const r = await api.aosClusterForm({ name: clusterName.trim() || "ember-cluster-01" });
      setClusterMsg(`✅ cluster "${r.cluster_name}" formed — leader ${r.leader}, ${r.foxdash_registry.units} unit(s) registered in foxDash`);
      await loadCluster();
    } catch (e) { setClusterMsg(`form failed: ${String(e)}`); }
    finally { setClusterBusy(false); }
  };

  const load = async () => {
    try {
      setData(await api.cluster());
      setError("");
    } catch (e) {
      setError(`cluster unreachable — start fox-model-router (:11434) and fox-agentd (:5171). (${String(e)})`);
    }
    try {
      const m = await api.metrics();
      setMetrics(m);
      setHistEvents((h) => [...h.slice(-39), m.events_total]);
      if (m.eval_pass_pct_avg != null) setHistPass((h) => [...h.slice(-39), m.eval_pass_pct_avg as number]);
    } catch { /* metrics optional */ }
  };

  useEffect(() => {
    void load();
    void loadCluster();
    const t = setInterval(() => void load(), 10000);
    return () => clearInterval(t);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const health = (data?.health ?? {}) as Record<string, unknown>;
  const models = (((data?.models ?? {}) as { data?: ModelInfo[] }).data) ?? [];
  const foxdashSparks = (((data?.foxdash ?? {}) as { sparks?: { id?: string; name?: string; lanIp?: string; llmHost?: string; llmPort?: number; llmPorts?: number[]; kind?: string }[] }).sparks) ?? [];
  const posture = String(data?.posture ?? "lan_only");

  return (
    <div className="p-4 overflow-y-auto h-full space-y-4">
      <div className="flex items-center gap-3">
        <h2 className="font-semibold flex items-center gap-2"><Server size={18} className="text-fox-accent" /> Local Model &amp; Cluster Map</h2>
        <span className="text-xs bg-fox-alt border border-fox-border rounded-full px-2 py-0.5">
          posture: <strong className="text-fox-amber">{posture}</strong>
        </span>
        <span className="flex-1" />
        <button onClick={load} className="flex items-center gap-1 text-xs bg-fox-alt border border-fox-border rounded px-2 py-1 hover:bg-fox-high">
          <RefreshCw size={12} /> Refresh
        </button>
      </div>

      <div className="bg-fox-surface border border-fox-border rounded-lg p-3 space-y-3">
        <div className="flex items-center gap-2 flex-wrap">
          <div className="font-semibold text-sm">🦊 DGX Spark Cluster <span className="text-xs text-fox-muted font-normal">(multi-node RDMA fabric · telemetry via foxDash bridge · {cluster?.view.formed ? `leader ${cluster.view.leader}` : "not formed"})</span></div>
          <span className="flex-1" />
          <input value={clusterName} onChange={(e) => setClusterName(e.target.value)} disabled={clusterBusy}
            className="bg-fox-alt border border-fox-border rounded px-2 py-1 text-xs font-mono w-44" placeholder="cluster name" />
          <button onClick={() => void discoverCluster()} disabled={clusterBusy}
            className="bg-fox-alt border border-fox-border rounded px-2 py-1 text-xs hover:bg-fox-high disabled:opacity-50">
            {clusterBusy ? "Scanning…" : "Discover peers"}
          </button>
          <button onClick={() => void formCluster()} disabled={clusterBusy}
            className="bg-fox-accent text-black font-semibold rounded px-2 py-1 text-xs hover:bg-fox-amber disabled:opacity-50">
            Form cluster
          </button>
        </div>
        {clusterMsg && <p className="text-xs text-fox-muted">{clusterMsg}</p>}
        {cluster?.view.note && !cluster.view.formed && (
          <p className="text-xs text-fox-faint">{cluster.view.note}</p>
        )}
        <div className="grid md:grid-cols-2 xl:grid-cols-4 gap-2">
          {(cluster?.view.nodes ?? []).map((n) => (
            <div key={n.node_id} className="bg-fox-ink border border-fox-border rounded-lg p-3 text-xs space-y-1">
              <div className="flex items-center gap-1.5">
                <span className="font-semibold text-sm text-fox-text">{n.node_id}</span>
                {n.role === "leader" && <span className="bg-fox-accent text-black font-bold rounded px-1 py-px text-[9px]">LEADER</span>}
                <span style={{ color: "#8fbf6f" }}>●</span>
              </div>
              <div className="text-fox-muted font-mono">{n.hardware?.platform ?? "unknown platform"}</div>
              <div className="text-fox-muted font-mono">{n.spiffe_id ?? ""}</div>
              <div className="flex justify-between"><span className="text-fox-faint">unified mem</span><span>{n.hardware?.gpu_memory_gb != null ? `${n.hardware.gpu_memory_gb} GB` : "—"}</span></div>
              <div className="flex justify-between"><span className="text-fox-faint">headroom</span><span>{n.metrics?.unified_memory_headroom_gb != null ? `${n.metrics.unified_memory_headroom_gb} GB` : "—"}</span></div>
              <div className="flex justify-between"><span className="text-fox-faint">agents</span><span>{n.metrics?.agents_running ?? 0}</span></div>
              <div className="flex justify-between"><span className="text-fox-faint">fabric</span><span>{n.hardware?.rdma_capable ? (n.hardware.connectx_version ?? "RDMA") : "Ethernet"}</span></div>
            </div>
          ))}
        </div>
        {cluster && cluster.view.formed && (
          <div className="text-xs font-mono text-fox-muted space-y-1">
            <div>total GPU memory <span className="text-fox-text">{cluster.view.total_gpu_memory_gb} GB</span> · fabric <span className="text-fox-text">{cluster.view.total_fabric_gbps} Gb/s</span> · GPUDirect <span className="text-fox-text">{cluster.fabric.gpudirect.status}</span> ({cluster.fabric.gpudirect.detail})</div>
            {cluster.view.links.map((l) => (
              <div key={`${l.a}-${l.b}`}>{l.a} ↔ {l.b}: {l.kind} · {l.bandwidth_gbps} Gb/s nominal · {l.latency_us} µs {l.measured ? "(measured)" : "(estimated)"} {l.gpudirect ? "· GPUDirect capable" : ""}</div>
            ))}
          </div>
        )}
        {cluster && (cluster.findings.length > 0 || cluster.fabric.findings.length > 0) && (
          <div className="text-xs space-y-0.5">
            {[...cluster.findings, ...cluster.fabric.findings].map((f, i) => (
              <div key={i} style={{ color: f.severity === "critical" ? "#ff5347" : f.severity === "warning" ? "#ffb43a" : "#8fbf6f" }}>
                {f.severity === "critical" ? "🔴" : f.severity === "warning" ? "⚠️" : "ℹ️"} {f.finding}
              </div>
            ))}
          </div>
        )}
      </div>

      {error && <p className="text-fox-danger text-sm">{error}</p>}

      {metrics && (
        <div className="grid grid-cols-2 md:grid-cols-4 xl:grid-cols-8 gap-2">
          {[
            { label: "agentd uptime", value: fmtUptime(metrics.uptime_secs) },
            { label: "workflow runs", value: String(sumObj(metrics.runs_by_status)), sub: JSON.stringify(metrics.runs_by_status) },
            { label: "events buffered", value: String(metrics.events_total) },
            { label: "pentest tasks", value: String(sumObj(metrics.pentest_tasks_by_status)), sub: JSON.stringify(metrics.pentest_tasks_by_status) },
            { label: "findings", value: String(metrics.findings_total), sub: `crit ${metrics.findings_by_severity.critical ?? 0} · high ${metrics.findings_by_severity.high ?? 0}` },
            { label: "approvals pending", value: String(metrics.approvals_pending), sub: `of ${metrics.approvals_total} total` },
            { label: "eval runs", value: String(metrics.eval_runs_total), sub: metrics.eval_pass_pct_avg != null ? `avg pass ${metrics.eval_pass_pct_avg}%` : "no scored runs" },
            { label: "pentest tokens", value: metrics.pentest_tokens_used.toLocaleString(), sub: `${metrics.traffic_entries} traffic entries` },
          ].map((c) => (
            <div key={c.label} className="bg-fox-surface border border-fox-border rounded-lg p-3">
              <div className="text-[11px] text-fox-muted uppercase tracking-wide">{c.label}</div>
              <div className="text-lg font-bold text-fox-accent leading-tight">{c.value}</div>
              {c.sub && <div className="text-[10px] text-fox-faint font-mono break-all">{c.sub}</div>}
            </div>
          ))}
          <div className="bg-fox-surface border border-fox-border rounded-lg p-3 col-span-2">
            <div className="text-[11px] text-fox-muted uppercase tracking-wide mb-1">events trend (10s polls)</div>
            <TrendChart values={histEvents} label="buffered events" />
          </div>
          <div className="bg-fox-surface border border-fox-border rounded-lg p-3 col-span-2">
            <div className="text-[11px] text-fox-muted uppercase tracking-wide mb-1">eval pass % trend</div>
            <TrendChart values={histPass} color="#8fbf6f" label="avg pass %" />
          </div>
        </div>
      )}

      <div className="bg-fox-surface border border-fox-border rounded-lg p-3 text-sm">
        <div className="font-semibold mb-2">fox-model-router health</div>
        {Object.keys(health).length === 0 ? (
          <p className="text-xs text-fox-faint">no health payload reported</p>
        ) : (
          <div className="space-y-1">
            {Object.entries(health).map(([k, v]) => {
              const text = v != null && typeof v === "object" ? JSON.stringify(v).slice(0, 220) : String(v ?? "—");
              const bad = /fail|down|error|unreach|timeout/i.test(text);
              const good = /ok|up|healthy|ready|true/i.test(text) && !bad;
              return (
                <div key={k} className="flex items-baseline gap-3 text-xs font-mono">
                  <span className="w-40 shrink-0 text-fox-muted truncate" title={k}>{k}</span>
                  <span className="break-all" style={{ color: bad ? "#ff5347" : good ? "#8fbf6f" : undefined }}>{text}</span>
                </div>
              );
            })}
          </div>
        )}
      </div>

      <div className="bg-fox-surface border border-fox-border rounded-lg p-3 text-sm">
        <div className="font-semibold mb-2">Fox-Dash fleet (FoxServicesSparkDash registry)</div>
        {foxdashSparks.length === 0 ? (
          <p className="text-xs text-fox-faint">No units registered in Fox-Dash (:5555) — tier-1 discovery falls back to static config/mDNS.</p>
        ) : (
          <div className="space-y-1">
            {foxdashSparks.map((s) => (
              <div key={s.id ?? s.name} className="flex items-center gap-2 text-xs font-mono">
                <span className="font-semibold text-fox-text">{s.name ?? s.id}</span>
                <span className="text-fox-muted">{s.llmHost || s.lanIp || "localhost"}</span>
                <span className="text-fox-amber">{(s.llmPorts ?? [s.llmPort ?? 8888]).join(", ")}</span>
                {s.kind && <span className="text-fox-faint">{s.kind}</span>}
              </div>
            ))}
          </div>
        )}
      </div>

      <div className="grid md:grid-cols-2 gap-3">
        {models.map((m) => (
          <div key={m.id} className="bg-fox-surface border border-fox-border rounded-lg p-3">
            <div className="flex items-center gap-2 font-semibold text-sm">
              <BrainCircuit size={16} className="text-fox-accent" /> {m.id}
            </div>
            <div className="text-xs text-fox-muted mt-1">served by {m.owned_by ?? "unknown node"}</div>
            <label className="block text-xs text-fox-muted mt-2">
              Pin workflow nodes using this model to
              <select className="mt-1 w-full bg-fox-alt border border-fox-border rounded px-2 py-1 text-sm text-fox-text"
                value={affinity[m.id] ?? "local-first"}
                onChange={(e) => {
                  const v = e.target.value;
                  setAffinity({ ...affinity, [m.id]: v });
                  // Persist into the canvas workflow (nodes using this model).
                  if (workflow && onWorkflowChange) {
                    onWorkflowChange({
                      ...workflow,
                      nodes: workflow.nodes.map((n) =>
                        n.model?.model_id === m.id && n.model
                          ? { ...n, model: { ...n.model, node_affinity: v } }
                          : n),
                    });
                  }
                }}>
                <option value="local-first">local-first (router decides)</option>
                <option value="sparkdash-1">sparkdash-1 (DGX Spark / GPU)</option>
                <option value="lan-cpu">lan-cpu (fast local CPU/NPU)</option>
              </select>
            </label>
          </div>
        ))}
        {models.length === 0 && !error && (
          <p className="text-sm text-fox-faint">No models reported yet — router tier-1 (FoxServicesSparkDash) may be offline; LAN peers are tried next.</p>
        )}
      </div>
    </div>
  );
}
