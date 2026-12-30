import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  ReactFlow, Background, Controls, MiniMap, addEdge, Handle, Position,
  type Node, type Edge, type Connection,
} from "@xyflow/react";
import { Bot, Wrench, ShieldCheck, Zap, FileOutput, Plus, Play, Save, FileCheck2, FlaskConical, Undo2, Redo2 } from "lucide-react";
import { parse as parseYaml, stringify as stringifyYaml } from "yaml";
import type { AgentWorkflow, NodeKind, RunEvent, SpectrumLevel, NetworkMode } from "../types";
import { api } from "../api";

const KIND_META: Record<NodeKind, { label: string; icon: typeof Bot; color: string }> = {
  trigger: { label: "Trigger", icon: Zap, color: "#ffb43a" },
  agent: { label: "Agent", icon: Bot, color: "#ff7a29" },
  mcp_tool: { label: "MCP Tool", icon: Wrench, color: "#7fb4c9" },
  approval_gate: { label: "Approval Gate", icon: ShieldCheck, color: "#8fbf6f" },
  output: { label: "Output", icon: FileOutput, color: "#b8a48d" },
};

function FoxNodeLabel({ data }: { data: { label: string; kind: NodeKind; sub?: string } }) {
  const meta = KIND_META[data.kind];
  const Icon = meta.icon;
  return (
    <div className="px-3 py-2">
      <Handle type="target" position={Position.Left} isConnectable />
      <Handle type="source" position={Position.Right} isConnectable />
      <div className="flex items-center gap-2 font-semibold text-sm">
        <Icon size={16} style={{ color: meta.color }} />
        <span>{data.label}</span>
        <span className="text-[11px] px-1.5 py-0.5 rounded" style={{ background: meta.color, color: "#171310" }}>
          {meta.label}
        </span>
      </div>
      {data.sub && <div className="text-xs text-fox-muted mt-1 truncate">{data.sub}</div>}
    </div>
  );
}

const nodeTypes = { foxNode: FoxNodeLabel };

interface Props {
  workflow: AgentWorkflow;
  onChange: (wf: AgentWorkflow) => void;
  onRun: () => void;
  runEvents?: RunEvent[];
  theme?: "dark" | "light";
}

interface SavedEntry { stem: string; label: string; level: string }

