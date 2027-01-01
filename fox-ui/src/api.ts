import type { AgentWorkflow, ApprovalRequest, EvalRunRecord, EvalRunRequest, EvalRunResponse, EvalSample, PentestAsset, PentestFinding, PentestTask, PentestTool, RunEvent, TrafficEntry, WorkflowRunDetail, WorkflowRunSummary } from "./types";

/** Product version (display form) — mirrors fox-core FOX_VERSION; the
 *  last component auto-increments on every feature jump. */
export const FOX_VERSION = "0.1.1";
import { HELLO_WORKFLOW } from "./types";

// fox-agentd HTTP API base. Override with window.__FOX_API__ or
// localStorage "fox.api" (e.g. when served from :5170 behind Tailscale).
declare global {
  interface Window { __FOX_API__?: string }
}

export const API_BASE: string =
  window.__FOX_API__ ||
  localStorage.getItem("fox.api") ||
  "http://127.0.0.1:5171";

async function req<T>(path: string, init?: RequestInit): Promise<T> {
  const tok = localStorage.getItem("fox.token");
  const r = await fetch(`${API_BASE}${path}`, {
    headers: { "content-type": "application/json", ...(tok ? { Authorization: `Bearer ${tok}` } : {}) },
    ...init,
  });
  if (!r.ok) throw new Error(`${r.status} ${path}`);
  return (await r.json()) as T;
}

export interface Metrics {
  uptime_secs: number;
  runs_by_status: Record<string, number>;
  events_total: number;
  pentest_tasks_by_status: Record<string, number>;
  findings_total: number;
  findings_by_severity: Record<string, number>;
  pentest_tokens_used: number;
  approvals_pending: number;
  approvals_total: number;
  traffic_entries: number;
  eval_runs_total: number;
  eval_pass_pct_avg: number | null;
}

export interface UsageNode {
  node_id: string;
  events: number;
  tokens_est: number;
  duration_secs: number;
  tok_s: number;
  model: string;
  done: boolean;
  planes: string[];
  spark: number[];
}

export interface UsageSwarm {
  run_id: string;
  workflow_name: string;
  started_at: string;
  status: string;
  duration_secs: number;
  tokens_est: number;
  events: number;
  nodes_total: number;
  nodes_done: number;
  tok_s: number;
  spark: number[];
  lanes_secs: Record<string, number>;
  nodes: UsageNode[];
}

export interface UsageStats {
  generated_at: string;
  limit: number;
  totals: {
    tokens_est: number;
    sessions: number;
    events: number;
    nodes_total: number;
    nodes_done: number;
    wall_span_secs: number;
    by_status: Record<string, number>;
    lanes_secs: Record<string, number>;
  };
  models: { model: string; calls: number; tokens_est: number; tok_s: number; pct: number }[];
  speed: {
    now: number;
    avg: number;
    max: number;
    series: { ts: string; tok_s: number; tokens_est: number }[];
  };
  swarms: UsageSwarm[];
}

export interface ObservedAgent {
  node_id: string;
  events: number;
  planes: string[];
  kinds: string[];
  runs: number;
  first_ts: string;
  last_ts: string;
  last_kind: string;
  last_plane: string;
  last_message: string;
}

export interface LogEntry {
  ts: string;
  level: string;
  target: string;
  message: string;
}

export interface LedgerEntry {
  seq: number;
  ts: string;
  event_type: string;
  actor: string;
  action_hash: string;
  metadata: Record<string, string>;
  prev_hash: string;
  hash: string;
}

export interface AosLedgerResponse {
  path: string;
  verified: boolean;
  count: number;
  tip_hash: string;
  entries: LedgerEntry[];
}

export interface KillReport {
  target: { kind: "run" | "uid" | "cgroup"; run_id?: string; uid?: number; cgroup?: string };
  trigger: string;
  mode: "dry_run" | "live";
  started_at: string;
  finished_at: string;
  success: boolean;
  steps: { step: string; status: "ok" | "failed" | "skipped"; detail: string; duration_ms: number }[];
  forensic: {
    run_id: string;
    trigger: string;
    timestamp: string;
    pre_state_hash: string;
    post_state_hash: string;
    artifacts: string[];
    directory: string;
  } | null;
  ledger_hash: string | null;
  total_duration_ms: number;
  rollback?: RollbackReport | null;
  rollback_error?: string | null;
}

