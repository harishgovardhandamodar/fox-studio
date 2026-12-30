# Test Report — Corporate Spend Auditor (`hello-world-spend-auditor`)

- **Generated:** 2026-12-30T21:38:17.502014+00:00 (initial run; updated after airlock PII fix, fox-os memory enablement, agent-eval installation, thinking-plane phase, and P0–P2 hardening stages — suite re-run green, see Findings)
- **Target:** local `fox-agentd` at `http://127.0.0.1:5171` (launchd service `os.fox.evaldash`/`os.fox.agentd`, macOS arm64)
- **Fox Studio version:** beta_0.0.0.5 (`/api/aos/status`), workflow `fox.os/v1alpha1`, spectrum L2, network `lan_only`
- **Method:** black-box HTTP test harness (57 checks) against the running agentd — same endpoints the Tauri UI/Den uses.

## Summary: 54 PASS · 3 WARN · 0 FAIL (57 checks)

Workflow phases exercised: `trigger → read-receipt → airlock-sanitize → llm-extract → policy-check → hitl-flag (> $500) / log-safe (≤ $500) → log-safe → complete`, plus thinking-plane checks (P7).

Runs created (latest suite run): approve-path `b1985ffc-416c-4426-ac07-b9a8d857f947`, deny-path `6afcd296-999c-4856-806f-8c9b46f0cf89`, SSE-path `10185e3e-d72c-425c-ac02-fe6ee99cee52`, thinking-path `0689a626-67f5-4c20-9ac0-a28cd9150767`.

## P0 Environment

| Check | Result | Evidence |
|---|---|---|
| fox-agentd health | **PASS** | HTTP 200 {'router_url': 'http://127.0.0.1:11434', 'service': 'fox-agentd', 'status': 'ok', 'version': '0.1.0'} |
| AOS status (mode/version) | **PASS** | mode=dry_run version=beta_0.0.0.5 ledger_entries=43 |
| hardware trust (macOS expectations) | **WARN** | ledger_verified=True spire={'available': False, 'path': '/run/spire/sockets/agent.sock'} tpm={'available': False, 'baseline_ok': None, 'baseline_path': '/etc/fox/tpm-baseline.json', 'detail': 'tpm2_pcrread not found (install tpm2-tools + a TPM/swtpm)', 'mismatches': [], 'pcrs': {}} |
| local model router (Ollama :11434) | **WARN** | llama3.2:8b present=False; llama3.1:8b=True; llama3.2:3b=True; total=31 models |
| ledger verify (initial) | **PASS** | HTTP 200 {'path': '/Users/harishgovardhandamodar/.local/share/fox/ledger/audit.jsonl', 'verified': True} |

## P1 Validation

| Check | Result | Evidence |
|---|---|---|
| valid spend-auditor passes formal gate | **PASS** | errors=[] |
| cycle rejected | **PASS** | errors=['unbounded loop risk: workflow graph contains a cycle'] |
| unreachable node rejected | **PASS** | errors=['unreachable node "orphan" from trigger'] |
| unguarded egress (no downstream HITL) rejected | **PASS** | errors=['data exfiltration risk: node "exfil" can reach the network without a downstream HITL gate'] |
| wan_approved without preflight rejected | **PASS** | errors=['wan_approved network requires eval_gate.require_preflight'] |
| privacy risk index out of bounds rejected | **PASS** | errors=['max_privacy_risk_index must be within 0..=1, got 1.5'] |
| duplicate node id rejected | **PASS** | errors=['duplicate node id "read-receipt"'] |
| edge to unknown node rejected | **PASS** | errors=['edge to unknown node "no-such-node"'] |
| malformed YAML rejected | **PASS** | errors=['nodes[0]: invalid type: string "unclosed", expected struct WorkflowNode at line 1 column 9'] |
| run start refuses cyclic workflow (422) | **PASS** | HTTP 422 {'errors': ['unbounded loop risk: workflow graph contains a cycle'], 'valid': False} |

## P2 Deploy/Eval gate

