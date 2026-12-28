# AOS Control Plane (branch `aos-srs-foundation`)

Implements the first executable slice of [AOS SRS v1.0](srs/AOS-SRS-v1.md):
REQ-OBS-01, REQ-SAFE-04, REQ-SAFE-05, REQ-SAFE-06 (partial), REQ-PRIV-04 (partial).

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
- **UI**: `AOS Safety & Ledger` view with two-step arming for hard kill,
  step status/report history, ledger table, and chain verification.

## API

| Endpoint | Purpose |
|---|---|
| `GET /api/aos/status` | mode, ledger path/count/tip, forensics dir, revoked targets |
| `POST /api/aos/kill-switch` | execute atomic kill switch (`target`, `trigger`, `reason`, `steps`) |
| `GET /api/aos/kill-switch/reports` | last 100 kill reports |
| `GET /api/aos/ledger` | verified ledger entries + tip hash |
| `POST /api/aos/ledger/verify` | re-verify on-disk chain from genesis |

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
| `FOX_AGENTD_HTTP` | `127.0.0.1:5171` | control-plane bind address |

## Known limits (see TRACEABILITY.md)

Live host enforcement requires a privileged Linux host; kernel-level eBPF
monitoring (REQ-SAFE-02), microVM isolation (REQ-ISO-04), signed extensions
(REQ-SWARM-03), capability-token attenuation (REQ-SWARM-02), and the PII
redaction proxy (REQ-PRIV-02) are not yet implemented.