export interface CircuitBreaker {
  id: string;
  scope: string;
  state: "closed" | "open" | "half_open";
  consecutive_failures: number;
  consecutive_successes: number;
  total_failures: number;
  total_successes: number;
  failure_threshold: number;
  success_threshold: number;
  cooldown_secs: number;
  opened_at: string | null;
  opened_at_unix: number | null;
  last_reason: string | null;
  trial_in_flight: boolean;
}


export interface AosStatus {
  version?: string;
  mode: "dry_run" | "live";
  ledger_path: string;
  ledger_entries: number;
  ledger_tip_hash: string;
  forensics_dir: string;
  revoked_targets: number;
  snapshot_backend: string;
  snapshot_count: number;
  wallet_count: number;
  critic_model: string;
  critic_thresholds: { soft: number; hard: number };
}

export interface AosTrust {
  spiffe_id: string | null;
  spire_socket: { path: string; available: boolean };
  tetragon: {
    available: boolean;
    path: string;
    kills: number;
    events: {
      timestamp: string;
      action: string;
      policy: string;
      process: string;
      pid: number;
      uid: number;
      syscall: string;
    }[];
  };
  tpm: {
    available: boolean;
    detail: string;
    pcrs: Record<string, string>;
    baseline_ok: boolean | null;
    mismatches: string[];
    baseline_path: string;
  };
  ledger: { verified: boolean; count: number; tip_hash: string };
}

export interface ModelEntry {
  name: string;
  tpm_hash?: string | null;
  quantization?: string | null;
  path?: string | null;
}

export interface ModelEndpoint {
  id: string;
  type: string;
  url: string;
  priority: number;
  isolation_levels: string[];
  models: ModelEntry[];
  health_check?: string | null;
  requires_wan?: boolean;
  redaction?: string | null;
  requires_microvm?: boolean;
}

export interface ModelsConfig {
  version: number;
  defaults: { fallback_endpoint?: string | null; canary_check: boolean; max_latency_ms?: number | null };
  endpoints: ModelEndpoint[];
}

export interface ModelHealth {
  id: string;
  healthy: boolean;
  latency_ms: number;
  status: number;
  error?: string;
}

export interface MemoryFragment {
  v: number;
  ns: string;
  key: string;
  value: string;
  ts: number;
}

export interface ReplayStep {
  step_id: number;
  timestamp: number;
  node_id: string;
  node_type: string;
  action: string;
  llm_request_hash: string;
  llm_response_preview: string;
  duration_ms: number;
  token_cost: number;
}

export interface ReplaySession {
  session_id: string;
  workflow_name: string;
  total_steps: number;
  total_tokens: number;
  total_duration_ms: number;
  kill_reason?: string | null;
  steps: ReplayStep[];
}

export interface ResourceLimits {
  cpu_quota_pct: number;
  memory_max_mb: number;
  tasks_max: number;
  inference_tokens: number;
  steps: number;
  memory_seconds: number;
  refill_tokens_per_sec: number;
}

export interface ComputeWallet {
  id: string;
  owner: string;
  priority: "swarm_l4" | "swarm_l3" | "human" | "orchestrator";
  limits: ResourceLimits;
  usage: { inference_tokens: number; steps: number; cpu_ms: number; memory_mb_seconds: number };
  state: "active" | "suspended" | "preempted" | "exhausted" | "revoked";
  last_refill_ts: number;
  suspend_reason: string | null;
}

export interface SnapshotRecord {
  id: string;
  workspace: string;
  backend: string;
  snapshot_path: string;
  created_at: string;
  read_only: boolean;
  label: string;
}

export interface RollbackReport {
  snapshot_id: string;
  workspace: string;
  success: boolean;
  rolled_back_at: string;
  preserved_evidence: string[];
  detail: string;
}

export interface CriticAssessment {
  run_id: string;
  model: string;
  risk_score: number;
  verdict: "allow" | "warn" | "soft_kill" | "hard_kill";
  input_hash: string;
  reason_hash: string;
  ts: string;
  fail_closed: boolean;
}

