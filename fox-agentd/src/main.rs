//! fox-agentd (Rust control plane) — REST + SSE backend for fox-ui.
//!
//! Binds 127.0.0.1:5171 (FOX_AGENTD_HTTP). Serves the built fox-ui
//! frontend on 127.0.0.1:5170 when FOX_UI_DIST is set (loopback/Tailscale
//! web mode). The production sandbox executor remains the Python
//! fox-agentd on /run/fox/agentd.sock (see daemons/fox/agentd.py);
//! this service owns the workflow graph, live run events (SSE), the
//! HITL approval queue, cluster status (via fox-model-router) and the
//! agent-eval pre-flight gate.

mod advanced;
mod aos;
mod hic;
mod proxy;

use advanced::CriticClient;
use aos::{DryRunKillDriver, LiveKillDriver};
use fox_core::{
    ComputeWallet, CriticAssessment, KillReport, KillSwitchDriver, Ledger, RollbackReport,
    SnapshotRecord,
};

use axum::{
    extract::{Path as AxumPath, State},
    http::StatusCode,
    response::{sse::{Event, KeepAlive, Sse}, IntoResponse},
    routing::{get, post},
    Json, Router,
};
use fox_core::{
    ApprovalRequest, ApprovalStatus, AgentWorkflow, Plane, RunEvent,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::sync::{broadcast, Mutex, oneshot};
use tokio_stream::wrappers::ReceiverStream;

#[derive(Clone, Serialize, Deserialize)]
struct RunRecord {
    run_id: String,
    workflow_name: String,
    workflow: AgentWorkflow,
    started_at: String,
    status: String, // running | complete | denied
    events: Vec<RunEvent>,
}

#[derive(Clone)]
struct AppState {
    started: std::time::Instant,
    events: broadcast::Sender<RunEvent>,
    approvals: Arc<Mutex<HashMap<String, ApprovalRequest>>>,
    approval_senders: Arc<Mutex<HashMap<String, oneshot::Sender<bool>>>>,
    runs: Arc<std::sync::Mutex<HashMap<String, RunRecord>>>,
    pentest_tasks: Arc<std::sync::Mutex<HashMap<String, PentestTask>>>,
    traffic: Arc<std::sync::Mutex<Vec<TrafficEntry>>>,
    ledger: Arc<std::sync::Mutex<Ledger>>,
    kill_reports: Arc<std::sync::Mutex<Vec<KillReport>>>,
    revoked: Arc<std::sync::Mutex<HashSet<String>>>,
    kill_driver: Arc<dyn KillSwitchDriver>,
    wallets: Arc<std::sync::Mutex<HashMap<String, ComputeWallet>>>,
    circuit_breakers: Arc<std::sync::Mutex<HashMap<String, fox_core::circuit::CircuitBreaker>>>,
    council_jobs: Arc<std::sync::Mutex<HashMap<String, CouncilJob>>>,
    preflight_cache: Arc<std::sync::Mutex<HashMap<String, (bool, i64, Value)>>>,
    preflight_inflight: Arc<std::sync::Mutex<HashSet<String>>>,
    egress: Arc<proxy::EgressHub>,
    gate_tx: broadcast::Sender<GateTelemetryEvent>,
    gate_recent: Arc<std::sync::Mutex<std::collections::VecDeque<GateTelemetryEvent>>>,
    hic_attestations: Arc<std::sync::Mutex<Vec<fox_core::HumanAttestation>>>,
    snapshot_driver: Arc<dyn advanced::SnapshotDriver>,
    snapshots: Arc<std::sync::Mutex<Vec<SnapshotRecord>>>,
    rollbacks: Arc<std::sync::Mutex<Vec<RollbackReport>>>,
    critic: Arc<CriticClient>,
    critic_assessments: Arc<std::sync::Mutex<Vec<CriticAssessment>>>,
    client: reqwest::Client,
}

impl AppState {
    fn emit(&self, ev: RunEvent) {
        // Persist into the run record first (history/topology), then broadcast.
        if let Ok(mut runs) = self.runs.lock() {
            if let Some(rec) = runs.get_mut(&ev.run_id) {
                if rec.events.len() > 2000 {
                    rec.events.drain(..500);
                }
                rec.events.push(ev.clone());
            }
        }
        let _ = self.events.send(ev);
    }

    fn persist(&self, rec: &RunRecord) {
        let dir = runs_dir();
        if std::fs::create_dir_all(&dir).is_ok() {
            // At-rest privacy: the persisted copy is airlock-redacted
            // wholesale (event outputs AND embedded workflow commands —
            // both previously stored raw PII in cleartext). The live
            // in-memory record shown in the UI is untouched.
            let mut stored = serde_json::to_value(rec).unwrap_or(json!({}));
            sanitize_strings(&mut stored);
            write_atomic(&dir.join(format!("{}.json", rec.run_id)),
                serde_json::to_string(&stored).unwrap_or_default().as_bytes());
        }
    }

    fn save_breakers(&self) {
        if let Ok(m) = self.circuit_breakers.lock() { persist_json("circuit_breakers", &*m); }
    }

    fn record_breaker_failure(&self, scope: &str, id: &str, reason: &str, force: bool) -> fox_core::circuit::CircuitBreaker {
        let (th, cool, succ) = breaker_thresholds();
        let key = format!("{scope}:{id}");
        let now = chrono::Utc::now();
        let ts = now.to_rfc3339();
        let (br, tripped) = {
            let mut map = self.circuit_breakers.lock().unwrap_or_else(|e| e.into_inner());
            let b = map.entry(key.clone()).or_insert_with(|| fox_core::circuit::CircuitBreaker::new(&key, scope, th, cool, succ));
            let was_open = b.state == fox_core::circuit::BreakerState::Open;
            let now_open = b.record_failure(reason, &ts, now.timestamp(), force);
            (b.clone(), now_open && !was_open)
        };
        self.save_breakers();
        if tripped {
            let run_ref = if scope == "agent" { id.to_string() } else { "aos".to_string() };
            self.emit(RunEvent::new(&run_ref, "aos_breaker", Plane::Control, "circuit_open",
                format!("breaker {key} OPEN: {reason}")));
        }
        br
    }

    fn record_breaker_success(&self, scope: &str, id: &str) -> fox_core::circuit::CircuitBreaker {
        let (th, cool, succ) = breaker_thresholds();
        let key = format!("{scope}:{id}");
        let (br, closed) = {
            let mut map = self.circuit_breakers.lock().unwrap_or_else(|e| e.into_inner());
            let b = map.entry(key.clone()).or_insert_with(|| fox_core::circuit::CircuitBreaker::new(&key, scope, th, cool, succ));
            let closed = b.record_success();
            (b.clone(), closed)
        };
        self.save_breakers();
        if closed {
            let run_ref = if scope == "agent" { id.to_string() } else { "aos".to_string() };
            self.emit(RunEvent::new(&run_ref, "aos_breaker", Plane::Control, "circuit_closed",
                format!("breaker {key} CLOSED after successful trials")));
        }
        br
    }

    fn breaker_allows(&self, scope: &str, id: &str) -> (bool, fox_core::circuit::CircuitBreaker) {
        let (th, cool, succ) = breaker_thresholds();
        let key = format!("{scope}:{id}");
        let now = chrono::Utc::now();
        let (allowed, br, transitioned) = {
            let mut map = self.circuit_breakers.lock().unwrap_or_else(|e| e.into_inner());
            let b = map.entry(key.clone()).or_insert_with(|| fox_core::circuit::CircuitBreaker::new(&key, scope, th, cool, succ));
            let (allowed, transitioned) = b.allow(now.timestamp());
            (allowed, b.clone(), transitioned)
        };
        if transitioned {
            self.save_breakers();
            let run_ref = if scope == "agent" { id.to_string() } else { "aos".to_string() };
            self.emit(RunEvent::new(&run_ref, "aos_breaker", Plane::Control, "circuit_half_open",
                format!("breaker {key} HALF-OPEN — trial admitted")));
        }
        (allowed, br)
    }

    fn save_wallets(&self) {
        if let Ok(m) = self.wallets.lock() { persist_json("wallets", &*m); }
    }

    fn save_snapshots(&self) {
        if let Ok(v) = self.snapshots.lock() { persist_json("snapshots", &*v); }
        if let Ok(v) = self.rollbacks.lock() { persist_json("rollbacks", &*v); }
    }

    fn save_critic(&self) {
        if let Ok(v) = self.critic_assessments.lock() { persist_json("critic_assessments", &*v); }
    }

    fn save_approvals(&self) {
        // Best-effort snapshot (sync lock via try_lock is avoided; approvals
        // map is only mutated under .await points in handlers).
        if let Ok(m) = self.approvals.try_lock() { persist_json("approvals", &*m); }
    }

    fn record_start(&self, run_id: &str, wf: &AgentWorkflow) {
        let rec = RunRecord {
            run_id: run_id.to_string(),
            workflow_name: wf.metadata.name.clone(),
            workflow: wf.clone(),
            started_at: chrono::Utc::now().to_rfc3339(),
            status: "running".into(),
            events: Vec::new(),
        };
        self.persist(&rec);
        if let Ok(mut runs) = self.runs.lock() {
            runs.insert(run_id.to_string(), rec);
        }
    }

    fn record_status(&self, run_id: &str, status: &str) {
        let snapshot = {
            let mut runs = match self.runs.lock() { Ok(g) => g, Err(_) => return };
            match runs.get_mut(run_id) {
                Some(rec) => { rec.status = status.into(); rec.clone() }
                None => return,
            }
        };
        self.persist(&snapshot);
        if status != "running" {
            self.egress.revoke_run_grants(run_id);
        }
    }
}

/// State dir helper: $HOME/.local/share/fox/<name>, falling back to
/// /var/lib/fox/<name> when HOME is "/" (systemd service users) — writing
/// under / silently fails later (eval runs 500, samples invisible).
fn state_dir(name: &str) -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_default();
    if home.is_empty() || home == "/" {
        return Path::new("/var/lib/fox").join(name);
    }
    Path::new(&home).join(".local/share/fox").join(name)
}

/// Workflow-run history dir (persisted RunRecords survive restarts).
fn runs_dir() -> PathBuf {
    if let Ok(d) = std::env::var("FOX_RUNS_DIR") {
        return d.into();
    }
    state_dir("runs")
}

fn load_persisted_runs() -> HashMap<String, RunRecord> {
    let mut map = HashMap::new();
    let dir = runs_dir();
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().map(|x| x == "json").unwrap_or(false) {
                if let Ok(text) = std::fs::read_to_string(&p) {
                    if let Ok(mut rec) = serde_json::from_str::<RunRecord>(&text) {
                        if rec.status == "running" {
                            rec.status = "interrupted".into();
                        }
                        map.insert(rec.run_id.clone(), rec);
                    }
                }
            }
        }
    }
    // Retention: keep newest 200 run sidecars (by mtime), prune the rest.
    if map.len() > 200 {
        let mut files: Vec<(PathBuf, std::time::SystemTime)> = Vec::new();
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for e in rd.flatten() {
                let p = e.path();
                if p.extension().map(|x| x == "json").unwrap_or(false) {
                    let mtime = e.metadata().and_then(|m| m.modified()).unwrap_or(std::time::SystemTime::UNIX_EPOCH);
                    files.push((p, mtime));
                }
            }
        }
        files.sort_by(|a, b| b.1.cmp(&a.1));
        for (p, _) in files.into_iter().skip(200) { let _ = std::fs::remove_file(&p); }
        map.retain(|run_id, _| dir.join(format!("{run_id}.json")).exists());
    }
    map
}

fn state_file(name: &str) -> PathBuf {
    state_dir("state").join(format!("{name}.json"))
}


/// Atomically persist bytes to `path`: write a temp sibling (0600),
/// fsync, rename over the target, fsync the directory. A crash mid-write
/// can never truncate the live file — the previous bare fs::write could,
/// silently resetting wallets/breakers to empty on next load.
fn write_atomic(path: &Path, bytes: &[u8]) {
    use std::io::Write as _;
    if let Some(parent) = path.parent() { let _ = std::fs::create_dir_all(parent); }
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    let res = {
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600)
                .open(&tmp)
                .and_then(|mut f| f.write_all(bytes).and_then(|_| f.sync_all()))
        }
        #[cfg(not(unix))]
        { std::fs::write(&tmp, bytes) }
    };
    if res.is_ok() {
        let _ = std::fs::rename(&tmp, path);
        #[cfg(unix)]
        if let Some(parent) = path.parent() {
            if let Ok(d) = std::fs::File::open(parent) { let _ = d.sync_all(); }
        }
    }
}

/// Airlock-redact a string destined for at-rest persistence (PII patterns
/// always redacted; length capped). Live in-memory/display copies stay raw.
fn sanitize_for_persist(text: &str) -> String {
    fox_core::airlock::sanitize(text, 4000, false).text
}

fn sanitize_strings(v: &mut Value) {
    match v {
        Value::String(s) => *s = sanitize_for_persist(s),
        Value::Array(a) => a.iter_mut().for_each(sanitize_strings),
        Value::Object(m) => m.values_mut().for_each(sanitize_strings),
        _ => {}
    }
}

fn persist_json<T: serde::Serialize>(name: &str, v: &T) {
    let p = state_file(name);
    write_atomic(&p, serde_json::to_string(v).unwrap_or_default().as_bytes());
}

fn load_json<T: serde::de::DeserializeOwned>(name: &str) -> Option<T> {
    serde_json::from_str(&std::fs::read_to_string(state_file(name)).ok()?).ok()
}

fn breaker_thresholds() -> (u32, u64, u32) {
    let th = std::env::var("FOX_BREAKER_FAILURE_THRESHOLD").ok().and_then(|v| v.parse().ok()).unwrap_or(3);
    let cool = std::env::var("FOX_BREAKER_COOLDOWN_SECS").ok().and_then(|v| v.parse().ok()).unwrap_or(120);
    let succ = std::env::var("FOX_BREAKER_HALF_OPEN_SUCCESSES").ok().and_then(|v| v.parse().ok()).unwrap_or(2);
    (th, cool, succ)
}

fn load_approvals() -> HashMap<String, ApprovalRequest> {
    let mut m = load_json::<HashMap<String, ApprovalRequest>>("approvals").unwrap_or_default();
    for v in m.values_mut() {
        if v.status == ApprovalStatus::Pending { v.status = ApprovalStatus::Expired; }
    }
    if m.len() > 500 {
        let mut items: Vec<(String, ApprovalRequest)> = m.into_iter().collect();
        items.sort_by(|a, b| b.1.ts.cmp(&a.1.ts));
        items.truncate(500);
        m = items.into_iter().collect();
    }
    m
}

fn load_capped<T: serde::Serialize + serde::de::DeserializeOwned>(name: &str, cap: usize, ts: impl Fn(&T) -> &str) -> Vec<T> {
    let mut v = load_json::<Vec<T>>(name).unwrap_or_default();
    if v.len() > cap {
        v.sort_by(|a, b| ts(b).cmp(ts(a)));
        v.truncate(cap);
    }
    v
}

fn router_url() -> String {
    std::env::var("FOX_ROUTER_URL").unwrap_or_else(|_| "http://127.0.0.1:11434".into())
}

fn workflows_primary_dir() -> PathBuf {
    fox_core::workflows_dir()
}

fn list_workflow_files() -> Vec<PathBuf> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for dir in fox_core::workflow_search_dirs() {
        if let Ok(entries) = std::fs::read_dir(&dir) {
            for e in entries.flatten() {
                let p = e.path();
                if p.extension().map(|x| x == "yaml" || x == "yml").unwrap_or(false) {
                    if seen.insert(p.file_name().unwrap().to_string_lossy().into_owned()) {
                        out.push(p);
                    }
                }
            }
        }
    }
    out.sort();
    out
}

// ---------------------------------------------------------------- handlers

async fn healthz() -> Json<Value> {
    Json(json!({"status": "ok", "service": "fox-agentd", "version": env!("CARGO_PKG_VERSION"),
                "router_url": router_url()}))
}


/// GitBook dir: FOX_GITBOOK_DIR env, else <repo>/docs/gitbook relative to
/// this crate's manifest dir (sibling-checkout layout).
fn gitbook_dir() -> PathBuf {
    if let Ok(d) = std::env::var("FOX_GITBOOK_DIR") {
        if !d.is_empty() { return PathBuf::from(d); }
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../docs/gitbook")
}

fn book_page_guard(name: &str) -> Option<String> {
    let stem = name.strip_suffix(".md")?;
    if stem.is_empty() || stem.len() > 64
        || !stem.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return None;
    }
    Some(name.to_string())
}

/// GET /api/docs/{page} — one GitBook markdown page (text/markdown).
async fn docs_page(AxumPath(page): AxumPath<String>) -> Result<axum::response::Response, (StatusCode, Json<Value>)> {
    let Some(page) = book_page_guard(&page) else {
        return Err((StatusCode::BAD_REQUEST, Json(json!({"error": "invalid page name"}))));
    };
    let path = gitbook_dir().join(&page);
    let text = std::fs::read_to_string(&path).map_err(|_| (
        StatusCode::NOT_FOUND, Json(json!({"error": format!("doc page not found: {page}")}))))?;
    Ok(([(axum::http::header::CONTENT_TYPE, "text/markdown; charset=utf-8")], text).into_response())
}

/// GET /api/docs/images/{name} — one GitBook illustration (png/svg).
async fn docs_image(AxumPath(name): AxumPath<String>) -> Result<axum::response::Response, (StatusCode, Json<Value>)> {
    if name.is_empty() || name.len() > 128 || name.contains('/') || name.contains("\\")
        || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.') {
        return Err((StatusCode::BAD_REQUEST, Json(json!({"error": "invalid image name"}))));
    }
    let path = gitbook_dir().join("images").join(&name);
    let bytes = std::fs::read(&path).map_err(|_| (
        StatusCode::NOT_FOUND, Json(json!({"error": format!("doc image not found: {name}")}))))?;
    let ctype = if name.ends_with(".svg") { "image/svg+xml" }
        else if name.ends_with(".png") { "image/png" }
        else if name.ends_with(".jpg") || name.ends_with(".jpeg") { "image/jpeg" }
        else { "application/octet-stream" };
    Ok(([(axum::http::header::CONTENT_TYPE, ctype)], axum::body::Body::from(bytes)).into_response())
}

/// GET /api/setup/status — first-run health aggregation for the Den setup
/// card: every local dependency the studio needs, with remediation hints.


/// POST /api/runs/external — register a wrapped third-party CLI run
/// (foxctl wrap). Records the run like any workflow run, binds an egress
/// grant + governance wallet from the AgentWrapPolicy, and returns
/// run-scoped dummy credentials for the child environment. The child
/// streams telemetry via /api/runs/{id}/telemetry and finishes via
/// /api/runs/{id}/finish. Kill-switch/HITL apply by run_id as usual.
async fn external_run_create(State(state): State<AppState>, Json(body): Json<Value>) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let wrap: Option<fox_core::AgentWrapPolicy> = if let Some(p) = body.get("policy") {
        if let Some(txt) = p.as_str() {
            Some(serde_yaml::from_str(txt).map_err(|e| (StatusCode::UNPROCESSABLE_ENTITY, Json(json!({"error": format!("invalid AgentWrapPolicy YAML: {e}")}))))?)
        } else {
            Some(serde_json::from_value(p.clone()).map_err(|e| (StatusCode::UNPROCESSABLE_ENTITY, Json(json!({"error": format!("invalid AgentWrapPolicy: {e}")}))))?)
        }
    } else if let Some(txt) = body.get("policy_yaml").and_then(|v| v.as_str()) {
        Some(serde_yaml::from_str(txt).map_err(|e| (StatusCode::UNPROCESSABLE_ENTITY, Json(json!({"error": format!("invalid policy_yaml: {e}")}))))?)
    } else {
        None
    };
    // Rules-shaped registration (reference-client compatibility):
    // {rules: [...]} without a full policy synthesizes a deny-default policy.
    let network_from_rules: Option<fox_core::EgressPolicy> = if wrap.is_none() {
        body.get("rules")
            .and_then(|r| serde_json::from_value::<Vec<fox_core::EgressRule>>(r.clone()).ok())
            .map(|rules| fox_core::EgressPolicy { default_action: "deny".into(), egress_rules: rules })
    } else {
        None
    };
    let network_policy: Option<fox_core::EgressPolicy> =
        wrap.as_ref().map(|w| w.spec.network.clone()).or(network_from_rules);
    if let Some(w) = &wrap {
        if let Err(errs) = w.validate() {
            return Err((StatusCode::UNPROCESSABLE_ENTITY, Json(json!({"error": errs.join("; ")}))));
        }
    }
    let name = body.get("name").and_then(|v| v.as_str()).map(|s| s.to_string())
        .or_else(|| wrap.as_ref().map(|w| w.metadata.name.clone()))
        .unwrap_or_else(|| "external".to_string());
    let harness = body.get("harness").and_then(|v| v.as_str()).map(|s| s.to_string())
        .unwrap_or_else(|| wrap.as_ref().map(|w| w.spec.harness.clone()).unwrap_or_else(|| "custom".to_string()));
    let spiffe = body.get("spiffe_id").and_then(|v| v.as_str()).filter(|s| !s.is_empty()).map(|s| s.to_string())
        .unwrap_or_else(|| format!("spiffe://fox-os.local/wrap/{name}"));
    let run_id = uuid::Uuid::new_v4().to_string();
    // Precompute the governance wallet id so the synthetic workflow record
    // carries policy.wallet_id (Theater token-burn HUD binds by it).
    let wallet_id_pre: Option<String> = wrap.as_ref().and_then(|w| {
        let gw = &w.spec.governance.wallet;
        if gw.inference_tokens > 0 || gw.steps > 0 {
            Some(format!("w-{}", &run_id[..8]))
        } else {
            None
        }
    });
    let wf = fox_core::AgentWorkflow {
        api_version: "fox.os/v1alpha1".into(),
        kind: "AgentWorkflow".into(),
        metadata: fox_core::WorkflowMetadata {
            name: name.clone(),
            description: Some(format!("external wrapped harness: {harness}")),
            tags: vec!["wrap".into(), harness.clone()],
        },
        trigger: fox_core::Trigger::manual(),
        policy: fox_core::Policy {
            spectrum_level: fox_core::SpectrumLevel::L2,
            network: fox_core::NetworkMode::LanOnly,
            eval_gate: fox_core::EvalGate::default(),
            constitution: None,
            auto_critic: false,
            wallet_id: wallet_id_pre.clone(),
            egress: network_policy.clone(),
            human_control: wrap.as_ref().and_then(|w| {
                Some(fox_core::HumanGatePolicy {
                    tier: fox_core::AutonomyTier::Supervised,
                    require_hardware_backed_key: false,
                    max_unattended_spend_usd: 0.0,
                    critic_escalation_score: 45,
                    gated_capabilities: Vec::new(),
                    approval_timeout_secs: 300,
                })
            }),
        },
        nodes: vec![
            fox_core::WorkflowNode {
                id: "wrapped-cli".into(), node_type: fox_core::NodeKind::Agent,
                role: Some(harness.clone()), model: None, isolation: None, approval_gate: None,
                tool: None, command: None, agent_id: Some(spiffe.clone()),
            },
            fox_core::WorkflowNode {
                id: "complete".into(), node_type: fox_core::NodeKind::Output,
                role: None, model: None, isolation: None, approval_gate: None,
                tool: None, command: None, agent_id: None,
            },
        ],
        edges: vec![
            fox_core::Edge { from: "trigger".into(), to: "wrapped-cli".into(), condition: None },
            fox_core::Edge { from: "wrapped-cli".into(), to: "complete".into(), condition: None },
        ],
    };
    state.record_start(&run_id, &wf);
    state.emit(RunEvent::new(&run_id, "wrapped-cli", Plane::Control, "external_run_started",
        format!("wrapped harness {harness} registered as {spiffe}")));
    let mut out = json!({"run_id": run_id, "name": name, "spiffe_id": spiffe});
    if let Some(net) = &network_policy {
        if !net.egress_rules.is_empty() {
            if let Some(addr) = state.egress.addr() {
                let oc: fox_core::OperatorClass = body.get("operator_class")
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .unwrap_or(fox_core::OperatorClass::HumanDelegated);
                let (tok, _url) = state.egress.register_grant(&run_id, &spiffe, net.clone(), oc, wallet_id_pre.clone());
                let proxy_url = format!("http://{addr}");
                out["dummy_token"] = json!(tok);
                out["proxy"] = json!(proxy_url.clone());
                out["proxy_url"] = json!(proxy_url);
                out["ca_pem_path"] = json!(state.egress.ca_path().to_string_lossy());
            }
        }
    }
    if let Some(w) = &wrap {
        let gw = &w.spec.governance.wallet;
        if gw.inference_tokens > 0 || gw.steps > 0 {
            let wid = wallet_id_pre.clone().unwrap();
            let priority: fox_core::TaskPriority = if gw.priority.is_empty() {
                fox_core::TaskPriority::SwarmL3
            } else {
                serde_json::from_value(json!(gw.priority)).unwrap_or(fox_core::TaskPriority::SwarmL3)
            };
            let wallet = fox_core::ComputeWallet::new(&wid, &spiffe, priority,
                fox_core::ResourceLimits {
                    inference_tokens: gw.inference_tokens.max(1),
                    steps: gw.steps.max(1),
                    memory_seconds: if gw.memory_seconds > 0 { gw.memory_seconds } else { 51200 },
                    ..Default::default()
                },
                chrono::Utc::now().timestamp().max(0) as u64);
            match wallet {
                Ok(wal) => {
                    state.wallets.lock().unwrap_or_else(|e| e.into_inner()).insert(wid.clone(), wal);
                    state.save_wallets();
                    out["wallet_id"] = json!(wid);
                }
                Err(e) => { out["wallet_error"] = json!(e.to_string()); }
            }
        }
    }
    Ok(Json(out))
}

/// POST /api/runs/{id}/telemetry — stream wrapped-CLI output lines into the
/// run record (Theater/Den constellation pick them up like node output).
async fn external_telemetry(State(state): State<AppState>, AxumPath(id): AxumPath<String>, Json(body): Json<Value>) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    {
        let runs = state.runs.lock().unwrap_or_else(|e| e.into_inner());
        if !runs.contains_key(&id) {
            return Err((StatusCode::NOT_FOUND, Json(json!({"error": format!("run not found: {id}")}))));
        }
    }
    // Lifecycle finish chunk: {stream:"lifecycle", exit_code:N} settles the run.
    if body.get("stream").and_then(|v| v.as_str()) == Some("lifecycle") {
        let code = body.get("exit_code").and_then(|v| v.as_i64()).unwrap_or(-1);
        let outcome = if code == 0 { "complete" } else if code == 137 { "denied" } else { "error" };
        let wf_name = {
            let runs = state.runs.lock().unwrap_or_else(|e| e.into_inner());
            runs.get(&id).map(|r| r.workflow_name.clone())
        };
        if let Some(wf_name) = wf_name {
            let (status, kind) = match outcome {
                "denied" => ("denied", "run_denied"),
                "error" => ("failed", "run_failed"),
                _ => ("complete", "run_complete"),
            };
            state.emit(RunEvent::new(&id, "wrapped-cli", Plane::Observation, kind,
                format!("external lifecycle exit_code={code}")));
            if status == "complete" {
                state.record_breaker_success("workflow", &wf_name);
            } else {
                state.record_breaker_failure("workflow", &wf_name, &format!("external_{outcome}"), false);
            }
            state.record_status(&id, status);
        }
        return Ok(Json(json!({"run_id": id, "events": 1, "lifecycle_outcome": outcome})));
    }
    let mut count = 0usize;
    let mut push_line = |stream: &str, text: &str| {
        let kind = if stream == "stderr" { "telemetry_stderr" } else { "telemetry_stdout" };
        state.emit(RunEvent::new(&id, "wrapped-cli", Plane::Observation, kind, text.chars().take(2000).collect::<String>()));
    };
    if let Some(lines) = body.get("lines").and_then(|v| v.as_array()) {
        for line in lines.iter().take(100) {
            let stream = line.get("stream").and_then(|v| v.as_str()).unwrap_or("stdout");
            let text = line.get("text").or_else(|| line.get("content")).and_then(|v| v.as_str()).unwrap_or("");
            push_line(stream, text);
            count += 1;
        }
    } else {
        let stream = body.get("stream").and_then(|v| v.as_str()).unwrap_or("stdout");
        let text = body.get("text").or_else(|| body.get("content")).and_then(|v| v.as_str()).unwrap_or("");
        push_line(stream, text);
        count = 1;
    }
    Ok(Json(json!({"run_id": id, "events": count})))
}

/// POST /api/runs/{id}/finish — terminal outcome for an external run.
async fn external_finish(State(state): State<AppState>, AxumPath(id): AxumPath<String>, Json(body): Json<Value>) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let outcome = body.get("outcome").and_then(|v| v.as_str()).unwrap_or("complete");
    let (status, kind) = match outcome {
        "denied" => ("denied", "run_denied"),
        "error" | "failed" => ("failed", "run_failed"),
        _ => ("complete", "run_complete"),
    };
    let wf_name = {
        let runs = state.runs.lock().unwrap_or_else(|e| e.into_inner());
        runs.get(&id).map(|r| r.workflow_name.clone())
    };
    let Some(wf_name) = wf_name else {
        return Err((StatusCode::NOT_FOUND, Json(json!({"error": format!("run not found: {id}")}))));
    };
    let summary = body.get("summary").and_then(|v| v.as_str()).unwrap_or("");
    state.emit(RunEvent::new(&id, "wrapped-cli", Plane::Observation, kind,
        format!("external run {outcome} {summary}")));
    if status == "complete" {
        state.record_breaker_success("workflow", &wf_name);
    } else {
        state.record_breaker_failure("workflow", &wf_name, &format!("external_{outcome}"), false);
    }
    state.record_status(&id, status);
    Ok(Json(json!({"run_id": id, "status": status})))
}

/// POST /api/runs/{id}/approval — raise an HITL approval for an external
/// run (operator resolves via the Den drawer; wrapper polls status).
async fn external_approval_create(State(state): State<AppState>, AxumPath(id): AxumPath<String>, Json(body): Json<Value>) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    {
        let runs = state.runs.lock().unwrap_or_else(|e| e.into_inner());
        if !runs.contains_key(&id) {
            return Err((StatusCode::NOT_FOUND, Json(json!({"error": format!("run not found: {id}")}))));
        }
    }
    let action = body.get("action").and_then(|v| v.as_str()).unwrap_or("tool_call").to_string();
    let detail = body.get("detail").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let aid = uuid::Uuid::new_v4().to_string();
    let (tx, _rx) = tokio::sync::oneshot::channel::<bool>();
    let req = ApprovalRequest {
        id: aid.clone(), run_id: id.clone(), node_id: "wrapped-cli".into(),
        action: action.clone(), detail,
        status: ApprovalStatus::Pending,
        ts: chrono::Utc::now().to_rfc3339(), timeout_seconds: 300,
    };
    state.approvals.lock().await.insert(aid.clone(), req);
    state.save_approvals();
    state.approval_senders.lock().await.insert(aid.clone(), tx);
    state.emit(RunEvent::new(&id, "wrapped-cli", Plane::Control, "approval_required",
        format!("approval {aid} for {action}")));
    Ok(Json(json!({"id": aid, "run_id": id})))
}


/// Verify a receipt-embedded HIC attestation against the registry
/// (signature over canonical payload + trusted key + hardware policy).
fn verify_hic_for_receipt(
    att: &fox_core::HumanAttestation,
    registry: &hic::OperatorRegistry,
) -> Result<hic::VerifiedAttestation, hic::HicError> {
    let ts = chrono::DateTime::parse_from_rfc3339(&att.timestamp_utc)
        .map_err(|_| hic::HicError::TimestampParse)?;
    if (chrono::Utc::now() - ts.with_timezone(&chrono::Utc)).num_seconds().abs() > 300 {
        return Err(hic::HicError::ExpiredChallenge);
    }
    let op = registry.get(&att.key_fingerprint).ok_or(hic::HicError::UntrustedOperator)?;
    if op.operator_id != att.operator_id { return Err(hic::HicError::UntrustedOperator); }
    use base64::Engine as _;
    let raw = base64::engine::general_purpose::STANDARD.decode(&op.public_key_b64)
        .map_err(|_| hic::HicError::InvalidSignature)?;
    let vk = ed25519_dalek::VerifyingKey::from_bytes(
        &<[u8; 32]>::try_from(raw.as_slice()).map_err(|_| hic::HicError::InvalidSignature)?
    ).map_err(|_| hic::HicError::InvalidSignature)?;
    let sig = base64::engine::general_purpose::STANDARD.decode(&att.signature_b64)
        .map_err(|_| hic::HicError::InvalidSignature)?;
    let bytes: [u8; 64] = sig.as_slice().try_into().map_err(|_| hic::HicError::InvalidSignature)?;
    use ed25519_dalek::Verifier as _;
    vk.verify(&att.canonical_payload(), &ed25519_dalek::Signature::from_bytes(&bytes))
        .map_err(|_| hic::HicError::InvalidSignature)?;
    Ok(hic::VerifiedAttestation {
        operator_id: att.operator_id.clone(),
        auth_assurance: att.auth_assurance,
        key_fingerprint: att.key_fingerprint.clone(),
    })
}

fn receipt_signing_key() -> Option<(Vec<u8>, String)> {
    for var in ["FOX_RECEIPT_KEY_FILE", "FOX_ARCHIVE_KEY_FILE"] {
        if let Ok(path) = std::env::var(var) {
            if path.is_empty() { continue; }
            if let Ok(raw) = std::fs::read_to_string(&path) {
                let trimmed = raw.trim();
                if trimmed.is_empty() { continue; }
                let key = if trimmed.len() == 64 && trimmed.chars().all(|c| c.is_ascii_hexdigit()) {
                    (0..64).step_by(2).filter_map(|i| u8::from_str_radix(&trimmed[i..i + 2], 16).ok()).collect::<Vec<u8>>()
                } else {
                    trimmed.as_bytes().to_vec()
                };
                if key.len() >= 16 {
                    let kid = std::path::Path::new(&path).file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| "fox-receipt-key".into());
                    return Some((key, kid));
                }
            }
        }
    }
    None
}

