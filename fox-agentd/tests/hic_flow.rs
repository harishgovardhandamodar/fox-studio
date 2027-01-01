//! HIC cryptographic verifier integration tests (fail-closed semantics).
//! Run: RUSTFLAGS="-C link-arg=-ld_classic" cargo test -p fox-agentd --test hic_flow

use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use ed25519_dalek::{Signature, Signer, SigningKey};
use fox_core::human_control::{AuthAssurance, HumanAttestation, HumanDecision};

#[path = "../src/hic/verifier.rs"]
mod verifier;
#[path = "../src/hic/registry.rs"]
mod registry;

fn key_and_att(decision: HumanDecision, target_hash: &str, signer: &SigningKey) -> HumanAttestation {
    let fp = fox_core::ledger::sha256_hex(signer.verifying_key().as_bytes());
    let mut att = HumanAttestation {
        attestation_id: uuid::Uuid::new_v4().to_string(),
        operator_id: "spiffe://fox-os.local/operator/test".into(),
        key_fingerprint: fp,
        auth_assurance: AuthAssurance::TouchId,
        decision,
        target_action_hash: target_hash.to_string(),
        run_id: "run-hic-test".into(),
        timestamp_utc: chrono::Utc::now().to_rfc3339(),
        signature_b64: String::new(),
        webauthn_client_data_b64: None,
        webauthn_authenticator_data_b64: None,
    };
    let sig: Signature = signer.sign(&att.canonical_payload());
    att.signature_b64 = B64.encode(sig.to_bytes());
    att
}

#[test]
fn valid_sign_off_and_tamper_failures() {
    let signer = SigningKey::from_bytes(&[11u8; 32]);
    let mut reg = registry::OperatorRegistry::in_memory();
    let op = registry::RegisteredOperator {
        operator_id: "spiffe://fox-os.local/operator/test".into(),
        key_fingerprint: fox_core::ledger::sha256_hex(signer.verifying_key().as_bytes()),
        public_key_b64: B64.encode(signer.verifying_key().as_bytes()),
        auth_assurance: AuthAssurance::TouchId,
        hardware_backed: true,
        enrolled_at: chrono::Utc::now().to_rfc3339(),
    };
    reg.enroll(op).unwrap();
    let expected = fox_core::ledger::sha256_hex(b"scrubbed action payload");

    // Valid sign-off
    let att = key_and_att(HumanDecision::Approve, &expected, &signer);
    assert!(verifier::verify_human_attestation(&att, &expected, true, &reg).is_ok());

    // Tampered target_action_hash (signature no longer covers it + mismatch)
    let mut tampered = att.clone();
    tampered.target_action_hash = fox_core::ledger::sha256_hex(b"other action");
    assert_eq!(
        verifier::verify_human_attestation(&tampered, &expected, true, &reg).unwrap_err(),
        verifier::HicError::ActionHashMismatch
    );

    // Forged signature from an unenrolled key
    let rogue = SigningKey::from_bytes(&[99u8; 32]);
    let forged = key_and_att(HumanDecision::Approve, &expected, &rogue);
    assert_eq!(
        verifier::verify_human_attestation(&forged, &expected, true, &reg).unwrap_err(),
        verifier::HicError::UntrustedOperator
    );

    // Trusted fingerprint, wrong signature (manual swap)
    let mut forged_sig = att.clone();
    forged_sig.signature_b64 = forged.signature_b64.clone();
    assert_eq!(
        verifier::verify_human_attestation(&forged_sig, &expected, true, &reg).unwrap_err(),
        verifier::HicError::InvalidSignature
    );

    // Expired timestamp (replay)
    let mut expired = att.clone();
    expired.timestamp_utc = (chrono::Utc::now() - chrono::Duration::seconds(600)).to_rfc3339();
    assert_eq!(
        verifier::verify_human_attestation(&expired, &expected, true, &reg).unwrap_err(),
        verifier::HicError::ExpiredChallenge
    );
}

#[test]
fn hardware_assurance_requirement_is_fail_closed() {
    let signer = SigningKey::from_bytes(&[12u8; 32]);
    let expected = fox_core::ledger::sha256_hex(b"action");
    let mut att = key_and_att(HumanDecision::Approve, &expected, &signer);
    att.auth_assurance = AuthAssurance::SoftwareEd25519;
    let fp = fox_core::ledger::sha256_hex(signer.verifying_key().as_bytes());
    let mut reg = registry::OperatorRegistry::in_memory();
    reg.enroll(registry::RegisteredOperator {
        operator_id: att.operator_id.clone(),
        key_fingerprint: fp,
        public_key_b64: B64.encode(signer.verifying_key().as_bytes()),
        auth_assurance: AuthAssurance::SoftwareEd25519,
        hardware_backed: false,
        enrolled_at: chrono::Utc::now().to_rfc3339(),
    }).unwrap();
    assert_eq!(
        verifier::verify_human_attestation(&att, &expected, true, &reg).unwrap_err(),
        verifier::HicError::HardwareAssuranceRequired
    );
    assert!(verifier::verify_human_attestation(&att, &expected, false, &reg).is_ok());
}

#[test]
fn canonical_payload_and_receipt_digest_interop() {
    let signer = SigningKey::from_bytes(&[13u8; 32]);
    let expected = fox_core::ledger::sha256_hex(b"receipt-linked action");
    let att = key_and_att(HumanDecision::DenyAndKill, &expected, &signer);
    let payload = String::from_utf8(att.canonical_payload()).unwrap();
    assert!(payload.starts_with("fox.os/hic/v1|"));
    assert!(payload.contains(&format!("|deny_and_kill|{}|{}|", att.run_id, expected)));

    // Receipt signing + tamper detection (fox.os/receipt/v1)
    let key = b"test-receipt-key-32-bytes!!";
    let mut receipt = fox_core::GovernanceReceipt {
        schema_version: "fox.os/receipt/v1".into(),
        run_id: att.run_id.clone(),
        spiffe_id: att.operator_id.clone(),
        started_at: "2027-01-01T00:00:00Z".into(),
        finished_at: "2027-01-01T00:01:00Z".into(),
        outcome: fox_core::RunOutcome::HardKilled,
        hardware_attestation: fox_core::HardwarePosture {
            platform: "macos-aarch64".into(),
            tpm_pcr_digest: None,
            keychain_attested: true,
            sandbox_mode: "sandbox-exec".into(),
        },
        policy_digest_sha256: "0".repeat(64),
        ledger_proof: fox_core::LedgerSliceProof {
            first_entry_hash: "a".repeat(64),
            last_entry_hash: "b".repeat(64),
            entry_count: 2,
            chain_verified: true,
        },
        cognitive_summary: Default::default(),
        artifact_hashes: vec![],
        signature: fox_core::ReceiptSignature {
            algorithm: String::new(), key_id: String::new(),
            payload_sha256: String::new(), signature_b64: String::new(),
        },
    };
    receipt.sign(key, "test-key");
    assert!(receipt.verify(key));
    let mut tampered = receipt.clone();
    tampered.ledger_proof.entry_count = 999;
    assert!(!tampered.verify(key));
}
