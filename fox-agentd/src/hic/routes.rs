use axum::{extract::{Path, State}, http::StatusCode, Json};
use fox_core::human_control::{AutonomyTier, HumanAttestation, HumanDecision};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::{AppState, ApprovalStatus};
use super::{verify_human_attestation, HicError, OperatorRegistry, RegisteredOperator};

#[derive(Deserialize)]
pub struct EnrollOperatorBody {
    pub operator_id: String,
    pub key_fingerprint: String,
    pub public_key_b64: String,
    pub auth_assurance: fox_core::human_control::AuthAssurance,
    #[serde(default)]
    pub hardware_backed: bool,
}

#[derive(Deserialize)]
pub struct AutonomyBody {
    pub new_tier: AutonomyTier,
    pub attestation: HumanAttestation,
}

#[derive(Deserialize)]
pub struct OverrideBody {
    pub action: String, // pause_all | gravity_kill | trip_circuit_breaker
    pub run_id: Option<String>,
    pub attestation: HumanAttestation,
}

fn hic_error_status(e: &HicError) -> StatusCode {
    match e {
        HicError::ActionHashMismatch | HicError::TimestampParse | HicError::ExpiredChallenge => StatusCode::BAD_REQUEST,
        HicError::HardwareAssuranceRequired => StatusCode::FORBIDDEN,
        _ => StatusCode::UNAUTHORIZED,
    }
}

fn load_registry() -> OperatorRegistry { OperatorRegistry::load() }

fn expected_action_for_approval(approval_id: &str, run_id: &str, action: &str, detail: &str) -> String {
    fox_core::ledger::sha256_hex(format!("hic:approval|{approval_id}|{run_id}|{action}|{detail}").as_bytes())
}

/// GET /api/hic/overview — active runs + tiers, pending approval challenges,
/// operator fingerprints, and recent verified HIC attestations.
pub async fn hic_overview(State(state): State<AppState>) -> Json<Value> {
    let runs: Vec<Value> = {
        let map = state.runs.lock().unwrap_or_else(|e| e.into_inner());
        map.values()
            .filter(|r| r.status == "running")
            .map(|r| json!({
                "run_id": r.run_id,
                "workflow_name": r.workflow_name,
                "status": r.status,
                "autonomy_tier": r.workflow.policy.human_control.as_ref().map(|h| h.tier.as_str()).unwrap_or("bounded_autonomy"),
                "require_hardware_backed_key": r.workflow.policy.human_control.as_ref().map(|h| h.require_hardware_backed_key).unwrap_or(false),
            }))
            .collect()
    };
    let mut pending = Vec::new();
    {
        let map = state.approvals.lock().await;
        for a in map.values().filter(|a| a.status == ApprovalStatus::Pending) {
            pending.push(json!({
                "approval_id": a.id,
                "run_id": a.run_id,
                "step_name": a.node_id,
                "action": a.action,
                "airlock_summary": a.detail,
                "target_action_hash": expected_action_for_approval(&a.id, &a.run_id, &a.action, &a.detail),
                "expires_at": chrono::DateTime::parse_from_rfc3339(&a.ts)
                    .map(|t| (t + chrono::Duration::seconds(a.timeout_seconds as i64)).to_rfc3339())
                    .unwrap_or_default(),
            }));
        }
    }
    let recent: Vec<Value> = state.hic_attestations.lock().unwrap_or_else(|e| e.into_inner())
        .iter().rev().take(50).map(|a| serde_json::to_value(a).unwrap_or(json!({}))).collect();
    Json(json!({
        "active_runs": runs,
        "pending_approvals": pending,
        "operators": load_registry().list(),
        "recent_attestations": recent,
    }))
}

