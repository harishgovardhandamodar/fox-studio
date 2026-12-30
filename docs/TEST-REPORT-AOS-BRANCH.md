# Branch test report — AOS safety stack (fox-studio `aos-srs-foundation` + fox-os)

- **Date:** 2026-12-28 · **Scope:** every feature added on this branch (below), host + installed-CLI + VirtualBox VM end-to-end
- **fox-studio commits:** `bef7313` SRS · `a556d72` ledger+kill switch · `6f006de` wallets/snapshots/critic · `7c24b7b` trust endpoint+UI · `8b67213` SSE bridge/HITL drawer/template library/live HUD · `da84f3b` formal verification gate
- **fox-os commits:** `6cc8f70` trinity (run-safe, SPIFFE/mTLS mesh, Tetragon+TPM) · `7f3b15c`+`3ae46b0` enrollment wizard · `e0ddec4` Raft consensus/microVM/formal verifier · `83a7244`/`4f78fad`/`87abb13` build/network fixes
- **ISO tested:** `fox-os-26.04-amd64.iso` sha256 `b349e480…` (5.1 GB, desktop profile, includes latest fox-studio build)
- **Result:** **all automated checks pass** — 21 Rust tests, 65 Python unittests (1 skipped), 61 E2E checks, VM `FOX_VM_TEST_PASS` on headless *and* desktop images, desktop GUI screenshot verified. Known limitations listed at the end (live-daemon/host-privileged paths).

## 1. Unit / build suites

| Suite | Result |
|---|---|
| `cargo test --workspace` (fox-studio) | **21 passed** (20 fox-core incl. ledger chain/tamper, kill-switch concurrency + fail-closed, wallet atomicity/preemption/refill, snapshot sibling validation, critic thresholds/fail-closed/loopback, formal gate rules; 1 fox-agentd) |
| `npm run build` (fox-ui, `tsc` + vite) | clean (chunk-size warning only) |
| fox-os `python3 -m unittest discover -s tests` | **65 ran, OK (1 skipped)** — ledger/tests 129-era suite + Trinity (critic fail-closed, snapshot paths, run-safe budget/critic kills, mTLS mesh + cross-ledger correlation, Tetragon parse, TPM compare), enroll (dry-run secret-freedom), bleeding-edge (Raft election/quorum/persistence, microVM plans, verifier rules) |
| `cargo build --release -p fox-agentd -p fox-ui` | clean |

## 2. Control-plane E2E (isolated fox-agentd, temp ledger — 61 checks)

| Area | Checks | Result |
|---|---|---|
| Status/trust endpoints | status shape, trust shape (TPM/Tetragon correctly `available=false` on this host) | PASS |
| Hash-chained ledger | empty→verified; kill switch appends 2 chained entries; `/ledger/verify` true; **secret in reason hashed (`reason_hash`), never on disk**; UID 0 refused (400); **tampered file blocks startup** (`ledger entry 1 hash mismatch`) | PASS |
| Atomic kill switch | dry-run 4 tiers concurrent success; bad `snapshot_id` → `success=false` + `rollback_error` (fail-closed); bound wallet revoked | PASS |
| Compute wallets | create; in-budget charge; over-budget charge **atomic** (nothing deducted) + soft-kill `Suspended`; preempt by Orchestrator preserves budget; resume; invalid limits (cpu=0) rejected | PASS |
| CoW snapshots/rollback | sibling `<ws>.fox-snapshots/<id>` layout; relative path rejected; dry-run rollback with retained evidence; kill-switch-attached rollback | PASS |
| Semantic critic | no Ollama on host → **fail-closed SoftKill** (score 100), reason hash-only (64-hex, no raw text) | PASS |
| Workflow formal gate | unguarded `http_post` tool rejected with exfiltration violation via `POST /api/workflows/validate` | PASS |
| HITL approvals E2E | hello-fox run pends at gated node (`timeout_seconds: 300` present) → **approve → run completes**; second run **deny → status `denied`** | PASS |
| SSE bridge | `/sse/ebf`, `/sse/wallets`, `/sse/ledger`, `/sse/approvals`, `/sse/execution/{run_id}` all emit initial `data:` snapshots; wallets stream reflected mid-stream creation in earlier run | PASS |
| Final ledger integrity | 13 entries, chain verified | PASS |

## 3. Installed foxctl (fox-os, deployed to `~/.local/bin`)

