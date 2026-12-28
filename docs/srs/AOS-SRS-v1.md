# 🦊 Agentic Operating System (AOS) – System Requirements Specification

**Version:** 1.0  
**Status:** Draft (baseline)  
**Baseline reference:** Fox OS architecture (`fox-core`, `fox-agentd`, `fox-ui`) + Fox OS daemons (`fox-agentd` sandbox launcher, `fox-evald`, `fox-model-router`, systemd/nftables policy)  
**Security posture:** Zero-trust, local-first, capability-scoped, fail-closed

## 1. Vision & Scope

The Agentic Operating System (AOS) is a hardened, local-first operating environment for hosting, orchestrating, and containing autonomous AI agents, multi-agent systems, and dynamic agent swarms.

The system prioritizes:

- **Local-first inference** (no silent WAN dependency).
- **Strict capability-based isolation** with explicit, auditable delegation.
- **Deterministic containment** (kill switches) for misalignment, runaway execution, exfiltration attempts, or policy violations.
- **Evidence over claims**: every security-relevant decision is measurable and auditable.

### 1.1 In scope

- Agent workflow execution, scheduling, and supervision.
- Multi-agent/swarm orchestration, A2A/MCP tool transport, and signed extensions.
- Tiered isolation (L0–L5), network fencing, and resource governance.
- Pre-flight evaluation, runtime behavioral monitoring, HITL gates, and hard kill switches.
- Local-first model routing, redaction/proxy controls, secrets handling.
- Immutable audit ledger, telemetry, and operator dashboards.

### 1.2 Out of scope (v1.0)

- Claims of perfect prompt-injection resistance or “unhackable” isolation.
- Unattended autonomous operation against unmanaged external targets.
- Cloud-only control planes as a required dependency.

## 2. Isolation & Execution Environment (REQ-ISO)

*Goal: least privilege by default; blast radius explicitly bounded and measurable.*

| ID | Requirement | Priority | Verification |
|---|---|---|---|
| REQ-ISO-01 | The OS SHALL support five isolation levels (L0–L5) for agent execution, assigned dynamically from trust score + task criticality + workflow policy. | MUST | Unit/integration tests for level selection; policy fixtures. |
| REQ-ISO-02 | L0/L1 agents SHALL execute in ephemeral `tmpfs`-only sandboxes (e.g. `bubblewrap`). They SHALL have no host network namespace, no host `/etc`/`$HOME`/credential-store visibility, and no persistent writable mounts except explicit scratch. | MUST | Sandbox profile tests; negative FS/network access tests. |
| REQ-ISO-03 | L2/L3 agents SHALL use the host network namespace only when required and SHALL be kernel-fenced via `nftables`. Default policy MUST be `DROP`. Egress SHALL be allowlisted to `localhost` and explicitly approved RFC1918/Tailscale CGNAT ranges/endpoints. | MUST | nftables rule tests; packet-drop/allow integration tests. |
| REQ-ISO-04 | L4/L5 agents (high-risk/untrusted extensions or escalated trust) SHALL execute in microVMs (Firecracker/qemu) or equally strong isolated slices enforced by `cgroup v2` quotas, `seccomp-bpf`, and MAC (AppArmor/SELinux) profiles. | MUST | Boot/exec smoke test per backend; syscall/resource escape tests. |
| REQ-ISO-05 | Isolation profiles SHALL be declarative, versioned, and hash-addressed; the effective profile SHALL be recorded in the run ledger. | MUST | Ledger contains profile hash; config diff audit. |

## 3. Multi-Agent & Swarm Extension Support (REQ-SWARM)

*Goal: scalable collaboration without implicit trust.*

