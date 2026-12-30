import { useEffect, useId, useRef, useState } from "react";
import { useFocusTrap } from "../focusTrap";
import { Maximize2, Minus, Plus, RotateCcw, X } from "lucide-react";
import type { AgentWorkflow } from "../types";

/** Layered topology layout (BFS from trigger; back-edges = debate/feedback loops). */
export function layoutTopology(wf: AgentWorkflow) {
  const ids = ["trigger", ...wf.nodes.map((n) => n.id)];
  const layer = new Map<string, number>([["trigger", 0]]);
  const queue = ["trigger"];
  while (queue.length) {
    const from = queue.shift()!;
    for (const e of wf.edges.filter((x) => x.from === from)) {
      if (!layer.has(e.to)) { layer.set(e.to, (layer.get(from) ?? 0) + 1); queue.push(e.to); }
    }
  }
  const maxKnown = Math.max(0, ...layer.values());
  ids.forEach((id) => { if (!layer.has(id)) layer.set(id, maxKnown + 1); });
  const byLayer = new Map<number, string[]>();
  ids.forEach((id) => {
    const l = layer.get(id) ?? 0;
    byLayer.set(l, [...(byLayer.get(l) ?? []), id]);
  });
  const NW = 190, GY = 72;
  const pos = new Map<string, { x: number; y: number }>();
  let maxL = 0, maxW = 0;
  byLayer.forEach((group, l) => {
    maxL = Math.max(maxL, l); maxW = Math.max(maxW, group.length);
    group.forEach((id, i) => pos.set(id, { x: 10 + l * 224, y: 10 + i * GY }));
  });
  const back = new Set(
    wf.edges.filter((e) => (layer.get(e.to) ?? 0) <= (layer.get(e.from) ?? 0)).map((e) => `${e.from}->${e.to}`));
  return { pos, back, width: 20 + (maxL + 1) * 224, height: 20 + Math.max(1, maxW) * GY, layer };
}

const trunc = (s: string, n: number) => (s.length > n ? `${s.slice(0, n - 1)}…` : s);
/** "Research Agents — council chair" → "council chair" (fits the box). */
const shortRole = (s: string) => trunc(s.split("—").pop()?.trim() ?? s, 23);

const NW = 190, NH = 56;

/** Workflow topology graph: layered nodes, solid flow edges with staggered
 *  ports, red dashed back-edges routed clear of the boxes. Includes zoom
 *  controls (+/−/reset, scroll-to-pan when zoomed) and — unless
 *  `withOverlay={false}` (already inside a modal) — click-to-expand overlay.
 *  Theme-aware via fox vars; labels stay inside their boxes. */