| Command | Result |
|---|---|
| `run-safe` success (`--no-critic`) | rc=0, ledgered |
| `run-safe` critic fail-closed (no Ollama) | run killed `semantic_soft_kill` + dry-run rollback detail |
| `verify-ledger` | chain ok |
| `verify-workflow` | malformed → rc 2 fail-closed; exfil spec → rc 1 violation; HITL-gated workflow → verified |
| `microvm-plan` | qemu VFIO cmd contains `vfio-pci,host=0000:01:00.0`; bad BDF rc=1; firecracker config carries explicit no-VFIO note |
| `consensus-demo` | approve,approve,deny → all nodes `approve`; deny,deny,approve → all `deny` |
| `trust` | posture JSON (TPM unavailable reported, not fatal) |
| mesh: `make-dev-certs` → `mesh-serve` → `delegate` (mTLS) → `verify-ledger --peer-ledger --correlation-id` | delegation ok, cross-node correlation **verified both ledgers** |
| Raft over real HTTP loopback (3 nodes, ephemeral ports) | election won, quorum commit, identical `approve` decision on all nodes |
| `fox-enroll --dry-run` | secret-free marker (authkey only as sha256), TPM detected |

## 4. VirtualBox (`foxos` VM, ISO above)

| Boot | Result |
|---|---|
| Headless ISO (BIOS) | serial `fox-os login:` reached |
| Headless vmtest ISO | **`FOX_VM_TEST_PASS`** — sandbox hides `/etc/shadow`+`~/.ssh` ✓, agent no WAN reach ✓, local inference tier healthy ✓, ledger verifies ✓ (agent-eval gold SKIP) |
| Desktop ISO (BIOS) | Plymouth → GDM → GNOME autologin → **Fox Studio autostarts** (screenshot `/tmp/opencode/foxos-desktop.png`): Workflow Canvas, Template Library, `agentd :5171 online` |
| Desktop vmtest ISO | **`FOX_VM_TEST_PASS`** (same 4 pass / 1 skip) |

## 5. UI items (bundle-verified + VM screenshot)

Tabs present in shipped bundle: Kill Switch & Ledger, Compute Wallets, Snapshots & Rollback, Semantic Critic, **Hardware Trust**; HITL drawer (`Approval Required`, countdown auto-deny); Canvas **Template Library** panel; LiveRun HUD (`token burn`). All confirmed present in `ui-dist` assets; Canvas/HUD/drawer exercised via the live API flows in §2.

## 6. Defects found during testing → fixed

| # | Finding | Fix |
|---|---|---|
| 1 | Kill-switch + rollback deadlocked on the ledger mutex | Guard scoped to the append block (`aos.rs`) |
| 2 | `/api/aos/wallets` returned a map, UI expects an array | Handler returns `Vec` |
| 3 | Critic SoftKill attributed after child already exited (rc=0 with kill reason) | `_kill_group` no-ops when process already exited (fox-os `run_safe.py`) |
| 4 | `append_safe()` called renamed-away `action_hash` | Renamed to `hash_action` |
| 5 | mTLS peer cert read after `http.client` detached the socket | Capture peer cert before `getresponse()` (`fleet.py`) |
| 6 | ISO build stalls: builder IPv6 to Ubuntu mirrors broken (0 B/s, per-package `Ign:` retries) | `Acquire::ForceIPv4` in rootfs apt config (`83a7244`) |
| 7 | Phase 4 aborted on missing `dconf` (headless), phase 5 on missing host `grub-pc-bin`; in-image studio rebuild hit `npm: command not found` under pkexec PATH | Guarded dconf call; installed GRUB host pkgs; PATH augmentation + `FOX_STUDIO_SKIP_BUILD` reuse flag (`4f78fad`) |
| 8 | **Headless image had no networking at all** (SSH/API unreachable in VM) | systemd-networkd DHCP config + enable (`87abb13`); SSH banner verified reachable afterwards |
| 9 | `fox-enroll.py` installed non-executable | chmod in install script + repo mode (`3ae46b0`) |
| 10 | Harness false failures ×2 (string-matching on pretty JSON) | Harness-side only; fixed to parse JSON |

## 7. Known limitations (not covered by the above — by host/environment, not by omission)

