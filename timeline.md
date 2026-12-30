# 🦊 Fox OS — The CERN for AI Agent Research

**Vision:** Fox OS as the definitive scientific instrument for measuring,
proving, and publishing AI agent behavior — the reproducible,
cryptographically attested, replayable environment every safety lab can
trust. *"All traces are available on Fox Archive; results reproduce with
`fox-bench replay`."*

This document is kept identical in `fox-os` and `fox-studio` (the two
implementing repos). It maps the vision onto what exists today and the
next concrete steps.

## What exists today (foundations already shipped)

| Module | Foundation in-tree | Status |
|---|---|---|
| A. Fox Benchmarks | agent-eval gold/run/swarm (107 patterns, 54 scenarios, 191 cascades), catalog + run history in the GUI, Wilson-CI exports | ◐ suite runs; versioned benchmark packs + leaderboard next |
| B. Fox Archive | research export bundles (CSV/LaTeX/SARIF + sha256 manifest), replay cassettes keyed by request hash | ✅ local content-addressed store live (`fox.archive`, HMAC-signed, Lab UI) |
| C. Fox Interpret | replay traces (node/action/preview), collector plane events | ○ hooks planned; needs model-internal access |
| D. Fox Constitution | semantic tripwires (NL rule → checker, run-safe `--tripwires`), formal verifier (verifyd), critic thresholds | ✅ compiler shipped (`fox.constitution`: critic fragment + tripwires + Z3 forbidden states; Lab evaluate/DPO) |
| E. Fox GameLab | swarm simulations + consensus core | ○ environment templates planned |
| F. Fox LongHorizon | encrypted memory namespaces, replay checkpoints (manifest), wallet budgets | ✅ checkpoints live (`fox.longhorizon` save/load + digest verify, Lab UI) |
| Cross-lab mesh | SPIFFE/mTLS delegation + cross-ledger correlation, Raft HITL core | ◐ dev-CA mesh live-tested; SPIRE/true-BFT pending |
| Publication pipeline | one-click CSV/LaTeX/SARIF export with Wilson CIs + integrity manifest | ✅ paper bundle (`fox.publish`: main.tex/protocol/reproduce.sh) |

## 90-day plan

### Month 1 — Foundation
- [ ] Publish `fox-eval` Python package (in-tree at `python/fox_eval`) to PyPI; keep stdlib-only
- [x] Release Fox Benchmarks v1.0 (TaskEval-style long-horizon, SWE-style, RedTeam) as versioned packs — packs v1.0.0 in `fox.bench`, Lab UI bridged
- [x] Launch Fox Archive beta: local content-addressed trace store + signed manifests (invite-only federation later) — `fox.archive` + `foxctl archive put/list/show/verify`
- [x] Whitepaper: "Fox OS: A Scientific Instrument for AI Agent Research" (test report data as evidence) — `docs/WHITEPAPER.md` in fox-os

### Month 2 — Community
- [ ] First virtual Fox OS Research Workshop (free) using the catalog + bench flows
- [ ] Pilot-program outreach to 3 labs; reproducibility-badge criteria published
- [ ] Position paper: "Reproducibility in Agent Research" (VCR + attestation case studies)
- [ ] Community channel (chat/forum) + template-paper examples for PhD onboarding

### Month 3 — Scale
- [ ] Open Fox Archive to all researchers (signature verification required)
- [ ] First Fox OS Red Team Competition (seed prize pool; OWASP/MITRE playbooks in-tree)
- [ ] Benchmark paper submitted to a major venue from in-tree results
- [ ] Fox OS Research Institute announced (benchmark curation, certification, grants)

## Next steps (immediate sprint, in order)

1. ✅ **`fox-bench` CLI** (`daemons/fox/bench.py` + `foxctl bench-run`):
   run a named benchmark pack against N isolation levels/models, aggregate
   four-way outcomes, emit the existing research export bundle. Reuses
   `agent-eval` gold + `research.bundle_export`.
2. ✅ **Fox Archive local store** (`daemons/fox/archive.py`): content-addressed
   `put/list/get` over replay cassettes + eval bundles (sha256 ids,
   signed-manifest-ready JSON), `foxctl archive-put/list/show`.
3. ✅ **Constitution compiler** (`daemons/fox/constitution.py`): principles
   YAML → critic prompt fragment + tripwire rules + verifyd invariants;
   `foxctl constitution-check` reports adherence over a trace.
4. **Interpretability Lab tab** (fox-studio Research view): placeholder
   panel wired to replay steps; real attention/SAE hooks behind an
   explicit "requires model-internal access" gate. (Partial: Research SAE lexicon panel shipped; model-internal hooks remain a research item.)
5. **GameLab templates**: Prisoner's Dilemma + negotiation workflow
   templates in `examples/workflows/` using the multi-agent runner;
   collusion metrics via the collector.
6. ✅ **LongHorizon checkpoints**: `replay.py`/`fox.longhorizon` checkpoint save/restore +
   goal-drift report (intent text vs. later actions) over long traces — bridged in Fox Lab.
7. ✅ **Publication pipeline**: `fox-publish` template (NeurIPS-style
   `main.tex` skeleton + reproducibility manifest from archive entries) — `fox.publish` + Lab UI.
8. ◐ **CI gates**: keep `make test-all` green per commit (fox-os Makefile + fox-studio GitHub CI: Linux tests/build, macOS universal build); nightly VM boot +
   vmtest (pass=6) and gold-eval regression before any tagged ISO remain manual.

## Governance (Institute sketch)

- Benchmark curation + versioning board (frozen versions, signed manifests)
- "Reproducible on Fox OS" certification: VCR cassette + archive entry +
  ledger chain verification must all replay cleanly
- Annual red-team competition + workshop; grant-milestone reporting from
  ledger/export artifacts

## Success metrics (12 months)

- External labs running evaluations on Fox OS (target: 3+ pilots → 20+)
- Archive entries with DOIs and independent reproductions
- Benchmark citations in peer-reviewed work
- Mean time from "idea" to "published, reproducible result" < 1 day

> *Fox OS becomes the Linux of AI safety research — not because it's the
> only option, but because it's the best option, and the ecosystem builds
> around it.* 🦊🔬