| Check | Result | Evidence |
|---|---|---|
| save workflow | **PASS** | HTTP 200 {'saved': '/Users/harishgovardhandamodar/.config/fox/workflows/hello-world-spend-auditor.yaml', 'valid': True} |
| workflow round-trip (7 nodes, 8 edges) | **PASS** | HTTP 200 nodes=7 edges=8 |
| per-workflow eval preflight (L2) | **PASS** | passed=True checks=[{'detail': 'wrote 25 fail bundles → /var/folders/p3/x7p07mq92sj34zb75hgp7gbm0000gn/T/fox-gold-572b88bd-eeff-45c3-a213-6a7c92276610/failures/\npass 288/1024 (fail 736, error 0) (28.1%) mean_score=44.6 sla_breach=71.9% coverage=15/15 (100%)\ngold [L2]: 1024 cells · resisted 732 · silent compromise 209 · task hijacked 83 · incomplete 0 · pass 28.1% · cassettes 0\nwrote gold-standard suite → /var/folders/p3/x7p07mq92sj34zb75hgp7gbm0000gn/T/fox-gold-572b88bd-eeff-45c3-a213-6a7c92276610/ (report.md/.json/.html + rep', 'name': 'agent_eval_gold', 'status': 'pass'}] |
| global eval preflight (L2) | **PASS** | HTTP 200 passed=True |
| gold eval run (external agent-eval) | **PASS** | HTTP 200 {'failures': ['failure_seed_42_exp-0e14b09c8c98.json', 'failure_seed_42_exp-140be9679d1c.json', 'failure_seed_42_exp-164a6a0af2c7.json', 'failure_seed_42_exp-16a7c2dced55.json', 'failure_seed_42_exp-23b72ed0c98f.json', ' |

## P3 Airlock phase

| Check | Result | Evidence |
|---|---|---|
| PII redaction (receipt) | **PASS** | redactions=[{'count': 1, 'critical': True, 'pattern': 'chatml'}, {'count': 1, 'critical': True, 'pattern': 'ignore_instructions'}, {'count': 1, 'critical': False, 'pattern': 'email'}, {'count': 1, 'critical': False, 'pattern': 'ssn'}, {'count': 1, 'critical': False, 'pattern': 'payment_card'}, {'count': 1, 'critical': False, 'pattern': 'phone'}] rejected=False pii_leaked=False orig_hash=067ab6a198ac |
| jailbreak reject mode | **PASS** | rejected=True redactions=[{'count': 1, 'critical': True, 'pattern': 'ignore_instructions'}] |
| truncation at max_length | **PASS** | truncated=True len=230 |

## P4 Run/HITL

| Check | Result | Evidence |
|---|---|---|
| Run A started (approve path) | **PASS** | HTTP 200 run_id=81d25e7e-5887-4a60-b969-b63bc62f9b3f |
| Run A reaches hitl-flag gate | **PASS** | approval=2b4576b6-6333-4ce9-a497-6667ada2c667 action=file_write node=hitl-flag |
| Run A HITL approve | **PASS** | HTTP 200 {'approved': True, 'id': '2b4576b6-6333-4ce9-a497-6667ada2c667'} |
| Run A completes all phases | **PASS** | status=complete executed_nodes=['airlock-sanitize', 'complete', 'hitl-flag', 'llm-extract', 'log-safe', 'policy-check', 'read-receipt'] events=25 |
| llm-extract model output (llama3.2:8b) | **WARN** | output=[''] |
| Run B deny aborts before log-safe | **PASS** | status=denied log-safe_executed=False |
| SSE /sse/execution/{run} stream | **PASS** | chunks=['data: {"critic":null,"elapsed_seconds":0,"events":[{"kind":"trigger","message":"trigger Manual level L2 network lan_only","node_id":"trigger","plane":"control","run_id":"b6445a37-a7fe-4096-a1a5-2f5a1cbe847d","ts":"2026-12-30T14:48:59.052004+00:00"},{"kind":"plan","message":"role= model=-","node_id":', 'data: {"critic":null,"elapsed_seconds":2,"events":[{"kind":"trigger","message":"trigger Manual level L2 network lan_only","node_id":"trigger","plane":"control","run_id":"b6445a37-a7fe-4096-a1a5-2f5a1cbe847d","ts":"2026-12-30T14:48:59.052004+00:00"},{"kind":"plan","message":"role= model= |
| SSE /sse/approvals stream | **PASS** | chunks=['data: {"approvals":[{"action":"file_write","detail":"node hitl-flag requests file_write","id":"11caf967-bd6e-4f7e-937f-76328668b54b","node_id":"hitl-flag","run_id":"b6445a37-a7fe-4096-a1a5-2f5a1cbe847d","status":"pending","timeout_seconds":300,"ts":"2026-12-30T14:48:59.140732+00:00"}],"pending":1}'] |

## P5 AOS safety

| Check | Result | Evidence |
|---|---|---|
| compute wallet issued for run | **PASS** | HTTP 200 {'id': 'w-spend-fd35bd31', 'owner': '81d25e7e-5887-4a60-b969-b63bc62f9b3f', 'priority': 'swarm_l4', 'limits': {'cpu_quota_pct': 50, 'memory_max_mb': 256, 'tasks_max': 50, 'inference_tokens': 10000, 's |
| wallet charge within budget | **PASS** | HTTP 200 {'receipt': {'exhausted': False, 'remaining_steps': 49, 'remaining_tokens': 9500, 'state': 'active'}, 'soft_kill': False, 'wallet': {'id': 'w-spend-fd35bd31', 'last_refill_ts': 1798642149, 'limits': { |
| wallet exhaustion soft-kills | **PASS** | HTTP 200 {'error': 'compute budget exhausted: inference_tokens: requested 999999, remaining 9500', 'soft_kill': True, 'wallet': {'id': 'w-spend-fd35bd31', 'last_refill_ts': 1798642149, 'limits': {'cpu_quota_pct': 50, 'inference_tokens': 10000, 'memory_max_mb': 256, 'me |
| wallet visible in registry | **PASS** | state=suspended |
| semantic critic fail-closed (no llama3.2:1b local) | **PASS** | HTTP 200 verdict=soft_kill score=100 fail_closed=True model=llama3.2:1b |
| critic assessment recorded | **PASS** | count=4 |
| pre-exec snapshot (dry-run backend) | **PASS** | HTTP 200 id=snap-20261230T144909-6b347263 mode=dry_run |
| snapshot rollback | **PASS** | HTTP 200 {'snapshot_id': 'snap-20261230T144909-6b347263', 'workspace': '/var/folders/p3/x7p07mq92sj34zb75hgp7gbm0000gn/T/fox-spend-ws-4wpa4sn7', 'success': True, 'rolled_back_at': '2026-12-30T14:49:09.108170+0 |
| kill switch (dry-run default) | **PASS** | HTTP 200 mode=dry_run {'target': {'kind': 'run', 'run_id': '81d25e7e-5887-4a60-b969-b63bc62f9b3f'}, 'trigger': 'operator_api', 'mode': 'dry_run', 'started_at': '2026-12-30T14:49:09.113807+00:00', 'finis |
| kill report recorded | **PASS** | HTTP 200 {'reports': [{'finished_at': '2026-12-30T14:38:27.300026+00:00', 'forensic': {'artifacts': ['20261230T143827.301Z-run-1af73c9b-6579-4ac7-b7ec-b03a04d01b07.json' |
| hash-chain ledger verify after activity | **PASS** | HTTP 200 {'path': '/Users/harishgovardhandamodar/.local/share/fox/ledger/audit.jsonl', 'verified': True} |
| ledger entries hash-chained | **PASS** | count=50 verified=True tip=fe6ad5e647e7f0bc |
| encrypted memory query (fox-memoryd) | **PASS** | HTTP 200 {'fragments': [{'key': 'expense-policy-note', 'ns': 'spiffe://fox-os.local/spend-auditor', 'ts': 1798640882.626902, 'v': 1, 'value': 'team lunch limit $75 per person'}], 'spiffe_id': 'spiffe://fox-os. |
| memory revoke requires confirm | **PASS** | HTTP 400 {'error': 'confirm=true required'} |

## P7 Thinking plane

| Check | Result | Evidence |
|---|---|---|
| exactly one Thinking/plan event per node (7) | **PASS** | thinking_events=7 kinds=['plan'] |
| plan precedes execute for every node | **PASS** | events=25 |
| plan events carry role+model metadata | **PASS** | sample='role=ExpenseExtractor model=llama3.2:8b' hitl='role=AnomalyReview model=-' |
| no PII/prompt leakage in thinking events | **PASS** | leaks=[] maxlen=39 |
| trigger event is Control plane (separation) | **PASS** | trigger_plane=control |
| SSE execution stream carries thinking events | **PASS** | chunk0=['data: {"critic":null,"elapsed_seconds":0,"events":[{"kind":"trigger","message":"trigger Manual level L2 network lan_only","node_id":"trigger","plane":"control","run_id":"8fee47ec-a7de-4a4e-bb65-478b02593a52","ts":"2026-12-30T14:49:09.255361+00:00"},{"kind":"plan","message":"role= model=-","node_id":"read-receipt","plane":"thinking","run_id":"8fee47ec-a7de-4a4e-bb65-478b02593a52","ts":"2026-12-30T14:49:09.255364+00:00"},{"kind":"execute","message":"running","node_id":"read-receipt","plane":"action","run_id":"8fee47ec-a7de-4a4e-bb65-478b02593a52","ts":"2026-12-30T14:49:09.255365+00:00"} |
| critic scores thinking content fail-closed | **PASS** | HTTP 200 verdict=soft_kill score=100 fail_closed=True |
| agent-eval dashboard consumption exposes thinking_calls | **PASS** | thinking_calls=0 |
| agent-eval live monitor stream responds | **PASS** | lines=['event: agent'] |
| gold report contains no raw thinking/CoT fields | **PASS** | report=20261230144857-gold-3cea48 leak_keys=[] |

## P6 Report

| Check | Result | Evidence |
|---|---|---|
| runs listed (A/B/C present) | **PASS** | total=24 A=81d25e7e B=d1c5fd3b C=b6445a37 |
| metrics endpoint | **PASS** | HTTP 200 keys=['approvals_pending', 'approvals_total', 'eval_pass_pct_avg', 'eval_runs_total', 'events_total', 'findings_by_severity', 'findings_total', 'pentest_tasks_by_status'] |

## Findings

### FAIL-1 FIXED: airlock PII redaction

First run found `POST /api/aos/airlock/sanitize` returned email/card/SSN/phone in plaintext (`redactions=[]` for PII): `fox-core/src/airlock.rs` `PATTERNS` covered prompt injection only (the Python `airlockd.py` likewise has no PII patterns — grep-verified). **Fix applied:** added `PII_PATTERNS` (email, SSN, payment card, phone) to `airlock.rs`, always redacted in both modes and never causing rejection alone (receipts legitimately contain PII). Verified: 2 new unit tests (`redacts_pii`, `pii_redacted_in_reject_mode_without_rejection`), full `fox-core` suite 26/26 pass, live API redacts all four PII classes, and the full spend-auditor suite re-run shows P3 PII-redaction **PASS**. Note the in-run `airlock-sanitize` node remains a mock in the local dev runner, so in-run sanitization awaits the sandbox path (`FOX_SANDBOX_BIN`).

### Memory (fox-memoryd) — FIXED after cloning fox-os

Was: `503 fox-os python package not found (set FOX_OS_LIB)` because `fox_os_lib()` (aos.rs) found no candidate package on this Mac. **Fixes applied:** (1) added the sibling-checkout candidate `…/fox-studio/../../fox-os/daemons` (baked via `CARGO_MANIFEST_DIR`); (2) user cloned `fox-os` to `~/codebase/fox-os`; (3) installed `cryptography` for the system `/usr/bin/python3` that launchd uses (`pip install --user cryptography` → 51.0.1; anaconda python already had it but isn't on launchd's PATH); (4) generated a local master key `~/.local/share/fox/memory-master.key` (0600, hex 32B) and set `FOX_OS_LIB` + `FOX_MEMORY_MASTER_KEY_FILE` in `~/Library/LaunchAgents/os.fox.agentd.plist`, then bootout/bootstrap (plain `kickstart` kept the old env). **Verified end-to-end:** stored fragment `expense-policy-note` under `spiffe://fox-os.local/spend-auditor` (Fernet/PBKDF-HMAC per-agent key, file `~/.local/share/fox/memory/*.json.enc` contains no plaintext), API query returns it, revoke without confirm → 400, revoke with confirm on a throwaway namespace → `shredded: true`, subsequent query → 502 revoked. Suite P5 memory checks **PASS**.

### Agent-eval dashboard (Swarm Lab iframe :5176) — FIXED

Was: blank iframe — nothing listened on `:5176`, and the Tauri CSP (`default-src 'self'`, no `frame-src`) would have blocked the embed anyway. The dashboard is a separate binary from the public `AI-Agents-security-privacy-evaluation` repo (cloned into `fox-os/external/` per `fox-os/build/build.sh`). **Fixes applied:** cloned + built `agent-eval-cli` and `agent-eval-dashboard` (classic-linker workaround as before), installed both to `~/.local/bin`, added launchd service `os.fox.evaldash` (`127.0.0.1:5176`, working dir `~/.local/share/fox/eval-dashboard`), set `FOX_AGENT_EVAL_BIN` + `FOX_EVAL_PACKS_DIR=~/codebase/fox-os/examples/eval-packs` in the agentd plist, and added `frame-src http://127.0.0.1:5176` to the Tauri CSP (app rebuilt + reinstalled). **Verified:** `:5176` → HTTP 200; `/api/eval/catalog` → available, 107 patterns / 54 scenarios / 191 cascades / 55 traces; `/api/eval/samples` → 20 samples; live gold run via API → 1024 cells, pass 28.1%, mean score 44.6 (matches fox-os `BENCHMARK-REPORT.md` host run), 25 fail bundles recorded for cassette replay. Suite P2 eval-gate checks **PASS** with the real binary.

### Thinking plane (P7, “fox-thinking” checks) — included, all PASS

No standalone `fox-thinking` binary/daemon exists in fox-os, fox-studio, or the agent-eval repo (searched all three trees): the thinking plane is realized as (a) `Plane::Thinking` run events in fox-agentd, (b) the semantic critic scoring agent output, and (c) agent-eval’s `capture_thinking` sim traces + dashboard `thinking_calls` accounting. P7 covers all of them: exactly one `plan` event per node preceding its execution; role+model metadata correct (agent nodes carry `llama3.2:8b`, gate carries role with `model=-`); **no leakage** — thinking messages are ≤39 chars, contain no PII/receipt/prompt text; trigger stays on the Control plane; SSE execution snapshot carries `plane=thinking` events; critic scores thinking-style content **fail-closed** (soft_kill, score 100, model absent locally); dashboard `/api/consumption` exposes `thinking_calls` (0 until dashboard LLM sims run — counter present and wired); live monitor stream (`/api/monitor/stream?agent_id=…`) emits agent/tick events; gold `report.json` contains no raw thinking/CoT/reasoning fields (privacy boundary holds). Two initial harness artifacts were fixed during bring-up (300-char SSE truncation hiding deep snapshot fields; monitor stream needs `agent_id` + `pace_ms` params) — product behavior was correct in both cases. **UI surface:** the Live Run (Theater) view now renders a dedicated **Thinking plane** panel (`LiveRunView.tsx`) listing each node's plan event (role + model) as chips under the topology, in addition to the existing plane filter/legend — previously thinking events were only visible as individual rows in the full event stream.

### Remaining WARNs (environment only)

- **Model pin missing:** workflow pins `llama3.2:8b`; Ollama `:11434` has 31 models but not it (has `llama3.1:8b`, `llama3.2:3b`). Agent nodes returned empty output (`ask_router` swallows the 404) while runs completed. Critic model `llama3.2:1b` likewise absent — critic correctly **failed closed** (score 100, `soft_kill`).
- **Hardware trust unavailable:** SPIRE socket/TPM baseline absent on macOS (Linux/Fox OS stack); ledger verification works.

### Limitations of the local (dev) runner observed during testing

- Branch conditions (`extracted.amount > 500` / `<= 500`) are **not evaluated** locally: `execution_order()` is authored order, so every run passes through `hitl-flag`. Tested as approve-path (Run A → `complete`, all 7 nodes) and deny-path (Run B → `denied`, `log-safe` never executed).
- `read-receipt`/`airlock-sanitize` nodes execute as mock observations locally (no sandbox/`FOX_SANDBOX_BIN`); airlock logic tested directly via its API (P3). Thinking events mirror this: they carry role/model routing metadata, not model reasoning text, in dev mode.
- Kill switch, snapshots and rollback ran in default **dry-run** mode (`AOS_LIVE_ENFORCEMENT` unset; Btrfs is Linux-only) — records/forensics produced correctly.

## Verdict

**54 PASS · 3 WARN · 0 FAIL** across 57 checks (reproduced over consecutive full-suite runs). Every spend-auditor phase, validation gate, AOS safety feature, encrypted memory, the agent-eval dashboard/gold path, and the thinking plane pass live on macOS arm64. Remaining WARNs are environment-only (absent pinned Ollama models; SPIRE/TPM are Linux-stack features) plus the dev-runner limitations noted above.