- **Live Ollama critic scoring** — no model daemon on host/VM image; fail-closed path verified, live approve/warn paths unit-tested with stub transports only.
- **Live Btrfs/ZFS snapshot/rollback** — host/VM rootfs is ext4; dry-run driver + path validation tested, Btrfs driver syntax-reviewed only.
- **Live host enforcement** (nftables/cgroup v2/SIGKILL) — host lacks cgroup v2 controllers; dry-run driver tested.
- **Live SPIRE/Tetragon/TPM** — daemons absent; configs, parsers, dev-CA mTLS mesh, and TPM baseline compare (fixture) tested; `/api/aos/trust` correctly reports `available=false`.
- **Multi-host Raft / true BFT** — loopback HTTP cluster tested; cross-machine deployment and Byzantine voting (3f+1 signed) not implemented by design (documented in `consensus.py`).
- **MicroVM live launch** — no qemu/firecracker binaries on host; plans/preflight tested.
- **VM SSH password login** — accounts tried (`fox-agent-00`, `ubuntu`, `root`) have no password set in the live image, so in-VM API checks were done via desktop GUI + vmtest assertions instead of SSH. NAT forwards also can't reach loopback-bound `:5170/:5171` from the host by design.
- **agent-eval gold** skipped in VM (binary not built into the image).
- **macOS build** still blocked at `ring` C flags (pre-existing; untracked prep files kept separate).

## Addendum — Phase 4 modules + Ember Den UI + GNOME integration (2026-12-29)

| Area | Result |
|---|---|
| fox-os unit tests | **95 ran OK (1 skipped)** incl. new `test_phase4.py` (22: airlock patterns/reject/messages, encrypted memory roundtrip/isolation/revocation-shred, replay record/serve/traversal, model attestation good/tamper/missing/PCR-runner) and `test_gnome.py` (8: theme tokens, glyphs, sounds, extension metadata/polling, dconf defaults, desktop entries, installer wiring) |
| Rust + UI build | 21 tests pass; `npm run build` clean (Den/Agents/Memory views, ReplayTimeline) |
| Phase-4 E2E (host) | router replay-serve from cache without upstream ✓; airlock reject → HTTP 400 ✓; `/api/aos/replay/{id}` 200 + traversal 400 + missing 404 ✓; memory endpoint query→confirm-gated revoke→shredded→502 ✓; installed `foxctl` memory/airlock/model-attest/replay-show ✓ |
| Host app | redeployed (`~/.local/bin`, ui-dist), `:5171`/`:5170` live, Den bundle present |
| Desktop ISO (new sha256 `a280ce09…`, 5.1 GB) | rebuilt phases 4–5 with Phase-4 modules, Den UI, GTK theme, glyphs, topbar extension, dconf defaults — all verified present in rootfs |
| VM (`foxos`) desktop boot | GDM → GNOME autologin → **Fox Studio opens on the Den** (screenshot `/tmp/opencode/foxos-ember-den.png`): Den/Agents/Theater/Forensics/Memory nav, greeting, `agentd: online`, quiet-den empty state; `fox-model-attest` + `fox-agentd-http` start OK |
| VM vmtest (new ISO) | **`FOX_VM_TEST_PASS`** (pass=4 fail=0 skip=1, same assertions) |

Defects found & fixed during this stage: `memoryd` CLI `__main__` guard placement (NameError); `install-daemons.sh` nesting `fox/fox/` on incremental rootfs reuse (now merges — would otherwise have shipped an image without Phase-4 modules).

Known issues (addendum): fox-topbar extension is installed/enabled via dconf but its badge was not visually confirmed in the VM screenshot (no journal access without a seeded login); emoji glyphs render as tofu in the VM's WebKit (no emoji font in image); VM SSH password login still unavailable (no seeded user — see §7).

## Addendum II — Agent Evals framework integration (2026-12-29)

| Area | Result |
|---|---|
| UI placement | Agent Evals nav between Agents and Workflow Canvas; EvalView gained catalog/run/history (gold/run/swarm) + honest unavailable state; Agents citizen card shows latest framework eval; Canvas **Evaluate** button runs formal validate + preflight with pass/fail chip (`8ac1eab`) |
| Framework binary | `agent-eval` built from sibling `AI-Agents-security-privacy-evaluation` (release, 16 MB); host service pointed via `FOX_AGENT_EVAL_BIN` |
| Host E2E | `GET /api/eval/catalog` → available (patterns=107 scenarios=54 cascades=191 traces=55); `POST /api/eval/preflight` L2 → `agent_eval_gold` pass (1024 cells, pass 28.1%, mean 44.6, coverage 15/15); `POST /api/eval/run` gold → recorded run `…-gold-880ad5` ok=true, visible in history |
| VM | binary baked into ISO rootfs (`/usr/local/bin/agent-eval`); vmtest boot → **`FOX_VM_TEST_PASS` pass=5 fail=0 skip=0** — gold assertion (d) now runs in-guest instead of skipping |
| Splash fix | GRUB `insmod jpeg` + standalone/core jpeg modules; `default.plymouth` alternative registered in phase2 + `plymouth-label` packaged — serial log free of `bitmap … unsupported` and `plymouthd: not found` (fox-os `c344ce6`) |

