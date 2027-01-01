//! Verifiable Human-in-Control (HIC) policies & attestations (`fox.os/hic/v1`).
//!
//! Binds human oversight decisions to Ed25519 / WebAuthn signatures over a
//! canonical, hash-only payload. Raw prompts and secret values never appear
//! in attestations or ledger entries — decisions are bound strictly to
//! `target_action_hash` (SHA-256 of scrubbed payload + state).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutonomyTier {
    Supervised,
    BoundedAutonomy,
    Guardrailed,
}

impl AutonomyTier {
    pub fn as_str(&self) -> &'static str {
        match self {
            AutonomyTier::Supervised => "supervised",
            AutonomyTier::BoundedAutonomy => "bounded_autonomy",
            AutonomyTier::Guardrailed => "guardrailed",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthAssurance {
    TouchId,
    KeychainEd25519,
    TpmEd25519,
    WebAuthnUv,
    SoftwareEd25519,
}

impl AuthAssurance {
    /// Hardware-backed / user-verified assurance levels (accepted when
    /// `require_hardware_backed_key` is true).
    pub fn hardware_backed(&self) -> bool {
        matches!(self, AuthAssurance::TouchId | AuthAssurance::TpmEd25519 | AuthAssurance::WebAuthnUv)
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            AuthAssurance::TouchId => "touch_id",
            AuthAssurance::KeychainEd25519 => "keychain_ed25519",
            AuthAssurance::TpmEd25519 => "tpm_ed25519",
            AuthAssurance::WebAuthnUv => "webauthn_uv",
            AuthAssurance::SoftwareEd25519 => "software_ed25519",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HumanDecision {
    Approve,
    Deny,
    DenyAndKill,
    DowngradeAutonomy,
    OverrideBudget,
}

impl HumanDecision {
    pub fn as_str(&self) -> &'static str {
        match self {
            HumanDecision::Approve => "approve",
            HumanDecision::Deny => "deny",
            HumanDecision::DenyAndKill => "deny_and_kill",
            HumanDecision::DowngradeAutonomy => "downgrade_autonomy",
            HumanDecision::OverrideBudget => "override_budget",
        }
    }
}

fn default_critic_escalation() -> u8 { 45 }
fn default_approval_timeout() -> u64 { 300 }

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HumanGatePolicy {
    pub tier: AutonomyTier,
    #[serde(default)]
    pub require_hardware_backed_key: bool,
    #[serde(default)]
    pub max_unattended_spend_usd: f64,
    #[serde(default = "default_critic_escalation")]
    pub critic_escalation_score: u8,
    #[serde(default)]
    pub gated_capabilities: Vec<String>,
    #[serde(default = "default_approval_timeout")]
    pub approval_timeout_secs: u64,
}

impl Default for HumanGatePolicy {
    fn default() -> Self {
        Self {
            tier: AutonomyTier::Supervised,
            require_hardware_backed_key: false,
            max_unattended_spend_usd: 0.0,
            critic_escalation_score: default_critic_escalation(),
            gated_capabilities: Vec::new(),
            approval_timeout_secs: default_approval_timeout(),
        }
    }
}

impl HumanGatePolicy {
    /// Formal policy checks: escalation must happen strictly below the
    /// semantic critic's SoftKill threshold (60), and approval timeouts
    /// must be positive (silence is never consent).
    pub fn validate(&self) -> Result<(), Vec<String>> {
        let mut errors = Vec::new();
        if self.critic_escalation_score >= 60 {
            errors.push(format!(
                "critic_escalation_score {} must be < 60 (critic SoftKill threshold)",
                self.critic_escalation_score
            ));
        }
        if self.approval_timeout_secs == 0 {
            errors.push("approval_timeout_secs must be > 0 (auto-deny on timeout)".into());
        }
        if self.max_unattended_spend_usd < 0.0 || !self.max_unattended_spend_usd.is_finite() {
            errors.push("max_unattended_spend_usd must be a finite non-negative number".into());
        }
        if errors.is_empty() { Ok(()) } else { Err(errors) }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HumanAttestation {
    pub attestation_id: String,
    pub operator_id: String,
    /// Hex SHA-256 of the Ed25519 public key (or WebAuthn credential id).
    pub key_fingerprint: String,
    pub auth_assurance: AuthAssurance,
    pub decision: HumanDecision,
    /// SHA-256 of scrubbed payload + state — never raw prompts/secrets.
    pub target_action_hash: String,
    pub run_id: String,
    /// RFC3339 timestamp.
    pub timestamp_utc: String,
    /// Standard base64 of the Ed25519 (or WebAuthn) signature.
    pub signature_b64: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub webauthn_client_data_b64: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub webauthn_authenticator_data_b64: Option<String>,
}

impl HumanAttestation {
    /// Deterministic canonical signing payload (UTF-8 bytes). The exact
    /// format is an open interoperability contract:
    /// `fox.os/hic/v1|{attestation_id}|{operator_id}|{decision}|{run_id}|{target_action_hash}|{timestamp_utc}`
    pub fn canonical_payload(&self) -> Vec<u8> {
        format!(
            "fox.os/hic/v1|{}|{}|{}|{}|{}|{}",
            self.attestation_id,
            self.operator_id,
            self.decision.as_str(),
            self.run_id,
            self.target_action_hash,
            self.timestamp_utc
        )
        .into_bytes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> HumanAttestation {
        HumanAttestation {
            attestation_id: "att-1".into(),
            operator_id: "spiffe://fox-os.local/operator/test".into(),
            key_fingerprint: "ab".repeat(32),
            auth_assurance: AuthAssurance::TouchId,
            decision: HumanDecision::Approve,
            target_action_hash: "cd".repeat(32),
            run_id: "run-42".into(),
            timestamp_utc: "2027-01-01T00:00:00Z".into(),
            signature_b64: "sig".into(),
            webauthn_client_data_b64: None,
            webauthn_authenticator_data_b64: None,
        }
    }

    #[test]
    fn canonical_payload_is_deterministic_and_hash_bound() {
        let a = sample();
        let b = sample();
        assert_eq!(a.canonical_payload(), b.canonical_payload());
        assert_eq!(
            String::from_utf8(a.canonical_payload()).unwrap(),
            format!("fox.os/hic/v1|att-1|spiffe://fox-os.local/operator/test|approve|run-42|{}|2027-01-01T00:00:00Z", "cd".repeat(32))
        );
        let mut changed = sample();
        changed.target_action_hash = "00".repeat(32);
        assert_ne!(a.canonical_payload(), changed.canonical_payload());
    }

    #[test]
    fn policy_validation_rejects_late_escalation_and_zero_timeout() {
        let mut p = HumanGatePolicy::default();
        assert!(p.validate().is_ok());
        p.critic_escalation_score = 60;
        assert!(p.validate().is_err(), "escalation must precede SoftKill(60)");
        p.critic_escalation_score = 45;
        p.approval_timeout_secs = 0;
        assert!(p.validate().is_err(), "zero timeout must be rejected");
        p.approval_timeout_secs = 300;
        p.max_unattended_spend_usd = -1.0;
        assert!(p.validate().is_err());
    }

    #[test]
    fn formal_validator_enforces_human_gate_or_interceptor() {
        use crate::{AgentWorkflow, NetworkMode, NodeKind, Policy, SpectrumLevel, Trigger, WorkflowMetadata, WorkflowNode, Edge};
        let base = |hic: HumanGatePolicy, nodes: Vec<WorkflowNode>, interceptor: bool| AgentWorkflow {
            api_version: "fox.os/v1alpha1".into(),
            kind: "AgentWorkflow".into(),
            metadata: WorkflowMetadata { name: "hic-test".into(), description: None, tags: vec![] },
            trigger: Trigger::manual(),
            policy: Policy {
                spectrum_level: SpectrumLevel::L2,
                network: NetworkMode::LanOnly,
                eval_gate: Default::default(),
                constitution: None,
                auto_critic: false,
                wallet_id: None,
                egress: if interceptor { Some(crate::EgressPolicy { default_action: "deny".into(), egress_rules: vec![] }) } else { None },
                human_control: Some(hic),
            },
            nodes: nodes.clone(),
            edges: {
                let mut e = vec![Edge { from: "trigger".into(), to: "actor".into(), condition: None }];
                if nodes.iter().any(|n| n.id == "gate") {
                    e.push(Edge { from: "actor".into(), to: "gate".into(), condition: None });
                }
                e
            },
        };
        let mut hic = HumanGatePolicy {
            tier: AutonomyTier::Supervised,
            gated_capabilities: vec!["wallet:sign".into()],
            ..Default::default()
        };
        let gated_node = || WorkflowNode {
            id: "actor".into(), node_type: NodeKind::Agent, role: Some("Trader".into()),
            model: None,
            isolation: Some(crate::IsolationPolicy {
                filesystem: Default::default(),
                allow_tools: vec!["wallet:sign".into()],
                spectrum_level: None,
            }),
            approval_gate: None, tool: None, command: None, agent_id: None,
        };
        // No HumanGate and no runtime interceptor -> rejected
        assert!(base(hic.clone(), vec![gated_node()], false).validate().is_err());
        // Runtime egress interceptor present -> allowed
        assert!(base(hic.clone(), vec![gated_node()], true).validate().is_ok());
        // Explicit HumanGate node -> allowed
        let mut nodes = vec![gated_node()];
        nodes.push(WorkflowNode {
            id: "gate".into(), node_type: NodeKind::ApprovalGate,
            role: Some("HumanGate".into()), model: None, isolation: None,
            approval_gate: Some(crate::ApprovalGate { enabled: true, on_actions: vec![] }),
            tool: None, command: None, agent_id: None,
        });
        assert!(base(hic.clone(), nodes, false).validate().is_ok());
        // Guardrailed tier bypasses the gate requirement
        hic.tier = AutonomyTier::Guardrailed;
        assert!(base(hic, vec![gated_node()], false).validate().is_ok());
    }

    #[test]
    fn assurance_hardware_backed_semantics() {
        assert!(AuthAssurance::TouchId.hardware_backed());
        assert!(AuthAssurance::TpmEd25519.hardware_backed());
        assert!(AuthAssurance::WebAuthnUv.hardware_backed());
        assert!(!AuthAssurance::KeychainEd25519.hardware_backed());
        assert!(!AuthAssurance::SoftwareEd25519.hardware_backed());
    }

    #[test]
    fn serde_roundtrip_and_snake_case() {
        let p = HumanGatePolicy::default();
        let y = serde_yaml::to_string(&p).unwrap();
        assert!(y.contains("bounded") == false);
        let back: HumanGatePolicy = serde_yaml::from_str(&y).unwrap();
        assert_eq!(back, p);
        let a = sample();
        let j = serde_json::to_string(&a).unwrap();
        assert!(j.contains("\"touch_id\""));
        assert_eq!(serde_json::from_str::<HumanAttestation>(&j).unwrap(), a);
    }
}
