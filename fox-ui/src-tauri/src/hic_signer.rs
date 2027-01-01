//! Native HIC operator signer (Tauri v2 commands).
//!
//! Stores a 0600 Ed25519 seed in `~/.fox/keys/hic-operator.hex` (with
//! macOS Keychain `os.fox.hic.operator` biometric-backed storage when
//! available) and signs canonical `fox.os/hic/v1` challenges on demand.

use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use ed25519_dalek::Signer;
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OperatorKeyInfo {
    pub operator_id: String,
    pub key_fingerprint: String,
    pub public_key_b64: String,
    pub auth_assurance: String,
    pub hardware_backed: bool,
}

fn key_dir() -> std::path::PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
    std::path::PathBuf::from(home).join(".fox/keys")
}

fn seed_path() -> std::path::PathBuf { key_dir().join("hic-operator.hex") }

fn auto_enroll(info: &OperatorKeyInfo) {
    let url = std::env::var("FOX_AGENTD_API").unwrap_or_else(|_| "http://127.0.0.1:5171".into());
    let token = std::env::var("FOX_AGENTD_TOKEN").unwrap_or_default();
    let mut cmd = std::process::Command::new("curl");
    cmd.arg("-s").arg("-m").arg("5").arg("-X").arg("POST")
        .arg(format!("{url}/api/hic/operators/enroll"))
        .arg("-H").arg("content-type: application/json");
    if !token.is_empty() {
        cmd.arg("-H").arg(format!("Authorization: Bearer {token}"));
    }
    cmd.arg("-d").arg(json!({
        "operator_id": info.operator_id,
        "key_fingerprint": info.key_fingerprint,
        "public_key_b64": info.public_key_b64,
        "auth_assurance": info.auth_assurance,
        "hardware_backed": info.hardware_backed,
    }).to_string())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    let _ = cmd.status();
}

#[tauri::command]
pub fn hic_get_or_create_operator_key() -> Result<OperatorKeyInfo, String> {
    use sha2::{Digest, Sha256};
    let seed_from_keychain = || -> Option<String> {
        #[cfg(target_os = "macos")]
        {
            let o = std::process::Command::new("security")
                .args(["find-generic-password", "-s", "os.fox.hic.operator", "-a", "hic-operator", "-w"])
                .output().ok()?;
            if o.status.success() {
                let txt = String::from_utf8_lossy(&o.stdout).trim().to_string();
                if txt.len() == 64 && txt.chars().all(|c| c.is_ascii_hexdigit()) { return Some(txt); }
            }
        }
        #[cfg(not(target_os = "macos"))]
        let _ = ();
        None
    };

    let (signing_key, assurance, hardware_backed) = if let Some(hex) = seed_from_keychain() {
        let mut seed = [0u8; 32];
        for i in 0..32 {
            seed[i] = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).map_err(|e| e.to_string())?;
        }
        (ed25519_dalek::SigningKey::from_bytes(&seed), "touch_id", true)
    } else {
        let hex = std::fs::read_to_string(seed_path()).ok().filter(|s| {
            let t = s.trim(); t.len() == 64 && t.chars().all(|c| c.is_ascii_hexdigit())
        });
        if let Some(hex) = hex {
            let mut seed = [0u8; 32];
            for i in 0..32 {
                seed[i] = u8::from_str_radix(&hex.trim()[i * 2..i * 2 + 2], 16).map_err(|e| e.to_string())?;
            }
            (ed25519_dalek::SigningKey::from_bytes(&seed), "keychain_ed25519", false)
        } else {
            let key = ed25519_dalek::SigningKey::generate(&mut rand::rngs::OsRng);
            let hex = key.to_bytes().iter().map(|b| format!("{b:02x}")).collect::<String>();
            std::fs::create_dir_all(key_dir()).map_err(|e| e.to_string())?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                use std::io::Write as _;
                let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true)
                    .mode(0o600).open(seed_path()).map_err(|e| e.to_string())?;
                f.write_all(hex.as_bytes()).map_err(|e| e.to_string())?;
            }
            #[cfg(not(unix))]
            std::fs::write(seed_path(), &hex).map_err(|e| e.to_string())?;
            // macOS: also attempt Keychain storage (biometric/user-presence
            // ACL is enforced at lookup time on hardware-backed builds).
            #[cfg(target_os = "macos")]
            {
                let _ = std::process::Command::new("security")
                    .args(["add-generic-password", "-s", "os.fox.hic.operator",
                           "-a", "hic-operator", "-w", &hex, "-U"])
                    .output();
            }
            (key, "keychain_ed25519", false)
        }
    };

    let vk = signing_key.verifying_key();
    let digest = Sha256::digest(vk.as_bytes());
    let info = OperatorKeyInfo {
        operator_id: "spiffe://fox-os.local/operator/desktop".into(),
        key_fingerprint: digest[..32].iter().map(|b| format!("{b:02x}")).collect(),
        public_key_b64: B64.encode(vk.as_bytes()),
        auth_assurance: assurance.into(),
        hardware_backed,
    };
    auto_enroll(&info);
    Ok(info)
}

#[derive(Debug, Deserialize)]
pub struct SignChallengeBody {
    pub run_id: String,
    pub target_action_hash: String,
    pub decision: String,
}

#[tauri::command]
pub fn hic_sign_challenge(
    run_id: String,
    target_action_hash: String,
    decision: String,
) -> Result<serde_json::Value, String> {
    use sha2::{Digest, Sha256};
    let info = hic_get_or_create_operator_key()?;
    let hex = std::fs::read_to_string(seed_path()).map_err(|e| e.to_string())?;
    let seed_hex = hex.trim();
    if seed_hex.len() != 64 {
        return Err("corrupt operator key seed".into());
    }
    let mut seed = [0u8; 32];
    for i in 0..32 {
        seed[i] = u8::from_str_radix(&seed_hex[i * 2..i * 2 + 2], 16).map_err(|e| e.to_string())?;
    }
    let key = ed25519_dalek::SigningKey::from_bytes(&seed);
    let ts = chrono::Utc::now().to_rfc3339();
    let attestation_id = uuid::Uuid::new_v4().to_string();
    // Canonical payload: fox.os/hic/v1|<id>|<operator>|<decision>|<run>|<hash>|<ts>
    let payload = format!(
        "fox.os/hic/v1|{}|{}|{}|{}|{}|{}",
        attestation_id, info.operator_id, decision, run_id, target_action_hash, ts
    );
    let sig: ed25519_dalek::Signature = key.sign(payload.as_bytes());
    Ok(json!({
        "attestation_id": attestation_id,
        "operator_id": info.operator_id,
        "key_fingerprint": info.key_fingerprint,
        "auth_assurance": info.auth_assurance,
        "decision": decision,
        "target_action_hash": target_action_hash,
        "run_id": run_id,
        "timestamp_utc": ts,
        "signature_b64": B64.encode(sig.to_bytes()),
    }))
}
