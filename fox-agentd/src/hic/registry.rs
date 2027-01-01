use serde::{Deserialize, Serialize};
use std::collections::HashMap;

use fox_core::human_control::AuthAssurance;

/// Path fixed by the HIC spec (~/.fox/trusted_operators.json), overridable.
pub fn registry_path() -> std::path::PathBuf {
    std::env::var("FOX_HIC_OPERATORS_FILE")
        .ok()
        .filter(|s| !s.is_empty())
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
            std::path::PathBuf::from(home).join(".fox/trusted_operators.json")
        })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RegisteredOperator {
    pub operator_id: String,
    pub key_fingerprint: String,
    /// Standard base64 of the 32-byte Ed25519 public key.
    pub public_key_b64: String,
    pub auth_assurance: AuthAssurance,
    pub hardware_backed: bool,
    pub enrolled_at: String,
}

#[derive(Debug, Clone, Default)]
pub struct OperatorRegistry {
    operators: HashMap<String, RegisteredOperator>,
    path: std::path::PathBuf,
}

impl OperatorRegistry {
    /// In-memory-only registry for unit/integration tests (no disk save).
    pub fn in_memory() -> Self {
        Self { operators: HashMap::new(), path: std::path::PathBuf::new() }
    }
}

impl OperatorRegistry {
    pub fn load() -> Self {
        let path = registry_path();
        let operators: HashMap<String, RegisteredOperator> = std::fs::read_to_string(&path)
            .ok()
            .and_then(|txt| serde_json::from_str(&txt).ok())
            .unwrap_or_default();
        Self { operators, path }
    }

    pub fn get(&self, fingerprint: &str) -> Option<&RegisteredOperator> {
        self.operators.get(&fingerprint.to_ascii_lowercase())
    }

    pub fn list(&self) -> Vec<RegisteredOperator> {
        let mut out: Vec<_> = self.operators.values().cloned().collect();
        out.sort_by(|a, b| a.operator_id.cmp(&b.operator_id));
        out
    }

    pub fn enroll(&mut self, op: RegisteredOperator) -> Result<(), String> {
        use base64::Engine as _;
        let raw = base64::engine::general_purpose::STANDARD.decode(&op.public_key_b64)
            .map_err(|_| "public_key_b64 must be valid base64".to_string())?;
        if raw.len() != 32 {
            return Err("Ed25519 public key must decode to 32 bytes".into());
        }
        let expected = fox_core::ledger::sha256_hex(&raw);
        if !expected.eq_ignore_ascii_case(&op.key_fingerprint) {
            return Err(format!("key_fingerprint mismatch: expected {}", &expected[..16]));
        }
        let _ = ed25519_dalek::VerifyingKey::from_bytes(
            &<[u8; 32]>::try_from(raw.as_slice()).unwrap()
        ).map_err(|e| format!("invalid Ed25519 public key: {e}"))?;
        self.operators.insert(op.key_fingerprint.to_ascii_lowercase(), op);
        self.save()
    }

    pub fn save(&self) -> Result<(), String> {
        if self.path.as_os_str().is_empty() {
            return Ok(()); // in-memory test registry
        }
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700));
            }
        }
        let bytes = serde_json::to_vec_pretty(&self.operators).map_err(|e| e.to_string())?;
        let tmp = self.path.with_extension(format!("tmp{}", std::process::id()));
        std::fs::write(&tmp, &bytes).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &self.path).map_err(|e| e.to_string())?;
        Ok(())
    }
}
