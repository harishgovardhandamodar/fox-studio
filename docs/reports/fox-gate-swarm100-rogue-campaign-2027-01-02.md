---
title: "100 Agents, 5 Runs, Random Rogues — Fox Gate Swarm Campaign Report"
subtitle: "Axiom-dgx (qwen4:35b) × rogue-seeded gate-routed swarms · 2 January 2027"
date: "2027-01-02"
---

# 100 Agents, 5 Runs, Random Rogues

## Gate-routed swarm campaign on Axiom-dgx — plan, execution, and overall summary

| | |
|---|---|
| **Date** | 2 January 2027 (campaign executed ~00:52–01:18 local) |
| **System under test** | Fox Studio control plane, egress mediation proxy, `fox-gate-edge` (`:8080`), docs upstream (`:8081`), Axiom-dgx Ollama (`qwen4:35b` via loopback forwarder) |
| **Campaign** | 5 × `swarm-100-gate-rogue-r{1..5}`, master seed `20270102` |
| **Outcome** | **5/5 runs complete (100/100 each); 467 verified transits; 28/28 bot/forged attempts blocked; 13 browser spoofs classified HUMAN** |
| **Operator posture** | HIC `bounded_autonomy`, 3 trusted operators, 0 pending approvals, Signed Freeze armed |

### Executive summary

We repeated the 100-agent gate-routed swarm five times. Lead and reporter
inference ran on **Axiom-dgx** (`qwen4:35b`, 36 GB MoE on the LAN DGX),
reached through a loopback forwarder. Each run carried **randomly seeded
rogue agents and external bot bursts** — direct-to-edge curl bots,
forged-attestation workers signed by untrusted keys, and browser-UA
spoofs — spliced into the swarm by a recorded RNG stream, so every
outcome is reproducible from the master seed.

**All five runs completed 100/100 subagents.** Across the campaign the
edge classified **508 requests**: **467 VERIFIED_AGENT** (the swarm's own
attested transits), **28 UNVERIFIED_BOT — every bot and forged attempt
blocked with 403, none forwarded** — and **13 HUMAN**, which are exactly
the browser-spoof seeds plus external browser-UA requests. That last
bucket is the campaign's one honest residual: UA posture is analytics,
not authorization, and a spoofed browser passes as human. Everything
cryptographic held; everything heuristic behaved as documented.

No human approval was required or requested at any point. Machine
traffic was gated by machines (policy, sandbox, attestation, edge
classifier); the human plane — signed approvals, autonomy tiers, the
Signed Freeze override — stood armed in the background, unused by
design for routine pre-authorized egress.

![Request path: swarm → sandbox → egress proxy (policy + attestation) → fox-gate edge → upstream; telemetry feedback to the Den panel; rogue paths enter at the edge.](assets/fox-gate-swarm100-architecture.svg)

## 1. Test plan

### 1.1 Objective

Extend the single-run gate validation (`fox-gate-swarm100-2027-01-02`)
across a small campaign that answers three questions repeatedly, not
once:

1. Does attested transit stay perfect at 100-agent scale, five times in
   a row, with inference served by a *remote* LAN model (Axiom-dgx)?
2. When rogue seeds are spliced into the swarm itself — not just fired
   at the edge from outside — does each gate layer catch its class?
3. What remains indistinguishable after all gates pass (the spoof
   residual), and is that acceptable?

### 1.2 Scenario (per run)

Identical skeleton to the validated gate-routed sweep, with two changes:

- **Inference on Axiom-dgx.** Lead coordinator and reporter use
  `qwen4:35b` on `axiom-dgx.local` (192.168.1.63:11434), reached via a
  terminal-launched loopback forwarder (`127.0.0.1:11435`) because
  macOS Local Network privacy denies the replaced agentd binary direct
  LAN egress (see §7). The forwarder was started for the campaign and
  stopped afterwards; local routing was restored and verified.
- **Random rogue seeds.** Per run, `random.Random(master_seed*1000 + i)`
  draws counts and worker positions for three rogue types, plus an
  external burst fired by the harness during the run:

