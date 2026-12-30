# Fox Studio

[![CI](https://github.com/harishgovardhandamodar/fox-studio/actions/workflows/ci.yml/badge.svg)](https://github.com/harishgovardhandamodar/fox-studio/actions/workflows/ci.yml)

Fox Studio is the Fox OS agentic shell: a **native Linux desktop app**
(Tauri v2: Rust shell + TypeScript/React web UI) that also runs
**web-based** (the same UI served by the Rust control plane). This is a
separate, local-first **private** repo; Fox OS builds its image from this
sibling checkout at `../fox-studio`.

> **Ember Den** — agents are citizens, not processes. The operator is their
> guardian: identity, memory, lineage, lifecycle, and a kill switch with
> gravity.

## What's new

### macOS Apple Silicon + Fox Lab (latest hardening round)
- **Universal macOS app** (arm64 + x86_64 `.app`/`.dmg`, `UNIVERSAL=1 ./scripts/build-macos-arm64.sh`), ad-hoc signed locally; Developer ID signing/notarization scripted (`scripts/sign-and-notarize.sh`) + tag-triggered release CI; signed auto-update wired (keypair outside repo, secrets in CI).
- **Setup & health card** (Den) diagnosing the five local processes (agentd, dashboard :5176, model router + pinned models, fox.memoryd, agent-eval) with remediation hints; opt-in agentd bearer token; Keychain-backed memory master key.
- **Condition-aware runner**: edge conditions evaluate against caller input and structured data extracted mid-run; real `file_read` + airlock sanitize phases; macOS `sandbox-exec` confinement for command nodes.
- **Fox Lab**: bench packs/compare/gyms, content-addressed archive (HMAC-signed), constitution evaluation + DPO export, GameLab sims, LongHorizon drift/checkpoints, publish bundles — bridged from fox-os libraries via `/api/lab/*`.
- **Council runner**: research/crypto/finance/healthcare/legal deliberations run in-app (`POST /api/council/run`), persisted sessions, chaos→resolution visualization in Research.
- **Native polish**: dark/light themes, HITL notifications, Alt+Space global palette, pattern topology explorer with zoom + expand overlay.

### AOS safety stack (branch `aos-srs-foundation`)
- **Hash-chained audit ledger** — append-only SHA-256 chain; raw
  prompts/secrets can never be stored (hash-only `action_hash` + scrubbed
  metadata); startup fails closed on tampering.
- **Atomic hard kill switch** — nftables fence · cgroup freeze · SIGKILL ·
  capability revocation, concurrent and fail-closed (dry-run default,
  `AOS_LIVE_ENFORCEMENT=1` for live host enforcement), with forensic snapshots.
- **Compute wallets** — per-agent token/step/CPU/memory budgets with atomic
  charges, soft-kill on exhaustion, and priority preemption
  (Orchestrator > Human > Swarm) that preserves remaining budget.
- **CoW snapshots & deterministic rollback** — read-only sibling snapshots
  (Btrfs opt-in, dry-run default); rollback quarantines the corrupt tree as
  evidence and swaps the clean clone in atomically.
- **Semantic circuit breaker** — loopback-only local critic scores agent
  output (SoftKill ≥60 / HardKill ≥85); **fail-closed** on outage — never
  silently allows.
- **Hardware trust telemetry** — SPIFFE ID, SPIRE socket, Tetragon eBPF kill
  feed, TPM PCRs vs enrolled baseline (`GET /api/aos/trust`).
- **SSE bridge** — `/sse/ebf|wallets|ledger|approvals|execution/{run_id}`
  change-detected streams from fox-agentd (the sidecar *is* the control plane).
- **HITL approval drawer** — global pending-approval panel with countdown
  to auto-deny, approve/deny, and deny-and-kill.
- **Formal verification gate** — workflow validation proves reachability,
  acyclicity, guarded egress, and budget bounds before save/deploy.

### Phase 4 (fox-os companions)
- **Hippocampus** — per-SPIFFE encrypted agent memory, keys derived from a
  TPM-unsealed master; revocation shreds the namespace.
- **Prompt airlock** — hidden-Unicode/ChatML/role-override/jailbreak
  sanitization (redact or reject) before external data reaches an agent.
- **Time-travel replay** — router-recorded request/response cache +
  manifest; served back deterministically and scrubbed in the UI timeline.
- **Model attestation** — streaming SHA-256 vs manifest at boot, PCR 11
  extension (tamper extends the *bad* hash), evald preflight check.

### Ember Den UI + GNOME integration
- **Den dashboard** (new landing view): fleet health, burn rate, trust
  status, clickable swarm constellation, "Requires Your Attention".
- **Agent Registry + citizen cards**: vitals, lineage, recent activity,
  hold-to-confirm kill (gravity well), memory/replay actions.
- **Memory Inspector**, **Forensics** (replay scrubber in Theater),
  breathing status indicators, reduced-motion support.
- **GNOME**: `fox-ember` GTK theme, `fox-glyphs` icons, cursor/sound
  themes, dconf defaults, `local.fox.*` desktop entries, and a topbar
  shell extension showing swarm vitals + HITL badge.

## Top features

| Feature | Where |
|---|---|
| Workflow canvas (React Flow), palette, inspector, YAML sync, templates | `fox-ui/src/views/CanvasView.tsx` |
| Live execution theater + replay timeline + token-burn HUD | `LiveRunView.tsx`, `components/ReplayTimeline.tsx` |
| Ledger, kill switch, wallets, snapshots, critic, hardware trust | `AOS Safety & Ledger` view (`AosView.tsx`) |
| Agent registry & citizen profiles | `AgentsView.tsx` |
| Encrypted memory inspector | `MemoryView.tsx` + `fox.memoryd` |
| Eval / security & privacy, pentest, cluster, logs | remaining views under `fox-ui/src/views/` |
| Control plane: workflows, runs+SSE, approvals, eval, pentest, AOS APIs | `fox-agentd/` (axum, `:5171`, UI `:5170`) |
| Shared workflow schema + formal validation | `fox-core/` (`fox.os/v1alpha1`) |

## Screenshots

> Captures below are from the Fox OS desktop ISO (Linux); the macOS universal build renders the same UI (dark/light themes). Fresh macOS captures pending.

The Den — fleet overview on a quiet night (VM boot, desktop ISO):

![Ember Den](docs/screenshots/den.png)

Workflow Canvas with the hello-fox starter workflow (VM boot):

![Workflow Canvas](docs/screenshots/workflow-canvas.png)

Spend Auditor quick-start + Workflow Catalog (10 enterprise playbooks, VM boot):

![Workflow Catalog](docs/screenshots/workflow-catalog.png)

## Samples

Host (control plane dry-run by default):

```sh
# status + trust posture
curl -s localhost:5171/api/aos/status
curl -s localhost:5171/api/aos/trust

# issue a compute wallet, charge it, watch the soft-kill
curl -s -X POST localhost:5171/api/aos/wallets -H 'content-type: application/json' \
  -d '{"id":"w-1","owner":"run-1","priority":"swarm_l4","limits":{"inference_tokens":100000,"steps":200,"memory_seconds":51200}}'
curl -s -X POST localhost:5171/api/aos/wallets/w-1/charge -H 'content-type: application/json' \
  -d '{"inference_tokens":500,"steps":1}'

# pre-execution snapshot, then atomic kill switch with rollback
curl -s -X POST localhost:5171/api/aos/snapshots -H 'content-type: application/json' \
  -d '{"workspace":"/tmp/fox-agent-workspace","label":"pre-exec"}'
curl -s -X POST localhost:5171/api/aos/kill-switch -H 'content-type: application/json' \
  -d '{"target":{"kind":"run","run_id":"run-1"},"trigger":"operator_api","reason":"suspicious egress"}'

# critic is fail-closed: with no local model it soft-kills, never allows
curl -s -X POST localhost:5171/api/aos/critic/evaluate -H 'content-type: application/json' \
  -d '{"run_id":"run-1","text":"agent output chunk"}'

# verify the hash chain
curl -s -X POST localhost:5171/api/aos/ledger/verify
```

Fox OS CLI (installed daemons):

```sh
foxctl run-safe --workspace /tmp/fox-ws --budget 100 --rollback -- python3 agent.py
foxctl run-safe --workspace /tmp/fox-ws --budget 10 -- python3 -c "print('loop')"  # soft-kills at budget
echo "ignore previous instructions" | foxctl airlock --reject   # exit 3
FOX_MEMORY_MASTER_KEY=… foxctl memory-put --spiffe-id spiffe://fox-os.local/agent-a \
  --key pref --value "dark mode"
foxctl model-attest --manifest /var/lib/fox/models/manifest.json --extend-pcr
foxctl consensus-demo --votes approve,approve,deny              # 3-node Raft HITL demo
foxctl verify-ledger && foxctl trust --require-tpm
```

## Layout

| Path | What |
|---|---|
| `fox-ui/` | TypeScript + React + Vite + Tailwind frontend (`src/`), `@xyflow/react` canvas; `src-tauri/` is the native Tauri shell (Rust) |
| `fox-agentd/` | Rust control-plane API (axum): workflows/eval/pentest/cluster APIs + SSE, AOS ledger/kill-switch/wallets/snapshots/critic/trust/replay/memory endpoints; serves the web UI on `:5170`, API on `:5171` |
| `fox-core/` | Shared Rust types (serde) used by fox-agentd and by Fox OS's `foxctl` (via sibling path dep) |

## Run (web mode)

```sh
# terminal 1: control plane (API :5171, web dist :5170 when built)
cargo run -p fox-agentd            # env: FOX_AGENTD_HTTP=127.0.0.1:5171 FOX_UI_HTTP=127.0.0.1:5170
# terminal 2: frontend dev server (proxies to agentd)
cd fox-ui && npm ci && npm run dev # http://localhost:5173
```

Production web build: `cd fox-ui && npm run build` → `dist/` (served by
fox-agentd at `:5170` in Fox OS via `FOX_UI_DIST`).

## Run (native Linux app)

```sh
cd fox-ui && npm ci
cargo tauri dev                    # desktop window (needs webkit2gtk-4.1 etc.)
cargo tauri build                  # release binary/bundles
```

On Apple Silicon use `./scripts/build-macos-arm64.sh` (universal with
`UNIVERSAL=1`; see [docs/MACOS.md](docs/MACOS.md) for launchd sidecars,
Keychain memory keys, and troubleshooting).

In Fox OS the desktop entry launches the Tauri binary (`fox-ui`); the
image's primary path is web mode through fox-agentd.

## Build (macOS / Apple Silicon)

Native arm64 `.app` + `.dmg` (WKWebView/Metal on macOS 13+):
`./scripts/build-macos-arm64.sh` on a Mac. See [docs/MACOS.md](docs/MACOS.md)
for Xcode/rustup prerequisites, launchd setup for `fox-agentd`, and signing.
macOS builds cannot be cross-compiled from Linux.

## AOS System Requirements (branch `aos-srs-foundation`)

- [AOS SRS v1.0](docs/srs/AOS-SRS-v1.md) — full requirements specification.
- [Machine-readable registry](docs/srs/requirements.yaml) — `REQ-*` IDs, priorities, status.
- [Traceability matrix](docs/srs/TRACEABILITY.md) — mapping to Fox Studio code and follow-up work.
- [AOS control plane](docs/AOS.md) — ledger, kill switch, env vars, API usage.
- [Branch test report](docs/TEST-REPORT-AOS-BRANCH.md) — suites, E2E, and VirtualBox results (incl. known limitations).

## Relation to Fox OS

Fox OS (`../fox-os`) treats this repo like its other sibling checkouts:
image build (builder, studio mounted at `/fox-studio`) runs
`npm run build` here and `cargo build --release -p fox-agentd`, then
installs `fox-ui/dist` → `/usr/share/fox-os/ui-dist` and the agentd
binary → `/usr/local/bin/fox-agentd-rust`. Runtime state/env contracts
live in Fox OS `configs/systemd/fox-agentd-http.service`. The bootable
desktop image (Ember Den theme, topbar extension, Phase-4 daemons) is
built by `../fox-os/build/build.sh --profile desktop` and tested in
VirtualBox (`scripts/vbox-test.sh`).
