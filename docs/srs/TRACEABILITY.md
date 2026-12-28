# AOS SRS v1.0 — Traceability Matrix

Maps each `REQ-*` ID to the Fox Studio checkout (`fox-core`, `fox-agentd`, `fox-ui`) and to external Fox OS runtime components where enforcement lives.

## Codebase anchors

| Anchor | Where |
|---|---|
| `SpectrumLevel` (L0..L5), `Policy`, `IsolationPolicy`, `EvalGate`, `AgentWorkflow::validate` | `fox-core/src/lib.rs` |
| REST/SSE control plane, approvals, runs, preflight, eval catalog, security status | `fox-agentd/src/main.rs` (`app()` router, ~L2409) |
| Workflow canvas, live run view, swarm/eval/cluster/logs views | `fox-ui/src/views/`, `fox-ui/src/App.tsx`, `fox-ui/src/api.ts` |
| Tauri native shell + web-mode dist | `fox-ui/src-tauri/`, `fox-ui/dist/` |

## Requirement mapping

| Requirement | Baseline anchor | Status | Follow-up |
|---|---|---|---|
| REQ-ISO-01 | `fox_core::SpectrumLevel`, `Policy` | Partial | Dynamic level resolver driven by trust score + criticality; tests. |
| REQ-ISO-02 | Fox OS Python `fox-agentd` sandbox launcher (external) | Partial | Strict `bwrap` profile + negative FS/network tests. |
| REQ-ISO-03 | Fox OS nftables UID/cgroup fencing (external) | Partial | Default-DROP rules + RFC1918/Tailscale allowlist conformance tests. |
| REQ-ISO-04 | fox-os `daemons/fox/microvmd.py` (`foxctl microvm-plan`), `configs/vfio/` | Partial | Live Firecracker/QEMU boot conformance tests; cgroup v2 + seccomp + AppArmor on the VM path. |
| REQ-ISO-05 | `IsolationPolicy` | Gap | Hash-address profiles, include profile hash in `RunRecord`. |
| REQ-SWARM-01 | `NodeKind::McpTool`, UDS control plane | Partial | Formal A2A/MCP UDS envelope + peercred/mTLS auth. |
| REQ-SWARM-02 | — | Gap | Capability token issue/attenuate/expire/revoke model. |
| REQ-SWARM-03 | — | Gap | Signed module format + local keyring verification. |
| REQ-SWARM-04 | `/api/runs/stream`, `/api/cluster` | Partial | Swarm topology + resource rollup SSE fields. |
| REQ-SWARM-05 | — | Gap | `max_agents`, `max_depth`, `max_fanout`, budget checks. |
| REQ-SAFE-01 | `/api/eval/preflight`, `EvalGate` | Partial | Make pre-flight compulsory before run promotion. |
| REQ-SAFE-02 | fox-os `configs/tetragon/fox-agent-tp.yaml`, `daemons/fox/fleet.py::tetragon_events`, `GET /api/aos/trust`, AosView Hardware Trust tab | Partial | Validate policy live on a Tetragon host; anomaly policy engine. |
| REQ-SAFE-03 | `/api/approvals`, `ApprovalGate` | Partial | Policy-driven HITL triggers for all high-criticality classes. |
| REQ-SAFE-04 | `fox_core::execute_kill_switch`, `fox-agentd/src/aos.rs`, `POST /api/aos/kill-switch`, `AosView` | Partial | Live driver opt-in (`AOS_LIVE_ENFORCEMENT=1`); nested cgroup/UID namespace mapping and formal SLA timers. |
| REQ-SAFE-05 | `ForensicSnapshot`, `FOX_FORENSICS_DIR`, `LedgerEventType::KillSwitch`/`Forensics` | Partial | Tamper-evident snapshot sealing (external WORM store) + richer host state capture. |
| REQ-SAFE-06 | `total_duration_ms`, per-step `duration_ms`, nft rule dedupe | Partial | Bounded SLA timers + idempotent kill-switch retry tests. |
| REQ-PRIV-01 | `NetworkMode`, `Policy` | Partial | Kernel default-deny WAN + per-workflow approval. |
| REQ-PRIV-02 | Pentest traffic proxy (`/api/pentest/traffic`) | Gap | `fox-proxy` DLP/PII redaction for approved WAN egress. |
| REQ-PRIV-03 | `FilesystemScope` | Gap | Scrubbed env + read-only tmpfs secret injection. |
| REQ-PRIV-04 | `fox_core::ledger::{sha256_hex, safe_metadata, looks_sensitive_value}`, `Ledger` | Partial | Hash-only payload policy + automated secret-scan across all logs. |
| REQ-OBS-01 | `fox_core::ledger::Ledger`, `fox-agentd/src/aos.rs`, `/api/aos/ledger`, `/api/aos/ledger/verify`, `AosView` | Partial | Retention/rotation, WORM replica, CLI verifier. |
| REQ-OBS-02 | — | Gap | Taint Heatmap view driven by ledger/anomaly signals. |
| REQ-OBS-03 | `/api/health`, `/api/metrics`, `/api/logs`, `/api/runs/stream` | Partial | Versioned event schemas + compatibility tests. |
| REQ-OBS-04 | `RunRecord` | Partial | Add manifest/policy/model hashes to persisted run record. |