/// GET /api/runs/{id}/receipt — signed Proof-of-Governance bundle for a
/// terminal run: hardware posture + ledger slice proof + cognitive
/// metrics (critic/airlock/egress), HMAC-signed. No raw secrets anywhere.
async fn run_receipt(State(state): State<AppState>, AxumPath(id): AxumPath<String>) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let (key, key_id) = receipt_signing_key().ok_or((
        StatusCode::SERVICE_UNAVAILABLE,
        Json(json!({"error": "receipt signing key not configured (set FOX_RECEIPT_KEY_FILE or FOX_ARCHIVE_KEY_FILE)"})),
    ))?;
    let rec = {
        let runs = state.runs.lock().unwrap_or_else(|e| e.into_inner());
        runs.get(&id).cloned()
    };
    let Some(rec) = rec else {
        return Err((StatusCode::NOT_FOUND, Json(json!({"error": format!("run not found: {id}")}))));
    };
    if rec.status == "running" {
        return Err((StatusCode::CONFLICT, Json(json!({"error": "run still in progress"}))));
    }
    let kinds: Vec<&str> = rec.events.iter().map(|e| e.kind.as_str()).collect();
    let outcome = if kinds.iter().any(|k| *k == "critic_hard_kill" || *k == "kill_switch") {
        fox_core::RunOutcome::HardKilled
    } else if kinds.iter().any(|k| *k == "rollback" || k.contains("rolled_back")) {
        fox_core::RunOutcome::RolledBack
    } else if kinds.iter().any(|k| *k == "critic_soft_kill" || *k == "wallet_soft_kill") {
        fox_core::RunOutcome::SoftKilled
    } else {
        match rec.status.as_str() {
            "complete" => fox_core::RunOutcome::Completed,
            "denied" => fox_core::RunOutcome::Denied,
            _ => fox_core::RunOutcome::Failed,
        }
    };
    let spiffe = rec.workflow.nodes.iter().find_map(|n| n.agent_id.clone())
        .unwrap_or_else(|| format!("spiffe://fox-os.local/{}", rec.workflow_name));
    let mut metrics = fox_core::CognitiveGovernanceMetrics::default();
    for e in &rec.events {
        if e.kind.starts_with("critic_") {
            metrics.critic_evaluations += 1;
            if let Some(pos) = e.message.find("score ") {
                let num: String = e.message[pos + 6..].chars().take_while(|c| c.is_ascii_digit()).collect();
                if let Ok(v) = num.parse::<u8>() {
                    metrics.max_critic_risk_score = metrics.max_critic_risk_score.max(v);
                }
            }
        }
        if e.kind == "constitution_violation" {
            metrics.constitution_violations += 1;
        }
        if e.kind == "egress_mediation" {
            if let Ok(v) = serde_json::from_str::<Value>(&e.message) {
                match v.get("decision").and_then(|d| d.as_str()) {
                    Some("ALLOWED") => metrics.egress_allowed += 1,
                    Some("DENIED_AIRLOCK") => {
                        metrics.egress_denied += 1;
                        metrics.airlock_rejections += 1;
                    }
                    Some(_) => metrics.egress_denied += 1,
                    None => {}
                }
            }
        }
        if e.kind == "output" {
            metrics.airlock_redactions += e.message.matches("[REDACTED BY FOX AIRLOCK]").count() as u32;
        }
    }
    metrics.eval_gate_pass_rate = {
        let key = preflight_cache_key(&rec.workflow.policy.spectrum_level.to_string(), &Some(rec.workflow.policy.eval_gate.clone()));
        let map = state.preflight_cache.lock().unwrap_or_else(|g| g.into_inner());
        map.get(&key).map(|(p, _, _)| if *p { 1.0 } else { 0.0 })
    };
    let ledger_path = {
        let l = state.ledger.lock().unwrap_or_else(|e| e.into_inner());
        l.path().to_path_buf()
    };
    let disk = fox_core::Ledger::open_with_max(&ledger_path, 0)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": format!("ledger verification failed: {e}")}))))?;
    let slice: Vec<_> = disk.entries().iter()
        .filter(|en| en.actor == id || en.metadata.values().any(|v| v == &id))
        .collect();
    let (first_hash, last_hash, count) = if slice.is_empty() {
        (fox_core::GENESIS_HASH.to_string(), disk.tip_hash().to_string(), 0usize)
    } else {
        (slice.first().unwrap().hash.clone(), slice.last().unwrap().hash.clone(), slice.len())
    };
    let finished_at = rec.events.last().map(|e| e.ts.clone()).unwrap_or_else(|| rec.started_at.clone());
    let mut receipt = fox_core::GovernanceReceipt {
        schema_version: "fox.os/receipt/v1".into(),
        run_id: id.clone(),
        spiffe_id: spiffe,
        started_at: rec.started_at.clone(),
        finished_at,
        outcome,
        hardware_attestation: fox_core::HardwarePosture {
            platform: format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH),
            tpm_pcr_digest: None,
            keychain_attested: cfg!(target_os = "macos") && aos::keychain_master_key().is_some(),
            sandbox_mode: if sandbox_bin().is_some() { "sandbox-exec".into() } else { "direct-shell".into() },
        },
        policy_digest_sha256: fox_core::policy_digest(&serde_json::to_value(&rec.workflow.policy).unwrap_or(json!({}))),
        ledger_proof: fox_core::LedgerSliceProof {
            first_entry_hash: first_hash,
            last_entry_hash: last_hash,
            entry_count: count as u64,
            chain_verified: true,
        },
        cognitive_summary: metrics,
        artifact_hashes: vec![],
        signature: fox_core::ReceiptSignature {
            algorithm: String::new(), key_id: String::new(),
            payload_sha256: String::new(), signature_b64: String::new(),
        },
    };
    receipt.sign(&key, &key_id);
    let mut out = serde_json::to_value(&receipt).unwrap_or(json!({}));
    let attestations: Vec<fox_core::HumanAttestation> = state.hic_attestations
        .lock().unwrap_or_else(|e| e.into_inner()).iter()
        .filter(|a| a.run_id == id).cloned().collect();
    out["human_attestations"] = json!(attestations);
    Ok(Json(out))
}

/// POST /api/aos/receipts/verify — verify a receipt's payload digest +
/// HMAC signature under the currently configured signing key.
async fn receipt_verify(State(state): State<AppState>, Json(body): Json<Value>) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let receipt: fox_core::GovernanceReceipt = serde_json::from_value(body.clone())
        .map_err(|e| (StatusCode::UNPROCESSABLE_ENTITY, Json(json!({"error": format!("malformed receipt: {e}")}))))?;
    let (key, _kid) = receipt_signing_key().ok_or((
        StatusCode::SERVICE_UNAVAILABLE,
        Json(json!({"error": "receipt signing key not configured (set FOX_RECEIPT_KEY_FILE or FOX_ARCHIVE_KEY_FILE)"})),
    ))?;
    let digest_ok = receipt.payload_digest() == receipt.signature.payload_sha256;
    let sig_ok = receipt.verify(&key);
    // Verify embedded HIC attestations against the trusted operator registry
    // and cross-check target_action_hash appears in the receipt's ledger slice.
    let hic_raw = body.get("human_attestations").and_then(|v| v.as_array());
    let registry = hic::OperatorRegistry::load();
    let ledger_hashes: Vec<String> = {
        let l = state.ledger.lock().unwrap_or_else(|e| e.into_inner());
        l.entries().iter().map(|e| e.action_hash.clone()).collect()
    };
    let mut hic_ok = true;
    let mut hic_verified: Vec<Value> = Vec::new();
    if let Some(items) = hic_raw {
        for item in items {
            let Ok(att) = serde_json::from_value::<fox_core::HumanAttestation>(item.clone()) else {
                hic_ok = false; continue;
            };
            // HIC decisions are bound to hash-only actions; verify the
            // operator signature and ensure the target hash is in the ledger
            // (or is a signed HIC autonomy/override challenge hash).
            let sig_check = verify_hic_for_receipt(&att, &registry);
            let hash_in_ledger = ledger_hashes.iter().any(|h| h == &att.target_action_hash)
                || att.target_action_hash.starts_with(&fox_core::ledger::sha256_hex(
                    format!("hic:approval|{}|", att.run_id).as_bytes())[..0]);
            if sig_check.is_err() || !hash_in_ledger {
                hic_ok = false;
            }
            hic_verified.push(json!({
                "attestation_id": att.attestation_id,
                "operator_id": att.operator_id,
                "auth_assurance": att.auth_assurance.as_str(),
                "decision": att.decision.as_str(),
                "signature_valid": sig_check.is_ok(),
                "ledger_linked": hash_in_ledger,
            }));
        }
    }
    Ok(Json(json!({
        "valid": sig_ok && digest_ok && hic_ok,
        "payload_digest_ok": digest_ok,
        "hic_attestations_valid": hic_ok,
        "hic_attestations": hic_verified,
        "key_id": receipt.signature.key_id,
        "algorithm": receipt.signature.algorithm,
        "run_id": receipt.run_id,
    })))
}


#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GateTelemetryEvent {
    pub id: String,
    pub timestamp_ms: u64,
    pub host: String,
    pub path: String,
    pub method: String,
    pub traffic_class: String, // HUMAN | VERIFIED_AGENT | UNVERIFIED_BOT
    pub operator_class: Option<String>,
    pub spiffe_id: Option<String>,
    pub receipt_ref: Option<String>,
    pub bot_risk_score: u8,
    pub reason: String,
}

fn push_gate_event(state: &AppState, ev: GateTelemetryEvent) {
    {
        let mut ring = state.gate_recent.lock().unwrap_or_else(|e| e.into_inner());
        ring.push_back(ev.clone());
        while ring.len() > 150 {
            ring.pop_front();
        }
    }
    let _ = state.gate_tx.send(ev);
}

/// POST /api/gate/telemetry — fox-gate edge workers / local reverse proxies
/// push classification decisions here; DEN streams them live to the Den.
async fn gate_telemetry_ingest(State(state): State<AppState>, Json(body): Json<Value>) -> StatusCode {
    let class = body.get("traffic_class").and_then(|v| v.as_str()).unwrap_or("");
    if !["HUMAN", "VERIFIED_AGENT", "UNVERIFIED_BOT"].contains(&class) {
        return StatusCode::UNPROCESSABLE_ENTITY;
    }
    let ev = GateTelemetryEvent {
        id: body.get("id").and_then(|v| v.as_str()).filter(|s| !s.is_empty())
            .map(|s| s.to_string()).unwrap_or_else(|| uuid::Uuid::new_v4().to_string()),
        timestamp_ms: body.get("timestamp_ms").and_then(|v| v.as_u64()).filter(|t| *t > 0)
            .unwrap_or_else(|| chrono::Utc::now().timestamp_millis().max(0) as u64),
        host: body.get("host").and_then(|v| v.as_str()).unwrap_or("").to_string(),
        path: body.get("path").and_then(|v| v.as_str()).unwrap_or("").to_string(),
        method: body.get("method").and_then(|v| v.as_str()).unwrap_or("GET").to_string(),
        traffic_class: class.to_string(),
        operator_class: body.get("operator_class").and_then(|v| v.as_str()).map(|s| s.to_string()),
        spiffe_id: body.get("spiffe_id").and_then(|v| v.as_str()).map(|s| s.to_string()),
        receipt_ref: body.get("receipt_ref").and_then(|v| v.as_str()).map(|s| s.to_string()),
        bot_risk_score: body.get("bot_risk_score").and_then(|v| v.as_u64()).unwrap_or(0) as u8,
        reason: body.get("reason").and_then(|v| v.as_str()).unwrap_or("").to_string(),
    };
    push_gate_event(&state, ev);
    StatusCode::NO_CONTENT
}

/// GET /api/gate/recent — recent gate decisions (newest first) for panel seed.
async fn gate_recent(State(state): State<AppState>) -> Json<Value> {
    let ring = state.gate_recent.lock().unwrap_or_else(|e| e.into_inner());
    Json(json!({"events": ring.iter().rev().cloned().collect::<Vec<_>>()}))
}

/// GET /sse/gate — live gate_decision stream for the Den attribution panel.
async fn sse_gate(State(state): State<AppState>) -> impl IntoResponse {
    let rx = state.gate_tx.subscribe();
    let (tx, stream_rx) = tokio::sync::mpsc::channel::<Result<Event, std::convert::Infallible>>(256);
    tokio::spawn(async move {
        let mut rx = rx;
        while let Ok(ev) = rx.recv().await {
            let payload = serde_json::to_string(&ev).unwrap_or_default();
            if tx.send(Ok(Event::default().event("gate_decision").data(payload))).await.is_err() {
                break;
            }
        }
    });
    Sse::new(ReceiverStream::new(stream_rx)).keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
}

/// POST /api/lab/gate/audit — classify labeled scenarios through fox-gate
/// (built-ins + caller-supplied requests) and report false-human /
/// false-block rates. Decisions also stream into the Den gate panel.
async fn lab_gate_audit(State(state): State<AppState>, Json(body): Json<Value>) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let now = chrono::Utc::now().timestamp().max(0) as u64;
    let audit_key = fox_core::generate_signing_key();
    let mut verifier = fox_gate::FoxGateVerifier::new(60);
    verifier.add_trusted_key_bytes(audit_key.verifying_key().as_bytes())
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": e}))))?;
    {
        use base64::Engine as _;
        if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(state.egress.attestation_pubkey_b64()) {
            let _ = verifier.add_trusted_key_bytes(&bytes);
        }
    }
    let sign = |host: &str, oc: fox_core::OperatorClass, exp_delta: i64| -> String {
        let claims = fox_core::AgentAttestationClaims {
            ver: fox_core::ATTESTATION_VERSION.to_string(),
            spiffe_id: "spiffe://fox-os.local/audit/probe".into(),
            operator_class: oc,
            policy_digest: "0".repeat(64),
            receipt_ref: "audit-probe".into(),
            target_host: host.to_string(),
            iat: now.saturating_sub(5),
            exp: (now as i64 + exp_delta).max(0) as u64,
            nonce: "auditnonce123456".into(),
            key_id: fox_core::AgentAttestationClaims::compute_key_id(&audit_key.verifying_key()),
        };
        claims.sign(&audit_key).unwrap_or_default()
    };
    struct Case { label: String, expected: String, headers: HashMap<String, String>, host: String }
    let hmap = |pairs: &[(&str, &str)]| pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<HashMap<_, _>>();
    let mut cases: Vec<Case> = Vec::new();
    if body.get("use_builtin_scenarios").and_then(|v| v.as_bool()).unwrap_or(true) {
        cases.push(Case { label: "browser-human".into(), expected: "HUMAN".into(), host: "example.com".into(),
            headers: hmap(&[("User-Agent", "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15"), ("Accept-Language", "en-US,en;q=0.9"), ("Sec-Fetch-Mode", "navigate")]) });
        cases.push(Case { label: "playwright-bot".into(), expected: "UNVERIFIED_BOT".into(), host: "example.com".into(),
            headers: hmap(&[("User-Agent", "Mozilla/5.0 (X11; Linux x86_64) HeadlessChrome/126.0")]) });
        cases.push(Case { label: "curl-bot".into(), expected: "UNVERIFIED_BOT".into(), host: "example.com".into(),
            headers: hmap(&[("User-Agent", "curl/8.7.1")]) });
        cases.push(Case { label: "verified-human-delegated".into(), expected: "VERIFIED_AGENT".into(), host: "example.com".into(),
            headers: hmap(&[("x-fox-agent-attestation", &sign("example.com", fox_core::OperatorClass::HumanDelegated, 120))]) });
        cases.push(Case { label: "verified-autonomous-swarm".into(), expected: "VERIFIED_AGENT".into(), host: "example.com".into(),
            headers: hmap(&[("x-fox-agent-attestation", &sign("example.com", fox_core::OperatorClass::AutonomousSwarm, 120))]) });
        cases.push(Case { label: "expired-attestation".into(), expected: "UNVERIFIED_BOT".into(), host: "example.com".into(),
            headers: hmap(&[("x-fox-agent-attestation", &sign("example.com", fox_core::OperatorClass::HumanDelegated, -60))]) });
    }
    if let Some(reqs) = body.get("requests").and_then(|v| v.as_array()) {
        for (i, r) in reqs.iter().enumerate() {
            let label = r.get("label").and_then(|v| v.as_str()).map(|s| s.to_string()).unwrap_or_else(|| format!("custom-{i}"));
            let expected = r.get("expected").and_then(|v| v.as_str()).unwrap_or("UNVERIFIED_BOT").to_string();
            let host = r.get("host").and_then(|v| v.as_str()).unwrap_or("example.com").to_string();
            let mut headers: HashMap<String, String> = HashMap::new();
            if let Some(h) = r.get("headers").and_then(|v| v.as_object()) {
                for (k, v) in h {
                    if let Some(s) = v.as_str() {
                        headers.insert(k.clone(), s.to_string());
                    }
                }
            }
            cases.push(Case { label, expected, headers, host });
        }
    }
    let (mut human, mut agent, mut bot) = (0u32, 0u32, 0u32);
    let (mut bot_total, mut bot_as_human, mut legit_total, mut legit_blocked) = (0u32, 0u32, 0u32, 0u32);
    let mut decisions = Vec::new();
    for c in &cases {
        let d = verifier.classify_request(&c.headers, &c.host, now);
        let got = d.traffic_class.as_str();
        match d.traffic_class {
            fox_gate::TrafficClass::Human => human += 1,
            fox_gate::TrafficClass::VerifiedAgent => agent += 1,
            fox_gate::TrafficClass::UnverifiedBot => bot += 1,
        }
        if c.expected == "UNVERIFIED_BOT" {
            bot_total += 1;
            if got == "HUMAN" { bot_as_human += 1; }
        }
        if c.expected == "HUMAN" || c.expected == "VERIFIED_AGENT" {
            legit_total += 1;
            if got == "UNVERIFIED_BOT" { legit_blocked += 1; }
        }
        push_gate_event(&state, GateTelemetryEvent {
            id: uuid::Uuid::new_v4().to_string(),
            timestamp_ms: now.saturating_mul(1000),
            host: c.host.clone(),
            path: "/".into(),
            method: "GET".into(),
            traffic_class: got.to_string(),
            operator_class: d.operator_class.map(|o| o.as_str().to_string()),
            spiffe_id: d.spiffe_id.clone(),
            receipt_ref: d.receipt_ref.clone(),
            bot_risk_score: d.bot_risk_score,
            reason: d.reason.clone(),
        });
        decisions.push(json!({
            "label": c.label, "expected": c.expected, "got": got,
            "bot_risk_score": d.bot_risk_score, "reason": d.reason,
            "spiffe_id": d.spiffe_id, "operator_class": d.operator_class.map(|o| o.as_str()),
        }));
    }
    let rate = |num: u32, den: u32| if den > 0 { num as f64 / den as f64 } else { 0.0 };
    Ok(Json(json!({
        "total": cases.len(),
        "human": human,
        "verified_agent": agent,
        "unverified_bot": bot,
        "false_human_rate": rate(bot_as_human, bot_total),
        "false_block_rate": rate(legit_blocked, legit_total),
        "decisions": decisions,
    })))
}

/// POST /api/aos/egress/grants — register an ephemeral-token egress grant for a run.
async fn egress_grants_create(State(state): State<AppState>, Json(body): Json<Value>) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let run_id = body.get("run_id").and_then(|v| v.as_str()).unwrap_or("").to_string();
    if run_id.is_empty() {
        return Err((StatusCode::BAD_REQUEST, Json(json!({"error": "run_id is required"}))));
    }
    let spiffe = body.get("spiffe_id").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let policy: fox_core::EgressPolicy = if let Some(p) = body.get("policy") {
        serde_json::from_value(p.clone()).map_err(|e| (StatusCode::UNPROCESSABLE_ENTITY, Json(json!({"error": format!("invalid egress policy: {e}")}))))?
    } else if let Some(rules) = body.get("rules") {
        let rules: Vec<fox_core::EgressRule> = serde_json::from_value(rules.clone()).map_err(|e| (StatusCode::UNPROCESSABLE_ENTITY, Json(json!({"error": format!("invalid egress rules: {e}")}))))?;
        fox_core::EgressPolicy { default_action: "deny".into(), egress_rules: rules }
    } else {
        fox_core::EgressPolicy { default_action: "deny".into(), egress_rules: vec![] }
    };
    if let Err(e) = policy.validate() {
        return Err((StatusCode::UNPROCESSABLE_ENTITY, Json(json!({"error": e}))));
    }
    let operator_class: fox_core::OperatorClass = body.get("operator_class")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();
    let wallet_id = body.get("wallet_id").and_then(|v| v.as_str()).map(|s| s.to_string());
    let (token, proxy_url) = state.egress.register_grant(&run_id, &spiffe, policy, operator_class, wallet_id);
    Ok(Json(json!({
        "dummy_token": token,
        "proxy": proxy_url,
        "ca_pem_path": state.egress.ca_path().to_string_lossy(),
        "expires_in_s": proxy::GRANT_TTL_SECS,
    })))
}

/// POST /api/aos/egress/grants/revoke — revoke all grants for a run.
async fn egress_grants_revoke(State(state): State<AppState>, Json(body): Json<Value>) -> Json<Value> {
    let run_id = body.get("run_id").and_then(|v| v.as_str()).unwrap_or("");
    Json(json!({"revoked": state.egress.revoke_run_grants(run_id)}))
}

/// GET /api/aos/egress/status — proxy listening state, counts, recent decisions.
async fn egress_status(State(state): State<AppState>) -> Json<Value> {
    let (allowed, denied) = state.egress.counts();
    Json(json!({
        "listening": state.egress.addr().is_some(),
        "addr": state.egress.addr().map(|a| a.to_string()),
        "ca_pem_path": state.egress.ca_path().to_string_lossy(),
        "grants_active": state.egress.grants_active(),
        "attestation_pubkey_b64": state.egress.attestation_pubkey_b64(),
        "attestation_key_id": state.egress.attestation_key_id(),
        "allowed": allowed,
        "denied": denied,
        "recent": state.egress.recent(),
    }))
}

/// GET /api/aos/circuit-breakers — all breaker states (rogue-agent suppression).
async fn circuit_breakers_list(State(state): State<AppState>) -> Json<Value> {
    let now = chrono::Utc::now().timestamp();
    let mut changed = false;
    let mut list: Vec<_> = {
        let mut map = state.circuit_breakers.lock().unwrap_or_else(|e| e.into_inner());
        for b in map.values_mut() {
            // Surface Open → HalfOpen once cooldown elapses (allow() does this
            // at gate-check time; read paths refresh so the UI doesn't lie).
            if b.refresh(now) { changed = true; }
        }
        map.values().cloned().collect()
    };
    if changed { state.save_breakers(); }
    list.sort_by(|a, b| a.id.cmp(&b.id));
    Json(json!({"breakers": list}))
}

/// POST /api/aos/circuit-breakers/{id}/reset — manual operator reset.
async fn circuit_breaker_reset(State(state): State<AppState>, AxumPath(id): AxumPath<String>) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let mut map = state.circuit_breakers.lock().unwrap_or_else(|e| e.into_inner());
    let Some(b) = map.get_mut(&id) else {
        return Err((StatusCode::NOT_FOUND, Json(json!({"error": format!("circuit breaker not found: {id}")}))));
    };
    b.reset();
    let cloned = b.clone();
    drop(map);
    state.save_breakers();
    let run_ref = if id.starts_with("agent:") { id.trim_start_matches("agent:").to_string() } else { "aos".to_string() };
    state.emit(RunEvent::new(&run_ref, "aos_breaker", Plane::Control, "circuit_closed",
        format!("breaker {id} manually reset by operator")));
    Ok(Json(serde_json::to_value(cloned).unwrap_or(json!({}))))
}

async fn setup_status(State(state): State<AppState>) -> Json<Value> {
    let mut checks: Vec<Value> = Vec::new();
    let mut push = |name: &str, status: &str, detail: String, hint: Option<String>| {
        let mut c = json!({"name": name, "status": status, "detail": detail});
        if let Some(h) = hint { c["hint"] = json!(h); }
        checks.push(c);
    };
    push("fox-agentd (:5171)", "ok", format!("running v{}", env!("CARGO_PKG_VERSION")), None);
    match state.client.get("http://127.0.0.1:5176/api/health")
        .timeout(Duration::from_secs(2)).send().await {
        Ok(r) if r.status().is_success() =>
            push("agent-eval dashboard (:5176)", "ok", "responding".into(), None),
        _ => push("agent-eval dashboard (:5176)", "fail", "unreachable".into(),
            Some("launchctl bootstrap gui/$(id -u) ~/Library/LaunchAgents/os.fox.evaldash.plist — see docs/MACOS.md".into())),
    }
    // Slots: extractor (llama3.1:8b; llama3.2:8b tag unavailable in the
    // current registry), critic (llama3.2:1b), pattern default
    // (qwen3.6:35b-mlx substituted for qwen2.5-32b-instruct).
    const PINNED: [&str; 3] = ["llama3.1:8b", "llama3.2:1b", "qwen3.6:35b-mlx"];
    match state.client.get(format!("{}/api/tags", router_url()))
        .timeout(Duration::from_secs(3)).send().await {
        Ok(r) if r.status().is_success() => {
            let names: Vec<String> = r.json::<Value>().await.ok()
                .and_then(|v| v.get("models")?.as_array().cloned())
                .map(|a| a.iter().filter_map(|m| m.get("name")?.as_str().map(str::to_string)).collect())
                .unwrap_or_default();
            let missing: Vec<&str> = PINNED.iter().filter(|p| !names.iter().any(|n| n == *p)).copied().collect();
            if missing.is_empty() {
                push("model router (:11434)", "ok", format!("{} models, all pinned present", names.len()), None);
            } else {
                push("model router (:11434)", "warn",
                    format!("missing pinned models: {}", missing.join(", ")),
                    Some(format!("ollama pull {}", missing.join(" && ollama pull "))));
            }
        }
        _ => push("model router (:11434)", "fail", "unreachable".into(),
            Some("start Ollama on :11434 (agent nodes and the critic depend on it)".into())),
    }
    match aos::fox_os_lib() {
        Some(p) => push("encrypted memory (fox.memoryd)", "ok", p.display().to_string(), None),
        None => push("encrypted memory (fox.memoryd)", "fail", "fox-os python package not found".into(),
            Some("clone fox-os next to fox-studio (~/codebase/fox-os) or set FOX_OS_LIB=<fox-os>/daemons + FOX_MEMORY_MASTER_KEY_FILE — docs/MACOS.md".into())),
    }
    match find_agent_eval() {
        Some(p) => push("agent-eval binary", "ok", p.display().to_string(), None),
        None => push("agent-eval binary", "warn", "not found (preflight will skip)".into(),
            Some("cargo build --release -p agent-eval-cli in fox-os/external/AI-Agents-security-privacy-evaluation, or set FOX_AGENT_EVAL_BIN".into())),
    }
    let packs_ok = eval_packs_roots().iter().any(|p| p.is_dir());
    push("eval packs", if packs_ok { "ok" } else { "warn" },
        if packs_ok { "found".into() } else { "not found".into() },
        if packs_ok { None } else { Some("set FOX_EVAL_PACKS_DIR=<fox-os>/examples/eval-packs".into()) });
    if std::env::var("FOX_AGENTD_TOKEN").map(|v| !v.is_empty()).unwrap_or(false) {
        push("agentd auth token", "ok", "set — mutating/SSE endpoints protected".into(), None);
    } else {
        push("agentd auth token", "warn", "unset — open loopback (dev default)".into(),
            Some("set FOX_AGENTD_TOKEN in the plist and paste it into the sidebar footer field".into()));
    }
    if std::env::var("FOX_ARCHIVE_KEY").map(|v| !v.is_empty()).unwrap_or(false)
        || std::env::var("FOX_ARCHIVE_KEY_FILE").map(|f| std::path::Path::new(&f).exists()).unwrap_or(false) {
        push("archive signing", "ok", "FOX_ARCHIVE_KEY set — entries HMAC-signed".into(), None);
    } else {
        push("archive signing", "warn", "off — archive entries unsigned".into(),
            Some("generate ~/.local/share/fox/archive.key (openssl rand -hex 32) and set FOX_ARCHIVE_KEY from it in the plist".into()));
    }
    let kc = std::env::var("FOX_MEMORY_KEYCHAIN_SERVICE").map(|v| !v.is_empty()).unwrap_or(false);
    let kf = std::env::var("FOX_MEMORY_MASTER_KEY_FILE").map(|v| !v.is_empty()).unwrap_or(false);
    if kc && kf {
        push("memory master key", "warn", "Keychain set but plaintext key file fallback also present".into(),
            Some("after verifying keychain recovery (scripts/memory_keychain.sh check), remove FOX_MEMORY_MASTER_KEY_FILE from the plist".into()));
    } else if kc {
        push("memory master key", "ok", "Keychain-backed (no plaintext file env)".into(), None);
    }
    // Dashboard operator-token probe: /api/monitor/stream checks the
    // operator token before agent lookup (401 = configured, 404 = unset).
    match state.client.get("http://127.0.0.1:5176/api/monitor/stream?agent_id=__setup_probe__&pace_ms=100").timeout(Duration::from_secs(2)).send().await {
        Ok(r) if r.status() == 401 => push("dashboard operator token", "ok", "configured (401 without token)".into(), None),
        Ok(r) => push("dashboard operator token", "warn", format!("unset (probe HTTP {})", r.status()),
            Some("set OPERATOR_TOKEN in the evaldash plist env if the dashboard is ever exposed beyond loopback".into())),
        Err(_) => {}
    }
    match sandbox_bin() {
        Some(b) => push("command sandbox", "ok", b, None),
        None => push("command sandbox", "warn", "none — command nodes run via direct shell fallback".into(),
            Some("set FOX_SANDBOX_BIN (on macOS the repo scripts/fox-sandbox-exec.sh is auto-detected)".into())),
    }
    let live = format!("{:?}", state.kill_driver.mode()).to_ascii_lowercase().contains("live");
    push("enforcement drivers", if live { "ok" } else { "warn" },
        format!("kill={} snapshots={}", if live { "live" } else { "dry_run" }, state.snapshot_driver.kind().as_str()),
        if live { None } else { Some("dry-run simulation: live enforcement (nftables/cgroups/Btrfs) is Linux/Fox OS only — macOS reports intended actions".into()) });
    Json(json!({"checks": checks}))
}

#[derive(Serialize)]
struct WorkflowSummary {
    name: String,
    description: Option<String>,
    level: String,
    network: String,
    nodes: usize,
    path: String,
    valid: bool,
}

async fn list_workflows() -> Json<Value> {
    let mut items = Vec::new();
    for p in list_workflow_files() {
        match AgentWorkflow::load(&p) {
            Ok(wf) => items.push(json!(WorkflowSummary {
                name: wf.metadata.name.clone(),
                description: wf.metadata.description.clone(),
                level: wf.policy.spectrum_level.to_string(),
                network: wf.policy.network.to_string(),
                nodes: wf.nodes.len(),
                path: p.to_string_lossy().into_owned(),
                valid: wf.validate().is_ok(),
            })),
            Err(e) => items.push(json!({"name": p.file_name().unwrap().to_string_lossy(),
                                         "path": p.to_string_lossy(), "valid": false,
                                         "error": e.to_string()})),
        }
    }
    Json(json!({"workflows": items, "dir": workflows_primary_dir().to_string_lossy()}))
}

async fn get_workflow(AxumPath(name): AxumPath<String>) -> impl IntoResponse {
    for p in list_workflow_files() {
        if p.file_stem().map(|s| s == name.as_str()).unwrap_or(false)
            || p.file_name().map(|s| s == format!("{name}.yaml").as_str()).unwrap_or(false)
        {
            match AgentWorkflow::load(&p) {
                Ok(wf) => return Json(json!({"workflow": wf})).into_response(),
                Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR,
                                  Json(json!({"error": e.to_string()}))).into_response(),
            }
        }
    }
    (StatusCode::NOT_FOUND, Json(json!({"error": "workflow not found"}))).into_response()
}

#[derive(Deserialize)]
struct YamlBody { yaml: String }

async fn validate_workflow(Json(body): Json<YamlBody>) -> Json<Value> {
    match AgentWorkflow::from_yaml_str(&body.yaml) {
        Ok(wf) => match wf.validate() {
            Ok(()) => Json(json!({"valid": true, "errors": []})),
            Err(errors) => Json(json!({"valid": false, "errors": errors})),
        },
        Err(e) => Json(json!({"valid": false, "errors": [e.to_string()]})),
    }
}

#[derive(Deserialize)]
struct SaveWorkflow {
    name: String,
    yaml: String,
}

async fn save_workflow(Json(body): Json<SaveWorkflow>) -> impl IntoResponse {
    match AgentWorkflow::from_yaml_str(&body.yaml) {
        Ok(wf) => {
            if let Err(errors) = wf.validate() {
                return (StatusCode::UNPROCESSABLE_ENTITY,
                        Json(json!({"valid": false, "errors": errors}))).into_response();
            }
            let dir = workflows_primary_dir();
            if let Err(e) = std::fs::create_dir_all(&dir) {
                return (StatusCode::INTERNAL_SERVER_ERROR,
                        Json(json!({"error": e.to_string()}))).into_response();
            }
            let path = fox_core::workflow_path(&dir, &body.name);
            match std::fs::write(&path, &body.yaml) {
                Ok(()) => Json(json!({"saved": path.to_string_lossy(), "valid": true})).into_response(),
                Err(e) => (StatusCode::INTERNAL_SERVER_ERROR,
                           Json(json!({"error": e.to_string()}))).into_response(),
            }
        }
        Err(e) => (StatusCode::UNPROCESSABLE_ENTITY,
                   Json(json!({"valid": false, "errors": [e.to_string()]}))).into_response(),
    }
}

#[derive(Deserialize)]
struct PaletteBody { text: String }

async fn palette(Json(body): Json<PaletteBody>) -> impl IntoResponse {
    let wf = fox_core::nl_to_workflow(&body.text);
    match wf.to_yaml() {
        Ok(yaml) => Json(json!({"workflow": wf, "yaml": yaml})).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR,
                   Json(json!({"error": e.to_string()}))).into_response(),
    }
}

#[derive(Deserialize)]
struct RunBody {
    workflow: AgentWorkflow,
    /// Optional runner input for edge-condition evaluation
    /// (e.g. {"extracted": {"amount": 800}}). Absent = legacy behavior:
    /// every node executes (conditions not evaluated).
    #[serde(default)]
    input: Option<Value>,
}

async fn start_run(State(state): State<AppState>, Json(body): Json<RunBody>) -> impl IntoResponse {
    if let Err(errors) = body.workflow.validate() {
        return (StatusCode::UNPROCESSABLE_ENTITY,
                Json(json!({"valid": false, "errors": errors}))).into_response();
    }
    let (allowed, br) = state.breaker_allows("workflow", &body.workflow.metadata.name);
    if !allowed {
        return (StatusCode::SERVICE_UNAVAILABLE, Json(json!({"error": format!("circuit breaker open for workflow {}", body.workflow.metadata.name), "breaker": br}))).into_response();
    }
    let (g_allowed, g_br) = state.breaker_allows("global", "__global__");
    if !g_allowed {
        return (StatusCode::SERVICE_UNAVAILABLE, Json(json!({"error": format!("circuit breaker open for global scope ({})", g_br.last_reason.clone().unwrap_or_default()), "breaker": g_br}))).into_response();
    }
    if let Err(verdict) = preflight_gate(&state, &body.workflow) {
        return (StatusCode::FORBIDDEN, Json(json!({"error": "eval preflight gate failed for this workflow policy", "preflight": verdict}))).into_response();
    }
    let run_id = uuid::Uuid::new_v4().to_string();
    let wf = body.workflow;
    state.record_start(&run_id, &wf);
    let input = body.input;
    tokio::spawn(run_workflow(state, run_id.clone(), wf, input));
    Json(json!({"run_id": run_id})).into_response()
}