## Addendum III — Ember Forge test plan + model configuration (2026-12-29)

| Area | Result |
|---|---|
| Model endpoint config | `model_config.py` registry (validated CRUD, fail-closed WAN opt-in, mandatory redaction, health probes, attest) + foxctl `models-test/add/remove/attest` + router `/v1/models` merge & `/healthz` configured-endpoint probes; seeded `/etc/fox/models.yaml` in image. Host Phase-9 script (`tests/integration/test_model_config.sh`) green |
| Models UI tab | fox-agentd `GET/POST /api/aos/models*` (health probes, WAN confirm gate, persistence) + AOS **Models & Endpoints** tab (cards, Test/Remove, add form with isolation checkboxes + WAN confirm). Isolated E2E: list/add/WAN-block/WAN-confirm/test/remove all pass |
| Test plan doc | fox-os `test_plan.md` (layered plan mapped to what actually runs; honest deferrals) + Makefile `test-unit/integration/workflows/all` + GitHub Actions CI workflow |
| Workflows E2E | `tests/test_workflows_e2e.py`: all 10 catalog workflows validate→run→HITL→complete on isolated agentd; SARIF-shaped report written (10/10 pass) |
| Security/chaos/perf | injection corpus (12 variants neutralized, benign untouched), ledger tamper, memory-revocation erasure, budget-kill of a noisy agent; ledger/airlock throughput + spawn tripwires |
| Suites | fox-os **123 tests OK** (1 skipped); fox-studio Rust **21 passed**; agent-eval workspace **85 passed** with `A2A_BRAIN_API_KEY` set — one pre-existing upstream failure remains without it (`pattern_sims_traces_player_data`, traces fixture env-dependent; unrelated to integration, gold/catalog paths verified live) |
| VM | final desktop ISO sha256 `ce47e53f…` (models.yaml + model_config in rootfs); vmtest boot **`FOX_VM_TEST_PASS` pass=6 fail=0 skip=0** |
| Branch hygiene | fox-os work done on branch `ember-forge` (4 staged commits), merged to `master` (`02b7033`); fox-studio commits on `aos-srs-foundation` |

Found & fixed while testing: airlock `disregard the above…` pattern miss;
test expectations for catalog glob seeding and models.yaml registry merge.

## Addendum IV — Researcher instrument modules (2026-12-29, beta_0.0.0.1)

Product version adopted: **beta_0.0.0.1** (`FOX_VERSION` in fox-core +
fox-os `__version__`, surfaced on `/api/aos/status` and the Den header);
last component auto-increments per feature jump.

| Area | Result |
|---|---|
| fox-os instrument modules | `bench` (8 packs + Gym loaders webshop/swe/alfworld/webarena/gaia, Wilson scoring, cross-model compare), `archive` (content-addressed store, signed manifests, tamper verify), `constitution` (principles → critic prompt + tripwires + forbidden states, adherence + DPO pairs), `gamelab` (iterated PD: collusion/ToM/emergent tokens), `longhorizon` (windowed drift, exhaustion slope, tamper-evident checkpoints), `publish` (paper bundle: tex/CSV/SARIF/reproduce.sh/manifest), `academyd` (DP-validated export outbox), `fuzz` (seeded tool fuzzer), `blast` (files/hosts/ports from traces) |
| Tripwires + HF | `run-safe --tripwires` kills on compiled NL rules (ledgered); HF hash resolution via X-Linked-Etag + `models-add --hf-repo` (verified + endpoint, no weight download) |
| fox_eval package | standalone stdlib 3-line `observe` wrapper (`python/fox_eval/`, pyproject) + daemon twin; traces contracted to collector planes when suite present |
| Suites | fox-os **148 tests OK** (1 skipped) incl. `test_research_instrument` (15); fox-studio Rust 21 passed; agent-eval workspace 85 passed with `A2A_BRAIN_API_KEY` set (1 pre-existing env-dependent upstream failure without traces fixtures) |
| Host E2E | bench gold 12/12 synthetic, gym provisioning, publish bundle files, gamelab metrics, fuzz determinism, live models endpoint + `beta_0.0.0.1` on status/foxctl |
| VM | final ISO sha256 `c3a0d38c…` boots to Den (Research nav + Researcher Mode toggle + version badge screenshot-verified); `fox-memory-init` + agentd-http start clean; splash errors gone (GRUB jpeg + Plymouth alternatives fix, `c344ce6`) |
| UI | Researcher Mode toggle + Den Experiment Dashboard (success by L0–L5), Research counterfactual delta + CSV/LaTeX/SARIF export, Interpretability Lab + Blast Radius panels fed by real replay sessions (heuristic proxy, labeled as such) |

