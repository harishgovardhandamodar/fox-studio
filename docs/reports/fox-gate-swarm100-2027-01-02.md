---
title: "100 Agents Through the Gate — Fox Gate Verified-Traffic Swarm Test Report"
subtitle: "Fox Studio · fox-gate-edge deployment validation · 2 January 2027"
date: "2027-01-02"
---

# 100 Agents Through the Gate

## Fox Gate verified-traffic swarm test — plan, execution, and findings

| | |
|---|---|
| **Date** | 2 January 2027 (run executed 00:52–00:53 local) |
| **System under test** | Fox Studio control plane (`fox-agentd`), egress mediation proxy, `fox-gate-edge` native edge proxy (`:8080`), docs upstream (`:8081`) |
| **Run ID** | `5cddaa8a-f0f4-4534-863c-ce1442edd539` (`swarm-100-gate-routed`) |
| **Scenario** | 100-subagent prior-art sweep; 98 tool-use nodes fetch through proxy → edge → upstream |
| **Outcome** | **Complete — 100/100 subagents, +98 VERIFIED_AGENT edge events** |
| **Operator posture** | HIC `bounded_autonomy`, 3 trusted operators, 0 pending approvals, Signed Freeze armed |

### Executive summary

We deployed `fox-gate-edge` — a native edge proxy built on the `fox-gate`
verifier crate — as a launchd service in front of a local origin, pointed
its telemetry at `fox-agentd`, and then ran a 100-agent swarm whose every
tool-use node transits the full governed path: **sandbox → egress mediation
proxy → fox-gate edge → upstream**.

The swarm completed **100/100 subagents in 8.7 s**. Every one of the 98
HTTP-fetching nodes was attested by the mediation proxy
(`fox.os/attestation/v1`, Ed25519-signed, host-bound, 60 s TTL), verified
by fox-gate, forwarded, and recorded — the Den Fox Gate panel moved from
**24 → 122 edge events** with **VERIFIED_AGENT 6 → 104**. No bot traffic
was forwarded, no policy gate misfired, and no human approval was required
or requested: machine traffic was gated by machines, while the human
retained — and did not need to touch — the signed override plane
(Human-in-Control).

This report explains the plan, the gating stack that handled the run,
what actually happened, and the two earlier failures that taught us why
the first (unrouted) 100-agent run left the gate panel at zero.

![Request path: swarm → sandbox → egress proxy (policy + attestation) → fox-gate edge → upstream, with telemetry feedback to the Den panel and the Human-in-Control plane alongside.](assets/fox-gate-swarm100-architecture.svg)

## 1. Test plan

### 1.1 Objective

Prove, end to end on a local-first stack, that:

1. a 100-agent swarm can execute under Fox Studio governance;
2. its outbound HTTP traffic can be **cryptographically attributed** — each
   request signed by the mediation proxy and verified at the edge;
3. legitimate agent traffic is classified `VERIFIED_AGENT`, forwarded, and
   **counted live** in the Den attribution panel;
4. unattested automation (curl/headless) is still blocked at the same edge;
5. all of this happens under policy gates and the Human-in-Control (HIC)
   plane without operator intervention being required for routine traffic.

### 1.2 Scenario design — `swarm-100-gate-routed`

A prior-art literature sweep (the same shape as the earlier
`swarm-100-prior-art-sweep`, re-plumbed for the gate):

| Layer | Nodes | Type | Gate transit |
|---|---|---|---|
| Lead coordinator | 1 | LLM agent (`llama3.1:8b`) | Router-direct (local) |
| Cluster leads | 8 | tool-use (curl) | proxy → edge → upstream |
| Workers (10/cluster) | 80 | tool-use (curl) | proxy → edge → upstream |
| Synthesizers | 8 | tool-use (curl) | proxy → edge → upstream |
| Critic auditor | 1 | tool-use (curl) | proxy → edge → upstream |
| Reporter | 1 | LLM agent (`llama3.1:8b`) | Router-direct (local) |
| Ledger scribe | 1 | tool-use (curl) | proxy → edge → upstream |
| **Total subagents** | **100** | | **98 attested transits** |

Clusters: dense retrieval, reranker-guided search, vector feedback, prior
papers, reproducibility audit, benchmark replication, patent prior art,
DICE attestation. Each tool-use node fetches a distinct `docs/` file
through the edge and folds a varied-length excerpt into its output —
real content, real token variance, no mocked HTTP.

Edges form the sweep tree: `trigger → lead → leads → workers →
synthesizers → critic → reporter → scribe` (178 edges).

### 1.3 Pass criteria

- Run reaches `complete` with 100/100 subagent outputs.
- Gate telemetry grows by exactly the number of curl nodes (98), all
  `VERIFIED_AGENT`, attributed to the run's SPIFFE identity.
