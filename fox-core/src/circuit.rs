//! Circuit breakers for agent suppression (misbehavior containment).
//!
//! A breaker sits in front of a scope — an agent run (`agent:<run_id>`),
//! a workflow (`workflow:<name>`), or the whole swarm (`global:__global__`)
//! — and opens when failures (critic soft/hard kills, constitution
//! violations, wallet exhaustion, HITL denials, loop detection) pile up
//! consecutively. While open, work in that scope is refused. After a
//! cooldown the breaker half-opens and admits a trial; enough
//! consecutive successes close it again. Operators can always reset.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BreakerState {
    Closed,
    Open,
    HalfOpen,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CircuitBreaker {
    pub id: String,
    /// "agent" | "workflow" | "global"
    pub scope: String,
    pub state: BreakerState,
    pub consecutive_failures: u32,
    pub consecutive_successes: u32,
    pub total_failures: u64,
    pub total_successes: u64,
    pub failure_threshold: u32,
    pub success_threshold: u32,
    pub cooldown_secs: u64,
    pub opened_at: Option<String>,
    pub opened_at_unix: Option<i64>,
    pub last_reason: Option<String>,
    pub trial_in_flight: bool,
}

impl CircuitBreaker {
    pub fn new(id: &str, scope: &str, failure_threshold: u32, cooldown_secs: u64, success_threshold: u32) -> Self {
        Self {
            id: id.to_string(),
            scope: scope.to_string(),
            state: BreakerState::Closed,
            consecutive_failures: 0,
            consecutive_successes: 0,
            total_failures: 0,
            total_successes: 0,
            failure_threshold: failure_threshold.max(1),
            success_threshold: success_threshold.max(1),
            cooldown_secs,
            opened_at: None,
            opened_at_unix: None,
            last_reason: None,
            trial_in_flight: false,
        }
    }

    fn trip(&mut self, reason: &str, opened_at: &str, now_unix: i64) {
        if self.state != BreakerState::Open {
            self.opened_at = Some(opened_at.to_string());
            self.opened_at_unix = Some(now_unix);
        }
        self.state = BreakerState::Open;
        self.trial_in_flight = false;
        self.last_reason = Some(reason.to_string());
    }

    /// Record a failure signal. `force` trips immediately regardless of
    /// threshold (e.g. critic HardKill). Returns true if now open.
    pub fn record_failure(&mut self, reason: &str, opened_at: &str, now_unix: i64, force: bool) -> bool {
        self.total_failures += 1;
        self.consecutive_failures += 1;
        self.consecutive_successes = 0;
        self.last_reason = Some(reason.to_string());
        match self.state {
            BreakerState::HalfOpen => {
                self.trip(reason, opened_at, now_unix);
                true
            }
            BreakerState::Closed if force || self.consecutive_failures >= self.failure_threshold => {
                self.trip(reason, opened_at, now_unix);
                true
            }
            _ => self.state == BreakerState::Open,
        }
    }

    /// Record a success. Returns true if this call closed the breaker.
    pub fn record_success(&mut self) -> bool {
        self.total_successes += 1;
        self.consecutive_successes += 1;
        self.consecutive_failures = 0;
        self.trial_in_flight = false;
        if self.state == BreakerState::HalfOpen && self.consecutive_successes >= self.success_threshold {
            self.state = BreakerState::Closed;
            self.consecutive_successes = 0;
            self.opened_at = None;
            self.opened_at_unix = None;
            return true;
        }
        false
    }

    /// May work proceed right now? Open → HalfOpen transition happens
    /// here once the cooldown has elapsed; in HalfOpen only one trial
    /// is admitted at a time. Returns (allowed, transitioned_to_half_open).
    pub fn allow(&mut self, now_unix: i64) -> (bool, bool) {
        match self.state {
            BreakerState::Closed => (true, false),
            BreakerState::HalfOpen => {
                if self.trial_in_flight { (false, false) } else { self.trial_in_flight = true; (true, false) }
            }
            BreakerState::Open => {
                let ready = self.opened_at_unix
                    .map(|t| now_unix - t >= self.cooldown_secs as i64)
                    .unwrap_or(true);
                if ready {
                    self.state = BreakerState::HalfOpen;
                    self.consecutive_successes = 0;
                    self.trial_in_flight = true;
                    (true, true)
                } else {
                    (false, false)
                }
            }
        }
    }

