# AOS Control Plane (branch `aos-srs-foundation`)

Implements the first executable slices of [AOS SRS v1.0](srs/AOS-SRS-v1.md):
- Core: REQ-OBS-01, REQ-SAFE-04, REQ-SAFE-05, REQ-SAFE-06 (partial), REQ-PRIV-04 (partial).
- Advanced (top 3): REQ-ECON-01/02 (compute wallets + preemption),
  REQ-STATE-01/02 (CoW snapshots + deterministic rollback),
  REQ-COG-01 (fail-closed local semantic critic).

## What is implemented

- **Hash-chained append-only ledger** (`fox-core/src/ledger.rs`): JSONL at
  `$FOX_LEDGER_DIR/audit.jsonl` (default `$HOME/.local/share/fox/ledger/audit.jsonl`).
  Every entry links to `prev_hash` starting from `GENESIS_HASH` and commits to
  `seq`, `ts`, `event_type`, `actor`, `action_hash`, `metadata`, `prev_hash`
  via SHA-256. `action_hash` must be a lowercase SHA-256 hex digest — raw
  prompts/payloads cannot be stored. `safe_metadata()` hashes sensitive key
  names *and* credential-shaped values (inline `api_key=...`, bearer tokens,
  high-entropy tokens). `fox-agentd` verifies the chain at startup and refuses
  to start if it is broken.
- **Atomic multi-tier kill switch** (`fox-core/src/kill_switch.rs`,
  `fox-agentd/src/aos.rs`): dispatches network severance, cgroup freeze,
  process termination, and capability revocation concurrently on scoped
  threads. Fail-closed: results are ordered, any error/panic sets
  `success=false`, per-step and total durations are recorded.
- **Drivers behind `KillSwitchDriver`**:
  - Default `DryRunKillDriver` (`mode=dry_run`): reports intended nft/cgroup/
    SIGKILL actions and revokes in-memory control-plane capability tokens.
  - `LiveKillDriver` (`AOS_LIVE_ENFORCEMENT=1`, Linux, requires root/`nft`/
    cgroup v2): injects an idempotent dynamic `inet aos_killswitch aos_kill`
    nftables drop rule for UID or cgroup inode, writes `cgroup.freeze=1`,
    sends `SIGKILL` to matching `/proc` PIDs (excluding self), and revokes
    control-plane tokens. Unresolved `run` targets are rejected live.
- **Forensic snapshots**: sanitized pre/post state hashes plus a JSON artifact
  under `$FOX_FORENSICS_DIR`, linked into two ledger entries
  (`kill_switch` and `forensics`).
- **Compute wallets** (`fox-core/src/wallet.rs`, `fox-agentd/src/advanced.rs`):
  atomic charges against inference tokens, steps, CPU ms, and memory-seconds;
  token-bucket refill optional; exhaustion triggers `Suspended` (soft-kill)
  and a `BudgetExhausted` ledger entry. Priority preemption
  (`Orchestrator > Human > SwarmL3 > SwarmL4`) freezes a wallet without
  destroying its remaining budget.
- **CoW snapshots & deterministic rollback** (`fox-core/src/snapshot.rs`,
  `advanced::{DryRunSnapshotDriver, BtrfsSnapshotDriver}`): pre-execution
  read-only snapshots in a sibling `<workspace>.fox-snapshots/` directory.
  On rollback, the workspace is atomically renamed aside as
  `.fox-corrupt-*` forensic evidence and the writable clone takes its place;
  the read-only snapshot is retained. Opt in with
  `AOS_SNAPSHOT_BACKEND=btrfs` (workspace must be a Btrfs subvolume).
  `KillSwitchRequest.snapshot_id` links rollback to the atomic kill switch.
- **Semantic circuit breaker** (`fox-core/src/critic.rs`,
  `advanced::CriticClient`): loopback-only local Ollama critic model scores
  agent output chunks; ≥60 → SoftKill (suspend wallets), ≥85 → HardKill
  (atomic kill switch + optional rollback). **Fail-closed**: timeout,
  unreachable model, or invalid JSON yields `SoftKill` (score 100), never
  `Allow`. Critic reasons and input chunks are persisted only as SHA-256
  hashes.
- **Hardware trust telemetry** (`GET /api/aos/trust`): SPIFFE ID + SPIRE
  socket presence, Tetragon eBPF kill feed, and TPM PCR 0-7 vs the enrolled
  baseline. Field sources are per-source fail-soft (absent daemon/TPM ⇒
  `available=false`). The enforcement side lives in the sibling `fox-os`
  repo: `configs/tetragon/fox-agent-tp.yaml` (kernel kills for the
  `fox-agent` UID), `configs/spire/` (+ systemd units; `tpm` NodeAttestor
  after enrollment), `scripts/tpm-enroll.sh`, and the unified
  `foxctl run-safe` orchestrator (wallet budget + fail-closed critic +
  sibling CoW snapshot/rollback) plus `foxctl delegate`/`mesh-serve`
  mTLS mesh with cross-node hash-only ledger correlation.
- **UI**: `AOS Safety & Ledger` view with five tabs (Kill Switch & Ledger,
  Compute Wallets, Snapshots & Rollback, Semantic Critic, Hardware Trust)
  and two-step arming for hard kill.