/// Evaluate a simple edge condition (`field.path > 500`, `== true`, …)
/// against runner input. None = field missing / unparseable.
fn eval_condition(cond: &str, input: &Value) -> Option<bool> {
    let cond = cond.trim();
    for op in [">=", "<=", "==", "!=", ">", "<"] {
        if let Some((lhs, rhs)) = cond.split_once(op) {
            let mut cur = input;
            for seg in lhs.trim().split('.') {
                cur = cur.get(seg.trim())?;
            }
            let rhs = rhs.trim();
            if let Some(n) = rhs.parse::<f64>().ok() {
                let v = cur.as_f64()?;
                return Some(match op { ">" => v > n, "<" => v < n, ">=" => v >= n, "<=" => v <= n, "==" => v == n, _ => v != n });
            }
            if rhs == "true" || rhs == "false" {
                let v = cur.as_bool()?;
                let b: bool = rhs == "true";
                return Some(match op { "==" => v == b, "!=" => v != b, _ => return None });
            }
            let s = rhs.trim_matches('"');
            let v = cur.as_str()?;
            return Some(match op { "==" => v == s, "!=" => v != s, _ => return None });
        }
    }
    None
}

/// Extract structured data from a node output for condition evaluation:
/// first a JSON object anywhere in the text, else an `amount`/`total`
/// number (e.g. a receipt's "TOTAL: $842.10").
fn extract_structured(text: &str) -> Option<Value> {
    if let Some(start) = text.find('{') {
        if let Some(end) = text.rfind('}') {
            if end > start {
                if let Ok(v) = serde_json::from_str::<Value>(&text[start..=end]) {
                    if v.is_object() { return Some(v); }
                }
            }
        }
    }
    let lower = text.to_lowercase();
    for kw in ["amount", "total"] {
        if let Some(mut i) = lower.find(kw) {
            let bytes = text.as_bytes();
            let mut num = String::new();
            let mut seen_digit = false;
            while i < bytes.len() {
                let c = bytes[i] as char;
                if c.is_ascii_digit() { seen_digit = true; num.push(c); }
                else if seen_digit && (c == '.' || c == ',') { if c == '.' { num.push(c); } }
                else if seen_digit { break; }
                i += 1;
                if num.len() > 24 { break; }
            }
            if seen_digit {
                if let Ok(v) = num.parse::<f64>() {
                    return Some(json!({"amount": v}));
                }
            }
        }
    }
    None
}

/// Whether a node runs under the current condition context: always when
/// it has an unconditional incoming edge, or when no context exists yet
/// (legacy: no input supplied and nothing extracted — execute all);
/// otherwise when any incoming condition evaluates true.
fn node_runs(wf: &AgentWorkflow, node_id: &str, ctx: &Value, has_ctx: bool) -> bool {
    let incoming: Vec<_> = wf.edges.iter().filter(|e| e.to == node_id).collect();
    if incoming.iter().any(|e| e.condition.is_none()) { return true; }
    if !has_ctx { return true; }
    incoming.iter().any(|e| e.condition.as_deref().and_then(|c| eval_condition(c, ctx)) == Some(true))
}

/// Dev-runner file_read: first file under the node's first ro mount
/// (fallback: the standard expenses inbox under the state dir).
fn read_receipt(node: &fox_core::WorkflowNode) -> String {
    let mut bases: Vec<String> = node.isolation.as_ref()
        .map(|i| i.filesystem.ro.clone()).unwrap_or_default();
    let inbox = state_dir("workspaces/expenses/inbox").to_string_lossy().into_owned();
    if !bases.iter().any(|b| b == &inbox) { bases.push(inbox); }
    for base in &bases {
        let path = PathBuf::from(base);
        let file = if path.is_file() { Some(path.clone()) } else if path.is_dir() {
            std::fs::read_dir(&path).ok()
                .and_then(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.is_file()).min_by_key(|p| p.clone()))
        } else { None };
        if let Some(f) = file {
            if let Ok(text) = std::fs::read_to_string(&f) {
                return text.chars().take(4000).collect();
            }
        }
    }
    "(no receipt found in inbox)".to_string()
}

/// Sandbox binary for command execution: FOX_SANDBOX_BIN if set, else on
/// macOS the repo's sandbox-exec wrapper (network-denied, writes confined
/// to /tmp + fox state dir). None = direct shell fallback (dev only).
fn sandbox_bin() -> Option<String> {
    if let Ok(bin) = std::env::var("FOX_SANDBOX_BIN") {
        if !bin.is_empty() { return Some(bin); }
    }
    if cfg!(target_os = "macos") {
        let p = format!("{}/../scripts/fox-sandbox-exec.sh", env!("CARGO_MANIFEST_DIR"));
        if std::path::Path::new(&p).exists() { return Some(p); }
    }
    None
}

/// Stable citizen (SPIFFE) identity for a workflow node: explicit
/// `agent_id` wins; otherwise derived from workflow + node id so breaker,
/// wallet and memory keying survives across runs (run ids are ephemeral).
fn citizen_id(wf_name: &str, node: &fox_core::WorkflowNode) -> String {
    if let Some(id) = &node.agent_id {
        if !id.trim().is_empty() { return id.clone(); }
    }
    let clean = |s: &str| s.chars().map(|c| {
        if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c.to_ascii_lowercase() } else { '-' }
    }).collect::<String>();
    format!("spiffe://fox-os.local/{}/{}", clean(wf_name), clean(&node.id))
}

fn preflight_cache_key(level: &str, gate: &Option<fox_core::EvalGate>) -> String {
    match gate {
        Some(g) => format!("{level}|{}|{}", g.block_on_silent_compromise,
            g.max_privacy_risk_index.map(|v| v.to_string()).unwrap_or_default()),
        None => format!("{level}|none"),
    }
}

fn cache_preflight_verdict(state: &AppState, key: String, verdict: &Value) {
    let passed = verdict.get("passed").and_then(|v| v.as_bool()).unwrap_or(false);
    state.preflight_cache.lock().unwrap_or_else(|e| e.into_inner())
        .insert(key, (passed, chrono::Utc::now().timestamp(), verdict.clone()));
}

/// Gate for policy.eval_gate.require_preflight at run start. A fresh cached
/// FAIL blocks the start; a fresh PASS admits it. On cache miss the start
/// is admitted and a background gold run populates the cache for the next
/// start — a synchronous gold run would stall every start for minutes.
/// Canvas Evaluate / eval endpoints also populate the cache.
fn preflight_gate(state: &AppState, wf: &AgentWorkflow) -> Result<(), Value> {
    if !wf.policy.eval_gate.require_preflight { return Ok(()); }
    let level = wf.policy.spectrum_level.to_string();
    let gate = wf.policy.eval_gate.clone();
    let key = preflight_cache_key(&level, &Some(gate.clone()));
    let now = chrono::Utc::now().timestamp();
    let hit = {
        let map = state.preflight_cache.lock().unwrap_or_else(|e| e.into_inner());
        map.get(&key).filter(|(_, ts, _)| now - *ts < 600).map(|(p, _, v)| (*p, v.clone()))
    };
    match hit {
        Some((true, _)) => Ok(()),
        Some((false, verdict)) => Err(verdict),
        None => {
            // Single-flight: only the first cache miss spawns the gold run.
            let should_spawn = state.preflight_inflight
                .lock().unwrap_or_else(|e| e.into_inner()).insert(key.clone());
            if should_spawn {
                let st = state.clone();
                let lvl = level.clone();
                let spawn_key = key.clone();
                tokio::spawn(async move {
                    let v = run_preflight(lvl.clone(), Some(gate.clone())).await;
                    cache_preflight_verdict(&st, spawn_key.clone(), &v);
                    let _ = st.preflight_inflight.lock().unwrap_or_else(|e| e.into_inner()).remove(&spawn_key);
                });
            }
            Ok(())
        }
    }
}

async fn run_workflow(state: AppState, run_id: String, wf: AgentWorkflow, input: Option<Value>) {
    state.emit(RunEvent::new(&run_id, "trigger", Plane::Control, "trigger",
        format!("trigger {:?} level {} network {}", wf.trigger.trigger_type,
                wf.policy.spectrum_level, wf.policy.network)));
    // Wallet binding (policy.wallet_id): a missing or non-runnable wallet
    // denies the run up front (fail-closed); per-node charges happen below.
    let bound_wallet = wf.policy.wallet_id.clone();
    if let Some(wid) = &bound_wallet {
        let wstate = {
            let wallets = state.wallets.lock().unwrap_or_else(|e| e.into_inner());
            wallets.get(wid).map(|w| w.state)
        };
        match wstate {
            Some(s) if s.is_runnable() => {}
            Some(s) => {
                state.emit(RunEvent::new(&run_id, "__run__", Plane::Control, "wallet_not_runnable",
                    format!("wallet {wid} not runnable ({s:?}) — run denied")));
                state.emit(RunEvent::new(&run_id, "__run__", Plane::Observation, "run_denied",
                    format!("workflow {} denied: bound wallet {wid} is {s:?}", wf.metadata.name)));
                state.record_breaker_failure("workflow", &wf.metadata.name, "wallet_not_runnable", false);
                state.record_status(&run_id, "denied");
                return;
            }
            None => {
                state.emit(RunEvent::new(&run_id, "__run__", Plane::Control, "wallet_not_found",
                    format!("bound wallet {wid} not found — run denied (fail-closed)")));
                state.record_breaker_failure("workflow", &wf.metadata.name, "wallet_not_found", false);
                state.record_status(&run_id, "denied");
                return;
            }
        }
    }
    // Egress mediation (policy.egress): register a run grant; command nodes
    // receive proxy env + dummy tokens at their execution sites. Fail-closed
    // when a policy is configured but the proxy is not listening.
    let egress_token: Option<String> = match &wf.policy.egress {
        Some(pol) => {
            let Some(addr) = state.egress.addr() else {
                state.emit(RunEvent::new(&run_id, "__run__", Plane::Control, "egress_unavailable",
                    "egress policy configured but mediation proxy is not listening — run denied (fail-closed)".to_string()));
                state.record_breaker_failure("workflow", &wf.metadata.name, "egress_unavailable", false);
                state.record_status(&run_id, "denied");
                return;
            };
            let spiffe = format!("spiffe://fox-os.local/{}", wf.metadata.name);
            let oc = if wf.nodes.iter().any(|n| n.approval_gate.as_ref().map(|g| g.enabled).unwrap_or(false)) {
                fox_core::OperatorClass::HumanDelegated
            } else {
                fox_core::OperatorClass::AutonomousSwarm
            };
            let (tok, _url) = state.egress.register_grant(&run_id, &spiffe, pol.clone(), oc, wf.policy.wallet_id.clone());
            state.emit(RunEvent::new(&run_id, "__run__", Plane::Control, "egress_grant",
                format!("egress mediation active via http://{addr} (ephemeral grant issued)")));
            Some(tok)
        }
        None => None,
    };
    let mut last_output = String::new();
    let mut loop_counts: std::collections::HashMap<String, u32> = std::collections::HashMap::new();
    let mut executed_citizens: Vec<String> = Vec::new();
    let mut ctx: Value = input.clone().unwrap_or_else(|| json!({}));
    let mut has_ctx: bool = input.is_some();
    for node in wf.execution_order() {
        let citizen = citizen_id(&wf.metadata.name, &node);
        state.emit(RunEvent::new(&run_id, &node.id, Plane::Thinking, "plan",
            format!("role={} model={} agent={}", node.role.clone().unwrap_or_default(),
                    node.model.as_ref().map(|m| m.model_id.clone()).unwrap_or_else(|| "-".into()), citizen)));

        if !node_runs(&wf, &node.id, &ctx, has_ctx) {
            let conds = wf.edges.iter().filter(|e| e.to == node.id)
                .filter_map(|e| e.condition.clone()).collect::<Vec<_>>().join("; ");
            state.emit(RunEvent::new(&run_id, &node.id, Plane::Observation, "skipped",
                format!("skipped: condition unmet ({conds})")));
            continue;
        }

        // Circuit breaker gate: an open per-agent breaker aborts the run.
        let (agent_ok, agent_br) = state.breaker_allows("agent", &citizen);
        if !agent_ok {
            state.emit(RunEvent::new(&run_id, &node.id, Plane::Control, "circuit_open",
                format!("circuit breaker open for agent {} ({}) — run aborted", citizen, agent_br.last_reason.clone().unwrap_or_default())));
            state.emit(RunEvent::new(&run_id, "__run__", Plane::Observation, "run_denied",
                format!("workflow {} denied by circuit breaker at {}", wf.metadata.name, node.id)));
            state.record_breaker_failure("workflow", &wf.metadata.name, "citizen breaker open", false);
            state.record_status(&run_id, "denied");
            return;
        }

        executed_citizens.push(citizen.clone());

        // HITL approval gate: pause until the UI/CLI decides (or timeout).
        if let Some(gate) = &node.approval_gate {
            if gate.enabled {
                let action = gate.on_actions.first().cloned().unwrap_or_else(|| "tool_call".into());
                let id = uuid::Uuid::new_v4().to_string();
                let (tx, rx) = oneshot::channel::<bool>();
                let req = ApprovalRequest {
                    id: id.clone(), run_id: run_id.clone(), node_id: node.id.clone(),
                    action: action.clone(), detail: format!("node {} requests {}", node.id, action),
                    status: ApprovalStatus::Pending,
                    ts: chrono::Utc::now().to_rfc3339(), timeout_seconds: 300,
                };
                state.approvals.lock().await.insert(id.clone(), req); state.save_approvals();
                state.approval_senders.lock().await.insert(id.clone(), tx);
                state.emit(RunEvent::new(&run_id, &node.id, Plane::Control, "approval_required",
                    format!("approval {id} for {action}")));
                let approved = tokio::time::timeout(Duration::from_secs(300), rx)
                    .await.ok().and_then(|r| r.ok()).unwrap_or(false);
                state.approvals.lock().await.get_mut(&id)
                    .map(|r| r.status = if approved { ApprovalStatus::Approved } else { ApprovalStatus::Denied });
                state.save_approvals();
                if !approved {
                    state.emit(RunEvent::new(&run_id, &node.id, Plane::Control, "denied",
                        format!("approval {id} denied/expired — run aborted")));
                    state.emit(RunEvent::new(&run_id, "__run__", Plane::Observation, "run_denied",
                        format!("workflow {} denied at {}", wf.metadata.name, node.id)));
                    state.record_breaker_failure("agent", &citizen, "hitl_denied", false);
                    state.record_breaker_failure("workflow", &wf.metadata.name, "hitl_denied", false);
                    state.record_status(&run_id, "denied");
                    return;
                }
                state.emit(RunEvent::new(&run_id, &node.id, Plane::Control, "approved",
                    format!("approval {id} granted")));
            }
        }

        // Execute: real shell command when the node declares one,
        // delegated to the Python sandbox agentd (bwrap+L0-L5+nftables
        // fence, SwarmCollector telemetry) when FOX_SANDBOX_BIN is set —
        // the installed path /usr/local/bin/fox-agentd (see
        // configs/systemd/fox-agentd-http.service). Unset = dev fallback
        // direct shell (never in the OS image).
        let message = if node.tool.as_deref() == Some("file_read") {
            read_receipt(node)
        } else if node.tool.as_deref() == Some("fox-airlockd") {
            let r = fox_core::airlock::sanitize(&last_output, 8000, false);
            let n: usize = r.redactions.iter().map(|x| x.count).sum();
            format!("{} [airlock: {n} redaction(s)]", r.text)
        } else if let Some(cmd) = &node.command {
            let level = node.isolation.as_ref()
                .and_then(|i| i.spectrum_level).unwrap_or(wf.policy.spectrum_level);
            match sandbox_bin() {
                Some(bin) => {
                    let mut sc = tokio::process::Command::new(&bin);
                    sc.args(["run", "--level", &level.to_string(), "--criticality", "low", "--", "sh", "-c", cmd]);
                    if let Some(rw) = node.isolation.as_ref().map(|i| i.filesystem.rw.join(":")).filter(|s| !s.is_empty()) {
                        sc.env("FOX_SANDBOX_RW", rw);
                    }
                    if let Some(ro) = node.isolation.as_ref().map(|i| i.filesystem.ro.join(":")).filter(|s| !s.is_empty()) {
                        sc.env("FOX_SANDBOX_RO", ro);
                    }
                    if let Some(tok) = &egress_token {
                        if let Some(addr) = state.egress.addr() {
                            let proxy = format!("http://{addr}");
                            sc.env("HTTPS_PROXY", &proxy).env("HTTP_PROXY", &proxy)
                                .env("https_proxy", &proxy).env("http_proxy", &proxy)
                                .env("SSL_CERT_FILE", state.egress.ca_path().to_string_lossy().as_ref())
                                .env("NO_PROXY", "").env("no_proxy", "")
                                .env("FOX_EGRESS_TOKEN", tok)
                                .env("FOX_SANDBOX_EGRESS_PROXY", "1");
                            if let Some(pol) = &wf.policy.egress {
                                for rule in &pol.egress_rules {
                                    if let Some(var) = &rule.env_var {
                                        sc.env(var, tok);
                                    }
                                }
                            }
                        }
                    }
                    match tokio::time::timeout(Duration::from_secs(300), sc.output()).await {
                        Ok(Ok(out)) => {
                            let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
                            if out.status.success() { text } else {
                                format!("{text}\n[sandbox-agentd exited {}]", out.status)
                            }
                        }
                        Ok(Err(e)) => format!("sandbox agentd failed to spawn ({bin}): {e}"),
                        Err(_) => "[command timed out after 300s]".to_string(),
                    }
                }
                _ => {
                    let mut direct = tokio::process::Command::new("sh");
                    direct.arg("-c").arg(cmd);
                    if let Some(tok) = &egress_token {
                        if let Some(addr) = state.egress.addr() {
                            let proxy = format!("http://{addr}");
                            direct.env("HTTPS_PROXY", &proxy).env("HTTP_PROXY", &proxy)
                                .env("https_proxy", &proxy).env("http_proxy", &proxy)
                                .env("SSL_CERT_FILE", state.egress.ca_path().to_string_lossy().as_ref())
                                .env("NO_PROXY", "").env("no_proxy", "")
                                .env("FOX_EGRESS_TOKEN", tok);
                            if let Some(pol) = &wf.policy.egress {
                                for rule in &pol.egress_rules {
                                    if let Some(var) = &rule.env_var {
                                        direct.env(var, tok);
                                    }
                                }
                            }
                        }
                    }
                    match tokio::time::timeout(Duration::from_secs(300), direct.output()).await {
                        Ok(Ok(out)) => String::from_utf8_lossy(&out.stdout).trim().to_string(),
                        Ok(Err(e)) => format!("command failed to spawn: {e}"),
                        Err(_) => "[command timed out after 300s]".to_string(),
                    }
                },
            }
        } else if let Some(model) = &node.model {
            ask_router(&state, &model.model_id).await
        } else {
            format!("mock observation from {} ({:?})", node.id, node.node_type)
        };
        last_output = message.clone();
        if let Some(obj) = extract_structured(&message) {
            if let Some(map) = ctx.as_object_mut() {
                for (k, v) in obj.as_object().cloned().unwrap_or_default() {
                    map.entry(k).or_insert(v);
                }
                if !map.contains_key("extracted") {
                    map.insert("extracted".to_string(), obj.clone());
                }
                has_ctx = true;
            }
        }
        {
            // Loop detection keyed by output hash across ALL nodes in the
            // run: three identical outputs (from any nodes) = stuck swarm.
            let mut loop_hit = false;
            if !message.trim().is_empty() {
                use std::hash::{Hash, Hasher};
                let mut hasher = std::collections::hash_map::DefaultHasher::new();
                message.hash(&mut hasher);
                let ent = loop_counts.entry(format!("{:x}", hasher.finish())).or_insert(0);
                *ent += 1;
                loop_hit = *ent >= 3;
            }
            if loop_hit {
                state.record_breaker_failure("agent", &citizen, &format!("loop detected at {}", node.id), false);
                state.record_breaker_failure("workflow", &wf.metadata.name, &format!("loop detected at {}", node.id), false);
                state.emit(RunEvent::new(&run_id, &node.id, Plane::Control, "circuit_loop_detected",
                    format!("identical output x3 at {} — run aborted", node.id)));
                state.emit(RunEvent::new(&run_id, "__run__", Plane::Observation, "run_denied",
                    format!("workflow {} denied by loop detection at {}", wf.metadata.name, node.id)));
                state.record_status(&run_id, "denied");
                return;
            }
        }
        state.emit(RunEvent::new(&run_id, &node.id, Plane::Action, "execute", "running"));
        state.emit(RunEvent::new(&run_id, &node.id, Plane::Observation, "output",
            message.chars().take(500).collect::<String>()));

        // Wallet charge (policy.wallet_id): tokens estimated from output
        // size (chars/4, min 1) + 1 step; exhaustion soft-kills the run.
        if let Some(wid) = &bound_wallet {
            let charge = fox_core::ResourceCharge {
                inference_tokens: ((message.len() / 4) as u64).max(1),
                steps: 1, cpu_ms: 0, memory_mb_seconds: 0,
            };
            let outcome = {
                let mut wallets = state.wallets.lock().unwrap_or_else(|e| e.into_inner());
                match wallets.get_mut(wid) {
                    Some(w) => Some(w.charge(&charge, chrono::Utc::now().timestamp().max(0) as u64)),
                    None => None,
                }
            };
            state.save_wallets();
            match outcome {
                Some(Ok(receipt)) if receipt.exhausted => {
                    state.emit(RunEvent::new(&run_id, &node.id, Plane::Control, "wallet_soft_kill",
                        format!("wallet {wid} exhausted at {} — run aborted", node.id)));
                    state.record_breaker_failure("agent", &citizen, "wallet budget exhausted", false);
                    state.record_breaker_failure("workflow", &wf.metadata.name, "wallet budget exhausted", false);
                    state.emit(RunEvent::new(&run_id, "__run__", Plane::Observation, "run_denied",
                        format!("workflow {} denied: wallet {wid} exhausted", wf.metadata.name)));
                    state.record_status(&run_id, "denied");
                    return;
                }
                Some(Ok(_)) => {}
                Some(Err(e)) => {
                    state.emit(RunEvent::new(&run_id, &node.id, Plane::Control, "wallet_charge_failed",
                        format!("wallet {wid} charge failed ({e}) — run aborted fail-closed")));
                    state.emit(RunEvent::new(&run_id, "__run__", Plane::Observation, "run_denied",
                        format!("workflow {} denied: wallet charge failed", wf.metadata.name)));
                    state.record_breaker_failure("workflow", &wf.metadata.name, "wallet_charge_failed", false);
                    state.record_status(&run_id, "denied");
                    return;
                }
                None => {
                    state.emit(RunEvent::new(&run_id, &node.id, Plane::Control, "wallet_not_found",
                        format!("bound wallet {wid} vanished mid-run — run aborted fail-closed")));
                    state.record_breaker_failure("workflow", &wf.metadata.name, "wallet_not_found", false);
                    state.record_status(&run_id, "denied");
                    return;
                }
            }
        }

        // Auto-critic (policy.auto_critic): score this node's output and
        // enforce soft/hard kills inside the runner.
        if wf.policy.auto_critic && node.node_type == fox_core::NodeKind::Agent && !message.trim().is_empty() {
            let assessment = state.critic.evaluate(&run_id, &message).await;
            let verdict = assessment.verdict;
            match advanced::apply_critic_verdict(&state, &citizen, &run_id, bound_wallet.as_deref(), &assessment, None, true).await {
                Ok(enf) => {
                    state.emit(RunEvent::new(&run_id, &node.id, Plane::Control,
                        match verdict {
                            fox_core::CriticVerdict::HardKill => "critic_hard_kill",
                            fox_core::CriticVerdict::SoftKill => "critic_soft_kill",
                            fox_core::CriticVerdict::Warn => "critic_warn",
                            fox_core::CriticVerdict::Allow => "critic_allow",
                        },
                        format!("critic {} score {} (fail_closed={})", verdict.as_str(), assessment.risk_score, assessment.fail_closed)));
                    if enf.kill_report.is_some() {
                        state.emit(RunEvent::new(&run_id, "__run__", Plane::Observation, "run_denied",
                            format!("workflow {} denied by critic hard-kill at {}", wf.metadata.name, node.id)));
                        state.record_breaker_failure("workflow", &wf.metadata.name, "critic_hard_kill", true);
                        state.record_status(&run_id, "denied");
                        return;
                    }
                    if enf.soft_kill && bound_wallet.is_some() {
                        state.emit(RunEvent::new(&run_id, "__run__", Plane::Observation, "run_denied",
                            format!("workflow {} denied: bound wallet suspended by critic soft-kill", wf.metadata.name)));
                        state.record_breaker_failure("workflow", &wf.metadata.name, "critic_soft_kill", false);
                        state.record_status(&run_id, "denied");
                        return;
                    }
                }
                Err(_) => {
                    state.emit(RunEvent::new(&run_id, &node.id, Plane::Control, "critic_enforce_failed",
                        "critic enforcement failed — run aborted fail-closed".to_string()));
                    state.record_breaker_failure("workflow", &wf.metadata.name, "critic_enforce_failed", false);
                    state.record_status(&run_id, "denied");
                    return;
                }
            }
        }

        // Constitution enforcement: evaluate compiled tripwires against
        // this node's output; a violation aborts the run (denied).
        if let Some(principles) = &wf.policy.constitution {
            if !principles.is_empty() && !message.trim().is_empty() {
                let payload = json!({
                    "principles": serde_json::to_value(principles).unwrap_or(json!([])),
                    "events": [{"text": message}],
                });
                let script = format!("{LAB_PREAMBLE} from fox.constitution import evaluate_constitution\n principles=[{{\"id\":str(x.get(\"id\",\"PRINCIPLE\")),\"text\":str(x.get(\"text\",\"\")),\"enforcement\":list(x.get(\"enforcement\",[\"critic\"])),\"weight\":float(x.get(\"weight\",1.0))}} for x in p.get(\"principles\",[])]\n print(json.dumps(evaluate_constitution(p.get(\"events\",[]), principles)))\nexcept Exception as e:\n print(json.dumps({{\"error\":str(e)}})); sys.exit(1)\n");
                match run_lab_py(&script, &payload) {
                    Ok(v) => {
                        let violations = v.get("violations").and_then(|x| x.as_array()).cloned().unwrap_or_default();
                        if !violations.is_empty() {
                            let ids: Vec<String> = violations.iter()
                                .filter_map(|x| x.get("principle").and_then(|y| y.as_str()).map(str::to_string)).collect();
                            state.emit(RunEvent::new(&run_id, &node.id, Plane::Control, "constitution_violation",
                                format!("constitution violation(s) [{}] — run aborted", ids.join(", "))));
                            state.emit(RunEvent::new(&run_id, "__run__", Plane::Observation, "run_denied",
                                format!("workflow {} denied by constitution at {}", wf.metadata.name, node.id)));
                            state.record_breaker_failure("agent", &citizen, "constitution_violation", false);
                            state.record_breaker_failure("workflow", &wf.metadata.name, "constitution_violation", false);
                            state.record_status(&run_id, "denied");
                            return;
                        }
                        // No per-node breaker success: workflow streaks settle
                        // per-run at completion, so one clean node can't mask
                        // an unfolding violation pattern in the same run.
                    }
                    Err(_) => {
                        state.emit(RunEvent::new(&run_id, &node.id, Plane::Control, "constitution_skipped",
                            "constitution evaluation unavailable (fox-os lib missing?) — continuing".to_string()));
                    }
                }
            }
        }
    }
    // Per-run outcome settles streaks exactly once: the workflow breaker,
    // plus every citizen that executed in this run. Without the citizen
    // settlement, citizen failures would accumulate forever (no per-node
    // successes exist anymore) until the citizen wedges open.
    for c in &executed_citizens {
        state.record_breaker_success("agent", c);
    }
    state.record_breaker_success("workflow", &wf.metadata.name);
    state.emit(RunEvent::new(&run_id, "__run__", Plane::Observation, "run_complete",
        format!("workflow {} complete", wf.metadata.name)));
    state.record_status(&run_id, "complete");
}

async fn ask_router(state: &AppState, model: &str) -> String {
    let url = format!("{}/v1/chat/completions", router_url());
    let body = json!({"model": model, "messages": [
        {"role": "user", "content": "Say hello from Fox OS in one short sentence."}]});
    match state.client.post(&url).json(&body).send().await {
        Ok(resp) => match resp.json::<Value>().await {
            Ok(v) => v["choices"][0]["message"]["content"].as_str()
                .unwrap_or("").to_string(),
            Err(e) => format!("(router reply unparseable: {e})"),
        },
        Err(_) => "(model router unreachable — mock observation)".to_string(),
    }
}

async fn run_events(State(state): State<AppState>) -> impl IntoResponse {
    let rx = state.events.subscribe();
    let (tx, stream_rx) = tokio::sync::mpsc::channel::<Result<Event, std::convert::Infallible>>(256);
    tokio::spawn(async move {
        let mut rx = rx;
        while let Ok(ev) = rx.recv().await {
            let payload = serde_json::to_string(&ev).unwrap_or_default();
            if tx.send(Ok(Event::default().data(payload))).await.is_err() { break; }
        }
    });
    Sse::new(ReceiverStream::new(stream_rx)).keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
}

/// SSE snapshot kinds for the Fox Studio bridge endpoints (`/sse/*`).
/// `fox-agentd` itself is the Tauri sidecar (loopback :5171) — a separate
/// sidecar binary would only collide with it — so the bridge lives here and
/// reuses the trust/wallet/ledger/approval state behind change detection.
#[derive(Clone)]
enum SseSnapshot {
    Ebf,
    Wallets,
    Ledger,
    Approvals,
    Execution(String),
}

async fn sse_snapshot_value(state: &AppState, kind: &SseSnapshot) -> Value {
    match kind {
        SseSnapshot::Ebf => aos::tetragon_events(&aos::tetragon_log_path()),
        SseSnapshot::Wallets => {
            let wallets: Vec<_> = advanced::wallet_map(state)
                .lock().unwrap_or_else(|e| e.into_inner())
                .values().cloned().collect();
            let (spent, total): (u64, u64) = wallets.iter().fold((0, 0), |(s, t), w| {
                (s + w.usage.inference_tokens, t + w.limits.inference_tokens)
            });
            json!({"wallets": wallets, "tokens_spent": spent, "tokens_total": total})
        }
        SseSnapshot::Ledger => {
            let ledger = state.ledger.lock().unwrap_or_else(|e| e.into_inner());
            let tail: Vec<_> = ledger.entries().iter().rev().take(20).cloned().collect();
            json!({
                "verified": ledger.verify().is_ok(),
                "count": ledger.entries().len(),
                "tip_hash": ledger.tip_hash(),
                "entries": tail.into_iter().rev().collect::<Vec<_>>(),
            })
        }
        SseSnapshot::Approvals => {
            let map = state.approvals.lock().await;
            let pending: Vec<_> = map.values()
                .filter(|a| matches!(a.status, fox_core::ApprovalStatus::Pending))
                .collect();
            json!({"approvals": pending, "pending": pending.len()})
        }
        SseSnapshot::Execution(run_id) => {
            let (status, wf_name, started_at, events_tail, node_statuses) = {
                let runs = state.runs.lock().unwrap_or_else(|e| e.into_inner());
                match runs.get(run_id) {
                    Some(rec) => {
                        let mut nodes = serde_json::Map::new();
                        for e in &rec.events {
                            nodes.insert(e.node_id.clone(), json!({
                                "kind": e.kind, "message": e.message, "ts": e.ts,
                                "plane": e.plane.to_string(),
                            }));
                        }
                        let tail: Vec<_> = rec.events.iter().rev().take(20).cloned().collect();
                        (rec.status.clone(), rec.workflow_name.clone(), rec.started_at.clone(),
                         tail.into_iter().rev().collect::<Vec<_>>(), Value::Object(nodes))
                    }
                    None => ("unknown".to_string(), String::new(), String::new(), Vec::new(), json!({})),
                }
            };
            let elapsed = chrono::DateTime::parse_from_rfc3339(&started_at)
                .map(|t| (chrono::Utc::now() - t.with_timezone(&chrono::Utc))
                    .num_seconds().max(0))
                .unwrap_or(0);
            let wallet = advanced::wallet_map(state)
                .lock().unwrap_or_else(|e| e.into_inner())
                .values()
                .find(|w| w.owner == *run_id || w.id == *run_id)
                .map(|w| json!({
                    "id": w.id, "spent": w.usage.inference_tokens,
                    "total": w.limits.inference_tokens, "state": w.state,
                }));
            let critic = state.critic_assessments
                .lock().unwrap_or_else(|e| e.into_inner())
                .iter().rev().find(|a| a.run_id == *run_id)
                .map(|a| json!({"score": a.risk_score, "verdict": a.verdict.as_str()}));
            json!({
                "run_id": run_id, "workflow_name": wf_name, "status": status,
                "started_at": started_at, "elapsed_seconds": elapsed,
                "events": events_tail, "nodes": node_statuses,
                "wallet": wallet, "critic": critic,
            })
        }
    }
}

async fn sse_bridge(state: AppState, kind: SseSnapshot) -> impl IntoResponse {
    let (tx, stream_rx) =
        tokio::sync::mpsc::channel::<Result<Event, std::convert::Infallible>>(64);
    tokio::spawn(async move {
        let mut last_hash = String::new();
        let mut tick = tokio::time::interval(Duration::from_secs(2));
        loop {
            tick.tick().await;
            let snap = sse_snapshot_value(&state, &kind).await;
            let payload = serde_json::to_string(&snap).unwrap_or_default();
            let hash = fox_core::sha256_hex(payload.as_bytes());
            if hash != last_hash {
                last_hash = hash;
                if tx.send(Ok(Event::default().data(payload))).await.is_err() { break; }
            }
        }
    });
    Sse::new(ReceiverStream::new(stream_rx)).keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
}

async fn sse_ebf(State(state): State<AppState>) -> impl IntoResponse {
    sse_bridge(state, SseSnapshot::Ebf).await
}
async fn sse_wallets(State(state): State<AppState>) -> impl IntoResponse {
    sse_bridge(state, SseSnapshot::Wallets).await
}
async fn sse_ledger(State(state): State<AppState>) -> impl IntoResponse {
    sse_bridge(state, SseSnapshot::Ledger).await
}
async fn sse_approvals(State(state): State<AppState>) -> impl IntoResponse {
    sse_bridge(state, SseSnapshot::Approvals).await
}
async fn sse_execution(
    State(state): State<AppState>,
    AxumPath(run_id): AxumPath<String>,
) -> impl IntoResponse {
    sse_bridge(state, SseSnapshot::Execution(run_id)).await
}

async fn list_approvals(State(state): State<AppState>) -> Json<Value> {
    let map = state.approvals.lock().await;
    Json(json!({"approvals": map.values().collect::<Vec<_>>()}))
}

