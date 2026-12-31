# Workflow Canvas

The canvas is where workflows are authored, validated, and run — a React
Flow graph synced bidirectionally with YAML.

![Workflow Canvas](images/workflow-canvas.png)

## Node kinds

| Kind | Meaning |
|---|---|
| `trigger` | manual / cron / fs_watch / webhook / hotkey … |
| `agent` | An LLM role with a model reference and isolation policy |
| `mcp_tool` | A tool call (`file_read`, `fox-airlockd`, …) |
| `approval_gate` | HITL pause on listed actions (e.g. `file_write`) |
| `output` | Terminal sink |

Edges may carry a condition (`extracted.amount > 500`). The local runner
evaluates conditions against caller input **and** structured data extracted
from node outputs mid-run (JSON objects, or amount/total patterns), so the
Spend Auditor branches on the amount it just read from a receipt.

## Editing

- Palette (integrity of tools per kind), node inspector (role, model,
  isolation mounts, approval gate), template library of saved workflows.
- **Undo/redo** (toolbar buttons or Ctrl/Cmd+Z · Ctrl+Shift+Z), **minimap**,
  zoom controls (React Flow `Controls`), live run highlighting per node status.
- **Graph ⇄ YAML** sync buttons; the YAML pane is always the persisted form.
- **⚡ Circuits toggle** — switches to the signal-flow circuit view
  (see [Safety Stack & Circuit Breakers](safety-and-breakers.md)).

![Circuit view](images/circuits-canvas.png)

## Validation before save/run

Every save and run start passes `AgentWorkflow.validate()` in `fox-core`:

- schema shape, duplicate/unknown ids, reserved `trigger` id;
- **reachability** from trigger, **acyclicity**, guarded-egress proof
  (network-capable tools must have a downstream HITL gate);
- privacy-risk bounds and `wan_approved` requires the eval preflight gate.

Council meshes (chair ↔ seats cycles) are rejected here by design — they
deliberate in the agent-eval sim / council runner instead.

## Deployment & execution

**Deploy** loads a workflow into the canvas. **Evaluate** runs formal
validation + the agent-eval preflight (quality gate, see
[Safety](safety-and-breakers.md)). **Run** starts execution in the
[Theater](theater-and-forensics.md); approval gates pause for the operator.

### Starter: Corporate Spend Auditor

`hello-world-spend-auditor` (Den quick-start card): read receipt →
airlock-sanitize (PII redaction) → extract → policy-check → branch on
amount (>$500 → HITL anomaly review; ≤$500 → ledger write) → complete.
Read-only filesystem mounts, `lan_only` network, eval gate with
`max_privacy_risk_index: 0.05`.
