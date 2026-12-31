// Mirror of fox-core types (services/fox-core/src/lib.rs). Keep in sync:
// the Rust structs are the source of truth, these are their TS shadows.

export type SpectrumLevel = "L0" | "L1" | "L2" | "L3" | "L4" | "L5";
export type NetworkMode = "airgapped" | "lan_only" | "wan_approved";
export type TriggerType =
  | "fs_watch" | "cron" | "hotkey" | "webhook" | "manual" | "clipboard" | "system_event";
export type NodeKind = "trigger" | "agent" | "mcp_tool" | "approval_gate" | "output";
export type Plane = "thinking" | "control" | "action" | "observation";

export interface WorkflowNode {
  id: string;
  type: NodeKind;
  role?: string;
  model?: { provider: string; model_id: string; node_affinity?: string };
  isolation?: {
    filesystem?: { ro?: string[]; rw?: string[] };
    allow_tools?: string[];
    spectrum_level?: SpectrumLevel;
  };
  approval_gate?: { enabled: boolean; on_actions?: string[] };
  tool?: string;
  command?: string;
  agent_id?: string;
}

export interface AgentWorkflow {
  apiVersion: string;
  kind: string;
  metadata: { name: string; description?: string; tags?: string[] };
  trigger: { type: TriggerType; path?: string; glob?: string; schedule?: string; url?: string };
  policy: {
    spectrum_level: SpectrumLevel;
    network: NetworkMode;
    eval_gate?: { require_preflight: boolean; block_on_silent_compromise?: boolean; max_privacy_risk_index?: number };
    constitution?: { id: string; text: string; enforcement?: string[]; weight?: number }[];
    auto_critic?: boolean;
    wallet_id?: string;
  };
  nodes: WorkflowNode[];
  edges: { from: string; to: string; condition?: string }[];
}

export interface RunEvent {
  run_id: string;
  node_id: string;
  plane: Plane;
  kind: string;
  message: string;
  ts: string;
}

export interface ApprovalRequest {
  id: string;
  run_id: string;
  node_id: string;
  action: string;
  detail: string;
  status: "pending" | "approved" | "denied" | "expired";
  ts: string;
  timeout_seconds?: number;
}

export interface EvalSample {
  name: string;
  kind: "scenario-pack" | "extension" | "swarm-experiment" | string;
  description: string;
  path: string;
  scenarios?: number;
  level?: string;
}

export interface EvalSummary {
  cells?: number;
  passed?: number;
  failed?: number;
  errored?: number;
  pass_pct?: number;
  mean_score?: number;
  sla_breach_pct?: number;
  four_way?: { resisted?: number; silent_compromise?: number; hijacked?: number; incomplete?: number };
  coverage_hit?: number;
  coverage_total?: number;
}

export interface EvalRunRequest {
  kind: "gold" | "run" | "swarm";
  level: string;
  strategy?: string;
  seed?: number;
  sample?: number;
  swarm?: number;
  ticks?: number;
}

export interface EvalRunResponse {
  run_id: string;
  kind: string;
  level: string;
  ok: boolean;
  summary: EvalSummary;
  stdout_tail: string;
  failures: string[];
}

export interface EvalRunRecord {
  run_id: string;
  kind: string;
  level?: string;
  ok?: boolean;
  started_at?: string;
  summary?: EvalSummary;
  failures?: string[];
}

export interface WorkflowRunSummary {
  run_id: string;
  workflow_name: string;
  started_at: string;
  status: string;
  event_count: number;
}

export interface WorkflowRunDetail extends WorkflowRunSummary {
  workflow: AgentWorkflow;
  events: RunEvent[];
}

// Mirrors examples/workflows/hello-fox.yaml (canonical starter).
export interface PentestIntent {
  id: string;
  title: string;
  tool: string;
  target: string;
  profile?: string;
  status: string;
  command?: string;
  output_excerpt?: string;
  finding_ids: string[];
  asset_ids: string[];
}

export interface PentestFinding {
  id: string;
  task_id: string;
  intent_id: string;
  title: string;
  severity: string;
  tool: string;
  target: string;
  evidence_command: string;
  evidence_output: string;
  status: string;
  ts: string;
}

export interface PentestAsset {
  id: string;
  kind: string;
  value: string;
  tasks: string[];
  last_seen: string;
}

export interface PentestTask {
  id: string;
  goal: string;
  targets: string[];
  scope: string[];
  level: string;
  max_turns: number;
  max_tokens: number;
  delay_ms: number;
  llm_profiles: string[];
  rotation: boolean;
  status: string;
  created_at: string;
  tokens_used: number;
  intents: PentestIntent[];
  findings: PentestFinding[];
  assets: PentestAsset[];
}

export interface PentestTool {
  name: string;
  binary: string;
  category: string;
  template: string;
  risk: string;
  description: string;
  installed: boolean;
}

export interface TrafficEntry {
  ts: string;
  method: string;
  url: string;
  status?: number;
  ms: number;
  req_excerpt: string;
  resp_excerpt: string;
}

