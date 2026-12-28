//! Fail-safe multi-tier kill switch (REQ-SAFE-04, REQ-SAFE-05).
//!
//! Four containment actions are dispatched concurrently via scoped threads:
//! network severance, cgroup resource freeze, process termination, and
//! capability revocation. The report is fail-closed: `success` is true only
//! when every step succeeds.

use crate::ledger::sha256_hex;
use crate::snapshot::RollbackReport;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::sync::Arc;
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KillTrigger {
    OperatorCli,
    OperatorApi,
    HardwareButton,
    HeuristicAnomaly,
    PolicyViolation,
    ApprovalDenied,
}

impl KillTrigger {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::OperatorCli => "operator_cli",
            Self::OperatorApi => "operator_api",
            Self::HardwareButton => "hardware_button",
            Self::HeuristicAnomaly => "heuristic_anomaly",
            Self::PolicyViolation => "policy_violation",
            Self::ApprovalDenied => "approval_denied",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum KillTarget {
    Run { run_id: String },
    Uid { uid: u32 },
    Cgroup { cgroup: String },
}

impl KillTarget {
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Run { .. } => "run",
            Self::Uid { .. } => "uid",
            Self::Cgroup { .. } => "cgroup",
        }
    }

    pub fn key(&self) -> String {
        match self {
            Self::Run { run_id } => run_id.clone(),
            Self::Uid { uid } => uid.to_string(),
            Self::Cgroup { cgroup } => cgroup.clone(),
        }
    }

    /// Reject empty identifiers and path traversal before any driver acts.
    pub fn validate(&self) -> Result<(), String> {
        match self {
            Self::Run { run_id } if run_id.trim().is_empty() => Err("run_id is required".into()),
            Self::Cgroup { cgroup } if cgroup.trim().is_empty() || cgroup.contains("..") => {
                Err("cgroup must be a non-empty relative cgroup path".into())
            }
            Self::Uid { uid } if *uid == 0 => Err("refusing to kill UID 0 (root)".into()),
            _ => Ok(()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KillStepKind {
    NetworkSeverance,
    ResourceFreeze,
    ProcessTermination,
    CapabilityRevocation,
}

impl KillStepKind {
    pub const ALL: [Self; 4] = [
        Self::NetworkSeverance,
        Self::ResourceFreeze,
        Self::ProcessTermination,
        Self::CapabilityRevocation,
    ];

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::NetworkSeverance => "network_severance",
            Self::ResourceFreeze => "resource_freeze",
            Self::ProcessTermination => "process_termination",
            Self::CapabilityRevocation => "capability_revocation",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepStatus { Ok, Failed, Skipped }

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KillStepResult {
    pub step: KillStepKind,
    pub status: StepStatus,
    pub detail: String,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KillMode { Live, DryRun }

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ForensicSnapshot {
    pub run_id: String,
    pub trigger: KillTrigger,
    pub timestamp: String,
    /// SHA-256 of sanitized pre-kill state (no prompts or secrets).
    pub pre_state_hash: String,
    /// SHA-256 of sanitized post-kill state.
    pub post_state_hash: String,
    /// Relative artifact names written under the forensics directory.
    pub artifacts: Vec<String>,
    pub directory: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KillReport {
    pub target: KillTarget,
    pub trigger: KillTrigger,
    pub mode: KillMode,
    pub started_at: String,
    pub finished_at: String,
    pub success: bool,
    pub steps: Vec<KillStepResult>,
    pub forensic: Option<ForensicSnapshot>,
    pub ledger_hash: Option<String>,
    /// Total elapsed time for all containment steps (REQ-SAFE-06 SLA).
    pub total_duration_ms: u64,
    /// Optional deterministic CoW rollback attached to the kill switch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rollback: Option<RollbackReport>,
    /// Set when the requested rollback failed (fail-closed).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rollback_error: Option<String>,
}

/// Hash canonical sanitized state for forensic pre/post comparison.
pub fn state_hash(value: &serde_json::Value) -> String {
    sha256_hex(value.to_string().as_bytes())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KillError {
    Unavailable(String),
    Failed(String),
}

impl fmt::Display for KillError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable(e) => write!(f, "kill-switch step unavailable: {e}"),
            Self::Failed(e) => write!(f, "kill-switch step failed: {e}"),
        }
    }
}

impl std::error::Error for KillError {}

/// Host enforcement backend. Implementations MUST be idempotent (safe to
/// retry) and MUST never include secrets in returned detail strings.
pub trait KillSwitchDriver: Send + Sync {
    fn mode(&self) -> KillMode;
    fn sever_network(&self, target: &KillTarget) -> Result<String, KillError>;
    fn freeze_resources(&self, target: &KillTarget) -> Result<String, KillError>;
    fn terminate_processes(&self, target: &KillTarget) -> Result<String, KillError>;
    fn revoke_capabilities(&self, target: &KillTarget) -> Result<String, KillError>;
}

/// Execute the requested kill-switch steps concurrently (REQ-SAFE-04).
/// Results are returned in `steps` order regardless of completion order.
/// Fail-closed: any failed/panicked step sets `success = false`.
pub fn execute_kill_switch(
    driver: Arc<dyn KillSwitchDriver>,
    target: &KillTarget,
    trigger: KillTrigger,
    steps: &[KillStepKind],
) -> KillReport {
    let started = Instant::now();
    let started_at = chrono::Utc::now().to_rfc3339();
    let mode = driver.mode();

    let results: Vec<KillStepResult> = std::thread::scope(|scope| {
        let mut handles = Vec::with_capacity(steps.len());
        for (idx, step) in steps.iter().enumerate() {
            let d = Arc::clone(&driver);
            let t = target;
            handles.push(scope.spawn(move || {
                let t0 = Instant::now();
                let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    match step {
                        KillStepKind::NetworkSeverance => d.sever_network(t),
                        KillStepKind::ResourceFreeze => d.freeze_resources(t),
                        KillStepKind::ProcessTermination => d.terminate_processes(t),
                        KillStepKind::CapabilityRevocation => d.revoke_capabilities(t),
                    }
                }));
                let (status, detail) = match outcome {
                    Ok(Ok(msg)) => (StepStatus::Ok, msg),
                    Ok(Err(e)) => (StepStatus::Failed, e.to_string()),
                    Err(_) => (StepStatus::Failed, "kill-switch step panicked".into()),
                };
                (idx, KillStepResult {
                    step: *step,
                    status,
                    detail,
                    duration_ms: t0.elapsed().as_millis() as u64,
                })
            }));
        }
        let mut out: Vec<Option<KillStepResult>> = (0..steps.len()).map(|_| None).collect();
        for h in handles {
            let (idx, res) = h.join().unwrap_or_else(|_| (0, KillStepResult {
                step: KillStepKind::NetworkSeverance,
                status: StepStatus::Failed,
                detail: "kill-switch worker thread failed".into(),
                duration_ms: 0,
            }));
            // Recover actual step in the unlikely event of a join panic.
            let mut res = res;
            if let Some(s) = steps.get(idx) { res.step = *s; }
            out[idx] = Some(res);
        }
        out.into_iter().flatten().collect()
    });

    let success = !results.is_empty() && results.iter().all(|r| r.status == StepStatus::Ok);
    KillReport {
        target: target.clone(),
        trigger,
        mode,
        started_at,
        finished_at: chrono::Utc::now().to_rfc3339(),
        success,
        steps: results,
        forensic: None,
        ledger_hash: None,
        total_duration_ms: started.elapsed().as_millis() as u64,
        rollback: None,
        rollback_error: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Condvar, Mutex};
    use std::time::Duration;

    /// Test-only barrier with a timeout so a sequential regression fails
    /// instead of hanging forever.
    struct TimeoutBarrier {
        state: Mutex<(usize, u64)>,
        cv: Condvar,
        expected: usize,
    }
    impl TimeoutBarrier {
        fn new(expected: usize) -> Self {
            Self { state: Mutex::new((0, 0)), cv: Condvar::new(), expected }
        }
        fn wait(&self, timeout: Duration) -> bool {
            let mut g = self.state.lock().unwrap();
            let gen = g.1;
            g.0 += 1;
            if g.0 == self.expected {
                g.0 = 0;
                g.1 += 1;
                self.cv.notify_all();
                return true;
            }
            let (ng, _) = self.cv.wait_timeout_while(g, timeout, |s| s.1 == gen).unwrap();
            ng.1 != gen
        }
    }

    struct MockDriver {
        mode: KillMode,
        barrier: TimeoutBarrier,
        calls: Mutex<Vec<KillStepKind>>,
        fail_step: Option<KillStepKind>,
        panic_step: Option<KillStepKind>,
    }

    impl KillSwitchDriver for MockDriver {
        fn mode(&self) -> KillMode { self.mode }
        fn sever_network(&self, _: &KillTarget) -> Result<String, KillError> { self.record(KillStepKind::NetworkSeverance) }
        fn freeze_resources(&self, _: &KillTarget) -> Result<String, KillError> { self.record(KillStepKind::ResourceFreeze) }
        fn terminate_processes(&self, _: &KillTarget) -> Result<String, KillError> { self.record(KillStepKind::ProcessTermination) }
        fn revoke_capabilities(&self, _: &KillTarget) -> Result<String, KillError> { self.record(KillStepKind::CapabilityRevocation) }
    }

    impl MockDriver {
        fn record(&self, step: KillStepKind) -> Result<String, KillError> {
            // All four steps must reach this barrier simultaneously; a
            // sequential implementation would time out and fail the test.
            if !self.barrier.wait(Duration::from_secs(3)) {
                return Err(KillError::Failed("steps did not run concurrently".into()));
            }
            self.calls.lock().unwrap().push(step);
            if self.panic_step == Some(step) { panic!("simulated driver panic"); }
            if self.fail_step == Some(step) { return Err(KillError::Failed("simulated failure".into())); }
            Ok(format!("{} done", step.as_str()))
        }
    }

    #[test]
    fn steps_execute_concurrently_and_succeed() {
        let driver = Arc::new(MockDriver {
            mode: KillMode::DryRun,
            barrier: TimeoutBarrier::new(4),
            calls: Mutex::new(Vec::new()),
            fail_step: None,
            panic_step: None,
        });
        let report = execute_kill_switch(
            Arc::clone(&driver) as Arc<dyn KillSwitchDriver>,
            &KillTarget::Run { run_id: "run-123".into() },
            KillTrigger::OperatorApi,
            &KillStepKind::ALL,
        );
        assert!(report.success, "{:?}", report.steps);
        assert_eq!(report.steps.len(), 4);
        assert_eq!(driver.calls.lock().unwrap().len(), 4);
    }

    #[test]
    fn fails_closed_on_step_error_or_panic() {
        let driver = Arc::new(MockDriver {
            mode: KillMode::Live,
            barrier: TimeoutBarrier::new(4),
            calls: Mutex::new(Vec::new()),
            fail_step: Some(KillStepKind::NetworkSeverance),
            panic_step: Some(KillStepKind::ProcessTermination),
        });
        let report = execute_kill_switch(
            Arc::clone(&driver) as Arc<dyn KillSwitchDriver>,
            &KillTarget::Uid { uid: 1001 },
            KillTrigger::HeuristicAnomaly,
            &KillStepKind::ALL,
        );
        assert!(!report.success);
        assert_eq!(report.steps.iter().filter(|s| s.status == StepStatus::Failed).count(), 2);
        assert_eq!(driver.calls.lock().unwrap().len(), 4);
    }

    #[test]
    fn rejects_unsafe_targets() {
        assert!(KillTarget::Uid { uid: 0 }.validate().is_err());
        assert!(KillTarget::Cgroup { cgroup: "../etc".into() }.validate().is_err());
        assert!(KillTarget::Run { run_id: "  ".into() }.validate().is_err());
        assert!(KillTarget::Uid { uid: 1000 }.validate().is_ok());
        assert!(KillTarget::Cgroup { cgroup: "aos.slice/run.slice".into() }.validate().is_ok());
    }
}
