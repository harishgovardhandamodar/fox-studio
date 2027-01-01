//! `fox.os/attestation/v1` — outbound agent attestation protocol.
//!
//! Every governed outbound HTTP request mediated by fox-agentd's egress
//! proxy can carry a compact, URL-safe, Ed25519-signed header token
//! (`X-Fox-Agent-Attestation: base64url(payload).base64url(signature)`)
//! binding the request to a SPIFFE workload identity, operator class,
//! governing-policy digest, and the run's receipt — with a 60-second
//! replay window and destination-host binding. Inbound verifiers
//! (the `fox-gate` crate) check the signature against trusted public
//! keys and classify traffic without trusting the client.
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64URL, Engine as _};
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const ATTESTATION_HEADER: &str = "x-fox-agent-attestation";
pub const ATTESTATION_VERSION: &str = "fox.os/attestation/v1";
/// Default (and maximum recommended) attestation lifetime, seconds.
pub const ATTESTATION_TTL_SECS: u64 = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum OperatorClass {
    /// Active HITL session / user-prompted interactive task.
    HumanDelegated,
    /// Unattended scheduled or background swarm task.
    AutonomousSwarm,
}

impl Default for OperatorClass {
    fn default() -> Self {
        OperatorClass::AutonomousSwarm
    }
}

impl OperatorClass {
    pub fn as_str(&self) -> &'static str {
        match self {
            OperatorClass::HumanDelegated => "human-delegated",
            OperatorClass::AutonomousSwarm => "autonomous-swarm",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AgentAttestationClaims {
    pub ver: String,            // "fox.os/attestation/v1"
    pub spiffe_id: String,      // e.g. "spiffe://fox-os.local/wrap/opencode-stand"
    pub operator_class: OperatorClass,
    pub policy_digest: String,  // SHA-256 hex of the governing policy JSON
    pub receipt_ref: String,    // run id linking to fox.os/receipt/v1
    pub target_host: String,    // bound to destination host (anti-replay across sites)
    pub iat: u64,               // issued-at, epoch seconds
    pub exp: u64,               // expiry, epoch seconds (iat + TTL)
    pub nonce: String,          // random hex nonce
    pub key_id: String,         // SHA-256(public key)[..8] hex fingerprint
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AttestationVerifyError {
    MalformedToken,
    InvalidSignature,
    UnsupportedVersion,
    Expired,
    HostMismatch,
}

impl std::fmt::Display for AttestationVerifyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = match self {
            Self::MalformedToken => "malformed attestation token",
            Self::InvalidSignature => "invalid attestation signature",
            Self::UnsupportedVersion => "unsupported attestation version",
            Self::Expired => "attestation expired",
            Self::HostMismatch => "attestation target host mismatch",
        };
        write!(f, "{s}")
    }
}

impl AgentAttestationClaims {
    /// Sign the canonical claims into `base64url(payload).base64url(sig)`.
    pub fn sign(&self, signing_key: &SigningKey) -> Result<String, serde_json::Error> {
        let payload_bytes = serde_json::to_vec(self)?;
        let sig: Signature = signing_key.sign(&payload_bytes);
        Ok(format!("{}.{}", B64URL.encode(&payload_bytes), B64URL.encode(sig.to_bytes())))
    }

    /// Verify signature, version, expiry window, and host binding.
    pub fn verify(
        token: &str,
        verifying_key: &VerifyingKey,
        expected_host: &str,
        now_secs: u64,
    ) -> Result<Self, AttestationVerifyError> {
        let (payload_b64, sig_b64) = token.split_once('.').ok_or(AttestationVerifyError::MalformedToken)?;
        let payload_bytes = B64URL.decode(payload_b64).map_err(|_| AttestationVerifyError::MalformedToken)?;
        let sig_bytes = B64URL.decode(sig_b64).map_err(|_| AttestationVerifyError::MalformedToken)?;
        let sig = Signature::from_slice(&sig_bytes).map_err(|_| AttestationVerifyError::InvalidSignature)?;
        verifying_key.verify(&payload_bytes, &sig).map_err(|_| AttestationVerifyError::InvalidSignature)?;
        let claims: Self = serde_json::from_slice(&payload_bytes).map_err(|_| AttestationVerifyError::MalformedToken)?;
        if claims.ver != ATTESTATION_VERSION {
            return Err(AttestationVerifyError::UnsupportedVersion);
        }
        if now_secs > claims.exp {
            return Err(AttestationVerifyError::Expired);
        }
        if !claims.target_host.eq_ignore_ascii_case(expected_host) {
            return Err(AttestationVerifyError::HostMismatch);
        }
        Ok(claims)
    }

    /// Public-key fingerprint: first 8 bytes of SHA-256(public key), hex.
    pub fn compute_key_id(verifying_key: &VerifyingKey) -> String {
        let digest = Sha256::digest(verifying_key.as_bytes());
        digest[..8].iter().map(|b| format!("{b:02x}")).collect()
    }
}

/// Generate a fresh signing key (OsRng).
pub fn generate_signing_key() -> SigningKey {
    SigningKey::generate(&mut rand::rngs::OsRng)
}

/// Hex-encode a signing key's 32-byte seed (for 0600 at-rest key files —
/// never log this value).
pub fn signing_key_to_hex(key: &SigningKey) -> String {
    key.to_bytes().iter().map(|b| format!("{b:02x}")).collect()
}

/// Load a signing key from its 64-char hex seed.
pub fn signing_key_from_hex(hex_str: &str) -> Result<SigningKey, String> {
    let trimmed = hex_str.trim();
    if trimmed.len() != 64 || !trimmed.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("attestation seed must be 64 hex chars".into());
    }
    let mut seed = [0u8; 32];
    for i in 0..32 {
        seed[i] = u8::from_str_radix(&trimmed[i * 2..i * 2 + 2], 16).map_err(|e| e.to_string())?;
    }
    Ok(SigningKey::from_bytes(&seed))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_key() -> SigningKey {
        SigningKey::from_bytes(&[7u8; 32])
    }