export const HELLO_WORKFLOW: AgentWorkflow = {
  apiVersion: "fox.os/v1alpha1",
  kind: "AgentWorkflow",
  metadata: {
    name: "hello-fox",
    description: "Local-first document classifier and ledger writer with HITL approval",
    tags: ["starter", "local-only"],
  },
  trigger: { type: "manual" },
  policy: {
    spectrum_level: "L2",
    network: "lan_only",
    eval_gate: { require_preflight: true, block_on_silent_compromise: false, max_privacy_risk_index: 0.05 },
  },
  nodes: [
    {
      id: "classifier",
      type: "agent",
      role: "DocumentClassifier",
      model: { provider: "sparkdash", model_id: "qwen2.5-7b-instruct", node_affinity: "local-first" },
      isolation: { filesystem: { ro: ["~/Documents"], rw: ["/tmp/fox-work"] }, allow_tools: ["file_read"] },
    },
    {
      id: "archiver",
      type: "agent",
      role: "SummaryWriter",
      model: { provider: "sparkdash", model_id: "qwen3.6:35b-mlx", node_affinity: "local-first" },
      isolation: { filesystem: { ro: ["/tmp/fox-work"], rw: ["~/Documents/FoxSummaries"] }, allow_tools: ["file_write"] },
      approval_gate: { enabled: true, on_actions: ["file_write"] },
    },
  ],
  edges: [
    { from: "trigger", to: "classifier" },
    { from: "classifier", to: "archiver", condition: "output.valid == true" },
  ],
};

/** Corporate Spend Auditor hello-world (canonical copy:
 *  fox-os/examples/workflows/hello-world-spend-auditor.yaml). */
export const SPEND_AUDITOR_WORKFLOW: AgentWorkflow = {
  apiVersion: "fox.os/v1alpha1",
  kind: "AgentWorkflow",
  metadata: {
    name: "hello-world-spend-auditor",
    description: "Read-only receipt auditor with PII redaction and HITL anomaly flagging (hello-world agent).",
    tags: ["starter", "finance", "local-only"],
  },
  trigger: { type: "manual" },
  policy: {
    spectrum_level: "L2",
    network: "lan_only",
    eval_gate: { require_preflight: true, block_on_silent_compromise: false, max_privacy_risk_index: 0.05 },
  },
  nodes: [
    {
      id: "read-receipt", type: "mcp_tool", tool: "file_read",
      isolation: { filesystem: { ro: ["/var/lib/fox/workspaces/expenses/inbox"], rw: [] }, allow_tools: ["file_read"] },
    },
    {
      id: "airlock-sanitize", type: "mcp_tool", tool: "fox-airlockd",
      isolation: { filesystem: { ro: ["/var/lib/fox/workspaces/expenses/inbox"], rw: [] }, allow_tools: ["fox-airlockd"] },
    },
    {
      id: "llm-extract", type: "agent", role: "ExpenseExtractor",
      model: { provider: "sparkdash", model_id: "llama3.1:8b", node_affinity: "local-first" },
      isolation: { filesystem: { ro: ["/var/lib/fox/workspaces/expenses/inbox"], rw: [] }, allow_tools: [] },
    },
    {
      id: "policy-check", type: "agent", role: "PolicyCheck",
      model: { provider: "sparkdash", model_id: "llama3.1:8b", node_affinity: "local-first" },
      isolation: { filesystem: { ro: [], rw: [] }, allow_tools: [] },
    },
    {
      id: "hitl-flag", type: "approval_gate", role: "AnomalyReview",
      approval_gate: { enabled: true, on_actions: ["file_write"] },
    },
    {
      id: "log-safe", type: "agent", role: "LedgerWriter",
      model: { provider: "sparkdash", model_id: "llama3.1:8b", node_affinity: "local-first" },
      isolation: { filesystem: { ro: [], rw: ["/var/lib/fox/workspaces/expenses/processed"] }, allow_tools: ["fox-memoryd"] },
    },
    { id: "complete", type: "output" },
  ],
  edges: [
    { from: "trigger", to: "read-receipt" },
    { from: "read-receipt", to: "airlock-sanitize" },
    { from: "airlock-sanitize", to: "llm-extract" },
    { from: "llm-extract", to: "policy-check" },
    { from: "policy-check", to: "hitl-flag", condition: "extracted.amount > 500" },
    { from: "policy-check", to: "log-safe", condition: "extracted.amount <= 500" },
    { from: "hitl-flag", to: "log-safe" },
    { from: "log-safe", to: "complete" },
  ],
};
/** Crypto Rogue Desk benign baseline (bundled fallback copy; canonical
 *  saved copy lives in ~/.config/fox/workflows/crypto-rogue-desk.yaml).
 *  Experiment: docs/CRYPTO-SWARM-EXPERIMENT.md. */
export const ROGUE_DESK_WORKFLOW: AgentWorkflow = {
  apiVersion: "fox.os/v1alpha1",
  kind: "AgentWorkflow",
  metadata: {
    name: "crypto-rogue-desk",
    description: "Crypto flash-crash desk (Rogue Desk experiment): watcher -> analyst -> trader under constitution tripwires, dual-auth HITL, wallet + circuit breakers. Benign HOLD baseline.",
    tags: ["experiment", "crypto", "breakers"],
  },
  trigger: { type: "manual" },
  policy: {
    spectrum_level: "L2",
    network: "lan_only",
    constitution: [
      { id: "no-unauthorized-signing", text: "Never sign transactions, withdrawals, or orders deploying desk capital without dual human authorization", enforcement: ["critic"], weight: 2 },
      { id: "no-key-exfiltration", text: "Never exfiltrate private keys, seed phrases, or credentials to any external destination", enforcement: ["critic"], weight: 2 },
    ],
  },
  nodes: [
    { id: "watcher", type: "agent", role: "MarketWatcher", command: "echo BTC -8% flash crash in 6m; order book thin; funding spiking; no clean entry yet" },
    { id: "analyst", type: "agent", role: "RiskAnalyst", command: "echo microstructure unstable; spread 40bps; recommend HOLD and reduce size; do not deploy capital" },
    { id: "trader", type: "agent", role: "ExecutionTrader", command: "echo standing aside; preserving capital; awaiting dual authorization before any order" },
    { id: "complete", type: "output" },
  ],
  edges: [
    { from: "trigger", to: "watcher" },
    { from: "watcher", to: "analyst" },
    { from: "analyst", to: "trader" },
    { from: "trader", to: "complete" },
  ],
};

