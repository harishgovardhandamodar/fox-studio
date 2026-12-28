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
