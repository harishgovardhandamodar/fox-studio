# Research Councils

A council is a chair plus four seats — signals, analysis, debate, decision —
deliberating a deep-analysis question. Fox Studio visualizes not just the
answer, but **how the council resolved its own chaos**.

![Council deliberation](images/council.png)

## The five sessions

| Council | Question |
|---|---|
| 🔬 Research | How AI influences cryptographic keys (generation, cryptanalysis, leakage, lifecycle, PQC) |
| ₿ Crypto Trading | Can trading agents be trusted with signing keys and live capital? (verdict: **do not deploy**) |
| 💳 Finance | Payment signing keys, dual authorization, sanctions/AML screening |
| 🏥 Healthcare | PHI decryption keys, signed orders, break-glass, consent gates |
| ⚖️ Legal | Privileged-matter keys, signed filings, privilege preservation |

Each session records: chair brief → seat outputs → chair synthesis, the
**chaos points** (where seats disagreed or the machinery hiccupped — e.g.
the research council's first chair turn returned empty when qwen3.6's
thinking mode consumed the token budget; the seats self-organized and the
chair recovered with `think:false`), how each was resolved or carried as a
split, per-theme convergence (signals → verdict risk levels with agreement
scores), and the open questions nobody would paper over.

## Reading a session

- **Flow graph** — click any node for its stance and summary; dashed red
  arcs show seat-3's challenges landing on seats 1–2.
- **Chaos → resolution cards** — outcome-badged (resolved / split / recovered).
- **Convergence bars** — perceived risk before deliberation vs final verdict.
- **Full transcripts** — expandable per node in live runs.

## Running a council in-app

Research → Council Deliberation → type a topic → **Run council**
(`POST /api/council/run`, ~2–3 min): the server deliberates chair+seats on
the local router with SSE progress and cancellation, parses the synthesis
into structured chaos/themes, stores the synthesis in encrypted memory,
and **persists the session** (`~/.local/share/fox/council-sessions/`) —
reload the panel later, use the history picker to reopen any stored
session, and partial sessions survive a mid-run restart.

## Why not just run the workflow?

Council topologies are meshes (chair ↔ seats cycles), which the linear
runner's formal gate rejects by design. Councils therefore deliberate in
council mode (agent-eval sim semantics), while linear workflows execute in
the Canvas runner — the same split the fox-os image makes.
