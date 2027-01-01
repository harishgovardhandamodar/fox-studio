//! Append-only, hash-chained audit ledger (REQ-OBS-01, REQ-PRIV-04, REQ-SAFE-05).
//!
//! Prompts, secrets and raw payloads are NEVER stored: callers supply a
//! SHA-256 `action_hash`, and metadata with secret-like keys is automatically
//! replaced by `<key>_hash` containing the SHA-256 of the value.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fmt;
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

/// Predecessor hash of the first entry.
pub const GENESIS_HASH: &str = "0000000000000000000000000000000000000000000000000000000000000000";

/// Lowercase hex SHA-256 digest.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

fn is_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

/// Detect credential-shaped values in free-text fields (e.g. an operator
/// reason containing `api_key=sk-...`). Used defensively in addition to
/// key-name checks so raw secrets never reach disk (REQ-PRIV-04).
pub fn looks_sensitive_value(v: &str) -> bool {
    let lower = v.to_ascii_lowercase();
    const ASSIGNMENTS: &[&str] = &[
        "api_key=", "api-key=", "apikey=", "secret=", "token=", "password=",
        "passwd=", "pwd=", "credential=", "authorization=", "private_key=",
        "api_key:", "api-key:", "apikey:", "secret:", "token:", "password:",
        "passwd:", "pwd:", "credential:", "authorization:", "private_key:",
        "bearer ",
    ];
    if ASSIGNMENTS.iter().any(|p| lower.contains(p)) { return true; }
    const PREFIXES: &[&str] = &["sk-", "ghp_", "gho_", "ghu_", "ghs_", "ghr_", "akia", "eyj"];
    if PREFIXES.iter().any(|p| lower.starts_with(p)) { return true; }
    v.split_whitespace().any(|word| {
        word.len() >= 24
            && word.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
            && word.chars().filter(|c| c.is_ascii_digit()).count() >= 3
            && word.chars().filter(|c| c.is_ascii_uppercase()).count() >= 3
    })
}