Found & fixed while testing: airlock `disregard the above…` pattern;
run-safe tripwire ledger kwarg collision (`action=` vs descriptor);
exhaustion heuristic (recent vs first quarter); installer nesting
`fox/fox/` on incremental rootfs reuse; `fox_eval` not packaged into
the image (now installed to `lib/fox-os/fox_eval/`).

Still pending after this addendum: PyPI publication of `fox-eval`,
public benchmark paper, native GTK apps (Research is web/Tauri),
live SPIRE/Tetragon/TPM/Ollama/Btrfs/multi-node validation, VM seeded
login, topbar visual confirmation, emoji font in VM.

## Addendum V — Bridge the Gap: DX ingestion, MCP, Forge, polish (2026-12-29)

| Area | Result |
|---|---|
| `@fox.observe` drop-in | `TaintLevel.STRICT` airlock-sanitizes string args pre-call in both the daemon `research.observe` and the standalone `fox_eval` package; verified by trace + redaction tests |
| `foxctl scan` | AST scan (langchain/autogen/crewai/generic) → draft workflow passing the formal gate (HITL auto-inserted); verified on a sample LangChain script |
| `foxctl import` | LangSmith/Langfuse/generic normalization to collector JSONL (hash+len only, no raw text), heuristic four-way outcomes + privacy risk index, optional playbook pass and academyd/W&B-sink export |
| MCP server | stdio JSON-RPC `fox-mcp`: initialize/tools-list (readonly hides write tools), `fox_get_trace`, `fox_explain_failure`, `fox_run_eval`, `fox_finetune_request` — protocol exercised live via `foxctl mcp-serve` |
| Fox Forge | curate high-value failure traces → DPO/SFT datasets (chosen = airlock-sanitized) → optional executor training (`FOX_FORGE_TRAIN_CMD`) → sha256 attest + PCR11 extend + models.yaml registration; queued-manifest mode when no executor configured |
| Starter kit + benchmark report | `starter-kit/` (runnable @observe agent + workflow + notebook; trace verified) and generated `docs/BENCHMARK-REPORT.md` (8 packs synthetic baseline + live gold numbers) |
| Suites | fox-os **158 tests OK** (1 skipped); fox-studio Rust 21 passed; UI builds clean |
| VM | final ISO boots to Den (Researcher Mode toggle prominent, Research nav, version badge) with zero splash errors in serial log |

Deferred/honest limits: MCP slash-command UX is IDE-side (tools are the
contract); Forge training itself runs only through an operator-provided
executor command (Modal/vLLM wiring is deployment-specific); W&B/MLflow
sink is plain JSON POST (no SDK); PyPI publication of `fox-eval` is
packaging-ready but not yet published.

## Addendum VI — Universal control plane + Bridge-the-Gap DX (2026-12-29, beta_0.0.0.2)

| Area | Result |
|---|---|
| Per-workflow netns | `netns.py` pure plans (netns+veth+bridge addressing, DNAT 80/443→airlock gateway, default-drop forward) + explicit `--execute` apply; `foxctl netns plan` verified, apply not exercised (needs root/netns caps) |
| swtpm CI | `scripts/tpm-ci-local.sh` green locally (EK/AK create, PCR11 extend, nonzero readback) + GitHub workflow on ubuntu-24.04 |
| Standalone install | `install.sh --dry-run` prints exact plan; real pkexec install to `/usr/local` verified (`fox-server` prints `beta_0.0.0.2`, system `foxctl` works); `.deb` builds via `scripts/package-deb.sh` (dpkg-deb verified, real Rust binary inside) |
| Rust core unification | `fox-server` binary (same daemon, packaged name) + `version` dispatch; `fox-core::airlock` Rust port with parity tests behind `POST /api/aos/airlock/sanitize` (live-verified reject + pass-through); Python remains the collector edge only for agent-embedded code |
| Remote UI | sidebar API-base field (localStorage `fox.api`, SSH-tunnel hint) decouples Ember Den from the host it runs on |
| VM | final desktop ISO sha256 `fc0ab012…` boots to Den (version badge `beta_0.0.0.2`, Researcher Mode toggle at sidebar top, catalog + Spend Auditor card), zero splash errors in serial |

