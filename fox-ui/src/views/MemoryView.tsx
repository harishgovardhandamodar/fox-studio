import { useCallback, useEffect, useState } from "react";
import { Brain, Search, Trash2 } from "lucide-react";
import { api, type MemoryFragment } from "../api";

/**
 * 🧠 Hippocampus Inspector (Ember Den §4.4): browse an agent's encrypted
 * memory. Decryption happens server-side (fox-agentd → fox.memoryd with
 * the host master key / TPM unseal); the browser only ever receives
 * fragments for the exact namespace it asked about.
 */
export default function MemoryView({ initialSpiffeId }: { initialSpiffeId?: string | null }) {
  const [spiffeId, setSpiffeId] = useState(initialSpiffeId ?? "");
  const [query, setQuery] = useState("");
  const [fragments, setFragments] = useState<MemoryFragment[]>([]);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [revokeArmed, setRevokeArmed] = useState(false);

  useEffect(() => {
    if (initialSpiffeId) setSpiffeId(initialSpiffeId);
  }, [initialSpiffeId]);

  const search = useCallback(async () => {
    const id = spiffeId.trim();
    if (!id.startsWith("spiffe://")) {
      setError("Enter a SPIFFE ID (spiffe://…) to inspect that namespace.");
      setFragments([]);
      return;
    }
    setBusy(true);
    setError("");
    try {
      const r = await api.memoryQuery({ spiffe_id: id, query });
      setFragments(r.fragments ?? []);
    } catch (e) {
      setFragments([]);
      const msg = String(e);
      setError(msg.includes("502")
        ? "Memory backend not provisioned on this node — no master key (fox-memory-init / FOX_MEMORY_MASTER_KEY_FILE on the control plane). Agents are fine; only the Hippocampus inspector is offline."
        : `Memory unavailable — ${msg}.`);
    } finally {
      setBusy(false);
    }
  }, [spiffeId, query]);

  const revoke = async () => {
    try {
      await api.memoryRevoke({ spiffe_id: spiffeId.trim(), confirm: true });
      setFragments([]);
      setRevokeArmed(false);
      setError("");
    } catch (e) {
      setError(String(e));
    }
  };

  const when = (ts: number) =>
    new Date(ts * 1000).toLocaleString(undefined, { month: "short", day: "numeric", hour: "2-digit", minute: "2-digit" });

  return (
    <div className="p-4 overflow-y-auto h-full space-y-4">
      <div>
        <h2 className="font-semibold text-lg flex items-center gap-2">
          <Brain size={18} className="text-fox-violet" /> Memory — Hippocampus Inspector
        </h2>
        <p className="text-xs text-fox-muted mt-0.5">
          Encrypted at rest, keyed to the agent's SPIFFE identity + host master key (TPM-unsealed in production).
          Revoking a namespace shreds it irreversibly.
        </p>
      </div>

      <div className="flex gap-2 flex-wrap">
        <input value={spiffeId} onChange={(e) => { setSpiffeId(e.target.value); setRevokeArmed(false); }}
          placeholder="spiffe://fox-os.local/…"
          className="bg-fox-alt border border-fox-border rounded px-3 py-2 text-sm flex-1 min-w-64 font-mono" />
        <input value={query} onChange={(e) => setQuery(e.target.value)}
          placeholder="Search memories…" onKeyDown={(e) => { if (e.key === "Enter") void search(); }}
          className="bg-fox-alt border border-fox-border rounded px-3 py-2 text-sm w-56" />
        <button onClick={() => void search()} disabled={busy}
          className="flex items-center gap-1 bg-fox-accent text-black font-semibold rounded px-4 py-2 text-sm disabled:opacity-50">
          <Search size={14} /> {busy ? "Decrypting…" : "Inspect"}
        </button>
      </div>
      {error && <p className="text-fox-danger text-sm">{error}</p>}

      {fragments.length === 0 && !error ? (
        <div className="text-center py-14 space-y-2">
          <div className="text-4xl">🧠</div>
          <p className="text-fox-muted">This agent hasn't formed any memories yet — memories appear as it learns from its work.</p>
          <p className="text-xs text-fox-faint">Run a memory search above to decrypt a namespace you are entitled to inspect.</p>
        </div>
      ) : (
        <div className="space-y-2">
          {fragments.map((f, i) => (
            <div key={i} className="bg-fox-surface border border-fox-border rounded-xl p-3">
              <div className="flex items-center gap-2 flex-wrap text-xs text-fox-muted">
                <span>📅 {when(f.ts)}</span>
                <span className="font-mono">🔑 key: <span className="text-fox-amber">{f.key}</span></span>
                <span className="ml-auto font-mono text-[10px] text-fox-faint">🔐 encrypted · ns {f.ns}</span>
              </div>
              <p className="text-sm mt-1.5 whitespace-pre-wrap break-words">{f.value}</p>
            </div>
          ))}
        </div>
      )}

      {fragments.length > 0 && (
        <div className="bg-fox-surface border border-fox-border rounded-xl p-3 flex items-center gap-3 flex-wrap text-xs">
          <span className="font-mono text-fox-muted">
            {fragments.length} fragment(s) decrypted · namespace {spiffeId}
          </span>
          <button
            onClick={() => { if (!revokeArmed) setRevokeArmed(true); else void revoke(); }}
            className="ml-auto flex items-center gap-1 rounded px-3 py-1.5 font-bold text-white"
            style={{ background: revokeArmed ? "#ff2d20" : "#8f2018" }}>
            <Trash2 size={13} /> {revokeArmed ? "Confirm shred — irreversible" : "Revoke encryption key"}
          </button>
          {revokeArmed && (
            <button onClick={() => setRevokeArmed(false)}
              className="bg-fox-alt border border-fox-border rounded px-3 py-1.5 hover:bg-fox-high">Cancel</button>
          )}
        </div>
      )}
    </div>
  );
}
