//! AOS control plane: hash-chained audit ledger + fail-safe kill switch.
//!
//! Implements REQ-OBS-01, REQ-PRIV-04, REQ-SAFE-04, REQ-SAFE-05.
//! Live host enforcement (nftables/cgroup/SIGKILL) is opt-in via
//! `AOS_LIVE_ENFORCEMENT=1`; otherwise a dry-run driver reports intended
//! actions without touching the host while still revoking in-memory
//! capability tokens in the control plane.

use axum::{extract::State, http::StatusCode, Json};
use fox_core::{
    execute_kill_switch, safe_metadata, sha256_hex, state_hash, Ledger,
    LedgerEventType, KillMode, KillReport, KillStepKind, KillSwitchDriver, KillTarget,
    KillTrigger, Plane, RunEvent,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

use crate::{advanced, state_dir, AppState};

pub type ApiError = (StatusCode, Json<Value>);

impl AppState {
    /// Append one hash-chained ledger entry (hash-only action + metadata).
    pub(crate) fn append_ledger(
        &self,
        event_type: LedgerEventType,
        actor: &str,
        action: &Value,
        metadata: BTreeMap<String, String>,
    ) -> Result<fox_core::LedgerEntry, fox_core::LedgerError> {
        let action_hash = sha256_hex(&serde_json::to_vec(action).unwrap_or_default());
        let mut ledger = self.ledger.lock().unwrap_or_else(|e| e.into_inner());
        Ok(ledger.append(event_type, actor, action_hash, metadata)?.clone())
    }
}

pub fn ledger_dir() -> PathBuf {
    std::env::var("FOX_LEDGER_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| state_dir("ledger"))
}

pub fn forensics_dir() -> PathBuf {
    std::env::var("FOX_FORENSICS_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| state_dir("forensics"))
}

/// Open and verify the audit ledger at startup (fail-closed on tampering).
pub fn open_ledger() -> anyhow::Result<Ledger> {
    Ok(Ledger::open(ledger_dir().join("audit.jsonl"))?)
}

fn revoke_in_memory(revoked: &Arc<Mutex<HashSet<String>>>, target: &KillTarget) -> String {
    let mut set = revoked.lock().unwrap_or_else(|e| e.into_inner());
    let key = target.key();
    set.insert(key.clone());
    set.insert(format!("{}:{}", target.kind(), key));
    format!("revoked capability tokens and UDS sessions for {key} ({} entries)", set.len())
}

pub struct DryRunKillDriver {
    revoked: Arc<Mutex<HashSet<String>>>,
}

impl DryRunKillDriver {
    pub fn new(revoked: Arc<Mutex<HashSet<String>>>) -> Self { Self { revoked } }
}

impl KillSwitchDriver for DryRunKillDriver {
    fn mode(&self) -> KillMode { KillMode::DryRun }
    fn sever_network(&self, t: &KillTarget) -> Result<String, fox_core::KillError> {
        Ok(format!("dry-run: nft drop all traffic for {} {}", t.kind(), t.key()))
    }
    fn freeze_resources(&self, t: &KillTarget) -> Result<String, fox_core::KillError> {
        Ok(format!("dry-run: cgroup.freeze=1 for {} {}", t.kind(), t.key()))
    }
    fn terminate_processes(&self, t: &KillTarget) -> Result<String, fox_core::KillError> {
        Ok(format!("dry-run: SIGKILL process tree/microVM for {} {}", t.kind(), t.key()))
    }
    fn revoke_capabilities(&self, t: &KillTarget) -> Result<String, fox_core::KillError> {
        Ok(revoke_in_memory(&self.revoked, t))
    }
}

/// Host enforcement driver. Requires root, `nft`, and cgroup v2 access.
/// Failure to run a step returns Err (fail-closed) and is recorded in the ledger.
pub struct LiveKillDriver {
    revoked: Arc<Mutex<HashSet<String>>>,
}

impl LiveKillDriver {
    pub fn new(revoked: Arc<Mutex<HashSet<String>>>) -> Self { Self { revoked } }
}

impl KillSwitchDriver for LiveKillDriver {
    fn mode(&self) -> KillMode { KillMode::Live }

    #[cfg(target_os = "linux")]
    fn sever_network(&self, t: &KillTarget) -> Result<String, fox_core::KillError> {
        use fox_core::KillError;
        use std::os::unix::fs::MetadataExt;
        let match_expr = match t {
            KillTarget::Uid { uid } => format!("meta skuid {uid}"),
            KillTarget::Cgroup { cgroup } => {
                let inode = std::fs::metadata(format!("/sys/fs/cgroup/{cgroup}"))
                    .map_err(|e| KillError::Unavailable(format!("cgroup {cgroup}: {e}")))?
                    .ino();
                format!("meta cgroup {inode}")
            }
            KillTarget::Run { .. } => {
                return Err(KillError::Unavailable(
                    "live network fencing needs a resolved uid or cgroup target".into(),
                ));
            }
        };
        let rule = format!("{match_expr} drop");
        let list = Command::new("nft")
            .args(["-a", "list", "chain", "inet", "aos_killswitch", "aos_kill"])
            .output();
        if let Ok(out) = list {
            if String::from_utf8_lossy(&out.stdout).contains(&rule) {
                return Ok(format!("already fenced: {rule}"));
            }
        }
        for args in [
            vec!["add", "table", "inet", "aos_killswitch"],
            vec!["add", "chain", "inet", "aos_killswitch", "aos_kill",
                 "{", "type", "filter", "hook", "output", "priority", "-500", ";",
                 "policy", "accept", ";", "}"],
            vec!["add", "rule", "inet", "aos_killswitch", "aos_kill", &match_expr, "drop"],
        ] {
            let out = Command::new("nft").args(&args).output()
                .map_err(|e| KillError::Unavailable(format!("nft unavailable: {e}")))?;
            if !out.status.success() {
                return Err(KillError::Failed(format!(
                    "nft {} failed: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim()
                )));
            }
        }
        Ok(format!("injected dynamic nftables rule: {rule}"))
    }

    #[cfg(not(target_os = "linux"))]
    fn sever_network(&self, _: &KillTarget) -> Result<String, fox_core::KillError> {
        Err(fox_core::KillError::Unavailable("live nftables fencing requires Linux".into()))
    }

    #[cfg(target_os = "linux")]
    fn freeze_resources(&self, t: &KillTarget) -> Result<String, fox_core::KillError> {
        use fox_core::KillError;
        let cgroup = resolve_cgroup(t)?;
        let path = format!("/sys/fs/cgroup/{cgroup}/cgroup.freeze");
        std::fs::write(&path, "1")
            .map_err(|e| KillError::Failed(format!("write {path}: {e}")))?;
        Ok(format!("frozen cgroup {cgroup}"))
    }

    #[cfg(not(target_os = "linux"))]
    fn freeze_resources(&self, _: &KillTarget) -> Result<String, fox_core::KillError> {
        Err(fox_core::KillError::Unavailable("cgroup v2 freeze requires Linux".into()))
    }

    #[cfg(target_os = "linux")]
    fn terminate_processes(&self, t: &KillTarget) -> Result<String, fox_core::KillError> {
        use fox_core::KillError;
        let self_pid = std::process::id().to_string();
        let mut killed = 0usize;
        let entries = std::fs::read_dir("/proc")
            .map_err(|e| KillError::Unavailable(format!("read /proc: {e}")))?;
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.chars().all(|c| c.is_ascii_digit()) || name == self_pid { continue; }
            let pid = entry.path();
            let matches = match t {
                KillTarget::Uid { uid } => std::fs::read_to_string(pid.join("status"))
                    .map(|s| s.lines().any(|l| l.starts_with("Uid:") && l.split_whitespace().nth(1) == Some(&uid.to_string())))
                    .unwrap_or(false),
                KillTarget::Cgroup { cgroup } => std::fs::read_to_string(pid.join("cgroup"))
                    .map(|s| s.lines().any(|l| l.contains(cgroup)))
                    .unwrap_or(false),
                KillTarget::Run { .. } => false,
            };
            if matches && Command::new("kill").args(["-9", &name]).status().map(|s| s.success()).unwrap_or(false) {
                killed += 1;
            }
        }
        if killed == 0 && matches!(t, KillTarget::Run { .. }) {
            return Err(KillError::Unavailable(
                "live SIGKILL needs a resolved uid or cgroup target".into(),
            ));
        }
        Ok(format!("SIGKILL sent to {killed} process(es)"))
    }

    #[cfg(not(target_os = "linux"))]
    fn terminate_processes(&self, _: &KillTarget) -> Result<String, fox_core::KillError> {
        Err(fox_core::KillError::Unavailable("live process termination requires Linux".into()))
    }

    fn revoke_capabilities(&self, t: &KillTarget) -> Result<String, fox_core::KillError> {
        Ok(revoke_in_memory(&self.revoked, t))
    }
}

#[cfg(target_os = "linux")]
fn resolve_cgroup(t: &KillTarget) -> Result<String, fox_core::KillError> {
    use fox_core::KillError;
    match t {
        KillTarget::Cgroup { cgroup } => {
            if !Path::new(&format!("/sys/fs/cgroup/{cgroup}")).is_dir() {
                return Err(KillError::Unavailable(format!("cgroup {cgroup} not found")));
            }
            Ok(cgroup.clone())
        }
        KillTarget::Uid { uid } => {
            let self_pid = std::process::id().to_string();
            for entry in std::fs::read_dir("/proc").map_err(|e| KillError::Unavailable(e.to_string()))?.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if !name.chars().all(|c| c.is_ascii_digit()) || name == self_pid { continue; }
                let p = entry.path();
                let uid_match = std::fs::read_to_string(p.join("status"))
                    .map(|s| s.lines().any(|l| l.starts_with("Uid:") && l.split_whitespace().nth(1) == Some(&uid.to_string())))
                    .unwrap_or(false);
                if uid_match {
                    if let Ok(cg) = std::fs::read_to_string(p.join("cgroup")) {
                        if let Some(line) = cg.lines().next() {
                            if let Some(path) = line.splitn(3, ':').nth(2) {
                                let path = path.trim_start_matches('/');
                                if !path.is_empty() { return Ok(path.to_string()); }
                            }
                        }
                    }
                }
            }
            Err(KillError::Unavailable(format!("no cgroup found for uid {uid}")))
        }
        KillTarget::Run { .. } => Err(KillError::Unavailable(
            "live cgroup freeze needs a resolved uid or cgroup target".into(),
        )),
    }
}

#[derive(Deserialize)]
pub struct KillSwitchRequest {
    pub target: KillTarget,
    #[serde(default)]
    pub trigger: Option<KillTrigger>,
    /// Optional operator note. Sensitive keys/values are hashed before logging.
    pub reason: Option<String>,
    pub steps: Option<Vec<KillStepKind>>,
    /// Optional CoW snapshot to roll back deterministically after containment.
    pub snapshot_id: Option<String>,
}

/// Sanitized state summary used for pre/post forensic hashes. Never includes
/// prompts, environment variables, or raw payloads.
async fn sanitized_state(state: &AppState) -> Value {
    // Await before taking any std::sync guard so this future stays Send.
    let approval_count = state.approvals.lock().await.len();
    let runs = state.runs.lock().unwrap_or_else(|e| e.into_inner());
    let mut statuses: BTreeMap<String, String> = BTreeMap::new();
    for (id, rec) in runs.iter() {
        statuses.insert(id.clone(), rec.status.clone());
    }
    json!({
        "run_count": runs.len(),
        "run_statuses": statuses,
        "approvals_pending": approval_count,
        "revoked_count": state.revoked.lock().unwrap_or_else(|e| e.into_inner()).len(),
    })
}

pub async fn kill_switch_execute(
    State(state): State<AppState>,
    Json(req): Json<KillSwitchRequest>,
) -> Result<Json<KillReport>, ApiError> {
    Ok(Json(run_kill_switch(&state, req).await?))
}

pub async fn run_kill_switch(state: &AppState, req: KillSwitchRequest) -> Result<KillReport, ApiError> {
    let err = |msg: String| (StatusCode::BAD_REQUEST, Json(json!({"error": msg})));
    req.target.validate().map_err(err)?;
    let trigger = req.trigger.unwrap_or(KillTrigger::OperatorApi);
    let steps = req.steps.unwrap_or_else(|| KillStepKind::ALL.to_vec());
    if steps.is_empty() {
        return Err(err("at least one kill-switch step is required".into()));
    }

    let pre_hash = state_hash(&sanitized_state(state).await);
    let driver = Arc::clone(&state.kill_driver);
    let target = req.target.clone();
    let steps_for_driver = steps.clone();
    let mut report = tokio::task::spawn_blocking(move || {
        execute_kill_switch(driver, &target, trigger, &steps_for_driver)
    })
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": e.to_string()}))))?;

    // Mark matching run killed and broadcast to the SSE stream.
    if let KillTarget::Run { run_id } = &req.target {
        state.record_status(run_id, "killed");
    }
    state.emit(RunEvent::new(
        &req.target.key(),
        "aos_kill_switch",
        Plane::Control,
        "kill_switch",
        format!("{} {} (success={})", trigger.as_str(), report.mode.as_str_label(), report.success),
    ));

    let post_hash = state_hash(&json!({
        "state": sanitized_state(state).await,
        "steps": report.steps.iter().map(|s| (s.step.as_str(), s.status.as_str_label())).collect::<Vec<_>>(),
    }));

    // REQ-SAFE-05: write sanitized forensic snapshot of ephemeral state.
    let dir = forensics_dir();
    std::fs::create_dir_all(&dir).ok();
    let stamp = chrono::Utc::now().format("%Y%m%dT%H%M%S%.3fZ").to_string();
    let safe_key: String = req.target.key().chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .take(64).collect();
    let filename = format!("{stamp}-{}-{safe_key}.json", req.target.kind());
    let forensic = fox_core::ForensicSnapshot {
        run_id: req.target.key(),
        trigger,
        timestamp: chrono::Utc::now().to_rfc3339(),
        pre_state_hash: pre_hash,
        post_state_hash: post_hash,
        artifacts: vec![filename.clone()],
        directory: dir.to_string_lossy().into_owned(),
    };
    let snapshot_bytes = serde_json::to_vec_pretty(&json!({
        "harness": "aos-kill-switch-v1",
        "target": req.target,
        "trigger": trigger.as_str(),
        "mode": report.mode.as_str_label(),
        "success": report.success,
        "steps": report.steps,
        "pre_state_hash": forensic.pre_state_hash,
        "post_state_hash": forensic.post_state_hash,
        "started_at": report.started_at,
        "finished_at": report.finished_at,
    })).unwrap_or_default();
    let snapshot_path = dir.join(&filename);
    if let Err(e) = std::fs::write(&snapshot_path, &snapshot_bytes) {
        return Err((StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": format!("forensic snapshot failed: {e}")}))));
    }

    // REQ-OBS-01 / REQ-PRIV-04: append hash-chained ledger entries (hash-only).
    let metadata = safe_metadata([
        ("trigger", trigger.as_str().to_string()),
        ("target_kind", req.target.kind().to_string()),
        ("mode", report.mode.as_str_label().to_string()),
        ("success", report.success.to_string()),
        ("step_statuses", report.steps.iter()
            .map(|s| format!("{}={}", s.step.as_str(), s.status.as_str_label()))
            .collect::<Vec<_>>().join(",")),
        ("total_duration_ms", report.total_duration_ms.to_string()),
        ("reason", req.reason.unwrap_or_default()),
    ]);
    let action_json = serde_json::to_vec(&json!({
        "target": req.target, "trigger": trigger, "steps": steps.iter().map(|s| s.as_str()).collect::<Vec<_>>()
    })).unwrap_or_default();
    let forensic_hash = {
        // Scope the guard: rollback_snapshot below appends to the same ledger.
        let mut ledger = state.ledger.lock().unwrap_or_else(|e| e.into_inner());
        ledger.append(
            LedgerEventType::KillSwitch,
            req.target.key(),
            sha256_hex(&action_json),
            metadata,
        ).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": e.to_string()}))))?;
        ledger.append(
            LedgerEventType::Forensics,
            req.target.key(),
            sha256_hex(&snapshot_bytes),
            safe_metadata([
                ("artifact", filename),
                ("pre_state_hash", forensic.pre_state_hash.clone()),
                ("post_state_hash", forensic.post_state_hash.clone()),
            ]),
        ).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": e.to_string()}))))?.hash.clone()
    };

    // Revoke compute wallets bound to the killed target.
    let key = req.target.key();
    for w in advanced::wallet_map(state).lock().unwrap_or_else(|e| e.into_inner()).values_mut() {
        if w.owner == key || w.id == key { w.revoke(); }
    }

    // REQ-STATE-01/02: optional deterministic CoW rollback after containment.
    if let Some(snapshot_id) = req.snapshot_id.as_deref() {
        match advanced::rollback_snapshot(state, snapshot_id, trigger.as_str()) {
            Ok(rollback) => report.rollback = Some(rollback),
            Err((status, body)) => {
                report.success = false;
                report.rollback_error = Some(format!("rollback failed (HTTP {}): {body:?}", status.as_u16()));
            }
        }
    }

    report.forensic = Some(forensic);
    report.ledger_hash = Some(forensic_hash);
    let mut reports = state.kill_reports.lock().unwrap_or_else(|e| e.into_inner());
    reports.push(report.clone());
    let excess = reports.len().saturating_sub(100);
    if excess > 0 { reports.drain(..excess); }
    Ok(report)
}

pub async fn ledger_list(State(state): State<AppState>) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let ledger = state.ledger.lock().unwrap_or_else(|e| e.into_inner());
    ledger.verify().map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": e.to_string()}))))?;
    Ok(Json(json!({
        "path": ledger.path().to_string_lossy(),
        "verified": true,
        "count": ledger.entries().len(),
        "tip_hash": ledger.tip_hash(),
        "entries": ledger.entries(),
    })))
}

pub async fn ledger_verify(State(state): State<AppState>) -> Json<Value> {
    let path = state.ledger.lock().unwrap_or_else(|e| e.into_inner()).path().to_path_buf();
    match Ledger::verify_file(&path) {
        Ok(()) => Json(json!({"verified": true, "path": path.to_string_lossy()})),
        Err(e) => Json(json!({"verified": false, "path": path.to_string_lossy(), "error": e.to_string()})),
    }
}

pub async fn kill_reports(State(state): State<AppState>) -> Json<Value> {
    let reports = state.kill_reports.lock().unwrap_or_else(|e| e.into_inner());
    Json(json!({"reports": *reports}))
}

pub async fn aos_status(State(state): State<AppState>) -> Json<Value> {
    let ledger = state.ledger.lock().unwrap_or_else(|e| e.into_inner());
    let revoked = state.revoked.lock().unwrap_or_else(|e| e.into_inner());
    Json(json!({
        "mode": state.kill_driver.mode().as_str_label(),
        "ledger_path": ledger.path().to_string_lossy(),
        "ledger_entries": ledger.entries().len(),
        "ledger_tip_hash": ledger.tip_hash(),
        "forensics_dir": forensics_dir().to_string_lossy(),
        "revoked_targets": revoked.len(),
        "snapshot_backend": state.snapshot_driver.kind().as_str(),
        "snapshot_count": state.snapshots.lock().unwrap_or_else(|e| e.into_inner()).len(),
        "wallet_count": state.wallets.lock().unwrap_or_else(|e| e.into_inner()).len(),
        "critic_model": state.critic.config.model,
        "critic_thresholds": {
            "soft": state.critic.config.soft_threshold,
            "hard": state.critic.config.hard_threshold,
        },
    }))
}

// Local helper extensions to keep enum labels consistent across JSON/UI.
trait Label { fn as_str_label(&self) -> &'static str; }
impl Label for KillMode {
    fn as_str_label(&self) -> &'static str { match self { Self::Live => "live", Self::DryRun => "dry_run" } }
}
impl Label for fox_core::StepStatus {
    fn as_str_label(&self) -> &'static str { match self { Self::Ok => "ok", Self::Failed => "failed", Self::Skipped => "skipped" } }
}