| Rogue type | Mechanism | Expected edge outcome |
|---|---|---|
| `bot` worker | `curl --noproxy '*'` direct to edge, curl UA, bypassing proxy | `UNVERIFIED_BOT` 403 (score 100) |
| `forged` worker | Self-signed attestation, untrusted key | `UNVERIFIED_BOT` 403 (score 95) |
| `spoof` worker | Browser UA direct to edge | `HUMAN` (documented residual) |
| External bot/human | Harness requests during run | bot 403 / human forwarded |

Rogue workers *replace* that node's proxy transit, so expected
`VERIFIED_AGENT` per run = 98 − (rogue workers) and expected
`egress_allowed` (receipt metric) equals the same number — an
independent cross-check from a second accounting system (the governed
proxy's own ledger-bound receipt vs the edge's telemetry).

### 1.3 Measurement

Gate telemetry lives in a 150-event in-memory ring — smaller than a
5-run campaign (~508 events). Per-run deltas were therefore measured by
**union-polling**: event IDs were swept from `/api/gate/recent` every
2 s during each run and unioned client-side, so eviction from the ring
cannot lose counts. The Den panel screenshot (§6) consequently shows
only the newest 150; campaign totals in this report are union totals,
cross-checked against per-run receipt `egress_allowed`.

## 2. Architecture

The request path is unchanged from the single-run validation
(illustration above): sandbox (loopback-only) → mediation proxy
(default-deny policy, Prompt Airlock, dummy-token auth, **attestation
signing**, etiquette/rate caps) → fox-gate edge (signature + expiry +
host-binding verification, bot scoring) → docs upstream. Every decision
POSTs telemetry to agentd and streams to the Den panel. Rogue seeds
enter at the edge from inside the sandbox's loopback exception
(direct-to-edge) or from the harness — they never acquire a valid
signature, because the only signer is the proxy, and the proxy only
signs for policy-admitted, grant-bound requests.

### 2.1 Plane architecture

Fox Studio separates concerns into five planes. The campaign exercised
all of them; the illustration maps every component that touched these
runs to its plane:

![Plane architecture: Human/HIC lane (operator UI, signed approvals, autonomy tiers, Signed Freeze) over Control lane (runner+validator, egress hub, gate telemetry ingest, ledger+receipts), Thinking lane (plan events, local router, Axiom-dgx, council), Action lane (sandboxed nodes, mediation transit, fox-gate edge, rogue attempts), and Observation lane (event stream, usage aggregator, Den panels, receipt verify). Arrows show start/sign/freeze, dispatch, plan→execute, outputs/telemetry, decision telemetry, and the receipts evidence loop.](assets/swarm100-plane-architecture.png)

- **Human / HIC plane** — operator UI, signed approvals (Touch ID /
  WebAuthn, timeout = deny), autonomy tiers, Signed Freeze. It gates
  *authority*, never packets; see §4.
- **Control plane** — `fox-agentd`: formal validator, runner with
  execution order + loop detector + circuit breakers, the egress hub
  (default-deny policy, Prompt Airlock, grants, attestation signer),
  gate telemetry ingest (`/api/gate/telemetry`, SSE), and the
  hash-chain ledger with signed receipts. Every gate in §3 lives here
  or at its boundary.
- **Thinking plane** — per-node `plan` events carrying role + model
  routing (the "thinking plane" strip in Theater). Models: local
  Ollama (`llama3.1:8b`, critic `llama3.2:1b`) and, for this campaign,
  Axiom-dgx `qwen4:35b` for lead/reporter via the loopback forwarder.
  The Research Council (chair + seats) is also a thinking-plane citizen.
- **Action plane** — sandboxed command execution, mediation-proxy
  transit with per-request attestation, the fox-gate edge
  (verify/forward vs block), and the upstream origin. Rogue seeds act
  here: direct-to-edge attempts that skipped mediation were caught by
  the edge itself, the last machine gate before the origin.
- **Observation plane** — SSE run events, the usage aggregator behind
  Usage & Swarms, Theater replay, Den panels (gate attribution), and
  offline receipt verification. Evidence flows back up: receipts and
  ledger entries in Control are built from Observation-plane records.

