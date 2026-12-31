# 🦊 Fox Studio

**Agents are citizens, not processes.** Fox Studio is the Fox OS agentic
shell: a local-first control plane where autonomous agents get identity,
memory, lineage, lifecycle — and a kill switch with gravity.

```mermaid
flowchart LR
    subgraph Operator["Operator"]
        UI["Fox Studio app<br/>(Tauri · WKWebView)"]
    end
    subgraph Local["This machine only · loopback"]
        A["fox-agentd :5171<br/>control plane"]
        D["agent-eval dashboard :5176"]
        R["model router :11434<br/>(Ollama)"]
        M["fox.memoryd<br/>(encrypted memory)"]
    end
    UI -->|REST + SSE| A
    UI -.->|embedded toggle| D
    A --> R
    A --> M
    A --> D
```

![The Den](images/den.png)

*The Den: setup health (all green), experiment dashboard, fleet burn,
trust status, and the swarm constellation.*

## Highlights

| Capability | What it means |
|---|---|
| 🔒 Fail-closed audit ledger | Hash-chained, tamper-evident; startup refuses a broken chain |
| ⚡ Circuit breakers | Rogue-agent suppression from critic/constitution/wallet/HITL/loop signals; open breakers block new runs |
| 💸 Compute wallets | Per-agent budgets with soft-kill and priority preemption |
| 🏛 Research councils | Multi-agent deliberations that debate, challenge, and resolve — visualized live |
| 📊 Embedded agent-eval | 107 patterns · 191 cascades · gold runs · cassette replay · taint heatmaps |
| 🧠 Encrypted memory + airlock | Per-agent encrypted namespaces; prompt-injection and PII sanitization before anything reaches an agent |
| ✅ Verified workflows | Formal gate (reachability, acyclicity, guarded egress) + quality-enforced eval preflight |
| 🖥 Native apps | Universal macOS (arm64 + x86_64) and Linux builds; diffs and light themes included |

## Start here

- [Getting Started](getting-started.md) — install the app and its local services in ~10 minutes
- [Architecture](architecture.md) — how the five local processes fit together
- [Safety Stack & Circuit Breakers](safety-and-breakers.md) — the guardian's toolkit
- [Troubleshooting](troubleshooting.md) — every failure mode we have actually hit, with fixes

> Repository: <https://github.com/harishgovardhandamodar/fox-studio>
