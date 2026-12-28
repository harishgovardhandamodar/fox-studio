import { useEffect, useState } from "react";
import { Server, RefreshCw, BrainCircuit } from "lucide-react";
import { api } from "../api";
import type { AgentWorkflow } from "../types";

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

  const load = async () => {
    try {
      setData(await api.cluster());
      setError("");
    } catch (e) {
      setError(`cluster unreachable — start fox-model-router (:11434) and fox-agentd (:5171). (${String(e)})`);
    }
  };

  useEffect(() => { void load(); }, []);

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

      {error && <p className="text-fox-danger text-sm">{error}</p>}

      <div className="bg-fox-surface border border-fox-border rounded-lg p-3 text-sm">
        <div className="font-semibold mb-1">fox-model-router</div>
        <div className="font-mono text-xs text-fox-muted break-all">
          {JSON.stringify(health).slice(0, 600) || "—"}
        </div>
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
