import { useEffect, useState } from "react";
import { ShieldCheck, AlertTriangle, OctagonX } from "lucide-react";
import { api } from "../api";
import { signHicChallenge } from "../lib/hicSigner";

/** Persistent HIC strip: active runs, autonomy mode, pending signed approvals
 *  with auto-deny countdown, and a signed emergency freeze trigger. */

interface Overview {
  active_runs: { run_id: string; autonomy_tier: string }[];
  pending_approvals: { approval_id: string; run_id: string; expires_at: string; target_action_hash: string }[];
  operators: { key_fingerprint: string; auth_assurance: string }[];
}

export default function HicStatusBar() {
  const [ov, setOv] = useState<Overview | null>(null);
  const [now, setNow] = useState(Date.now());
  const [err, setErr] = useState("");

  useEffect(() => {
    let alive = true;
    const load = () => {
      api.hicOverview()
        .then((r) => { if (alive) setOv(r as unknown as Overview); })
        .catch(() => {});
    };
    load();
    const t = setInterval(load, 4000);
    const c = setInterval(() => setNow(Date.now()), 1000);
    return () => { alive = false; clearInterval(t); clearInterval(c); };
  }, []);

  const pending = ov?.pending_approvals ?? [];
  const secondsLeft = (expires: string) =>
    Math.max(0, Math.round((new Date(expires).getTime() - now) / 1000));

  const freeze = async () => {
    setErr("");
    try {
      // Sign a global emergency action (target "__global__")
      const targetActionHash = "0000000000000000000000000000000000000000000000000000000000000000";
      const att = await signHicChallenge("__global__", targetActionHash, "deny_and_kill");
      await api.hicOverride({
        action: "gravity_kill",
        run_id: "__global__",
        attestation: {
          ...att,
          target_action_hash: targetActionHash,
        },
      });
    } catch (e) {
      setErr(String(e));
    }
  };

  const tier = ov?.active_runs?.[0]?.autonomy_tier ?? "bounded_autonomy";
  return (
    <div className="flex items-center gap-2 flex-wrap border-b border-fox-border bg-fox-alt/40 px-3 py-1 text-[11px]">
      <ShieldCheck size={12} style={{ color: "#ff7a29" }} />
      <span className="font-semibold text-fox-text">HIC</span>
      <span className="text-fox-muted">{ov?.active_runs?.length ?? 0} active</span>
      <span className="rounded-full border border-fox-border px-2 py-0.5 font-mono text-fox-muted">{tier}</span>
      <span className="text-fox-faint">{ov?.operators?.length ?? 0} trusted operators</span>
      {pending.length > 0 && (
        <span className="flex items-center gap-1 rounded-full border px-2 py-0.5 font-mono"
          style={{ color: "#fbbf24", borderColor: "#fbbf24" }}>
          <AlertTriangle size={10} /> {pending.length} signed approval
          {pending.length > 1 ? "s" : ""} · {secondsLeft(pending[0].expires_at)}s
        </span>
      )}
      <span className="flex-1" />
      {err && <span className="text-fox-faint truncate max-w-48" title={err}>{err}</span>}
      <button onClick={() => void freeze()}
        className="flex items-center gap-1 rounded border px-2 py-0.5 font-semibold disabled:opacity-40"
        style={{ color: "#ff5347", borderColor: "#ff5347" }}
        title="Signed emergency freeze (attested gravity kill)">
        <OctagonX size={10} /> Signed Freeze
      </button>
    </div>
  );
}
