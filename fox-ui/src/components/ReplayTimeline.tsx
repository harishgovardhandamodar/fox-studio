import { useEffect, useRef, useState } from "react";
import { Play, Pause, SkipBack, SkipForward, Rewind, FastForward, History } from "lucide-react";
import type { ReplaySession } from "../api";

/**
 * Time-travel replay scrubber (REQ-STATE-03): walks a recorded execution
 * step-by-step with play/pause/speed controls. Steps come from the
 * backend replay manifest when the model router recorded one
 * (`GET /api/aos/replay/{session_id}`); LiveRunView synthesizes a session
 * from run events otherwise, so every run is scrub-able.
 */
export default function ReplayTimeline({
  session,
  onStepSelect,
}: {
  session: ReplaySession;
  onStepSelect?: (nodeId: string) => void;
}) {
  const steps = session.steps;
  const [current, setCurrent] = useState(0);
  const [playing, setPlaying] = useState(false);
  const [speed, setSpeed] = useState(1);
  const timer = useRef<number | null>(null);

  useEffect(() => {
    setCurrent(0);
    setPlaying(false);
  }, [session.session_id]);

  useEffect(() => {
    if (!playing) return;
    timer.current = window.setInterval(() => {
      setCurrent((prev) => {
        if (prev >= steps.length - 1) {
          setPlaying(false);
          return prev;
        }
        return prev + 1;
      });
    }, 1000 / speed);
    return () => { if (timer.current) window.clearInterval(timer.current); };
  }, [playing, speed, steps.length]);

  const step = steps[Math.min(current, steps.length - 1)];
  useEffect(() => {
    if (step && onStepSelect) onStepSelect(step.node_id);
  }, [step, onStepSelect]);

  if (steps.length === 0) {
    return (
      <div className="bg-fox-surface border border-fox-border rounded-lg p-4 text-sm text-fox-faint">
        <History size={15} className="inline mr-2 text-fox-amber" />
        No recorded steps for this run yet.
      </div>
    );
  }

  const jump = (i: number) => {
    setPlaying(false);
    setCurrent(Math.max(0, Math.min(steps.length - 1, i)));
  };

  return (
    <div className="bg-fox-surface border border-fox-border rounded-lg p-4 space-y-3">
      <div className="flex items-center gap-3 flex-wrap">
        <span className="font-semibold text-sm flex items-center gap-2">
          <History size={15} className="text-fox-amber" /> Time-Travel Replay
        </span>
        <span className="text-xs text-fox-muted font-mono">
          {session.workflow_name} · {session.total_steps} steps · {session.total_tokens} tokens · {session.total_duration_ms}ms
        </span>
        {session.kill_reason && (
          <span className="px-2 py-0.5 rounded text-xs font-bold border"
            style={{ color: "#ff5347", borderColor: "#ff5347", background: "rgba(255,83,71,.12)" }}>
            KILLED: {session.kill_reason}
          </span>
        )}
      </div>

      <div className="flex items-center gap-2">
        <button onClick={() => jump(0)} title="Jump to start"
          className="bg-fox-alt border border-fox-border rounded px-2 py-1 hover:bg-fox-high"><Rewind size={13} /></button>
        <button onClick={() => jump(current - 1)} title="Previous step"
          className="bg-fox-alt border border-fox-border rounded px-2 py-1 hover:bg-fox-high"><SkipBack size={13} /></button>
        <button onClick={() => { if (current >= steps.length - 1) setCurrent(0); setPlaying(!playing); }}
          className={`flex items-center gap-1 rounded px-3 py-1 text-sm font-bold ${playing ? "bg-fox-alt border border-fox-border" : "bg-fox-accent text-black"}`}>
          {playing ? <Pause size={13} /> : <Play size={13} />} {playing ? "Pause" : "Play"}
        </button>
        <button onClick={() => jump(current + 1)} title="Next step"
          className="bg-fox-alt border border-fox-border rounded px-2 py-1 hover:bg-fox-high"><SkipForward size={13} /></button>
        <button onClick={() => jump(steps.length - 1)} title="Jump to end"
          className="bg-fox-alt border border-fox-border rounded px-2 py-1 hover:bg-fox-high"><FastForward size={13} /></button>
        <input type="range" min={0} max={steps.length - 1} step={1} value={current}
          onChange={(e) => jump(Number(e.target.value))}
          className="flex-1 accent-[#ff7a29]" />
        <select value={speed} onChange={(e) => setSpeed(Number(e.target.value))}
          className="bg-fox-alt border border-fox-border rounded px-2 py-1 text-sm">
          {[0.5, 1, 2, 5].map((s) => <option key={s} value={s}>{s}x</option>)}
        </select>
        <span className="text-xs font-mono text-fox-muted">step {current + 1} / {steps.length}</span>
      </div>

      <div className="flex gap-1 overflow-x-auto pb-1">
        {steps.map((s, i) => (
          <button key={s.step_id} onClick={() => jump(i)} title={`Step ${s.step_id}: ${s.action}`}
            className="flex-1 min-w-6 h-8 rounded border text-[9px] font-mono"
            style={{
              borderColor: i === current ? "#ff7a29" : "#3a2d24",
              background: i === current ? "rgba(255,122,41,.25)"
                : /kill|deny|fail/i.test(s.action) ? "rgba(255,83,71,.25)" : "rgb(var(--fox-alt))",
              color: "#ffb43a",
            }}>
            {s.step_id + 1}
          </button>
        ))}
      </div>

      {step && (
        <div className="bg-fox-ink border border-fox-border rounded p-3 space-y-2 text-sm">
          <div className="flex gap-4 flex-wrap">
            <span><span className="text-fox-muted text-xs uppercase"> node </span>
              <strong className="font-mono text-fox-amber">{step.node_id}</strong> ({step.node_type})</span>
            <span><span className="text-fox-muted text-xs uppercase"> action </span>
              <code className="font-mono">{step.action}</code></span>
            <span><span className="text-fox-muted text-xs uppercase"> duration </span>
              <span className="font-mono text-fox-amber">{step.duration_ms}ms</span></span>
            <span><span className="text-fox-muted text-xs uppercase"> tokens </span>
              <span className="font-mono">{step.token_cost}</span></span>
          </div>
          {step.llm_response_preview && (
            <pre className="text-xs font-mono text-fox-text bg-fox-surface border border-fox-border rounded p-2 whitespace-pre-wrap break-all max-h-32 overflow-y-auto">
              {step.llm_response_preview}
            </pre>
          )}
          <div className="text-[11px] text-fox-faint font-mono">
            request hash: {step.llm_request_hash ? `${step.llm_request_hash.slice(0, 16)}…` : "— (event-synthesized)"}
            {" · "}replay serves cached responses from the model router when recorded
          </div>
        </div>
      )}
    </div>
  );
}