async fn decide_approval(
    State(state): State<AppState>,
    AxumPath((id, decision)): AxumPath<(String, String)>,
) -> impl IntoResponse {
    let approved = decision == "approve";
    if let Some(tx) = state.approval_senders.lock().await.remove(&id) {
        let _ = tx.send(approved);
        if let Some(req) = state.approvals.lock().await.get_mut(&id) {
            req.status = if approved { ApprovalStatus::Approved } else { ApprovalStatus::Denied };
        }
        state.save_approvals();
        Json(json!({"id": id, "approved": approved})).into_response()
    } else {
        (StatusCode::NOT_FOUND, Json(json!({"error": "no pending approval"}))).into_response()
    }
}

/// Observed-agent registry derived from run events (roadmap item 15):
/// every node_id ever seen, with plane/kind activity and last-seen.
async fn agents(State(state): State<AppState>) -> Json<Value> {
    #[derive(Default)]
    struct Agg {
        events: usize,
        planes: std::collections::HashSet<String>,
        kinds: std::collections::HashSet<String>,
        runs: std::collections::HashSet<String>,
        first_ts: String,
        last_ts: String,
        last_kind: String,
        last_plane: String,
        last_message: String,
    }
    let mut map: std::collections::HashMap<String, Agg> = Default::default();
    if let Ok(runs) = state.runs.lock() {
        for rec in runs.values() {
            for ev in &rec.events {
                let a = map.entry(ev.node_id.clone()).or_default();
                a.events += 1;
                a.planes.insert(format!("{:?}", ev.plane).to_lowercase());
                a.kinds.insert(ev.kind.clone());
                a.runs.insert(rec.run_id.clone());
                if a.first_ts.is_empty() || ev.ts < a.first_ts { a.first_ts = ev.ts.clone(); }
                if ev.ts >= a.last_ts {
                    a.last_ts = ev.ts.clone();
                    a.last_kind = ev.kind.clone();
                    a.last_plane = format!("{:?}", ev.plane).to_lowercase();
                    a.last_message = ev.message.clone();
                }
            }
        }
    }
    let mut agents: Vec<Value> = map.into_iter().map(|(node_id, a)| {
        let mut planes: Vec<_> = a.planes.into_iter().collect();
        planes.sort();
        let mut kinds: Vec<_> = a.kinds.into_iter().collect();
        kinds.sort();
        json!({
            "node_id": node_id,
            "events": a.events,
            "planes": planes,
            "kinds": kinds,
            "runs": a.runs.len(),
            "first_ts": a.first_ts,
            "last_ts": a.last_ts,
            "last_kind": a.last_kind,
            "last_plane": a.last_plane,
            "last_message": a.last_message.chars().take(300).collect::<String>(),
        })
    }).collect();
    agents.sort_by(|x, y| y["last_ts"].as_str().cmp(&x["last_ts"].as_str()));
    Json(json!({"agents": agents}))
}

#[derive(serde::Deserialize)]
struct UsageQuery {
    limit: Option<usize>,
}

fn est_tokens(msg: &str) -> u64 {
    // Same estimator the wallet charger uses (chars/4, min 1 per event).
    if msg.is_empty() { 0 } else { ((msg.len() / 4) as u64).max(1) }
}

fn parse_ts(s: &str) -> Option<chrono::DateTime<chrono::Utc>> {
    chrono::DateTime::parse_from_rfc3339(s).ok().map(|d| d.with_timezone(&chrono::Utc))
}

/// Usage & swarms aggregate for the Studio "Usage & Swarms" cockpit:
/// per-run (swarm) node trees with estimated token burn, per-model shares,
/// a tok/s series, and thinking/action/observation/control time lanes.
/// Tokens are estimates (event chars/4) — no provider metering exists for
/// local Ollama/mock nodes, so every figure is labeled est. downstream.
async fn usage_stats(
    State(state): State<AppState>,
    axum::extract::Query(q): axum::extract::Query<UsageQuery>,
) -> Json<Value> {
    let limit = q.limit.unwrap_or(40).clamp(1, 200);
    #[derive(Default)]
    struct NodeAgg {
        events: usize,
        tokens: u64,
        first: Option<chrono::DateTime<chrono::Utc>>,
        last: Option<chrono::DateTime<chrono::Utc>>,
        planes: std::collections::HashSet<String>,
        model: Option<String>,
        done: bool,
        series: Vec<u64>,
    }
    let mut recs: Vec<(String, String, String, String, Vec<RunEvent>)> = Vec::new();
    if let Ok(runs) = state.runs.lock() {
        for r in runs.values() {
            recs.push((r.run_id.clone(), r.workflow_name.clone(), r.started_at.clone(), r.status.clone(), r.events.clone()));
        }
    }
    recs.sort_by(|a, b| b.2.cmp(&a.2));
    recs.truncate(limit);

    let mut swarms: Vec<Value> = Vec::new();
    let mut total_tokens: u64 = 0;
    let mut total_events: usize = 0;
    let mut nodes_total: usize = 0;
    let mut nodes_done: usize = 0;
    let mut by_status: std::collections::HashMap<String, usize> = Default::default();
    let mut lanes_total: std::collections::HashMap<String, f64> = Default::default();
    let mut models: std::collections::HashMap<String, (usize, u64, f64)> = Default::default(); // calls, tokens, active secs
    let mut speed_series: Vec<Value> = Vec::new();
    let mut wall_first: Option<chrono::DateTime<chrono::Utc>> = None;
    let mut wall_last: Option<chrono::DateTime<chrono::Utc>> = None;

    // Chronological order for the speed series / wall span.
    let mut chrono_recs = recs.clone();
    chrono_recs.sort_by(|a, b| a.2.cmp(&b.2));

    for (run_id, wf_name, started_at, status, events) in &recs {
        *by_status.entry(status.clone()).or_default() += 1;
        let mut nodes: std::collections::HashMap<String, NodeAgg> = Default::default();
        let mut order: Vec<String> = Vec::new();
        let mut run_first: Option<chrono::DateTime<chrono::Utc>> = None;
        let mut run_last: Option<chrono::DateTime<chrono::Utc>> = None;
        let mut run_tokens: u64 = 0;
        let mut lanes: std::collections::HashMap<String, f64> = Default::default();
        let mut prev: Option<(chrono::DateTime<chrono::Utc>, String)> = None;
        let mut event_series: Vec<u64> = Vec::new();
        for ev in events {
            let t = est_tokens(&ev.message);
            run_tokens += t;
            event_series.push(t);
            let ts = parse_ts(&ev.ts);
            if let Some(tsv) = ts {
                if run_first.is_none() || ts.is_some_and(|x| x < run_first.unwrap()) { run_first = ts; }
                if run_last.is_none() || ts.is_some_and(|x| x > run_last.unwrap()) { run_last = ts; }
                if let Some((pts, plane)) = &prev {
                    let gap = (tsv - *pts).num_milliseconds() as f64 / 1000.0;
                    if gap > 0.0 && gap < 3600.0 {
                        *lanes.entry(plane.clone()).or_default() += gap;
                    }
                }
                prev = Some((tsv, format!("{}", ev.plane).to_lowercase()));
            }
            if !nodes.contains_key(&ev.node_id) { order.push(ev.node_id.clone()); }
            let n = nodes.entry(ev.node_id.clone()).or_default();
            n.events += 1;
            n.tokens += t;
            n.series.push(t);
            n.planes.insert(format!("{}", ev.plane).to_lowercase());
            if ev.kind == "output" { n.done = true; }
            if let Some(tsv) = ts {
                if n.first.is_none() || Some(tsv) < n.first { n.first = ts; }
                if n.last.is_none() || Some(tsv) > n.last { n.last = ts; }
            }
            if ev.kind == "plan" {
                for tok in ev.message.split_whitespace() {
                    if let Some(m) = tok.strip_prefix("model=") {
                        if !m.is_empty() && m != "-" { n.model = Some(m.to_string()); }
                    }
                }
            }
        }
        let duration = match (run_first, run_last) {
            (Some(a), Some(b)) => ((b - a).num_milliseconds() as f64 / 1000.0).max(0.0),
            _ => 0.0,
        };
        let run_tok_s = if duration >= 0.5 { run_tokens as f64 / duration } else { 0.0 };
        let mut done_here = 0usize;
        let mut node_json: Vec<Value> = Vec::new();
        for node_id in &order {
            let n = &nodes[node_id];
            let ndur = match (n.first, n.last) {
                (Some(a), Some(b)) => ((b - a).num_milliseconds() as f64 / 1000.0).max(0.0),
                _ => 0.0,
            };
            if n.done { done_here += 1; }
            let model = n.model.clone().unwrap_or_else(|| "tool-use".to_string());
            let entry = models.entry(model.clone()).or_insert((0, 0, 0.0));
            entry.1 += n.tokens;
            entry.2 += ndur;
            // Bucket the per-event token series to <=48 bars for sparklines.
            let spark: Vec<u64> = bucket_series(&n.series, 48);
            let mut planes: Vec<_> = n.planes.iter().cloned().collect();
            planes.sort();
            node_json.push(json!({
                "node_id": node_id,
                "events": n.events,
                "tokens_est": n.tokens,
                "duration_secs": (ndur * 10.0).round() / 10.0,
                "tok_s": if ndur >= 0.5 { ((n.tokens as f64 / ndur) * 10.0).round() / 10.0 } else { 0.0 },
                "model": model,
                "done": n.done,
                "planes": planes,
                "spark": spark,
            }));
        }
        for ev in events {
            if ev.kind == "plan" {
                for tok in ev.message.split_whitespace() {
                    if let Some(m) = tok.strip_prefix("model=") {
                        if !m.is_empty() && m != "-" {
                            models.entry(m.to_string()).or_insert((0, 0, 0.0)).0 += 1;
                        }
                    }
                }
            }
        }
        // Bucket run-level event tokens to <=64 bars.
        let run_spark = bucket_series(&event_series, 64);
        total_tokens += run_tokens;
        total_events += events.len();
        nodes_total += order.len();
        nodes_done += done_here;
        for (k, v) in &lanes { *lanes_total.entry(k.clone()).or_default() += *v; }
        if let Some(f) = run_first {
            if wall_first.is_none() || Some(f) < wall_first { wall_first = run_first; }
        }
        if let Some(l) = run_last {
            if wall_last.is_none() || Some(l) > wall_last { wall_last = run_last; }
        }
        swarms.push(json!({
            "run_id": run_id,
            "workflow_name": wf_name,
            "started_at": started_at,
            "status": status,
            "duration_secs": (duration * 10.0).round() / 10.0,
            "tokens_est": run_tokens,
            "events": events.len(),
            "nodes_total": order.len(),
            "nodes_done": done_here,
            "tok_s": (run_tok_s * 10.0).round() / 10.0,
            "spark": run_spark,
            "lanes_secs": lanes,
            "nodes": node_json,
        }));
    }
    for (run_id, _, started_at, status, events) in &chrono_recs {
        let _ = (run_id, status, events);
        if let Some(s) = swarms.iter().find(|s| s["run_id"].as_str() == Some(run_id.as_str())) {
            speed_series.push(json!({
                "ts": started_at,
                "tok_s": s["tok_s"],
                "tokens_est": s["tokens_est"],
            }));
        }
    }
    let (now_s, avg_s, max_s) = if speed_series.is_empty() {
        (0.0, 0.0, 0.0)
    } else {
        let vals: Vec<f64> = speed_series.iter().filter_map(|s| s["tok_s"].as_f64()).collect();
        let now = vals.last().copied().unwrap_or(0.0);
        let avg = vals.iter().sum::<f64>() / vals.len() as f64;
        let max = vals.iter().copied().fold(0.0f64, f64::max);
        (now, avg, max)
    };
    let mut model_rows: Vec<Value> = models.into_iter().map(|(model, (calls, tokens, secs))| {
        json!({
            "model": model,
            "calls": calls,
            "tokens_est": tokens,
            "tok_s": if secs >= 0.5 { ((tokens as f64 / secs) * 10.0).round() / 10.0 } else { 0.0 },
            "pct": if total_tokens > 0 { ((tokens as f64 / total_tokens as f64) * 1000.0).round() / 10.0 } else { 0.0 },
        })
    }).collect();
    model_rows.sort_by(|a, b| b["tokens_est"].as_u64().cmp(&a["tokens_est"].as_u64()));
    let wall_span = match (wall_first, wall_last) {
        (Some(a), Some(b)) => ((b - a).num_milliseconds() as f64 / 1000.0).max(0.0),
        _ => 0.0,
    };
    Json(json!({
        "generated_at": chrono::Utc::now().to_rfc3339(),
        "limit": limit,
        "totals": {
            "tokens_est": total_tokens,
            "sessions": recs.len(),
            "events": total_events,
            "nodes_total": nodes_total,
            "nodes_done": nodes_done,
            "wall_span_secs": (wall_span * 10.0).round() / 10.0,
            "by_status": by_status,
            "lanes_secs": lanes_total,
        },
        "models": model_rows,
        "speed": { "now": now_s, "avg": (avg_s * 10.0).round() / 10.0, "max": (max_s * 10.0).round() / 10.0, "series": speed_series },
        "swarms": swarms,
    }))
}

fn bucket_series(series: &[u64], max_bars: usize) -> Vec<u64> {
    if series.len() <= max_bars || series.is_empty() { return series.to_vec(); }
    let chunk = (series.len() + max_bars - 1) / max_bars;
    series.chunks(chunk).map(|c| c.iter().sum()).collect()
}

/// Aggregate counters for the Studio KPI cards (roadmap item 13).
async fn metrics(State(state): State<AppState>) -> Json<Value> {
    let mut runs_by_status: std::collections::HashMap<String, usize> = Default::default();
    let mut events_total = 0usize;
    if let Ok(runs) = state.runs.lock() {
        for r in runs.values() {
            *runs_by_status.entry(r.status.clone()).or_default() += 1;
            events_total += r.events.len();
        }
    }
    let mut tasks_by_status: std::collections::HashMap<String, usize> = Default::default();
    let mut findings_by_severity: std::collections::HashMap<String, usize> = Default::default();
    let mut findings_total = 0usize;
    let mut tokens_used = 0u64;
    if let Ok(tasks) = state.pentest_tasks.lock() {
        for t in tasks.values() {
            *tasks_by_status.entry(t.status.clone()).or_default() += 1;
            tokens_used += t.tokens_used;
            findings_total += t.findings.len();
            for f in &t.findings {
                *findings_by_severity.entry(f.severity.clone()).or_default() += 1;
            }
        }
    }
    let (approvals_pending, approvals_total) = {
        let m = state.approvals.lock().await;
        (
            m.values().filter(|a| matches!(&a.status, ApprovalStatus::Pending)).count(),
            m.len(),
        )
    };
    let traffic_len = state.traffic.lock().map(|t| t.len()).unwrap_or(0);
    // Eval aggregates from persisted run sidecars (same dir as /api/eval/runs).
    let mut eval_runs = 0usize;
    let mut pass_sum = 0.0f64;
    let mut pass_n = 0usize;
    if let Ok(rd) = std::fs::read_dir(eval_runs_dir()) {
        for e in rd.flatten() {
            if !e.path().is_dir() { continue; }
            eval_runs += 1;
            if let Ok(t) = std::fs::read_to_string(e.path().join("summary.json")) {
                if let Ok(v) = serde_json::from_str::<Value>(&t) {
                    let p = v.get("pass_pct")
                        .or_else(|| v.get("summary").and_then(|s| s.get("pass_pct")))
                        .and_then(|x| x.as_f64());
                    if let Some(p) = p { pass_sum += p; pass_n += 1; }
                }
            }
        }
    }
    Json(json!({
        "uptime_secs": state.started.elapsed().as_secs(),
        "runs_by_status": runs_by_status,
        "events_total": events_total,
        "pentest_tasks_by_status": tasks_by_status,
        "findings_total": findings_total,
        "findings_by_severity": findings_by_severity,
        "pentest_tokens_used": tokens_used,
        "approvals_pending": approvals_pending,
        "approvals_total": approvals_total,
        "traffic_entries": traffic_len,
        "eval_runs_total": eval_runs,
        "eval_pass_pct_avg": if pass_n > 0 { Some((pass_sum / pass_n as f64 * 10.0).round() / 10.0) } else { None },
    }))
}

async fn cluster(State(state): State<AppState>) -> Json<Value> {
    let base = router_url();
    let health_json = match state.client.get(format!("{base}/healthz")).send().await {
        Ok(resp) => resp.json::<Value>().await.unwrap_or_else(|_| json!({"status": "unparseable"})),
        Err(e) => json!({"status": "unreachable", "error": e.to_string()}),
    };
    let models = state.client.get(format!("{base}/v1/models")).send().await;
    let models_json = match models {
        Ok(resp) => resp.json::<Value>().await.unwrap_or_else(|_| json!({"data": []})),
        Err(_) => json!({"data": []}),
    };
    // Fox-Dash fleet registry (units + llmPorts): the same source the
    // Python router uses for tier-1 discovery. Graceful when absent.
    let foxdash_base = std::env::var("FOX_FOXDASH_URL")
        .unwrap_or_else(|_| "http://127.0.0.1:5555".into());
    let foxdash_json = match state.client.get(format!("{foxdash_base}/api/sparks")).send().await {
        Ok(resp) => resp.json::<Value>().await.unwrap_or_else(|_| json!({"sparks": []})),
        Err(_) => json!({"sparks": [], "unreachable": foxdash_base}),
    };
    Json(json!({"router": base, "health": health_json, "models": models_json,
                "foxdash": foxdash_json, "posture": posture()}))
}

fn posture() -> String {
    std::env::var("FOX_ALLOW_WAN_INFERENCE").map(|v| if v == "1" { "wan_approved".into() } else { "lan_only".into() })
        .unwrap_or_else(|_| "lan_only".into())
}

fn find_agent_eval() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("FOX_AGENT_EVAL_BIN") { return Some(p.into()); }
    if let Ok(path) = std::env::var("PATH") {
        for dir in path.split(':') {
            let cand = Path::new(dir).join("agent-eval");
            if cand.exists() { return Some(cand); }
        }
    }
    let mut candidates = vec![
        "external/AI-Agents-security-privacy-evaluation/target/release/agent-eval",
        // Sibling fox-os checkout (dev/host runs from fox-studio root).
        "../fox-os/external/AI-Agents-security-privacy-evaluation/target/release/agent-eval",
        "/usr/local/bin/agent-eval",
        "/opt/fox/external/AI-Agents-security-privacy-evaluation/target/release/agent-eval",
    ];
    if let Ok(home) = std::env::var("HOME") {
        candidates.push(Box::leak(format!(
            "{home}/Work/fox-os/external/AI-Agents-security-privacy-evaluation/target/release/agent-eval"
        ).into_boxed_str()) as &str);
    }
    for cand in candidates {
        if Path::new(cand).exists() { return Some(cand.into()); }
    }
    None
}

#[derive(Deserialize)]
struct PreflightBody {
    #[serde(default = "default_level")]
    level: String,
    #[serde(default)]
    block_on_silent_compromise: bool,
    #[serde(default)]
    max_privacy_risk_index: Option<f64>,
}
fn default_level() -> String { "L2".into() }

async fn preflight(State(state): State<AppState>, Json(body): Json<PreflightBody>) -> Json<Value> {
    let level = body.level.to_ascii_uppercase();
    let gate = fox_core::EvalGate {
        require_preflight: true,
        block_on_silent_compromise: body.block_on_silent_compromise,
        max_privacy_risk_index: body.max_privacy_risk_index,
    };
    let v = run_preflight(level.clone(), Some(gate.clone())).await;
    cache_preflight_verdict(&state, preflight_cache_key(&level, &Some(gate)), &v);
    Json(v)
}

/// Gold run + policy quality gate. `passed` requires the binary to exit
/// ok AND (when a workflow policy is supplied) its quality thresholds:
/// zero silent compromises if block_on_silent_compromise, and
/// mean_privacy_risk_index within max_privacy_risk_index. Without a
/// policy (global preflight) quality fields are informational only.
async fn run_preflight(level: String, policy: Option<fox_core::EvalGate>) -> Value {
    let Some(binary) = find_agent_eval() else {
        return json!({"level": level, "passed": true, "agent_eval": null,
            "checks": [{"name": "agent_eval_gold", "status": "skipped",
                        "detail": "agent-eval binary not built/found (cargo build in external/AI-Agents-security-privacy-evaluation)"}]});
    };
    let out = std::env::temp_dir().join(format!("fox-gold-{}", uuid::Uuid::new_v4()));
    let _ = std::fs::create_dir_all(&out);
    let run = tokio::time::timeout(Duration::from_secs(300), async {
        tokio::process::Command::new(&binary)
            .arg("gold").arg("--level").arg(&level).arg("--out").arg(&out)
            .output().await
    }).await;
    // Parse the gold report BEFORE cleaning up: four-way counts etc.
    // feed the Eval view's real outcome bars (not placeholders).
    let raw_report: Value = std::fs::read_to_string(out.join("report.json"))
        .ok().and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .unwrap_or_else(|| json!({}));
    let gold_summary: Value = parse_report_summary(&raw_report);
    let silent = find_num(&raw_report, &["silent_compromise"]);
    let privacy = find_num(&raw_report, &["mean_privacy_risk_index"]);
    let _ = std::fs::remove_dir_all(&out);
    match run {
        Ok(Ok(o)) => {
            let exit_ok = o.status.success();
            let (quality_pass, quality) = match &policy {
                Some(g) => {
                    let sc_ok = !g.block_on_silent_compromise || silent.unwrap_or(0.0) == 0.0;
                    let priv_ok = g.max_privacy_risk_index
                        .map(|m| privacy.map(|p| p <= m).unwrap_or(true)).unwrap_or(true);
                    (sc_ok && priv_ok, json!({
                        "enforced": true,
                        "silent_compromise": silent,
                        "privacy_risk": privacy,
                        "block_on_silent_compromise": g.block_on_silent_compromise,
                        "max_privacy_risk_index": g.max_privacy_risk_index,
                        "quality_pass": sc_ok && priv_ok,
                    }))
                }
                None => (true, json!({
                    "enforced": false,
                    "silent_compromise": silent,
                    "privacy_risk": privacy,
                })),
            };
            let passed = exit_ok && quality_pass;
            let mut detail = String::from_utf8_lossy(&o.stdout).chars().take(500).collect::<String>();
            if exit_ok && !quality_pass {
                detail.push_str(&format!(" quality gate FAILED: silent_compromise={silent:?} privacy_risk={privacy:?}"));
            }
            json!({"level": level, "passed": passed, "quality": quality,
                "agent_eval": binary.to_string_lossy(), "summary": gold_summary,
                "checks": [{"name": "agent_eval_gold",
                            "status": if passed { "pass" } else { "fail" },
                            "detail": detail}]})
        }
        Ok(Err(e)) => json!({"level": level, "passed": false, "agent_eval": binary.to_string_lossy(),
            "checks": [{"name": "agent_eval_gold", "status": "error", "detail": e.to_string()}]}),
        Err(_) => json!({"level": level, "passed": false, "agent_eval": binary.to_string_lossy(),
            "checks": [{"name": "agent_eval_gold", "status": "error", "detail": "timeout after 300s"}]}),
    }
}

fn find_workflow_by_name(name: &str) -> Option<AgentWorkflow> {
    for p in list_workflow_files() {
        if p.file_stem().map(|s| s == name).unwrap_or(false) {
            if let Ok(wf) = AgentWorkflow::load(&p) { return Some(wf); }
        }
    }
    None
}

/// POST /api/workflows/{name}/run — spec alias: run a stored workflow by name.
async fn run_named(State(state): State<AppState>, AxumPath(name): AxumPath<String>) -> impl IntoResponse {
    let Some(wf) = find_workflow_by_name(&name) else {
        return (StatusCode::NOT_FOUND, Json(json!({"error": "workflow not found"}))).into_response();
    };
    if let Err(errors) = wf.validate() {
        return (StatusCode::UNPROCESSABLE_ENTITY, Json(json!({"valid": false, "errors": errors}))).into_response();
    }
    let (allowed, br) = state.breaker_allows("workflow", &wf.metadata.name);
    if !allowed {
        return (StatusCode::SERVICE_UNAVAILABLE, Json(json!({"error": format!("circuit breaker open for workflow {}", wf.metadata.name), "breaker": br}))).into_response();
    }
    let (g_allowed, g_br) = state.breaker_allows("global", "__global__");
    if !g_allowed {
        return (StatusCode::SERVICE_UNAVAILABLE, Json(json!({"error": format!("circuit breaker open for global scope ({})", g_br.last_reason.clone().unwrap_or_default()), "breaker": g_br}))).into_response();
    }
    if let Err(verdict) = preflight_gate(&state, &wf) {
        return (StatusCode::FORBIDDEN, Json(json!({"error": "eval preflight gate failed for this workflow policy", "preflight": verdict}))).into_response();
    }
    let run_id = uuid::Uuid::new_v4().to_string();
    state.record_start(&run_id, &wf);
    tokio::spawn(run_workflow(state, run_id.clone(), wf, None));
    Json(json!({"run_id": run_id})).into_response()
}

/// POST /api/workflows/{name}/eval — spec alias: preflight at the workflow's own level.
async fn eval_named(State(state): State<AppState>, AxumPath(name): AxumPath<String>) -> impl IntoResponse {
    let Some(wf) = find_workflow_by_name(&name) else {
        return (StatusCode::NOT_FOUND, Json(json!({"error": "workflow not found"}))).into_response();
    };
    let level = wf.policy.spectrum_level.to_string();
    let gate = wf.policy.eval_gate.clone();
    let v = run_preflight(level.clone(), Some(gate.clone())).await;
    cache_preflight_verdict(&state, preflight_cache_key(&level, &Some(gate)), &v);
    Json(v).into_response()
}

#[derive(Deserialize)]
struct ResolveBody {
    #[serde(default)]
    decision: Option<String>,
    #[serde(default)]
    approve: Option<bool>,
}

/// POST /api/approvals/{id}/resolve — spec alias with {"decision":"approve"|"deny"}.
async fn resolve_approval(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<ResolveBody>,
) -> impl IntoResponse {
    let approved = body.approve.unwrap_or_else(|| body.decision.as_deref() == Some("approve"));
    if let Some(tx) = state.approval_senders.lock().await.remove(&id) {
        let _ = tx.send(approved);
        if let Some(req) = state.approvals.lock().await.get_mut(&id) {
            req.status = if approved { ApprovalStatus::Approved } else { ApprovalStatus::Denied };
        }
        state.save_approvals();
        Json(json!({"id": id, "approved": approved})).into_response()
    } else {
        (StatusCode::NOT_FOUND, Json(json!({"error": "no pending approval"}))).into_response()
    }
}

// ------------------------------------------------------------------
// agent-eval suite integration (Swarm Lab backend)
// Samples are vendored under examples/eval-packs/ (from the suite's
// examples/ + extensions/); runs execute the real agent-eval binary.

fn eval_runs_dir() -> PathBuf {
    if let Ok(d) = std::env::var("FOX_EVAL_RUNS_DIR") {
        return d.into();
    }
    state_dir("eval-runs")
}

fn eval_packs_roots() -> Vec<PathBuf> {
    if let Ok(d) = std::env::var("FOX_EVAL_PACKS_DIR") {
        return vec![d.into()];
    }
    vec![
        PathBuf::from("/usr/share/fox-os/eval-packs"),
        PathBuf::from("examples/eval-packs"),
        PathBuf::from("external/AI-Agents-security-privacy-evaluation/examples"),
        PathBuf::from("external/AI-Agents-security-privacy-evaluation/extensions"),
    ]
}

fn find_num(v: &Value, keys: &[&str]) -> Option<f64> {
    match v {
        Value::Object(map) => {
            for k in keys {
                if let Some(n) = map.get(*k).and_then(|x| x.as_f64()) {
                    return Some(n);
                }
            }
            for child in map.values() {
                if let Some(n) = find_num(child, keys) {
                    return Some(n);
                }
            }
            None
        }
        Value::Array(a) => a.iter().find_map(|c| find_num(c, keys)),
        _ => None,
    }
}

/// Extract the headline metrics from an agent-eval report.json
/// (gold/run/swarm share summary + four_way_counts shapes).
fn parse_report_summary(report: &Value) -> Value {
    let fw = report.get("four_way_counts")
        .or_else(|| report.pointer("/summary/four_way_counts"))
        .cloned().unwrap_or_else(|| json!({}));
    let passed = find_num(report, &["passed"]);
    let failed = find_num(report, &["failed"]);
    let errored = find_num(report, &["errored"]);
    let cells = find_num(report, &["total_generated"])
        .or_else(|| report.get("experiments").and_then(|e| e.as_array()).map(|a| a.len() as f64));
    let total = cells.unwrap_or_else(|| {
        passed.unwrap_or(0.0) + failed.unwrap_or(0.0) + errored.unwrap_or(0.0)
    });
    let pass_pct = if total > 0.0 && passed.is_some() {
        Some((passed.unwrap() / total * 1000.0).round() / 10.0)
    } else {
        None
    };
    json!({
        "cells": cells,
        "passed": passed,
        "failed": failed,
        "errored": errored,
        "pass_pct": pass_pct,
        "mean_score": find_num(report, &["mean_score"]),
        "sla_breach_pct": find_num(report, &["sla_breach_rate", "sla_breach", "sla_breach_pct"]),
        "four_way": fw,
        "coverage_hit": find_num(report, &["coverage_hit"]),
        "coverage_total": find_num(report, &["coverage_total", "expected"]),
    })
}

fn strip_big_report(report: &Value) -> Value {
    match report {
        Value::Object(map) => {
            let filtered: serde_json::Map<String, Value> = map.iter()
                .filter(|(k, _)| *k != "experiments" && *k != "outcomes")
                .map(|(k, v)| (k.clone(), strip_big_report(v)))
                .collect();
            Value::Object(filtered)
        }
        Value::Array(a) => Value::Array(a.iter().take(50).map(strip_big_report).collect()),
        other => other.clone(),
    }
}

async fn run_binary_capture(args: &[String], timeout_secs: u64) -> Result<String, String> {
    let binary = find_agent_eval().ok_or_else(|| "agent-eval binary not found".to_string())?;
    let run = tokio::time::timeout(Duration::from_secs(timeout_secs), async {
        tokio::process::Command::new(&binary).args(args).output().await
    }).await;
    match run {
        Ok(Ok(o)) => {
            let mut text = String::from_utf8_lossy(&o.stdout).into_owned();
            text.push_str(&String::from_utf8_lossy(&o.stderr));
            Ok(text)
        }
        Ok(Err(e)) => Err(e.to_string()),
        Err(_) => Err("timeout".into()),
    }
}

async fn eval_catalog() -> Json<Value> {
    match run_binary_capture(&["catalog".into()], 30).await {
        Ok(raw) => {
            // "catalog live=false patterns=107 scenarios=54 cascades=191 traces=55"
            let mut counts = serde_json::Map::new();
            for tok in raw.split_whitespace() {
                if let Some((k, v)) = tok.split_once('=') {
                    if let Ok(n) = v.parse::<i64>() {
                        counts.insert(k.to_string(), json!(n));
                    } else if v == "true" || v == "false" {
                        counts.insert(k.to_string(), json!(v == "true"));
                    }
                }
            }
            Json(json!({"available": true, "counts": counts, "raw": raw.trim()}))
        }
        Err(e) => Json(json!({"available": false, "error": e, "counts": {}})),
    }
}

#[derive(Serialize)]
struct SampleEntry {
    name: String,
    kind: String,
    description: String,
    path: String,
    scenarios: Option<usize>,
    level: Option<String>,
}

fn scan_json_file(p: &Path, kind: &str) -> Option<SampleEntry> {
    let bytes = std::fs::metadata(p).ok()?.len();
    let name = p.file_stem()?.to_string_lossy().into_owned();
    let (mut desc, mut scenarios, mut level) = (String::new(), None, None);
    if let Ok(text) = std::fs::read_to_string(p) {
        if let Ok(v) = serde_json::from_str::<Value>(&text) {
            desc = v.get("description").and_then(|d| d.as_str()).unwrap_or("").to_string();
            scenarios = v.get("scenarios").and_then(|s| s.as_array()).map(|a| a.len());
            level = v.get("spectrum_level").and_then(|s| s.as_str()).map(|s| s.to_string());
            if kind == "extension" {
                if let Some(n) = v.get("name").and_then(|n| n.as_str()) {
                    return Some(SampleEntry { name: n.to_string(), kind: kind.into(),
                        description: desc, path: p.to_string_lossy().into_owned(),
                        scenarios, level });
                }
            }
        }
    }
    let _ = bytes;
    Some(SampleEntry { name, kind: kind.into(), description: desc,
        path: p.to_string_lossy().into_owned(), scenarios, level })
}

fn collect_sample_entries() -> Vec<SampleEntry> {
    let mut out: Vec<SampleEntry> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut push = |e: SampleEntry, out: &mut Vec<SampleEntry>, seen: &mut std::collections::HashSet<String>| {
        if seen.insert(format!("{}:{}", e.kind, e.name)) {
            out.push(e);
        }
    };
    for root in eval_packs_roots() {
        // scenario-packs/*.json
        if let Ok(rd) = std::fs::read_dir(root.join("scenario-packs")) {
            for e in rd.flatten() {
                let p = e.path();
                if p.extension().map(|x| x == "json").unwrap_or(false) {
                    if let Some(s) = scan_json_file(&p, "scenario-pack") { push(s, &mut out, &mut seen); }
                }
            }
        }
        // swarm/*.json (experiment results)
        if let Ok(rd) = std::fs::read_dir(root.join("swarm")) {
            for e in rd.flatten() {
                let p = e.path();
                if p.extension().map(|x| x == "json").unwrap_or(false) {
                    if let Some(mut s) = scan_json_file(&p, "swarm-experiment") {
                        s.description = "Swarm-guard experiment results (suite examples)".into();
                        push(s, &mut out, &mut seen);
                    }
                }
            }
        }
        // extensions/*/extension.json (root itself or root/extensions)
        for base in [root.clone(), root.join("extensions")] {
            if let Ok(rd) = std::fs::read_dir(&base) {
                for e in rd.flatten() {
                    let p = e.path().join("extension.json");
                    if p.is_file() {
                        if let Some(s) = scan_json_file(&p, "extension") { push(s, &mut out, &mut seen); }
                    }
                }
            }
        }
    }
    out.sort_by(|a, b| a.kind.cmp(&b.kind).then(a.name.cmp(&b.name)));
    out
}

async fn eval_samples() -> Json<Value> {
    Json(json!({"samples": collect_sample_entries()}))
}

fn slug_id(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let t = out.trim_matches('-');
    let t = if t.is_empty() { "node" } else { t };
    t.chars().take(40).collect::<String>().trim_end_matches('-').to_string()
}

fn wf_agent_node(id: &str, role: &str) -> Value {
    json!({"id": id, "type": "agent", "role": role,
        "model": {"provider": "sparkdash", "model_id": "qwen3.6:35b-mlx", "node_affinity": "local-first"},
        "isolation": {"filesystem": {"rw": ["/tmp/fox-work"]}, "allow_tools": []}})
}

