//! Zero-trust egress rules (`fox.os/v1alpha1`): path/method/host-scoped
//! credential injection mediated out-of-process by fox-agentd. Agents only
//! ever hold ephemeral dummy tokens; real secrets are swapped in flight by
//! the proxy and never enter agent memory, env, or the ledger.

use serde::{Deserialize, Serialize};

fn default_true() -> bool { true }
fn default_action() -> String { "deny".to_string() }
fn default_path_prefixes() -> Vec<String> { vec!["/".to_string()] }
fn default_api_version() -> String { "fox.os/v1alpha1".to_string() }
fn default_kind_wrap() -> String { "AgentWrapPolicy".to_string() }
fn default_tripwire_action() -> String { "hard_kill".to_string() }

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EgressRule {
    /// Bare hostname, e.g. "api.anthropic.com" (no scheme, no port, no wildcard).
    pub host: String,
    /// Allowed HTTP methods (empty = any).
    #[serde(default)]
    pub methods: Vec<String>,
    /// Allowed path prefixes (default: everything under "/").
    #[serde(default = "default_path_prefixes")]
    pub path_prefixes: Vec<String>,
    /// Secret source: `keychain://<service>/<account>`, `tpm://<label>`,
    /// or `env://<VAR>` (dev/Linux fallback). Never a literal secret.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret_ref: Option<String>,
    /// Header the real secret is injected into (e.g. "x-api-key", "Authorization").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inject_header: Option<String>,
    /// Optional literal prefix before the secret (e.g. "Bearer ").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inject_prefix: Option<String>,
    /// Env var in the agent process that carries the ephemeral dummy token
    /// (e.g. "ANTHROPIC_API_KEY"). The real secret never enters the env.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env_var: Option<String>,
    /// Run the Prompt Airlock over outbound bodies before forwarding.
    #[serde(default = "default_true")]
    pub airlock_inspect: bool,
    /// Attach a signed `X-Fox-Agent-Attestation` header (fox.os/attestation/v1)
    /// to approved requests. Requires a configured proxy signing key.
    #[serde(default)]
    pub attest: bool,
    /// Enforce destination robots.txt/llms.txt etiquette before forwarding.
    #[serde(default)]
    pub enforce_etiquette: bool,
    /// Per-domain request-rate cap (requests/minute, per run grant).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rate_per_minute: Option<u32>,
}