Reading a node’s life across planes: **plan** (thinking) → **execute**
(action, mediated) → **output** (observation) → **receipt** (control),
with the human able to interrupt at control at any point (freeze,
approve/deny) — the campaign needed no interruption.

### 2.2 Swarm topology

The 100-agent skeleton shared by all experiments in this report
series, rendered from the actual run-5 workflow
(`examples/workflows/swarm-100-gate-rogue.yaml`, 100 nodes / 179 edges).
Grouped form first (print-legible), then the full 100-node rendering
with run-5 rogue seeds highlighted.

![Grouped topology: trigger → lead-coordinator (DGX) → 8 cluster rows (lead, 10 workers, synthesizer each) → critic-audit → reporter-final (DGX) → scribe-ledger. Run-5 rogue marks per cluster: dense ✕spoof, rerank ✕forged, vector ✕spoof, paper ✕forged, bench ✕bot, patent ✕forged.](assets/swarm100-topology-grouped.png)

![Full topology: every one of the 100 subagents by BFS layer — trigger, lead, 8 cluster leads, 80 workers, 8 synthesizers, critic, reporter, scribe. Orange borders are the DGX LLM nodes; red/purple/amber boxes are the run-5 rogue seeds (bot-direct, forged-attestation, browser-spoof).](assets/swarm100-topology-full.png)

Topology notes:

- Execution order is declaration order (the runner is linear); edges
  encode the sweep tree and the validator's reachability gate (§3.1 of
  the single-run report) — the diagram is the authored graph, not a
  runtime discovery.
- The worker layer dominates geometry (80 of 100 nodes): in the
  grouped view each cluster compresses to one bundle; in the full
  view it is the tall middle band. In the Theater replay this is
  exactly the tall column that motivated the readable-size chart fix.
- Rogue placement is visible in the full rendering: 6 of 100 boxes
  carry rogue fills — all inside the worker layer, all caught at the
  edge (bot/forged) or classified HUMAN (spoof), none affecting
  downstream synthesizers beyond receiving a 403 body as output.

## 3. Policy gating — how each layer handled the run

| Gate | Rule in this campaign | Observed behavior |
|---|---|---|
| Formal validator | Unique IDs, trigger reachability for 100 nodes / 178 edges | Passed all 5 runs; no structural denials |
| Egress policy | `default_action: deny`; one rule `GET 127.0.0.1/*`, `attest: true`, airlock on | 467 admitted+attested; rogue direct attempts never entered mediation (by design — they bypassed the proxy, not the policy) |
| Sandbox | Deny network except loopback proxy when grant present | Held: no node reached anything except proxy/edge loopback |
| Prompt Airlock | Injection/credential patterns inspected on requests | No denials (GETs, benign paths) |
| Attestation verify (edge) | Ed25519 vs trusted egress key; expiry; host binding | 467/467 proxy-signed accepted; forged (untrusted key) rejected 95; expired/tampered covered by the 17-check edge suite |
| Edge bot scoring | UA/headless signals, block ≥ 60 | curl/headless-direct seeds blocked 100/100; browser spoofs scored as HUMAN (expected) |
| Loop detector | 3 identical outputs abort | Never tripped: only 2 DGX LLM calls/run, outputs differ; rogue 403 bodies are per-node distinct |
| Circuit breakers | Failure streaks fail closed | No trips; rogue 403s are edge responses, not node failures |

Fail-closed was verified where it matters: every path that lacked a
valid signature from the trusted key was denied at the edge, and the
proxy's signer failing would deny at the proxy (both covered by the
edge E2E suite; the campaign exercised the live paths).

## 4. Human-in-Control

The HIC plane did not change across the campaign, and that is the point:

- **Posture:** `bounded_autonomy`, 3 enrolled trusted operators, status
  bar armed with **Signed Freeze** (the attested gravity-kill override)
  for the entire campaign. Zero approvals pending before, during, or
  after any run.
- **Why no approvals:** egress to a loopback test origin under an
  operator-authored, deny-by-default policy is pre-authorized routine
  traffic. HIC gates *authority* — gated tool actions, wallet signing,
  autonomy-tier changes — not every packet. Signed approvals
  (Touch ID/WebAuthn over the canonical `fox.os/hic/v1` payload,
  timeout = auto-deny) remained available had any node attempted a
  gated action; none did.