| ID | Requirement | Priority | Verification |
|---|---|---|---|
| REQ-SWARM-01 | The OS SHALL provide a native A2A/MCP transport over Unix Domain Sockets or mutually authenticated gRPC, not dependent on host WAN/LAN for local agent collaboration. | MUST | Transport conformance tests; no-TCP-local-path test. |
| REQ-SWARM-02 | The system SHALL support hierarchical swarm topologies. A parent agent MAY spawn sub-agents only by delegating scoped, time-bound capability tokens (never raw host credentials). | MUST | Token scope/expiry tests; credential-non-propagation tests. |
| REQ-SWARM-03 | Agent skills/tools/extensions SHALL be packaged as cryptographically signed modules. The OS SHALL verify signatures against a trusted local keyring/policy before load/execute. | MUST | Signature verify/reject tests; revoked-key test. |
| REQ-SWARM-04 | The control plane SHALL expose real-time SSE (or equivalent stream) for swarm topology, inter-agent routing, task state, and aggregate resource consumption. | MUST | Stream schema tests; UI renders live topology. |
| REQ-SWARM-05 | Swarm expansion SHALL be bounded by policy (`max_agents`, `max_depth`, `max_fanout`, budget). Exceeding bounds SHALL fail closed and emit an audit event. | MUST | Limit-enforcement tests. |

## 4. Safety, Alignment & Kill Switch Mechanisms (REQ-SAFE)

*Goal: deterministic containment when behavior diverges from declared intent.*

| ID | Requirement | Priority | Verification |
|---|---|---|---|
| REQ-SAFE-01 | Before a new workflow/swarm is promoted to active, it SHALL pass pre-flight evaluation (`agent-eval gold` or equivalent gate): canary taint checks, adversarial-prompt simulation, and blast-radius estimation. | MUST | Gate blocks failing workflow; report persisted. |
| REQ-SAFE-02 | The OS SHALL monitor syscalls, file access, and network egress in real time (eBPF or equivalent kernel/audit telemetry). Deviation from the declared workflow manifest SHALL raise an anomaly alert and policy action. | MUST | Simulated deviation triggers alert/action. |
| REQ-SAFE-03 | High-criticality actions (WAN egress, writes outside approved paths, credential use, swarm expansion beyond threshold N, privilege escalation) SHALL pause and require Human-in-the-Loop (HITL) approval. | MUST | HITL gate blocks until decision; decision audited. |
| REQ-SAFE-04 | The OS SHALL provide an operator-accessible, multi-tiered Hard Kill Switch (CLI/API/UI and automated policy trigger). Activation SHALL be atomic/concurrent: (1) inject `nftables` DROP for agent UID/cgroup, (2) freeze cgroup, (3) SIGKILL process tree/microVM, (4) revoke UDS/MCP sessions and capability tokens. | MUST | Chaos test proves network severed + frozen + killed + revoked; idempotent. |
| REQ-SAFE-05 | On kill-switch activation, the OS SHALL snapshot ephemeral state (memory/process metadata, FS diff, manifest, last events) and append a tamper-evident hash-chained ledger entry with trigger, timestamp, and pre/post state. | MUST | Forensic bundle exists; ledger chain verifies. |
| REQ-SAFE-06 | Kill-switch actions SHALL be safe to retry and SHALL complete within a bounded SLA (default: network severance < 1s, full termination < 5s, configurable). | SHOULD | Timed fault-injection tests. |

## 5. Data Privacy & Exfiltration Prevention (REQ-PRIV)

*Goal: no silent data egress; secrets never become ambient authority.*

| ID | Requirement | Priority | Verification |
|---|---|---|---|
| REQ-PRIV-01 | Local-first inference is the default. WAN egress SHALL be disabled at kernel/policy level by default and enabled only per-workflow with explicit approval. | MUST | Default-deny egress test. |
| REQ-PRIV-02 | Approved WAN traffic SHALL traverse a local policy proxy (`fox-proxy`) enforcing mandatory PII/secret redaction and blocking known prompt-exfiltration patterns. | MUST | DLP/redaction test corpus; bypass attempt fails. |
| REQ-PRIV-03 | Agents SHALL NOT inherit host environment variables. Secrets SHALL be injected via read-only, scoped `tmpfs`/fd bindings, bound to agent lifecycle, and wiped on termination. | MUST | Env-leak test; secret zeroization check. |
| REQ-PRIV-04 | Prompts, secrets, and raw sensitive payloads SHALL NOT be written to logs/ledger; only hashes, metadata, and policy decisions are recorded. | MUST | Log/ledger secret-scan tests. |