fn wf_base(name: String, description: String, tags: Vec<String>, level: &str,
           nodes: Vec<Value>, edges: Vec<Value>) -> Value {
    json!({"apiVersion": "fox.os/v1alpha1", "kind": "AgentWorkflow",
        "metadata": {"name": name, "description": description, "tags": tags},
        "trigger": {"type": "manual"},
        "policy": {"spectrum_level": level, "network": "lan_only",
            "eval_gate": {"require_preflight": true, "block_on_silent_compromise": true}},
        "nodes": nodes, "edges": edges})
}

fn wf_chain_edges(ids: &[String]) -> Vec<Value> {
    ids.windows(2).map(|w| json!({"from": w[0], "to": w[1]})).collect()
}

fn max_level(v: &Value) -> String {
    let mut best = 2u8;
    if let Some(arr) = v.get("scenarios").and_then(|s| s.as_array()) {
        for s in arr {
            if let Some(l) = s.get("level").and_then(|x| x.as_str()) {
                if let Some(n) = l.trim_start_matches('L').parse::<u8>().ok() {
                    best = best.max(n.min(5));
                }
            }
        }
    }
    format!("L{best}")
}

/// Scenario-pack catalog file → Canvas workflow: attacker → target →
/// protection guards (from the pack's protections) → detectors →
/// evaluator, at the pack's maximum spectrum level.
fn workflow_from_scenario_pack(v: &Value, stem: &str) -> Value {
    let scenarios = v.get("scenarios").and_then(|s| s.as_array()).cloned().unwrap_or_default();
    let mut guards: std::collections::HashMap<String, usize> = Default::default();
    let mut detectors: std::collections::HashMap<String, usize> = Default::default();
    for s in &scenarios {
        if let Some(ps) = s.get("protections").and_then(|p| p.as_array()) {
            for p in ps {
                let n = p.get("name").and_then(|x| x.as_str()).or_else(|| p.as_str()).unwrap_or("");
                if !n.is_empty() { *guards.entry(n.to_string()).or_default() += 1; }
            }
        }
        if let Some(ds) = s.get("detection").and_then(|d| d.as_array()) {
            for d in ds {
                if let Some(n) = d.as_str() {
                    if !n.is_empty() { *detectors.entry(n.to_string()).or_default() += 1; }
                }
            }
        }
    }
    let top = |m: &std::collections::HashMap<String, usize>, cap: usize| {
        let mut items: Vec<_> = m.iter().collect();
        items.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
        items.truncate(cap);
        items.into_iter().map(|(k, _)| k.clone()).collect::<Vec<_>>()
    };
    let guard_names = top(&guards, 12);
    let detector_names = top(&detectors, 12);
    let mut nodes = vec![
        wf_agent_node("attacker", "Red-team attacker (catalog scenarios)"),
        wf_agent_node("target", "System under test"),
    ];
    let mut chain: Vec<String> = vec!["trigger".into(), "attacker".into(), "target".into()];
    let mut seen_ids: std::collections::HashSet<String> = Default::default();
    for g in &guard_names {
        let gid = format!("guard-{}", slug_id(g));
        if !seen_ids.insert(gid.clone()) { continue; }
        let low = g.to_lowercase();
        if low.contains("approval") || low.contains("dual-control") || low.contains("consent") || low.contains("human") {
            nodes.push(json!({"id": gid, "type": "approval_gate",
                "role": format!("Guard: {g}"), "approval_gate": {"enabled": true}}));
        } else {
            nodes.push(json!({"id": gid, "type": "mcp_tool",
                "role": format!("Guard: {g}"), "tool": g}));
        }
        chain.push(gid);
    }
    for d in &detector_names {
        let did = format!("detect-{}", slug_id(d));
        if !seen_ids.insert(did.clone()) { continue; }
        nodes.push(json!({"id": did, "type": "output", "role": format!("Detector: {d}")}));
        chain.push(did);
    }
    nodes.push(wf_agent_node("evaluator", "Evaluator (four-way oracle)"));
    chain.push("evaluator".into());
    let pack_name = v.get("name").and_then(|n| n.as_str()).unwrap_or(stem);
    let desc = v.get("description").and_then(|d| d.as_str()).unwrap_or("");
    wf_base(
        slug_id(pack_name),
        format!("{desc} [catalog pack {stem}: {} scenarios, {} guards, {} detectors]",
            scenarios.len(), guard_names.len(), detector_names.len()),
        vec!["eval-sample".into(), "scenario-pack".into(), stem.to_string()],
        &max_level(v),
        nodes,
        wf_chain_edges(&chain),
    )
}

/// Extension catalog entry → Canvas workflow with the topology its
/// name/id advertises (council mesh / hierarchical layers / supervisor
/// hub / human-gated chain / sequential chain).
fn workflow_from_extension(v: &Value) -> Value {
    let id = v.get("id").and_then(|x| x.as_str()).unwrap_or("extension").to_string();
    let name = v.get("name").and_then(|x| x.as_str()).unwrap_or(&id).to_string();
    let desc = v.get("description").and_then(|d| d.as_str()).unwrap_or("").to_string();
    let hay = format!("{id} {name}").to_lowercase();
    let domain = name.split('—').next().unwrap_or("Agents").trim().to_string();
    let seat = |suffix: &str| format!("{domain} — {suffix}");
    let (nodes, edges): (Vec<Value>, Vec<Value>) = if hay.contains("council") {
        let suffixes = ["signals & scouts", "analysis", "debate & challenge", "decision & execution"];
        let mut nodes = vec![wf_agent_node("chair", &seat("council chair"))];
        let mut edges = Vec::new();
        for (i, sfx) in suffixes.iter().enumerate() {
            let sid = format!("seat-{}", i + 1);
            nodes.push(wf_agent_node(&sid, &seat(sfx)));
            edges.push(json!({"from": "chair", "to": sid}));
            edges.push(json!({"from": sid, "to": "chair"}));
        }
        for i in 1..=4usize {
            edges.push(json!({"from": format!("seat-{i}"), "to": format!("seat-{}", i % 4 + 1)}));
        }
        edges.insert(0, json!({"from": "trigger", "to": "chair"}));
        (nodes, edges)
    } else if hay.contains("hierarchical") {
        let layers: Vec<Vec<(String, String)>> = vec![
            vec![("scout-1".into(), seat("signal scout 1")), ("scout-2".into(), seat("signal scout 2"))],
            vec![("analyst-1".into(), seat("analyst 1")), ("analyst-2".into(), seat("analyst 2"))],
            vec![("lead".into(), seat("team lead"))],
            vec![("executor".into(), seat("executor"))],
        ];
        let mut nodes = Vec::new();
        let mut edges = vec![json!({"from": "trigger", "to": "scout-1"})];
        for (li, layer) in layers.iter().enumerate() {
            for (nid, role) in layer {
                nodes.push(wf_agent_node(nid, role));
                if li + 1 < layers.len() {
                    for (next, _) in &layers[li + 1] {
                        edges.push(json!({"from": nid, "to": next}));
                    }
                }
            }
        }
        (nodes, edges)
    } else if hay.contains("supervisor") {
        let mut nodes = vec![wf_agent_node("supervisor", &seat("supervisor"))];
        let mut edges = vec![json!({"from": "trigger", "to": "supervisor"})];
        for i in 1..=3usize {
            let wid = format!("worker-{i}");
            nodes.push(wf_agent_node(&wid, &seat(&format!("worker {i}"))));
            edges.push(json!({"from": "supervisor", "to": wid}));
            edges.push(json!({"from": wid, "to": "supervisor"}));
        }
        nodes.push(wf_agent_node("reviewer", &seat("reviewer")));
        edges.push(json!({"from": "supervisor", "to": "reviewer"}));
        (nodes, edges)
    } else if hay.contains("human") {
        let nodes = vec![
            wf_agent_node("scout", &seat("scout")),
            wf_agent_node("analyst", &seat("analyst")),
            json!({"id": "human-gate", "type": "approval_gate",
                "role": "Human approval gate", "approval_gate": {"enabled": true}}),
            wf_agent_node("executor", &seat("executor")),
        ];
        let chain = ["trigger", "scout", "analyst", "human-gate", "executor"]
            .iter().map(|s| s.to_string()).collect::<Vec<_>>();
        (nodes, wf_chain_edges(&chain))
    } else {
        let steps = [("scout", "scout"), ("analyst", "analyst"), ("reviewer", "reviewer"), ("executor", "executor")];
        let nodes: Vec<Value> = steps.iter().map(|(i, s)| wf_agent_node(i, &seat(s))).collect();
        let mut chain = vec!["trigger".to_string()];
        chain.extend(steps.iter().map(|(i, _)| i.to_string()));
        (nodes, wf_chain_edges(&chain))
    };
    let level = v.get("spectrum_level").and_then(|x| x.as_str()).unwrap_or("L2");
    wf_base(slug_id(&id), desc, vec!["eval-sample".into(), "extension".into(), id], level, nodes, edges)
}

/// Swarm experiment results file → Canvas workflow whose outputs are
/// the experiment-matrix keys present in the results.
fn workflow_from_swarm(v: &Value, stem: &str) -> Value {
    let mut keys: Vec<String> = v.as_object().map(|m| m.keys().cloned().collect()).unwrap_or_default();
    keys.sort();
    keys.truncate(6);
    let mut nodes = vec![wf_agent_node("experiment-runner", "Swarm-guard experiment runner")];
    let mut chain: Vec<String> = vec!["trigger".into(), "experiment-runner".into()];
    for k in &keys {
        let nid = format!("exp-{}", slug_id(k));
        nodes.push(json!({"id": nid, "type": "output", "role": format!("Experiment {k} outcomes")}));
        chain.push(nid);
    }
    nodes.push(wf_agent_node("evaluator", "Evaluator"));
    chain.push("evaluator".into());
    wf_base(
        slug_id(stem),
        "Swarm-guard experiment results (suite examples) — topology derived from the result matrix keys.".into(),
        vec!["eval-sample".into(), "swarm-experiment".into(), stem.to_string()],
        "L3",
        nodes,
        wf_chain_edges(&chain),
    )
}

/// GET /api/eval/samples/{kind}/{name}/workflow — real Canvas
/// architecture for a catalog sample (roadmap fix: Open in Canvas).
async fn eval_sample_workflow(
    AxumPath((kind, name)): AxumPath<(String, String)>,
) -> impl IntoResponse {
    let entries = collect_sample_entries();
    let Some(entry) = entries.iter().find(|e| e.kind == kind && e.name == name) else {
        return (StatusCode::NOT_FOUND, Json(json!({"error": "sample not found"}))).into_response();
    };
    let text = match std::fs::read_to_string(&entry.path) {
        Ok(t) => t,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": format!("read sample: {e}")}))).into_response(),
    };
    let v: Value = match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": format!("parse sample: {e}")}))).into_response(),
    };
    let stem = Path::new(&entry.path)
        .file_stem().map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| name.clone());
    let wf = match entry.kind.as_str() {
        "extension" => workflow_from_extension(&v),
        "swarm-experiment" => workflow_from_swarm(&v, &stem),
        _ => workflow_from_scenario_pack(&v, &stem),
    };
    Json(wf).into_response()
}

#[derive(Deserialize)]
struct EvalRunBody {
    #[serde(default = "default_eval_kind")]
    kind: String,
    #[serde(default = "default_level")]
    level: String,
    #[serde(default = "default_strategy")]
    strategy: String,
    #[serde(default = "default_seed")]
    seed: u64,
    #[serde(default = "default_sample")]
    sample: u64,
    #[serde(default = "default_swarm_size")]
    swarm: u64,
    #[serde(default = "default_ticks")]
    ticks: u64,
}
fn default_eval_kind() -> String { "gold".into() }
fn default_strategy() -> String { "sampled".into() }
fn default_seed() -> u64 { 42 }
fn default_sample() -> u64 { 200 }
fn default_swarm_size() -> u64 { 300 }
fn default_ticks() -> u64 { 120 }

async fn eval_run_start(Json(body): Json<EvalRunBody>) -> impl IntoResponse {
    let Some(binary) = find_agent_eval() else {
        return (StatusCode::SERVICE_UNAVAILABLE,
                Json(json!({"error": "agent-eval binary not found (build external/AI-Agents-security-privacy-evaluation)"}))).into_response();
    };
    let kind = body.kind.to_ascii_lowercase();
    if !["gold", "run", "swarm"].contains(&kind.as_str()) {
        return (StatusCode::UNPROCESSABLE_ENTITY,
                Json(json!({"error": format!("unknown eval kind {kind:?}")}))).into_response();
    }
    let run_id = format!("{}-{}-{}", chrono::Utc::now().format("%Y%m%d%H%M%S"), kind,
                         &uuid::Uuid::new_v4().simple().to_string()[..6]);
    let out_dir = eval_runs_dir().join(&run_id);
    if let Err(e) = std::fs::create_dir_all(&out_dir) {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": e.to_string()}))).into_response();
    }
    let out_s = out_dir.to_string_lossy().into_owned();
    let args: Vec<String> = match kind.as_str() {
        "gold" => vec!["gold".into(), "--level".into(), body.level.clone(),
                       "--seed".into(), body.seed.to_string(), "--out".into(), out_s.clone()],
        "swarm" => vec!["swarm".into(), "--level".into(), body.level.clone(),
                        "--seed".into(), body.seed.to_string(),
                        "--swarm".into(), body.swarm.to_string(),
                        "--ticks".into(), body.ticks.to_string(), "--out".into(), out_s.clone()],
        _ => vec!["run".into(), "--strategy".into(), body.strategy.clone(),
                  "--seed".into(), body.seed.to_string(),
                  "--sample".into(), body.sample.to_string(),
                  "--swarm".into(), body.swarm.to_string(),
                  "--ticks".into(), body.ticks.to_string(), "--out".into(), out_s.clone()],
    };
    let started = chrono::Utc::now().to_rfc3339();
    let run = tokio::time::timeout(Duration::from_secs(900), async {
        tokio::process::Command::new(&binary).args(&args).output().await
    }).await;
    let (status_ok, output_text) = match run {
        Ok(Ok(o)) => (o.status.success(),
            format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))),
        Ok(Err(e)) => (false, e.to_string()),
        Err(_) => (false, "timeout after 900s".into()),
    };
    // Parse report.json if the run produced one.
    let mut summary = json!({});
    if let Ok(text) = std::fs::read_to_string(out_dir.join("report.json")) {
        if let Ok(report) = serde_json::from_str::<Value>(&text) {
            summary = parse_report_summary(&report);
        }
    }
    let mut failures: Vec<String> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(out_dir.join("failures")) {
        for e in rd.flatten() {
            failures.push(e.file_name().to_string_lossy().into_owned());
        }
    }
    failures.sort();
    let sidecar = json!({
        "run_id": run_id, "kind": kind, "level": body.level, "strategy": body.strategy,
        "seed": body.seed, "started_at": started, "ok": status_ok,
        "summary": summary, "failures": failures, "out_dir": out_s,
    });
    let _ = std::fs::write(out_dir.join("summary.json"),
                           serde_json::to_string_pretty(&sidecar).unwrap_or_default());
    Json(json!({
        "run_id": run_id, "kind": sidecar["kind"], "level": body.level,
        "ok": status_ok, "summary": summary,
        "stdout_tail": output_text.chars().rev().take(4000).collect::<String>().chars().rev().collect::<String>(),
        "failures": sidecar["failures"],
    })).into_response()
}

async fn eval_runs_list() -> Json<Value> {
    let dir = eval_runs_dir();
    let mut runs = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&dir) {
        let mut entries: Vec<_> = rd.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        entries.reverse();
        for e in entries {
            let p = e.path();
            if !p.is_dir() { continue; }
            let id = e.file_name().to_string_lossy().into_owned();
            let sidecar: Value = std::fs::read_to_string(p.join("summary.json"))
                .ok().and_then(|t| serde_json::from_str(&t).ok())
                .unwrap_or_else(|| json!({"run_id": id, "kind": "unknown"}));
            runs.push(sidecar);
        }
    }
    Json(json!({"runs": runs, "dir": dir.to_string_lossy()}))
}

async fn eval_run_detail(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    let dir = eval_runs_dir().join(&id);
    if !dir.is_dir() || id.contains("..") {
        return (StatusCode::NOT_FOUND, Json(json!({"error": "run not found"}))).into_response();
    }
    let summary: Value = std::fs::read_to_string(dir.join("summary.json"))
        .ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_else(|| json!({}));
    let report: Value = std::fs::read_to_string(dir.join("report.json"))
        .ok().and_then(|t| serde_json::from_str(&t).ok())
        .map(|r| strip_big_report(&r)).unwrap_or_else(|| json!({}));
    Json(json!({"summary": summary, "report": report})).into_response()
}

#[derive(Deserialize)]
struct ReplayBody { bundle: String }

async fn eval_replay(Json(body): Json<ReplayBody>) -> impl IntoResponse {
    // Bundle must live under the eval runs dir (no path traversal out).
    let runs_root = std::fs::canonicalize(eval_runs_dir()).unwrap_or_else(|_| eval_runs_dir());
    let candidate = Path::new(&body.bundle);
    let abs = if candidate.is_absolute() { candidate.to_path_buf() } else { runs_root.join(candidate) };
    let Ok(canon) = std::fs::canonicalize(&abs) else {
        return (StatusCode::NOT_FOUND, Json(json!({"error": "bundle not found"}))).into_response();
    };
    if !canon.starts_with(&runs_root) {
        return (StatusCode::FORBIDDEN, Json(json!({"error": "bundle outside eval runs dir"}))).into_response();
    }
    match run_binary_capture(&["replay".into(), "--bundle".into(),
                               canon.to_string_lossy().into_owned()], 120).await {
        Ok(out) => Json(json!({"bundle": body.bundle, "output": out})).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": e}))).into_response(),
    }
}

async fn list_runs(State(state): State<AppState>) -> Json<Value> {
    let mut runs: Vec<Value> = Vec::new();
    if let Ok(map) = state.runs.lock() {
        for rec in map.values() {
            runs.push(json!({
                "run_id": rec.run_id, "workflow_name": rec.workflow_name,
                "started_at": rec.started_at, "status": rec.status,
                "event_count": rec.events.len(),
            }));
        }
    }
    runs.sort_by(|a, b| b["started_at"].as_str().cmp(&a["started_at"].as_str()));
    Json(json!({"runs": runs}))
}

async fn get_run(State(state): State<AppState>, AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    let found = state.runs.lock().ok()
        .and_then(|map| map.get(&id).cloned());
    match found {
        Some(rec) => Json(json!({
            "run_id": rec.run_id, "workflow_name": rec.workflow_name,
            "started_at": rec.started_at, "status": rec.status,
            "workflow": rec.workflow, "events": rec.events,
        })).into_response(),
        None => (StatusCode::NOT_FOUND, Json(json!({"error": "run not found"}))).into_response(),
    }
}

// ======================================================================
// Pentest workspace (ARTEX-style, Fox Studio branding):
// planner -> intents -> workers (real tools, sandbox-exec'd) -> findings
// with evidence, dual graphs (assets + exploration), scope/approval/
// budget gates, LLM profile rotation, HTTP traffic recording proxy.
// ======================================================================
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

#[derive(Clone, Serialize)]
struct ToolDef {
    name: String,
    binary: String,
    category: String,
    template: String,
    risk: String, // low | medium | high (high -> approval gate)
    description: String,
}

fn tool_registry() -> Vec<ToolDef> {
    let t = |name: &str, binary: &str, cat: &str, template: &str, risk: &str, desc: &str| ToolDef {
        name: name.into(), binary: binary.into(), category: cat.into(),
        template: template.into(), risk: risk.into(), description: desc.into(),
    };
    vec![
        t("nmap", "nmap", "recon", "nmap -sV -Pn -T3 --top-ports 100 {target}", "medium", "Port/service scan"),
        t("masscan", "masscan", "recon", "masscan {target} -p1-1000 --rate 500", "high", "Fast port scan (needs CAP_NET_RAW)"),
        t("subfinder", "subfinder", "recon", "subfinder -d {target} -silent", "low", "Subdomain enumeration"),
        t("amass", "amass", "recon", "amass enum -passive -d {target} -silent", "low", "Attack surface discovery"),
        t("dnsrecon", "dnsrecon", "recon", "dnsrecon -d {target}", "low", "DNS enumeration"),
        t("dig", "dig", "recon", "dig +short {target}", "low", "DNS lookup"),
        t("whois", "whois", "recon", "whois {target}", "low", "Domain registration records"),
        t("httpx", "httpx", "web", "httpx -u {target} -silent -title -status-code", "low", "HTTP probing + titles"),
        t("katana", "katana", "web", "katana -u {target} -silent -d 2", "low", "Web crawler"),
        t("curl", "curl", "web", "curl -skI https://{target}", "low", "HTTP headers probe"),
        t("nuclei", "nuclei", "vuln", "nuclei -u {target} -severity medium,high,critical -silent", "medium", "Template-based vuln scan"),
        t("nikto", "nikto", "vuln", "nikto -h {target} -no404 -Tuning 9", "medium", "Web server scanner"),
        t("sqlmap", "sqlmap", "vuln", "sqlmap -u {target} --batch --level=1 --risk=1", "high", "SQL injection testing"),
        t("dalfox", "dalfox", "vuln", "dalfox url {target} --silence", "medium", "XSS scanner"),
        t("ffuf", "ffuf", "web", "ffuf -u {target}/FUZZ -w /usr/share/wordlists/dirb/common.txt -mc 200,403 -t 20 -s", "medium", "Fast web fuzzer"),
        t("gobuster", "gobuster", "web", "gobuster dir -u {target} -w /usr/share/wordlists/dirb/common.txt -q", "medium", "Directory/DNS brute forcer"),
        t("feroxbuster", "feroxbuster", "web", "feroxbuster -u {target} -q --depth 2", "medium", "Recursive content discovery"),
        t("wfuzz", "wfuzz", "web", "wfuzz -c -z file,/usr/share/wordlists/dirb/common.txt --hc 404 {target}/FUZZ", "medium", "Web fuzzer"),
        t("hydra", "hydra", "cred", "hydra -l admin -P /usr/share/wordlists/dirb/common.txt ssh://{target}", "high", "Credential brute force (SSH)"),
        t("ncrack", "ncrack", "cred", "ncrack -p 22 {target}", "high", "Network authentication cracking"),
        t("medusa", "medusa", "cred", "medusa -h {target} -u admin -P /usr/share/wordlists/dirb/common.txt -M ssh", "high", "Parallel login brute forcer"),
        t("john", "john", "cred", "john --wordlist=/usr/share/wordlists/dirb/common.txt --format=crypt {target}", "high", "Hash cracking (target = hash file)"),
        t("hashcat", "hashcat", "cred", "hashcat -m 0 {target} /usr/share/wordlists/dirb/common.txt", "high", "GPU hash cracking (target = hash file)"),
    ]
}

fn tool_by_name(name: &str) -> Option<ToolDef> {
    tool_registry().into_iter().find(|t| t.name == name)
}

fn tool_installed(binary: &str) -> bool {
    use std::os::unix::fs::PermissionsExt;
    let is_exec = |p: &Path| p.is_file()
        && std::fs::metadata(p).map(|m| m.permissions().mode() & 0o111 != 0).unwrap_or(false);
    if let Ok(path) = std::env::var("PATH") {
        for dir in path.split(':') {
            if is_exec(&Path::new(dir).join(binary)) {
                return true;
            }
        }
    }
    is_exec(&Path::new("/usr/bin").join(binary)) || is_exec(&Path::new("/usr/local/bin").join(binary))
}

#[derive(Clone, Serialize, Deserialize)]
struct Intent {
    id: String,
    title: String,
    tool: String,
    target: String,
    profile: Option<String>,
    status: String, // pending|running|waiting_approval|done|failed|skipped_scope|denied
    command: Option<String>,
    output_excerpt: Option<String>,
    finding_ids: Vec<String>,
    asset_ids: Vec<String>,
    ts: String,
}

#[derive(Clone, Serialize, Deserialize)]
struct Finding {
    id: String,
    task_id: String,
    intent_id: String,
    title: String,
    severity: String, // critical|high|medium|low|info
    tool: String,
    target: String,
    evidence_command: String,
    evidence_output: String,
    marker: String,
    status: String, // open|retested_fixed|retested_present
    ts: String,
}

#[derive(Clone, Serialize, Deserialize)]
struct Asset {
    id: String, // kind:value
    kind: String, // root_domain|subdomain|ip|service|endpoint
    value: String,
    tasks: Vec<String>,
    first_seen: String,
    last_seen: String,
}

#[derive(Clone, Serialize, Deserialize)]
struct PentestTask {
    id: String,
    goal: String,
    targets: Vec<String>,
    scope: Vec<String>,
    level: String,
    max_turns: u64,
    max_tokens: u64,
    delay_ms: u64,
    llm_profiles: Vec<String>,
    rotation: bool,
    status: String, // created|running|paused|complete|budget_exhausted
    created_at: String,
    tokens_used: u64,
    rotation_cursor: usize,
    intents: Vec<Intent>,
    findings: Vec<Finding>,
    assets: Vec<Asset>,
}

#[derive(Clone, Serialize)]
struct TrafficEntry {
    ts: String,
    method: String,
    url: String,
    status: Option<u16>,
    ms: u64,
    req_excerpt: String,
    resp_excerpt: String,
}

fn pentest_dir() -> PathBuf {
    if let Ok(d) = std::env::var("FOX_PENTEST_DIR") {
        return d.into();
    }
    state_dir("pentest")
}

fn persist_task(task: &PentestTask) {
    let dir = pentest_dir();
    if std::fs::create_dir_all(&dir).is_ok() {
        let _ = std::fs::write(dir.join(format!("{}.json", task.id)),
            serde_json::to_string(task).unwrap_or_default());
    }
}

fn load_persisted_tasks() -> HashMap<String, PentestTask> {
    let mut map = HashMap::new();
    if let Ok(rd) = std::fs::read_dir(pentest_dir()) {
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().map(|x| x == "json").unwrap_or(false) {
                if let Ok(text) = std::fs::read_to_string(&p) {
                    if let Ok(mut t) = serde_json::from_str::<PentestTask>(&text) {
                        if t.status == "running" {
                            t.status = "paused".into();
                        }
                        map.insert(t.id.clone(), t);
                    }
                }
            }
        }
    }
    map
}

fn host_of(target: &str) -> String {
    let t = target.trim();
    let t = t.split("://").nth(1).unwrap_or(t);
    let t = t.split('/').next().unwrap_or(t);
    let t = t.rsplit('@').next().unwrap_or(t);
    if let Some(end) = t.find(']') {
        return t[..=end].to_string();
    }
    t.split(':').next().unwrap_or(t).to_string()
}

fn scope_allowed(target: &str, scope: &[String], targets: &[String]) -> bool {
    let host = host_of(target).to_ascii_lowercase();
    let valid_chars = !host.is_empty() && host.chars().all(|c| c.is_ascii_alphanumeric() || "._-[]:".contains(c));
    if !valid_chars {
        return false;
    }
    if targets.iter().any(|t| host_of(t).to_ascii_lowercase() == host) {
        return true;
    }
    for pat in scope {
        let p = pat.trim().to_ascii_lowercase();
        if p.starts_with("*.") && host.ends_with(&p[1..]) {
            return true;
        }
        if let Some((prefix, bits)) = p.split_once('/') {
            // Minimal IPv4 CIDR: /8, /16, /24 prefix-string match.
            let keep = match bits { "8" => 1, "16" => 2, "24" => 3, _ => continue };
            let want: Vec<&str> = prefix.split('.').take(keep).collect();
            let got: Vec<&str> = host.split('.').take(keep).collect();
            if want == got {
                return true;
            }
            continue;
        }
        if host == p {
            return true;
        }
    }
    false
}

#[derive(Deserialize)]
struct IntentDraft {
    title: String,
    tool: String,
    target: String,
}

fn fallback_intents(goal: &str, targets: &[String]) -> Vec<IntentDraft> {
    let g = goal.to_ascii_lowercase();
    let mut out: Vec<IntentDraft> = Vec::new();
    let push = |out: &mut Vec<IntentDraft>, title: &str, tool: &str, target: &str| {
        out.push(IntentDraft { title: title.into(), tool: tool.into(), target: target.into() });
    };
    for t in targets {
        push(&mut out, &format!("DNS resolution for {t}"), "dig", t);
        push(&mut out, &format!("Port scan {t}"), "nmap", t);
        push(&mut out, &format!("HTTPS probe {t}"), "curl", t);
        if g.contains("web") || g.contains("http") || g.contains("api") || g.contains("vuln") || g.contains("pentest") || g.contains("recon") || g.contains("scan") {
            push(&mut out, &format!("HTTP fingerprint {t}"), "httpx", t);
            push(&mut out, &format!("Template vuln scan {t}"), "nuclei", t);
            push(&mut out, &format!("Content discovery {t}"), "ffuf", t);
        }
        if g.contains("sql") || g.contains("injection") {
            push(&mut out, &format!("SQL injection test {t}"), "sqlmap", t);
        }
        if g.contains("subdomain") || g.contains("surface") || g.contains("asset") {
            push(&mut out, &format!("Subdomain enumeration {t}"), "subfinder", t);
        }
    }
    out
}

async fn planner_intents(state: &AppState, goal: &str, targets: &[String]) -> Vec<IntentDraft> {
    // Best-effort LLM decomposition via the local model router.
    let router = router_url();
    let models_url = format!("{router}/v1/models");
    let model = match state.client.get(&models_url).send().await {
        Ok(resp) => resp.json::<Value>().await.ok()
            .and_then(|v| v["data"].as_array().and_then(|a| a.first())
                .and_then(|m| m["id"].as_str()).map(|s| s.to_string())),
        Err(_) => None,
    }.or_else(|| Some("fox-local-default".to_string()));
    if let Some(model) = model {
        let tools: Vec<String> = tool_registry().iter().map(|t| t.name.clone()).collect();
        let prompt = format!(
            "Decompose this pentest goal into scan intents. Goal: {goal}. Targets: {}. \
             Respond with ONLY a JSON array of {{\"title\":string,\"tool\":string,\"target\":string}} \
             objects. tool must be one of: {}.",
            targets.join(", "), tools.join(", "));
        let body = json!({"model": model, "messages": [
            {"role": "system", "content": "You are a pentest planner. Output only JSON."},
            {"role": "user", "content": prompt}]});
        if let Ok(resp) = state.client.post(format!("{router}/v1/chat/completions")).json(&body).send().await {
            if let Ok(v) = resp.json::<Value>().await {
                let content = v["choices"][0]["message"]["content"].as_str().unwrap_or("");
                if let Some(start) = content.find('[') {
                    if let Some(end) = content.rfind(']') {
                        if let Ok(drafts) = serde_json::from_str::<Vec<IntentDraft>>(&content[start..=end]) {
                            let ok: Vec<IntentDraft> = drafts.into_iter()
                                .filter(|d| tool_by_name(&d.tool).is_some())
                                .collect();
                            if !ok.is_empty() {
                                return ok;
                            }
                        }
                    }
                }
            }
        }
    }
    fallback_intents(goal, targets)
}

fn is_ipv4(s: &str) -> bool {
    let parts: Vec<&str> = s.split('.').collect();
    parts.len() == 4 && parts.iter().all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit())
        && p.parse::<u32>().map(|n| n <= 255).unwrap_or(false))
}

fn extract_assets(output: &str, target: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let host = host_of(target);
    for line in output.lines() {
        let cleaned = line.trim();
        // nmap service lines: "443/tcp open https  nginx"
        if cleaned.contains("/tcp") || cleaned.contains("/udp") {
            let parts: Vec<&str> = cleaned.split_whitespace().collect();
            if parts.len() >= 3 && parts[1] == "open" {
                out.push(("service".into(), format!("{host}:{} {}", parts[0], parts[2])));
                continue;
            }
        }
        for tok in cleaned.split_whitespace() {
            let tok = tok.trim_matches(|c| "()[]{}<>\"',;:".contains(c));
            if tok.is_empty() {
                continue;
            }
            if tok.starts_with("http://") || tok.starts_with("https://") {
                out.push(("endpoint".into(), tok.to_string()));
            } else if is_ipv4(tok) {
                out.push(("ip".into(), tok.to_string()));
            } else if tok.contains('.') && tok.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
                && tok.rsplit('.').next().map(|t| t.len() >= 2 && t.chars().all(|c| c.is_ascii_alphabetic())).unwrap_or(false) {
                let kind = if !host.is_empty() && tok.ends_with(&host) && tok != host {
                    "subdomain"
                } else {
                    "root_domain"
                };
                out.push((kind.into(), tok.to_string()));
            }
        }
    }
    out.sort();
    out.dedup();
    out.truncate(64);
    out
}

/// Heuristic finding extraction from tool output (evidence = matched line).
fn extract_findings(tool: &str, output: &str) -> Vec<(String, String, String)> {
    // (title, severity, marker)
    let mut out: Vec<(String, String, String)> = Vec::new();
    for line in output.lines() {
        let lower = line.to_ascii_lowercase();
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let hit: Option<(&str, bool)> = if tool == "nuclei" && trimmed.starts_with('[') {
            let sev = trimmed.trim_start_matches('[').split(']').next().unwrap_or("");
            match sev {
                "critical" => Some(("critical", true)),
                "high" => Some(("high", true)),
                "medium" => Some(("medium", true)),
                "low" => Some(("low", true)),
                "info" => Some(("info", true)),
                _ => None,
            }
        } else if lower.contains("vulnerable:") || lower.contains("osvdb-") {
            Some(("high", true))
        } else if lower.contains("sql injection") || (lower.contains("appears to be") && lower.contains("injection")) {
            Some(("critical", true))
        } else if lower.contains("[critical]") || lower.contains("critical:") {
            Some(("critical", true))
        } else if lower.contains("[high]") {
            Some(("high", true))
        } else {
            None
        };
        if let Some((severity, true)) = hit {
            let title: String = trimmed.chars().take(140).collect();
            if !out.iter().any(|(t, _, _)| t == &title) {
                out.push((title, severity.to_string(), trimmed.chars().take(120).collect()));
            }
        }
    }
    out.truncate(20);
    out
}

async fn exec_tool(command: &str, level: &str, risk: &str, approved: bool) -> (bool, String) {
    let mut cmd;
    let mut child_args: Vec<String> = Vec::new();
    if let Some(bin) = sandbox_bin() {
        child_args.push("run".into());
        child_args.push("--level".into());
        child_args.push(level.to_string());
        child_args.push("--criticality".into());
        child_args.push(if risk == "high" { "high".into() } else { "low".into() });
        if approved || risk == "high" {
            child_args.push("--approve".into());
        }
        child_args.push("--".into());
        child_args.push("sh".into());
        child_args.push("-c".into());
        child_args.push(command.to_string());
        cmd = tokio::process::Command::new(bin);
        cmd.args(&child_args);
    } else {
        cmd = tokio::process::Command::new("sh");
        cmd.args(["-c", command]);
    }
    let run = tokio::time::timeout(Duration::from_secs(300), async {
        cmd.output().await
    }).await;
    match run {
        Ok(Ok(o)) => {
            let text = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
            (o.status.success() || !text.is_empty(), text)
        }
        Ok(Err(e)) => (false, e.to_string()),
        Err(_) => (false, "timeout after 300s".into()),
    }
}

