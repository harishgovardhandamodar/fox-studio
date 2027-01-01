# Fox Studio

[![CI](https://github.com/harishgovardhandamodar/fox-studio/actions/workflows/ci.yml/badge.svg)](https://github.com/harishgovardhandamodar/fox-studio/actions/workflows/ci.yml)

Fox Studio is the Fox OS agentic shell: a **native desktop app for
macOS (universal arm64 + x86_64) and Linux** (Tauri v2: Rust shell +
TypeScript/React web UI) that also runs **web-based** (the same UI served
by the Rust control plane). It is a separate, local-first repo; Fox OS
builds its image from this sibling checkout at `../fox-studio`.

> **Ember Den** — agents are citizens, not processes. The operator is their
> guardian: identity, memory, lineage, lifecycle, and a kill switch with
> gravity.

## What's new

### Verifiable Human-in-Control (HIC) & Verified Traffic (latest)
- **Control Plane (HIC) cockpit**: cryptographically verifiable human oversight — Touch ID / macOS Keychain Ed25519 signing on desktop, WebAuthn UV in web mode (WebCrypto `software_ed25519` fallback) — over a canonical `fox.os/hic/v1` hash-only payload (`target_action_hash`). Persistent HIC status bar across every view with active-run count, autonomy tier, signed-approval countdown, and a **Signed Freeze** trigger.
- **Signed approvals, dynamic autonomy & overrides**: `GET /api/hic/overview`, `POST /api/hic/operators/enroll`, `POST /api/hic/approvals/{id}/decide` (approve / deny / deny-and-kill), `POST /api/hic/runs/{id}/autonomy` (`Supervised ↔ Bounded Autonomy ↔ Guardrailed`), `POST /api/hic/override` (`pause_all`, `gravity_kill`, `trip_circuit_breaker`). Fail-closed: 300s replay window, exact action-hash binding, untrusted-key rejection, hardware-assurance requirement. Every decision is appended to the SHA-256 ledger and embedded in `fox.os/receipt/v1`.
- **`foxctl enroll-operator` / `foxctl wrap`**: enroll a trusted operator key (`--hardware-backed` seals the PKCS8 PEM in macOS Keychain `os.fox.hic.operator` and removes the plaintext key), and wrap third-party CLI agents (`opencode`, `claude`, `codex`, or `--policy custom.yaml`) with egress mediation, CoW snapshots, wallets, live Theater telemetry, and signed receipt download.
- **Zero-trust egress proxy**: agents never hold raw API keys — outbound HTTP/HTTPS flows through a loopback MITM proxy in `fox-agentd` that swaps ephemeral `fox-eph-*` tokens for real Keychain/env secrets (zeroized after use), enforces `fox.os/v1alpha1` egress rules + Prompt Airlock payload scanning, caches `robots.txt`/`llms.txt` etiquette, and ledger-logs every decision.
- **`fox.os/attestation/v1`**: governed outbound requests carry a host-bound, 60s Ed25519 `X-Fox-Agent-Attestation` header; `fox-gate` (Rust + WASM Cloudflare Worker) classifies inbound traffic as `HUMAN`, `VERIFIED_AGENT`, or `UNVERIFIED_BOT`, streaming attribution to the Den's **Verified Traffic & Agent Attribution** panel and the Fox Lab bot-resilience audit.
- **Signed Proof-of-Governance receipts**: `GET /api/runs/{id}/receipt` + `POST /api/aos/receipts/verify` seal hardware posture, policy digest, disk-verified ledger slice, cognitive metrics, and HIC human attestations into a tamper-evident bundle downloadable in Theater/AOS.
- **Zero-trust + HIC test suites**: `tests/test_egress_and_receipt.py` (13 checks) and `tests/e2e_hic_control.py` (11 checks); main E2E suite expanded to 99 checks (P10–P12); `fox-core` 50 unit tests + Rust HIC integration tests.

### macOS Apple Silicon + Fox Lab (latest hardening round)
- **Universal macOS app** (arm64 + x86_64 `.app`/`.dmg`, `UNIVERSAL=1 ./scripts/build-macos-arm64.sh`), ad-hoc signed locally; Developer ID signing/notarization scripted (`scripts/sign-and-notarize.sh`) + tag-triggered release CI; signed auto-update wired (keypair outside repo, secrets in CI).
- **Setup & health card** (Den) diagnosing the five local processes (agentd, dashboard :5176, model router + pinned models, fox.memoryd, agent-eval) with remediation hints; opt-in agentd bearer token; Keychain-backed memory master key.
- **Condition-aware runner**: edge conditions evaluate against caller input and structured data extracted mid-run; real `file_read` + airlock sanitize phases; macOS `sandbox-exec` confinement for command nodes.
- **Fox Lab**: bench packs/compare/gyms, content-addressed archive (HMAC-signed), constitution evaluation + DPO export, GameLab sims, LongHorizon drift/checkpoints, publish bundles — bridged from fox-os libraries via `/api/lab/*`.
- **Circuit breakers (rogue-agent suppression)**: per-agent/per-workflow/global breakers fed by critic verdicts, constitution violations, wallet exhaustion, HITL denials, and loop detection \u2014 open breakers reject new runs (503) until a cooldown half-open trial succeeds or an operator resets them (`GET /api/aos/circuit-breakers`); visualized live in the Canvas \u26a1 Circuits signal-flow view and the AOS tab.
- **Council runner**: research/crypto/finance/healthcare/legal deliberations run in-app (`POST /api/council/run`), persisted sessions, chaos→resolution visualization in Research.
- **Native polish**: dark/light themes, HITL notifications, Alt+Space global palette, pattern topology explorer with zoom + expand overlay.
- **Enforced quality gates**: per-workflow eval preflight applies the workflow's `eval_gate` policy (silent-compromise + privacy-risk thresholds) — a gold run at 28.1% pass with 209 silent compromises correctly *fails* a blocking policy instead of passing on exit code.
- **Runner fidelity**: `policy.constitution` tripwires evaluate every node output in-run (violation aborts the run); command nodes are confined by `sandbox-exec` on macOS (network denied, writes limited to declared rw paths); wallets/critic/snapshots/approvals/logs persist across restarts.
- **Fox Lab patterns**: all 107 agent-eval patterns browsable in-app (structured detail, rendered mermaid diagrams, latest-gold outcome line) via the dashboard proxy.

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
| Control Plane (HIC): signed approvals, autonomy tiers, receipt/attestation auditor + global HIC strip | `ManagerView.tsx`, `components/HicStatusBar.tsx`, `lib/hicSigner.ts`, `/api/hic/*` |
| Zero-trust egress proxy, `fox.os/attestation/v1`, `fox-gate` WASM verifier + Den traffic attribution | `fox-agentd/src/proxy/`, `fox-gate/`, `components/TrafficAttributionPanel.tsx` |
| `foxctl wrap` (third-party CLI agents) + `foxctl enroll-operator` (Touch ID / Keychain) | `scripts/foxctl`, `policies/*.foxpolicy.yaml` |
| Workflow canvas (React Flow + minimap + undo/redo), circuits toggle, palette, inspector, YAML sync, templates | `fox-ui/src/views/CanvasView.tsx` |
| Live execution theater + Thinking plane panel + replay timeline + token-burn HUD | `LiveRunView.tsx`, `components/ReplayTimeline.tsx` |
| Setup & health card (live dependency diagnosis) | Den view + `GET /api/setup/status` |
| Research councils (5 persisted deliberation sessions, chaos→resolution viz) + pattern topology explorer | `ResearchView.tsx`, `src/councilData.json`, `components/TopologyGraph.tsx` |
| Fox Lab: bench packs/compare/gyms, archive, constitution, GameLab, LongHorizon, publish, 107-pattern browser | `LabView.tsx` + `/api/lab/*` |
| Swarm Lab: eval samples with per-pattern Introduce overlay, embedded agent-eval dashboard | `SwarmView.tsx` |
| Ledger, kill switch, wallets, snapshots, critic, hardware trust | `AOS Safety & Ledger` view (`AosView.tsx`) |
| Agent registry & citizen profiles | `AgentsView.tsx` |
| Encrypted memory inspector | `MemoryView.tsx` + `fox.memoryd` |
| Eval / security & privacy, pentest, cluster, logs | remaining views under `fox-ui/src/views/` |
| Control plane: workflows, runs+SSE, approvals, eval, pentest, AOS APIs | `fox-agentd/` (axum, `:5171`, UI `:5170`) |
| Shared workflow schema + formal validation | `fox-core/` (`fox.os/v1alpha1`) |

## Screenshots

> Captured from the macOS universal build's web UI (headless Chrome, 1440×900) against the local control plane — live data, not mocks.

The Den — setup health (all green), experiment dashboard, fleet/trust/constellation:

![Ember Den](docs/screenshots/den.png)

Workflow Canvas — the Corporate Spend Auditor starter workflow:

![Workflow Canvas](docs/screenshots/workflow-canvas.png)

Workflow Catalog — full Den page (Spend Auditor quick-start + playbooks):

![Workflow Catalog](docs/screenshots/workflow-catalog.png)

Research Council — chair + seats deliberation flow with chaos→resolution cards:

![Council Deliberation](docs/screenshots/council.png)

Swarm Lab — agent-eval sample library (20 vendored patterns, Introduce overlays):

![Swarm Lab](docs/screenshots/swarm.png)

Circuit view \u2014 Simulink-style signal flow with the workflow breaker OPEN after three constitution-violating runs (red dashed signal wires from critic/constitution/wallet/HITL/loop sources):

![Circuit Breakers \u2014 Canvas Circuits View](docs/screenshots/circuits-canvas.png)

AOS \u2192 Circuit Breakers tab \u2014 live breaker states with operator reset:

![Circuit Breakers \u2014 AOS Tab](docs/screenshots/breakers-aos.png)

60-second demo — a deterministic rogue agent wrapped in `foxctl`: dummy-only env, an ALLOWED LLM call with in-flight secret swap, DENIED_POLICY + DENIED_AIRLOCK exfiltration attempts, operator kill + workspace rollback, signed receipt verified in the Theater ([storyboard](docs/DEMO-60S.md)):

![Rogue agent caught in 60 seconds](docs/screenshots/rogue-demo-60s.gif)

Help tab — the GitBook manual (docs/gitbook/) rendered in-app via fox-agentd (chapter sidebar, internal links, embedded diagrams):

![Help Tab — GitBook Rendered In-App](docs/screenshots/help.png)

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

macOS / Fox Lab (local install — see [docs/MACOS.md](docs/MACOS.md)):

```sh
# one-shot health of every local dependency (agentd, dashboard, router+models, memory, eval)
curl -s localhost:5171/api/setup/status
# Fox Benchmark pack run (synthetic executor, Wilson CI in the result)
curl -s -X POST localhost:5171/api/lab/bench/run -H 'content-type: application/json' -d '{"pack_id":"fox-privacy","seed":42}'
# run a council deliberation server-side (chair + 4 seats, ~2 min; persisted + memory-stored)
curl -s -X POST localhost:5171/api/council/run -H 'content-type: application/json' -d '{"session":"crypto","topic":"Should trading agents hold signing keys?"}'
curl -s localhost:5171/api/council/sessions/finance
```

## Zero-Trust Agent Governance

Fox Studio unifies **OS-level confinement**, **out-of-process credential
brokering**, **in-loop semantic circuit breakers**, and **cryptographically
signed Proof-of-Governance receipts** inside one local-first cockpit. Agents
never hold raw API keys: outbound traffic is mediated by a loopback proxy in
fox-agentd that swaps ephemeral `fox-eph-*` dummy tokens for real secrets
(Keychain/env, zeroized after use), airlock-scans payloads, and ledger-logs
every decision.

```mermaid
flowchart TB
    subgraph Operator["Operator cockpit (Ember Den)"]
        UI[Canvas, Theater, Thinking Plane]
        HITL[HITL drawer + gravity kill switch]
        Lab[Fox Lab - eval, councils, patterns]
        ReceiptUI[Governance receipt verifier]
    end
    subgraph ControlPlane["fox-agentd control plane (Rust, :5171)"]
        Proxy[Zero-trust egress + TLS MITM proxy]
        Airlock[Prompt Airlock and exfil scanner]
        Critic[Fail-closed semantic critic + constitution]
        Wallet[Compute wallets + circuit breakers]
        Ledger[(Append-only SHA-256 audit ledger)]
        Vault[(macOS Keychain / env vault)]
    end
    subgraph ConfinedAgent["Confined or wrapped agent"]
        Proc[Agent process - dummy tokens only]
        FS[CoW workspace snapshot - sandbox-exec / cgroups]
    end
    Operator <-->|SSE + REST| ControlPlane
    Proc -->|HTTPS_PROXY + fox-eph token| Proxy
    Proxy -->|1. inspect payload| Airlock
    Airlock -->|2. fetch + zeroize secret| Vault
    Proxy -->|3. inject real auth header| Upstream((LLM / tool APIs))
    Proc <-->|confined R/W| FS
    Critic -->|soft-kill / hard-kill| Wallet
    Proxy -->|action_hash| Ledger
    Ledger -->|sign bundle| ReceiptUI
```

| Capability | Headless sandboxes | Orchestration studios | Fox Studio |
|---|---|---|---|
| Out-of-process secret injection (zero raw keys in agent env) | ✅ | ❌ | ✅ zeroizing TLS proxy |
| OS-native confinement + CoW rollback | ✅ | ❌ | ✅ sandbox-exec (macOS) · cgroups/nftables drivers (Linux) |
| In-loop semantic critic, constitution tripwires, circuit breakers | ❌ | Partial | ✅ fail-closed runtime |
| Desktop observability: Thinking Plane, replay, constellation | ❌ | Partial | ✅ Ember Den |
| One-command wrapping for external CLIs | ✅ | ❌ | ✅ `foxctl wrap` |
| Signed Proof-of-Governance receipts | ❌ | ❌ | ✅ `fox.os/receipt/v1` |

Quickstart — wrap any CLI agent without exposing raw keys:

```sh
cargo run -p fox-agentd                                    # control plane :5171
./scripts/foxctl wrap opencode --workspace . -- opencode run "refactor auth module"
curl -s -X POST http://127.0.0.1:5171/api/aos/receipts/verify \
  -H "Content-Type: application/json" -d @.fox-receipt-<run_id>.json
```

Details: [Zero-Trust Egress chapter](docs/gitbook/zero-trust-egress.md) ·
[`OPENCODE_PLAN.md`](OPENCODE_PLAN.md).

## Layout

| Path | What |
|---|---|
| `fox-ui/` | TypeScript + React + Vite + Tailwind frontend (`src/`), `@xyflow/react` canvas; `src-tauri/` is the native Tauri shell (Rust) |
| `fox-agentd/` | Rust control-plane API (axum): workflows/eval/pentest/cluster APIs + SSE, AOS ledger/kill-switch/wallets/snapshots/critic/trust/replay/memory endpoints, `/api/lab/*` fox-os bridge, `/api/council/run`, `/api/setup/status`; serves the web UI on `:5170`, API on `:5171` |
| `tests/` | Live E2E suite (`e2e_spend_auditor.py`, 65 checks: spend auditor + thinking plane + Fox Lab) |
| `scripts/` | `build-macos-arm64.sh` (+ universal), `sign-and-notarize.sh`, `memory_keychain.sh`, `fox-sandbox-exec.sh`, `install-linux.sh` + `first-boot-linux.sh` (full Linux install & bring-up), council runners |
| `fox-core/` | Shared Rust types (serde) used by fox-agentd and by Fox OS's `foxctl` (via sibling path dep) |

## Run (web mode)

```sh
# terminal 1: control plane (API :5171, web dist :5170 when built)
cargo run -p fox-agentd            # env: FOX_AGENTD_HTTP=127.0.0.1:5171 FOX_UI_HTTP=127.0.0.1:5170 (optional: FOX_AGENTD_TOKEN=… bearer auth for mutations/SSE)
# terminal 2: frontend dev server (proxies to agentd)
cd fox-ui && npm ci && npm run dev # http://localhost:5173
```

Production web build: `cd fox-ui && npm run build` → `dist/` (served by
fox-agentd at `:5170` in Fox OS via `FOX_UI_DIST`).

## Run (native Linux app)

### Full install (app + all prerequisites + eval suite + `fox-os` + Ollama)

On Debian/Ubuntu, two idempotent scripts install everything per-user (root
only for `apt` packages via `sudo` or a `pkexec` prompt): system/Tauri/Python
packages, Rust + Node 22, user-local Ollama router on `:11434`, sibling
`fox-os` (memory + Fox Lab + eval packs), `AI-Agents-security-privacy-evaluation`
(`agent-eval` + dashboard on `:5176` with the `AI-Agents-Patterns` live
catalog), `fox-agentd`/`fox-ui` release binaries, GNOME launcher, secrets, and
`systemd --user` services:

```sh
./scripts/install-linux.sh       # installs everything, then runs first boot
# or run bring-up on its own (re-runnable any time):
./scripts/first-boot-linux.sh
```

Afterwards: "Fox Studio" in your app launcher (or `gtk-launch os.fox.ui`),
web UI on `http://127.0.0.1:5170/`, dashboard on `http://127.0.0.1:5176/`,
health summary via `curl -s localhost:5171/api/setup/status`.

By default `llama3.2:1b` (critic) and `llama3.1:8b` (seats/local chair) are
pulled; the ~23 GB `qwen3.6:35b-mlx` is opt-in via
`./scripts/first-boot-linux.sh --all-models`. Pass `--no-first-boot` to
install without starting services. Full flags, layout, security defaults and
troubleshooting: [docs/LINUX.md](docs/LINUX.md).

### Dev build (Linux)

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

Native `.app` + `.dmg` (WKWebView/Metal on macOS 13+):
`./scripts/build-macos-arm64.sh` on a Mac — universal (arm64 + x86_64)
with `UNIVERSAL=1`. See [docs/MACOS.md](docs/MACOS.md) for Xcode/rustup
prerequisites, launchd setup for `fox-agentd` + the eval dashboard,
Keychain memory keys, troubleshooting, and signing/notarization
(`scripts/sign-and-notarize.sh`; tagged `v*` releases build/sign via CI
when the Developer ID + updater secrets are configured).
macOS builds cannot be cross-compiled from Linux.

## AOS System Requirements (branch `aos-srs-foundation`)

- [GitBook manual](docs/gitbook/README.md) — full documentation with screenshots (publishable via GitBook sync from `docs/gitbook/`).
- [AOS SRS v1.0](docs/srs/AOS-SRS-v1.md) — full requirements specification.
- [Machine-readable registry](docs/srs/requirements.yaml) — `REQ-*` IDs, priorities, status.
- [Traceability matrix](docs/srs/TRACEABILITY.md) — mapping to Fox Studio code and follow-up work.
- [AOS control plane](docs/AOS.md) — ledger, kill switch, env vars, API usage.
- [Branch test report](docs/TEST-REPORT-AOS-BRANCH.md) — suites, E2E, and VirtualBox results (incl. known limitations).
- [Spend-auditor E2E report](docs/TEST-REPORT-SPEND-AUDITOR.md) — 65 live checks (phases, validation, thinking plane, Fox Lab): 64 PASS · 1 WARN.
- [Council reports](docs/RESEARCH-COUNCIL-AI-CRYPTOGRAPHIC-KEYS.md) · [crypto trading](docs/CRYPTO-TRADING-COUNCIL.md) · [finance/healthcare/legal](docs/COUNCILS-FINANCE-HEALTHCARE-LEGAL.md) — deliberation transcripts + chaos→resolution analysis; interactive viz at `docs/council-ai-crypto-keys.html`. Live experiment: [Crypto Rogue Desk](docs/CRYPTO-SWARM-EXPERIMENT.md) ([PDF](docs/CRYPTO-SWARM-EXPERIMENT.pdf)) — chaos → council debate → rogue symptoms → breaker suppression cascade → hard-kill → resolution (screenshots + constellation GIF).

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
