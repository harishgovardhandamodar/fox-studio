//! Deterministic filesystem snapshot & rollback models
//! (REQ-STATE-01, REQ-STATE-02).
//!
//! Snapshots live in a sibling `.fox-snapshots` directory, never nested inside
//! the workspace, and are kept read-only as forensic evidence after rollback.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SnapshotBackendKind {
    DryRun,
    Btrfs,
    Zfs,
    Copy,
}

impl SnapshotBackendKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::DryRun => "dry_run",
            Self::Btrfs => "btrfs",
            Self::Zfs => "zfs",
            Self::Copy => "copy",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotRecord {
    pub id: String,
    pub workspace: String,
    pub backend: SnapshotBackendKind,
    pub snapshot_path: String,
    pub created_at: String,
    pub read_only: bool,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RollbackReport {
    pub snapshot_id: String,
    pub workspace: String,
    pub success: bool,
    pub rolled_back_at: String,
    /// Retained corrupt state retained as forensic evidence.
    pub preserved_evidence: Vec<String>,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SnapshotError {
    InvalidWorkspace(String),
    Unavailable(String),
    Failed(String),
}

impl fmt::Display for SnapshotError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidWorkspace(e) => write!(f, "invalid snapshot workspace: {e}"),
            Self::Unavailable(e) => write!(f, "snapshot backend unavailable: {e}"),
            Self::Failed(e) => write!(f, "snapshot operation failed: {e}"),
        }
    }
}

impl std::error::Error for SnapshotError {}

/// Validate an absolute workspace path and return its sibling snapshot dir.
/// Rejects `..`, root `/`, and nesting inside `.fox-snapshots`.
pub fn snapshot_parent(workspace: &Path) -> Result<PathBuf, SnapshotError> {
    if !workspace.is_absolute() {
        return Err(SnapshotError::InvalidWorkspace("must be an absolute path".into()));
    }
    let mut clean = PathBuf::new();
    for comp in workspace.components() {
        match comp {
            std::path::Component::ParentDir => {
                return Err(SnapshotError::InvalidWorkspace("path traversal (..) refused".into()));
            }
            std::path::Component::CurDir => {}
            other => clean.push(other.as_os_str()),
        }
    }
    if clean == Path::new("/") {
        return Err(SnapshotError::InvalidWorkspace("refusing workspace '/'".into()));
    }
    if clean.components().any(|c| c.as_os_str().to_string_lossy().ends_with(".fox-snapshots")) {
        return Err(SnapshotError::InvalidWorkspace("cannot nest snapshots inside .fox-snapshots".into()));
    }
    let name = clean.file_name().ok_or_else(|| SnapshotError::InvalidWorkspace("missing name".into()))?;
    let mut parent = clean.parent().unwrap_or(Path::new("/")).to_path_buf();
    parent.push(format!("{}.fox-snapshots", name.to_string_lossy()));
    Ok(parent)
}

/// Path of a specific snapshot directory (sibling to the workspace).
pub fn snapshot_path(workspace: &Path, id: &str) -> Result<PathBuf, SnapshotError> {
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return Err(SnapshotError::InvalidWorkspace("snapshot id must be [A-Za-z0-9_-]+".into()));
    }
    Ok(snapshot_parent(workspace)?.join(id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sibling_snapshot_path_and_validation() {
        let ws = Path::new("/var/lib/fox/workspaces/agent-1");
        assert_eq!(
            snapshot_path(ws, "snap-1").unwrap(),
            PathBuf::from("/var/lib/fox/workspaces/agent-1.fox-snapshots/snap-1")
        );
        assert!(snapshot_path(ws, "../escape").is_err());
        assert!(snapshot_path(ws, "").is_err());
        assert!(snapshot_path(Path::new("relative/path"), "s1").is_err());
        assert!(snapshot_path(Path::new("/"), "s1").is_err());
        assert!(snapshot_path(
            Path::new("/var/lib/fox/workspaces/agent-1.fox-snapshots/nested"), "s1"
        ).is_err());
    }
}
