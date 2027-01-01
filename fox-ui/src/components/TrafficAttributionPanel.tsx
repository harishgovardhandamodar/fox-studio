import { useEffect, useState } from "react";
import { ShieldCheck } from "lucide-react";
import { api } from "../api";

/** Fox Gate · Verified Traffic & Agent Attribution (Den card).
 *  Seeds from GET /api/gate/recent, then streams live `gate_decision`
 *  events from /sse/gate (fox-gate edge workers / local proxies POST
 *  classifications to /api/gate/telemetry). */

export type TrafficClass = "HUMAN" | "VERIFIED_AGENT" | "UNVERIFIED_BOT";

export interface GateTelemetryEvent {
  id: string;
  timestamp_ms: number;
  host: string;
  path: string;
  method: string;
  traffic_class: TrafficClass;
  operator_class?: string | null;
  spiffe_id?: string | null;
  receipt_ref?: string | null;
  bot_risk_score: number;
  reason: string;
}

const CLASS_COLORS: Record<TrafficClass, string> = {
  HUMAN: "#4ade80",
  VERIFIED_AGENT: "#fbbf24",
  UNVERIFIED_BOT: "#ff5347",
};

export default function TrafficAttributionPanel() {
  const [events, setEvents] = useState<GateTelemetryEvent[]>([]);

  useEffect(() => {
    let alive = true;
    api.gateRecent()
      .then((r) => { if (alive && r.events) setEvents(r.events as unknown as GateTelemetryEvent[]); })
      .catch(() => {});
    const es = api.gateEventsSource();
    es.addEventListener("gate_decision", (ev: MessageEvent) => {
      try {
        const parsed = JSON.parse(ev.data) as GateTelemetryEvent;
        setEvents((prev) => [parsed, ...prev.filter((e) => e.id !== parsed.id)].slice(0, 150));
      } catch { /* ignore malformed frame */ }
    });
    return () => { alive = false; es.close(); };
  }, []);

  const total = events.length;
  const humanCount = events.filter((e) => e.traffic_class === "HUMAN").length;
  const agentCount = events.filter((e) => e.traffic_class === "VERIFIED_AGENT").length;
  const botCount = events.filter((e) => e.traffic_class === "UNVERIFIED_BOT").length;
  const pct = (n: number) => (total > 0 ? Math.round((n / total) * 100) : 0);

  const cards: { label: string; sub: string; count: number; cls: TrafficClass }[] = [
    { label: "Verified Human", sub: "Counted in clean analytics", count: humanCount, cls: "HUMAN" },
    { label: "Attested Agents", sub: "Valid fox.os/attestation/v1", count: agentCount, cls: "VERIFIED_AGENT" },
    { label: "Unverified Bots", sub: "Filtered out of GA / Plausible", count: botCount, cls: "UNVERIFIED_BOT" },
  ];

  return (
    <div className="bg-fox-surface border border-fox-border rounded-xl p-4 space-y-3">
      <div className="flex items-center gap-2 flex-wrap">
        <ShieldCheck size={15} style={{ color: "#ff7a29" }} />
        <div className="font-semibold text-sm">Fox Gate · Verified Traffic &amp; Agent Attribution</div>
        <span className="flex-1" />
        <span className="text-[11px] font-mono text-fox-muted border border-fox-border rounded-full px-2 py-0.5">
          {total} edge events
        </span>
      </div>
      <p className="text-[11px] text-fox-faint">
        Cryptographic separation of real humans, attested agents, and unverified scrapers — stream via <span className="font-mono">POST /api/gate/telemetry</span>.
      </p>
      <div className="grid grid-cols-1 sm:grid-cols-3 gap-2">
        {cards.map((c) => (
          <div key={c.cls} className="border rounded-lg p-2.5" style={{ borderColor: CLASS_COLORS[c.cls] }}>
            <div className="flex items-center justify-between text-[11px]" style={{ color: CLASS_COLORS[c.cls] }}>
              <span className="font-medium">{c.label}</span>
              <span className="font-mono">{pct(c.count)}%</span>
            </div>
            <div className="font-mono text-xl font-bold" style={{ color: CLASS_COLORS[c.cls] }}>{c.count}</div>
            <div className="text-[10px] text-fox-faint">{c.sub}</div>
          </div>
        ))}
      </div>
      <div className="flex h-2 w-full overflow-hidden rounded-full bg-fox-alt border border-fox-border">
        {total > 0 && (
          <>
            <div style={{ width: `${pct(humanCount)}%`, background: CLASS_COLORS.HUMAN }} />
            <div style={{ width: `${pct(agentCount)}%`, background: CLASS_COLORS.VERIFIED_AGENT }} />
            <div style={{ width: `${pct(botCount)}%`, background: CLASS_COLORS.UNVERIFIED_BOT }} />
          </>
        )}
      </div>
      <div className="space-y-1 max-h-52 overflow-y-auto pr-1 font-mono text-[11px]">
        {events.length === 0 ? (
          <p className="text-fox-faint py-3 text-center">
            Waiting for edge telemetry on <span className="text-fox-muted">/sse/gate</span>… run a Fox Lab gate audit or point fox-gate at this agentd.
          </p>
        ) : (
          events.slice(0, 30).map((ev) => {
            const color = CLASS_COLORS[ev.traffic_class] ?? "#8a7761";
            return (
              <div key={ev.id} className="flex items-center gap-2 border border-fox-border rounded px-2 py-1 bg-fox-alt/40">
                <span className="rounded px-1.5 py-0.5 text-[10px] font-bold border shrink-0" style={{ color, borderColor: color }}>
                  {ev.traffic_class}
                </span>
                <span className="text-fox-text shrink-0">{ev.method}</span>
                <span className="text-fox-muted truncate">{ev.host}<span className="text-fox-faint">{ev.path}</span></span>
                <span className="flex-1" />
                {ev.spiffe_id ? (
                  <span className="shrink-0 rounded border px-1.5 py-0.5" style={{ color: "#fbbf24", borderColor: "#fbbf24" }}
                    title={`${ev.spiffe_id}${ev.receipt_ref ? ` · receipt ${ev.receipt_ref}` : ""}`}>
                    {ev.operator_class === "human-delegated" ? "delegated" : "swarm"} · {ev.spiffe_id.split("/").slice(-1)[0]}
                  </span>
                ) : (
                  <span className="truncate max-w-52 text-fox-faint" title={ev.reason}>{ev.reason}</span>
                )}
              </div>
            );
          })
        )}
      </div>
    </div>
  );
}