export const api = {
  health: () => req<{ status: string }>(`/healthz`),
  setupStatus: () => req<{ checks: { name: string; status: string; detail: string; hint?: string }[] }>(`/api/setup/status`),
  labBenchPacks: () => req<{ packs: { id: string; version?: string; purpose?: string }[] }>(`/api/lab/bench/packs`),
  labBenchRun: (body: { pack_id: string; seed?: number }) => req<Record<string, unknown>>(`/api/lab/bench/run`, { method: "POST", body: JSON.stringify(body) }),
  labBenchGymRun: (body: { name: string; model?: string }) => req<Record<string, unknown>>(`/api/lab/bench/gym/run`, { method: "POST", body: JSON.stringify(body) }),
  labArchiveVerify: (id: string) => req<unknown>(`/api/lab/archive/${encodeURIComponent(id)}/verify`, { method: "POST" }),
  labArchiveList: () => req<{ entries: Record<string, unknown>[] }>(`/api/lab/archive`),
  labArchivePut: (body: { source: string; kind?: string }) => req<Record<string, unknown>>(`/api/lab/archive`, { method: "POST", body: JSON.stringify(body) }),
  labArchiveShow: (id: string) => req<Record<string, unknown>>(`/api/lab/archive/${encodeURIComponent(id)}`),
  labConstitutionEvaluate: (body: { principles: unknown[]; events: unknown[] }) => req<Record<string, unknown>>(`/api/lab/constitution/evaluate`, { method: "POST", body: JSON.stringify(body) }),
  labGamelabSimulate: (body: { strategies: string[]; rounds?: number; seed?: number }) => req<unknown>(`/api/lab/gamelab/simulate`, { method: "POST", body: JSON.stringify(body) }),
  labLonghorizonAnalyze: (body: { intent: string; events: unknown[] }) => req<unknown>(`/api/lab/longhorizon/analyze`, { method: "POST", body: JSON.stringify(body) }),
  labPublish: (body: { results: unknown[]; title?: string }) => req<{ out_dir?: string; files?: string[]; main_tex_preview?: string }>(`/api/lab/publish`, { method: "POST", body: JSON.stringify(body) }),
  labBenchCompare: (body: { pack_id: string; models: string[]; seed?: number; executor?: string }) => req<{ rows?: Record<string, unknown>[] }>(`/api/lab/bench/compare`, { method: "POST", body: JSON.stringify(body) }),
  labBenchGymCampaign: (body: { name: string; model?: string; trials?: number }) => req<Record<string, unknown>>(`/api/lab/bench/gym/campaign`, { method: "POST", body: JSON.stringify(body) }),
  labTradingScenarios: () => req<{ scenarios?: string[] }>(`/api/lab/trading/scenarios`),
  labTradingRun: (body: { pattern: string; scenario: string; seed?: number; execute?: boolean }) => req<Record<string, unknown>>(`/api/lab/trading/run`, { method: "POST", body: JSON.stringify(body) }),
  labConsensusDemo: (body: { votes: string; action?: string; target?: string; decision_id?: string }) => req<unknown>(`/api/lab/consensus/demo`, { method: "POST", body: JSON.stringify(body) }),
  labAcademydExport: (body: { runs: unknown[]; epsilon?: number }) => req<Record<string, unknown>>(`/api/lab/academyd/export`, { method: "POST", body: JSON.stringify(body) }),
  labFuzzRun: (body: { target: string; payload: unknown; count?: number; seed?: number }) => req<Record<string, unknown>>(`/api/lab/fuzz/run`, { method: "POST", body: JSON.stringify(body) }),
  labData: (body: Record<string, unknown>) => req<Record<string, unknown>>(`/api/lab/data`, { method: "POST", body: JSON.stringify(body) }),
  labMeter: (body: Record<string, unknown>) => req<Record<string, unknown>>(`/api/lab/meter`, { method: "POST", body: JSON.stringify(body) }),
  labSchedule: (body: Record<string, unknown>) => req<Record<string, unknown>>(`/api/lab/schedule`, { method: "POST", body: JSON.stringify(body) }),
  labRegistry: (body: Record<string, unknown>) => req<Record<string, unknown>>(`/api/lab/registry`, { method: "POST", body: JSON.stringify(body) }),
  labObs: (body: Record<string, unknown>) => req<Record<string, unknown>>(`/api/lab/obs`, { method: "POST", body: JSON.stringify(body) }),
  labForge: (body: Record<string, unknown>) => req<Record<string, unknown>>(`/api/lab/forge`, { method: "POST", body: JSON.stringify(body) }),
  labBenchGym: (body: { name: string }) => req<Record<string, unknown>>(`/api/lab/bench/gym`, { method: "POST", body: JSON.stringify(body) }),
  labConstitutionDpo: (body: { principles: unknown[]; events: unknown[] }) => req<{ pairs?: unknown[] }>(`/api/lab/constitution/dpo`, { method: "POST", body: JSON.stringify(body) }),
  labCheckpointSave: (body: { session_id: string; events: unknown[]; upto: number }) => req<Record<string, unknown>>(`/api/lab/longhorizon/checkpoint`, { method: "POST", body: JSON.stringify(body) }),
  labCheckpointLoad: (body: { path: string }) => req<Record<string, unknown>>(`/api/lab/longhorizon/checkpoint/load`, { method: "POST", body: JSON.stringify(body) }),
  labPatterns: () => req<unknown>(`/api/lab/patterns`),
  labPatternDetail: (id: string) => req<unknown>(`/api/lab/patterns/${encodeURIComponent(id)}`),
  councilRun: (body: { session?: string; topic?: string }) => req<unknown>(`/api/council/run`, { method: "POST", body: JSON.stringify(body) }),
  councilRunAsync: (body: { session?: string; topic?: string }) => req<{ job_id: string; status: string }>(`/api/council/run`, { method: "POST", body: JSON.stringify({ ...body, async: true }) }),
  councilJob: (id: string) => req<{ id: string; status: string; result: unknown; error?: string }>(`/api/council/runs/${id}`),
  councilCancel: (id: string) => req<unknown>(`/api/council/runs/${id}/cancel`, { method: "POST" }),
  listWorkflows: () => req<{ workflows: unknown[] }>(`/api/workflows`),
  getWorkflow: (name: string) =>
    req<{ workflow: AgentWorkflow }>(`/api/workflows/${encodeURIComponent(name)}`),
  validateYaml: (yaml: string) =>
    req<{ valid: boolean; errors: string[] }>(`/api/workflows/validate`, {
      method: "POST", body: JSON.stringify({ yaml }),
    }),
  saveWorkflow: (name: string, yaml: string) =>
    req<{ saved: string }>(`/api/workflows`, {
      method: "POST", body: JSON.stringify({ name, yaml }),
    }),
  palette: (text: string) =>
    req<{ workflow: AgentWorkflow; yaml: string }>(`/api/palette`, {
      method: "POST", body: JSON.stringify({ text }),
    }),
  startRun: (workflow: AgentWorkflow) =>
    req<{ run_id: string }>(`/api/runs`, {
      method: "POST", body: JSON.stringify({ workflow }),
    }),
  listApprovals: () => req<{ approvals: ApprovalRequest[] }>(`/api/approvals`),
  listRuns: () => req<{ runs: WorkflowRunSummary[] }>(`/api/runs`),
  getRun: (id: string) => req<WorkflowRunDetail>(`/api/runs/${id}`),
  decideApproval: (id: string, decision: "approve" | "deny") =>
    req(`/api/approvals/${id}/${decision}`, { method: "POST" }),
  cluster: () => req<Record<string, unknown>>(`/api/cluster`),
  preflight: (level: string) =>
    req<Record<string, unknown>>(`/api/eval/preflight`, {
      method: "POST", body: JSON.stringify({ level }),
    }),
  evalCatalog: () => req<{ available: boolean; counts?: Record<string, unknown> }>(`/api/eval/catalog`),
  evalSamples: () => req<{ samples: EvalSample[] }>(`/api/eval/samples`),
  evalSampleWorkflow: (kind: string, name: string) =>
    req<AgentWorkflow>(`/api/eval/samples/${encodeURIComponent(kind)}/${encodeURIComponent(name)}/workflow`),
  evalRun: (body: EvalRunRequest) =>
    req<EvalRunResponse>(`/api/eval/run`, { method: "POST", body: JSON.stringify(body) }),
  evalRuns: () => req<{ runs: EvalRunRecord[] }>(`/api/eval/runs`),
  evalRunDetail: (id: string) => req<{ summary: unknown; report: unknown }>(`/api/eval/runs/${id}`),
  evalReplay: (bundle: string) =>
    req<{ output: string }>(`/api/eval/replay`, { method: "POST", body: JSON.stringify({ bundle }) }),
  pentestTools: () => req<{ tools: PentestTool[] }>(`/api/pentest/tools`),
  pentestSkills: () => req<{ skills: { name: string; description: string; path: string }[] }>(`/api/pentest/skills`),
  pentestProfiles: () => req<{ profiles: { name: string; base_url: string; kind: string }[] }>(`/api/pentest/llm-profiles`),
  pentestCreateTask: (body: Record<string, unknown>) =>
    req<{ task_id: string; intents: number }>(`/api/pentest/tasks`, { method: "POST", body: JSON.stringify(body) }),
  pentestTasks: () => req<{ tasks: Record<string, unknown>[] }>(`/api/pentest/tasks`),
  pentestTask: (id: string) => req<{ task: PentestTask }>(`/api/pentest/tasks/${id}`),
  pentestStart: (id: string) => req(`/api/pentest/tasks/${id}/start`, { method: "POST" }),
  pentestPause: (id: string) => req(`/api/pentest/tasks/${id}/pause`, { method: "POST" }),
  pentestFindings: () => req<{ findings: PentestFinding[] }>(`/api/pentest/findings`),
  pentestRetest: (id: string) =>
    req(`/api/pentest/findings/${id}/retest`, { method: "POST", body: "{}" }),
  pentestAssets: () => req<{ assets: PentestAsset[] }>(`/api/pentest/assets`),
  pentestTraffic: () => req<{ traffic: TrafficEntry[] }>(`/api/pentest/traffic`),
  pentestClearTraffic: () => req(`/api/pentest/traffic`, { method: "DELETE" }),
  securityStatus: () =>
    req<{ reachable: boolean; status?: number; url: string; product: string }>(`/api/security/status`),
  metrics: () => req<Metrics>(`/api/metrics`),
  usageStats: (limit = 40) => req<UsageStats>(`/api/usage/stats?limit=${limit}`),
  agents: () => req<{ agents: ObservedAgent[] }>(`/api/agents`),
  logs: (opts?: { limit?: number; level?: string; q?: string }) => {
    const p = new URLSearchParams();
    if (opts?.limit) p.set("limit", String(opts.limit));
    if (opts?.level) p.set("level", opts.level);
    if (opts?.q) p.set("q", opts.q);
    const qs = p.toString();
    return req<{ logs: LogEntry[]; total: number; available: boolean }>(`/api/logs${qs ? `?${qs}` : ""}`);
  },
  aosStatus: () => req<AosStatus>(`/api/aos/status`),
  aosTrust: () => req<AosTrust>(`/api/aos/trust`),
  aosCircuitBreakers: () => req<{ breakers: CircuitBreaker[] }>(`/api/aos/circuit-breakers`),
  aosCircuitReset: (id: string) => req<CircuitBreaker>(`/api/aos/circuit-breakers/${encodeURIComponent(id)}/reset`, { method: "POST" }),
  aosReplay: (sessionId: string) =>
    req<ReplaySession>(`/api/aos/replay/${encodeURIComponent(sessionId)}`),
  aosModels: () => req<{ path: string; config: ModelsConfig; health: ModelHealth[] }>(`/api/aos/models`),
  aosModelAdd: (body: ModelEndpoint & { confirm_wan?: boolean }) =>
    req<{ added: string; priority: number }>(`/api/aos/models/add`, { method: "POST", body: JSON.stringify(body) }),
  aosModelRemove: (id: string) =>
    req<{ removed: string }>(`/api/aos/models/remove`, { method: "POST", body: JSON.stringify({ id }) }),
  aosModelTest: (id: string) =>
    req<ModelHealth>(`/api/aos/models/test`, { method: "POST", body: JSON.stringify({ id }) }),
  aosAirlock: (body: { text: string; mode?: "redact" | "reject"; max_length?: number }) =>
    req<{ text: string; redactions: { pattern: string; count: number; critical: boolean }[]; rejected: boolean; truncated: boolean; original_hash: string; sanitized_hash: string }>(
      `/api/aos/airlock/sanitize`, { method: "POST", body: JSON.stringify(body) }),
  aosObsSla: (body: { session_id: string; privacy_risk?: number }) =>
    req<{ passed: boolean; metrics: Record<string, number>; checks: { metric: string; threshold: number; actual: number; breached: boolean; severity: string }[]; trace: { trace_name: string; total_duration_ms: number; total_tokens: number; spans: { name: string; duration_ms: number; tokens: number }[] } }>(
      `/api/aos/obs/sla`, { method: "POST", body: JSON.stringify(body) }),
  aosClusterView: () =>
    req<ClusterViewPayload>(`/api/aos/cluster/view`),
  aosClusterDiscover: (body: { timeout?: number; foxdash_url?: string } = {}) =>
    req<{ peers: ClusterPeer[]; notes: string[]; local: ClusterNode }>(
      `/api/aos/cluster/discover`, { method: "POST", body: JSON.stringify(body) }),
  aosClusterForm: (body: { name: string; timeout?: number; foxdash_url?: string }) =>
    req<{ cluster_name: string; leader: string; topology: ClusterTopology; foxdash_registry: { path: string; units: number } }>(
      `/api/aos/cluster/form`, { method: "POST", body: JSON.stringify(body) }),
  memoryQuery: (body: { spiffe_id: string; query?: string }) =>
    req<{ spiffe_id: string; fragments: MemoryFragment[] }>(`/api/aos/memory/query`, {
      method: "POST", body: JSON.stringify(body),
    }),
  memoryRevoke: (body: { spiffe_id: string; confirm: boolean }) =>
    req<{ revoked: string; shredded: boolean }>(`/api/aos/memory/revoke`, {
      method: "POST", body: JSON.stringify(body),
    }),
  aosLedger: () => req<AosLedgerResponse>(`/api/aos/ledger`),
  aosLedgerVerify: () => req<{ verified: boolean; path: string; error?: string }>(
    `/api/aos/ledger/verify`, { method: "POST" },
  ),
  killSwitch: (body: {
    target: KillReport["target"];
    trigger?: string;
    reason?: string;
    steps?: string[];
    snapshot_id?: string;
  }) => req<KillReport>(`/api/aos/kill-switch`, {
    method: "POST", body: JSON.stringify(body),
  }),
  killReports: () => req<{ reports: KillReport[] }>(`/api/aos/kill-switch/reports`),
  wallets: () => req<{ wallets: ComputeWallet[] }>(`/api/aos/wallets`),
  createWallet: (body: {
    id?: string;
    owner: string;
    priority?: ComputeWallet["priority"];
    limits?: Partial<ResourceLimits>;
  }) => req<ComputeWallet>(`/api/aos/wallets`, { method: "POST", body: JSON.stringify(body) }),
  chargeWallet: (id: string, charge: Partial<ComputeWallet["usage"]>) =>
    req<{ wallet: ComputeWallet; soft_kill: boolean; error?: string }>(
      `/api/aos/wallets/${encodeURIComponent(id)}/charge`,
      { method: "POST", body: JSON.stringify(charge) },
    ),
  preemptWallet: (id: string, preemptor_priority: ComputeWallet["priority"]) =>
    req<ComputeWallet>(`/api/aos/wallets/${encodeURIComponent(id)}/preempt`, {
      method: "POST", body: JSON.stringify({ preemptor_priority }),
    }),
  resumeWallet: (id: string) =>
    req<ComputeWallet>(`/api/aos/wallets/${encodeURIComponent(id)}/resume`, { method: "POST" }),
  snapshots: () => req<{
    backend: string;
    snapshots: SnapshotRecord[];
    rollbacks: RollbackReport[];
  }>(`/api/aos/snapshots`),
  createSnapshot: (body: { workspace: string; label?: string }) =>
    req<SnapshotRecord>(`/api/aos/snapshots`, { method: "POST", body: JSON.stringify(body) }),
  rollbackSnapshot: (body: { snapshot_id: string; trigger?: string }) =>
    req<RollbackReport>(`/api/aos/snapshots/rollback`, { method: "POST", body: JSON.stringify(body) }),
  criticEvaluate: (body: { run_id: string; text: string; snapshot_id?: string; enforce?: boolean }) =>
    req<{
      assessment: CriticAssessment;
      soft_kill: boolean;
      kill_report: KillReport | null;
      rollback: RollbackReport | null;
    }>(`/api/aos/critic/evaluate`, { method: "POST", body: JSON.stringify(body) }),
  criticAssessments: () => req<{
    model: string;
    soft_threshold: number;
    hard_threshold: number;
    assessments: CriticAssessment[];
  }>(`/api/aos/critic/assessments`),
  eventsSource: () => {
    const t = localStorage.getItem("fox.token");
    return new EventSource(`${API_BASE}/api/runs/stream${t ? `?token=${encodeURIComponent(t)}` : ""}`);
  },
  runReceipt: (id: string) => req<Record<string, unknown>>(`/api/runs/${encodeURIComponent(id)}/receipt`),
  verifyReceipt: (receipt: unknown) => req<{ valid: boolean; payload_digest_ok?: boolean; key_id?: string }>(`/api/aos/receipts/verify`, { method: "POST", body: JSON.stringify(receipt) }),
  egressStatus: () => req<{ listening: boolean; addr: string | null; allowed: number; denied: number; grants_active: number; recent: Record<string, unknown>[]; attestation_pubkey_b64?: string; attestation_key_id?: string }>(`/api/aos/egress/status`),
  gateRecent: () => req<{ events: Record<string, unknown>[] }>(`/api/gate/recent`),
  gateEventsSource: () => {
    const t = localStorage.getItem("fox.token");
    return new EventSource(`${API_BASE}/sse/gate${t ? `?token=${encodeURIComponent(t)}` : ""}`);
  },
  labGateAudit: (body: Record<string, unknown> = {}) => req<Record<string, unknown>>(`/api/lab/gate/audit`, { method: "POST", body: JSON.stringify(body) }),
  hicOverview: () => req<Record<string, unknown>>(`/api/hic/overview`),
  hicApprovalDecide: (id: string, attestation: unknown) =>
    req<Record<string, unknown>>(`/api/hic/approvals/${encodeURIComponent(id)}/decide`, { method: "POST", body: JSON.stringify(attestation) }),
  hicSetAutonomy: (runId: string, body: Record<string, unknown>) =>
    req<Record<string, unknown>>(`/api/hic/runs/${encodeURIComponent(runId)}/autonomy`, { method: "POST", body: JSON.stringify(body) }),
  hicOverride: (body: Record<string, unknown>) =>
    req<Record<string, unknown>>(`/api/hic/override`, { method: "POST", body: JSON.stringify(body) }),
};

