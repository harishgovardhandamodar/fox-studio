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
    eval_gate: { require_preflight: true, block_on_silent_compromise: true, max_privacy_risk_index: 0.05 },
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
      model: { provider: "sparkdash", model_id: "qwen2.5-32b-instruct", node_affinity: "local-first" },
      isolation: { filesystem: { ro: ["/tmp/fox-work"], rw: ["~/Documents/FoxSummaries"] }, allow_tools: ["file_write"] },
      approval_gate: { enabled: true, on_actions: ["file_write"] },
    },
  ],
  edges: [
    { from: "trigger", to: "classifier" },
    { from: "classifier", to: "archiver", condition: "output.valid == true" },
  ],
};