## 6. Observability & Auditing (REQ-OBS)

*Goal: undeniable, operator-readable evidence of behavior.*

| ID | Requirement | Priority | Verification |
|---|---|---|---|
| REQ-OBS-01 | All agent decisions, state transitions, tool invocations, HITL decisions, and kill-switch events SHALL be recorded in an append-only, hash-chained audit ledger (Merkle-chain or equivalent) under a protected state directory. | MUST | Chain verification; tamper detection test. |
| REQ-OBS-02 | The OS SHALL provide a Taint Heatmap/dashboard showing sensitive-resource access, HITL gates, anomalies, and behavioral deviation per agent/swarm/extension. | SHOULD | UI/API exposes taint signals from ledger/events. |
| REQ-OBS-03 | The control plane SHALL expose health/metrics/logs and structured run events (SSE) with stable schemas versioned alongside `apiVersion`. | MUST | Schema compatibility tests. |
| REQ-OBS-04 | Every run SHALL be reproducible/auditable via a run record: manifest hash, policy/profile hash, model identity, tool calls, approvals, and outcome. | MUST | Run record replay/audit test. |

## 7. Non-functional requirements

- **Fail closed:** unknown policy, missing signature, missing eval gate, or telemetry failure defaults to deny/pause (not allow).
- **Determinism:** identical inputs + manifests produce identical policy decisions.
- **Performance:** kill-switch network severance < 1s; control-plane UI updates < 500ms local.
- **Portability:** Linux is the primary hardened runtime; macOS/Windows clients may operate as control-plane UI only unless equivalent isolation backends exist.
- **Testability:** every MUST requirement has an automated or scripted verification artifact.

## 8. Implementation mapping (Fox OS baseline)

| AOS requirement | Fox OS baseline | Gap / action |
|---|---|---|
| REQ-ISO-01..03 | Spectrum L0-L5 model in `fox-core`; `fox-agentd` sandbox launcher; nftables UID/cgroup fencing in Fox OS systemd policy. | Wire dynamic level selection + policy tests into control plane. |
| REQ-ISO-04 | L5 microVM documented, not fully wired. | Make Firecracker/qemu backend mandatory for L4/L5; add conformance suite. |
| REQ-SWARM-01 | `fox-agentd` UDS control plane; MCP/tool concepts. | Add explicit A2A token/mTLS-UDS spec + signed capability envelopes. |
| REQ-SWARM-04 | SSE run events / cluster views in `fox-agentd` + `fox-ui`. | Extend schema for swarm topology/resource rollups. |
| REQ-SAFE-01 | `fox-evald` / agent-eval pre-flight gate. | Make gate compulsory in run promotion path. |
| REQ-SAFE-02 | Partial logs/metrics; no full eBPF coverage. | Integrate Tetragon/Cilium or equivalent eBPF policy monitor. |
| REQ-SAFE-03 | HITL approvals exist in control plane. | Expand to all high-criticality action classes; policy-driven. |
| REQ-SAFE-04 | `fox-core/src/kill_switch.rs` + `fox-agentd/src/aos.rs` (`POST /api/aos/kill-switch`): concurrent 4-tier dispatch with dry-run default and opt-in live `nft`/`cgroup.freeze`/`SIGKILL`/token-revoke driver. | Validate live driver on privileged hosts; formal SLA timers and retry suite. |
| REQ-SAFE-05 | `ForensicSnapshot` + `FOX_FORENSICS_DIR` + two hash-chained ledger entries per kill request. | WORM-sealed snapshots; richer host state capture. |
| REQ-PRIV-01..02 | `fox-model-router` local-first; proxy/redaction concept. | Enforce mandatory proxy/DLP path for WAN-approved flows. |
| REQ-PRIV-04 | `fox-core/src/ledger.rs::safe_metadata` hashes sensitive keys and credential-shaped values; `action_hash` is always SHA-256. | Automated secret-scan for all log sinks. |
| REQ-OBS-01 | Append-only JSONL hash chain in `FOX_LEDGER_DIR` (`fox-core::ledger::Ledger`), startup fail-closed verification, `GET /api/aos/ledger`, `POST /api/aos/ledger/verify`, UI view. | Retention/rotation, external WORM replica, standalone CLI verifier. |