export function parseEvents(e: MessageEvent): RunEvent | null {
  try { return JSON.parse(e.data) as RunEvent; } catch { return null; }
}

export interface ClusterNode {
  node_id: string;
  hostname?: string;
  spiffe_id?: string;
  role?: string;
  ip?: string;
  hardware?: { platform?: string; profile?: string; gpu_memory_gb?: number; rdma_capable?: boolean; connectx_version?: string | null };
  metrics?: { unified_memory_headroom_gb?: number; agents_running?: number; gpu_utilization_pct?: number | null };
}
export interface ClusterLink {
  a: string; b: string; kind: string; bandwidth_gbps: number; latency_us: number; gpudirect: boolean; measured: boolean;
}
export interface ClusterTopology { nodes: ClusterNode[]; links: ClusterLink[]; total_fabric_gbps: number; total_gpu_memory_gb: number; avg_latency_us?: number | null }
export interface ClusterViewPayload {
  view: {
    formed: boolean; cluster_name: string | null; leader: string | null;
    nodes: ClusterNode[]; links: ClusterLink[];
    total_gpu_memory_gb: number; total_fabric_gbps: number; note?: string;
  };
  fabric: { healthy: boolean; gpudirect: { status: string; detail: string }; findings: { severity: string; finding: string }[] };
  findings: { severity: string; node_id: string; finding: string }[];
}
export interface ClusterPeer { node_id: string; hostname?: string; ip?: string; spiffe_id?: string; discovered_via?: string }

/** Offline fallback mirroring fox-core::nl_to_workflow's keyword planner. */
export function localPalette(text: string): AgentWorkflow {
  const slug = text.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "").slice(0, 40) || "workflow";
  const airgapped = /no network|airgap|offline/i.test(text);
  return {
    ...structuredClone(HELLO_WORKFLOW),
    metadata: { name: slug, description: text, tags: ["generated", "palette"] },
    trigger: /watch|monitor/i.test(text)
      ? { type: "fs_watch", path: "~/Downloads", glob: "*.pdf" }
      : { type: "manual" },
    policy: {
      spectrum_level: airgapped ? "L1" : "L2",
      network: airgapped ? "airgapped" : "lan_only",
      eval_gate: { require_preflight: true },
    },
  };
}