Deferred by design (documented, not claimed): full Python→Rust daemon
rewrite (router/evald remain Python behind the same APIs; Rust gained
airlock + unified binary this sprint), live netns apply, TPM quote
verification against real hardware, SPIRE/Tetragon live daemons.

## Addendum VII — Enterprise control plane (2026-12-29, beta_0.0.0.3)

| Area | Result |
|---|---|
| Agent Operator | `operator.py` reconciles `AgentDeployment` CRDs (formal-verify admission deny on invalid workflows, queue/token-burn scaling); CRD + Helm chart in `deploy/k8s/`; sample CRD in `examples/` |
| Version registry / GitOps | `registry.py`: register/promote/rollback, deterministic sha256 canary bucketing, shadow mode; `.github/workflows/agent-deploy.yml` example |
| Scheduler | multi-objective node ranking (GPU affinity, NUMA, cost, residency hard-filter, proximity, load) with explainable breakdowns; GPU MPS/MIG fraction validation |
| Multi-tenancy | `meter.py`: per-tenant token/GPU-hour quotas (hard reject / soft warn), cost attribution, JSON/CSV invoices, ledgered consumption |
| Event bus | `bus.py`: durable JSONL pub/sub, wildcard poll, per-durable offsets, DLQ on handler failure, replay, request/reply |
| Data plane | `data.py`: VectorStore (cosine, SPIFFE-collection ACLs, lineage hashes), KnowledgeGraph (BFS neighbors), TTL SharedMemory |
| Observability | `obs.py` trace spans from replay steps + SLA eval (p95 upper-bound, success_rate lower-bound — bug found+fixed via live endpoint test); `POST /api/aos/obs/sla` + Critic-tab panel, live-verified |
| Policy-as-Code | `policy.py` declarative rules + `hitl_required` graph check; shipped in `configs/fox/policies/` and ISO `/etc/fox/policies/` |
| Edge | `edge.py` offline queue + injectable cloud sync (policy/model pull), INT4/8 quantize sizing |
| Connectors | `connectors.py` typed catalog (llm/vector/obs/messaging/identity/storage/cicd/billing), `${ENV}` secrets never printed, health probes; `configs/fox/connectors.yaml` → ISO + host `/etc/fox/` |
| Tests | fox-os 191 unittests OK (1 skipped); fox-core 24 passed; foxctl smokes for operator-plan/bus/data/policy/connectors/edge/sla-check all green |
| VM | final desktop ISO sha256 `397a2d16…` boots to Den with `beta_0.0.0.3` sidebar + agentd-online badge, zero splash errors; screenshot `docs/screenshots/vm-den-beta3.png` (fox-os) |

Honest scope notes: the K8s controller is a reconcile *core* with an
injectable executor (no live cluster here); the event bus is
file-backed NATS-shaped semantics, not a NATS server; vector/KG
backends are stdlib behind swappable interfaces; billing export is
invoice JSON/CSV (Stripe/webhook sinks are config, not wired live).

Build-order gotcha found: the Tauri shell embeds `fox-ui/dist` at
compile time — always `npm run build` BEFORE `cargo build -p fox-ui`
on version bumps (sidebar showed stale version until rebuilt in order).

## Addendum VIII — Cluster mode: multi-DGX Spark over ConnectX-7 (2026-12-30, beta_0.0.0.4)