/// POST /api/hic/operators/enroll — validate & persist a trusted operator key.
pub async fn enroll_operator(
    State(state): State<AppState>,
    Json(body): Json<EnrollOperatorBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    if body.operator_id.trim().is_empty() {
        return Err((StatusCode::BAD_REQUEST, Json(json!({"error": "operator_id required"}))));
    }
    let mut reg = load_registry();
    let op = RegisteredOperator {
        operator_id: body.operator_id,
        key_fingerprint: body.key_fingerprint.to_ascii_lowercase(),
        public_key_b64: body.public_key_b64,
        auth_assurance: body.auth_assurance,
        hardware_backed: body.hardware_backed,
        enrolled_at: chrono::Utc::now().to_rfc3339(),
    };
    if let Err(e) = reg.enroll(op.clone()) {
        return Err((StatusCode::UNPROCESSABLE_ENTITY, Json(json!({"error": e}))));
    }
    let _ = state.append_ledger(
        fox_core::LedgerEventType::Decision,
        &op.operator_id,
        &json!({"hic": "hic_operator_enrolled", "key_fingerprint": op.key_fingerprint}),
        fox_core::ledger::safe_metadata([
            ("hic_event", "hic_operator_enrolled"),
            ("operator_id", op.operator_id.as_str()),
            ("key_fingerprint", op.key_fingerprint.as_str()),
            ("auth_assurance", op.auth_assurance.as_str()),
        ]),
    );
    Ok(Json(json!({"enrolled": true, "operator": op})))
}

fn record_hic(state: &AppState, att: &HumanAttestation, extra: &[(&str, &str)]) {
    let mut md = vec![
        ("hic_event", "hic_attestation"),
        ("attestation_id", att.attestation_id.as_str()),
        ("operator_id", att.operator_id.as_str()),
        ("key_fingerprint", att.key_fingerprint.as_str()),
        ("auth_assurance", att.auth_assurance.as_str()),
        ("decision", att.decision.as_str()),
        ("target_action_hash", att.target_action_hash.as_str()),
        ("run_id", att.run_id.as_str()),
    ];
    md.extend_from_slice(extra);
    let _ = state.append_ledger(
        fox_core::LedgerEventType::Approval,
        &att.operator_id,
        &json!({"hic": "hic_attestation", "attestation_id": att.attestation_id,
                "decision": att.decision.as_str(), "target_action_hash": att.target_action_hash}),
        fox_core::ledger::safe_metadata(md),
    );
    state.hic_attestations.lock().unwrap_or_else(|e| e.into_inner()).push(att.clone());
}

/// POST /api/hic/approvals/{approval_id}/decide — cryptographic sign-off.
pub async fn decide_approval_hic(
    State(state): State<AppState>,
    Path(approval_id): Path<String>,
    Json(att): Json<HumanAttestation>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let (run_id, action, detail, require_hw) = {
        let map = state.approvals.lock().await;
        let a = map.get(&approval_id).filter(|a| a.status == ApprovalStatus::Pending)
            .ok_or((StatusCode::NOT_FOUND, Json(json!({"error": "no pending approval"}))))?;
        let hw = {
            let runs = state.runs.lock().unwrap_or_else(|e| e.into_inner());
            runs.get(&a.run_id).and_then(|r| r.workflow.policy.human_control.as_ref())
                .map(|h| h.require_hardware_backed_key).unwrap_or(false)
        };
        (a.run_id.clone(), a.action.clone(), a.detail.clone(), hw)
    };
    let expected = expected_action_for_approval(&approval_id, &run_id, &action, &detail);
    let reg = load_registry();
    let verified = verify_human_attestation(&att, &expected, require_hw, &reg)
        .map_err(|e| (hic_error_status(&e), Json(json!({"error": e.to_string()}))))?;
    let approved = att.decision == HumanDecision::Approve;
    let deny_and_kill = att.decision == HumanDecision::DenyAndKill;

    record_hic(&state, &att, &[("approval_id", approval_id.as_str())]);

    use fox_core::{KillTarget, KillTrigger};
    if deny_and_kill {
        let _ = crate::aos::run_kill_switch(&state, crate::aos::KillSwitchRequest {
            target: KillTarget::Run { run_id: run_id.clone() },
            trigger: Some(KillTrigger::OperatorApi),
            reason: Some("HIC signed DenyAndKill".into()),
            steps: None,
            snapshot_id: None,
        }).await;
    }
    if let Some(tx) = state.approval_senders.lock().await.remove(&approval_id) {
        let _ = tx.send(approved);
    }
    if let Some(req) = state.approvals.lock().await.get_mut(&approval_id) {
        req.status = if approved { ApprovalStatus::Approved } else { ApprovalStatus::Denied };
    }
    state.save_approvals();
    state.emit(crate::RunEvent::new(&run_id, "hic_operator", crate::Plane::Control,
        if approved { "hic_approved" } else { "hic_denied" },
        format!("{} signed {} by {}", att.attestation_id, att.decision.as_str(), verified.operator_id)));
    Ok(Json(json!({"approval_id": approval_id, "run_id": run_id, "decision": att.decision.as_str(), "verified": true})))
}