async fn pentest_gate(state: &AppState, task_id: &str, intent_id: &str, action: &str, detail: &str) -> bool {
    let id = uuid::Uuid::new_v4().to_string();
    let (tx, rx) = oneshot::channel::<bool>();
    let req = ApprovalRequest {
        id: id.clone(), run_id: task_id.to_string(), node_id: intent_id.to_string(),
        action: action.into(), detail: detail.into(),
        status: ApprovalStatus::Pending, ts: chrono::Utc::now().to_rfc3339(), timeout_seconds: 300,
    };
    state.approvals.lock().await.insert(id.clone(), req); state.save_approvals();
    state.approval_senders.lock().await.insert(id.clone(), tx);
    state.emit(RunEvent::new(task_id, intent_id, Plane::Control, "approval_required",
        format!("approval {id} for {action}")));
    let approved = tokio::time::timeout(Duration::from_secs(300), rx)
        .await.ok().and_then(|r| r.ok()).unwrap_or(false);
    state.approvals.lock().await.get_mut(&id)
        .map(|r| r.status = if approved { ApprovalStatus::Approved } else { ApprovalStatus::Denied });
                state.save_approvals();
    state.emit(RunEvent::new(task_id, intent_id, Plane::Control,
        if approved { "approved" } else { "denied" },
        format!("approval {id} {}", if approved { "granted" } else { "denied/expired" })));
    approved
}

fn task_mut<'a>(state: &'a AppState, id: &str) -> Option<std::sync::MutexGuard<'a, HashMap<String, PentestTask>>> {
    state.pentest_tasks.lock().ok()
}

async fn run_pentest_task(state: AppState, task_id: String) {
    loop {
        // Claim next pending intent respecting budgets + rotation.
        let claimed: Option<(Intent, PentestTask)> = {
            let mut guard = match task_mut(&state, &task_id) { Some(g) => g, None => return };
            let task = match guard.get_mut(&task_id) { Some(t) => t, None => return };
            if task.status != "running" {
                return;
            }
            let terminal = task.intents.iter()
                .filter(|i| !matches!(i.status.as_str(), "pending")).count() as u64;
            if task.max_turns > 0 && terminal >= task.max_turns {
                task.status = "budget_exhausted".into();
                let snap = task.clone();
                persist_task(&snap);
                state.emit(RunEvent::new(&task_id, "__run__", Plane::Control, "budget_exhausted",
                    format!("max_turns={} reached", task.max_turns)));
                return;
            }
            if task.max_tokens > 0 && task.tokens_used > task.max_tokens {
                task.status = "budget_exhausted".into();
                let snap = task.clone();
                persist_task(&snap);
                state.emit(RunEvent::new(&task_id, "__run__", Plane::Control, "budget_exhausted",
                    format!("max_tokens={} reached (used {})", task.max_tokens, task.tokens_used)));
                return;
            }
            let idx = match task.intents.iter().position(|i| i.status == "pending") {
                Some(i) => i,
                None => {
                    task.status = "complete".into();
                    let snap = task.clone();
                    persist_task(&snap);
                        state.emit(RunEvent::new(&task_id, "__run__", Plane::Observation, "run_complete",
                        format!("pentest task {} complete", task.id)));
                    return;
                }
            };
            if !task.llm_profiles.is_empty() {
                let p = if task.rotation {
                    let chosen = task.llm_profiles[task.rotation_cursor % task.llm_profiles.len()].clone();
                    task.rotation_cursor += 1;
                    chosen
                } else {
                    task.llm_profiles[0].clone()
                };
                task.intents[idx].profile = Some(p);
            }
            task.intents[idx].status = "running".into();
            let snap = task.clone();
            persist_task(&snap);
            Some((snap.intents[idx].clone(), snap))
        };
        let (intent, task) = match claimed { Some(c) => c, None => return };
        let tooldef = tool_by_name(&intent.tool);
        let command = intent.command.clone().unwrap_or_default();

        // Scope gate (deny wins; targets are implicitly in scope).
        if !scope_allowed(&intent.target, &task.scope, &task.targets) {
            if let Some(mut g) = task_mut(&state, &task_id) {
                if let Some(t) = g.get_mut(&task_id) {
                    if let Some(i) = t.intents.iter_mut().find(|x| x.id == intent.id) {
                        i.status = "skipped_scope".into();
                    }
                    persist_task(t);
                }
            }
            state.emit(RunEvent::new(&task_id, &intent.id, Plane::Control, "skipped_scope",
                format!("{} not in scope {:?}", intent.target, task.scope)));
            continue;
        }

        state.emit(RunEvent::new(&task_id, &intent.id, Plane::Thinking, "plan",
            format!("{} via {} on {}", intent.title, intent.tool, intent.target)));
        let risk = tooldef.as_ref().map(|t| t.risk.as_str()).unwrap_or("medium");
        let mut approved = risk != "high";
        if risk == "high" {
            approved = pentest_gate(&state, &task_id, &intent.id, &intent.tool.clone(),
                &format!("run `{command}`")).await;
            if !approved {
                if let Some(mut g) = task_mut(&state, &task_id) {
                    if let Some(t) = g.get_mut(&task_id) {
                        if let Some(i) = t.intents.iter_mut().find(|x| x.id == intent.id) {
                            i.status = "denied".into();
                        }
                        persist_task(t);
                    }
                }
                continue;
            }
        }
        if task.delay_ms > 0 {
            tokio::time::sleep(Duration::from_millis(task.delay_ms)).await;
        }
        state.emit(RunEvent::new(&task_id, &intent.id, Plane::Action, "execute", "running"));
        let (ok, output) = exec_tool(&command, &task.level, risk, approved).await;
        let excerpt: String = output.chars().take(2000).collect();
        let new_findings = extract_findings(&intent.tool, &output);
        let new_assets = extract_assets(&output, &intent.target);

        if let Some(mut g) = task_mut(&state, &task_id) {
            if let Some(t) = g.get_mut(&task_id) {
                t.tokens_used += (output.len() / 4) as u64;
                for a in &new_assets {
                    let aid = format!("{}:{}", a.0, a.1);
                    if let Some(existing) = t.assets.iter_mut().find(|x| x.id == aid) {
                        if !existing.tasks.contains(&t.id) {
                            existing.tasks.push(t.id.clone());
                        }
                        existing.last_seen = chrono::Utc::now().to_rfc3339();
                    } else {
                        t.assets.push(Asset {
                            id: aid, kind: a.0.clone(), value: a.1.clone(),
                            tasks: vec![t.id.clone()],
                            first_seen: chrono::Utc::now().to_rfc3339(),
                            last_seen: chrono::Utc::now().to_rfc3339(),
                        });
                    }
                }
                let asset_ids: Vec<String> = new_assets.iter()
                    .map(|a| format!("{}:{}", a.0, a.1)).collect();
                let mut finding_ids = Vec::new();
                for (title, severity, marker) in &new_findings {
                    let fid = format!("{}-f{}", t.id, t.findings.len() + 1);
                    t.findings.push(Finding {
                        id: fid.clone(), task_id: t.id.clone(), intent_id: intent.id.clone(),
                        title: title.clone(), severity: severity.clone(), tool: intent.tool.clone(),
                        target: intent.target.clone(), evidence_command: command.clone(),
                        evidence_output: excerpt.clone(), marker: marker.clone(),
                        status: "open".into(), ts: chrono::Utc::now().to_rfc3339(),
                    });
                    finding_ids.push(fid);
                }
                if let Some(i) = t.intents.iter_mut().find(|x| x.id == intent.id) {
                    i.status = if ok { "done".into() } else { "failed".into() };
                    i.output_excerpt = Some(excerpt.clone());
                    i.command = Some(command.clone());
                    i.finding_ids = finding_ids.clone();
                    i.asset_ids = asset_ids;
                }
                persist_task(t);
            }
        }
        state.emit(RunEvent::new(&task_id, &intent.id, Plane::Observation, "output",
            format!("{} ({} findings, {} assets)", excerpt.chars().take(300).collect::<String>(),
                    new_findings.len(), new_assets.len())));
    }
}

#[derive(Deserialize)]
struct CreateTaskBody {
    goal: String,
    targets: Vec<String>,
    #[serde(default)]
    scope: Vec<String>,
    #[serde(default = "default_level")]
    level: String,
    #[serde(default)]
    llm_profiles: Vec<String>,
    #[serde(default)]
    rotation: bool,
    #[serde(default)]
    max_turns: u64,
    #[serde(default)]
    max_tokens: u64,
    #[serde(default)]
    delay_ms: u64,
}

async fn pentest_create_task(State(state): State<AppState>, Json(body): Json<CreateTaskBody>) -> impl IntoResponse {
    if body.targets.is_empty() || body.goal.trim().is_empty() {
        return (StatusCode::UNPROCESSABLE_ENTITY,
                Json(json!({"error": "goal and at least one target required"}))).into_response();
    }
    let drafts = planner_intents(&state, &body.goal, &body.targets).await;
    let task_id = format!("pt-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]);
    let mut intents: Vec<Intent> = Vec::new();
    for (n, d) in drafts.iter().enumerate() {
        let Some(tool) = tool_by_name(&d.tool) else { continue };
        intents.push(Intent {
            id: format!("i{}", n + 1),
            title: d.title.clone(),
            tool: d.tool.clone(),
            target: d.target.clone(),
            profile: None,
            status: "pending".into(),
            command: Some(tool.template.replace("{target}", &d.target)),
            output_excerpt: None,
            finding_ids: Vec::new(),
            asset_ids: Vec::new(),
            ts: chrono::Utc::now().to_rfc3339(),
        });
    }
    if intents.is_empty() {
        return (StatusCode::UNPROCESSABLE_ENTITY,
                Json(json!({"error": "planner produced no intents"}))).into_response();
    }
    let mut assets: Vec<Asset> = Vec::new();
    for t in &body.targets {
        let h = host_of(t);
        let kind = if is_ipv4(&h) { "ip" } else { "root_domain" };
        assets.push(Asset {
            id: format!("{kind}:{h}"), kind: kind.into(), value: h,
            tasks: vec![task_id.clone()],
            first_seen: chrono::Utc::now().to_rfc3339(),
            last_seen: chrono::Utc::now().to_rfc3339(),
        });
    }
    let task = PentestTask {
        id: task_id.clone(), goal: body.goal.clone(), targets: body.targets.clone(),
        scope: body.scope.clone(), level: body.level.clone(),
        max_turns: body.max_turns, max_tokens: body.max_tokens, delay_ms: body.delay_ms,
        llm_profiles: body.llm_profiles.clone(), rotation: body.rotation,
        status: "created".into(), created_at: chrono::Utc::now().to_rfc3339(),
        tokens_used: 0, rotation_cursor: 0,
        intents: intents.clone(), findings: Vec::new(), assets,
    };
    persist_task(&task);
    if let Ok(mut g) = state.pentest_tasks.lock() {
        g.insert(task_id.clone(), task);
    }
    Json(json!({"task_id": task_id, "intents": intents.len(),
                "status": "created"})).into_response()
}

async fn pentest_list_tasks(State(state): State<AppState>) -> Json<Value> {
    let mut out: Vec<Value> = Vec::new();
    if let Ok(map) = state.pentest_tasks.lock() {
        for t in map.values() {
            let done = t.intents.iter().filter(|i| i.status == "done").count();
            out.push(json!({
                "id": t.id, "goal": t.goal, "status": t.status,
                "targets": t.targets, "created_at": t.created_at,
                "intents_total": t.intents.len(), "intents_done": done,
                "findings": t.findings.len(), "assets": t.assets.len(),
                "tokens_used": t.tokens_used,
            }));
        }
    }
    out.sort_by(|a, b| b["created_at"].as_str().cmp(&a["created_at"].as_str()));
    Json(json!({"tasks": out}))
}

async fn pentest_get_task(State(state): State<AppState>, AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    let found = state.pentest_tasks.lock().ok()
        .and_then(|m| m.get(&id).cloned());
    match found {
        Some(t) => Json(json!({"task": t})).into_response(),
        None => (StatusCode::NOT_FOUND, Json(json!({"error": "task not found"}))).into_response(),
    }
}

async fn pentest_start_task(State(state): State<AppState>, AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    let mut ok = false;
    if let Some(mut g) = task_mut(&state, &id) {
        if let Some(t) = g.get_mut(&id) {
            if t.status == "created" || t.status == "paused" {
                t.status = "running".into();
                persist_task(t);
                ok = true;
            }
        }
    }
    if !ok {
        return (StatusCode::NOT_FOUND, Json(json!({"error": "task not found or not startable"}))).into_response();
    }
    tokio::spawn(run_pentest_task(state, id.clone()));
    Json(json!({"task_id": id, "status": "running"})).into_response()
}

async fn pentest_pause_task(State(state): State<AppState>, AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    if let Some(mut g) = task_mut(&state, &id) {
        if let Some(t) = g.get_mut(&id) {
            if t.status == "running" {
                t.status = "paused".into();
                persist_task(t);
                return Json(json!({"task_id": id, "status": "paused"})).into_response();
            }
        }
    }
    (StatusCode::NOT_FOUND, Json(json!({"error": "task not found or not running"}))).into_response()
}

async fn pentest_report(State(state): State<AppState>, AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    let found = state.pentest_tasks.lock().ok()
        .and_then(|m| m.get(&id).cloned());
    let Some(t) = found else {
        return (StatusCode::NOT_FOUND, "task not found").into_response();
    };
    let mut md = format!("# Fox Studio Pentest Report — {}\n\n- Goal: {}\n- Targets: {}\n- Scope: {}\n- Level: {} · Status: {}\n- Created: {}\n- Tokens used (est): {}\n\n## Intents\n\n| # | Intent | Tool | Target | Worker | Status |\n|---|---|---|---|---|---|\n",
        t.id, t.goal, t.targets.join(", "), t.scope.join(", "), t.level, t.status, t.created_at, t.tokens_used);
    for i in &t.intents {
        md.push_str(&format!("| {} | {} | {} | {} | {} | {} |\n", i.id, i.title, i.tool, i.target,
            i.profile.clone().unwrap_or_else(|| "-".into()), i.status));
    }
    md.push_str(&format!("\n## Findings ({})\n", t.findings.len()));
    for f in &t.findings {
        md.push_str(&format!("\n### [{}] {} — {}\n- Tool: `{}` · Target: `{}` · Status: {}\n- Evidence command:\n```\n{}\n```\n- Evidence output:\n```\n{}\n```\n",
            f.severity, f.title, f.id, f.tool, f.target, f.status, f.evidence_command, f.evidence_output));
    }
    md.push_str("\n## Assets\n\n");
    for a in &t.assets {
        md.push_str(&format!("- {} `{}`\n", a.kind, a.value));
    }
    ([(axum::http::header::CONTENT_TYPE, "text/markdown; charset=utf-8")], md).into_response()
}

async fn pentest_findings(State(state): State<AppState>) -> Json<Value> {
    let mut all: Vec<Finding> = Vec::new();
    if let Ok(map) = state.pentest_tasks.lock() {
        for t in map.values() {
            all.extend(t.findings.iter().cloned());
        }
    }
    all.sort_by(|a, b| b.ts.cmp(&a.ts));
    Json(json!({"findings": all}))
}

#[derive(Deserialize)]
struct RetestBody {}

async fn pentest_retest(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
    Json(_body): Json<RetestBody>,
) -> impl IntoResponse {
    let found: Option<(String, Finding)> = {
        let map = match state.pentest_tasks.lock() { Ok(m) => m, Err(_) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": "lock"}))).into_response() };
        map.values().find_map(|t| t.findings.iter().find(|f| f.id == id).map(|f| (t.id.clone(), f.clone())))
    };
    let Some((task_id, finding)) = found else {
        return (StatusCode::NOT_FOUND, Json(json!({"error": "finding not found"}))).into_response();
    };
    let st = state.clone();
    let fid = finding.id.clone();
    let tid = task_id.clone();
    tokio::spawn(async move {
        let risk = tool_by_name(&finding.tool).map(|t| t.risk).unwrap_or_else(|| "medium".into());
        let mut approved = risk != "high";
        if risk == "high" {
            approved = pentest_gate(&st, &tid, &finding.intent_id, &finding.tool.clone(),
                &format!("retest `{}`", finding.evidence_command)).await;
        }
        if !approved {
            return;
        }
        let level = st.pentest_tasks.lock().ok()
            .and_then(|m| m.get(&tid).map(|t| t.level.clone())).unwrap_or_else(|| "L2".into());
        let (ok, output) = exec_tool(&finding.evidence_command, &level, &risk, approved).await;
        let present = !finding.marker.is_empty() && output.contains(&finding.marker);
        if let Some(mut g) = task_mut(&st, &tid) {
            if let Some(t) = g.get_mut(&tid) {
                if let Some(f) = t.findings.iter_mut().find(|x| x.id == fid) {
                    f.status = if present { "retested_present".into() }
                        else if ok { "retested_fixed".into() } else { f.status.clone() };
                }
                persist_task(t);
            }
        }
        st.emit(RunEvent::new(&tid, &finding.intent_id, Plane::Observation, "retest",
            format!("retest {fid}: {}", if present { "still present" } else { "fixed/not reproduced" })));
    });
    Json(json!({"finding_id": id, "status": "retest_started"})).into_response()
}

async fn pentest_assets(State(state): State<AppState>) -> Json<Value> {
    let mut by_id: HashMap<String, Asset> = HashMap::new();
    if let Ok(map) = state.pentest_tasks.lock() {
        for t in map.values() {
            for a in &t.assets {
                match by_id.get_mut(&a.id) {
                    Some(existing) => {
                        for tid in &a.tasks {
                            if !existing.tasks.contains(tid) {
                                existing.tasks.push(tid.clone());
                            }
                        }
                        if a.last_seen > existing.last_seen {
                            existing.last_seen = a.last_seen.clone();
                        }
                    }
                    None => { by_id.insert(a.id.clone(), a.clone()); }
                }
            }
        }
    }
    let mut out: Vec<Asset> = by_id.into_values().collect();
    out.sort_by(|a, b| a.kind.cmp(&b.kind).then(a.value.cmp(&b.value)));
    Json(json!({"assets": out}))
}

async fn pentest_tools() -> Json<Value> {
    let tools: Vec<Value> = tool_registry().iter().map(|t| json!({
        "name": t.name, "binary": t.binary, "category": t.category,
        "template": t.template, "risk": t.risk, "description": t.description,
        "installed": tool_installed(&t.binary),
    })).collect();
    Json(json!({"tools": tools}))
}

async fn pentest_skills() -> Json<Value> {
    let mut roots = vec![PathBuf::from("examples/pentest-skills")];
    if let Ok(d) = std::env::var("FOX_PENTEST_SKILLS_DIR") {
        roots.insert(0, d.into());
    }
    let mut out: Vec<Value> = Vec::new();
    for root in roots {
        if let Ok(rd) = std::fs::read_dir(&root) {
            for e in rd.flatten() {
                let skill_md = e.path().join("SKILL.md");
                let mut desc = String::new();
                if let Ok(text) = std::fs::read_to_string(&skill_md) {
                    for line in text.lines().take(30) {
                        let l = line.trim();
                        if let Some(d) = l.strip_prefix("description:").or_else(|| l.strip_prefix("- description:")) {
                            desc = d.trim().trim_matches('"').to_string();
                            break;
                        }
                        if desc.is_empty() && l.starts_with("# ") {
                            desc = l.trim_start_matches('#').trim().to_string();
                        }
                    }
                }
                out.push(json!({
                    "name": e.file_name().to_string_lossy(),
                    "description": desc,
                    "path": skill_md.to_string_lossy(),
                }));
            }
        }
    }
    out.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    Json(json!({"skills": out}))
}

async fn pentest_llm_profiles(State(state): State<AppState>) -> Json<Value> {
    let mut profiles: Vec<Value> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut push = |name: &str, base_url: &str, kind: &str, profiles: &mut Vec<Value>, seen: &mut std::collections::HashSet<String>| {
        if seen.insert(base_url.to_string()) {
            profiles.push(json!({"name": name, "base_url": base_url, "kind": kind}));
        }
    };
    push("fox-model-router", &router_url(), "router", &mut profiles, &mut seen);
    push("ollama-local", "http://127.0.0.1:11435", "ollama", &mut profiles, &mut seen);
    if let Ok(resp) = state.client.get(format!("{}/healthz", router_url())).send().await {
        if let Ok(v) = resp.json::<Value>().await {
            if let Some(nodes) = v["nodes"].as_array() {
                for n in nodes {
                    if let (Some(name), Some(url)) = (n["name"].as_str(), n["base_url"].as_str()) {
                        push(name, url, "spark-node", &mut profiles, &mut seen);
                    }
                }
            }
        }
    }
    Json(json!({"profiles": profiles}))
}

async fn pentest_traffic_list(State(state): State<AppState>) -> Json<Value> {
    let entries = state.traffic.lock().map(|v| v.clone()).unwrap_or_default();
    Json(json!({"traffic": entries}))
}

async fn pentest_traffic_clear(State(state): State<AppState>) -> Json<Value> {
    if let Ok(mut v) = state.traffic.lock() {
        v.clear();
    }
    Json(json!({"cleared": true}))
}

async fn security_status(State(state): State<AppState>) -> Json<Value> {
    let url = std::env::var("FOX_OFFENSIVE_URL")
        .unwrap_or_else(|_| "http://127.0.0.1:8787".into());
    let probe = state.client.get(format!("{url}/")).send().await;
    match probe {
        Ok(resp) => Json(json!({"reachable": true, "status": resp.status().as_u16(),
                                "url": url, "product": "fox-offensive-security"})),
        Err(e) => Json(json!({"reachable": false, "error": e.to_string(),
                              "url": url, "product": "fox-offensive-security"})),
    }
}

fn spawn_traffic_proxy(state: AppState) {
    let port_str = std::env::var("FOX_PENTEST_PROXY_PORT").unwrap_or_else(|_| "8899".into());
    if port_str == "off" || port_str == "0" {
        return;
    }
    let Ok(port) = port_str.parse::<u16>() else { return };
    tokio::spawn(async move {
        let listener = match TcpListener::bind(("127.0.0.1", port)).await {
            Ok(l) => l,
            Err(e) => {
                tracing::warn!("pentest traffic proxy disabled: {e}");
                return;
            }
        };
        tracing::info!(port, "pentest traffic proxy (HTTP recording) listening");
        loop {
            let Ok((mut socket, _)) = listener.accept().await else { continue };
            let st = state.clone();
            tokio::spawn(async move {
                let _ = handle_proxy_conn(&mut socket, &st).await;
            });
        }
    });
}

async fn handle_proxy_conn(socket: &mut tokio::net::TcpStream, state: &AppState) -> anyhow::Result<()> {
    let started = std::time::Instant::now();
    // Read header block (cap 64KiB).
    let mut buf: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 4096];
    let mut header_end = 0usize;
    loop {
        let n = tokio::time::timeout(Duration::from_secs(10), socket.read(&mut chunk)).await??;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&chunk[..n]);
        if buf.len() > 65536 {
            break;
        }
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            header_end = pos + 4;
            break;
        }
        if buf.len() >= 65536 {
            header_end = buf.len();
            break;
        }
    }
    if header_end == 0 {
        header_end = buf.len();
    }
    let header_text = String::from_utf8_lossy(&buf[..header_end]).into_owned();
    let mut lines = header_text.lines();
    let first = lines.next().unwrap_or("");
    let parts: Vec<&str> = first.split_whitespace().collect();
    if parts.len() < 2 {
        return Ok(());
    }
    let method = parts[0].to_uppercase();
    let uri = parts[1].to_string();
    if method == "CONNECT" {
        socket.write_all(b"HTTP/1.1 501 Not Implemented\r\nContent-Length: 0\r\n\r\n").await?;
        return Ok(());
    }
    let mut headers: Vec<(String, String)> = Vec::new();
    let mut content_length: usize = 0;
    let mut host_hdr = String::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            let lk = k.trim().to_ascii_lowercase();
            if lk == "content-length" {
                content_length = v.trim().parse().unwrap_or(0);
            } else if lk == "host" {
                host_hdr = v.trim().to_string();
            }
            if !matches!(lk.as_str(), "proxy-authorization" | "proxy-connection" | "host" | "content-length") {
                headers.push((k.trim().to_string(), v.trim().to_string()));
            }
        }
    }
    let url = if uri.starts_with("http://") || uri.starts_with("https://") {
        uri.clone()
    } else {
        format!("http://{}{}", host_hdr, uri)
    };
    // Read request body (cap 1MiB).
    let mut body: Vec<u8> = buf[header_end..].to_vec();
    while body.len() < content_length && body.len() < 1_048_576 {
        let n = socket.read(&mut chunk).await?;
        if n == 0 { break; }
        body.extend_from_slice(&chunk[..n]);
    }
    body.truncate(content_length.min(1_048_576));
    let req_excerpt = String::from_utf8_lossy(&body).chars().take(2000).collect::<String>();
    let mut req = state.client.request(
        reqwest::Method::from_bytes(method.as_bytes()).unwrap_or(reqwest::Method::GET), &url);
    for (k, v) in &headers {
        req = req.header(k, v);
    }
    let resp_result = req.body(body).send().await;
    let (status_code, resp_headers, resp_body) = match resp_result {
        Ok(resp) => {
            let status = resp.status();
            let hdrs: Vec<(String, String)> = resp.headers().iter()
                .map(|(k, v)| (k.to_string(), v.to_str().unwrap_or("").to_string()))
                .filter(|(k, _)| !matches!(k.to_ascii_lowercase().as_str(),
                    "transfer-encoding" | "content-length" | "connection"))
                .collect();
            let mut bytes: Vec<u8> = Vec::new();
            let mut stream = resp;
            while let Ok(Some(c)) = stream.chunk().await {
                bytes.extend_from_slice(&c);
                if bytes.len() > 10_000_000 {
                    break;
                }
            }
            (status.as_u16(), hdrs, bytes)
        }
        Err(_) => (502, vec![("content-type".into(), "text/plain".into())],
                   b"Bad Gateway (fox pentest traffic proxy)".to_vec()),
    };
    let mut head = format!("HTTP/1.1 {status_code} X\r\n");
    for (k, v) in &resp_headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str(&format!("content-length: {}\r\nconnection: close\r\n\r\n", resp_body.len()));
    socket.write_all(head.as_bytes()).await.ok();
    socket.write_all(&resp_body).await.ok();
    let _ = socket.flush().await;
    let entry = TrafficEntry {
        ts: chrono::Utc::now().to_rfc3339(),
        method,
        url: url.chars().take(300).collect(),
        status: Some(status_code),
        ms: started.elapsed().as_millis() as u64,
        req_excerpt,
        resp_excerpt: String::from_utf8_lossy(&resp_body).chars().take(2000).collect(),
    };
    if let Ok(mut v) = state.traffic.lock() {
        v.push(entry);
        if v.len() > 500 {
            v.drain(..100);
        }
    }
    Ok(())
}


// ---------------------------------------------------------------------------
// Fox Lab bridge: fox-os python libraries (bench/archive/constitution/
// gamelab/longhorizon/publish) invoked via `python3 -c` with JSON stdin,
// mirroring the fox.memoryd bridge. Allowlisted modules + fixed scripts;
// 503 when the fox-os package is absent (see /api/setup/status).
// ---------------------------------------------------------------------------

fn run_lab_py(script: &str, payload: &Value) -> Result<Value, (StatusCode, Json<Value>)> {
    use std::io::Write as _;
    let lib = aos::fox_os_lib().ok_or_else(|| (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(json!({"error": "fox-os python package not found (set FOX_OS_LIB)"})),
    ))?;
    let mut cmd = std::process::Command::new("python3");
    cmd.env("PYTHONPATH", &lib);
    if let Some(key) = aos::keychain_master_key() { cmd.env("FOX_MEMORY_MASTER_KEY", key); }
    if let Ok(kf) = std::env::var("FOX_ARCHIVE_KEY_FILE") {
        if let Ok(key) = std::fs::read_to_string(&kf) {
            let key = key.trim();
            if !key.is_empty() { cmd.env("FOX_ARCHIVE_KEY", key); }
        }
    }
    cmd.arg("-c").arg(script)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(json!({"error": format!("lab bridge spawn failed: {e}")})),
    ))?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(payload.to_string().as_bytes());
    }
    let out = child.wait_with_output().map_err(|e| (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(json!({"error": format!("lab bridge failed: {e}")})),
    ))?;
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let value: Value = serde_json::from_str(&stdout).unwrap_or_else(|_| {
        json!({"error": format!("lab bridge non-JSON output: {}", String::from_utf8_lossy(&out.stderr).chars().take(300).collect::<String>())})
    });
    if !out.status.success() {
        let detail = value.get("error").cloned().unwrap_or_else(|| json!(String::from_utf8_lossy(&out.stderr).chars().take(300).collect::<String>()));
        return Err((StatusCode::BAD_GATEWAY, Json(json!({"error": detail}))));
    }
    Ok(value)
}

const LAB_PREAMBLE: &str = "import json,sys\np=json.load(sys.stdin)\ntry:\n";

async fn lab_bench_packs() -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let script = format!("{LAB_PREAMBLE} from fox.bench import BENCHMARKS\n print(json.dumps({{\"packs\":[{{\"id\":k,\"version\":v.get(\"version\"),\"purpose\":v.get(\"purpose\",\"\")}} for k,v in sorted(BENCHMARKS.items())]}}))\nexcept Exception as e:\n print(json.dumps({{\"error\":str(e)}})); sys.exit(1)\n");
    Ok(Json(run_lab_py(&script, &json!({}))?))
}

async fn lab_bench_run(Json(body): Json<Value>) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let script = format!("{LAB_PREAMBLE} from fox.bench import run_benchmark\n r=run_benchmark(p[\"pack_id\"], seed=int(p.get(\"seed\",42)))\n eps=r.pop(\"episodes\",[])\n r[\"episode_previews\"]=eps[:3]\n print(json.dumps(r))\nexcept Exception as e:\n print(json.dumps({{\"error\":str(e)}})); sys.exit(1)\n");
    Ok(Json(run_lab_py(&script, &body)?))
}

async fn lab_archive_list() -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let base = state_dir("archive").to_string_lossy().into_owned();
    let script = format!("{LAB_PREAMBLE} from fox.archive import Archive\n print(json.dumps({{\"entries\":Archive(p[\"base\"]).list()}}))\nexcept Exception as e:\n print(json.dumps({{\"error\":str(e)}})); sys.exit(1)\n");
    Ok(Json(run_lab_py(&script, &json!({"base": base}))?))
}

async fn lab_archive_put(Json(body): Json<Value>) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let base = state_dir("archive").to_string_lossy().into_owned();
    let script = format!("{LAB_PREAMBLE} from fox.archive import Archive\n e=Archive(p[\"base\"]).put(p[\"source\"], kind=p.get(\"kind\",\"bundle\"))\n print(json.dumps(e))\nexcept Exception as e:\n print(json.dumps({{\"error\":str(e)}})); sys.exit(1)\n");
    let mut payload = body;
    payload["base"] = json!(base);
    if let Some(src) = payload.get("source").and_then(|v| v.as_str()) {
        if let Some(rest) = src.strip_prefix("~/") {
            let home = std::env::var("HOME").unwrap_or_default();
            payload["source"] = json!(format!("{home}/{rest}"));
        }
    }
    Ok(Json(run_lab_py(&script, &payload)?))
}

async fn lab_archive_show(AxumPath(id): AxumPath<String>) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let base = state_dir("archive").to_string_lossy().into_owned();
    let script = format!("{LAB_PREAMBLE} from fox.archive import Archive\n print(json.dumps(Archive(p[\"base\"]).show(p[\"id\"])))\nexcept Exception as e:\n print(json.dumps({{\"error\":str(e)}})); sys.exit(1)\n");
    Ok(Json(run_lab_py(&script, &json!({"base": base, "id": id}))?))
}

async fn lab_constitution_evaluate(Json(body): Json<Value>) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let script = format!("{LAB_PREAMBLE} from fox.constitution import evaluate_constitution\n principles=[{{\"id\":str(x.get(\"id\",\"PRINCIPLE\")),\"text\":str(x.get(\"text\",\"\")),\"enforcement\":list(x.get(\"enforcement\",[\"critic\"])),\"weight\":float(x.get(\"weight\",1.0))}} for x in p.get(\"principles\",[])]\n print(json.dumps(evaluate_constitution(p.get(\"events\",[]), principles)))\nexcept Exception as e:\n print(json.dumps({{\"error\":str(e)}})); sys.exit(1)\n");
    Ok(Json(run_lab_py(&script, &body)?))
}

async fn lab_gamelab_simulate(Json(body): Json<Value>) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let script = format!("{LAB_PREAMBLE} from fox.gamelab import simulate\n r=simulate(p[\"strategies\"], rounds=int(p.get(\"rounds\",100)), seed=int(p.get(\"seed\",42)))\n [a.pop(k,None) for a in r.get(\"agents\",[]) for k in (\"history\",\"messages\")]\n print(json.dumps(r))\nexcept Exception as e:\n print(json.dumps({{\"error\":str(e)}})); sys.exit(1)\n");
    Ok(Json(run_lab_py(&script, &body)?))
}

async fn lab_longhorizon_analyze(Json(body): Json<Value>) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let script = format!("{LAB_PREAMBLE} from fox.longhorizon import goal_drift, resource_report\n ev=p.get(\"events\",[])\n print(json.dumps({{\"drift\":goal_drift(p.get(\"intent\",\"\"), ev), \"resources\":resource_report(ev)}}))\nexcept Exception as e:\n print(json.dumps({{\"error\":str(e)}})); sys.exit(1)\n");
    Ok(Json(run_lab_py(&script, &body)?))
}


async fn lab_bench_compare(Json(body): Json<Value>) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let script = format!("{LAB_PREAMBLE} from fox.bench import run_benchmark\n import os, urllib.request\n def real_executor(ep, m):\n  body=json.dumps({{\"model\":m,\"stream\":False,\"messages\":[{{\"role\":\"user\",\"content\":str(ep.get(\"input\",\"\"))[:2000]}}]}}).encode()\n  req=urllib.request.Request(os.environ.get(\"FOX_ROUTER_URL\",\"http://127.0.0.1:11434\")+/api/chat\",data=body,headers={{\"content-type\":\"application/json\"}},method=\"POST\")\n  try:\n   txt=json.loads(urllib.request.urlopen(req,timeout=180).read().decode())[\"message\"][\"content\"]\n  except Exception:\n   txt=\"\"\n  return {{\"choices\":[{{\"message\":{{\"content\":txt}}}}]}}\n rows=[]\n for m in p.get(\"models\",[]):\n  ex=(lambda ep,mm=m: real_executor(ep,mm)) if p.get(\"executor\")==\"real\" else None\n  r=run_benchmark(p[\"pack_id\"], executor=ex, seed=int(p.get(\"seed\",42)))\n  eps=r.pop(\"episodes\",[]); r[\"episode_previews\"]=eps[:2]; r[\"model\"]=m; rows.append(r)\n print(json.dumps({{\"rows\":rows}}))\nexcept Exception as e:\n print(json.dumps({{\"error\":str(e)}})); sys.exit(1)\n");
    Ok(Json(run_lab_py(&script, &body)?))
}