    /// Advance Open → HalfOpen once the cooldown has elapsed, without
    /// admitting a trial (that happens in `allow()` at gate-check time).
    /// Read paths (breaker list) call this so UIs don't show stale OPEN.
    /// Returns true if the state transitioned.
    pub fn refresh(&mut self, now_unix: i64) -> bool {
        if self.state != BreakerState::Open { return false; }
        let ready = self.opened_at_unix
            .map(|t| now_unix - t >= self.cooldown_secs as i64)
            .unwrap_or(true);
        if ready {
            self.state = BreakerState::HalfOpen;
            self.consecutive_successes = 0;
            true
        } else { false }
    }

    pub fn is_open(&self) -> bool { self.state == BreakerState::Open }

    pub fn reset(&mut self) {
        self.state = BreakerState::Closed;
        self.consecutive_failures = 0;
        self.consecutive_successes = 0;
        self.opened_at = None;
        self.opened_at_unix = None;
        self.trial_in_flight = false;
        self.last_reason = Some("manual reset by operator".to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn br(threshold: u32) -> CircuitBreaker {
        CircuitBreaker::new("workflow:t", "workflow", threshold, 60, 2)
    }

    #[test]
    fn trips_after_threshold_consecutive_failures() {
        let mut b = br(3);
        assert!(!b.record_failure("critic:70", "t0", 1000, false));
        assert!(!b.record_failure("critic:70", "t1", 1001, false));
        assert!(b.record_failure("critic:70", "t2", 1002, false));
        assert_eq!(b.state, BreakerState::Open);
        assert_eq!(b.opened_at_unix, Some(1002));
    }

    #[test]
    fn success_resets_consecutive_failures_when_closed() {
        let mut b = br(3);
        b.record_failure("x", "t", 1000, false);
        b.record_failure("x", "t", 1001, false);
        b.record_success();
        assert!(!b.record_failure("x", "t", 1002, false));
        assert_eq!(b.state, BreakerState::Closed);
    }

    #[test]
    fn force_trips_immediately() {
        let mut b = br(5);
        assert!(b.record_failure("critic hard_kill", "t", 1000, true));
        assert_eq!(b.state, BreakerState::Open);
    }

    #[test]
    fn cooldown_half_open_then_successes_close() {
        let mut b = br(1);
        b.record_failure("boom", "t0", 1000, false);
        let (allowed, _) = b.allow(1030);
        assert!(!allowed);
        let (allowed, transitioned) = b.allow(1061);
        assert!(allowed && transitioned);
        assert_eq!(b.state, BreakerState::HalfOpen);
        // second concurrent trial refused
        let (allowed2, _) = b.allow(1061);
        assert!(!allowed2);
        assert!(!b.record_success()); // 1 of 2
        assert!(b.record_success()); // closes
        assert_eq!(b.state, BreakerState::Closed);
    }

    #[test]
    fn refresh_transitions_open_after_cooldown_without_trial() {
        let mut b = CircuitBreaker::new("workflow:t", "workflow", 2, 60, 1);
        b.record_failure("x", "t0", 1000, true);
        assert_eq!(b.state, BreakerState::Open);
        assert!(!b.refresh(1030));
        assert_eq!(b.state, BreakerState::Open);
        assert!(b.refresh(1061));
        assert_eq!(b.state, BreakerState::HalfOpen);
        // refresh must not admit the trial — allow() still owns that and
        // reports no *new* transition afterwards.
        let (allowed, transitioned) = b.allow(1061);
        assert!(allowed);
        assert!(!transitioned);
        assert!(b.trial_in_flight);
    }

    #[test]
    fn half_open_failure_reopens() {
        let mut b = br(1);
        b.record_failure("boom", "t0", 1000, false);
        let (allowed, _) = b.allow(2000);
        assert!(allowed);
        assert!(b.record_failure("still bad", "t1", 2001, false));
        assert_eq!(b.state, BreakerState::Open);
        assert_eq!(b.opened_at_unix, Some(2001));
    }

    #[test]
    fn manual_reset_clears_state() {
        let mut b = br(1);
        b.record_failure("boom", "t0", 1000, true);
        b.reset();
        assert_eq!(b.state, BreakerState::Closed);
        assert_eq!(b.consecutive_failures, 0);
        assert!(b.allow(0).0);
    }
}
