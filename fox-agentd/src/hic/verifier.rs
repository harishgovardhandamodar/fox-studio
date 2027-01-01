use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use fox_core::human_control::{AuthAssurance, HumanAttestation};

use super::registry::OperatorRegistry;

const MAX_CLOCK_SKEW_SECS: i64 = 300;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HicError {
    ExpiredChallenge,
    ActionHashMismatch,
    UntrustedOperator,
    HardwareAssuranceRequired,
    InvalidSignature,
    TimestampParse,
}

impl std::fmt::Display for HicError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = match self {
            HicError::ExpiredChallenge => "approval challenge expired (300s replay window)",
            HicError::ActionHashMismatch => "target_action_hash mismatch",
            HicError::UntrustedOperator => "untrusted operator key fingerprint",
            HicError::HardwareAssuranceRequired => "hardware-backed key required",
            HicError::InvalidSignature => "invalid operator signature",
            HicError::TimestampParse => "invalid RFC3339 timestamp",
        };
        write!(f, "{s}")
    }
}

#[derive(Debug, Clone)]
pub struct VerifiedAttestation {
    pub operator_id: String,
    pub auth_assurance: AuthAssurance,
    pub key_fingerprint: String,
}

/// Verify a human attestation fail-closed:
/// 1. timestamp skew <= 300s; 2. exact target_action_hash binding;
/// 3. trusted operator fingerprint; 4. hardware assurance if required;
/// 5. Ed25519 signature over canonical payload (or WebAuthn UV signature
///    over authenticatorData || SHA-256(clientDataJSON) with UP+UV flags
///    and challenge = base64url(target_action_hash)).
pub fn verify_human_attestation(
    att: &HumanAttestation,
    expected_action_hash: &str,
    require_hw: bool,
    registry: &OperatorRegistry,
) -> Result<VerifiedAttestation, HicError> {
    let ts = chrono::DateTime::parse_from_rfc3339(&att.timestamp_utc)
        .map_err(|_| HicError::TimestampParse)?;
    let now = chrono::Utc::now();
    if (now - ts.with_timezone(&chrono::Utc)).num_seconds().abs() > MAX_CLOCK_SKEW_SECS {
        return Err(HicError::ExpiredChallenge);
    }
    if att.target_action_hash != expected_action_hash {
        return Err(HicError::ActionHashMismatch);
    }
    let op = registry.get(&att.key_fingerprint).ok_or(HicError::UntrustedOperator)?;
    if op.operator_id != att.operator_id {
        return Err(HicError::UntrustedOperator);
    }
    if require_hw && !att.auth_assurance.hardware_backed() {
        return Err(HicError::HardwareAssuranceRequired);
    }

    let sig = B64.decode(&att.signature_b64).map_err(|_| HicError::InvalidSignature)?;

    if att.auth_assurance == AuthAssurance::WebAuthnUv {
        let cd_b64 = att.webauthn_client_data_b64.as_deref().ok_or(HicError::InvalidSignature)?;
        let ad_b64 = att.webauthn_authenticator_data_b64.as_deref().ok_or(HicError::InvalidSignature)?;
        let cd = B64.decode(cd_b64).map_err(|_| HicError::InvalidSignature)?;
        let ad = B64.decode(ad_b64).map_err(|_| HicError::InvalidSignature)?;
        if ad.len() < 37 {
            return Err(HicError::InvalidSignature);
        }
        // Flags byte at offset 32: UP (0x01) + UV (0x04) must both be set.
        if ad[32] & 0x05 != 0x05 {
            return Err(HicError::InvalidSignature);
        }
        let cd_json: serde_json::Value = serde_json::from_slice(&cd).map_err(|_| HicError::InvalidSignature)?;
        let expected_challenge = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .encode(expected_action_hash.as_bytes());
        let actual_challenge = cd_json.get("challenge").and_then(|v| v.as_str()).unwrap_or("");
        if actual_challenge.trim_end_matches('=') != expected_challenge.trim_end_matches('=') {
            return Err(HicError::ActionHashMismatch);
        }
        let mut signed_data = ad.clone();
        signed_data.extend_from_slice(&fox_core::ledger::sha256_hex(&cd).as_bytes());
        let vk = VerifyingKey::from_bytes(
            &<[u8; 32]>::try_from(B64.decode(&op.public_key_b64).map_err(|_| HicError::InvalidSignature)?.as_slice())
                .map_err(|_| HicError::InvalidSignature)?
        ).map_err(|_| HicError::InvalidSignature)?;
        let sig_bytes: [u8; 64] = sig.as_slice().try_into().map_err(|_| HicError::InvalidSignature)?;
        vk.verify(&signed_data, &Signature::from_bytes(&sig_bytes)).map_err(|_| HicError::InvalidSignature)?;
    } else {
        let raw = B64.decode(&op.public_key_b64).map_err(|_| HicError::InvalidSignature)?;
        let vk = VerifyingKey::from_bytes(
            &<[u8; 32]>::try_from(raw.as_slice()).map_err(|_| HicError::InvalidSignature)?
        ).map_err(|_| HicError::InvalidSignature)?;
        let sig_bytes: [u8; 64] = sig.as_slice().try_into().map_err(|_| HicError::InvalidSignature)?;
        vk.verify(&att.canonical_payload(), &Signature::from_bytes(&sig_bytes))
            .map_err(|_| HicError::InvalidSignature)?;
    }

    Ok(VerifiedAttestation {
        operator_id: att.operator_id.clone(),
        auth_assurance: att.auth_assurance,
        key_fingerprint: att.key_fingerprint.clone(),
    })
}
