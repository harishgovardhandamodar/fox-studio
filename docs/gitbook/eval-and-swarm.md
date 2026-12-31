# Eval, Patterns & Swarm Lab

Evaluation is a first-class citizen here, not an afterthought script.

![Swarm Lab](images/swarm.png)

## Swarm Lab

- **Run simulation** — gold standard suite, campaign
  (guardrail × cascade × swarm), or rogue-swarm simulation, by spectrum
  level and seed. Results land in **run history** with pass-% trend,
  four-way outcome bars (resisted / silent compromise / hijacked /
  incomplete), and one-click **cassette replay** of the first failure.
- **Sample library** — 20 vendored patterns (extensions, scenario packs,
  swarm experiments). **Open in Canvas** loads the real generated topology
  (guard/detector chains, council meshes); **Introduce** opens a
  focus-trapped overlay with the layered topology graph (zoomable,
  click-to-expand), generated facts (gates, models, mesh detection), and
  how the pattern executes.
- **Embedded dashboard** — the upstream agent-eval dashboard on :5176
  (live monitoring, taint heatmaps, cassette replay) embedded via the
  sidebar **Fox Studio ⇄ agent-eval** toggle (`Alt+E`) as a full-app view,
  not a browser tab.

## Pattern topology

Every pattern's workflow renders as a layered graph (BFS from trigger,
HITL gates in amber, deliberation back-edges dashed red) in three places,
all sharing one renderer with zoom controls and click-to-expand overlay:

1. Swarm Lab **Introduce** overlay,
2. Research → **Pattern Topology** (picker over all 20 samples), and
3. the Canvas itself, in [⚡ Circuits mode](workflow-canvas.md) with live
   breaker blocks and signal wires.

## Gold runs & the quality gate

`agent-eval gold` executes 1,024 seeded cells against the suite
(107 patterns · 54 scenarios · 191 cascades). The per-workflow preflight
applies your `eval_gate` policy to the report — see
[Safety](safety-and-breakers.md#eval-quality-gate). Current local baseline:
28.1% pass, mean score 44.6, 209 silent compromises at 0.0 privacy risk —
which is exactly why blocking policies fail closed today.

## Agent Evals view

The dedicated eval view runs preflight by spectrum level, shows the
quality line (silent compromises · privacy risk · gate verdict), multi-
channel privacy-taint canaries, and deep-links into the dashboard for
cassette replay.