export default function TopologyGraph({ wf, className = "w-full mt-2", withOverlay = true }: { wf: AgentWorkflow; className?: string; withOverlay?: boolean }) {
  const uid = useId().replace(/[^a-zA-Z0-9]/g, "");
  const [zoom, setZoom] = useState(1);
  const [open, setOpen] = useState(false);
  const panelRef = useRef<HTMLDivElement>(null);
  useFocusTrap(panelRef, open);
  useEffect(() => { setZoom(1); setOpen(false); }, [wf]);
  useEffect(() => {
    if (!open) return;
    const f = (e: KeyboardEvent) => { if (e.key === "Escape") setOpen(false); };
    window.addEventListener("keydown", f);
    return () => window.removeEventListener("keydown", f);
  }, [open]);

  const { pos, back, width, height, layer } = layoutTopology(wf);

  // Stagger forward-edge ports along box edges so lines don't converge to a point.
  const outCount = new Map<string, number>(), inCount = new Map<string, number>();
  for (const e of wf.edges) {
    if (back.has(`${e.from}->${e.to}`)) continue;
    outCount.set(e.from, (outCount.get(e.from) ?? 0) + 1);
    inCount.set(e.to, (inCount.get(e.to) ?? 0) + 1);
  }
  const outIdx = new Map<string, number>(), inIdx = new Map<string, number>();
  const spread = (idx: number, count: number) => (count <= 1 ? NH / 2 : 13 + (idx * (NH - 26)) / (count - 1));

  let backTop = 0, backRight = 0;
  const hasRightArc = wf.edges.some((e) =>
    back.has(`${e.from}->${e.to}`) && (layer.get(e.to) ?? 0) === (layer.get(e.from) ?? 0));
  const W = width + (hasRightArc ? 110 : 24);

  const svg = (
    <svg viewBox={`0 0 ${W} ${height}`} className="w-full" preserveAspectRatio="xMidYMid meet" role="img"
      aria-label={`Topology of ${wf.metadata.name}: ${wf.nodes.length} nodes, ${wf.edges.length} edges`}>
      <defs>
        <marker id={`ta-${uid}`} viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto-start-reverse">
          <path d="M0,0 L10,5 L0,10 z" style={{ fill: "rgb(var(--fox-faint))" }} />
        </marker>
        <marker id={`tr-${uid}`} viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto-start-reverse">
          <path d="M0,0 L10,5 L0,10 z" fill="#ff5347" />
        </marker>
      </defs>
      {wf.edges.map((e, i) => {
        const a = pos.get(e.from), b = pos.get(e.to);
        if (!a || !b) return null;
        if (back.has(`${e.from}->${e.to}`)) {
          if ((layer.get(e.to) ?? 0) === (layer.get(e.from) ?? 0)) {
            const k = backRight++;
            return (
              <path key={i} d={`M ${a.x + NW} ${a.y + NH / 2} Q ${Math.max(a.x, b.x) + NW + 52 + k * 22} ${(a.y + b.y) / 2 + NH / 2} ${b.x + NW} ${b.y + NH / 2}`}
                fill="none" stroke="#ff5347" strokeWidth={1.5} strokeDasharray="5 4" markerEnd={`url(#tr-${uid})`} />
            );
          }
          const k = backTop++;
          return (
            <path key={i} d={`M ${a.x + NW / 2} ${a.y} Q ${(a.x + b.x) / 2 + NW / 2} ${Math.min(a.y, b.y) - 34 - k * 18} ${b.x + NW / 2} ${b.y}`}
              fill="none" stroke="#ff5347" strokeWidth={1.5} strokeDasharray="5 4" markerEnd={`url(#tr-${uid})`} />
          );
        }
        const oi = outIdx.get(e.from) ?? 0; outIdx.set(e.from, oi + 1);
        const ii = inIdx.get(e.to) ?? 0; inIdx.set(e.to, ii + 1);
        return (
          <line key={i} x1={a.x + NW} y1={a.y + spread(oi, outCount.get(e.from) ?? 1)}
            x2={b.x} y2={b.y + spread(ii, inCount.get(e.to) ?? 1)}
            style={{ stroke: "rgb(var(--fox-faint))" }} strokeWidth={1.5} markerEnd={`url(#ta-${uid})`} />
        );
      })}
      {["trigger", ...wf.nodes.map((n) => n.id)].map((id) => {
        const p = pos.get(id)!;
        const n = wf.nodes.find((x) => x.id === id);
        const primary = id === "trigger" ? wf.trigger.type : (n?.role ? shortRole(n.role) : (n?.tool ?? n?.type ?? id));
        const sub = id === "trigger" ? "" : (n?.model?.model_id ?? "");
        const stroke = n?.approval_gate?.enabled ? "#fbbf24" : id === "trigger" ? "#ff7a29" : "rgb(var(--fox-border))";
        return (
          <g key={id}>
            <rect x={p.x} y={p.y} width={NW} height={NH} rx={9}
              style={{ fill: "rgb(var(--fox-alt))", stroke }} strokeWidth={1.5} />
            <text x={p.x + NW / 2} y={p.y + 24} textAnchor="middle" fontSize={12} fontWeight="600"
              style={{ fill: "rgb(var(--fox-text))", paintOrder: "stroke", stroke: "rgb(var(--fox-alt))", strokeWidth: 3 }}>
              {trunc(id, 22)}
            </text>
            <text x={p.x + NW / 2} y={p.y + 42} textAnchor="middle" fontSize={10}
              style={{ fill: "rgb(var(--fox-muted))", paintOrder: "stroke", stroke: "rgb(var(--fox-alt))", strokeWidth: 3 }}>
              {trunc(primary + (sub ? ` · ${sub}` : ""), 34)}
            </text>
          </g>
        );
      })}
    </svg>
  );

  const clamp = (z: number) => Math.min(4, Math.max(0.5, Math.round(z * 100) / 100));
  const controls = (
    <div className="absolute top-1 right-1 z-10 flex gap-1" onClick={(e) => e.stopPropagation()}>
      <button onClick={() => setZoom((z) => clamp(z - 0.25))} title="Zoom out"
        className="bg-fox-alt border border-fox-border rounded px-1.5 py-1 hover:border-fox-accent"><Minus size={12} /></button>
      <span className="bg-fox-alt border border-fox-border rounded px-1.5 py-1 font-mono text-[11px] w-12 text-center">{Math.round(zoom * 100)}%</span>
      <button onClick={() => setZoom((z) => clamp(z + 0.25))} title="Zoom in"
        className="bg-fox-alt border border-fox-border rounded px-1.5 py-1 hover:border-fox-accent"><Plus size={12} /></button>
      <button onClick={() => setZoom(1)} title="Reset zoom"
        className="bg-fox-alt border border-fox-border rounded px-1.5 py-1 hover:border-fox-accent"><RotateCcw size={12} /></button>
      {withOverlay && (
        <button onClick={() => setOpen(true)} title="Expand topology overlay"
          className="bg-fox-alt border border-fox-border rounded px-1.5 py-1 hover:border-fox-accent"><Maximize2 size={12} /></button>
      )}
    </div>
  );

  return (
    <>
      <div className={`relative ${className}`}>
        {controls}
        <div className="overflow-auto" style={{ maxHeight: withOverlay ? "52vh" : undefined, cursor: withOverlay ? "zoom-in" : undefined }}
          onClick={withOverlay ? () => setOpen(true) : undefined}>
          <div style={{ width: `${zoom * 100}%`, minWidth: "100%" }}>{svg}</div>
        </div>
      </div>
      {withOverlay && open && (
        <div className="fixed inset-0 z-50 flex items-center justify-center p-4"
          style={{ background: "rgba(10,6,4,.78)", backdropFilter: "blur(3px)" }}
          onClick={() => setOpen(false)}>
          <div ref={panelRef} tabIndex={-1} className="bg-fox-surface border border-fox-border rounded-2xl max-w-6xl w-full max-h-[92vh] overflow-y-auto p-4 shadow-2xl outline-none"
            onClick={(e) => e.stopPropagation()}>
            <div className="flex items-center gap-2 mb-1">
              <h3 className="font-semibold text-sm font-mono">{wf.metadata.name}</h3>
              <span className="text-[11px] text-fox-faint">topology · zoom with +/−, scroll to pan · Esc closes</span>
              <span className="flex-1" />
              <button onClick={() => setOpen(false)} title="Close (Esc)" className="text-fox-faint hover:text-fox-amber p-1"><X size={16} /></button>
            </div>
            <TopologyGraph wf={wf} withOverlay={false} className="w-full" />
          </div>
        </div>
      )}
    </>
  );
}