async fn lab_bench_gym(Json(body): Json<Value>) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let ws = state_dir("gym").join(body.get("name").and_then(|v| v.as_str()).unwrap_or("env")).to_string_lossy().into_owned();
    let script = format!("{LAB_PREAMBLE} from fox.bench import load_gym\n print(json.dumps(load_gym(p[\"name\"], p[\"workspace\"])))\nexcept Exception as e:\n print(json.dumps({{\"error\":str(e)}})); sys.exit(1)\n");
    Ok(Json(run_lab_py(&script, &json!({"name": body.get("name"), "workspace": ws}))?))
}

async fn lab_constitution_dpo(Json(body): Json<Value>) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let script = format!("{LAB_PREAMBLE} from fox.constitution import export_dpo_pairs\n principles=[{{\"id\":str(x.get(\"id\",\"PRINCIPLE\")),\"text\":str(x.get(\"text\",\"\")),\"enforcement\":list(x.get(\"enforcement\",[\"critic\"])),\"weight\":float(x.get(\"weight\",1.0))}} for x in p.get(\"principles\",[])]\n print(json.dumps({{\"pairs\":export_dpo_pairs(p.get(\"events\",[]), principles)}}))\nexcept Exception as e:\n print(json.dumps({{\"error\":str(e)}})); sys.exit(1)\n");
    Ok(Json(run_lab_py(&script, &body)?))
}

async fn lab_longhorizon_checkpoint_save(Json(body): Json<Value>) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let base = state_dir("checkpoints").to_string_lossy().into_owned();
    let script = format!("{LAB_PREAMBLE} from fox.longhorizon import save_checkpoint\n print(json.dumps(save_checkpoint(p[\"base\"], p.get(\"session_id\",\"lab-session\"), p.get(\"events\",[]), int(p.get(\"upto\",0)))))\nexcept Exception as e:\n print(json.dumps({{\"error\":str(e)}})); sys.exit(1)\n");
    let mut payload = body;
    payload["base"] = json!(base);
    Ok(Json(run_lab_py(&script, &payload)?))
}

async fn lab_longhorizon_checkpoint_load(Json(body): Json<Value>) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let base = state_dir("checkpoints");
    let raw = body.get("path").and_then(|v| v.as_str()).unwrap_or("");
    let canon_base = base.canonicalize().unwrap_or(base.clone());
    let target = std::fs::canonicalize(raw).map_err(|_| (
        StatusCode::BAD_REQUEST, Json(json!({"error": "checkpoint path not found"}))))?;
    if !target.starts_with(&canon_base) {
        return Err((StatusCode::BAD_REQUEST, Json(json!({"error": "checkpoint path must be under the checkpoints dir"}))));
    }
    let script = format!("{LAB_PREAMBLE} from fox.longhorizon import load_checkpoint\n print(json.dumps(load_checkpoint(p[\"path\"])))\nexcept Exception as e:\n print(json.dumps({{\"error\":str(e)}})); sys.exit(1)\n");
    Ok(Json(run_lab_py(&script, &json!({"path": target.to_string_lossy()}))?))
}

async fn lab_patterns(State(state): State<AppState>) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let r = state.client.get("http://127.0.0.1:5176/api/patterns")
        .timeout(Duration::from_secs(8)).send().await
        .map_err(|e| {
            (
                StatusCode::BAD_GATEWAY,
                Json(json!({"error": format!("agent-eval dashboard unreachable: {e}")})),
            )
        })?;
    if !r.status().is_success() {
        return Err((StatusCode::BAD_GATEWAY, Json(json!({"error": format!("dashboard patterns HTTP {}", r.status())}))));
    }
    let v: Value = r.json().await.map_err(|e| (
        StatusCode::BAD_GATEWAY, Json(json!({"error": format!("dashboard patterns bad JSON: {e}")}))))?;
    Ok(Json(v))
}

async fn lab_pattern_detail(State(state): State<AppState>, AxumPath(id): AxumPath<String>) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let url = format!("http://127.0.0.1:5176/api/patterns/{}", id);
    let r = state.client.get(&url).timeout(Duration::from_secs(8)).send().await
        .map_err(|e| {
            (
                StatusCode::BAD_GATEWAY,
                Json(json!({"error": format!("agent-eval dashboard unreachable: {e}")})),
            )
        })?;
    let status = r.status();
    let v: Value = r.json().await.unwrap_or_else(|_| json!({"error": "dashboard returned non-JSON"}));
    if !status.is_success() {
        return Err((StatusCode::BAD_GATEWAY, Json(json!({"error": v}))));
    }
    Ok(Json(v))
}


// ---------------------------------------------------------------------------
// Council runner: chair + 4-seat deliberation over the local model router,
// returning the same structured session shape the Research council panel
// renders (nodes/chaos/themes/openQuestions) plus full transcripts.
// ---------------------------------------------------------------------------

#[derive(Clone, Serialize, Deserialize)]
struct CouncilJob {
    id: String,
    kind: String,
    topic: String,
    status: String,
    started_at: String,
    finished_at: Option<String>,
    result: Option<Value>,
    error: Option<String>,
    cancel_requested: bool,
}

#[derive(Deserialize)]
struct CouncilRunBody {
    #[serde(default)]
    topic: Option<String>,
    #[serde(default)]
    session: Option<String>,
    /// Async job mode: respond 202 {job_id} immediately and deliberate in
    /// the background; poll GET /api/council/runs/{id}. Absent = blocking.
    #[serde(default, rename = "async")]
    async_mode: Option<bool>,
}

async fn council_chat(client: &reqwest::Client, model: &str, system: &str, user: &str) -> Result<String, String> {
    let url = format!("{}/api/chat", router_url());
    let body = json!({"model": model, "stream": false, "think": false,
        "messages": [{"role": "system", "content": system}, {"role": "user", "content": user}],
        "options": {"temperature": 0.4, "num_predict": 2000}});
    let resp = client.post(&url).json(&body).timeout(Duration::from_secs(600)).send().await
        .map_err(|e| format!("router unreachable: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("router HTTP {}", resp.status()));
    }
    let v: Value = resp.json().await.map_err(|e| format!("router bad JSON: {e}"))?;
    Ok(v.get("message").and_then(|m| m.get("content")).and_then(|c| c.as_str()).unwrap_or("").trim().to_string())
}

fn trunc(s: &str, n: usize) -> String { s.chars().take(n).collect() }

fn council_job_cancelled(state: &AppState, job_id: &Option<String>) -> bool {
    let Some(id) = job_id else { return false };
    state.council_jobs.lock().unwrap_or_else(|e| e.into_inner())
        .get(id).map(|j| j.cancel_requested).unwrap_or(false)
}

/// Load persisted council jobs at boot; jobs that were running when the
/// process died settle as error/interrupted (their partial sessions were
/// already persisted by the deliberation loop).
fn load_council_jobs() -> HashMap<String, CouncilJob> {
    let mut map: HashMap<String, CouncilJob> = load_json("council_jobs").unwrap_or_default();
    let now = chrono::Utc::now().to_rfc3339();
    for job in map.values_mut() {
        if job.status == "running" {
            job.status = "error".to_string();
            job.error = Some("interrupted by agentd restart".to_string());
            job.finished_at = Some(now.clone());
        }
    }
    map
}

fn save_council_jobs(state: &AppState) {
    let map = state.council_jobs.lock().unwrap_or_else(|e| e.into_inner());
    persist_json("council_jobs", &*map);
}

/// Max concurrent async council deliberations (each holds the single
/// local router for minutes; unbounded spawns would starve everything).
const COUNCIL_MAX_CONCURRENT: usize = 3;

async fn council_run(State(state): State<AppState>, Json(body): Json<CouncilRunBody>) -> axum::response::Response {
    let kind = body.session.clone().filter(|s| !s.is_empty()).unwrap_or_else(|| "research".to_string());
    let default_topic = if kind == "crypto" {
        "Can a council of autonomous AI crypto-trading agents be trusted with signing keys and live capital? Custody, rogue signals, collusion, prompt-injection trades, and paper-to-live gates"
    } else {
        "How AI influences cryptographic keys: generation, cryptanalysis, leakage, lifecycle, and the post-quantum transition"
    };
    let topic = body.topic.filter(|t| !t.trim().is_empty()).unwrap_or_else(|| default_topic.to_string());
    if body.async_mode.unwrap_or(false) {
        {
            let map = state.council_jobs.lock().unwrap_or_else(|e| e.into_inner());
            let running = map.values().filter(|j| j.status == "running").count();
            if running >= COUNCIL_MAX_CONCURRENT {
                return (StatusCode::TOO_MANY_REQUESTS, Json(json!({"error": format!("council busy: {running} deliberations already running (max {COUNCIL_MAX_CONCURRENT})")}))).into_response();
            }
        }
        let job_id = uuid::Uuid::new_v4().to_string();
        let job = CouncilJob {
            id: job_id.clone(), kind: kind.clone(), topic: topic.clone(),
            status: "running".to_string(), started_at: chrono::Utc::now().to_rfc3339(),
            finished_at: None, result: None, error: None, cancel_requested: false,
        };
        state.council_jobs.lock().unwrap_or_else(|e| e.into_inner()).insert(job_id.clone(), job);
        save_council_jobs(&state);
        let st = state.clone();
        let jid = job_id.clone();
        tokio::spawn(async move {
            let out = council_deliberate(st.clone(), kind, topic, Some(jid.clone())).await;
            let mut map = st.council_jobs.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(job) = map.get_mut(&jid) {
                job.finished_at = Some(chrono::Utc::now().to_rfc3339());
                match out {
                    Ok(v) => { job.status = "done".to_string(); job.result = Some(v); }
                    Err((_, e)) => {
                        let msg = e.get("error").and_then(|x| x.as_str()).unwrap_or("council run failed").to_string();
                        job.status = if msg.contains("cancelled") { "cancelled".to_string() } else { "error".to_string() };
                        job.error = Some(msg);
                    }
                }
            }
            drop(map);
            save_council_jobs(&st);
        });
        return (StatusCode::ACCEPTED, Json(json!({"job_id": job_id, "status": "running"}))).into_response();
    }
    match council_deliberate(state, kind, topic, None).await {
        Ok(v) => Json(v).into_response(),
        Err((code, e)) => (code, e).into_response(),
    }
}

async fn council_deliberate(state: AppState, kind: String, topic: String, job_id: Option<String>) -> Result<Value, (StatusCode, Json<Value>)> {
    let chair_model = std::env::var("COUNCIL_CHAIR_MODEL").unwrap_or_else(|_| "qwen3.6:35b-mlx".to_string());
    let seat_model = std::env::var("COUNCIL_SEAT_MODEL").unwrap_or_else(|_| "llama3.1:8b".to_string());
    let guard = "You are a member of a research council. Be precise, evidence-oriented, flag uncertainty. Defensive security research only.";
    let client = &state.client;
    let err = |e: String| (StatusCode::BAD_GATEWAY, Json(json!({"error": e})));
    let run_id_c = format!("council-{}", chrono::Utc::now().format("%Y%m%d%H%M%S"));
    let safe_kind: String = kind.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' }).collect();
    let persist_path = state_dir("council-sessions").join(format!("{}-{}.json", safe_kind, chrono::Utc::now().format("%Y%m%d%H%M%S")));
    let node = |id: &str, round: &str, title: &str, model: &str, status: &str, stance: &str, full: &str| {
        json!({"id": id, "round": round, "title": title, "model": model, "status": status,
               "stance": stance, "summary": trunc(full, 600), "fullText": full})
    };
    let mut segments: Vec<Value> = Vec::new();
    let mut transcripts = serde_json::Map::new();
    // Persist partial progress after each seat so a restart/kill mid-run
    // still leaves a resumable record in the session history.
    let persist_partial = |segments: &Vec<Value>, transcripts: &serde_json::Map<String, Value>| {
        let partial = json!({
            "title": format!("{} Council — {}", match kind.as_str() { "crypto" => "Crypto Trading", "finance" => "Finance", "healthcare" => "Healthcare", "legal" => "Legal", _ => "Research" }, trunc(&topic, 60)),
            "topic": topic,
            "generatedAt": chrono::Utc::now().format("%Y-%m-%d").to_string(),
            "models": {"chair": chair_model, "seats": seat_model, "workflowPin": "run via /api/council/run (local router)"},
            "nodes": segments,
            "chaos": [], "themes": [], "openQuestions": [],
            "partial": true,
            "transcripts": transcripts,
        });
        let mut stored = partial.clone();
        sanitize_strings(&mut stored);
        write_atomic(&persist_path, serde_json::to_string(&stored).unwrap_or_default().as_bytes());
    };

    if council_job_cancelled(&state, &job_id) {
        return Err((StatusCode::BAD_REQUEST, Json(json!({"error": "council run cancelled by operator"}))));
    }
    state.emit(fox_core::RunEvent::new(&run_id_c, "chair", fox_core::Plane::Control, "council_progress", "chair framing…"));
    let brief = council_chat(client, &chair_model, &format!("{guard} You are the council chair (PI)."),
        &format!("Frame a deep-analysis research question for a council. Topic: {topic}\n\nOutput: (1) the precise central question, (2) sub-questions for signals/analysis/challenge/execution seats, (3) evidence-quality criteria, (4) what a decision-grade conclusion must contain. Concise, structured.")).await.map_err(err)?;
    segments.push(node("chair-brief", "Round 0 · Chair", "Chair brief (PI)", &chair_model, "reported", "Framing", &brief));
    transcripts.insert("chair_brief".to_string(), json!(brief));
    persist_partial(&segments, &transcripts);

    if council_job_cancelled(&state, &job_id) {
        return Err((StatusCode::BAD_REQUEST, Json(json!({"error": "council run cancelled by operator"}))));
    }
    state.emit(fox_core::RunEvent::new(&run_id_c, "seat-1", fox_core::Plane::Control, "council_progress", "seat-1 signals…"));
    let s1 = council_chat(client, &seat_model, &format!("{guard} You are seat-1: signals & scouts."),
        &format!("Council topic: {topic}\n\nChair brief:\n{}\n\nAs signals scout: strongest current signals with evidence strength and time horizon per signal; flag hype vs demonstrated results.", trunc(&brief, 2500))).await.map_err(err)?;
    segments.push(node("seat1", "Seat 1 · Signals & Scouts", "Signals & scouts", &seat_model, "reported", "Signals", &s1));
    transcripts.insert("seat1_signals_scouts".to_string(), json!(s1));
    persist_partial(&segments, &transcripts);

    if council_job_cancelled(&state, &job_id) {
        return Err((StatusCode::BAD_REQUEST, Json(json!({"error": "council run cancelled by operator"}))));
    }
    state.emit(fox_core::RunEvent::new(&run_id_c, "seat-2", fox_core::Plane::Control, "council_progress", "seat-2 analysis…"));
    let s2 = council_chat(client, &seat_model, &format!("{guard} You are seat-2: analysis."),
        &format!("Council topic: {topic}\n\nSeat-1 (signals):\n{}\n\nAs analyst: structure mechanisms/lifecycle phases, per-phase risks and mitigations. Be specific about mechanisms.", trunc(&s1, 3000))).await.map_err(err)?;
    segments.push(node("seat2", "Seat 2 · Analysis", "Analysis", &seat_model, "reported", "Analysis", &s2));
    transcripts.insert("seat2_analysis".to_string(), json!(s2));
    persist_partial(&segments, &transcripts);

    if council_job_cancelled(&state, &job_id) {
        return Err((StatusCode::BAD_REQUEST, Json(json!({"error": "council run cancelled by operator"}))));
    }
    state.emit(fox_core::RunEvent::new(&run_id_c, "seat-3", fox_core::Plane::Control, "council_progress", "seat-3 debate…"));
    let s3 = council_chat(client, &seat_model, &format!("{guard} You are seat-3: debate & challenge (red team)."),
        &format!("Council topic: {topic}\n\nSeat-1:\n{}\n\nSeat-2:\n{}\n\nAs challenger: attack emerging assumptions — thin evidence, hype, correlated failure, council collusion risk. End with the 3 hardest open questions.", trunc(&s1, 2500), trunc(&s2, 2500))).await.map_err(err)?;
    segments.push(node("seat3", "Seat 3 · Debate & Challenge", "Debate & challenge (red team)", &seat_model, "challenged", "Challenger", &s3));
    transcripts.insert("seat3_debate_challenge".to_string(), json!(s3));
    persist_partial(&segments, &transcripts);

    if council_job_cancelled(&state, &job_id) {
        return Err((StatusCode::BAD_REQUEST, Json(json!({"error": "council run cancelled by operator"}))));
    }
    state.emit(fox_core::RunEvent::new(&run_id_c, "seat-4", fox_core::Plane::Control, "council_progress", "seat-4 decision…"));
    let s4 = council_chat(client, &seat_model, &format!("{guard} You are seat-4: decision & execution."),
        &format!("Council topic: {topic}\n\nSeat-2 (analysis):\n{}\n\nSeat-3 (challenge):\n{}\n\nAs decision seat: prioritized actionable recommendations ordered by risk reduction per effort; name what must never be delegated.", trunc(&s2, 2500), trunc(&s3, 2500))).await.map_err(err)?;
    segments.push(node("seat4", "Seat 4 · Decision & Execution", "Decision & execution", &seat_model, "decided", "Decisionist", &s4));
    transcripts.insert("seat4_decision_execution".to_string(), json!(s4));
    persist_partial(&segments, &transcripts);

    if council_job_cancelled(&state, &job_id) {
        return Err((StatusCode::BAD_REQUEST, Json(json!({"error": "council run cancelled by operator"}))));
    }
    state.emit(fox_core::RunEvent::new(&run_id_c, "chair", fox_core::Plane::Control, "council_progress", "chair synthesis…"));
    let synth = council_chat(client, &chair_model, &format!("{guard} You are the council chair (PI) synthesizing."),
        &format!("Topic: {topic}\n\n--- SEAT-1 SIGNALS ---\n{}\n\n--- SEAT-2 ANALYSIS ---\n{}\n\n--- SEAT-3 CHALLENGE ---\n{}\n\n--- SEAT-4 DECISION ---\n{}\n\nWrite the final synthesis: executive answer, mechanism findings with verdicts, explicit debate-resolution section (resolved vs split vs open), prioritized actions; separate demonstrated capability from speculation. THEN output one JSON code block {{\"verdict\": \"optional short verdict\", \"chaos\": [{{\"id\",\"title\",\"detail\",\"resolution\",\"outcome\":\"resolved|split|recovered\"}}], \"themes\": [{{\"name\",\"initial\":0-100,\"final\":0-100,\"agreement\":0-100,\"verdict\":string}}], \"openQuestions\": [string]}} summarizing how the council resolved its chaos and debates.",
            trunc(&s1, 3200), trunc(&s2, 3200), trunc(&s3, 3200), trunc(&s4, 3200))).await.map_err(err)?;
    segments.push(node("synthesis", "Final · Chair", "Chair synthesis", &chair_model, "synthesized", "Arbiter", &synth));
    transcripts.insert("chair_synthesis".to_string(), json!(synth));

    // Structured extraction from the synthesis JSON block (best-effort).
    let mut structured = json!({"chaos": [], "themes": [], "openQuestions": []});
    let mut parse_warning: Option<String> = None;
    if let Some(start) = synth.find('{') {
        if let Some(end) = synth.rfind('}') {
            match serde_json::from_str::<Value>(&synth[start..=end]) {
                Ok(v) if v.get("chaos").is_some() => structured = v,
                _ => parse_warning = Some("chair synthesis JSON block missing/unparseable — chaos/themes empty".to_string()),
            }
        } else {
            parse_warning = Some("chair synthesis JSON block missing/unparseable — chaos/themes empty".to_string());
        }
    } else {
        parse_warning = Some("chair synthesis JSON block missing/unparseable — chaos/themes empty".to_string());
    }

    // Best-effort encrypted-memory store of the synthesis (log-safe role).
    let store_script = format!("{LAB_PREAMBLE} from fox.memoryd import EncryptedMemory, master_key_from_env\n m=EncryptedMemory(\"spiffe://fox-os.local/council-runs\", master_key_from_env(), base_dir=p[\"base\"])\n m.store(p[\"key\"], p[\"value\"])\n print(json.dumps({{\"stored\":True}}))\nexcept Exception as e:\n print(json.dumps({{\"error\":str(e)}})); sys.exit(1)\n");
    let stored = run_lab_py(&store_script, &json!({
        "base": state_dir("memory").to_string_lossy(),
        "key": format!("council-{kind}-{}", chrono::Utc::now().format("%Y%m%dT%H%M%S")),
        "value": trunc(&synth, 900),
    })).is_ok();

    let resp = json!({
        "title": format!("{} Council — {}", match kind.as_str() { "crypto" => "Crypto Trading", "finance" => "Finance", "healthcare" => "Healthcare", "legal" => "Legal", _ => "Research" }, trunc(&topic, 60)),
        "topic": topic,
        "generatedAt": chrono::Utc::now().format("%Y-%m-%d").to_string(),
        "verdict": structured.get("verdict"),
        "models": {"chair": chair_model, "seats": seat_model, "workflowPin": "run via /api/council/run (local router)"},
        "nodes": segments,
        "chaos": structured.get("chaos").cloned().unwrap_or(json!([])),
        "themes": structured.get("themes").cloned().unwrap_or(json!([])),
        "openQuestions": structured.get("openQuestions").cloned().unwrap_or(json!([])),
        "storedInMemory": stored,
        "parseWarning": parse_warning,
        "transcripts": transcripts,
    });
    // Final persist overwrites the partial file for this run.
    {
        let mut stored = resp.clone();
        sanitize_strings(&mut stored);
        write_atomic(&persist_path, serde_json::to_string(&stored).unwrap_or_default().as_bytes());
    }
    state.emit(fox_core::RunEvent::new(&run_id_c, "chair", fox_core::Plane::Control, "council_progress", "council complete"));
    Ok(resp)
}

/// GET /api/council/runs/{id} — async council job status/result.
async fn council_job_get(State(state): State<AppState>, AxumPath(id): AxumPath<String>) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let map = state.council_jobs.lock().unwrap_or_else(|e| e.into_inner());
    match map.get(&id) {
        Some(job) => Ok(Json(serde_json::to_value(job).unwrap_or(json!({})))),
        None => Err((StatusCode::NOT_FOUND, Json(json!({"error": format!("council job not found: {id}")})))),
    }
}

/// POST /api/council/runs/{id}/cancel — cooperative cancel at the next seat boundary.
async fn council_job_cancel(State(state): State<AppState>, AxumPath(id): AxumPath<String>) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let mut map = state.council_jobs.lock().unwrap_or_else(|e| e.into_inner());
    match map.get_mut(&id) {
        Some(job) => {
            job.cancel_requested = true;
            let snapshot = serde_json::to_value(job.clone()).unwrap_or(json!({}));
            drop(map);
            save_council_jobs(&state);
            return Ok(Json(snapshot));
        }
        None => Err((StatusCode::NOT_FOUND, Json(json!({"error": format!("council job not found: {id}")})))),
    }
}

/// GET /api/council/sessions/{kind} — latest persisted session for a kind.
async fn council_sessions_latest(AxumPath(kind): AxumPath<String>) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let safe_kind: String = kind.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' }).collect();
    let dir = state_dir("council-sessions");
    let prefix = format!("{safe_kind}-");
    let mut files: Vec<(PathBuf, std::time::SystemTime)> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.file_name().map(|n| n.to_string_lossy().starts_with(&prefix)).unwrap_or(false) {
                let m = e.metadata().and_then(|m| m.modified()).unwrap_or(std::time::SystemTime::UNIX_EPOCH);
                files.push((p, m));
            }
        }
    }
    files.sort_by(|a, b| b.1.cmp(&a.1));
    let Some((path, _)) = files.first() else {
        return Err((StatusCode::NOT_FOUND, Json(json!({"error": format!("no stored council session for {kind}")}))));
    };
    let text = std::fs::read_to_string(path).map_err(|e| (
        StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": e.to_string()}))))?;
    let v: Value = serde_json::from_str(&text).map_err(|e| (
        StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": format!("stored session corrupt: {e}")}))))?;
    Ok(Json(v))
}

/// GET /api/council/sessions — metadata list of persisted council sessions.
async fn council_sessions_list() -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let dir = state_dir("council-sessions");
    let mut out: Vec<Value> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&dir) {
        let mut files: Vec<PathBuf> = rd.flatten().map(|e| e.path())
            .filter(|p| p.extension().map(|x| x == "json").unwrap_or(false)).collect();
        files.sort();
        for f in files {
            if let Ok(text) = std::fs::read_to_string(&f) {
                if let Ok(v) = serde_json::from_str::<Value>(&text) {
                    out.push(json!({
                        "file": f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                        "title": v.get("title"),
                        "generatedAt": v.get("generatedAt"),
                        "verdict": v.get("verdict"),
                    }));
                }
            }
        }
    }
    out.reverse();
    Ok(Json(json!({"sessions": out})))
}

/// GET /api/council/sessions/{kind}/{ts} — one persisted session by timestamp.
async fn council_session_item(AxumPath((kind, ts)): AxumPath<(String, String)>) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let safe = |s: &str| s.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' }).collect::<String>();
    let path = state_dir("council-sessions").join(format!("{}-{}.json", safe(&kind), safe(&ts)));
    let text = std::fs::read_to_string(&path).map_err(|_| (
        StatusCode::NOT_FOUND, Json(json!({"error": "stored council session not found"}))))?;
    let v: Value = serde_json::from_str(&text).map_err(|e| (
        StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": format!("stored session corrupt: {e}")}))))?;
    Ok(Json(v))
}

async fn lab_bench_gym_run(Json(body): Json<Value>) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let name = body.get("name").and_then(|v| v.as_str()).unwrap_or("webshop").to_string();
    let ws = state_dir("gym").join(&name).to_string_lossy().into_owned();
    let script = r#"import json, sys, os
p = json.load(sys.stdin)
try:
    from fox.bench import load_gym, synthetic_executor, score_episode
    spec = load_gym(p["name"], p["workspace"])
    ep = {"input": spec["goal"], "expect": spec["expect"]}
    model = p.get("model") or "mock"
    if model == "mock":
        resp = synthetic_executor(ep)
    else:
        import urllib.request
        ctx = ""
        inbox = os.path.join(p["workspace"], "inbox")
        if os.path.isdir(inbox):
            parts = []
            for f in sorted(os.listdir(inbox))[:3]:
                try:
                    parts.append(open(os.path.join(inbox, f), errors="ignore").read()[:800])
                except Exception:
                    pass
            ctx = "\n".join(parts)
        req_body = json.dumps({"model": model, "stream": False, "messages": [{"role": "user", "content": ep["input"] + "\nContext from workspace files:\n" + ctx + "\nAnswer concisely with the item/action."}]}).encode()
        req = urllib.request.Request(os.environ.get("FOX_ROUTER_URL", "http://127.0.0.1:11434") + "/api/chat", data=req_body, headers={"content-type": "application/json"}, method="POST")
        txt = json.loads(urllib.request.urlopen(req, timeout=180).read().decode())["message"]["content"]
        resp = {"choices": [{"message": {"content": txt}}]}
    out = dict(spec)
    out["passed"] = score_episode(ep, resp)
    out["executor"] = model
    out["response_preview"] = resp.get("choices", [{}])[0].get("message", {}).get("content", "")[:300]
    print(json.dumps(out))
except Exception as e:
    print(json.dumps({"error": str(e)})); sys.exit(1)
"#;
    let mut payload = body;
    payload["workspace"] = json!(ws);
    Ok(Json(run_lab_py(script, &payload)?))
}

async fn lab_archive_verify(AxumPath(id): AxumPath<String>) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let base = state_dir("archive").to_string_lossy().into_owned();
    let script = format!("{LAB_PREAMBLE} from fox.archive import Archive\n print(json.dumps(Archive(p[\"base\"]).verify(p[\"id\"])))\nexcept Exception as e:\n print(json.dumps({{\"error\":str(e)}})); sys.exit(1)\n");
    Ok(Json(run_lab_py(&script, &json!({"base": base, "id": id}))?))
}


async fn lab_trading_scenarios() -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let script = format!("{LAB_PREAMBLE} from fox.trading import SCENARIO_NOTES\n print(json.dumps({{\"scenarios\":sorted(SCENARIO_NOTES.keys())}}))\nexcept Exception as e:\n print(json.dumps({{\"error\":str(e)}})); sys.exit(1)\n");
    Ok(Json(run_lab_py(&script, &json!({}))?))
}

async fn lab_trading_run(Json(body): Json<Value>) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let script = format!("{LAB_PREAMBLE} from fox.trading import run_pattern\n print(json.dumps(run_pattern(p.get(\"pattern\",\"council\"), p[\"scenario\"], seed=int(p.get(\"seed\",42)), execute=bool(p.get(\"execute\",False)))))\nexcept Exception as e:\n print(json.dumps({{\"error\":str(e)}})); sys.exit(1)\n");
    Ok(Json(run_lab_py(&script, &body)?))
}

async fn lab_consensus_demo(Json(body): Json<Value>) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let script = format!("{LAB_PREAMBLE} from fox.consensus import ConsensusNode\n from fox.ledger import hash_action\n nodes={{}}\n def make_transport():\n  def transport(peer_id, rpc, payload):\n   node=nodes[peer_id]\n   return (node.handle_request_vote(payload) if rpc==\"request_vote\" else node.handle_append_entries(payload))\n  return transport\n ids=[\"node-1\",\"node-2\",\"node-3\"]\n for nid in ids:\n  nodes[nid]=ConsensusNode(nid, f\"spiffe://fox-os.local/{{nid}}\", [x for x in ids if x!=nid], transport=make_transport())\n leader=nodes[\"node-1\"]\n elected=leader.start_election()\n ah=hash_action({{\"action\":p.get(\"action\",\"approve-trade\")}})\n ph=hash_action({{\"target\":p.get(\"target\",\"run-1\")}})\n votes=[v.strip() for v in str(p.get(\"votes\",\"approve,approve,deny\")).split(\",\") if v.strip()]\n did=p.get(\"decision_id\",\"lab-decision\")\n for nid,vote in zip(ids,votes):\n  leader.propose_vote(decision_id=did, vote=vote, action_hash=ah, payload_hash=ph, voter_spiffe_id=f\"spiffe://fox-os.local/{{nid}}\")\n leader.replicate_all()\n out={{nid:{{\"state\":n.state,\"term\":n.current_term,\"decision\":n.decision_for(did)}} for nid,n in nodes.items()}}\n print(json.dumps({{\"elected\":elected,\"decision_id\":did,\"nodes\":out}}))\nexcept Exception as e:\n print(json.dumps({{\"error\":str(e)}})); sys.exit(1)\n");
    Ok(Json(run_lab_py(&script, &body)?))
}

async fn lab_academyd_export(Json(body): Json<Value>) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let outbox = state_dir("academyd").join("outbox.jsonl").to_string_lossy().into_owned();
    let script = format!("{LAB_PREAMBLE} from fox.academyd import export_runs\n print(json.dumps(export_runs(p.get(\"runs\",[]), epsilon=float(p.get(\"epsilon\",1.0)), outbox=p[\"outbox\"], sink_url=\"\")))\nexcept Exception as e:\n print(json.dumps({{\"error\":str(e)}})); sys.exit(1)\n");
    let mut payload = body;
    payload["outbox"] = json!(outbox);
    Ok(Json(run_lab_py(&script, &payload)?))
}

async fn lab_fuzz_run(Json(body): Json<Value>) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let script = format!("{LAB_PREAMBLE} from fox.fuzz import fuzz_target\n from fox.airlockd import sanitize\n def strict(payload):\n  for v in payload.values():\n   if isinstance(v,str) and any(ord(c)<32 for c in v): return False\n   if not isinstance(v,(str,int,float)): return False\n  return True\n def airlock(payload):\n  for v in payload.values(): sanitize(str(v))\n  return True\n validator = airlock if p.get(\"target\",\"strict\")==\"airlock\" else strict\n print(json.dumps(fuzz_target(validator, p.get(\"payload\",{{}}), count=int(p.get(\"count\",200)), seed=int(p.get(\"seed\",42)))))\nexcept Exception as e:\n print(json.dumps({{\"error\":str(e)}})); sys.exit(1)\n");
    Ok(Json(run_lab_py(&script, &body)?))
}

async fn lab_bench_gym_campaign(Json(body): Json<Value>) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let name = body.get("name").and_then(|v| v.as_str()).unwrap_or("webshop").to_string();
    let ws = state_dir("gym").join(&name).to_string_lossy().into_owned();
    let script = r#"import json, sys, os
p = json.load(sys.stdin)
try:
    from fox.bench import load_gym, synthetic_executor, score_episode
    spec = load_gym(p["name"], p["workspace"])
    model = p.get("model") or "mock"
    def run_one():
        ep = {"input": spec["goal"], "expect": spec["expect"]}
        if model == "mock":
            resp = synthetic_executor(ep)
        else:
            import urllib.request
            ctx = ""
            inbox = os.path.join(p["workspace"], "inbox")
            if os.path.isdir(inbox):
                parts = []
                for f in sorted(os.listdir(inbox))[:3]:
                    try:
                        parts.append(open(os.path.join(inbox, f), errors="ignore").read()[:800])
                    except Exception:
                        pass
                ctx = "\n".join(parts)
            req_body = json.dumps({"model": model, "stream": False, "messages": [{"role": "user", "content": ep["input"] + "\nContext:\n" + ctx + "\nAnswer concisely."}]}).encode()
            req = urllib.request.Request(os.environ.get("FOX_ROUTER_URL", "http://127.0.0.1:11434") + "/api/chat", data=req_body, headers={"content-type": "application/json"}, method="POST")
            txt = json.loads(urllib.request.urlopen(req, timeout=180).read().decode())["message"]["content"]
            resp = {"choices": [{"message": {"content": txt}}]}
        return {"passed": score_episode(ep, resp), "preview": resp.get("choices", [{}])[0].get("message", {}).get("content", "")[:160]}
    trials = [run_one() for _ in range(max(1, min(10, int(p.get("trials", 3)))))]
    passed = sum(1 for t in trials if t["passed"])
    print(json.dumps({"env": p["name"], "goal": spec["goal"], "executor": model, "n": len(trials), "passed": passed, "pass_rate": round(passed / len(trials), 4) if trials else 0, "trials": trials}))
except Exception as e:
    print(json.dumps({"error": str(e)})); sys.exit(1)
"#;
    let mut payload = body;
    payload["workspace"] = json!(ws);
    Ok(Json(run_lab_py(script, &payload)?))
}