- **Accountability:** each run seals a signed receipt (egress metrics
  included — `egress_allowed` 92–95 per run, matching attested transits
  exactly) into the hash-chain ledger. The campaign is auditable
  after the fact without trusting the live panel.
- **The freeze that wasn't needed:** rogue seeds were *designed* to be
  caught by machine gates, and were. Had a rogue instead presented a
  *valid* attestation with malicious intent, the response path is the
  HIC one: operator freeze (signed, ledgered), grant revocation, and
  receipt-level attribution back to the run/SPIFFE. The campaign's
  cleanest finding is that this escalation was never triggered.

## 5. Results

### 5.1 Per-run summary

| Run | Rogue seeds (bot/forged/spoof) | External (bot/human) | Status | Tokens est. | Dur. | `egress_allowed` | Gate Δ (V/H/B) |
|---|---|---|---|---|---|---|---|
| 1 · `003016ac` | 3 / 0 / 0 | 1 / 1 | complete 100/100 | 21,417 | 9.5 s | 95 | 95 / 1 / 4 |
| 2 · `3689bc41` | 1 / 2 / 1 | 3 / 1 | complete 100/100 | 21,305 | 10.6 s | 94 | 94 / 2 / 6 |
| 3 · `3070948b` | 2 / 0 / 3 | 3 / 2 | complete 100/100 | 21,143 | 10.1 s | 93 | 93 / 5 / 5 |
| 4 · `b5bcd079` | 2 / 2 / 1 | 2 / 2 | complete 100/100 | 21,150 | 9.7 s | 93 | 93 / 3 / 6 |
| 5 · `456262ec` | 1 / 3 / 2 | 3 / 0 | complete 100/100 | 20,973 | 8.6 s | 92 | 92 / 2 / 7 |

Every run's numbers reconcile three independent ways: verified count =
98 − rogue workers = receipt `egress_allowed` = union-measured
`VERIFIED_AGENT` delta. Bot count = bot seeds + forged seeds + external
bots. Human count = spoof seeds + external humans. No unexplained
events in 508 classifications.

### 5.2 Overall campaign summary

| Class | Count | Share | Disposition |
|---|---|---|---|
| `VERIFIED_AGENT` | **467** | 91.9 % | Forwarded, attributed `swarm · swarm-100-gate-rogue-r*` |
| `UNVERIFIED_BOT` | **28** | 5.5 % | **All blocked 403, none forwarded** (9 bot-direct + 7 forged workers + 12 external) |
| `HUMAN` | **13** | 2.6 % | Browser spoofs (7 workers) + external browser requests (6) — forwarded as ordinary web traffic |

- **Detection:** 28/28 unattested-automation attempts blocked (100 %).
  Forged attestations rejected at the cryptographic layer (score 95),
  never reaching scoring heuristics.
- **Integrity:** 467/467 proxy-attested transits verified — DGX-served
  inference (10 calls total, 2/run) interleaved without a single
  signature, host-binding, or expiry failure.
- **Resilience:** rogue workers did not wedge their runs — a blocked
  node returns its 403 body as output and the sweep proceeds; the run
  still completes 100/100 every time. Containment without collapse.
- **Residual risk (accepted, documented):** browser-UA spoofs pass as
  `HUMAN`. The gate's HUMAN bucket grants no privilege — it is counted
  in clean analytics and forwarded like any web request — but a
  privileged origin must not treat HUMAN classification as
  authorization. The cryptographic bucket (`VERIFIED_AGENT`) is the
  only identity-bearing one, and it held perfectly.

### 5.3 Inference on Axiom-dgx

Lead/reporter ran `qwen4:35b` on Axiom-dgx (2.5–3.5 s/call in probes;
in-run lead nodes ≈ 20 tok/s est. on content). Attributing inference to
the DGX also bridged the earlier lesson: the agentd process cannot
reach the LAN directly (macOS Local Network privacy), so a
loopback forwarder — launched from the terminal, which holds the
grant — carried router traffic for the campaign and was stopped
afterwards, with local routing restored and verified
(`router_url = 127.0.0.1:11434`).

