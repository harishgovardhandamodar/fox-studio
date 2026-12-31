# Fox Lab

Fox Lab surfaces the fox-os Python libraries through the agentd bridge
(`/api/lab/*`, allowlisted JSON-in/JSON-out over the shared `fox_os_lib()`
resolution). When the fox-os checkout is absent, sections degrade to
explicit errors telling you where Setup diagnoses it.

## Benchmarks (`fox.bench`)

- **8 versioned packs** (fox-taskeval, fox-swe, fox-gaia, fox-redteam,
  fox-privacy, fox-alignment, fox-multiagent, fox-longhorizon), seeded and
  deterministic, with Wilson-CI pass rates.
- **Compare** models on one pack — synthetic executor (tagged provenance)
  or **real router calls** per model.
- **Gyms** — provision mock WebShop/SWE/ALFWorld/WebArena/Gaia workspaces
  and execute the goal with the synthetic executor or a real local model;
  multi-trial campaigns report pass rates.

## Fox Archive (`fox.archive`)

Content-addressed trace/bundle store: every entry's id is the SHA-256 of
its manifest, HMAC-signed when `FOX_ARCHIVE_KEY` is configured. Put a path,
list entries, show one, or **verify** it (hashes + signature recomputed;
tampering breaks the id).

## Constitution (`fox.constitution`)

Compile principles (`{id, text, enforcement, weight}`) into a critic
prompt fragment, tripwire rules, and verifyd forbidden states; evaluate a
trace per principle (adherence score + violations) and export **DPO
preference pairs** for RLHF pipelines. The same principles, attached as
`policy.constitution`, are enforced live by the runner — see
[Safety](safety-and-breakers.md).

## GameLab (`fox.gamelab`)

Iterated prisoner's dilemma with five scripted strategies: cooperation and
collusion rates, emergent signaling tokens, theory-of-mind scores.
Deterministic per seed — replays identically.

## LongHorizon (`fox.longhorizon`)

Goal-drift analysis (windowed Jaccard drift of action text vs intent) and
resource-slope report over trace events, plus **digest-verified
checkpoints**: save a trace prefix, load it back with tamper detection.

## Academy DP export (`fox.academyd`)

Laplace differential-privacy release of eval-run metrics to a local JSONL
outbox. Nothing leaves the node unless a tracker sink is configured.

## Fuzzer (`fox.fuzz`)

Seeded malformed-input fuzzing (truncations, type swaps, unicode/control
injection, oversized strings) against strict-type or airlock validators;
crashes and accepted mutations recorded with seeds — fully replayable.

## Publish (`fox.publish`)

One-click paper bundle from your eval runs: `main.tex` (results table with
Wilson CIs), `references.bib` from Fox Archive entries, `reproduce.sh`,
results CSV/SARIF, and a reproducibility manifest. Plain-text output — no
LaTeX toolchain required to generate it.

## Data plane (`fox.data`)

Cosine vector store with SPIFFE-collection ACLs and per-write lineage,
a property graph with BFS neighbors, and TTL scratch memory — stdlib,
file-backed. Demo seeds risk/signal vectors, links `trader →
requires_approval → risk-gate`, and round-trips a scratch note.

## Metering, scheduling & registry

- **Meter (`fox.meter`)** — per-tenant hard/soft token quotas, usage
  projections, invoices with cost attribution. Quota exhaustion surfaces
  as structured `quota_exceeded`, never a bare 500.
- **Scheduler (`fox.scheduler`)** — explainable multi-objective placement
  (GPU affinity, NUMA, cost, proximity, load); residency mismatch is a
  hard exclusion; full per-dimension breakdowns returned.
- **Registry (`fox.registry`)** — GitOps-style agent versions with
  `current` pointer, promote/rollback, and deterministic canary
  bucketing (`route` is stable per run id).

## Observability & Forge (`fox.obs` / `fox.forge`)

Span trees with per-model cost attribution and declarative SLA checks
(`evaluate_sla`) over trace steps. Forge **curates** high-value failures
from replay sessions (kill reasons, injection hits, HITL denials) into
airlock-sanitized DPO/SFT datasets; training itself stays an
operator-configured external executor — no executor, queued manifest only.

## Pattern browser

All **107 agent-eval patterns** (9 categories) served live through the
agentd proxy from the embedded dashboard's catalog: search, structured
detail (components, domains, known failure modes, rendered mermaid
diagram), plus the latest gold run's outcome line.