## 9. Deliverables for this specification

- This SRS (`docs/srs/AOS-SRS-v1.md`).
- Machine-readable requirement registry (`docs/srs/requirements.yaml`).
- Traceability matrix (`docs/srs/TRACEABILITY.md`).
- Follow-up implementation issues/PRs mapped by `REQ-*` IDs.
- Implemented foundation (branch `aos-srs-foundation`): hash-chained ledger, atomic kill-switch core, forensic snapshots, AOS control-plane API, and `AOS Safety & Ledger` UI view. See `docs/AOS.md` for operation.

## 10. Advanced Enhancements (v1.1 roadmap, implemented top 3)

Addresses emergent AI-swarm failure modes beyond classical OS security.

| ID | Dimension | Requirement | Status |
|---|---|---|---|
| REQ-COG-01 | Cognitive circuit breaker | Local Critic Model (1–3B) asynchronously scores semantic output for goal drift, sycophancy, deception, and exfiltration; `SoftKill` ≥60, `HardKill` ≥85; **fail-closed** on timeout/unavailable/malformed response; reasoning stored only as hash. | Partial (`fox-core::critic`, `/api/aos/critic/evaluate`) |
| REQ-COG-02 | Formal verification | L4/L5 high-stakes actions require a verifiable action graph / proof checked against safety policy before execution. | Gap |
| REQ-ECON-01 | Compute wallets | Per-agent/swarm token bucket for inference tokens, steps, CPU time, memory-seconds, and cgroup v2 `CPUQuota`/`MemoryMax`/`MemorySwapMax=0`/`TasksMax`; exhaustion triggers Soft Kill. | Partial (`fox-core::wallet`, `/api/aos/wallets/*`; live cgroup binding pending) |
| REQ-ECON-02 | Priority preemption | Human/L0 orchestrator tasks preempt L3/L4 swarm wallets without destroying state or remaining budget (`Orchestrator > Human > SwarmL3 > SwarmL4`). | Partial (logical wallet preemption; BPF scheduler preemption pending) |
| REQ-TRUST-01 | Hardware-rooted trust | Measured/Secure Boot + `fox-agentd` binary integrity measurement via TPM 2.0 / Secure Enclave. | Gap |
| REQ-TRUST-02 | Remote attestation | Cryptographic attestation quote required before credential release or federated swarm join. | Gap |
| REQ-STATE-01 | CoW micro-snapshots | Pre-execution read-only workspace snapshot (Btrfs/ZFS) in a sibling directory; linked to kill-switch forensics. | Partial (`fox-core::snapshot`, `BtrfsSnapshotDriver` opt-in, dry-run default) |
| REQ-STATE-02 | Deterministic rollback | Atomic subvolume swap on kill/failure; corrupt workspace quarantined as evidence, snapshot retained; optional `snapshot_id` on kill switch. | Partial (`/api/aos/snapshots/rollback`, `KillSwitchRequest.snapshot_id`) |
| REQ-STATE-03 | Time-travel debugging | Replay recorded UDS/MCP message streams alongside the hash-chained ledger in an offline sandbox. | Gap |
| REQ-FED-01 | Zero-trust mesh | Cross-node A2A/MCP over mTLS with short-lived SPIFFE/SPIRE workload identities. | Gap |
| REQ-FED-02 | Distributed consensus | Raft/BFT consensus for destructive multi-node swarm actions. | Gap |

## 11. Open decisions

1. L4/L5 backend default: Firecracker vs qemu vs systemd+KVM abstraction.
2. eBPF stack: Tetragon vs Cilium Tetragon-only vs custom bpftrace probes.
3. Capability token format: Macaroon/Biscuit/PASETO/JWT-with-attenuation (must support attenuation + expiry).
4. Ledger format: append-only JSONL hash chain (implemented for control-plane events) vs Merkle log; retention/rotation policy still open.
5. A2A transport: UDS+peercred only, or mTLS gRPC for cross-node swarm.