export default function CanvasView({ workflow, onChange, onRun, runEvents, theme = "dark" }: Props) {
  const [selected, setSelected] = useState<string | null>(null);
  const [yamlOpen, setYamlOpen] = useState(true);
  const [yamlText, setYamlText] = useState(() => stringifyYaml(workflow));
  const [yamlDirty, setYamlDirty] = useState(false);
  const [status, setStatus] = useState<string>("");
  const [positions, setPositions] = useState<Record<string, { x: number; y: number }>>({});
  // Undo/redo history (debounced workflow snapshots).
  const pastRef = useRef<string[]>([]);
  const futureRef = useRef<string[]>([]);
  const applyingRef = useRef(false);
  const histTimer = useRef<number | undefined>(undefined);
  const [, setHistVer] = useState(0);
  useEffect(() => {
    if (applyingRef.current) { applyingRef.current = false; return; }
    window.clearTimeout(histTimer.current);
    histTimer.current = window.setTimeout(() => {
      const snap = JSON.stringify(workflow);
      if (pastRef.current[pastRef.current.length - 1] !== snap) {
        pastRef.current = [...pastRef.current.slice(-49), snap];
        futureRef.current = [];
        setHistVer((v) => v + 1);
      }
    }, 450);
    return () => window.clearTimeout(histTimer.current);
  }, [workflow]);
  const undo = useCallback(() => {
    if (pastRef.current.length < 2) return;
    const cur = pastRef.current.pop()!;
    futureRef.current.unshift(cur);
    applyingRef.current = true;
    onChange(JSON.parse(pastRef.current[pastRef.current.length - 1]) as AgentWorkflow);
    setHistVer((v) => v + 1);
  }, [onChange]);
  const redo = useCallback(() => {
    const next = futureRef.current.shift();
    if (!next) return;
    pastRef.current.push(next);
    applyingRef.current = true;
    onChange(JSON.parse(next) as AgentWorkflow);
    setHistVer((v) => v + 1);
  }, [onChange]);
  useEffect(() => {
    const f = (e: KeyboardEvent) => {
      const t = e.target as HTMLElement | null;
      if (t && (t.tagName === "INPUT" || t.tagName === "TEXTAREA" || t.tagName === "SELECT" || t.isContentEditable)) return;
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "z") { e.preventDefault(); if (e.shiftKey) redo(); else undo(); }
      else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "y") { e.preventDefault(); redo(); }
    };
    window.addEventListener("keydown", f);
    return () => window.removeEventListener("keydown", f);
  }, [undo, redo]);
  const [saved, setSaved] = useState<SavedEntry[]>([]);
  const [libraryOpen, setLibraryOpen] = useState(false);
  const [libraryQuery, setLibraryQuery] = useState("");

  // Saved-workflow picker (files on disk via agentd) + position memory.
  useEffect(() => {
    api.listWorkflows()
      .then((r) => {
        const list = (r.workflows ?? []) as { name?: string; path?: string; level?: string }[];
        setSaved(list.filter((w) => w.path).map((w) => ({
          stem: (w.path!.split("/").pop() ?? w.name ?? "").replace(/\.ya?ml$/, ""),
          label: w.name ?? "workflow",
          level: w.level ?? "",
        })));
      })
      .catch(() => setSaved([]));
  }, []);

  useEffect(() => {
    try {
      const raw = localStorage.getItem(`fox.positions.${workflow.metadata.name}`);
      setPositions(raw ? JSON.parse(raw) : {});
    } catch { setPositions({}); }
  }, [workflow.metadata.name]);

  useEffect(() => {
    const t = setTimeout(() => {
      try { localStorage.setItem(`fox.positions.${workflow.metadata.name}`, JSON.stringify(positions)); } catch { /* private mode */ }
    }, 500);
    return () => clearTimeout(t);
  }, [positions, workflow.metadata.name]);

  // Graph -> YAML auto-sync (paused while the user is typing in the drawer).
  const yamlDirtyRef = useRef(false);
  useEffect(() => { yamlDirtyRef.current = yamlDirty; }, [yamlDirty]);
  useEffect(() => {
    const t = setTimeout(() => {
      if (!yamlDirtyRef.current) setYamlText(stringifyYaml(workflow));
    }, 700);
    return () => clearTimeout(t);
  }, [workflow]);

  const loadSaved = async (stem: string) => {
    try {
      const r = await api.getWorkflow(stem);
      onChange(r.workflow);
      setStatus(`loaded ${stem}.yaml`);
    } catch {
      setStatus(`could not load ${stem} — is fox-agentd (:5171) running?`);
    }
  };

  // Live run highlighting: latest event per node -> status class.
  const nodeStatus = useMemo(() => {
    const map = new Map<string, string>();
    for (const e of runEvents ?? []) {
      if (e.kind === "approval_required") map.set(e.node_id, "rf-waiting");
      else if (e.kind === "denied") map.set(e.node_id, "rf-denied");
      else if (e.kind === "output") map.set(e.node_id, "rf-done");
      else if (e.kind === "execute" || e.kind === "plan") {
        if (!map.has(e.node_id)) map.set(e.node_id, "rf-running");
      }
    }
    return map;
  }, [runEvents]);

  const flowNodes: Node[] = useMemo(() => {
    const triggerNode: Node = {
      id: "trigger", type: "foxNode",
      position: positions["trigger"] ?? { x: 40, y: 140 },
      data: { label: workflow.trigger.type, kind: "trigger" as NodeKind, sub: workflow.trigger.path ?? "" },
      ...(nodeStatus.get("trigger") ? { className: nodeStatus.get("trigger") } : {}),
    };
    const nodes = workflow.nodes.map((n, i) => ({
      id: n.id, type: "foxNode",
      position: positions[n.id] ?? { x: 320 + i * 260, y: 120 + (i % 2) * 190 },
      ...(nodeStatus.get(n.id) ? { className: nodeStatus.get(n.id) } : {}),
      data: {
        label: n.id, kind: n.type as NodeKind,
        sub: n.role ?? n.tool ?? n.model?.model_id ?? "",
      },
    }));
    return [triggerNode, ...nodes];
  }, [workflow, positions, nodeStatus]);

  const flowEdges: Edge[] = useMemo(
    () => workflow.edges.map((e, i) => ({
      id: `${e.from}-${e.to}-${i}`, source: e.from, target: e.to,
      label: e.condition,
    })), [workflow.edges]);

  const onConnect = useCallback((c: Connection) => {
    if (!c.source || !c.target) return;
    onChange({
      ...workflow,
      edges: [...workflow.edges, { from: c.source, to: c.target }],
    });
  }, [workflow, onChange]);

  const onNodesChange = useCallback((changes: any[]) => {
    setPositions((prev) => {
      const next = { ...prev };
      for (const ch of changes) {
        if (ch.type === "position" && ch.position) next[ch.id] = ch.position;
      }
      return next;
    });
  }, []);

  const selectedNode = workflow.nodes.find((n) => n.id === selected) ?? null;

  const patchNode = (patch: Partial<typeof workflow.nodes[number]>) => {
    if (!selectedNode) return;
    onChange({
      ...workflow,
      nodes: workflow.nodes.map((n) => (n.id === selectedNode.id ? { ...n, ...patch } : n)),
    });
  };

  const addNode = (kind: NodeKind) => {
    const id = `${kind}-${workflow.nodes.length + 1}`;
    onChange({
      ...workflow,
      nodes: [...workflow.nodes, {
        id, type: kind, role: kind === "agent" ? "Agent" : undefined,
        model: kind === "agent"
          ? { provider: "sparkdash", model_id: "qwen2.5-7b-instruct", node_affinity: "local-first" }
          : undefined,
        tool: kind === "mcp_tool" ? "shell" : undefined,
        approval_gate: kind === "approval_gate" || kind === "agent"
          ? (kind === "approval_gate" ? { enabled: true, on_actions: ["tool_call"] } : undefined)
          : undefined,
        isolation: kind === "agent"
          ? { filesystem: { rw: ["/tmp/fox-work"] }, allow_tools: [] }
          : undefined,
      }],
    });
    setSelected(id);
  };

  const syncYamlFromGraph = () => { setYamlText(stringifyYaml(workflow)); setYamlDirty(false); };
  const applyYaml = () => {
    try {
      const wf = parseYaml(yamlText) as AgentWorkflow;
      onChange(wf);
      setYamlDirty(false);
      setStatus("YAML applied to canvas");
    } catch (e) {
      setStatus(`YAML parse error: ${String(e)}`);
    }
  };

  const save = async () => {
    try {
      const r = await api.saveWorkflow(workflow.metadata.name, stringifyYaml(workflow));
      setStatus(`saved ~/.config/fox/workflows/${workflow.metadata.name}.yaml`);
      void r;
    } catch {
      setStatus("save failed — is fox-agentd (:5171) running?");
    }
  };

  const validate = async () => {
    try {
      const r = await api.validateYaml(stringifyYaml(workflow));
      setStatus(r.valid ? "workflow valid ✓" : `invalid: ${r.errors.join("; ")}`);
    } catch {
      setStatus("validate failed — is fox-agentd (:5171) running?");
    }
  };

  // Agent-eval framework gate between canvas edits and deployment:
  // formal validation + agentd preflight (ledger/sandbox/gold/formal checks).
  const [evalChip, setEvalChip] = useState<{ ok: boolean; text: string } | null>(null);
  const evaluate = async () => {
    try {
      const [v, pre] = await Promise.all([
        api.validateYaml(stringifyYaml(workflow)),
        api.preflight(workflow.policy.spectrum_level) as Promise<{ passed?: boolean; checks?: { name: string; status: string }[] }>,
      ]);
      const failed = (pre.checks ?? []).filter((c) => c.status === "fail").map((c) => c.name);
      const ok = v.valid && !!pre.passed;
      const text = !v.valid
        ? `eval: formal gate failed (${v.errors.join("; ")})`
        : pre.passed
          ? `eval: preflight passed (${(pre.checks ?? []).map((c) => `${c.name}=${c.status}`).join(", ")})`
          : `eval: preflight FAILED (${failed.join(", ") || "see Agent Evals"})`;
      setEvalChip({ ok, text });
      setStatus(text);
    } catch {
      setEvalChip({ ok: false, text: "eval: preflight unreachable — is fox-agentd (:5171) running?" });
      setStatus("evaluate failed — is fox-agentd (:5171) running?");
    }
  };

  return (
    <div className="flex flex-col h-full">
      <div className="flex items-center gap-2 px-4 py-2 border-b border-fox-border bg-fox-surface flex-wrap">
        <span className="font-semibold">{workflow.metadata.name}</span>
        {saved.length > 0 && (
          <select
            className="bg-fox-alt border border-fox-border rounded px-2 py-1 text-sm max-w-44"
            value=""
            onChange={(e) => { if (e.target.value) void loadSaved(e.target.value); }}
            title="Open a saved workflow from ~/.config/fox/workflows"
          >
            <option value="">Open saved…</option>
            {saved.map((s) => (
              <option key={s.stem} value={s.stem}>{s.label}{s.level ? ` (${s.level})` : ""}</option>
            ))}
          </select>
        )}
        <select
          className="bg-fox-alt border border-fox-border rounded px-2 py-1 text-sm"
          value={workflow.policy.spectrum_level}
          onChange={(e) => onChange({ ...workflow, policy: { ...workflow.policy, spectrum_level: e.target.value as SpectrumLevel } })}
          title="Spectrum isolation level (all nodes)"
        >
          {(["L0", "L1", "L2", "L3", "L4", "L5"] as SpectrumLevel[]).map((l) => <option key={l} value={l}>{l}</option>)}
        </select>
        <select
          className="bg-fox-alt border border-fox-border rounded px-2 py-1 text-sm"
          value={workflow.policy.network}
          onChange={(e) => onChange({ ...workflow, policy: { ...workflow.policy, network: e.target.value as NetworkMode } })}
          title="Network posture"
        >
          <option value="airgapped">air-gapped</option>
          <option value="lan_only">LAN-only</option>
          <option value="wan_approved">WAN approved</option>
        </select>
        <span className="mx-2 text-fox-faint">|</span>
        {(Object.keys(KIND_META) as NodeKind[])
          .filter((k) => k !== "trigger")
          .map((k) => {
            const Icon = KIND_META[k].icon;
            return (
              <button key={k} onClick={() => addNode(k)}
                className="flex items-center gap-1 text-xs bg-fox-alt hover:bg-fox-high border border-fox-border rounded px-2 py-1">
                <Plus size={12} /> <Icon size={12} style={{ color: KIND_META[k].color }} /> {KIND_META[k].label}
              </button>
            );
          })}
        <span className="flex-1" />
        <button onClick={() => setLibraryOpen(!libraryOpen)}
          className={`text-xs border rounded px-2 py-1 ${libraryOpen ? "bg-fox-accent text-black font-semibold border-fox-accent" : "bg-fox-alt border-fox-border hover:bg-fox-high"}`}>
          Template Library
        </button>
        <button onClick={() => setYamlOpen(!yamlOpen)} className="text-xs bg-fox-alt border border-fox-border rounded px-2 py-1 hover:bg-fox-high">YAML</button>
        <button onClick={undo} disabled={pastRef.current.length < 2} title="Undo (Ctrl+Z)" className="flex items-center gap-1 text-xs bg-fox-alt border border-fox-border rounded px-2 py-1 hover:bg-fox-high disabled:opacity-40"><Undo2 size={12} /></button>
        <button onClick={redo} disabled={futureRef.current.length === 0} title="Redo (Ctrl+Shift+Z)" className="flex items-center gap-1 text-xs bg-fox-alt border border-fox-border rounded px-2 py-1 hover:bg-fox-high disabled:opacity-40"><Redo2 size={12} /></button>
        <button onClick={validate} className="flex items-center gap-1 text-xs bg-fox-alt border border-fox-border rounded px-2 py-1 hover:bg-fox-high"><FileCheck2 size={12} /> Validate</button>
        <button onClick={() => void evaluate()} title="Run the agent-eval framework gate (formal validation + preflight)"
          className="flex items-center gap-1 text-xs bg-fox-alt border border-fox-border rounded px-2 py-1 hover:bg-fox-high"><FlaskConical size={12} /> Evaluate</button>
        {evalChip && (
          <span className="text-[11px] font-mono rounded px-2 py-0.5 border"
            style={{ color: evalChip.ok ? "#8fbf6f" : "#ff5347", borderColor: evalChip.ok ? "#8fbf6f" : "#ff5347" }}
            title={evalChip.text}>
            eval {evalChip.ok ? "✓" : "✗"}
          </span>
        )}
        <button onClick={save} className="flex items-center gap-1 text-xs bg-fox-alt border border-fox-border rounded px-2 py-1 hover:bg-fox-high"><Save size={12} /> Save</button>
        <button onClick={onRun} className="flex items-center gap-1 text-xs bg-fox-accent text-black font-semibold rounded px-3 py-1 hover:bg-fox-amber"><Play size={12} /> Run</button>
      </div>

      {libraryOpen && (
        <div className="border-b border-fox-border bg-fox-surface px-4 py-3">
          <div className="flex items-center gap-2 mb-2">
            <span className="font-semibold text-sm">Template Library</span>
            <span className="text-[11px] text-fox-muted">saved workflows from ~/.config/fox/workflows (validation runs via fox-agentd; signing is operator-side)</span>
            <input value={libraryQuery} onChange={(e) => setLibraryQuery(e.target.value)}
              placeholder="Search name or level…"
              className="ml-auto bg-fox-alt border border-fox-border rounded px-2 py-1 text-xs w-52" />
          </div>
          <div className="flex gap-2 flex-wrap">
            {saved
              .filter((s) => {
                const q = libraryQuery.trim().toLowerCase();
                return !q || s.label.toLowerCase().includes(q) || s.stem.toLowerCase().includes(q) || s.level.toLowerCase().includes(q);
              })
              .map((s) => (
                <button key={s.stem}
                  onClick={() => { void loadSaved(s.stem); setLibraryOpen(false); }}
                  className="text-left bg-fox-alt border border-fox-border hover:border-fox-accent rounded-lg px-3 py-2 min-w-44">
                  <div className="text-sm text-fox-accent font-mono">{s.label}</div>
                  <div className="text-[11px] text-fox-muted font-mono">{s.stem}.yaml{s.level ? ` · ${s.level}` : ""}</div>
                </button>
              ))}
            {saved.length === 0 && <span className="text-xs text-fox-faint">No saved workflows yet — use Save to add one.</span>}
          </div>
        </div>
      )}

      <div className="flex flex-1 min-h-0">
        <div className="flex-1 min-w-0">
          <ReactFlow
            nodes={flowNodes} edges={flowEdges} nodeTypes={nodeTypes}
            onConnect={onConnect} onNodesChange={onNodesChange}
            onNodeClick={(_, n) => setSelected(n.id)}
            fitView colorMode={theme}
          >
            <Background color="#8a7761" />
            <Controls />
            <MiniMap pannable zoomable style={{ background: "transparent" }}
              nodeColor={(n) => KIND_META[(((n.data ?? {}) as { kind?: NodeKind }).kind ?? "agent")].color} />
          </ReactFlow>
        </div>

        {selectedNode && (
          <aside className="w-64 border-l border-fox-border bg-fox-surface p-3 space-y-3 overflow-y-auto">
            <h3 className="font-semibold text-sm">Node: {selectedNode.id}</h3>
            <label className="block text-xs text-fox-muted">Role
              <input className="mt-1 w-full bg-fox-alt border border-fox-border rounded px-2 py-1 text-sm text-fox-text"
                value={selectedNode.role ?? ""} onChange={(e) => patchNode({ role: e.target.value })} />
            </label>
            <label className="block text-xs text-fox-muted">Model ID
              <input className="mt-1 w-full bg-fox-alt border border-fox-border rounded px-2 py-1 text-sm text-fox-text"
                value={selectedNode.model?.model_id ?? ""}
                onChange={(e) => patchNode({ model: { provider: selectedNode.model?.provider ?? "sparkdash", model_id: e.target.value, node_affinity: selectedNode.model?.node_affinity ?? "local-first" } })} />
            </label>
            <label className="flex items-center gap-2 text-xs text-fox-muted">
              <input type="checkbox" checked={!!selectedNode.approval_gate?.enabled}
                onChange={(e) => patchNode({ approval_gate: { enabled: e.target.checked, on_actions: selectedNode.approval_gate?.on_actions ?? ["tool_call"] } })} />
              Approval gate (HITL)
            </label>
            <label className="block text-xs text-fox-muted">Shell command (mock/bwrap runner)
              <input className="mt-1 w-full bg-fox-alt border border-fox-border rounded px-2 py-1 text-sm text-fox-text"
                value={selectedNode.command ?? ""} onChange={(e) => patchNode({ command: e.target.value || undefined })} />
            </label>
            <p className="text-xs text-fox-faint">
              Isolation: level {workflow.policy.spectrum_level} · network {workflow.policy.network} ·
              rw {selectedNode.isolation?.filesystem?.rw?.join(", ") || "—"}
            </p>
          </aside>
        )}
      </div>

      {yamlOpen && (
        <div className="border-t border-fox-border bg-fox-surface">
          <div className="flex items-center gap-2 px-3 py-1">
            <span className="text-xs text-fox-muted">~/.config/fox/workflows/{workflow.metadata.name}.yaml (bidirectional)</span>
            <button onClick={syncYamlFromGraph} className="text-xs bg-fox-alt border border-fox-border rounded px-2 py-0.5 hover:bg-fox-high">Graph → YAML</button>
            <button onClick={applyYaml} className="text-xs bg-fox-alt border border-fox-border rounded px-2 py-0.5 hover:bg-fox-high">YAML → Graph</button>
            {status && <span className="text-xs text-fox-amber">{status}</span>}
          </div>
          <textarea className="w-full h-36 bg-fox-ink text-fox-text text-xs font-mono p-3 outline-none"
            value={yamlText} onChange={(e) => { setYamlText(e.target.value); setYamlDirty(true); }} spellCheck={false} />
        </div>
      )}
    </div>
  );
}
