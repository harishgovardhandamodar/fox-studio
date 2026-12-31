# The Den & Agents

The Den is the landing view — *"is my swarm healthy?"* — and the Agent
Registry is where individual citizens live.

![The Den](images/den.png)

## Den cards

- **Setup & health** — live diagnosis of every local dependency (agentd,
  dashboard, router + pinned models, memory package, eval binary/packs,
  auth token, archive signing, keychain, sandbox, enforcement posture)
  with a remediation hint per failing check. Auto-opens when degraded.
- **Agents** — fleet counts by state (healthy / awaiting HITL / killed).
- **Fleet burn rate** — wallet token consumption across the swarm.
- **Trust status** — ledger validity, TPM PCR baseline (Linux), eBPF kills,
  SPIRE socket, enforcement mode (live vs dry-run), open circuit breakers.
- **Swarm constellation** — radial map of citizens sized by token use.
  Click a dot to meet that agent; click the chart (or ⤢) to expand.

## Constellation at scale

The constellation is organized for hundreds of citizens:

- **State rings** — HITL innermost, then warn → healthy → idle → killed outermost.
- **Active filter by default** in the expanded view — historical killed/idle
  agents are one chip-click away, not clutter.
- **Angular label de-overlap** and hover tooltips; labels hide past 28 shown
  agents (the grouped chip list below the chart stays fully navigable).
- The compact Den card shows only active agents (capped at 24, priority-ordered)
  with a “+N more in overlay” hint.

## Requires Your Attention

Pending HITL approvals (with countdowns to auto-deny), killed citizens,
critic scores ≥85, and wallets over 80% burned — one click drills into the
citizen card.

## Agent Registry & citizen cards

An *agent* joins a run, its compute wallet, pending approvals, and critic
assessments by owner/run id. Citizen cards show vitals, lineage, and recent
activity, with actions: hold-to-confirm kill (the “gravity well”), open
memory, open forensics replay.

## HITL approval drawer

A global drawer interrupts any view when approvals pend: approve once,
deny, or deny-and-kill — with a live countdown to auto-deny (300s default;
silence is never consent). Native macOS notifications fire on new arrivals
when permission is granted.