impl EgressRule {
    pub fn matches(&self, method: &str, host: &str, path: &str) -> bool {
        // Hosts from a CONNECT authority may include a port; strip it.
        let host = host.rsplit_once(':').map(|(h, p)| if p.chars().all(|c| c.is_ascii_digit()) { h } else { host }).unwrap_or(host);
        self.host.eq_ignore_ascii_case(host)
            && (self.methods.is_empty() || self.methods.iter().any(|m| m.eq_ignore_ascii_case(method)))
            && self.path_prefixes.iter().any(|p| path.starts_with(p.as_str()))
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.host.trim().is_empty() {
            return Err("egress rule host is required".into());
        }
        if self.host.contains("://") || self.host.contains('/') || self.host.contains(':') || self.host.contains('*') {
            return Err(format!("egress rule host must be a bare hostname, got {:?}", self.host));
        }
        const VERBS: [&str; 9] = ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS", "TRACE", "CONNECT"];
        for m in &self.methods {
            if !VERBS.contains(&m.to_ascii_uppercase().as_str()) {
                return Err(format!("egress rule method {m:?} is not a valid HTTP method"));
            }
        }
        if let Some(r) = &self.secret_ref {
            if !(r.starts_with("keychain://") || r.starts_with("tpm://") || r.starts_with("env://")) {
                return Err(format!("egress secret_ref must use keychain://, tpm:// or env:// scheme, got {r:?}"));
            }
            if self.inject_header.is_none() {
                return Err("egress rule with secret_ref must set inject_header".into());
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EgressPolicy {
    /// "deny" (default, fail-closed) or "allow" (rules are audit-only).
    #[serde(default = "default_action")]
    pub default_action: String,
    #[serde(default)]
    pub egress_rules: Vec<EgressRule>,
}

impl Default for EgressPolicy {
    fn default() -> Self {
        Self { default_action: default_action(), egress_rules: Vec::new() }
    }
}

impl EgressPolicy {
    pub fn validate(&self) -> Result<(), String> {
        if self.default_action != "deny" && self.default_action != "allow" {
            return Err(format!("egress default_action must be deny|allow, got {:?}", self.default_action));
        }
        for r in &self.egress_rules {
            r.validate()?;
        }
        Ok(())
    }

    pub fn match_rule(&self, method: &str, host: &str, path: &str) -> Option<&EgressRule> {
        self.egress_rules.iter().find(|r| r.matches(method, host, path))
    }
}

/// In-memory grant issued to one run: dummy token mapped to egress rules.
/// Never persisted and never logged (the token is a bearer credential for
/// the loopback proxy only, scoped to one run and its rules).
#[derive(Debug, Clone)]
pub struct EphemeralGrant {
    pub run_id: String,
    pub spiffe_id: String,
    pub dummy_token: String,
    pub policy: EgressPolicy,
    /// Operator class stamped into outbound attestations.
    pub operator_class: crate::attestation::OperatorClass,
    /// SHA-256 hex of the governing egress policy JSON (attestation claim).
    pub policy_digest: String,
    /// Governance wallet bound to this grant, when the run has one.
    pub wallet_id: Option<String>,
}

/// Portable bundle for wrapping a third-party CLI agent (`foxctl wrap`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AgentWrapPolicy {
    #[serde(rename = "apiVersion", default = "default_api_version")]
    pub api_version: String,
    #[serde(default = "default_kind_wrap")]
    pub kind: String,
    pub metadata: WrapMetadata,
    pub spec: WrapSpec,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WrapMetadata {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WrapSpec {
    /// Harness profile name, e.g. "opencode", "claude", "codex", "custom".
    pub harness: String,
    #[serde(default)]
    pub filesystem: WrapFilesystem,
    #[serde(default)]
    pub network: EgressPolicy,
    #[serde(default)]
    pub governance: WrapGovernance,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct WrapFilesystem {
    #[serde(default)]
    pub cow_snapshot: bool,
    #[serde(default)]
    pub rollback_on_trip: bool,
    #[serde(default)]
    pub read_only_paths: Vec<String>,
    #[serde(default)]
    pub read_write_paths: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct WrapWallet {
    #[serde(default)]
    pub inference_tokens: u64,
    #[serde(default)]
    pub steps: u64,
    #[serde(default)]
    pub memory_seconds: u64,
    /// TaskPriority snake_case name: swarm_l4|swarm_l3|human|orchestrator.
    #[serde(default)]
    pub priority: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct WrapCritic {
    #[serde(default)]
    pub fail_closed: bool,
    #[serde(default)]
    pub soft_kill_score: u8,
    #[serde(default)]
    pub hard_kill_score: u8,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WrapTripwire {
    pub id: String,
    /// Regex matched against wrapped-agent output/telemetry text.
    pub pattern: String,
    /// "hard_kill" (default) | "soft_kill" | "deny".
    #[serde(default = "default_tripwire_action")]
    pub action: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct WrapGovernance {
    #[serde(default)]
    pub wallet: WrapWallet,
    #[serde(default)]
    pub critic: WrapCritic,
    #[serde(default)]
    pub constitution_tripwires: Vec<WrapTripwire>,
}

impl AgentWrapPolicy {
    pub fn validate(&self) -> Result<(), Vec<String>> {
        let mut errors = Vec::new();
        if self.api_version != "fox.os/v1alpha1" {
            errors.push(format!("apiVersion must be fox.os/v1alpha1, got {:?}", self.api_version));
        }
        if self.kind != "AgentWrapPolicy" {
            errors.push(format!("kind must be AgentWrapPolicy, got {:?}", self.kind));
        }
        if self.metadata.name.trim().is_empty() {
            errors.push("metadata.name is required".into());
        }
        if self.spec.harness.trim().is_empty() {
            errors.push("spec.harness is required".into());
        }
        if let Err(e) = self.spec.network.validate() {
            errors.push(e);
        }
        for tw in &self.spec.governance.constitution_tripwires {
            if tw.id.trim().is_empty() {
                errors.push("tripwire id is required".into());
            }
            if let Err(e) = regex::Regex::new(&tw.pattern) {
                errors.push(format!("tripwire {:?} pattern invalid: {e}", tw.id));
            }
            if !["hard_kill", "soft_kill", "deny"].contains(&tw.action.as_str()) {
                errors.push(format!("tripwire {:?} action must be hard_kill|soft_kill|deny, got {:?}", tw.id, tw.action));
            }
        }
        if errors.is_empty() { Ok(()) } else { Err(errors) }
    }

    pub fn load(path: impl AsRef<std::path::Path>) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        let policy: AgentWrapPolicy = serde_yaml::from_str(&text).map_err(|e| e.to_string())?;
        policy.validate().map_err(|errs| errs.join("; "))?;
        Ok(policy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule() -> EgressRule {
        EgressRule {
            host: "api.anthropic.com".into(),
            methods: vec!["POST".into()],
            path_prefixes: vec!["/v1/messages".into()],
            secret_ref: Some("keychain://fox-studio/anthropic".into()),
            inject_header: Some("x-api-key".into()),
            inject_prefix: None,
            env_var: Some("ANTHROPIC_API_KEY".into()),
            airlock_inspect: true,
            attest: false,
            enforce_etiquette: false,
            rate_per_minute: None,
        }
    }

    #[test]
    fn matches_method_host_path() {
        let r = rule();
        assert!(r.matches("POST", "api.anthropic.com", "/v1/messages?x=1"));
        assert!(r.matches("post", "API.Anthropic.com:443", "/v1/messages"));
        assert!(!r.matches("GET", "api.anthropic.com", "/v1/messages"));
        assert!(!r.matches("POST", "api.openai.com", "/v1/messages"));
        assert!(!r.matches("POST", "api.anthropic.com", "/v1/other"));
    }

    #[test]
    fn validation_rejects_bad_rules() {
        let mut r = rule();
        r.host = "https://api.anthropic.com".into();
        assert!(r.validate().is_err());
        let mut r = rule();
        r.methods = vec!["FETCH".into()];
        assert!(r.validate().is_err());
        let mut r = rule();
        r.secret_ref = Some("AKIA-literal-secret".into());
        assert!(r.validate().is_err(), "literal secrets must be rejected");
        let mut r = rule();
        r.inject_header = None;
        assert!(r.validate().is_err());
        assert!(rule().validate().is_ok());
    }

    #[test]
    fn wrap_policy_yaml_roundtrip() {
        let yaml = r#"
apiVersion: fox.os/v1alpha1
kind: AgentWrapPolicy
metadata:
  name: opencode-standard
  version: "1.0.0"
spec:
  harness: opencode
  filesystem:
    cow_snapshot: true
    rollback_on_trip: true
    read_write_paths: ["/tmp/fox-work"]
  network:
    default_action: deny
    egress_rules:
      - host: "api.anthropic.com"
        methods: ["POST"]
        path_prefixes: ["/v1/messages"]
        secret_ref: "keychain://fox-studio/anthropic"
        inject_header: "x-api-key"
        env_var: "ANTHROPIC_API_KEY"
  governance:
    wallet:
      inference_tokens: 100000
      steps: 250
      priority: swarm_l4
    constitution_tripwires:
      - id: no-private-key
        pattern: "BEGIN .* PRIVATE KEY"
        action: hard_kill
"#;
        let p: AgentWrapPolicy = serde_yaml::from_str(yaml).unwrap();
        p.validate().unwrap();
        assert_eq!(p.spec.network.egress_rules.len(), 1);
        assert_eq!(p.spec.governance.wallet.inference_tokens, 100000);
    }
}