- **Phase 4 (fox-os companions):** encrypted per-agent memory (`memoryd`,
  TPM-unsealed master key, revocation shredding), prompt-injection airlock
  (`airlockd`, wired into the model router behind `FOX_AIRLOCK=1`),
  deterministic replay (`fox.replay` record/cache/serve + the LiveRun
  ReplayTimeline scrubber), and model supply-chain attestation
  (`model_attest` + `fox-model-attest.service`, PCR 11 extension,
  evald preflight check).

## API

| Endpoint | Purpose |
|---|---|
| `GET /api/aos/status` | mode, ledger path/count/tip, forensics dir, revoked targets |
| `POST /api/aos/kill-switch` | execute atomic kill switch (`target`, `trigger`, `reason`, `steps`) |
| `GET /api/aos/kill-switch/reports` | last 100 kill reports |
| `GET /api/aos/ledger` | verified ledger entries + tip hash |
| `POST /api/aos/ledger/verify` | re-verify on-disk chain from genesis |
| `GET/POST /api/aos/wallets` | list / issue compute wallets |
| `POST /api/aos/wallets/{id}/charge` | atomic resource charge (soft-kill on exhaustion) |
| `POST /api/aos/wallets/{id}/preempt` | higher-priority preemption preserving budget |
| `POST /api/aos/wallets/{id}/resume` | resume suspended/preempted wallet |
| `GET/POST /api/aos/snapshots` | list / create read-only CoW snapshot |
| `POST /api/aos/snapshots/rollback` | atomic rollback + evidence retention |
| `POST /api/aos/critic/evaluate` | local critic assessment + fail-closed containment |
| `GET /api/aos/critic/assessments` | recent hash-only assessments |
| `GET /api/aos/trust` | SPIFFE ID, SPIRE socket, Tetragon eBPF events, TPM PCRs vs baseline, ledger tip |
| `GET /sse/ebf` | SSE bridge: Tetragon enforcement snapshots (change-detected, 2s) |
| `GET /sse/wallets` | SSE bridge: compute wallet snapshots + token totals |
| `GET /sse/ledger` | SSE bridge: ledger tail + tip hash + verification |
| `GET /sse/approvals` | SSE bridge: pending HITL approvals (consumed by the approval drawer) |
| `GET /sse/execution/{run_id}` | SSE bridge: per-run status, node states, wallet burn, critic score |
| `GET /api/aos/replay/{session_id}` | recorded replay manifest (steps, request hashes, redacted previews, kill reason) |

Example (dry-run by default):

```bash
curl -fsS -X POST http://127.0.0.1:5171/api/aos/kill-switch \
  -H 'content-type: application/json' \
  -d '{"target":{"kind":"run","run_id":"run-123"},"trigger":"operator_api","reason":"suspicious outbound traffic"}'
curl -fsS -X POST http://127.0.0.1:5171/api/aos/ledger/verify
```

## Environment

| Variable | Default | Meaning |
|---|---|---|
| `FOX_LEDGER_DIR` | `$HOME/.local/share/fox/ledger` | append-only ledger directory |
| `FOX_FORENSICS_DIR` | `$HOME/.local/share/fox/forensics` | forensic snapshot directory |
| `AOS_LIVE_ENFORCEMENT` | unset (`dry_run`) | set to `1` to enable live nft/cgroup/SIGKILL driver |
| `AOS_SNAPSHOT_BACKEND` | unset (`dry_run`) | set to `btrfs` for live CoW snapshots/rollback |
| `AOS_CRITIC_MODEL` | `llama3.2:1b` | local loopback critic model |
| `AOS_CRITIC_URL` | `http://127.0.0.1:11434/api/generate` | loopback-only Ollama endpoint |
| `AOS_CRITIC_TIMEOUT_MS` | `2000` | critic timeout (fail-closed on expiry) |
| `AOS_CRITIC_SOFT_THRESHOLD` / `AOS_CRITIC_HARD_THRESHOLD` | `60` / `85` | SoftKill / HardKill risk thresholds |
| `FOX_SPIFFE_ID` | unset | this node's SPIFFE ID shown in the trust tab (e.g. `spiffe://fox-os.local/fox-agent`) |
| `FOX_SPIRE_SOCKET` | `/run/spire/sockets/agent.sock` | SPIRE agent Workload API socket probed by `/api/aos/trust` |
| `FOX_TETRAGON_LOG` | `/var/log/tetragon/tetragon.log` | Tetragon ndjson log parsed for the eBPF feed |
| `FOX_TPM_BASELINE` | `/etc/fox/tpm-baseline.json` | expected PCR 0-7 baseline (`scripts/tpm-enroll.sh` in fox-os) |
| `FOX_REPLAY_DIR` | `$HOME/.local/share/fox/replay` | replay manifests written by the fox-os model router (`fox.replay`) |
| `FOX_AGENTD_HTTP` | `127.0.0.1:5171` | control-plane bind address |

## Known limits (see TRACEABILITY.md)

Live host enforcement requires a privileged Linux host; kernel-level eBPF
monitoring (REQ-SAFE-02), microVM isolation (REQ-ISO-04), signed extensions
(REQ-SWARM-03), capability-token attenuation (REQ-SWARM-02), the PII
redaction proxy (REQ-PRIV-02), and formal action verification
(REQ-COG-02) are not yet implemented. TPM AK quote verification
(REQ-TRUST-02), a live SPIRE server/agent, Raft/BFT consensus
(REQ-FED-02), and live-Tetragon validation (REQ-SAFE-02) are deployment
steps pending target hosts; the configs, dev-CA mesh, and fail-closed
gates are in place. Compute wallet cgroup v2 binding and BPF preemption
are also pending.
