import { useCallback, useEffect, useRef, useState } from "react";
import { Terminal, Download, Pause, Play, Bot } from "lucide-react";
import { api, type LogEntry, type ObservedAgent } from "../api";

const LEVELS = ["ALL", "ERROR", "WARN", "INFO", "DEBUG", "TRACE"] as const;
const LEVEL_COLORS: Record<string, string> = {
  ERROR: "#ff5347",
  WARN: "#ffb43a",
  INFO: "#8fbf6f",
  DEBUG: "#8a7761",
  TRACE: "#8a7761",
};

function ago(ts: string): string {
  const t = Date.parse(ts);
  if (Number.isNaN(t)) return "?";
  const s = Math.max(0, Math.floor((Date.now() - t) / 1000));
  if (s < 60) return `${s}s ago`;
  if (s < 3600) return `${Math.floor(s / 60)}m ago`;
  return `${Math.floor(s / 3600)}h ago`;
}

export default function LogsView() {
  const [logs, setLogs] = useState<LogEntry[]>([]);
  const [total, setTotal] = useState(0);
  const [level, setLevel] = useState<string>("ALL");
  const [q, setQ] = useState("");
  const [live, setLive] = useState(true);
  const [error, setError] = useState("");
  const [agents, setAgents] = useState<ObservedAgent[]>([]);
  const scrollRef = useRef<HTMLDivElement>(null);

  const loadLogs = useCallback(async () => {
    try {
      const r = await api.logs({ limit: 500, level: level === "ALL" ? undefined : level, q: q || undefined });
      setLogs(r.logs);
      setTotal(r.total);
      setError("");
    } catch (e) {
      setError(`fox-agentd logs unreachable (:5171): ${String(e)}`);
    }
  }, [level, q]);

  const loadAgents = useCallback(async () => {
    try {
      setAgents((await api.agents()).agents ?? []);
    } catch { /* optional panel */ }
  }, []);

  useEffect(() => {
    void loadLogs();
    void loadAgents();
    const t1 = setInterval(() => { if (live) void loadLogs(); }, 3000);
    const t2 = setInterval(() => void loadAgents(), 10000);
    return () => { clearInterval(t1); clearInterval(t2); };
  }, [loadLogs, loadAgents, live]);

  useEffect(() => {
    const el = scrollRef.current;
    if (el && live) el.scrollTop = el.scrollHeight;
  }, [logs, live]);

  const exportLog = () => {
    const text = logs.map((l) => `${l.ts} ${l.level} ${l.message}`).join("\n");
    const url = URL.createObjectURL(new Blob([text], { type: "text/plain" }));
    const a = document.createElement("a");
    a.href = url;
    a.download = `fox-agentd-${level.toLowerCase()}.log`;
    a.click();
    URL.revokeObjectURL(url);
  };

  return (
    <div className="flex h-full flex-col">
      <div className="px-4 py-2 border-b border-fox-border bg-fox-surface flex items-center gap-3 flex-wrap">
        <Terminal size={16} className="text-fox-accent" />
        <span className="font-semibold text-sm">Agent Logs &amp; Observed Agents</span>
        <span className="text-xs text-fox-muted font-mono">{total} matching · fox-agentd ring buffer (1000)</span>
        <span className="flex-1" />
        <button onClick={() => setLive((v) => !v)}
          className="flex items-center gap-1 text-xs bg-fox-alt border border-fox-border rounded px-2 py-1 hover:bg-fox-high">
          {live ? <Pause size={12} /> : <Play size={12} />} {live ? "pause" : "resume"}
        </button>
        <button onClick={exportLog}
          className="flex items-center gap-1 text-xs bg-fox-alt border border-fox-border rounded px-2 py-1 hover:bg-fox-high">
          <Download size={12} /> export .log
        </button>
      </div>

      <div className="px-4 py-2 border-b border-fox-border flex items-center gap-2 flex-wrap">
        {LEVELS.map((l) => (
          <button key={l} onClick={() => setLevel(l)}
            className={`text-xs rounded-full px-2.5 py-1 border ${
              level === l ? "bg-fox-accent text-black font-semibold border-fox-accent" : "bg-fox-alt border-fox-border hover:bg-fox-high"}`}>
            {l}
          </button>
        ))}
        <input value={q} onChange={(e) => setQ(e.target.value)} placeholder="filter message…"
          className="ml-2 bg-fox-alt border border-fox-border rounded px-2 py-1 text-sm text-fox-text w-56" />
        {error && <span className="text-fox-danger text-xs">{error}</span>}
      </div>

      <div className="px-4 py-2 border-b border-fox-border bg-fox-ink/40">
        <div className="flex items-center gap-2 text-xs font-semibold text-fox-muted mb-1">
          <Bot size={13} className="text-fox-accent" /> OBSERVED AGENTS ({agents.length})
          <span className="font-normal text-fox-faint">from run events via /api/agents · refreshed 10s</span>
        </div>
        {agents.length === 0 ? (
          <p className="text-xs text-fox-faint">No agents observed yet — start a workflow run and nodes appear here.</p>
        ) : (
          <div className="flex gap-2 flex-wrap">
            {agents.slice(0, 24).map((a) => (
              <span key={a.node_id} title={`${a.last_message} · kinds: ${a.kinds.join(", ")}`}
                className="text-xs bg-fox-alt border border-fox-border rounded-full px-2.5 py-1">
                <span className="font-semibold">{a.node_id}</span>{" "}
                <span style={{ color: LEVEL_COLORS[a.last_plane.toUpperCase()] ?? "#ffb43a" }}>{a.last_plane}</span>{" "}
                <span className="text-fox-muted">{a.last_kind}</span>{" "}
                <span className="text-fox-faint">· {a.events} ev · {a.runs} runs · {ago(a.last_ts)}</span>
              </span>
            ))}
          </div>
        )}
      </div>

      <div ref={scrollRef} className="flex-1 overflow-y-auto p-4 space-y-0.5 font-mono text-xs">
        {logs.length === 0 && <p className="text-fox-faint">No log lines match — emit some activity (health polls, runs) or clear the filter.</p>}
        {logs.map((l, i) => (
          <div key={i} className="flex gap-2">
            <span className="text-fox-faint shrink-0">{l.ts.slice(11, 19)}</span>
            <span className="shrink-0 w-14 font-semibold" style={{ color: LEVEL_COLORS[l.level] ?? "#8a7761" }}>{l.level}</span>
            <span className="text-fox-text break-all">{l.message}</span>
          </div>
        ))}
      </div>
    </div>
  );
}
