//! fox-gate — inbound edge verifier for `fox.os/attestation/v1`.
//!
//! Classifies every request into HUMAN, VERIFIED_AGENT, or UNVERIFIED_BOT
//! so analytics pipelines (GA4, Plausible, PostHog) stop counting governed
//! agents and rogue scrapers as human pageviews. Pure and portable: runs
//! natively (Axum/Nginx-adjacent middleware) or as WebAssembly at the edge
//! (`worker` feature, Cloudflare Workers).

use std::collections::HashMap;

use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use ed25519_dalek::VerifyingKey;
use fox_core::attestation::{AgentAttestationClaims, OperatorClass, ATTESTATION_HEADER};
use serde::{Deserialize, Serialize};

#[cfg(feature = "worker")]
pub mod worker;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum TrafficClass {
    Human,
    VerifiedAgent,
    UnverifiedBot,
}

impl TrafficClass {
    pub fn as_str(&self) -> &'static str {
        match self {
            TrafficClass::Human => "HUMAN",
            TrafficClass::VerifiedAgent => "VERIFIED_AGENT",
            TrafficClass::UnverifiedBot => "UNVERIFIED_BOT",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GateDecision {
    pub traffic_class: TrafficClass,
    pub operator_class: Option<OperatorClass>,
    pub spiffe_id: Option<String>,
    pub receipt_ref: Option<String>,
    pub bot_risk_score: u8, // 0..=100
    pub analytics_should_count_human: bool,
    pub reason: String,
}

pub struct FoxGateVerifier {
    trusted_keys: HashMap<String, VerifyingKey>,
    pub bot_block_threshold: u8,
}

impl Default for FoxGateVerifier {
    fn default() -> Self {
        Self::new(60)
    }
}

impl FoxGateVerifier {
    pub fn new(bot_block_threshold: u8) -> Self {
        Self { trusted_keys: HashMap::new(), bot_block_threshold }
    }

    /// Trust an Ed25519 public key given as standard base64 (32 bytes).
    pub fn add_trusted_key_b64(&mut self, pubkey_b64: &str) -> Result<(), String> {
        let bytes = B64.decode(pubkey_b64.trim()).map_err(|e| e.to_string())?;
        self.add_trusted_key_bytes(&bytes)
    }

    pub fn add_trusted_key_bytes(&mut self, bytes: &[u8]) -> Result<(), String> {
        let arr: [u8; 32] = bytes.try_into().map_err(|_| "Ed25519 public key must be 32 bytes".to_string())?;
        let vk = VerifyingKey::from_bytes(&arr).map_err(|e| e.to_string())?;
        let key_id = AgentAttestationClaims::compute_key_id(&vk);
        self.trusted_keys.insert(key_id, vk);
        Ok(())
    }

    pub fn trusted_key_count(&self) -> usize {
        self.trusted_keys.len()
    }

    /// Classify one request from its headers. `now_secs` is epoch seconds.
    pub fn classify_request(
        &self,
        headers: &HashMap<String, String>,
        host: &str,
        now_secs: u64,
    ) -> GateDecision {
        let norm: HashMap<String, &str> = headers
            .iter()
            .map(|(k, v)| (k.to_ascii_lowercase(), v.as_str()))
            .collect();

        // 1. Cryptographic agent attestation (key_id-routed when possible).
        if let Some(token) = norm.get(ATTESTATION_HEADER) {
            let candidates: Vec<&VerifyingKey> = match extract_key_id(token) {
                Some(kid) => self.trusted_keys.get(&kid).into_iter().collect(),
                None => self.trusted_keys.values().collect(),
            };
            for vk in candidates {
                if let Ok(claims) = AgentAttestationClaims::verify(token, vk, host, now_secs) {
                    return GateDecision {
                        traffic_class: TrafficClass::VerifiedAgent,
                        operator_class: Some(claims.operator_class),
                        spiffe_id: Some(claims.spiffe_id),
                        receipt_ref: Some(claims.receipt_ref),
                        bot_risk_score: 0,
                        analytics_should_count_human: false,
                        reason: "Valid fox.os/attestation/v1 signature".into(),
                    };
                }
            }
            return GateDecision {
                traffic_class: TrafficClass::UnverifiedBot,
                operator_class: None,
                spiffe_id: None,
                receipt_ref: None,
                bot_risk_score: 95,
                analytics_should_count_human: false,
                reason: "Invalid, expired, or untrusted X-Fox-Agent-Attestation header".into(),
            };
        }

        // 2. Headless/automation scoring for unattested requests.
        let score = score_headless_signals(&norm);
        if score >= self.bot_block_threshold {
            GateDecision {
                traffic_class: TrafficClass::UnverifiedBot,
                operator_class: None,
                spiffe_id: None,
                receipt_ref: None,
                bot_risk_score: score,
                analytics_should_count_human: false,
                reason: format!("Unattested automation signals (score {score}/100)"),
            }
        } else {
            GateDecision {
                traffic_class: TrafficClass::Human,
                operator_class: None,
                spiffe_id: None,
                receipt_ref: None,
                bot_risk_score: score,
                analytics_should_count_human: true,
                reason: "Standard browser posture".into(),
            }
        }
    }
}

fn extract_key_id(token: &str) -> Option<String> {
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64URL, Engine as _};
    let payload_b64 = token.split_once('.')?.0;
    let bytes = B64URL.decode(payload_b64).ok()?;
    let v: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    v.get("key_id")?.as_str().map(|s| s.to_string())
}

fn score_headless_signals(headers: &HashMap<String, &str>) -> u8 {
    let mut score: u8 = 0;
    let ua = headers.get("user-agent").copied().unwrap_or("").to_ascii_lowercase();

    if ua.is_empty() {
        score = score.saturating_add(45);
    }

    const AUTOMATION_TOKENS: &[&str] = &[
        "headlesschrome",
        "playwright",
        "puppeteer",
        "selenium",
        "python-urllib",
        "python-requests",
        "aiohttp",
        "httpx",
        "curl/",
        "wget/",
        "go-http-client",
        "scrapy",
        "gptbot",
        "claudebot",
        "bytespider",
        "ccbot",
    ];
    if AUTOMATION_TOKENS.iter().any(|tok| ua.contains(tok)) {
        score = score.saturating_add(75);
    }

    // Real interactive browsers send Accept-Language and Sec-Fetch-* headers.
    if !headers.contains_key("accept-language") {
        score = score.saturating_add(25);
    }
    if ua.contains("mozilla/5.0") && !headers.contains_key("sec-fetch-mode") {
        score = score.saturating_add(20);
    }

    score.min(100)
}

#[cfg(test)]
mod tests {
    use super::*;
    use fox_core::attestation::ATTESTATION_VERSION;

