# Theater, Thinking Plane & Forensics

The Theater is the live execution view; **Forensics** is the same view with
the replay scrubber open and the latest past run auto-loaded.

![Theater with replay open](images/theater.png)

## Live execution

- **Topology graph** — nodes colored by live status (pending/running/waiting/done/denied).
- **Thinking plane panel** — one `plan` chip per node (`role=… model=…`),
  emitted before execution; in the dev runner these carry routing metadata,
  never raw reasoning text. Filter the stream by plane to isolate them.
- **HUD** — elapsed time, token burn vs the run's compute wallet, latest
  critic score.
- **Event stream** — SSE over `/api/runs/stream` with plane/kind filters,
  search, pause-freeze, and autoscroll. Node durations and latest-event
  chips summarize the stream at a glance.

## Forensics (time-travel replay)

Clicking **Forensics** in the sidebar opens the replay scrubber. If no run
is loaded in this session, the most recent past run (persisted server-side)
is auto-selected — forensics never dead-ends on an empty view.

The scrubber steps through every recorded event with play/pause/speed
controls and per-step detail (node, action, duration, tokens, request hash,
response preview). When the model router recorded a session manifest
(`GET /api/aos/replay/{session_id}`), replay serves those cached
request/response pairs deterministically; otherwise it synthesizes the
timeline from run events, so **every run is scrub-able**.

## Past runs rail

Every run this control plane has ever executed (newest 200 sidecars kept),
with status and event counts. Selecting one loads its full event history —
the same record the Den's constellation and citizen cards derive from.
