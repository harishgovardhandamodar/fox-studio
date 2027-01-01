import { useEffect, useRef, useState } from "react";
import { Sparkles, X } from "lucide-react";
import type { AgentWorkflow } from "../types";
import { api, localPalette } from "../api";

interface Props {
  open: boolean;
  onClose: () => void;
  onApply: (wf: AgentWorkflow) => void;
  onNavigate?: (view: string) => void;
  onRunCurrent?: () => void;
}

export default function CommandPalette({ open, onClose, onApply, onNavigate, onRunCurrent }: Props) {
  const [text, setText] = useState("");
  const [busy, setBusy] = useState(false);
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (open) {
      setText("");
      setTimeout(() => inputRef.current?.focus(), 30);
    }
  }, [open]);

  if (!open) return null;

  const query = text.startsWith(">") ? text.slice(1).trim().toLowerCase() : "";
  const showActions = text.trim() === "" || text.startsWith(">");
  const actions = [
    { label: "Run current workflow", hint: "SSE live view opens", show: true, run: () => onRunCurrent?.() },
    { label: "Go to Workflow Canvas", hint: "", show: true, run: () => onNavigate?.("canvas") },
    { label: "Go to Live Swarm", hint: "topology + approvals", show: true, run: () => onNavigate?.("live") },
    { label: "Go to Swarm Lab", hint: "simulations & samples", show: true, run: () => onNavigate?.("swarm") },
    { label: "Go to Pentest", hint: "ARTEX-style tasks & findings", show: true, run: () => onNavigate?.("pentest") },
    { label: "Go to Security & Privacy", hint: "preflight gate", show: true, run: () => onNavigate?.("eval") },
    { label: "Go to AOS Safety & Ledger", hint: "hard kill switch + hash chain", show: true, run: () => onNavigate?.("aos") },
    { label: "Go to Cluster Map", hint: "SparkDash nodes", show: true, run: () => onNavigate?.("cluster") },
    { label: "Go to Usage & Swarms", hint: "subagent circuits, token burn, model speed", show: true, run: () => onNavigate?.("usage") },
    { label: "Go to Logs & Agents", hint: "agentd tail + observed agents", show: true, run: () => onNavigate?.("logs") },
    { label: "Copy diagnostics bundle", hint: "health+metrics+agents+logs JSON", show: true, run: async () => {
      try {
        const [health, metrics, agents, logs] = await Promise.all([
          api.health().catch((e) => ({ error: String(e) })),
          api.metrics().catch((e) => ({ error: String(e) })),
          api.agents().catch((e) => ({ error: String(e) })),
          api.logs({ limit: 50 }).catch((e) => ({ error: String(e) })),
        ]);
        await navigator.clipboard.writeText(JSON.stringify({ at: new Date().toISOString(), health, metrics, agents, logs }, null, 2));
      } catch { /* clipboard unavailable */ }
    } },
  ].filter((a) => a.show && a.label.toLowerCase().includes(query));

  const submit = async () => {
    if (!text.trim() || text.startsWith(">")) return;
    setBusy(true);
    try {
      const r = await api.palette(text);
      onApply(r.workflow);
    } catch {
      onApply(localPalette(text)); // offline fallback (same keyword planner)
    } finally {
      setBusy(false);
      onClose();
    }
  };

  return (
    <div className="fixed inset-0 bg-black/70 flex items-start justify-center pt-24 z-50" onClick={onClose}>
      <div className="w-[640px] max-w-[92vw] bg-fox-surface border border-fox-accent rounded-xl shadow-2xl"
        onClick={(e) => e.stopPropagation()}>
        <div className="flex items-center gap-2 px-4 py-3 border-b border-fox-border">
          <Sparkles size={18} className="text-fox-accent" />
          <input
            ref={inputRef}
            className="flex-1 bg-transparent outline-none text-fox-text placeholder:text-fox-faint"
            placeholder='Describe a workflow… e.g. "Watch ~/Downloads for PDF invoices, extract totals with local Qwen, save a CSV — no network access"'
            value={text}
            onChange={(e) => setText(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") {
                if (text.startsWith(">") && actions[0]) { actions[0].run(); onClose(); }
                else void submit();
              }
              if (e.key === "Escape") onClose();
            }}
          />
          <button onClick={onClose} className="text-fox-muted hover:text-fox-text"><X size={16} /></button>
        </div>
        {showActions && actions.length > 0 && (
          <div className="px-2 pb-2 space-y-1">
            {actions.map((a) => (
              <button key={a.label}
                onClick={() => { a.run(); onClose(); }}
                className="w-full flex items-center gap-2 text-left text-sm rounded px-3 py-1.5 hover:bg-fox-alt text-fox-text">
                <span className="text-fox-amber font-mono">&gt;</span> {a.label}
                {a.hint && <span className="text-xs text-fox-faint ml-auto">{a.hint}</span>}
              </button>
            ))}
          </div>
        )}
        <div className="px-4 py-3 flex items-center gap-3 border-t border-fox-border">
          <button onClick={() => void submit()} disabled={busy || text.startsWith(">")}
            className="bg-fox-accent text-black font-semibold rounded px-3 py-1.5 text-sm hover:bg-fox-amber disabled:opacity-50">
            {busy ? "Planning…" : "Generate workflow"}
          </button>
          <span className="text-xs text-fox-faint">
            Local planner via fox-agentd (:5171) → sandboxed YAML graph, ready to inspect. Esc to close.
          </span>
        </div>
      </div>
    </div>
  );
}