    fn headers(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    fn signed_token(operator: OperatorClass, exp_delta: i64) -> String {
        let key = ed25519_dalek::SigningKey::from_bytes(&[7u8; 32]);
        let now = 1_700_000_100u64;
        let claims = AgentAttestationClaims {
            ver: ATTESTATION_VERSION.to_string(),
            spiffe_id: "spiffe://fox-os.local/wrap/opencode-stand".into(),
            operator_class: operator,
            policy_digest: "a".repeat(64),
            receipt_ref: "run-123".into(),
            target_host: "example.com".into(),
            iat: now - 10,
            exp: (now as i64 + exp_delta) as u64,
            nonce: "0123456789abcdef".into(),
            key_id: AgentAttestationClaims::compute_key_id(&key.verifying_key()),
        };
        claims.sign(&key).unwrap()
    }

    fn verifier_with_test_key() -> FoxGateVerifier {
        let key = ed25519_dalek::SigningKey::from_bytes(&[7u8; 32]);
        let mut v = FoxGateVerifier::new(60);
        v.add_trusted_key_bytes(key.verifying_key().as_bytes()).unwrap();
        v
    }

    #[test]
    fn verified_agent_passes_with_claims() {
        let v = verifier_with_test_key();
        let tok = signed_token(OperatorClass::HumanDelegated, 60);
        let d = v.classify_request(&headers(&[("X-Fox-Agent-Attestation", &tok)]), "example.com", 1_700_000_100);
        assert_eq!(d.traffic_class, TrafficClass::VerifiedAgent);
        assert_eq!(d.operator_class, Some(OperatorClass::HumanDelegated));
        assert!(d.spiffe_id.as_deref().unwrap().contains("opencode"));
        assert_eq!(d.receipt_ref.as_deref(), Some("run-123"));
        assert!(!d.analytics_should_count_human);
    }

    #[test]
    fn expired_or_forged_attestation_is_bot() {
        let v = verifier_with_test_key();
        let expired = signed_token(OperatorClass::AutonomousSwarm, -10);
        let d = v.classify_request(&headers(&[("x-fox-agent-attestation", &expired)]), "example.com", 1_700_000_100);
        assert_eq!(d.traffic_class, TrafficClass::UnverifiedBot);
        assert_eq!(d.bot_risk_score, 95);
        // Valid signature but wrong host binding
        let tok = signed_token(OperatorClass::HumanDelegated, 60);
        let d = v.classify_request(&headers(&[("x-fox-agent-attestation", &tok)]), "other.example", 1_700_000_100);
        assert_eq!(d.traffic_class, TrafficClass::UnverifiedBot);
    }

    #[test]
    fn headless_playwright_is_bot_browser_is_human() {
        let v = FoxGateVerifier::new(60);
        let bot = v.classify_request(&headers(&[
            ("User-Agent", "Mozilla/5.0 (X11; Linux x86_64) HeadlessChrome/126.0"),
        ]), "example.com", 1_700_000_100);
        assert_eq!(bot.traffic_class, TrafficClass::UnverifiedBot);
        assert!(bot.bot_risk_score >= 60);

        let human = v.classify_request(&headers(&[
            ("User-Agent", "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15"),
            ("Accept-Language", "en-US,en;q=0.9"),
            ("Sec-Fetch-Mode", "navigate"),
        ]), "example.com", 1_700_000_100);
        assert_eq!(human.traffic_class, TrafficClass::Human);
        assert!(human.analytics_should_count_human);
    }

    #[test]
    fn bare_curl_is_bot_empty_ua_scores_high() {
        let v = FoxGateVerifier::new(60);
        let d = v.classify_request(&headers(&[("User-Agent", "curl/8.7.1")]), "example.com", 1_700_000_100);
        assert_eq!(d.traffic_class, TrafficClass::UnverifiedBot);
        let d2 = v.classify_request(&headers(&[]), "example.com", 1_700_000_100);
        // Empty UA (45) + missing Accept-Language (25) = 70 >= threshold.
        assert_eq!(d2.traffic_class, TrafficClass::UnverifiedBot);
    }
}
