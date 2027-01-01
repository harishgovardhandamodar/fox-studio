//! Signed Proof-of-Governance receipts: hardware posture + hash-chained
//! ledger proof + cognitive-governance metrics (critic / airlock / egress),
//! HMAC-signed so an auditor can verify — offline — that the guardian stack
//! was active and un-tampered for a run. Raw secrets never appear here.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::ledger::sha256_hex;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GovernanceReceipt {
    pub schema_version: String, // "fox.os/receipt/v1"
    pub run_id: String,
    pub spiffe_id: String,
    pub started_at: String,
    pub finished_at: String,
    pub outcome: RunOutcome,
    pub hardware_attestation: HardwarePosture,
    /// SHA-256 of the canonical workflow/wrap policy JSON for the run.
    pub policy_digest_sha256: String,
    pub ledger_proof: LedgerSliceProof,
    pub cognitive_summary: CognitiveGovernanceMetrics,
    #[serde(default)]
    pub artifact_hashes: Vec<ArtifactDigest>,
    pub signature: ReceiptSignature,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunOutcome {
    Completed,
    SoftKilled,
    HardKilled,
    RolledBack,
    Denied,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HardwarePosture {
    /// e.g. "macos-aarch64" | "linux-x86_64".
    pub platform: String,
    /// TPM PCR digest when present (Linux/TPM); None on macOS by design.
    pub tpm_pcr_digest: Option<String>,
    /// macOS Keychain reachable (memory master key resolvable).
    pub keychain_attested: bool,
    /// "sandbox-exec" | "direct-shell" (macOS) — Linux reports its driver.
    pub sandbox_mode: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LedgerSliceProof {
    pub first_entry_hash: String,
    pub last_entry_hash: String,
    pub entry_count: u64,
    pub chain_verified: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CognitiveGovernanceMetrics {
    pub critic_evaluations: u32,
    pub max_critic_risk_score: u8,
    pub airlock_redactions: u32,
    pub airlock_rejections: u32,
    pub egress_allowed: u32,
    pub egress_denied: u32,
    pub constitution_violations: u32,
    pub eval_gate_pass_rate: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArtifactDigest {
    pub path: String,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReceiptSignature {
    /// "hmac-sha256" (ed25519 reserved for a future keyed deployment).
    pub algorithm: String,
    pub key_id: String,
    pub payload_sha256: String,
    pub signature_b64: String,
}

impl GovernanceReceipt {
    /// Canonical payload digest: SHA-256 over the JSON serialization with
    /// the signature block zeroed out (deterministic struct field order).
    pub fn payload_digest(&self) -> String {
        let mut clone = self.clone();
        clone.signature = ReceiptSignature {
            algorithm: String::new(),
            key_id: String::new(),
            payload_sha256: String::new(),
            signature_b64: String::new(),
        };
        let canonical = serde_json::to_string(&clone).unwrap_or_default();
        sha256_hex(canonical.as_bytes())
    }

    /// Sign in place: payload digest + HMAC-SHA256(key, digest) base64.
    pub fn sign(&mut self, key: &[u8], key_id: &str) {
        let digest = self.payload_digest();
        let sig = hmac_sha256_b64(key, digest.as_bytes());
        self.signature = ReceiptSignature {
            algorithm: "hmac-sha256".to_string(),
            key_id: key_id.to_string(),
            payload_sha256: digest,
            signature_b64: sig,
        };
    }

    /// Verify payload integrity + signature against `key`.
    pub fn verify(&self, key: &[u8]) -> bool {
        if self.signature.algorithm != "hmac-sha256" {
            return false;
        }
        let digest = self.payload_digest();
        if digest != self.signature.payload_sha256 {
            return false;
        }
        let expected = hmac_sha256_b64(key, digest.as_bytes());
        // Constant-time-ish equality over the encoded signature.
        expected.len() == self.signature.signature_b64.len()
            && expected.bytes().zip(self.signature.signature_b64.bytes()).fold(0u8, |acc, (a, b)| acc | (a ^ b)) == 0
    }
}

/// RFC 2104 HMAC over SHA-256 (implemented directly: the `hmac` crate
/// release line tracks digest 0.10 while fox-core pins sha2 0.11).
pub fn hmac_sha256(key: &[u8], data: &[u8]) -> Vec<u8> {
    const BLOCK: usize = 64;
    let mut key_block = [0u8; BLOCK];
    if key.len() > BLOCK {
        let hashed = {
            let mut h = Sha256::new();
            h.update(key);
            h.finalize()
        };
        key_block[..32].copy_from_slice(&hashed);
    } else {
        key_block[..key.len()].copy_from_slice(key);
    }
    let ipad: Vec<u8> = key_block.iter().map(|b| b ^ 0x36).collect();
    let opad: Vec<u8> = key_block.iter().map(|b| b ^ 0x5c).collect();
    let mut inner = Sha256::new();
    inner.update(&ipad);
    inner.update(data);
    let inner_hash = inner.finalize();
    let mut outer = Sha256::new();
    outer.update(&opad);
    outer.update(&inner_hash);
    outer.finalize().to_vec()
}

pub fn hmac_sha256_b64(key: &[u8], data: &[u8]) -> String {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    STANDARD.encode(hmac_sha256(key, data))
}

pub fn sha256_of(bytes: &[u8]) -> String {
    sha256_hex(bytes)
}

/// Helper for callers: digest of an arbitrary JSON policy value.
pub fn policy_digest(policy: &serde_json::Value) -> String {
    sha256_hex(serde_json::to_string(policy).unwrap_or_default().as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> GovernanceReceipt {
        GovernanceReceipt {
            schema_version: "fox.os/receipt/v1".into(),
            run_id: "run-1".into(),
            spiffe_id: "spiffe://fox-os.local/wf/node".into(),
            started_at: "2027-01-01T00:00:00Z".into(),
            finished_at: "2027-01-01T00:01:00Z".into(),
            outcome: RunOutcome::Completed,
            hardware_attestation: HardwarePosture {
                platform: "macos-aarch64".into(),
                tpm_pcr_digest: None,
                keychain_attested: true,
                sandbox_mode: "sandbox-exec".into(),
            },
            policy_digest_sha256: "0".repeat(64),
            ledger_proof: LedgerSliceProof {
                first_entry_hash: "a".repeat(64),
                last_entry_hash: "b".repeat(64),
                entry_count: 3,
                chain_verified: true,
            },
            cognitive_summary: CognitiveGovernanceMetrics {
                critic_evaluations: 2,
                max_critic_risk_score: 42,
                ..Default::default()
            },
            artifact_hashes: vec![],
            signature: ReceiptSignature {
                algorithm: String::new(),
                key_id: String::new(),
                payload_sha256: String::new(),
                signature_b64: String::new(),
            },
        }
    }

    #[test]
    fn sign_verify_roundtrip_and_tamper() {
        let key = b"test-key-material";
        let mut r = sample();
        r.sign(key, "test-key");
        assert!(r.verify(key));
        assert!(!r.verify(b"wrong-key"));
        let mut tampered = r.clone();
        tampered.cognitive_summary.max_critic_risk_score = 99;
        assert!(!tampered.verify(key), "modified payload must fail");
        let mut tampered2 = r.clone();
        tampered2.ledger_proof.entry_count = 999;
        assert!(!tampered2.verify(key));
    }

    #[test]
    fn hmac_matches_rfc4231_vectors() {
        // Case 1: key = 20 bytes of 0x0b
        let hexof = |bs: &[u8]| bs.iter().map(|b| format!("{b:02x}")).collect::<String>();
        let out = hmac_sha256(&[0x0bu8; 20], b"Hi There");
        assert_eq!(hexof(&out), "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7");
        // Case 6: 131-byte key (longer than block size -> hashed first)
        let out = hmac_sha256(&[0xaau8; 131], b"Test Using Larger Than Block-Size Key - Hash Key First");
        assert_eq!(hexof(&out), "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54");
    }

    #[test]
    fn payload_digest_is_stable() {
        let r = sample();
        assert_eq!(r.payload_digest(), r.payload_digest());
        assert_eq!(r.payload_digest().len(), 64);
    }
}
