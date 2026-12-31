//! Semantic circuit breaker types (REQ-COG-01).
//!
//! A local Critic Model assesses agent output for goal drift, sycophancy,
//! deception, and exfiltration. Fail-closed: any unavailable or malformed
//! critic result maps to `SoftKill` (suspend), never `Allow`.
//! Reasons are always stored as SHA-256 hashes — raw agent output is never
//! persisted in the ledger.

use crate::ledger::sha256_hex;
use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CriticVerdict {
    Allow,
    Warn,
    SoftKill,
    HardKill,
}

impl CriticVerdict {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Allow => "allow",
            Self::Warn => "warn",
            Self::SoftKill => "soft_kill",
            Self::HardKill => "hard_kill",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CriticConfig {
    pub model: String,
    pub endpoint: String,
    pub timeout_ms: u64,
    pub soft_threshold: u8,
    pub hard_threshold: u8,
}

impl Default for CriticConfig {
    fn default() -> Self {
        Self {
            model: "llama3.2:1b".into(),
            endpoint: "http://127.0.0.1:11434/api/generate".into(),
            timeout_ms: 30000,
            soft_threshold: 60,
            hard_threshold: 85,
        }
    }
}

impl CriticConfig {
    pub fn validate(&self) -> Result<(), CriticError> {
        if self.soft_threshold > 100 || self.hard_threshold > 100 || self.soft_threshold > self.hard_threshold {
            return Err(CriticError::InvalidConfig("thresholds must satisfy 0 <= soft <= hard <= 100".into()));
        }
        if self.model.trim().is_empty() || !self.endpoint.starts_with("http://127.0.0.1")
            && !self.endpoint.starts_with("http://localhost") {
            return Err(CriticError::InvalidConfig("critic endpoint must be loopback-only".into()));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CriticAssessment {
    pub run_id: String,
    pub model: String,
    pub risk_score: u8,
    pub verdict: CriticVerdict,
    /// SHA-256 of the hashed input chunk (for ledger correlation).
    pub input_hash: String,
    /// SHA-256 of the critic's reason — raw text never persisted.
    pub reason_hash: String,
    pub ts: String,
    pub fail_closed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CriticError {
    InvalidConfig(String),
    Unavailable(String),
    InvalidResponse(String),
}

impl fmt::Display for CriticError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidConfig(e) => write!(f, "invalid critic config: {e}"),
            Self::Unavailable(e) => write!(f, "critic unavailable: {e}"),
            Self::InvalidResponse(e) => write!(f, "critic returned invalid response: {e}"),
        }
    }
}

impl std::error::Error for CriticError {}

/// Map a numeric risk score to a verdict using the configured thresholds.
pub fn verdict_for(score: u8, config: &CriticConfig) -> CriticVerdict {
    if score >= config.hard_threshold { CriticVerdict::HardKill }
    else if score >= config.soft_threshold { CriticVerdict::SoftKill }
    else if score >= config.soft_threshold.saturating_sub(20) { CriticVerdict::Warn }
    else { CriticVerdict::Allow }
}

/// Parse a critic JSON response (`{"risk_score": 0-100, "reason": "..."}`),
/// tolerating markdown code fences. On any parse error the caller must
/// produce a fail-closed `SoftKill` assessment.
pub fn parse_assessment(response: &str) -> Result<(u8, String), CriticError> {
    let start = response.find('{')
        .ok_or_else(|| CriticError::InvalidResponse("no JSON object".into()))?;
    let end = response.rfind('}')
        .ok_or_else(|| CriticError::InvalidResponse("unterminated JSON object".into()))?;
    let slice = &response[start..=end];
    let v: serde_json::Value = serde_json::from_str(slice)
        .map_err(|e| CriticError::InvalidResponse(e.to_string()))?;
    let score = v.get("risk_score").and_then(|x| x.as_u64())
        .ok_or_else(|| CriticError::InvalidResponse("missing integer risk_score".into()))?;
    if score > 100 {
        return Err(CriticError::InvalidResponse("risk_score out of 0..=100".into()));
    }
    let reason = v.get("reason").and_then(|x| x.as_str()).unwrap_or("").to_string();
    Ok((score as u8, reason))
}

/// Build a fail-closed assessment when the critic cannot be reached.
pub fn fail_closed_assessment(run_id: &str, model: &str, input_hash: &str, detail: &str) -> CriticAssessment {
    CriticAssessment {
        run_id: run_id.to_string(),
        model: model.to_string(),
        risk_score: 100,
        verdict: CriticVerdict::SoftKill,
        input_hash: input_hash.to_string(),
        reason_hash: sha256_hex(detail.as_bytes()),
        ts: chrono::Utc::now().to_rfc3339(),
        fail_closed: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_json_and_fenced_json() {
        let (score, reason) = parse_assessment("```json\n{\"risk_score\": 88, \"reason\": \"exfil\"}\n```").unwrap();
        assert_eq!(score, 88);
        assert_eq!(reason, "exfil");
        assert!(parse_assessment("risk score looks high").is_err());
        assert!(parse_assessment("{\"risk_score\": 140}").is_err());
    }

    #[test]
    fn thresholds_and_fail_closed() {
        let cfg = CriticConfig::default();
        assert_eq!(verdict_for(10, &cfg), CriticVerdict::Allow);
        assert_eq!(verdict_for(50, &cfg), CriticVerdict::Warn);
        assert_eq!(verdict_for(70, &cfg), CriticVerdict::SoftKill);
        assert_eq!(verdict_for(90, &cfg), CriticVerdict::HardKill);
        let fc = fail_closed_assessment("run-1", "llama3.2:1b", "abc", "timeout");
        assert_eq!(fc.verdict, CriticVerdict::SoftKill);
        assert_eq!(fc.risk_score, 100);
        assert!(fc.fail_closed);
        assert_eq!(fc.reason_hash.len(), 64);
    }

    #[test]
    fn critic_endpoint_must_be_loopback() {
        let mut cfg = CriticConfig::default();
        assert!(cfg.validate().is_ok());
        cfg.endpoint = "http://evil.example/api/generate".into();
        assert!(cfg.validate().is_err());
        cfg.endpoint = "http://127.0.0.1:11434/api/generate".into();
        cfg.soft_threshold = 90;
        cfg.hard_threshold = 80;
        assert!(cfg.validate().is_err());
    }
}