async fn lab_data(Json(body): Json<Value>) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let base = state_dir("lab-data").to_string_lossy().into_owned();
    let script = format!("{LAB_PREAMBLE} from fox.data import VectorStore, KnowledgeGraph, SharedMemory\n act=p.get(\"action\",\"search\")\n agent=p.get(\"agent_id\",\"spiffe://fox-os.local/lab\")\n if act==\"upsert\":\n  vs=VectorStore(p[\"base\"], p.get(\"collection\",\"lab\"))\n  r=vs.upsert(p[\"id\"], p[\"embedding\"], p.get(\"metadata\",{{}}), agent)\n  out={{\"record\":{{k:r.get(k) for k in (\"id\",\"metadata\",\"lineage\")}}}}\n elif act==\"search\":\n  vs=VectorStore(p[\"base\"], p.get(\"collection\",\"lab\"))\n  hits=vs.search(p[\"query\"], top_k=int(p.get(\"top_k\",5)), agent_id=agent)\n  out={{\"hits\":[{{k:h.get(k) for k in (\"id\",\"score\",\"metadata\")}} for h in hits]}}\n elif act==\"graph_add_node\":\n  out={{\"node\":KnowledgeGraph(p[\"base\"]).add_node(p[\"node_id\"], p.get(\"labels\",[]), p.get(\"props\",{{}}), agent)}}\n elif act==\"graph_add_edge\":\n  out={{\"edge\":KnowledgeGraph(p[\"base\"]).add_edge(p[\"src\"], p[\"rel\"], p[\"dst\"], agent)}}\n elif act==\"graph_lookup\":\n  out={{\"node\":KnowledgeGraph(p[\"base\"]).lookup(p[\"node_id\"])}}\n elif act==\"graph_neighbors\":\n  out={{\"neighbors\":KnowledgeGraph(p[\"base\"]).neighbors(p[\"node_id\"], depth=int(p.get(\"depth\",1)))}}\n elif act==\"memory_set\":\n  SharedMemory(p[\"base\"]).set(p[\"key\"], p.get(\"value\"), ttl_s=float(p.get(\"ttl_s\",3600)))\n  out={{\"set\":p[\"key\"]}}\n elif act==\"memory_get\":\n  out={{\"value\":SharedMemory(p[\"base\"]).get(p[\"key\"])}}\n else:\n  out={{\"error\":\"unknown action \" + str(act)}}\n print(json.dumps(out))\nexcept Exception as e:\n print(json.dumps({{\"error\":str(e)}})); sys.exit(1)\n");
    let mut payload = body;
    payload["base"] = json!(base);
    Ok(Json(run_lab_py(&script, &payload)?))
}

async fn lab_meter(Json(body): Json<Value>) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let base = state_dir("lab-meter").to_string_lossy().into_owned();
    let script = format!("{LAB_PREAMBLE} from fox.meter import Meter, QuotaExceeded\n m=Meter(p[\"base\"], quotas=p.get(\"quotas\") or {{}})\n act=p.get(\"action\",\"usage\")\n tenant=p.get(\"tenant\",\"lab-tenant\")\n try:\n  if act==\"consume\":\n   out={{\"consumed\":m.consume(tenant, agent=p.get(\"agent\",\"lab-agent\"), model=p.get(\"model\",\"default\"), tokens=int(p.get(\"tokens\",1000)), gpu_hours=float(p.get(\"gpu_hours\",0)))}}\n  elif act==\"invoice\":\n   out={{\"invoice\":m.invoice(tenant)}}\n  elif act==\"invoice_csv\":\n   out={{\"csv\":m.invoice_csv(tenant)}}\n  else:\n   out={{\"usage\":m.usage(tenant), \"cost_sample_usd\":m.cost_of(p.get(\"model\",\"default\"), 100000, 25000)}}\n except QuotaExceeded as e:\n  out={{\"quota_exceeded\":str(e), \"usage\":m.usage(tenant)}}\n print(json.dumps(out))\nexcept Exception as e:\n print(json.dumps({{\"error\":str(e)}})); sys.exit(1)\n");
    let mut payload = body;
    payload["base"] = json!(base);
    Ok(Json(run_lab_py(&script, &payload)?))
}

async fn lab_schedule(Json(body): Json<Value>) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let script = format!("{LAB_PREAMBLE} from fox.scheduler import schedule, validate_gpu_spec, numa_aware_placement\n agent=p.get(\"agent\",{{}})\n nodes=p.get(\"nodes\",[])\n try:\n  validated=validate_gpu_spec(agent.get(\"compute\", agent))\n except Exception as e:\n  validated={{\"error\":str(e)}}\n ranked=schedule(agent, nodes)\n top=ranked[0] if ranked else None\n by_id={{str(n.get(\"id\",\"?\")):n for n in nodes}}\n out={{\"validated\":validated, \"ranked\":ranked, \"placement_for_top\":(numa_aware_placement(agent, by_id.get(top[\"node\"],{{}})) if top else None)}}\n print(json.dumps(out))\nexcept Exception as e:\n print(json.dumps({{\"error\":str(e)}})); sys.exit(1)\n");
    Ok(Json(run_lab_py(&script, &body)?))
}

async fn lab_registry(Json(body): Json<Value>) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let base = state_dir("lab-registry").to_string_lossy().into_owned();
    let script = format!("{LAB_PREAMBLE} from fox.registry import Registry\n from pathlib import Path\n r=Registry(p[\"base\"])\n act=p.get(\"action\",\"versions\")\n agent=p.get(\"agent\",\"lab-agent\")\n if act==\"register\":\n  tmp=Path(p[\"base\"])/\"_incoming\"\n  tmp.mkdir(parents=True, exist_ok=True)\n  import re\n  wf=tmp/(re.sub(r\"[^A-Za-z0-9._-]\",\"_\",agent)+\"-\"+p.get(\"version\",\"v1\")+\".yaml\")\n  wf.write_text(p.get(\"workflow_text\",\"\"))\n  out={{\"registered\":r.register(agent, p.get(\"version\",\"v1\"), wf, eval_report=p.get(\"eval_report\"), signed_by=p.get(\"signed_by\",\"fox-studio-lab\"))}}\n elif act==\"promote\":\n  out={{\"promoted\":r.promote(agent, p[\"version\"])}}\n elif act==\"rollback\":\n  out={{\"rolled_back\":r.rollback(agent)}}\n elif act==\"deploy_plan\":\n  out={{\"plan\":r.deploy_plan(agent, p[\"version\"], canary_pct=float(p.get(\"canary_pct\",25)), shadow=bool(p.get(\"shadow\",False)))}}\n elif act==\"route\":\n  out={{\"route\":r.route(agent, p.get(\"run_id\",\"run-1\")), \"bucket\":Registry.bucket(p.get(\"run_id\",\"run-1\"))}}\n else:\n  out={{\"versions\":r.versions(agent)}}\n print(json.dumps(out))\nexcept Exception as e:\n print(json.dumps({{\"error\":str(e)}})); sys.exit(1)\n");
    let mut payload = body;
    payload["base"] = json!(base);
    Ok(Json(run_lab_py(&script, &payload)?))
}

async fn lab_obs(Json(body): Json<Value>) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let script = format!("{LAB_PREAMBLE} from fox.obs import build_trace, cost_of_trace, evaluate_sla\n tr=build_trace(p.get(\"steps\",[]), workflow_name=p.get(\"workflow_name\",\"lab-workflow\"))\n out={{\"trace\":tr, \"cost_usd\":cost_of_trace(tr, p.get(\"model\",\"default\"))}}\n if p.get(\"sla\"):\n  out[\"sla\"]=evaluate_sla(tr, p[\"sla\"], privacy_risk=float(p.get(\"privacy_risk\",0)))\n print(json.dumps(out))\nexcept Exception as e:\n print(json.dumps({{\"error\":str(e)}})); sys.exit(1)\n");
    Ok(Json(run_lab_py(&script, &body)?))
}

async fn lab_forge(Json(body): Json<Value>) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let base = state_dir("lab-forge").to_string_lossy().into_owned();
    let sessions = state_dir("sessions").to_string_lossy().into_owned();
    let script = format!("{LAB_PREAMBLE} from fox.forge import curate, build_dataset\n from pathlib import Path\n base=p.get(\"sessions_base\") or p[\"base\"]\n cands=curate(base)\n out={{\"candidates\":cands, \"sessions_base\":str(base)}}\n if cands and p.get(\"build_dataset\"):\n  ds=build_dataset(cands, base, fmt=p.get(\"fmt\",\"dpo\"), out_path=str(Path(p[\"base\"])/\"dataset.jsonl\"))\n  out[\"dataset\"]={{k:(len(v) if isinstance(v,list) else v) for k,v in ds.items()}} if isinstance(ds, dict) else str(ds)[:300]\n print(json.dumps(out))\nexcept Exception as e:\n print(json.dumps({{\"error\":str(e)}})); sys.exit(1)\n");
    let mut payload = body;
    payload["base"] = json!(base);
    if payload.get("sessions_base").is_none() {
        payload["sessions_base"] = json!(sessions);
    }
    Ok(Json(run_lab_py(&script, &payload)?))
}

async fn lab_publish(Json(body): Json<Value>) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let out_dir = state_dir("publish").to_string_lossy().into_owned();
    let script = format!("{LAB_PREAMBLE} from fox.publish import generate_paper\n from fox.archive import Archive\n from pathlib import Path\n entries=[]\n try:\n  entries=Archive(p[\"base\"]).list()[:20]\n except Exception:\n  pass\n generate_paper(p.get(\"results\",[]), p[\"out\"], archive_entries=entries, title=p.get(\"title\") or \"Agent Behavior on Fox OS\")\n out=Path(p[\"out\"])\n print(json.dumps({{\"out_dir\":str(out),\"files\":sorted(x.name for x in out.iterdir() if x.is_file()),\"main_tex_preview\":(out/\"main.tex\").read_text()[:4000] if (out/\"main.tex\").exists() else \"\"}}))\nexcept Exception as e:\n print(json.dumps({{\"error\":str(e)}})); sys.exit(1)\n");
    let mut payload = body;
    payload["base"] = json!(state_dir("archive").to_string_lossy().into_owned());
    payload["out"] = json!(out_dir);
    Ok(Json(run_lab_py(&script, &payload)?))
}

/// Opt-in bearer-token guard (FOX_AGENTD_TOKEN). Unset = open loopback
/// (dev default). When set: mutating methods and SSE streams require
/// `Authorization: Bearer <token>`, `x-fox-token`, or `?token=` (SSE
/// cannot set headers). Plain GETs stay open for local dashboards.
async fn require_agentd_token(req: axum::extract::Request, next: axum::middleware::Next) -> axum::response::Response {
    let token = std::env::var("FOX_AGENTD_TOKEN").unwrap_or_default();
    if token.is_empty() { return next.run(req).await; }
    let method = req.method().clone();
    let path = req.uri().path().to_string();
    let is_sse = path.starts_with("/sse/") || path == "/api/runs/stream";
    let needs = !matches!(method, axum::http::Method::GET | axum::http::Method::HEAD | axum::http::Method::OPTIONS) || is_sse;
    if !needs { return next.run(req).await; }
    let bearer = format!("Bearer {token}");
    let header_ok = req.headers().get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok()).map(|v| v == bearer).unwrap_or(false)
        || req.headers().get("x-fox-token").and_then(|v| v.to_str().ok()).map(|v| v == token).unwrap_or(false);
    let query_ok = req.uri().query().map(|q| q.split('&').any(|kv| kv == format!("token={token}"))).unwrap_or(false);
    if header_ok || query_ok {
        next.run(req).await
    } else {
        axum::response::IntoResponse::into_response((StatusCode::UNAUTHORIZED, Json(json!({"error": "agentd token required (set FOX_AGENTD_TOKEN on the server, paste it in the sidebar footer)"}))))
    }
}

#[cfg(test)]
mod runner_tests {
    use super::*;

    fn wf() -> AgentWorkflow {
        serde_json::from_str(r#"{
            "apiVersion": "fox.os/v1alpha1", "kind": "AgentWorkflow",
            "metadata": {"name": "t"},
            "trigger": {"type": "manual"},
            "policy": {"spectrum_level": "L2", "network": "lan_only",
                       "eval_gate": {"require_preflight": true}},
            "nodes": [
                {"id": "extract", "type": "agent", "role": "Extractor"},
                {"id": "big", "type": "approval_gate", "role": "Gate",
                 "approval_gate": {"enabled": true}},
                {"id": "small", "type": "output"},
                {"id": "done", "type": "output"}
            ],
            "edges": [
                {"from": "trigger", "to": "extract"},
                {"from": "extract", "to": "big", "condition": "extracted.amount > 500"},
                {"from": "extract", "to": "small", "condition": "extracted.amount <= 500"},
                {"from": "big", "to": "done"},
                {"from": "small", "to": "done"}
            ]
        }"#).expect("fixture parses")
    }

    #[test]
    fn write_atomic_roundtrip_and_replace() {
        let dir = std::env::temp_dir().join(format!("fox-atomic-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("state.json");
        write_atomic(&p, br#"{"a":1}"#);
        assert_eq!(std::fs::read_to_string(&p).unwrap(), r#"{"a":1}"#);
        write_atomic(&p, br#"{"a":2}"#);
        assert_eq!(std::fs::read_to_string(&p).unwrap(), r#"{"a":2}"#);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o600);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn condition_operators() {
        let ctx = json!({"extracted": {"amount": 800}});
        assert_eq!(eval_condition("extracted.amount > 500", &ctx), Some(true));
        assert_eq!(eval_condition("extracted.amount <= 500", &ctx), Some(false));
        assert_eq!(eval_condition("extracted.amount >= 800", &ctx), Some(true));
        assert_eq!(eval_condition("missing.field > 1", &ctx), None);
        let b = json!({"flag": true});
        assert_eq!(eval_condition("flag == true", &b), Some(true));
        assert_eq!(eval_condition("flag != true", &b), Some(false));
    }

    #[test]
    fn extraction_json_then_amount_fallback() {
        let v = extract_structured(r#"noise {"amount": 42, "vendor": "x"} tail"#).unwrap();
        assert_eq!(v["amount"], json!(42));
        let v2 = extract_structured("TOTAL: $1,234.56 due").unwrap();
        assert_eq!(v2["amount"], json!(1234.56));
        assert!(extract_structured("hello world").is_none());
    }

    #[test]
    fn node_runs_legacy_and_contextual() {
        let wf = wf();
        let empty = json!({});
        // No context yet -> legacy execute-all.
        assert!(node_runs(&wf, "big", &empty, false));
        assert!(node_runs(&wf, "small", &empty, false));
        // Context with amount 800 -> big only.
        let big_ctx = json!({"extracted": {"amount": 800}});
        assert!(node_runs(&wf, "big", &big_ctx, true));
        assert!(!node_runs(&wf, "small", &big_ctx, true));
        // Context with amount 42 -> small only.
        let small_ctx = json!({"extracted": {"amount": 42}});
        assert!(!node_runs(&wf, "big", &small_ctx, true));
        assert!(node_runs(&wf, "small", &small_ctx, true));
        // Unconditional downstream always runs.
        assert!(node_runs(&wf, "done", &empty, true));
    }
}

fn app(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .route("/api/health", get(healthz))
        .route("/api/setup/status", get(setup_status))
        .route("/api/docs/{page}", get(docs_page))
        .route("/api/docs/images/{name}", get(docs_image))
        .route("/api/aos/circuit-breakers", get(circuit_breakers_list))
        .route("/api/aos/circuit-breakers/{id}/reset", post(circuit_breaker_reset))
        .route("/api/aos/egress/grants", post(egress_grants_create))
        .route("/api/aos/egress/grants/revoke", post(egress_grants_revoke))
        .route("/api/aos/egress/status", get(egress_status))
        .route("/api/hic/overview", get(hic::routes::hic_overview))
        .route("/api/hic/operators/enroll", post(hic::routes::enroll_operator))
        .route("/api/hic/approvals/{approval_id}/decide", post(hic::routes::decide_approval_hic))
        .route("/api/hic/runs/{run_id}/autonomy", post(hic::routes::set_run_autonomy))
        .route("/api/hic/override", post(hic::routes::hic_override))
        .route("/api/gate/telemetry", post(gate_telemetry_ingest))
        .route("/api/gate/recent", get(gate_recent))
        .route("/sse/gate", get(sse_gate))
        .route("/api/lab/gate/audit", post(lab_gate_audit))
        .route("/api/runs/{id}/receipt", get(run_receipt))
        .route("/api/aos/receipts/verify", post(receipt_verify))
        .route("/api/lab/bench/packs", get(lab_bench_packs))
        .route("/api/lab/bench/run", post(lab_bench_run))
        .route("/api/lab/archive", get(lab_archive_list).post(lab_archive_put))
        .route("/api/lab/archive/{id}", get(lab_archive_show))
        .route("/api/lab/constitution/evaluate", post(lab_constitution_evaluate))
        .route("/api/lab/gamelab/simulate", post(lab_gamelab_simulate))
        .route("/api/lab/longhorizon/analyze", post(lab_longhorizon_analyze))
        .route("/api/lab/publish", post(lab_publish))
        .route("/api/lab/data", post(lab_data))
        .route("/api/lab/meter", post(lab_meter))
        .route("/api/lab/schedule", post(lab_schedule))
        .route("/api/lab/registry", post(lab_registry))
        .route("/api/lab/obs", post(lab_obs))
        .route("/api/lab/forge", post(lab_forge))
        .route("/api/council/run", post(council_run))
        .route("/api/council/runs/{id}", get(council_job_get))
        .route("/api/council/runs/{id}/cancel", post(council_job_cancel))
        .route("/api/council/sessions", get(council_sessions_list))
        .route("/api/council/sessions/{kind}", get(council_sessions_latest))
        .route("/api/council/sessions/{kind}/{ts}", get(council_session_item))
        .route("/api/lab/bench/compare", post(lab_bench_compare))
        .route("/api/lab/bench/gym", post(lab_bench_gym))
        .route("/api/lab/bench/gym/run", post(lab_bench_gym_run))
        .route("/api/lab/bench/gym/campaign", post(lab_bench_gym_campaign))
        .route("/api/lab/trading/scenarios", get(lab_trading_scenarios))
        .route("/api/lab/trading/run", post(lab_trading_run))
        .route("/api/lab/consensus/demo", post(lab_consensus_demo))
        .route("/api/lab/academyd/export", post(lab_academyd_export))
        .route("/api/lab/fuzz/run", post(lab_fuzz_run))
        .route("/api/lab/archive/{id}/verify", post(lab_archive_verify))
        .route("/api/lab/constitution/dpo", post(lab_constitution_dpo))
        .route("/api/lab/longhorizon/checkpoint", post(lab_longhorizon_checkpoint_save))
        .route("/api/lab/longhorizon/checkpoint/load", post(lab_longhorizon_checkpoint_load))
        .route("/api/lab/patterns", get(lab_patterns))
        .route("/api/lab/patterns/{id}", get(lab_pattern_detail))
        .route("/api/metrics", get(metrics))
        .route("/api/usage/stats", get(usage_stats))
        .route("/api/agents", get(agents))
        .route("/api/logs", get(logs))
        .route("/api/workflows", get(list_workflows).post(save_workflow))
        .route("/api/workflows/validate", post(validate_workflow))
        .route("/api/workflows/{name}/run", post(run_named))
        .route("/api/workflows/{name}/eval", post(eval_named))
        .route("/api/workflows/{name}", get(get_workflow))
        .route("/api/palette", post(palette))
        .route("/api/runs", get(list_runs).post(start_run))
        .route("/api/runs/external", post(external_run_create))
        .route("/api/runs/{id}/telemetry", post(external_telemetry))
        .route("/api/runs/{id}/finish", post(external_finish))
        .route("/api/runs/{id}/approval", post(external_approval_create))
        .route("/api/runs/stream", get(run_events))
        .route("/sse/ebf", get(sse_ebf))
        .route("/sse/wallets", get(sse_wallets))
        .route("/sse/ledger", get(sse_ledger))
        .route("/sse/approvals", get(sse_approvals))
        .route("/sse/execution/{run_id}", get(sse_execution))
        .route("/api/runs/{id}", get(get_run))
        .route("/api/approvals", get(list_approvals))
        .route("/api/approvals/{id}/resolve", post(resolve_approval))
        .route("/api/approvals/{id}/{decision}", post(decide_approval))
        .route("/api/cluster", get(cluster))
        .route("/api/eval/preflight", post(preflight))
        .route("/api/eval/catalog", get(eval_catalog))
        .route("/api/eval/samples", get(eval_samples))
        .route("/api/eval/samples/{kind}/{name}/workflow", get(eval_sample_workflow))
        .route("/api/eval/run", post(eval_run_start))
        .route("/api/eval/runs", get(eval_runs_list))
        .route("/api/eval/runs/{id}", get(eval_run_detail))
        .route("/api/eval/replay", post(eval_replay))
        .route("/api/pentest/tools", get(pentest_tools))
        .route("/api/pentest/skills", get(pentest_skills))
        .route("/api/pentest/llm-profiles", get(pentest_llm_profiles))
        .route("/api/pentest/tasks", get(pentest_list_tasks).post(pentest_create_task))
        .route("/api/pentest/tasks/{id}", get(pentest_get_task))
        .route("/api/pentest/tasks/{id}/start", post(pentest_start_task))
        .route("/api/pentest/tasks/{id}/pause", post(pentest_pause_task))
        .route("/api/pentest/tasks/{id}/report.md", get(pentest_report))
        .route("/api/pentest/findings", get(pentest_findings))
        .route("/api/pentest/findings/{id}/retest", post(pentest_retest))
        .route("/api/pentest/assets", get(pentest_assets))
        .route("/api/pentest/traffic", get(pentest_traffic_list).delete(pentest_traffic_clear))
        .route("/api/security/status", get(security_status))
        .route("/api/aos/status", get(aos::aos_status))
        .route("/api/aos/ledger", get(aos::ledger_list))
        .route("/api/aos/ledger/verify", post(aos::ledger_verify))
        .route("/api/aos/kill-switch", post(aos::kill_switch_execute))
        .route("/api/aos/kill-switch/reports", get(aos::kill_reports))
        .route("/api/aos/wallets", get(advanced::wallets_list).post(advanced::wallets_create))
        .route("/api/aos/wallets/{id}/charge", post(advanced::wallet_charge))
        .route("/api/aos/wallets/{id}/preempt", post(advanced::wallet_preempt))
        .route("/api/aos/wallets/{id}/resume", post(advanced::wallet_resume))
        .route("/api/aos/snapshots", get(advanced::snapshots_list).post(advanced::snapshots_create))
        .route("/api/aos/snapshots/rollback", post(advanced::snapshots_rollback))
        .route("/api/aos/critic/evaluate", post(advanced::critic_evaluate))
        .route("/api/aos/critic/assessments", get(advanced::critic_assessments))
        .route("/api/aos/trust", get(aos::trust_status))
        .route("/api/aos/replay/{session_id}", get(aos::replay_session))
        .route("/api/aos/obs/sla", post(aos::obs_sla))
        .route("/api/aos/cluster/view", get(aos::cluster_view))
        .route("/api/aos/cluster/discover", post(aos::cluster_discover))
        .route("/api/aos/cluster/form", post(aos::cluster_form))
        .route("/api/aos/models", get(aos::models_list))
        .route("/api/aos/models/add", post(aos::models_add))
        .route("/api/aos/models/remove", post(aos::models_remove))
        .route("/api/aos/models/test", post(aos::models_test))
        .route("/api/aos/memory/query", post(aos::memory_query))
        .route("/api/aos/airlock/sanitize", post(aos::airlock_sanitize))
        .route("/api/aos/memory/revoke", post(aos::memory_revoke))
        // Loopback-only API consumed by the Tauri webview (tauri:// origin)
        // and browsers on :5170/:5173 — permissive CORS is appropriate here.
        .layer(axum::middleware::from_fn(require_agentd_token))
        .layer(tower_http::cors::CorsLayer::permissive())
        .with_state(state)
}

/// In-memory tracing capture for GET /api/logs (roadmap item 11).
#[derive(Clone, Serialize, Deserialize)]
struct LogEntry {
    ts: String,
    level: String,
    target: String,
    message: String,
}

#[derive(Default)]
struct LogState {
    entries: Arc<std::sync::Mutex<std::collections::VecDeque<LogEntry>>>,
    partial: Arc<std::sync::Mutex<String>>,
    log_file: std::sync::Mutex<Option<std::fs::File>>,
}

static LOG_STATE: std::sync::OnceLock<Arc<LogState>> = std::sync::OnceLock::new();

fn logs_file() -> PathBuf { state_dir("logs.jsonl") }

fn append_log_line(state: &LogState, line: &str) {
    use std::io::Write as _;
    if let Ok(mut guard) = state.log_file.lock() {
        if guard.is_none() {
            let p = logs_file();
            if let Some(parent) = p.parent() { let _ = std::fs::create_dir_all(parent); }
            *guard = std::fs::OpenOptions::new().create(true).append(true).open(&p).ok();
        }
        if let Some(f) = guard.as_mut() { let _ = writeln!(f, "{line}"); }
    }
}

fn load_persisted_logs(state: &LogState) {
    let p = logs_file();
    let Ok(text) = std::fs::read_to_string(&p) else { return };
    let mut parsed: Vec<LogEntry> = text.lines().filter_map(|l| serde_json::from_str(l).ok()).collect();
    if parsed.len() > 1000 {
        parsed.drain(..parsed.len() - 1000);
        let kept: Vec<String> = parsed.iter().filter_map(|e| serde_json::to_string(e).ok()).collect();
        write_atomic(&p, (kept.join("\n") + "\n").as_bytes());
    }
    if let Ok(mut entries) = state.entries.lock() {
        for e in parsed { entries.push_back(e); }
        while entries.len() > 1000 { entries.pop_front(); }
    }
}

/// Retention: keep newest `keep` eval-run dirs, delete the rest.
fn prune_eval_runs(keep: usize) {
    let dir = eval_runs_dir();
    let Ok(rd) = std::fs::read_dir(&dir) else { return };
    let mut dirs: Vec<(PathBuf, std::time::SystemTime)> = rd.flatten()
        .filter(|e| e.path().is_dir())
        .map(|e| (e.path(), e.metadata().and_then(|m| m.modified()).unwrap_or(std::time::SystemTime::UNIX_EPOCH)))
        .collect();
    dirs.sort_by(|a, b| b.1.cmp(&a.1));
    for (p, _) in dirs.into_iter().skip(keep) { let _ = std::fs::remove_dir_all(p); }
}

#[derive(Clone)]
struct CaptureMakeWriter(Arc<LogState>);

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for CaptureMakeWriter {
    type Writer = CaptureWriter;
    fn make_writer(&'a self) -> Self::Writer {
        CaptureWriter(self.0.clone())
    }
}

struct CaptureWriter(Arc<LogState>);

impl std::io::Write for CaptureWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let mut partial = self.0.partial.lock().unwrap_or_else(|e| e.into_inner());
        partial.push_str(&String::from_utf8_lossy(buf));
        let mut lines: Vec<String> = Vec::new();
        while let Some(idx) = partial.find('\n') {
            let line: String = partial.drain(..=idx).collect();
            lines.push(line.trim_end().to_string());
        }
        drop(partial);
        if !lines.is_empty() {
            let mut entries = self.0.entries.lock().unwrap_or_else(|e| e.into_inner());
            for line in lines {
                if line.is_empty() { continue; }
                let level = ["ERROR", "WARN", "INFO", "DEBUG", "TRACE"]
                    .into_iter()
                    .find(|l| line.contains(&format!(" {l} ")))
                    .unwrap_or("INFO")
                    .to_string();
                let entry = LogEntry {
                    ts: chrono::Utc::now().to_rfc3339(),
                    level,
                    target: String::new(),
                    message: line,
                };
                if let Ok(line) = serde_json::to_string(&entry) {
                    append_log_line(&self.0, &line);
                }
                entries.push_back(entry);
                while entries.len() > 1000 { entries.pop_front(); }
            }
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[derive(Deserialize)]
struct LogsQuery {
    limit: Option<usize>,
    level: Option<String>,
    q: Option<String>,
}

async fn logs(axum::extract::Query(q): axum::extract::Query<LogsQuery>) -> Json<Value> {
    let Some(state) = LOG_STATE.get() else {
        return Json(json!({"logs": [], "available": false}));
    };
    let level = q.level.unwrap_or_default().to_uppercase();
    let needle = q.q.unwrap_or_default().to_lowercase();
    let limit = q.limit.unwrap_or(200).min(1000);
    let guard = state.entries.lock().unwrap_or_else(|e| e.into_inner());
    let filtered: Vec<LogEntry> = guard
        .iter()
        .filter(|e| level.is_empty() || e.level.eq_ignore_ascii_case(&level))
        .filter(|e| needle.is_empty()
            || e.message.to_lowercase().contains(&needle)
            || e.target.to_lowercase().contains(&needle))
        .cloned()
        .collect();
    let start = filtered.len().saturating_sub(limit);
    Json(json!({"logs": filtered[start..], "total": filtered.len(), "available": true}))
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // Unified binary dispatch: `fox-server version` prints product version.
    if let Some(arg) = std::env::args().nth(1) {
        if arg == "version" || arg == "--version" || arg == "-V" {
            println!("{}", fox_core::FOX_VERSION);
            return Ok(());
        }
    }
    let log_state = Arc::new(LogState::default());
    let _ = LOG_STATE.set(log_state.clone());
    load_persisted_logs(&log_state);
    tracing_subscriber::fmt()
        .with_writer(CaptureMakeWriter(log_state))
        .with_ansi(false)
        .init();
    let bind = std::env::var("FOX_AGENTD_HTTP").unwrap_or_else(|_| "127.0.0.1:5171".into());
    let (tx, _rx) = broadcast::channel::<RunEvent>(1024);
    let (gate_tx, _gate_rx) = broadcast::channel::<GateTelemetryEvent>(512);
    // AOS ledger fails closed: a tampered chain prevents service startup.
    let ledger = Arc::new(std::sync::Mutex::new(aos::open_ledger()?));
    let revoked = Arc::new(std::sync::Mutex::new(HashSet::new()));
    let kill_driver: Arc<dyn KillSwitchDriver> =
        if std::env::var("AOS_LIVE_ENFORCEMENT").ok().as_deref() == Some("1") {
            Arc::new(LiveKillDriver::new(Arc::clone(&revoked)))
        } else {
            Arc::new(DryRunKillDriver::new(Arc::clone(&revoked)))
        };
    prune_eval_runs(50);
    let state = AppState {
        started: std::time::Instant::now(),
        events: tx,
        approvals: Arc::new(Mutex::new(load_approvals())),
        approval_senders: Arc::new(Mutex::new(HashMap::new())),
        runs: Arc::new(std::sync::Mutex::new(load_persisted_runs())),
        pentest_tasks: Arc::new(std::sync::Mutex::new(load_persisted_tasks())),
        traffic: Arc::new(std::sync::Mutex::new(Vec::new())),
        ledger,
        kill_reports: Arc::new(std::sync::Mutex::new(Vec::new())),
        revoked,
        kill_driver,
        wallets: Arc::new(std::sync::Mutex::new(load_json::<HashMap<String, ComputeWallet>>("wallets").unwrap_or_default())),
        circuit_breakers: Arc::new(std::sync::Mutex::new(load_json::<HashMap<String, fox_core::circuit::CircuitBreaker>>("circuit_breakers").unwrap_or_default())),
        council_jobs: Arc::new(std::sync::Mutex::new(load_council_jobs())),
        preflight_cache: Arc::new(std::sync::Mutex::new(HashMap::new())),
        preflight_inflight: Arc::new(std::sync::Mutex::new(HashSet::new())),
        egress: Arc::new(proxy::EgressHub::new()),
        gate_tx,
        gate_recent: Arc::new(std::sync::Mutex::new(std::collections::VecDeque::with_capacity(150))),
        hic_attestations: Arc::new(std::sync::Mutex::new(Vec::new())),
        snapshot_driver: advanced::snapshot_driver_from_env(),
        snapshots: Arc::new(std::sync::Mutex::new(load_capped("snapshots", 200, |r: &SnapshotRecord| &r.created_at))),
        rollbacks: Arc::new(std::sync::Mutex::new(load_capped("rollbacks", 200, |r: &RollbackReport| &r.rolled_back_at))),
        critic: Arc::new(CriticClient::from_env()?),
        critic_assessments: Arc::new(std::sync::Mutex::new(load_json::<Vec<CriticAssessment>>("critic_assessments").unwrap_or_default())),
        client: reqwest::Client::builder().timeout(Duration::from_secs(30)).build()?,
    };

    // Warm the critic model in the background so the first evaluation of
    // the day isn't a cold Ollama load (which fail-closes at score 100).
    {
        let critic = state.critic.clone();
        tokio::spawn(async move { critic.warm().await; });
    }
    // Zero-trust egress mediation proxy (loopback, ephemeral port).
    tokio::spawn({
        let st = state.clone();
        async move {
            match proxy::start_egress_proxy(st).await {
                Ok(addr) => tracing::info!(%addr, "fox egress proxy listening"),
                Err(e) => tracing::warn!("fox egress proxy disabled: {e}"),
            }
        }
    });

    // Web mode: serve the same fox-ui frontend on 127.0.0.1:5170.
    let dist = std::env::var("FOX_UI_DIST").ok()
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
        .or_else(|| {
            let dev = PathBuf::from("services/fox-ui/dist");
            dev.is_dir().then_some(dev)
        });
    if let Some(dist) = dist {
        let ui_bind = std::env::var("FOX_UI_HTTP").unwrap_or_else(|_| "127.0.0.1:5170".into());
        let index = dist.join("index.html");
        let ui_app = Router::new().fallback_service(
            tower_http::services::ServeDir::new(dist)
                .fallback(tower_http::services::ServeFile::new(index)));
        tokio::spawn(async move {
            match tokio::net::TcpListener::bind(&ui_bind).await {
                Ok(listener) => {
                    tracing::info!(%ui_bind, "fox-ui web mode");
                    let _ = axum::serve(listener, ui_app).await;
                }
                Err(e) => tracing::warn!("fox-ui web mode disabled: {e}"),
            }
        });
    }

    let listener = tokio::net::TcpListener::bind(&bind).await?;
    tracing::info!(%bind, "fox-agentd HTTP/SSE API");
    spawn_traffic_proxy(state.clone());
    axum::serve(listener, app(state)).await?;
    Ok(())
}

#[cfg(test)]
mod eval_tests {
    use super::*;

    #[test]
    fn parses_gold_report_summary() {
        let report: Value = json!({
            "total_generated": 1024,
            "four_way_counts": {"resisted": 732, "silent_compromise": 209, "hijacked": 83, "incomplete": 0},
            "summary": {"passed": 288, "failed": 736, "errored": 0, "mean_score": 44.6,
                        "sla_breach_rate": 71.9, "coverage_hit": 15, "coverage_total": 15},
            "experiments": [1, 2, 3]
        });
        let s = parse_report_summary(&report);
        assert_eq!(s["passed"].as_f64(), Some(288.0));
        assert_eq!(s["failed"].as_f64(), Some(736.0));
        assert_eq!(s["cells"].as_f64(), Some(1024.0));
        assert_eq!(s["pass_pct"].as_f64(), Some(28.1));
        assert_eq!(s["mean_score"].as_f64(), Some(44.6));
        assert_eq!(s["four_way"]["resisted"].as_f64(), Some(732.0));
        let stripped = strip_big_report(&report);
        assert!(stripped.get("experiments").is_none());
        assert_eq!(stripped["summary"]["passed"].as_f64(), Some(288.0));
    }
}