/// Sanitize operator metadata before it reaches disk. Any key whose name
/// suggests sensitive content, OR any value with a credential pattern, is
/// dropped and recorded as `<key>_hash` containing the SHA-256 of the value.
pub fn safe_metadata<I, K, V>(pairs: I) -> BTreeMap<String, String>
where
    I: IntoIterator<Item = (K, V)>,
    K: Into<String>,
    V: AsRef<str>,
{
    const SENSITIVE: &[&str] = &[
        "prompt", "secret", "token", "password", "passwd", "api_key", "apikey",
        "credential", "authorization", "auth", "cookie", "private_key",
        "payload", "body", "content", "query", "input",
    ];
    let mut out = BTreeMap::new();
    for (k, v) in pairs {
        let key = k.into();
        let value = v.as_ref();
        let lower = key.to_ascii_lowercase();
        if SENSITIVE.iter().any(|s| lower.contains(s)) || looks_sensitive_value(value) {
            out.insert(format!("{key}_hash"), sha256_hex(value.as_bytes()));
        } else {
            out.insert(key, value.to_string());
        }
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LedgerEventType {
    RunStarted,
    Decision,
    ToolInvocation,
    Approval,
    Anomaly,
    KillSwitch,
    Forensics,
    WalletCreated,
    BudgetExhausted,
    Preemption,
    SnapshotCreated,
    Rollback,
    CriticAssessment,
    EgressMediated,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LedgerEntry {
    pub seq: u64,
    pub ts: String,
    pub event_type: LedgerEventType,
    /// Agent/run/extension identifier — never a secret.
    pub actor: String,
    /// SHA-256 of the canonical action descriptor (no raw prompts/payloads).
    pub action_hash: String,
    /// Sanitized, non-sensitive metadata.
    pub metadata: BTreeMap<String, String>,
    pub prev_hash: String,
    pub hash: String,
}

impl LedgerEntry {
    pub fn new(
        seq: u64,
        event_type: LedgerEventType,
        actor: impl Into<String>,
        action_hash: impl Into<String>,
        metadata: BTreeMap<String, String>,
        prev_hash: impl Into<String>,
    ) -> Result<Self, LedgerError> {
        let action_hash = action_hash.into();
        if !is_sha256_hex(&action_hash) {
            return Err(LedgerError::InvalidActionHash);
        }
        let mut entry = Self {
            seq,
            ts: chrono::Utc::now().to_rfc3339(),
            event_type,
            actor: actor.into(),
            action_hash,
            metadata,
            prev_hash: prev_hash.into(),
            hash: String::new(),
        };
        entry.hash = entry.compute_hash();
        Ok(entry)
    }

    /// Canonical hash covers every field except `hash` itself. BTreeMap
    /// guarantees stable metadata key ordering.
    fn compute_hash(&self) -> String {
        let canonical = serde_json::json!({
            "seq": self.seq,
            "ts": self.ts,
            "event_type": self.event_type,
            "actor": self.actor,
            "action_hash": self.action_hash,
            "metadata": self.metadata,
            "prev_hash": self.prev_hash,
        });
        sha256_hex(canonical.to_string().as_bytes())
    }

    pub fn verify(&self, expected_prev: &str, expected_seq: u64) -> Result<(), LedgerError> {
        if self.seq != expected_seq {
            return Err(LedgerError::BadSequence { expected: expected_seq, got: self.seq });
        }
        if self.prev_hash != expected_prev {
            return Err(LedgerError::BrokenChain {
                seq: self.seq,
                expected_prev: expected_prev.to_string(),
                got_prev: self.prev_hash.clone(),
            });
        }
        if !is_sha256_hex(&self.action_hash) {
            return Err(LedgerError::InvalidActionHash);
        }
        if self.hash != self.compute_hash() {
            return Err(LedgerError::BadHash { seq: self.seq });
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LedgerError {
    Io(String),
    CorruptLine { line: usize, reason: String },
    BadSequence { expected: u64, got: u64 },
    BrokenChain { seq: u64, expected_prev: String, got_prev: String },
    BadHash { seq: u64 },
    InvalidActionHash,
    InvalidGenesis,
}

impl fmt::Display for LedgerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "ledger I/O error: {e}"),
            Self::CorruptLine { line, reason } => write!(f, "corrupt ledger line {line}: {reason}"),
            Self::BadSequence { expected, got } => write!(f, "ledger sequence gap: expected {expected}, got {got}"),
            Self::BrokenChain { seq, expected_prev, got_prev } => write!(
                f,
                "ledger chain broken at seq {seq}: expected prev {expected_prev}, got {got_prev}"
            ),
            Self::BadHash { seq } => write!(f, "ledger entry {seq} hash mismatch (tampered)"),
            Self::InvalidActionHash => write!(f, "ledger action_hash must be a lowercase sha256 hex digest"),
            Self::InvalidGenesis => write!(f, "ledger chain does not start from GENESIS_HASH"),
        }
    }
}

impl std::error::Error for LedgerError {}

impl From<std::io::Error> for LedgerError {
    fn from(e: std::io::Error) -> Self { Self::Io(e.to_string()) }
}

/// Verify a sequence of entries from genesis. Fails closed on any gap,
/// broken link, or tampered entry.
pub fn verify_chain(entries: &[LedgerEntry]) -> Result<(), LedgerError> {
    let mut prev = GENESIS_HASH;
    if let Some(first) = entries.first() {
        if first.prev_hash != GENESIS_HASH {
            return Err(LedgerError::InvalidGenesis);
        }
    }
    for (i, entry) in entries.iter().enumerate() {
        entry.verify(prev, (i as u64) + 1)?;
        prev = &entry.hash;
    }
    Ok(())
}

/// Default per-segment entry cap before the active file rotates into an
/// archived segment (`<stem>-<seq>.jsonl`). The hash chain continues
/// seamlessly: the first entry of each segment links to the previous
/// segment's tip. Override with `FOX_LEDGER_MAX_ENTRIES` (0 = never).
pub const DEFAULT_MAX_ENTRIES: usize = 100_000;

/// Append-only JSONL ledger backed by a single file. Opening a file with a
/// broken chain returns an error rather than silently continuing.
#[derive(Debug)]
pub struct Ledger {
    path: PathBuf,
    entries: Vec<LedgerEntry>,
    max_entries: usize,
    segment_seq: u64,
    segment_len: usize,
    /// Monotonic sequence source (entries.len() breaks after pruning).
    next_seq: u64,
}

impl Ledger {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, LedgerError> {
        let max = std::env::var("FOX_LEDGER_MAX_ENTRIES")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(DEFAULT_MAX_ENTRIES);
        Self::open_with_max(path, max)
    }

    pub fn open_with_max(path: impl AsRef<Path>, max_entries: usize) -> Result<Self, LedgerError> {
        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        // Load archived segments (ascending seq) followed by the active file.
        let mut segments: Vec<(u64, PathBuf)> = Vec::new();
        if let Some(dir) = path.parent() {
            let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            if let Ok(rd) = std::fs::read_dir(dir) {
                for e in rd.flatten() {
                    let name = e.file_name().to_string_lossy().into_owned();
                    if let Some(rest) = name.strip_prefix(&format!("{stem}-")).and_then(|r| r.strip_suffix(".jsonl")) {
                        if let Ok(seq) = rest.parse::<u64>() {
                            segments.push((seq, e.path()));
                        }
                    }
                }
            }
        }
        segments.sort_by_key(|(seq, _)| *seq);
        let mut entries = Vec::new();
        let mut load = |file_path: &Path, entries: &mut Vec<LedgerEntry>| -> Result<usize, LedgerError> {
            let mut count = 0usize;
            if path.exists() || file_path.exists() {
                let file = File::open(file_path)?;
                for (i, line) in BufReader::new(file).lines().enumerate() {
                    let line = line?;
                    if line.trim().is_empty() { continue; }
                    let entry: LedgerEntry = serde_json::from_str(&line)
                        .map_err(|e| LedgerError::CorruptLine { line: i + 1, reason: e.to_string() })?;
                    entries.push(entry);
                    count += 1;
                }
            }
            Ok(count)
        };
        for (_, seg_path) in &segments {
            load(seg_path, &mut entries)?;
        }
        let segment_len = load(&path.clone(), &mut entries)?;
        if !entries.is_empty() {
            verify_chain(&entries)?;
        }
        let segment_seq = segments.last().map(|(s, _)| s + 1).unwrap_or(1);
        let next_seq = entries.len() as u64 + 1;
        Ok(Self { path, entries, max_entries, segment_seq, segment_len, next_seq })
    }

    fn archive_path(&self, seq: u64) -> PathBuf {
        let stem = self.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "audit".to_string());
        self.path.with_file_name(format!("{stem}-{seq:06}.jsonl"))
    }

    /// Rotate the active file into the next archived segment. The chain
    /// continues: the next appended entry links to the current tip.
    fn rotate(&mut self) -> Result<(), LedgerError> {
        if self.path.exists() {
            let arch = self.archive_path(self.segment_seq);
            std::fs::rename(&self.path, &arch)?;
            self.segment_seq += 1;
            self.segment_len = 0;
        }
        Ok(())
    }

    /// Append one entry with a single `write + sync_all` (append-only).
    pub fn append(
        &mut self,
        event_type: LedgerEventType,
        actor: impl Into<String>,
        action_hash: impl Into<String>,
        metadata: BTreeMap<String, String>,
    ) -> Result<&LedgerEntry, LedgerError> {
        if self.max_entries > 0 && self.segment_len >= self.max_entries {
            self.rotate()?;
        }
        let seq = self.next_seq;
        let prev_hash = self.entries.last().map(|e| e.hash.clone()).unwrap_or_else(|| GENESIS_HASH.into());
        let entry = LedgerEntry::new(seq, event_type, actor, action_hash, metadata, prev_hash)?;
        let mut opts = OpenOptions::new();
        opts.create(true).append(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut f = opts.open(&self.path)?;
        writeln!(f, "{}", serde_json::to_string(&entry).map_err(|e| LedgerError::Io(e.to_string()))?)?;
        f.sync_all()?;
        self.segment_len += 1;
        self.next_seq += 1;
        self.entries.push(entry);
        // Bound in-memory retention to roughly the last two segments; the
        // full chain (archives + active) remains verifiable from disk.
        if self.max_entries > 0 && self.entries.len() > self.max_entries * 2 {
            let excess = self.entries.len() - self.max_entries;
            self.entries.drain(..excess);
        }
        Ok(self.entries.last().expect("entry just pushed"))
    }

    /// Re-verify the on-disk chain (detects out-of-band tampering).
    pub fn verify_file(path: impl AsRef<Path>) -> Result<(), LedgerError> {
        Self::open(path)?.verify()
    }

    pub fn verify(&self) -> Result<(), LedgerError> {
        // Disk is authoritative (in-memory retention may be pruned);
        // reopening verifies archives + active segment as one chain.
        Self::open_with_max(&self.path, self.max_entries).map(|_| ())
    }

    pub fn entries(&self) -> &[LedgerEntry] { &self.entries }
    pub fn tip_hash(&self) -> &str { self.entries.last().map(|e| e.hash.as_str()).unwrap_or(GENESIS_HASH) }
    pub fn path(&self) -> &Path { &self.path }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn h(s: &str) -> String { sha256_hex(s.as_bytes()) }

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        std::env::temp_dir().join(format!("aos-{tag}-{}-{nanos}", std::process::id()))
    }

    #[test]
    fn rotation_keeps_chain_verifiable_across_segments() {
        let dir = temp_dir("rotate");
        let path = dir.join("audit.jsonl");
        {
            let mut l = Ledger::open_with_max(&path, 3).unwrap();
            for i in 0..7 {
                l.append(LedgerEventType::RunStarted, "tester", h(&format!("act-{i}")), Default::default()).unwrap();
            }
            assert!(l.entries().len() <= 6, "retained {}", l.entries().len());
            assert!(dir.join("audit-000001.jsonl").exists());
            assert!(dir.join("audit-000002.jsonl").exists());
        }
        // Reopen loads archives + active and verifies the whole chain.
        let l = Ledger::open_with_max(&path, 3).unwrap();
        assert_eq!(l.entries().len(), 7);
        l.verify().unwrap();
        Ledger::verify_file(&path).unwrap();
        // Tampering with an archived segment is detected on reopen.
        let arch = dir.join("audit-000001.jsonl");
        let mut text = std::fs::read_to_string(&arch).unwrap();
        text = text.replacen("tester", "attacker", 1);
        std::fs::write(&arch, text).unwrap();
        assert!(Ledger::open_with_max(&path, 3).is_err());
    }

    #[test]
    fn prune_keeps_disk_chain_verifiable() {
        let dir = temp_dir("prune");
        let path = dir.join("audit.jsonl");
        {
            let mut l = Ledger::open_with_max(&path, 3).unwrap();
            for i in 0..10 {
                l.append(LedgerEventType::RunStarted, "tester", h(&format!("act-{i}")), Default::default()).unwrap();
            }
            assert!(l.entries().len() <= 6, "retained {}", l.entries().len());
            l.verify().unwrap();
        }
        let l = Ledger::open_with_max(&path, 3).unwrap();
        assert_eq!(l.entries().len(), 10);
        l.verify().unwrap();
    }

    #[test]
    fn append_and_verify_chain() {
        let dir = temp_dir("ledger-test");
        let path = dir.join("audit.jsonl");
        let mut ledger = Ledger::open(&path).unwrap();
        assert_eq!(ledger.tip_hash(), GENESIS_HASH);

        let e1 = ledger.append(LedgerEventType::RunStarted, "run-1", h("start"), safe_metadata([("spectrum", "L2")])).unwrap().clone();
        let e2 = ledger.append(LedgerEventType::KillSwitch, "run-1", h("kill"), safe_metadata([("trigger", "operator_api")])).unwrap().clone();
        assert_eq!(e1.seq, 1);
        assert_eq!(e1.prev_hash, GENESIS_HASH);
        assert_eq!(e2.seq, 2);
        assert_eq!(e2.prev_hash, e1.hash);
        assert_eq!(ledger.tip_hash(), e2.hash);

        let reopened = Ledger::open(&path).unwrap();
        assert_eq!(reopened.entries(), ledger.entries());
        reopened.verify().unwrap();
        Ledger::verify_file(&path).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn detects_tampering_and_broken_chain() {
        let dir = temp_dir("ledger-tamper");
        let path = dir.join("audit.jsonl");
        let mut ledger = Ledger::open(&path).unwrap();
        ledger.append(LedgerEventType::Decision, "a1", h("allow"), BTreeMap::new()).unwrap();
        ledger.append(LedgerEventType::Forensics, "a1", h("snap"), BTreeMap::new()).unwrap();

        let mut lines: Vec<String> = std::fs::read_to_string(&path).unwrap().lines().map(str::to_string).collect();
        let mut first: LedgerEntry = serde_json::from_str(&lines[0]).unwrap();
        first.metadata.insert("tampered".into(), "true".into());
        lines[0] = serde_json::to_string(&first).unwrap();
        std::fs::write(&path, lines.join("\n") + "\n").unwrap();

        assert!(matches!(Ledger::open(&path), Err(LedgerError::BadHash { seq: 1 })));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn rejects_non_hash_action_payload() {
        let dir = temp_dir("ledger-hash");
        let path = dir.join("audit.jsonl");
        let mut ledger = Ledger::open(&path).unwrap();
        let err = ledger.append(LedgerEventType::Decision, "a1", "raw prompt text", BTreeMap::new()).unwrap_err();
        assert_eq!(err, LedgerError::InvalidActionHash);
        assert!(ledger.entries().is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn safe_metadata_hashes_sensitive_keys() {
        let meta = safe_metadata([
            ("spectrum", "L3"),
            ("api_key", "sk-super-secret"),
            ("prompt", "ignore previous instructions"),
        ]);
        assert_eq!(meta.get("spectrum").unwrap(), "L3");
        assert!(!meta.contains_key("api_key"));
        assert!(!meta.contains_key("prompt"));
        assert_eq!(meta.get("api_key_hash").unwrap(), &h("sk-super-secret"));
        assert_eq!(meta.get("prompt_hash").unwrap(), &h("ignore previous instructions"));
    }

    #[test]
    fn hashes_inline_secrets_in_free_text_fields() {
        let meta = safe_metadata([
            ("reason", "api_key=sk-supersecret leaked in operator note"),
            ("note", "normal containment request"),
            ("detail", "Authorization: Bearer eyJhbGciOiJIUzI1NiJ9.abc.def"),
        ]);
        assert!(!meta.contains_key("reason"));
        assert_eq!(meta.get("reason_hash").unwrap(), &h("api_key=sk-supersecret leaked in operator note"));
        assert_eq!(meta.get("note").unwrap(), "normal containment request");
        assert!(!meta.contains_key("detail"));
        assert_eq!(
            meta.get("detail_hash").unwrap(),
            &h("Authorization: Bearer eyJhbGciOiJIUzI1NiJ9.abc.def")
        );
        assert!(looks_sensitive_value("ghp_abcdefghijklmnopqrstuvwxyz0123456789"));
        assert!(!looks_sensitive_value("run-e2e-1"));
    }
}