/// POST /api/hic/runs/{run_id}/autonomy — signed dynamic autonomy change.
pub async fn set_run_autonomy(
    State(state): State<AppState>,
    Path(run_id): Path<String>,
    Json(body): Json<AutonomyBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let expected = fox_core::ledger::sha256_hex(format!("autonomy:{}:{}", run_id, body.new_tier.as_str()).as_bytes());
    let reg = load_registry();
    let verified = verify_human_attestation(&body.attestation, &expected, true, &reg)
        .map_err(|e| (hic_error_status(&e), Json(json!({"error": e.to_string()}))))?;
    record_hic(&state, &body.attestation, &[
        ("autonomy_tier", body.new_tier.as_str()),
        ("action", "autonomy_change"),
    ]);
    state.emit(crate::RunEvent::new(&run_id, "hic_operator", crate::Plane::Control,
        "hic_autonomy_changed", format!("operator {} set autonomy {}", verified.operator_id, body.new_tier.as_str())));
    Ok(Json(json!({"run_id": run_id, "new_tier": body.new_tier.as_str(), "verified": true})))
}

/// POST /api/hic/override — signed emergency operator action.
pub async fn hic_override(
    State(state): State<AppState>,
    Json(body): Json<OverrideBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let target = body.run_id.clone().unwrap_or_else(|| "__global__".to_string());
    let expected = fox_core::ledger::sha256_hex(format!("hic:override|{}|{}", body.action, target).as_bytes());
    let reg = load_registry();
    let verified = verify_human_attestation(&body.attestation, &expected, true, &reg)
        .map_err(|e| (hic_error_status(&e), Json(json!({"error": e.to_string()}))))?;
    use fox_core::{KillTarget, KillTrigger};
    match body.action.as_str() {
        "pause_all" | "gravity_kill" => {
            let _ = crate::aos::run_kill_switch(&state, crate::aos::KillSwitchRequest {
                target: KillTarget::Run { run_id: target.clone() },
                trigger: Some(KillTrigger::OperatorApi),
                reason: Some(format!("HIC signed {}", body.action)),
                steps: None,
                snapshot_id: None,
            }).await;
        }
        "trip_circuit_breaker" => {
            state.record_breaker_failure("global", "__global__", &format!("HIC operator override by {}", verified.operator_id), true);
        }
        _ => return Err((StatusCode::BAD_REQUEST, Json(json!({"error": "unsupported override action"})))),
    }
    record_hic(&state, &body.attestation, &[("override_action", body.action.as_str())]);
    state.emit(crate::RunEvent::new(&target, "hic_operator", crate::Plane::Control,
        "hic_override", format!("{} signed {}", verified.operator_id, body.action)));
    Ok(Json(json!({"action": body.action, "target": target, "verified": true})))
}