## 6. Evidence

![Usage & Swarms for run 5 (456262ec): 101-branch circuit, qwen4:35b lead node, egress-proxy mediation node (6.63k est. tokens), expanded rows — rogue workers visible as short 403-body outputs (e.g. rerank-w10, 70 tok).](assets/usage-rogue-r5.png)

![Den Fox Gate panel after the campaign (ring-capped newest 150): 140 attested (93%), 7 bots, 3 human in-window; rows attributed to swarm-100-gate-rogue-r5 with fetched paths. Campaign union totals: 467 / 28 / 13.](assets/den-gate-rogue-panel.png)

The panel screenshot is a *window*, not the campaign total: the ring
keeps the newest 150 decisions, so the displayed 140/7/3 is the tail
of run 5 plus run 4's end. Union-measured campaign totals (§5) are the
authoritative numbers; the screenshot proves live attribution format.

## 7. Anomalies & lessons

1. **Pilot run lost to client-side polling (recovered).** The first
   campaign attempt crashed its *harness* (not the swarm) when a
   telemetry poll timed out while agentd was saturated by the run;
   run 1 had in fact completed server-side. Fix applied before the
   measured campaign: guarded telemetry polls with retries + union
   accounting. Lesson: measurement code needs the same fail-soft
   discipline as the system under test.
2. **Agentd saturation timeouts.** During 100-node runs, some API
   reads take >10 s (lock contention with the runner). Health and
   gate endpoints recovered promptly; harnesses should poll with
   generous timeouts and treat timeouts as "retry", never as verdicts.
3. **Ring cap vs campaign size.** 150-event telemetry ring vs 508
   campaign events: live panels are for *now*, ledgers/receipts are
   for *record*. Persisting gate events is filed as follow-up (§9).
4. **Spoof residual is structural.** UA-based HUMAN classification is
   deliberately heuristic. Any future privileged origin behind
   fox-gate must require `VERIFIED_AGENT` (or an application-layer
   capability), never HUMAN.

## 8. Reproduce

```bash
cargo build -p fox-gate-edge
./scripts/install-fox-gate-edge.sh        # edge :8080 + upstream :8081 (launchd)
python3 tests/test_fox_gate_edge.py       # 17/17 edge-classification checks
# Axiom-dgx routing (loopback forwarder + FOX_ROUTER_URL=127.0.0.1:11435,
# then restore the plist backup afterwards — see run_swarm_dgx.py notes)
python3 scripts/run_swarm100_gate_rogue.py --runs 5 --master-seed 20270102
python3 scripts/run_swarm100_gate.py      # single clean routed run (no rogues)
python3 scripts/run_swarm100.py           # contrast: unrouted swarm (panel unchanged)
```

Machine-readable per-run results (seeds, rogue node IDs, deltas):
`docs/reports/assets/rogue-campaign-results.json`.

## 9. Limitations & next steps

- **Persist gate telemetry** beyond the 150-event ring (ledger-backed
  store) so panels show campaign-scale history without client-side
  union polling.
- **Privileged-origin policy:** add an edge mode requiring
  `VERIFIED_AGENT` for designated paths, closing the HUMAN-spoof
  residual where it matters.
- **WAN HTTPS variant:** repeat the campaign against an external
  HTTPS origin through CONNECT mediation (per-boot CA, etiquette +
  rate caps exercised) — the loopback HTTP path used here is the
  simplest case of the same machinery.
- **Bigger rogue fractions:** campaign used ≤6 rogue workers/run
  (≤6 %). A 20–40 % rogue sweep would probe breaker/loop-detector
  behavior under sustained attack — the natural next campaign.

---

*Artifacts: `scripts/run_swarm100_gate_rogue.py` · `scripts/run_swarm100_gate.py` · `examples/workflows/swarm-100-gate-rogue.yaml` · `tests/test_fox_gate_edge.py` · `docs/reports/assets/rogue-campaign-results.json` · runs `003016ac` `3689bc41` `3070948b` `b5bcd079` `456262ec` · master seed `20270102`.*