- A direct (unattested) curl/headless request to the same edge is `403`.
- Den Fox Gate panel reflects the new totals without a restart.

## 2. Architecture

Five hops per request, plus a telemetry side-channel (see illustration):

1. **Swarm nodes** run inside the macOS sandbox (`sandbox-exec`). Network
   egress is denied by default; mediated nodes may reach **loopback only**
   — exactly where the proxy and edge listen.
2. **Egress mediation proxy** (in `fox-agentd`) receives the request with
   an ephemeral per-run bearer token (`fox-eph-*`). It applies the run's
   egress policy, inspects the body with the Prompt Airlock, scrubs the
   dummy credential, and — for rules with `attest: true` — signs a
   `fox.os/attestation/v1` attestation (Ed25519; SPIFFE identity, operator
   class, policy digest, receipt/run reference, target host, 60 s TTL).
3. **fox-gate edge** (`:8080`) verifies the signature against trusted keys
   (fetched from agentd's egress status, refreshed every 5 min), checks
   expiry and host binding, and classifies: valid attestation →
   `VERIFIED_AGENT`; browser posture → `HUMAN`; unattested automation
   scoring ≥ threshold → `UNVERIFIED_BOT` (403, not forwarded).
4. **Upstream origin** (`:8081`, local docs server) receives the verified
   request — attestation header included — and returns content.
5. **Telemetry**: every decision is POSTed to
   `/api/gate/telemetry`, kept in a 150-event ring, streamed over
   `/sse/gate`, and rendered live in the Den panel. Decisions are also
   ledger-linked via the run receipt.

LLM nodes (lead/reporter) deliberately bypass this path: they call the
local model router directly, which is the designed route for inference
traffic; the gate governs *tool-use* egress. (See §7 for why the earlier
unrouted swarm therefore left the panel at zero.)

### 2.1 Plane architecture

Fox Studio separates concerns into five planes; this experiment touched
all of them:

![Plane architecture: Human/HIC lane (operator UI, signed approvals, autonomy tiers, Signed Freeze) over Control lane (runner+validator, egress hub, gate telemetry ingest, ledger+receipts), Thinking lane (plan events, model routing, council), Action lane (sandboxed nodes, mediation transit, fox-gate edge, rogue attempts), and Observation lane (event stream, usage aggregator, Den panels, receipt verify).](assets/swarm100-plane-architecture.svg)

- **Human / HIC plane** — operator UI, signed approvals, autonomy
  tiers, Signed Freeze (§4). Gates authority, never packets.
- **Control plane** — `fox-agentd`: formal validator, runner (loop
  detector, circuit breakers), egress hub (default-deny policy,
  Prompt Airlock, grants, attestation signer), gate telemetry ingest
  + SSE, hash-chain ledger and signed receipts.
- **Thinking plane** — per-node `plan` events with role + model
  routing; local Ollama router; council deliberation (chair + seats).
- **Action plane** — sandboxed execution, mediation transit with
  per-request attestation, fox-gate edge verify/block, upstream.
- **Observation plane** — run-event stream, usage aggregator, Theater
  replay, Den panels, offline receipt verification. A node's life
  reads plan (thinking) → execute (action) → output (observation) →
  receipt (control).

### 2.2 Swarm topology

The 100-agent skeleton (rendered from the workflow as executed in the
follow-up rogue campaign, whose topology is identical except for rogue
node commands — see the campaign report):

![Grouped topology: trigger → lead-coordinator → 8 cluster rows (lead, 10 workers, synthesizer each) → critic-audit → reporter-final → scribe-ledger.](assets/swarm100-topology-grouped.svg)

![Full topology: all 100 subagents by BFS layer with edges.](assets/swarm100-topology-full.svg)

Execution order is declaration order; edges encode the sweep tree the
validator checked for trigger reachability before the run started.

## 3. Policy gating — how the run was handled

Five independent gates touched this run. All are fail-closed; the run
passed each without a denial.

### 3.1 Formal workflow validator

Before execution, the workflow is structurally validated: unique node
IDs, known edge endpoints, and **trigger reachability** — every node must
be reachable from `trigger`. (An early draft of this swarm failed exactly
here until the `trigger → lead-coordinator` root edge was added; the
validator's error list named all 100 unreachable nodes.)

### 3.2 Egress policy (default-deny)

The run's egress policy is a single-rule allowlist — everything else is
denied by the proxy before any byte leaves the machine:

```json
{
  "default_action": "deny",
  "egress_rules": [{
    "host": "127.0.0.1",
    "methods": ["GET"],
    "path_prefixes": ["/"],
    "airlock_inspect": true,
    "attest": true
  }]
}
```

Per request, the proxy checks: grant token valid for this run → rule
matches (host/method/path) → body size cap → Prompt Airlock inspection
(injection/credential-leak patterns) → robots/llms etiquette (when
enabled) → per-domain rate cap (when configured) → **attestation signing
(fail-closed)** → forward. The Usage view makes the mediation itself
visible as a synthetic `egress-proxy` node (7.0k est. tokens, 4.4 s of
the 8.7 s wall time — see §5 screenshot).

### 3.3 Sandbox confinement

Command nodes execute under `sandbox-exec` with writes confined to
declared paths and network egress denied except to the loopback
mediation proxy when the run holds an egress grant. A node therefore
*cannot* bypass the proxy to reach the edge — or anything else —
directly. This is what makes attestation meaningful: the only road out
of the sandbox is the road that signs.

### 3.4 Attestation verification at the edge

`fox-gate` verifies `x-fox-agent-attestation` tokens
cryptographically: Ed25519 signature against trusted keys (key-ID routed),
`exp` in the future, and `target_host` equal to the request's Host
(anti-replay across sites). Any failure — invalid, expired, wrong host,
tampered — classifies as `UNVERIFIED_BOT` with score 95 and is blocked.
Unattested requests fall back to headless/automation scoring (UA and
client-hint signals); score ≥ 60 blocks. The pre-deployment E2E suite
(`tests/test_fox_gate_edge.py`, 17/17) exercised every branch: valid
autonomous-swarm and human-delegated claims, expired, wrong-host, and
tampered signatures, browser, curl, and headless traffic.

### 3.5 Runtime safety gates

- **Loop detector**: three byte-identical node outputs abort the run.
  (It fired on an earlier DGX test when a dead router made every LLM
  node return the same mock string — see §7. Here all 98 curl outputs
  differ by construction.)
- **Circuit breakers**: per-node/per-workflow failure streaks open
  breakers that fail the run closed until half-open probes succeed.
- **Budget/wallet hooks**: token burn is estimated per event (chars/4,
  the same estimator used for wallet charging) and surfaced live.

## 4. Human-in-Control

Policy gates above constrain *machines*. Human-in-Control (HIC)
constrains *authority* — the operator plane that sits over the whole
system:

- **Signed approvals.** Gated actions (tool writes, wallet signing,
  autonomy changes) raise approval challenges that only an enrolled
  operator can decide, by signing the canonical
  `fox.os/hic/v1` payload with a hardware-backed key (Touch ID /
  WebAuthn; software Ed25519 fallback). Silence is never consent:
  challenges time out to denial.
- **Autonomy tiers.** Runs execute under a tier
  (Supervised ↔ Bounded Autonomy ↔ Guardrailed). Tier changes themselves
  require a signed operator attestation and are recorded in the
  append-only hash-chain ledger.
- **Signed Freeze.** The status-bar override is an attested gravity
  kill: a signed emergency action that halts the fleet, recorded with
  the same receipt machinery as approvals. It is armed at all times —
  in every screenshot of this run the HIC bar reads
  `0 active · bounded_autonomy · 3 trusted operators` with
  **Signed Freeze** one click away.
- **Receipts.** Every run closes with a signed governance receipt
  (egress metrics, airlock actions, critic verdicts, and — when they
  occur — the human attestations themselves), verifiable offline.

**Posture during this run:** the operator launched and monitored the
swarm from the Den; **0 approvals were pending and none were raised** —
routine, pre-authorized egress under a deny-by-default policy needs no
human decision. That is the design intent: humans gate *authority
changes and irreversible actions*; machines gate *traffic*. The freeze
button was never needed, but its presence — and the fact that using it
would itself be signed and ledgered — is what makes unattended
100-agent execution acceptable.

## 5. Execution and results

| Metric | Value |
|---|---|
| Run | `5cddaa8a…` `swarm-100-gate-routed` — **complete** |
| Subagents with output | **100 / 100** (402 events incl. trigger/run bookends) |
| Wall time | 8.7 s (of which mediation ≈ 4.4 s) |
| Est. token burn | 21,807 (tool-use 21.6k · LLM nodes ≈ 0.1k) |
| Gate transits | **98 requests** via proxy → edge → upstream |
| Gate telemetry | 24 → **122 events** (Human 4 · **Attested Agents 6 → 104** · Bots 14) |
| Denied / blocked in run | 0 |
| HIC approvals raised | 0 pending (freeze armed, unused) |

![Usage & Swarms panel for the gate-routed run: 101-branch circuit, expanded node rows with waveforms; the synthetic egress-proxy node (7.04k tokens) makes mediation overhead visible.](assets/usage-gate-swarm100.png)

![Den Fox Gate panel after the run: 122 edge events, Attested Agents 104 (85%), rows attributed to swarm-100-gate-routed with fetched paths.](assets/den-gate-panel.png)

Reading the Den panel: the green/amber/red proportions are recomputed
live from the telemetry ring (last 150 decisions). The swarm's 98
transits dominate the window — by design; the 14 bot rows are the
pre-deployment negative tests (curl/headless/expired/tampered) that
never reached the upstream.

## 6. What the gates did, step by step

1. Operator starts the run from the Canvas/Den; HIC tier
   `bounded_autonomy` is active; no approval challenge is raised because
   the workflow's egress policy is pre-authorized by the operator who
   authored it.
2. Validator confirms 100 nodes / 178 edges, all trigger-reachable.
3. Runner issues an ephemeral egress grant (dummy bearer) bound to the
   run + SPIFFE identity; sandbox profiles for command nodes allow
   loopback proxy access only.
4. Each curl node sends with the dummy token; the proxy admits only
   `GET 127.0.0.1/*`, airlocks (no-op for GET), signs a fresh
   attestation per request, and forwards to the edge.
5. fox-gate verifies 98/98 signatures (host `127.0.0.1`, within TTL),
   classifies `VERIFIED_AGENT`, forwards to the docs origin, and emits
   telemetry attributed `swarm · swarm-100-gate-routed`.
6. LLM lead/reporter complete via the local router; the critic and
   scribe close the loop. Run receipt seals egress metrics
   (`egress_allowed = 98`) into the ledger.
7. Den panel updates live over `/sse/gate`; Usage panel shows the
   circuit, waveforms, and the mediation node's overhead. Operator
   takes no action — none was required.

## 7. Anomalies encountered on the way (and lessons)

1. **The unrouted swarm (panel stayed at zero).** The first 100-agent
   run used local `grep` workers inside the sandbox and router-direct
   LLM calls. By construction *no* request crossed the edge, so the
   gate panel correctly showed nothing. Diagnosis: gate events are
   produced only by edge classifications (telemetry POSTs or the Fox Lab
   audit), never by workflow events — egress *traffic* counters and
   gate *classification* counters are different systems. The fix was
   architectural, not cosmetic: route the swarm through mediation
   (this run).
2. **Direct-LAN router denial (earlier DGX test).** Pointing agentd's
   router straight at a LAN host failed instantly — macOS Local Network
   privacy denies the replaced binary LAN egress — and identical mock
   fallbacks tripped the loop detector (run denied at 20/23). Lesson
   baked into the runbooks: loopback mediation is the sanctioned path;
   a terminal-launched forwarder bridges to LAN models.
3. **401 on Signed Freeze (operator education).** Clicking the freeze
   override before pasting the agentd token into the UI produced
   `401 /api/hic/override`. The server message names the remedy
   ("paste it in the sidebar footer"); the freeze simply did not
   execute. Fail-closed, loudly explained — the desired behavior for a
   gravity kill.

## 8. Reproduce

```bash
cargo build -p fox-gate-edge
./scripts/install-fox-gate-edge.sh          # launchd: edge :8080 + upstream :8081
python3 tests/test_fox_gate_edge.py         # 17/17 edge-classification checks
python3 scripts/run_swarm100_gate.py        # this run: 100 agents, +98 gate events
python3 scripts/run_swarm100.py             # contrast: unrouted swarm (panel unchanged)
```

Open the Den → *Fox Gate · Verified Traffic & Agent Attribution* to watch
counts move; open Usage & Swarms to inspect the circuit per node
(hover/click any pad).

## 9. Limitations & next steps

- **Loopback-only origin.** The test edge fronts a local docs server;
  production deployment puts fox-gate (native or WASM worker) in front
  of real origins, with the same telemetry contract.
- **In-memory telemetry ring (150).** A 100-agent run nearly fills the
  visible window; larger fleets roll history off. Persisting gate
  events to the ledger-backed store is the obvious follow-up.
- **Rate caps & etiquette** are implemented in the proxy
  (robots/llms.txt cache, per-domain caps) but were not stressed here —
  the natural next test is a 100-agent run against an external origin
  with caps set to bite.
- **LLM inference traffic** intentionally bypasses the gate (router
  route). Attesting inference calls through the same proxy is possible
  via egress rules for HTTPS providers and is left as an exercise for
  WAN-enabled deployments.

---

*Artifacts: `scripts/run_swarm100_gate.py` · `examples/workflows/swarm-100-gate-routed.yaml` · `tests/test_fox_gate_edge.py` · `docs/reports/assets/` (this report's figures) · run `5cddaa8a-f0f4-4534-863c-ce1442edd539` · gate session persisted in agentd state.*
