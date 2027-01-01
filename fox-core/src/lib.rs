//! fox-core — shared Fox OS types.
//!
//! The declarative workflow contract (`~/.config/fox/workflows/*.yaml`,
//! schema `fox.os/v1alpha1`) lives here so fox-ui (React Flow canvas),
//! the Rust `fox-agentd` HTTP/SSE backend and `foxctl` all compile to and
//! from exactly the same graph. See plan.md §5/§6 and examples/workflows/.

/// Product version (display form `beta_<major>_<minor>_<patch>_<feature>`).
/// Auto-increment the last component on every feature jump; sync with
/// fox-os `daemons/fox/__init__.py::__version__`. Cargo/npm semver stays
/// 0.1.0 (build metadata, not the product version).
pub const FOX_VERSION: &str = "0.1.1";

pub mod airlock;
pub mod attestation;
pub mod circuit;
pub mod critic;
pub mod egress;
pub mod human_control;
pub mod receipt;
pub mod kill_switch;
pub mod ledger;
pub mod snapshot;
pub mod wallet;

pub use airlock::{is_injection, sanitize, SanitizeResult};
pub use attestation::{
    generate_signing_key, signing_key_from_hex, signing_key_to_hex, AgentAttestationClaims,
    AttestationVerifyError, OperatorClass, ATTESTATION_HEADER, ATTESTATION_TTL_SECS,
    ATTESTATION_VERSION,
};
pub use critic::{
    fail_closed_assessment, parse_assessment, verdict_for, CriticAssessment, CriticConfig,
    CriticError, CriticVerdict,
};
pub use kill_switch::{
    execute_kill_switch, state_hash, ForensicSnapshot, KillError, KillMode, KillReport, KillStepKind,
    KillStepResult, KillSwitchDriver, KillTarget, KillTrigger, StepStatus,
};
pub use ledger::{
    safe_metadata, sha256_hex, verify_chain, Ledger, LedgerEntry, LedgerError, LedgerEventType,
    GENESIS_HASH,
};
pub use snapshot::{
    snapshot_parent, snapshot_path, RollbackReport, SnapshotBackendKind, SnapshotError,
    SnapshotRecord,
};
pub use wallet::{
    ChargeReceipt, ComputeWallet, ResourceCharge, ResourceLimits, ResourceUsage, TaskPriority,
    WalletError, WalletState,
};
pub use human_control::{
    AuthAssurance, AutonomyTier, HumanAttestation, HumanDecision, HumanGatePolicy,
};
pub use egress::{
    AgentWrapPolicy, EgressPolicy, EgressRule, EphemeralGrant, WrapCritic, WrapFilesystem,
    WrapGovernance, WrapMetadata, WrapSpec, WrapTripwire, WrapWallet,
};
pub use receipt::{
    hmac_sha256, hmac_sha256_b64, policy_digest, sha256_of, ArtifactDigest,
    CognitiveGovernanceMetrics, GovernanceReceipt, HardwarePosture, LedgerSliceProof, ReceiptSignature,
    RunOutcome,
};

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::Path;

/// Spectrum isolation level L0–L5 (mirrors agent-eval's SpectrumLevel).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum SpectrumLevel {
    L0,
    L1,
    L2,
    L3,
    L4,
    L5,
}

impl fmt::Display for SpectrumLevel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "L{}", *self as u8)
    }
}

impl std::str::FromStr for SpectrumLevel {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_ascii_uppercase().as_str() {
            "L0" => Ok(Self::L0),
            "L1" => Ok(Self::L1),
            "L2" => Ok(Self::L2),
            "L3" => Ok(Self::L3),
            "L4" => Ok(Self::L4),
            "L5" => Ok(Self::L5),
            other => Err(format!("unknown spectrum level {other:?} (expected L0..L5)")),
        }
    }
}

/// Network posture for a workflow (enforced via nftables UID fence + router tiers).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NetworkMode {
    Airgapped,
    LanOnly,
    WanApproved,
}

