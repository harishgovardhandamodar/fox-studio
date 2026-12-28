# Fox Studio — 50 improvements (visualization, logging/monitoring, swarms, validation)

Goal: end-to-end validation and operation of AI agents — every agent,
multi-agent run and swarm observable, measurable and governable from
Fox Studio. Status: ✅ done (own commit) · 🚧 in progress · ☐ backlog.
Each ✅ item lands as its own commit in this repo.

## A. Visualizations (1–10)

1. ✅ Run topology with per-node duration bars (LiveRun) — bars from first→last event/node.
2. ✅ Event stream filters: plane chips, kind select, text search, pause/autoscroll, rate (LiveRun).
3. ✅ Eval pass-rate trend sparkline + last-run delta (Swarm Lab history).
4. ✅ Findings severity donut + status counts (Pentest findings).
5. ✅ Cluster health as key-value service cards (no raw JSON dump).
6. ☐ Traffic waterfall by method/status with click-to-detail (Pentest traffic).
7. ☐ Canvas node health badges from last run (ok/stale/denied per node).
8. ☐ Swarm intent board: planned/running/blocked/done columns (Pentest tasks).
9. ☐ Replay scrubber: timeline slider over past-run events (LiveRun replay).
10. ☐ Activity heatmap: events by hour × plane (7 days, from persisted runs).

## B. Logging & monitoring of agents (11–20)

11. ✅ `GET /api/logs` ring-buffer endpoint in fox-agentd (tracing capture, level/target/message, limit/q filters).
12. ✅ Logs view: live tail, level chips, search, pause, export .log download.
13. ✅ `GET /api/metrics` aggregate endpoint (runs/eval/pentest/approvals/uptime).
14. ✅ KPI cards + sparklines fed by /api/metrics (Cluster view).
15. ✅ `GET /api/agents` observed-agent registry (from run events: plane/kind/last-seen/counts).
16. ✅ Agents panel in Logs view (state badges, last-seen age, event counts).
17. ✅ Approval aging timers + overdue highlight in HITL drawer.
18. ☐ Process resource panel: CPU/RSS per Fox service (agentd reads /proc).
19. ☐ Alert rules: agentd/router offline or error-rate spike → banner + Tauri notification.
20. ☐ Audit export: approvals/decisions/events as downloadable JSONL.

## C. Multi-agent & swarm operations (21–30)

21. ☐ Swarm constellation graph: agents as nodes, message edges from events.
22. ☐ Unified approval inbox across workflow runs + pentest tasks.
23. ☐ Broadcast composer: operator note → running agents (event injection).
24. ☐ Per-agent token/budget meters (needs token accounting plumbed into run events).
25. ☐ Agent memory/lessons panel (persisted lessons per agent/role).
26. ☐ Run controls: pause/resume/kill for live runs (agentd control endpoints).
27. ☐ Duplicate-intent conflict highlighting in pentest task graph.
28. ☐ Handoff graph: node→node handoff counts from event flow.
29. ☐ Scenario/seed preset matrix launcher (Swarm Lab one-click grids).
30. ☐ Side-by-side swarm run comparison (topology + outcomes).

## D. Validation & eval (31–40)

31. ☐ Criterion drilldown table (per-check pass/fail/evidence in EvalView).
32. ☐ A/B eval comparison: delta table between two selected runs.
33. ☐ Regression gate vs stored baseline (badge regressions, block badge).
34. ☐ Golden-run diff viewer (expected vs actual event sequences).
35. ☐ Preflight checks accordion with per-check evidence detail.
36. ☐ Report export bundle (MD/HTML: summary + topology + logs + findings).
37. ☐ Evidence viewer: finding evidence + linked traffic inline.
38. ☐ Finding lifecycle kanban (open → retest → verified → closed).
39. ☐ Reproducibility bundle download (workflow + seed + versions + logs).
40. ☐ CI gate widget: single pass/fail verdict panel for pipelines.

## E. UX & platform (41–50)

41. ✅ Keyboard navigation (Alt+1–6) + shortcuts overlay (`?`).
42. ✅ Palette extras: Logs/Agents jumps + copy-diagnostics action.
43. ✅ Toast notifications for async failures (run/approvals/actions).
44. ✅ Persist last view in localStorage (restore on reload).
45. ☐ Theme density + light/dark toggle via CSS vars, persisted.
46. ☐ Virtualized lists for 10k+ events/logs (windowing).
47. ☐ Saved views: named filter/bookmark sets per view.
48. ☐ Tauri native tray icon + approval notifications.
49. ☐ First-run onboarding tour (coach marks).
50. ☐ i18n completeness: all UI strings via t(), locale coverage check.