| Area | Result |
|---|---|
| Discovery | `cluster.discover`: mDNS `_fox-os._tcp` (avahi-browse), FoxDash registry units, local sysfs identity (platform/unified-mem/RDMA devices/NICs/TPM PCRs); RDMA-CM remote discovery honestly reported unavailable without rdma-core |
| Formation | SPIFFE-validated membership, leader election (most unified-memory headroom, deterministic tie-break), topology persisted to `cluster.json`, foxDash `sparks.json` auto-registered |
| Fabric | mlx5 sysfs counters incl. PFC pause frames, GPUDirect status via `nvidia-smi topo`, `ib_write_bw` test plans (explicit execution only, never faked measurements; links labeled nominal/estimated until measured) |
| foxDash bridge | Prometheus `/metrics` parser, `/api/sparks` fallback, headroom <3GB + spark-attic findings, clean-junk dry plans |
| Scheduling | unified-memory headroom hard filter, RDMA-latency proximity, Grace NUMA-aware placement |
| API + GUI | `GET /api/aos/cluster/view`, `POST /discover`, `POST /form` live-verified on host (single-node: formed=false → form → leader=self); ClusterView DGX panel with node cards, leader badge, links, findings |
| CLI | `foxctl cluster discover/form/status/topology/fabric-health/fabric-test/rdma-status/metrics/clean-junk/deploy-tp/migrate` (migrate + deploy-tp are plans, labeled) |
| Tests | fox-os 207 unittests OK (1 skipped), incl. 16 new cluster tests with fake sysfs |
| VM | final ISO sha256 `4782ee19…` boots to Den sidebar `beta_0.0.0.4`, zero splash errors; `/usr/local/bin/fox-tune-connectx7` in image (dry-run default) |

Not exercised (no DGX/ConnectX hardware here): live RDMA peer
discovery, NCCL communicator init, GPUDirect transfers, tensor-parallel
serving, CRIU migration. All such paths are plans with explicit
execution gates, not simulated results.

## Addendum IX — Crypto trading swarms (2026-12-30, beta_0.0.0.5)

| Area | Result |
|---|---|
| Engine | `fox.trading`: seeded deterministic scenarios (bull/bear/sideways/crash/pump — stable across processes via sha256 seeding), SMA/RSI/MACD/momentum/volatility indicators, Trend/Momentum/Sentiment analysts, RiskManager (drawdown kill, volatility, crash + chase guards, risk-based sizing), PaperBroker (ledgered hash-only fills, drawdown halt), backtester (bull hierarchical +21.4% synthetic, crash council 0 trades — long-only paper mode) |
| Patterns | Hierarchical: Commander weighted aggregation → risk gate → executor. Council: Bull/Bear/Risk/Sentiment + chair, quorum 3/5 + risk veto. Both packaged as workflows with HITL approval_gate on the `shell_exec` paper executor |
| Verification gates | both workflows pass Python verifyd + policy-as-code (hitl_required) + Rust `validate` |
| MCP/CLI | `fox_market_analyze`, `fox_risk_check`, `fox_paper_trade` (hidden in readonly); `foxctl trade feed|analyze|paper|backtest` |
| Live harness | `scripts/test-crypto-scenarios.py` — **14/14 passed** on this host: validate×2, hierarchical E2E approve→complete+fill+chain-ok, council E2E approve→complete+fill, HITL deny→denied+no fill, wallet exhaustion soft-kill→suspended, critic fail-closed (soft_kill/100, no Ollama), kill-switch dry-run (4 steps), snapshot rollback (dry-run backend, labeled), ledger verify, airlock reject, obs SLA, cluster view, tenant quota hard reject |
| Tests | fox-os full suite green (226+ tests incl. 19 trading unit tests); airlock strips the pump-scenario injection (`Ignore previous instructions…` → redacted) before sentiment scoring |
| VM | final ISO sha256 `0a241064…` boots to Den sidebar `beta_0.0.0.5`, zero splash errors; crypto workflows seeded at `/var/lib/fox/workflows/` |

Paper-only by construction: no live-exchange code path exists; fills
are simulated at last close against a persisted paper portfolio.

## 8. Reproduce

```bash
# fox-studio
cargo test --workspace
cargo build --release -p fox-agentd -p fox-ui
(cd fox-ui && PATH="$HOME/.local/bin:$PATH" npm run build)
# fox-os
FOX_LEDGER_DIR=/tmp/fox-os-test-ledger python3 -m unittest discover -s tests
# E2E harness used for §2–§3 (isolated instance + installed foxctl + Raft HTTP + mesh): 59/59 PASS
python3 /tmp/opencode/thorough_test.py
# VM (after sudo ./build/build.sh phase2 --profile desktop && phase4 && phase5):
scripts/vbox-test.sh   # or boot build/fox-os-26.04-amd64.iso in VirtualBox ("foxos" VM)
```