    fn sample_claims(key_id: &str) -> AgentAttestationClaims {
        AgentAttestationClaims {
            ver: ATTESTATION_VERSION.to_string(),
            spiffe_id: "spiffe://fox-os.local/wrap/opencode-stand".into(),
            operator_class: OperatorClass::HumanDelegated,
            policy_digest: "a".repeat(64),
            receipt_ref: "run-123".into(),
            target_host: "api.anthropic.com".into(),
            iat: 1_700_000_000,
            exp: 1_700_000_060,
            nonce: "0123456789abcdef".into(),
            key_id: key_id.to_string(),
        }
    }

    #[test]
    fn sign_verify_roundtrip() {
        let key = test_key();
        let kid = AgentAttestationClaims::compute_key_id(&key.verifying_key());
        let claims = sample_claims(&kid);
        let token = claims.sign(&key).unwrap();
        let back = AgentAttestationClaims::verify(&token, &key.verifying_key(), "api.anthropic.com", 1_700_000_030).unwrap();
        assert_eq!(back, claims);
        // host binding is case-insensitive
        assert!(AgentAttestationClaims::verify(&token, &key.verifying_key(), "API.Anthropic.com", 1_700_000_030).is_ok());
    }

    #[test]
    fn verify_rejects_expired_host_tamper_and_wrong_key() {
        let key = test_key();
        let other = SigningKey::from_bytes(&[9u8; 32]);
        let kid = AgentAttestationClaims::compute_key_id(&key.verifying_key());
        let token = sample_claims(&kid).sign(&key).unwrap();
        assert_eq!(AgentAttestationClaims::verify(&token, &key.verifying_key(), "api.anthropic.com", 1_700_000_061), Err(AttestationVerifyError::Expired));
        assert_eq!(AgentAttestationClaims::verify(&token, &key.verifying_key(), "evil.example", 1_700_000_030), Err(AttestationVerifyError::HostMismatch));
        assert_eq!(AgentAttestationClaims::verify(&token, &other.verifying_key(), "api.anthropic.com", 1_700_000_030), Err(AttestationVerifyError::InvalidSignature));
        assert_eq!(AgentAttestationClaims::verify("not-a-token", &key.verifying_key(), "api.anthropic.com", 0), Err(AttestationVerifyError::MalformedToken));
        // tampered payload (flip a char in the payload segment)
        let mut tampered = token.clone();
        tampered.replace_range(10..11, if tampered.as_bytes()[10] == b'A' { "B" } else { "A" });
        assert!(AgentAttestationClaims::verify(&tampered, &key.verifying_key(), "api.anthropic.com", 1_700_000_030).is_err());
    }

    #[test]
    fn seed_hex_roundtrip() {
        let key = test_key();
        let hex = signing_key_to_hex(&key);
        assert_eq!(hex.len(), 64);
        let back = signing_key_from_hex(&hex).unwrap();
        assert_eq!(back.verifying_key(), key.verifying_key());
        assert!(signing_key_from_hex("zz").is_err());
    }

    #[test]
    fn deterministic_test_vector() {
        // Fixed seed + fixed claims => fixed token (Ed25519 is deterministic).
        // Pinned in docs/attestation-spec.md as the interoperability vector.
        let key = test_key();
        let kid = AgentAttestationClaims::compute_key_id(&key.verifying_key());
        let token = sample_claims(&kid).sign(&key).unwrap();
        assert_eq!(token, TEST_VECTOR_TOKEN);
    }

    /// Pinned interoperability vector (seed = 0x07*32, claims per test above).
    pub const TEST_VECTOR_TOKEN: &str = "eyJ2ZXIiOiJmb3gub3MvYXR0ZXN0YXRpb24vdjEiLCJzcGlmZmVfaWQiOiJzcGlmZmU6Ly9mb3gtb3MubG9jYWwvd3JhcC9vcGVuY29kZS1zdGFuZCIsIm9wZXJhdG9yX2NsYXNzIjoiaHVtYW4tZGVsZWdhdGVkIiwicG9saWN5X2RpZ2VzdCI6ImFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWEiLCJyZWNlaXB0X3JlZiI6InJ1bi0xMjMiLCJ0YXJnZXRfaG9zdCI6ImFwaS5hbnRocm9waWMuY29tIiwiaWF0IjoxNzAwMDAwMDAwLCJleHAiOjE3MDAwMDAwNjAsIm5vbmNlIjoiMDEyMzQ1Njc4OWFiY2RlZiIsImtleV9pZCI6ImZlODEyYzEyZjNhYjRjZTYifQ.bOXydfrwsBKlkRKz6WBPCEoXQ-8PXMNKynZkQWtT8xuV9pChPgE8L7BZrwtKXXxqk2Y9GXNuwOOi-MODqfAFDw";
}