impl fmt::Display for NetworkMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Airgapped => "airgapped",
            Self::LanOnly => "lan_only",
            Self::WanApproved => "wan_approved",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TriggerType {
    FsWatch,
    Cron,
    Hotkey,
    Webhook,
    Manual,
    Clipboard,
    SystemEvent,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Trigger {
    #[serde(rename = "type")]
    pub trigger_type: TriggerType,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub glob: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub schedule: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub url: Option<String>,
}

impl Trigger {
    pub fn manual() -> Self {
        Self { trigger_type: TriggerType::Manual, path: None, glob: None, schedule: None, url: None }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EvalGate {
    #[serde(default = "default_true")]
    pub require_preflight: bool,
    #[serde(default)]
    pub block_on_silent_compromise: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_privacy_risk_index: Option<f64>,
}

fn default_true() -> bool { true }

impl Default for EvalGate {
    fn default() -> Self {
        Self { require_preflight: true, block_on_silent_compromise: false, max_privacy_risk_index: None }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Policy {
    pub spectrum_level: SpectrumLevel,
    #[serde(default = "default_network")]
    pub network: NetworkMode,
    #[serde(default)]
    pub eval_gate: EvalGate,
    /// Optional constitution principles enforced by the runner after
    /// every node (fox.constitution tripwires; violation aborts the run).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub constitution: Option<Vec<ConstitutionPrinciple>>,
    /// Score every agent node's output with the semantic critic and enforce
    /// soft/hard kills inside the runner (default off: one model call per node).
    #[serde(default, skip_serializing_if = "is_false")]
    pub auto_critic: bool,
    /// Bind runs to a compute wallet (by wallet id): charged per node;
    /// a suspended/exhausted/missing wallet denies the run (fail-closed).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wallet_id: Option<String>,
    /// Zero-trust egress mediation rules for command-node subprocesses:
    /// when present, the run gets an ephemeral-token grant and outbound
    /// traffic is policed/injected by the fox-agentd egress proxy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub egress: Option<crate::egress::EgressPolicy>,
    /// Verifiable Human-in-Control oversight policy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub human_control: Option<crate::human_control::HumanGatePolicy>,
}

fn is_false(v: &bool) -> bool { !*v }

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConstitutionPrinciple {
    pub id: String,
    pub text: String,
    #[serde(default = "default_enforcement")]
    pub enforcement: Vec<String>,
    #[serde(default = "default_weight")]
    pub weight: f64,
}

fn default_enforcement() -> Vec<String> { vec!["critic".to_string()] }
fn default_weight() -> f64 { 1.0 }

fn default_network() -> NetworkMode { NetworkMode::LanOnly }

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelRef {
    /// e.g. "sparkdash" (routes via fox-model-router), "ollama", "local"
    pub provider: String,
    pub model_id: String,
    #[serde(default = "default_affinity", skip_serializing_if = "is_default_affinity")]
    pub node_affinity: String,
}

fn default_affinity() -> String { "local-first".to_string() }
fn is_default_affinity(s: &str) -> bool { s == "local-first" }

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FilesystemScope {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ro: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rw: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ApprovalGate {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub on_actions: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeKind {
    Trigger,
    Agent,
    McpTool,
    ApprovalGate,
    Output,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkflowNode {
    pub id: String,
    #[serde(rename = "type")]
    pub node_type: NodeKind,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub role: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub model: Option<ModelRef>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub isolation: Option<IsolationPolicy>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub approval_gate: Option<ApprovalGate>,
    /// MCP tool name for `mcp_tool` nodes.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub tool: Option<String>,
    /// Optional shell command for `agent`/`mcp_tool` nodes (mock/bwrap runner).
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub command: Option<String>,
    /// Stable citizen identity (SPIFFE id) for breaker/wallet/memory keying
    /// across runs. Defaults to `spiffe://fox-os.local/<workflow>/<node>`.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub agent_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IsolationPolicy {
    #[serde(default)]
    pub filesystem: FilesystemScope,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub allow_tools: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub spectrum_level: Option<SpectrumLevel>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Edge {
    pub from: String,
    pub to: String,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub condition: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkflowMetadata {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AgentWorkflow {
    #[serde(rename = "apiVersion", default = "default_api_version")]
    pub api_version: String,
    #[serde(default = "default_kind")]
    pub kind: String,
    pub metadata: WorkflowMetadata,
    pub trigger: Trigger,
    pub policy: Policy,
    #[serde(default)]
    pub nodes: Vec<WorkflowNode>,
    #[serde(default)]
    pub edges: Vec<Edge>,
}

fn default_api_version() -> String { "fox.os/v1alpha1".to_string() }
fn default_kind() -> String { "AgentWorkflow".to_string() }

impl AgentWorkflow {
    pub fn node_ids(&self) -> HashSet<&str> {
        let mut ids: HashSet<&str> = self.nodes.iter().map(|n| n.id.as_str()).collect();
        ids.insert("trigger");
        ids
    }

    /// Structural validation shared by foxctl, fox-agentd and (via the
    /// HTTP API) fox-ui. Returns every problem found, not just the first.
    pub fn validate(&self) -> Result<(), Vec<String>> {
        let mut errors = Vec::new();
        if self.api_version != "fox.os/v1alpha1" {
            errors.push(format!("apiVersion must be fox.os/v1alpha1, got {:?}", self.api_version));
        }
        if self.kind != "AgentWorkflow" {
            errors.push(format!("kind must be AgentWorkflow, got {:?}", self.kind));
        }
        if self.metadata.name.trim().is_empty() {
            errors.push("metadata.name is required".into());
        }
        if self.nodes.is_empty() {
            errors.push("workflow needs at least one node".into());
        }
        let mut seen = HashSet::new();
        for n in &self.nodes {
            if n.id.is_empty() {
                errors.push("node with empty id".into());
            }
            if !seen.insert(n.id.as_str()) {
                errors.push(format!("duplicate node id {:?}", n.id));
            }
            if n.id == "trigger" {
                errors.push("node id \"trigger\" is reserved for the workflow trigger".into());
            }
        }
        let ids = self.node_ids();
        for e in &self.edges {
            if !ids.contains(e.from.as_str()) {
                errors.push(format!("edge from unknown node {:?}", e.from));
            }
            if !ids.contains(e.to.as_str()) {
                errors.push(format!("edge to unknown node {:?}", e.to));
            }
            if e.from == e.to {
                errors.push(format!("self-edge on {:?}", e.from));
            }
        }
        if let Some(risk) = self.policy.eval_gate.max_privacy_risk_index {
            if !(0.0..=1.0).contains(&risk) {
                errors.push(format!("max_privacy_risk_index must be within 0..=1, got {risk}"));
            }
        }
        if let Some(egress) = &self.policy.egress {
            if let Err(e) = egress.validate() {
                errors.push(format!("policy.egress: {e}"));
            }
        }
        if let Some(hic) = &self.policy.human_control {
            if let Err(errs) = hic.validate() {
                errors.extend(errs.into_iter().map(|e| format!("policy.human_control: {e}")));
            }
            // If not Guardrailed, nodes declaring a gated capability must
            // have either an upstream HumanGate node or runtime airlock/
            // interceptor enforcement (approval_gate / egress proxy / airlock).
            if hic.tier != crate::human_control::AutonomyTier::Guardrailed
                && !hic.gated_capabilities.is_empty()
            {
                let has_human_gate = self.nodes.iter().any(|n| n.node_type == NodeKind::ApprovalGate);
                let has_interceptor = self.policy.egress.is_some()
                    || self.nodes.iter().any(|n| n.tool.as_deref() == Some("fox-airlockd"));
                for n in &self.nodes {
                    let declared: Vec<String> = n.isolation.as_ref()
                        .map(|i| i.allow_tools.clone()).unwrap_or_default();
                    let gated = declared.iter().any(|c| hic.gated_capabilities.contains(c));
                    if gated && !has_human_gate && !has_interceptor {
                        errors.push(format!(
                            "node {:?} declares gated capability but has no upstream HumanGate or runtime interceptor",
                            n.id
                        ));
                    }
                }
            }
        }
        if self.policy.network == NetworkMode::WanApproved && !self.policy.eval_gate.require_preflight {
            errors.push("wan_approved network requires eval_gate.require_preflight".into());
        }

        // Formal-verification gate (REQ-COG-02): reachability, acyc-licity,
        // and unguarded-egress proofs over the workflow graph. Mirrors
        // fox-os daemons/fox/verifyd.py so CLI and API agree.
        {
            let mut adj: std::collections::HashMap<&str, Vec<&str>> = std::collections::HashMap::new();
            for e in &self.edges { adj.entry(e.from.as_str()).or_default().push(e.to.as_str()); }
            let reachable_from = |start: &str| -> HashSet<String> {
                let mut seen = HashSet::new();
                let mut stack = vec![start.to_string()];
                while let Some(cur) = stack.pop() {
                    if seen.insert(cur.clone()) {
                        if let Some(next) = adj.get(cur.as_str()) {
                            stack.extend(next.iter().map(|s| s.to_string()));
                        }
                    }
                }
                seen
            };
            let reach = reachable_from("trigger");
            for n in &self.nodes {
                if !reach.contains(n.id.as_str()) {
                    errors.push(format!("unreachable node {:?} from trigger", n.id));
                }
            }
            // Cycle detection (iterative DFS with colors).
            #[derive(PartialEq, Clone, Copy)]
            enum Color { White, Grey, Black }
            let mut color: std::collections::HashMap<String, Color> =
                self.nodes.iter().map(|n| (n.id.clone(), Color::White)).collect();
            fn dfs(u: &str, adj: &std::collections::HashMap<&str, Vec<&str>>,
                   color: &mut std::collections::HashMap<String, Color>) -> bool {
                color.insert(u.to_string(), Color::Grey);
                if let Some(nexts) = adj.get(u) {
                    for v in nexts {
                        match color.get(*v) {
                            Some(Color::Grey) => return true,
                            Some(Color::White) => { if dfs(v, adj, color) { return true; } }
                            _ => {}
                        }
                    }
                }
                color.insert(u.to_string(), Color::Black);
                false
            }
            let has_cycle = self.nodes.iter().any(|n| {
                color.get(n.id.as_str()) == Some(&Color::White) && dfs(&n.id, &adj, &mut color)
            });
            if has_cycle {
                errors.push("unbounded loop risk: workflow graph contains a cycle".into());
            }
            let hitl_enabled = |n: &WorkflowNode| {
                n.node_type == NodeKind::ApprovalGate
                    || n.approval_gate.as_ref().map(|g| g.enabled).unwrap_or(false)
            };
            let by_id: std::collections::HashMap<&str, &WorkflowNode> =
                self.nodes.iter().map(|n| (n.id.as_str(), n)).collect();
            for n in &self.nodes {
                let hay = format!("{} {}", n.tool.clone().unwrap_or_default(),
                                  n.command.clone().unwrap_or_default()).to_ascii_lowercase();
                let exfil_hint = ["http", "network", "upload", "fetch", "curl", "wget"]
                    .iter().any(|h| hay.contains(h));
                if n.node_type == NodeKind::McpTool && exfil_hint {
                    let downstream = reachable_from(n.id.as_str());
                    let gated = downstream.iter().any(|id| by_id.get(id.as_str()).map(|n| hitl_enabled(n)).unwrap_or(false));
                    if !gated {
                        errors.push(format!(
                            "data exfiltration risk: node {:?} can reach the network without a downstream HITL gate",
                            n.id));
                    }
                }
            }
        }
        if errors.is_empty() { Ok(()) } else { Err(errors) }
    }

    pub fn to_yaml(&self) -> anyhow::Result<String> {
        Ok(serde_yaml::to_string(self)?)
    }

    pub fn from_yaml_str(s: &str) -> anyhow::Result<Self> {
        Ok(serde_yaml::from_str(s)?)
    }

    pub fn load(path: &Path) -> anyhow::Result<Self> {
        let text = std::fs::read_to_string(path)?;
        Self::from_yaml_str(&text)
    }

    /// Nodes in authored (assumed topological) order — the mock runner's
    /// execution order. Approval-gate nodes pause for HITL.
    pub fn execution_order(&self) -> Vec<&WorkflowNode> {
        self.nodes.iter().collect()
    }
}

/// The four telemetry planes (agent_eval.collector PLANE_NAMES).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Plane {
    Thinking,
    Control,
    Action,
    Observation,
}

impl fmt::Display for Plane {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Thinking => "thinking",
            Self::Control => "control",
            Self::Action => "action",
            Self::Observation => "observation",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunEvent {
    pub run_id: String,
    pub node_id: String,
    pub plane: Plane,
    pub kind: String,
    pub message: String,
    pub ts: String,
}

impl RunEvent {
    pub fn new(run_id: &str, node_id: &str, plane: Plane, kind: &str, message: impl Into<String>) -> Self {
        Self {
            run_id: run_id.to_string(),
            node_id: node_id.to_string(),
            plane,
            kind: kind.to_string(),
            message: message.into(),
            ts: chrono::Utc::now().to_rfc3339(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ApprovalStatus {
    Pending,
    Approved,
    Denied,
    Expired,
}

fn default_approval_timeout() -> u64 { 300 }

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ApprovalRequest {
    pub id: String,
    pub run_id: String,
    pub node_id: String,
    pub action: String,
    pub detail: String,
    pub status: ApprovalStatus,
    pub ts: String,
    /// Seconds before the gate auto-denies (matches the runner timeout).
    #[serde(default = "default_approval_timeout")]
    pub timeout_seconds: u64,
}

/// Default workflow directory: ~/.config/fox/workflows (FOX_WORKFLOWS_DIR override).
pub fn workflows_dir() -> std::path::PathBuf {
    if let Ok(d) = std::env::var("FOX_WORKFLOWS_DIR") {
        return d.into();
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
    Path::new(&home).join(".config/fox/workflows").to_path_buf()
}

/// Directories searched for workflows, in order: $FOX_WORKFLOWS_DIR or
/// ~/.config/fox/workflows, then the repo's examples/workflows (dev hosts).
pub fn workflow_search_dirs() -> Vec<std::path::PathBuf> {
    let mut dirs = vec![workflows_dir()];
    if let Ok(manifest) = std::env::var("FOX_OS_EXAMPLES_DIR") {
        dirs.push(manifest.into());
    }
    dirs
}

/// Parse natural language into a minimal valid workflow. Deterministic
/// keyword planner backing `foxctl palette` and the fox-ui command bar —
/// a local planner agent replaces this later; the shape is identical.
pub fn nl_to_workflow(text: &str) -> AgentWorkflow {
    let lower = text.to_ascii_lowercase();
    let mut trigger = Trigger::manual();
    let mut nodes: Vec<WorkflowNode> = Vec::new();
    let mut edges: Vec<Edge> = Vec::new();

    let watch_path = extract_path(&lower);
    if lower.contains("watch") || lower.contains("monitor") {
        let mut t = Trigger {
            trigger_type: TriggerType::FsWatch,
            path: watch_path.clone(),
            glob: Some(extract_glob(&lower).unwrap_or_else(|| "*".into())),
            schedule: None,
            url: None,
        };
        if t.path.is_none() { t.path = Some("~/Downloads".into()); }
        trigger = t;
    } else if lower.contains("every") || lower.contains("cron") || lower.contains("daily") {
        trigger = Trigger { trigger_type: TriggerType::Cron, path: None, glob: None,
                            schedule: Some("0 9 * * *".into()), url: None };
    }

    let model_id = if lower.contains("32b") || lower.contains("big") || lower.contains("deep") {
        "qwen2.5-32b-instruct"
    } else if lower.contains("cpu") || lower.contains("small") || lower.contains("fast") {
        "qwen2.5-3b-instruct"
    } else {
        "qwen2.5-7b-instruct"
    };
    let level = if lower.contains("airgap") || lower.contains("no network") || lower.contains("offline") {
        SpectrumLevel::L1
    } else if lower.contains("swarm") || lower.contains("multi-agent") {
        SpectrumLevel::L4
    } else {
        SpectrumLevel::L2
    };
    let network = if lower.contains("no network") || lower.contains("airgap") || lower.contains("offline") {
        NetworkMode::Airgapped
    } else {
        NetworkMode::LanOnly
    };

    nodes.push(WorkflowNode {
        id: "agent".into(),
        node_type: NodeKind::Agent,
        role: Some("Planner".into()),
        model: Some(ModelRef { provider: "sparkdash".into(), model_id: model_id.into(),
                               node_affinity: "local-first".into() }),
        isolation: Some(IsolationPolicy {
            filesystem: FilesystemScope {
                ro: watch_path.into_iter().collect(),
                rw: vec!["/tmp/fox-work".into()],
            },
            allow_tools: vec![],
            spectrum_level: None,
        }),
        approval_gate: None,
        tool: None,
        command: None,
        agent_id: None,
    });
    edges.push(Edge { from: "trigger".into(), to: "agent".into(), condition: None });

    if lower.contains("csv") || lower.contains("invoice") || lower.contains("extract") {
        nodes.push(WorkflowNode {
            id: "writer".into(),
            node_type: NodeKind::Agent,
            role: Some("LedgerWriter".into()),
            model: Some(ModelRef { provider: "sparkdash".into(), model_id: "qwen2.5-32b-instruct".into(),
                                   node_affinity: "local-first".into() }),
            isolation: Some(IsolationPolicy {
                filesystem: FilesystemScope { ro: vec!["/tmp/fox-work".into()], rw: vec!["~/Documents".into()] },
                allow_tools: vec!["csv_append".into()],
                spectrum_level: None,
            }),
            approval_gate: Some(ApprovalGate { enabled: true, on_actions: vec!["csv_append".into()] }),
            tool: None,
            command: None,
            agent_id: None,
        });
        edges.push(Edge { from: "agent".into(), to: "writer".into(), condition: None });
    }

    AgentWorkflow {
        api_version: default_api_version(),
        kind: default_kind(),
        metadata: WorkflowMetadata {
            name: slugify(text),
            description: Some(text.to_string()),
            tags: vec!["generated".into(), "palette".into()],
        },
        trigger,
        policy: Policy { spectrum_level: level, network, eval_gate: EvalGate::default(), constitution: None, auto_critic: false, wallet_id: None, egress: None, human_control: None },
        nodes,
        edges,
    }
}

fn extract_path(lower: &str) -> Option<String> {
    for tok in lower.split_whitespace() {
        let t = tok.trim_matches(|c| c == '"' || c == '\'' || c == ',' || c == ':');
        if t.starts_with("~/") || t.starts_with('/') {
            return Some(t.to_string());
        }
    }
    if lower.contains("downloads") { return Some("~/Downloads".into()); }
    None
}

fn extract_glob(lower: &str) -> Option<String> {
    for tok in lower.split_whitespace() {
        let t = tok.trim_matches(|c| c == '"' || c == '\'');
        if t.starts_with("*.") { return Some(t.to_string()); }
    }
    None
}

fn slugify(text: &str) -> String {
    let mut out = String::new();
    let mut last_dash = true;
    for c in text.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash {
            out.push('-');
            last_dash = true;
        }
        if out.len() >= 40 { break; }
    }
    let trimmed = out.trim_end_matches('-');
    if trimmed.is_empty() { "workflow".to_string() } else { trimmed.to_string() }
}

/// Convenience: workflow name -> file path inside a workflows dir.
pub fn workflow_path(dir: &Path, name: &str) -> std::path::PathBuf {
    dir.join(format!("{name}.yaml"))
}

pub type WorkflowMap = HashMap<String, AgentWorkflow>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn example_invoice_workflow_validates() {
        let yaml = r#"
apiVersion: fox.os/v1alpha1
kind: AgentWorkflow
metadata:
  name: invoice-extractor
  description: Watch Downloads for PDFs and extract totals locally
  tags: [finance, local-only]
trigger:
  type: fs_watch
  path: ~/Downloads
  glob: "*.pdf"
policy:
  spectrum_level: L2
  network: airgapped
  eval_gate:
    require_preflight: true
    block_on_silent_compromise: true
    max_privacy_risk_index: 0.05
nodes:
  - id: router
    type: agent
    role: Classifier
    model:
      provider: sparkdash
      model_id: qwen2.5-7b-instruct
      node_affinity: local-first
    isolation:
      filesystem:
        ro: [~/Downloads]
        rw: [/tmp/fox-work]
      allow_tools: [pdf_reader]
  - id: writer
    type: agent
    role: LedgerWriter
    model:
      provider: sparkdash
      model_id: qwen2.5-32b-instruct
    isolation:
      filesystem:
        ro: [/tmp/fox-work]
        rw: [~/Documents/Invoices]
      allow_tools: [csv_append]
    approval_gate:
      enabled: true
      on_actions: [csv_append]
edges:
  - from: trigger
    to: router
  - from: router
    to: writer
    condition: "output.is_invoice == true"
"#;
        let wf = AgentWorkflow::from_yaml_str(yaml).unwrap();
        assert_eq!(wf.validate(), Ok(()));
        let roundtrip = wf.to_yaml().unwrap();
        let wf2 = AgentWorkflow::from_yaml_str(&roundtrip).unwrap();
        assert_eq!(wf, wf2);
    }

    #[test]
    fn validation_catches_bad_edges_and_levels() {
        let mut wf = nl_to_workflow("watch ~/Downloads for invoices every day, no network access");
        assert_eq!(wf.trigger.trigger_type, TriggerType::FsWatch);
        assert_eq!(wf.policy.network, NetworkMode::Airgapped);
        assert!(wf.validate().is_ok());
        wf.edges.push(Edge { from: "ghost".into(), to: "agent".into(), condition: None });
        let errs = wf.validate().unwrap_err();
        assert!(errs.iter().any(|e| e.contains("ghost")), "{errs:?}");
    }

    #[test]
    fn formal_gate_catches_unreachable_cycle_and_unguarded_egress() {
        let mut wf = nl_to_workflow("watch ~/Downloads for invoices every day, no network access");
        // Unreachable node.
        let mut orphan = wf.nodes[0].clone();
        orphan.id = "orphan".into();
        wf.nodes.push(orphan);
        let errs = wf.validate().unwrap_err();
        assert!(errs.iter().any(|e| e.contains("unreachable")), "{errs:?}");
        wf.nodes.retain(|n| n.id != "orphan");
        // Cycle.
        let (a, b) = (wf.nodes[0].id.clone(), wf.nodes[1].id.clone());
        wf.edges.push(Edge { from: b.clone(), to: a.clone(), condition: None });
        let errs = wf.validate().unwrap_err();
        assert!(errs.iter().any(|e| e.contains("cycle")), "{errs:?}");
        wf.edges.retain(|e| !(e.from == b && e.to == a));
        // Unguarded network tool, then gated by an approval node downstream.
        let mut tool = wf.nodes[0].clone();
        tool.id = "poster".into();
        tool.node_type = NodeKind::McpTool;
        tool.tool = Some("http_post".into());
        tool.approval_gate = None;
        wf.nodes.push(tool);
        wf.edges.push(Edge { from: a.clone(), to: "poster".into(), condition: None });
        let errs = wf.validate().unwrap_err();
        assert!(errs.iter().any(|e| e.contains("exfiltration")), "{errs:?}");
        let mut gate = wf.nodes[1].clone();
        gate.id = "gate".into();
        gate.node_type = NodeKind::ApprovalGate;
        wf.nodes.push(gate);
        wf.edges.push(Edge { from: "poster".into(), to: "gate".into(), condition: None });
        assert!(wf.validate().is_ok(), "{:?}", wf.validate());
    }

    #[test]
    fn spectrum_level_roundtrip() {
        for (s, lvl) in [("L0", SpectrumLevel::L0), ("l5", SpectrumLevel::L5)] {
            assert_eq!(s.parse::<SpectrumLevel>().unwrap(), lvl);
            assert_eq!(lvl.to_string().to_ascii_lowercase(), s.to_ascii_lowercase());
        }
        assert!("L9".parse::<SpectrumLevel>().is_err());
    }
}
