# Safety Stack & Circuit Breakers

Fox Studio's guardian stack. Everything is **fail-closed by default**:
when in doubt, the system denies, denies-by-default, or stops — never
silently allows.

## Audit ledger

Append-only SHA-256 hash chain. Entries store hash-only `action_hash`
values and scrubbed metadata — raw prompts and secrets can never be
stored. Startup verifies the chain and **fails closed on tampering**.

## Kill switch

Atomic, concurrent containment (network fence · process freeze/kill ·
capability revocation) with forensic snapshots. On macOS it runs the
dry-run driver (reports intended actions); live enforcement is Linux/Fox OS.

## Compute wallets

Per-agent token/step/CPU/memory budgets with atomic charging,
soft-kill on exhaustion, and priority preemption
(Orchestrator > Human > Swarm) that preserves remaining budget — a
runaway agent stops being able to spend, not just being asked to stop.

## Snapshots & rollback

Pre-execution CoW snapshots (Btrfs on Linux; dry-run elsewhere); rollback
quarantines the corrupt tree as evidence and swaps the clean clone in.

## Semantic circuit breaker (critic)

A loopback-only local critic scores agent output
(SoftKill ≥60 suspends wallets, HardKill ≥85 fires the kill switch).
On outage or malformed output it **fail-closes** — danger is assumed,
never waved through.

## Constitution enforcement

A workflow may carry `policy.constitution` principles. The runner compiles
them (critic fragment + tripwires + Z3 forbidden states via
`fox.constitution`) and evaluates **every node output**; a tripwire hit
emits `constitution_violation` and aborts the run as denied.

## Circuit breakers — rogue-agent suppression

Per-agent (`agent:<run_id>`), per-workflow (`workflow:<name>`), and global
breakers, fed by five signals:

| Signal | Source |
|---|---|
| Critic verdicts | soft/hard kills and warns record failures; allows record successes |
| Constitution violations | runner tripwire hits |
| Wallet exhaustion | budget-exhausted charges |
| HITL denials | operator rejects an approval gate |
| Loop detection | identical node output ×3 |

```mermaid
stateDiagram-v2
    [*] --> Closed
    Closed --> Open: failures ≥ threshold<br/>(or HardKill, forced)
    Open --> HalfOpen: cooldown elapsed
    HalfOpen --> Closed: N consecutive successes
    HalfOpen --> Open: trial failure
    Open --> Closed: operator reset
```

- **Open** breakers reject new run starts with `503` and abort a running
  agent at its next node — there is no “warn and continue” path.
- After `FOX_BREAKER_COOLDOWN_SECS` (default 120) a breaker **half-opens**
  and admits a single trial; `FOX_BREAKER_HALF_OPEN_SUCCESSES` (default 2)
  clean successes close it, any failure re-opens it.
- Thresholds: `FOX_BREAKER_FAILURE_THRESHOLD` (default 3 consecutive).
- Operator reset: AOS → Circuit Breakers tab, or
  `POST /api/aos/circuit-breakers/{id}/reset`. State persists across
  agentd restarts and is visible in the Den trust card and the Canvas
  ⚡ Circuits view.

![Circuit breaker in the Canvas circuits view](images/circuits-canvas.png)

![Circuit Breakers tab](images/breakers-aos.png)

## Eval quality gate

Preflight is not exit-code theater: per-workflow evaluation applies the
workflow's `eval_gate` policy to the gold report — zero silent compromises
when `block_on_silent_compromise` is set, and mean privacy-risk within
`max_privacy_risk_index`. (The current gold baseline, 209 silent
compromises at privacy 0.0, correctly *fails* a blocking policy.)

## Hardware trust

SPIFFE ID, SPIRE socket, Tetragon eBPF kill feed, TPM PCRs vs enrolled
baseline (`GET /api/aos/trust`). On macOS these report absent by platform
design — the Den shows dashes, never fake greens.