## Advanced enhancements (v1.1 roadmap)

| Requirement | Anchor | Status | Follow-up |
|---|---|---|---|
| REQ-COG-01 | `fox_core::critic`, `fox-agentd/src/advanced.rs::CriticClient`, `POST /api/aos/critic/evaluate`, `AosView` Critic tab | Partial | Tune small local model + adversarial eval corpus; stream batch evaluation off UDS/MCP bus. |
| REQ-COG-02 | fox-os `daemons/fox/verifyd.py` + evald `formal_verification` check; `fox_core::AgentWorkflow::validate` formal gate; `POST /api/workflows/validate` | Partial | Richer temporal/budget proofs (Z3 when available); gate workflow promotion on the check. |
| REQ-ECON-01 | `fox_core::wallet::ComputeWallet`, `/api/aos/wallets/*`, `AosView` Wallets tab | Partial | Bind wallet to `systemd-run` transient cgroup v2 scope with real CPU/mem/Tasks accounting. |
| REQ-ECON-02 | `ComputeWallet::preempt`, `/api/aos/wallets/{id}/preempt` | Partial | cgroup v2 CPU weight throttling / BPF sched-ext preemption. |
| REQ-TRUST-01/02 | fox-os `fleet.tpm_status`, `scripts/tpm-enroll.sh`, `foxctl trust --require-tpm`, `configs/spire/` (tpm NodeAttestor), `GET /api/aos/trust` | Partial | AK quote signature verification + measured `fox-agentd` hash; validate with swtpm/QEMU. |
| REQ-STATE-01/02 | `fox_core::snapshot`, `advanced::{BtrfsSnapshotDriver, create_snapshot, rollback_snapshot}`, `KillSwitchRequest.snapshot_id`, `AosView` Snapshots tab | Partial | Validate on a Btrfs host; ZFS backend; integrate rollback into all kill triggers. |
| REQ-STATE-03 | `fox_core::ledger` | Gap | Record UDS/MCP message stream hashes + offline replay sandbox. |
| REQ-FED-01/02 | fox-os `fleet.MeshNode`/`delegate` (`foxctl delegate|mesh-serve|make-dev-certs`), `ledger.verify_correlated_ledgers`, `configs/spire/{server,agent}` + systemd units; `consensus.py` Raft core (`foxctl consensus-demo`) | Partial | Run live SPIRE server/agent; wire consensus decisions into HITL; true BFT (3f+1 signed votes). |

## Suggested implementation order

1. **REQ-OBS-01 / REQ-SAFE-05 / REQ-SAFE-04**: hash-chained ledger + atomic kill switch (highest safety leverage; also produces evidence for every other requirement).
2. **REQ-SWARM-02 / REQ-SWARM-03 / REQ-SWARM-05**: scoped capability tokens, signed extensions, swarm bounds.
3. **REQ-ISO-05 / REQ-ISO-01**: profile hashing + dynamic isolation-level assignment.
4. **REQ-SAFE-01 / REQ-SAFE-03 enforcement**: compulsory preflight + policy-driven HITL expansion.
5. **REQ-ISO-04 / REQ-SAFE-02 / REQ-PRIV-02**: microVM backend, eBPF probes, redaction proxy (kernel-level work).
6. **REQ-OBS-02 / REQ-SWARM-04**: UI taint heatmap + swarm telemetry stream.
