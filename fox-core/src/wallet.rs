//! Compute wallets: resource economics and priority preemption
//! (REQ-ECON-01, REQ-ECON-02).
//!
//! Each agent/swarm receives a bounded token bucket for inference tokens,
//! agent steps, CPU time, and memory-seconds. Charges are atomic: if any
//! dimension lacks budget, nothing is deducted and the wallet transitions to
//! `Suspended` (soft-kill). Higher-priority tasks may preempt lower-priority
//! wallets without destroying their state or remaining budget.

use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskPriority {
    /// Lowest rank: background L3/L4 swarm tasks.
    SwarmL4 = 0,
    #[default]
    SwarmL3 = 1,
    Human = 2,
    /// Highest rank: L0 orchestrator / operator interrupt.
    Orchestrator = 3,
}

impl TaskPriority {
    pub fn outranks(self, other: Self) -> bool { self > other }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WalletState {
    Active,
    Suspended,
    Preempted,
    Exhausted,
    Revoked,
}

impl WalletState {
    pub fn is_runnable(&self) -> bool { matches!(self, Self::Active) }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ResourceLimits {
    /// cgroup v2 CPUQuota percentage (100 = one full core).
    pub cpu_quota_pct: u32,
    /// cgroup v2 MemoryMax in MiB (swap disabled).
    pub memory_max_mb: u32,
    /// cgroup v2 TasksMax (fork-bomb protection).
    pub tasks_max: u32,
    /// Maximum logical inference tokens over the wallet's lifetime.
    pub inference_tokens: u64,
    /// Maximum agent steps / LLM round-trips.
    pub steps: u64,
    /// Maximum cumulative memory-seconds (memory_max_mb * runtime_seconds).
    pub memory_seconds: u64,
    /// Token-bucket refill rate for inference tokens (tokens/second).
    /// 0 disables refill (strict lifetime cap).
    pub refill_tokens_per_sec: u64,
}

impl Default for ResourceLimits {
    fn default() -> Self {
        Self {
            cpu_quota_pct: 50,
            memory_max_mb: 256,
            tasks_max: 50,
            inference_tokens: 100_000,
            steps: 200,
            memory_seconds: 51_200,
            refill_tokens_per_sec: 0,
        }
    }
}

impl ResourceLimits {
    pub fn validate(&self) -> Result<(), WalletError> {
        if !(1..=1000).contains(&self.cpu_quota_pct) {
            return Err(WalletError::InvalidLimits("cpu_quota_pct must be 1..=1000".into()));
        }
        if self.memory_max_mb == 0 || self.tasks_max == 0 {
            return Err(WalletError::InvalidLimits("memory_max_mb and tasks_max must be > 0".into()));
        }
        if self.inference_tokens == 0 || self.steps == 0 || self.memory_seconds == 0 {
            return Err(WalletError::InvalidLimits("token/step/memory budgets must be > 0".into()));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ResourceCharge {
    pub inference_tokens: u64,
    pub steps: u64,
    pub cpu_ms: u64,
    pub memory_mb_seconds: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceUsage {
    pub inference_tokens: u64,
    pub steps: u64,
    pub cpu_ms: u64,
    pub memory_mb_seconds: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComputeWallet {
    pub id: String,
    pub owner: String,
    pub priority: TaskPriority,
    pub limits: ResourceLimits,
    pub usage: ResourceUsage,
    pub state: WalletState,
    /// Unix epoch seconds of the last refill accounting.
    pub last_refill_ts: u64,
    pub suspend_reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChargeReceipt {
    pub exhausted: bool,
    pub remaining_tokens: u64,
    pub remaining_steps: u64,
    pub state: WalletState,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WalletError {
    InvalidLimits(String),
    NotFound(String),
    NotRunnable(WalletState),
    BudgetExhausted(String),
}

impl fmt::Display for WalletError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidLimits(e) => write!(f, "invalid wallet limits: {e}"),
            Self::NotFound(id) => write!(f, "wallet {id} not found"),
            Self::NotRunnable(s) => write!(f, "wallet not runnable (state={s:?})"),
            Self::BudgetExhausted(e) => write!(f, "compute budget exhausted: {e}"),
        }
    }
}

impl std::error::Error for WalletError {}

impl ComputeWallet {
    pub fn new(
        id: impl Into<String>,
        owner: impl Into<String>,
        priority: TaskPriority,
        limits: ResourceLimits,
        now_ts: u64,
    ) -> Result<Self, WalletError> {
        limits.validate()?;
        let id = id.into();
        if id.trim().is_empty() {
            return Err(WalletError::InvalidLimits("wallet id is required".into()));
        }
        Ok(Self {
            id,
            owner: owner.into(),
            priority,
            limits,
            usage: ResourceUsage::default(),
            state: WalletState::Active,
            last_refill_ts: now_ts,
            suspend_reason: None,
        })
    }

    fn remaining(&self, dimension: &str) -> u64 {
        match dimension {
            "tokens" => self.limits.inference_tokens.saturating_sub(self.usage.inference_tokens),
            "steps" => self.limits.steps.saturating_sub(self.usage.steps),
            "memory_seconds" => self.limits.memory_seconds.saturating_sub(self.usage.memory_mb_seconds),
            _ => 0,
        }
    }

    /// Refill the logical token bucket up to its configured capacity. No
    /// refill occurs when `refill_tokens_per_sec == 0` (strict cap).
    pub fn refill(&mut self, now_ts: u64) {
        if self.limits.refill_tokens_per_sec == 0 || now_ts <= self.last_refill_ts {
            return;
        }
        let elapsed = now_ts - self.last_refill_ts;
        let added = elapsed.saturating_mul(self.limits.refill_tokens_per_sec);
        self.usage.inference_tokens = self.usage.inference_tokens.saturating_sub(added);
        self.last_refill_ts = now_ts;
    }

    /// Atomically charge resources. On any insufficiency, state becomes
    /// `Suspended` (soft kill) and no deduction is applied.
    pub fn charge(&mut self, charge: &ResourceCharge, now_ts: u64) -> Result<ChargeReceipt, WalletError> {
        self.refill(now_ts);
        if !self.state.is_runnable() {
            return Err(WalletError::NotRunnable(self.state));
        }
        let needed: Vec<(&str, u64, u64)> = vec![
            ("inference_tokens", charge.inference_tokens, self.remaining("tokens")),
            ("steps", charge.steps, self.remaining("steps")),
            ("memory_seconds", charge.memory_mb_seconds, self.remaining("memory_seconds")),
        ];
        if let Some((dim, want, have)) = needed.iter().find(|(_, want, have)| want > have) {
            self.state = WalletState::Suspended;
            self.suspend_reason = Some(format!("{dim}: requested {want}, remaining {have}"));
            return Err(WalletError::BudgetExhausted(self.suspend_reason.clone().unwrap_or_default()));
        }
        // All dimensions fit — apply the whole charge at once.
        self.usage.inference_tokens = self.usage.inference_tokens.saturating_add(charge.inference_tokens);
        self.usage.steps = self.usage.steps.saturating_add(charge.steps);
        self.usage.cpu_ms = self.usage.cpu_ms.saturating_add(charge.cpu_ms);
        self.usage.memory_mb_seconds = self.usage.memory_mb_seconds.saturating_add(charge.memory_mb_seconds);
        let exhausted = self.remaining("tokens") == 0
            || self.remaining("steps") == 0
            || self.remaining("memory_seconds") == 0;
        if exhausted {
            self.state = WalletState::Exhausted;
            self.suspend_reason = Some("budget fully consumed".into());
        }
        Ok(ChargeReceipt {
            exhausted,
            remaining_tokens: self.remaining("tokens"),
            remaining_steps: self.remaining("steps"),
            state: self.state,
        })
    }

    /// Suspend this wallet (soft kill), preserving all remaining budget.
    pub fn suspend(&mut self, reason: impl Into<String>) {
        if self.state == WalletState::Revoked { return; }
        self.state = WalletState::Suspended;
        self.suspend_reason = Some(reason.into());
    }

    /// Preempt this wallet from a higher-priority task without killing it.
    pub fn preempt(&mut self, preemptor: TaskPriority) -> Result<(), WalletError> {
        if !preemptor.outranks(self.priority) {
            return Err(WalletError::InvalidLimits(format!(
                "priority {:?} cannot preempt {:?}", preemptor, self.priority
            )));
        }
        if self.state == WalletState::Revoked { return Err(WalletError::NotRunnable(self.state)); }
        self.state = WalletState::Preempted;
        self.suspend_reason = Some(format!("preempted by {:?}", preemptor));
        Ok(())
    }

    /// Resume a suspended or preempted wallet. Revoked/exhausted wallets
    /// cannot be resumed.
    pub fn resume(&mut self) -> Result<(), WalletError> {
        match self.state {
            WalletState::Suspended | WalletState::Preempted => {
                self.state = WalletState::Active;
                self.suspend_reason = None;
                Ok(())
            }
            other => Err(WalletError::NotRunnable(other)),
        }
    }

    pub fn revoke(&mut self) {
        self.state = WalletState::Revoked;
        self.suspend_reason = Some("revoked by kill switch".into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wallet(tokens: u64, steps: u64, priority: TaskPriority) -> ComputeWallet {
        let mut limits = ResourceLimits::default();
        limits.inference_tokens = tokens;
        limits.steps = steps;
        limits.memory_seconds = 1000;
        ComputeWallet::new("w1", "agent-a", priority, limits, 1000).unwrap()
    }

    #[test]
    fn atomic_charge_and_exhaustion_soft_kill() {
        let mut w = wallet(100, 3, TaskPriority::SwarmL3);
        let r = w.charge(&ResourceCharge { inference_tokens: 60, steps: 1, ..Default::default() }, 1000).unwrap();
        assert!(r.remaining_tokens == 40 && r.state == WalletState::Active);

        // Second charge exceeds remaining tokens AND steps: nothing is deducted.
        let err = w.charge(&ResourceCharge { inference_tokens: 50, steps: 3, ..Default::default() }, 1000).unwrap_err();
        assert!(matches!(err, WalletError::BudgetExhausted(_)));
        assert_eq!(w.state, WalletState::Suspended);
        assert_eq!(w.usage.inference_tokens, 60);
        assert_eq!(w.usage.steps, 1);

        w.resume().unwrap();
        let r = w.charge(&ResourceCharge { inference_tokens: 40, steps: 2, ..Default::default() }, 1001).unwrap();
        assert!(r.exhausted);
        assert_eq!(w.state, WalletState::Exhausted);
        assert!(w.resume().is_err());
    }

    #[test]
    fn priority_preemption_preserves_state() {
        let mut w = wallet(100, 10, TaskPriority::SwarmL4);
        w.charge(&ResourceCharge { inference_tokens: 25, steps: 1, ..Default::default() }, 1000).unwrap();
        assert!(w.preempt(TaskPriority::Human).is_ok());
        assert_eq!(w.state, WalletState::Preempted);
        assert_eq!(w.remaining("tokens"), 75);
        assert!(w.preempt(TaskPriority::SwarmL4).is_err());
        w.resume().unwrap();
        assert_eq!(w.state, WalletState::Active);
        assert!(TaskPriority::Orchestrator.outranks(TaskPriority::Human));
    }

    #[test]
    fn token_bucket_refill_up_to_capacity() {
        let mut w = wallet(100, 10, TaskPriority::SwarmL3);
        w.limits.refill_tokens_per_sec = 10;
        w.charge(&ResourceCharge { inference_tokens: 100, steps: 1, ..Default::default() }, 1000).unwrap();
        assert_eq!(w.state, WalletState::Exhausted);
        w.state = WalletState::Active;
        w.refill(1005);
        assert_eq!(w.remaining("tokens"), 50);
        let r = w.charge(&ResourceCharge { inference_tokens: 10, steps: 1, ..Default::default() }, 1005).unwrap();
        assert_eq!(r.remaining_tokens, 40);
    }

    #[test]
    fn rejects_invalid_limits() {
        let mut limits = ResourceLimits::default();
        limits.cpu_quota_pct = 0;
        assert!(matches!(
            ComputeWallet::new("w", "o", TaskPriority::Human, limits, 0),
            Err(WalletError::InvalidLimits(_))
        ));
    }
}
