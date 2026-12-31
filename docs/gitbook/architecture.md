# Architecture

```mermaid
flowchart LR
    subgraph UI["fox-ui (React + TS)"]
        VIEWS["Den · Canvas · Theater · Swarm Lab<br/>Research · Fox Lab · AOS · Memory"]
    end
    subgraph SHELL["Tauri shell (Rust)"]
        PLUG["notification · global-shortcut<br/>updater · process"]
    end
    subgraph CORE["fox-agentd (Rust, axum)"]
        API["REST + SSE<br/>workflows · runs · AOS · lab · council"]
        STATE[("state dir<br/>runs · wallets · ledger<br/>breakers · memory")]
    end
    PY["fox-os python libs<br/>memoryd · airlockd · bench<br/>archive · constitution · gamelab"]
    EV["agent-eval CLI<br/>gold / run / swarm"]
    DB["agent-eval-dashboard :5176"]
    RT["model router :11434"]

    VIEWS --> SHELL --> API
    API --> STATE
    API -->|"python3 bridge (JSON stdin/out)"| PY
    API --> EV
    API --> DB
    API --> RT
    DB --> RT
```

## Processes

| Process | Port | Role |
|---|---|---|
| `fox-ui` (Tauri) | — | Native window; embeds the React UI, native notifications, global shortcut, updater |
| `fox-agentd` | 5171 (API) · 5170 (web UI) | Control plane: workflows, runs, approvals, AOS safety, Fox Lab bridge, council runner, setup diagnostics |
| `agent-eval-dashboard` | 5176 | Upstream eval dashboard (live monitoring, taint heatmaps, cassette replay) — embedded via the app toggle |
| Router (Ollama) | 11434 | Local model inference for agent nodes + the semantic critic |
| `fox.memoryd` (python) | on demand | Encrypted per-agent memory, invoked by agentd over JSON stdin/out |

Everything binds **loopback only**. There is no cloud account, telemetry, or
remote server in the default topology.

## Event planes

Every run emits typed events on four planes over SSE
(`/api/runs/stream`, `/sse/execution/{run_id}`, `/sse/approvals`, …):

| Plane | Meaning | Examples |
|---|---|---|
| `thinking` | Routing/planning metadata | `plan: role=X model=Y` per node |
| `control` | Guardian decisions | approvals, circuit-breaker trips, constitution violations |
| `action` | Execution | node `execute` starts |
| `observation` | Results | node outputs, `run_complete`, `run_denied` |

## State & persistence

All durable state lives under `~/.local/share/fox/` (override `FOX_RUNS_DIR`):

| What | Where | Survives restart? |
|---|---|---|
| Workflow runs (events persisted) | `runs/<id>.json` (pruned to newest 200) | ✔ |
| Wallets, snapshots, critic assessments, approvals | `state/*.json` | ✔ |
| Circuit breakers | `state/circuit_breakers.json` | ✔ |
| Audit ledger (hash chain) | `ledger/audit.jsonl` | ✔ (append-only by design) |
| Encrypted agent memory | `memory/*.json.enc` | ✔ |
| Logs | `logs.jsonl` (newest 1000 in memory) | ✔ |
| Eval runs | `eval-runs/<id>/` (pruned to newest 50) | ✔ |

## Trust boundaries

- The **guardian** (agentd + operator) is trusted; **agents are not**. Agent
  output is treated as untrusted text: airlock-sanitized on the way in,
  critic-scored, constitution-checked, budget-capped, and ledgered hash-only.
- Secrets never enter prompts or ledgers: ledger entries store SHA-256
  hashes, memory is Fernet-encrypted per SPIFFE ID, and the master key lives
  in the macOS Keychain (injected into children in memory, never logged).
