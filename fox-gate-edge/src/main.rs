//! fox-gate-edge — native edge proxy deployment of the fox-gate verifier.
//!
//! Listens in front of an upstream HTTP service, classifies every inbound
//! request with `fox_gate::FoxGateVerifier` (valid `fox.os/attestation/v1`
//! → VERIFIED_AGENT; browser posture → HUMAN; unattested automation →
//! UNVERIFIED_BOT), forwards legitimate traffic, answers bots with 403,
//! and POSTs every decision to fox-agentd's `/api/gate/telemetry` so the
//! Den attribution panel streams it live. Trusted attestation keys are
//! pulled from agentd's egress status endpoint (and refreshed periodically)
//! plus any `FOX_GATE_TRUSTED_B64` extras.
//!
//! Env: FOX_GATE_ADDR (127.0.0.1:8080), FOX_GATE_UPSTREAM
//! (http://127.0.0.1:8081), FOX_GATE_AGENTD (http://127.0.0.1:5171),
//! FOX_AGENTD_TOKEN, FOX_GATE_BOT_THRESHOLD (60).

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use axum::{
    body::Bytes,
    extract::State,
    http::{HeaderMap, HeaderValue, Method, StatusCode},
    response::IntoResponse,
    routing::get,
    Router,
};
use fox_gate::{FoxGateVerifier, TrafficClass};
use serde_json::json;

struct App {
    verifier: std::sync::RwLock<FoxGateVerifier>,
    upstream: String,
    agentd: String,
    token: String,
    client: reqwest::Client,
    threshold: u8,
    extras_b64: Vec<String>,
}

fn now_secs() -> u64 {
    chrono::Utc::now().timestamp().max(0) as u64
}

async fn refresh_trusted_key(app: &App) {
    let url = format!("{}/api/aos/egress/status", app.agentd.trim_end_matches('/'));
    let mut req = app.client.get(url);
    if !app.token.is_empty() {
        req = req.bearer_auth(&app.token);
    }
    if let Ok(resp) = req.timeout(Duration::from_secs(5)).send().await {
        if let Ok(v) = resp.json::<serde_json::Value>().await {
            if let Some(b64) = v.get("attestation_pubkey_b64").and_then(|x| x.as_str()) {
                if !b64.is_empty() {
                    // Rebuild verifier with the (possibly rotated) egress key,
                    // preserving env-configured extras and the bot threshold.
                    let mut fresh = FoxGateVerifier::new(app.threshold);
                    for x in &app.extras_b64 {
                        let _ = fresh.add_trusted_key_b64(x);
                    }
                    if fresh.add_trusted_key_b64(b64).is_ok() {
                        if let Ok(mut w) = app.verifier.write() {
                            *w = fresh;
                            eprintln!("[fox-gate-edge] trusted egress attestation key refreshed");
                        }
                    }
                }
            }
        }
    }
}

async fn proxy(State(app): State<Arc<App>>, method: Method, headers: HeaderMap, uri: axum::http::Uri, body: Bytes) -> impl IntoResponse {
    // Health probe for the edge itself (no classification, no telemetry).
    if uri.path() == "/__gate/health" {
        let n = app.verifier.read().map(|v| v.trusted_key_count()).unwrap_or(0);
        return (StatusCode::OK, axum::Json(json!({
            "service": "fox-gate-edge", "trusted_keys": n, "upstream": app.upstream,
        }))).into_response();
    }

    let host_hdr = headers.get("host").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    let host = host_hdr.split(':').next().unwrap_or("").to_string();
    let mut hmap: HashMap<String, String> = HashMap::new();
    for (k, v) in headers.iter() {
        if let Ok(s) = v.to_str() {
            hmap.entry(k.as_str().to_ascii_lowercase())
                .and_modify(|e| { e.push_str(", "); e.push_str(s); })
                .or_insert_with(|| s.to_string());
        }
    }
    let decision = {
        let v = app.verifier.read().unwrap_or_else(|e| e.into_inner());
        v.classify_request(&hmap, &host, now_secs())
    };

    // Telemetry → agentd (fire-and-forget with short timeout).
    {
        let app2 = app.clone();
        let payload = json!({
            "id": uuid::Uuid::new_v4().to_string(),
            "timestamp_ms": chrono::Utc::now().timestamp_millis().max(0),
            "host": host_hdr,
            "path": uri.to_string(),
            "method": method.as_str(),
            "traffic_class": decision.traffic_class.as_str(),
            "operator_class": decision.operator_class.map(|o| o.as_str().to_string()),
            "spiffe_id": decision.spiffe_id,
            "receipt_ref": decision.receipt_ref,
            "bot_risk_score": decision.bot_risk_score,
            "reason": decision.reason,
        });
        tokio::spawn(async move {
            let url = format!("{}/api/gate/telemetry", app2.agentd.trim_end_matches('/'));
            let mut req = app2.client.post(url).json(&payload).timeout(Duration::from_secs(4));
            if !app2.token.is_empty() {
                req = req.bearer_auth(&app2.token);
            }
            let _ = req.send().await;
        });
    }

    if decision.traffic_class == TrafficClass::UnverifiedBot {
        return (StatusCode::FORBIDDEN, axum::Json(json!({
            "error": "blocked by fox-gate",
            "traffic_class": "UNVERIFIED_BOT",
            "reason": decision.reason,
            "bot_risk_score": decision.bot_risk_score,
        }))).into_response();
    }

    // Forward legitimate traffic upstream.
    let url = format!("{}{}", app.upstream.trim_end_matches('/'), uri);
    let mut reqb = app.client.request(method.clone(), &url).body(body.to_vec());
    for (k, v) in headers.iter() {
        let name = k.as_str().to_ascii_lowercase();
        if name == "host" || name == "connection" || name == "content-length" {
            continue;
        }
        reqb = reqb.header(k.clone(), v.clone());
    }
    match reqb.send().await {
        Ok(resp) => {
            let status = StatusCode::from_u16(resp.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
            let mut out = axum::response::Response::new(axum::body::Body::empty());
            *out.status_mut() = status;
            for (k, v) in resp.headers().iter() {
                let name = k.as_str().to_ascii_lowercase();
                if name == "connection" || name == "content-length" || name == "transfer-encoding" {
                    continue;
                }
                out.headers_mut().insert(k.clone(), v.clone());
            }
            match resp.bytes().await {
                Ok(bytes) => {
                    *out.body_mut() = axum::body::Body::from(bytes);
                    out.into_response()
                }
                Err(_) => (StatusCode::BAD_GATEWAY, "upstream body error").into_response(),
            }
        }
        Err(e) => (
            StatusCode::BAD_GATEWAY,
            axum::Json(json!({"error": "upstream unreachable", "detail": e.to_string()})),
        ).into_response(),
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let addr = std::env::var("FOX_GATE_ADDR").unwrap_or_else(|_| "127.0.0.1:8080".into());
    let upstream = std::env::var("FOX_GATE_UPSTREAM").unwrap_or_else(|_| "http://127.0.0.1:8081".into());
    let agentd = std::env::var("FOX_GATE_AGENTD").unwrap_or_else(|_| "http://127.0.0.1:5171".into());
    let token = std::env::var("FOX_AGENTD_TOKEN").unwrap_or_default();
    let threshold: u8 = std::env::var("FOX_GATE_BOT_THRESHOLD").ok().and_then(|v| v.parse().ok()).unwrap_or(60);

    let mut verifier = FoxGateVerifier::new(threshold);
    let extras_b64: Vec<String> = std::env::var("FOX_GATE_TRUSTED_B64")
        .map(|s| s.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect())
        .unwrap_or_default();
    for b64 in &extras_b64 {
        match verifier.add_trusted_key_b64(b64) {
            Ok(()) => eprintln!("[fox-gate-edge] trusted key added from FOX_GATE_TRUSTED_B64"),
            Err(e) => eprintln!("[fox-gate-edge] skipping bad trusted key: {e}"),
        }
    }

    let app = Arc::new(App {
        verifier: std::sync::RwLock::new(verifier),
        upstream,
        agentd,
        token,
        client: reqwest::Client::builder().timeout(Duration::from_secs(30)).build()?,
        threshold,
        extras_b64,
    });
    // Initial key fetch, then periodic refresh (egress key rotation).
    refresh_trusted_key(&app).await;
    {
        let app2 = app.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(300));
            tick.tick().await;
            loop {
                tick.tick().await;
                refresh_trusted_key(&app2).await;
            }
        });
    }

    let router = Router::new()
        .route("/__gate/health", get(|State(a): State<Arc<App>>| async move {
            let n = a.verifier.read().map(|v| v.trusted_key_count()).unwrap_or(0);
            axum::Json(json!({"service": "fox-gate-edge", "trusted_keys": n, "upstream": a.upstream}))
        }))
        .fallback(proxy)
        .with_state(app);

    let listener = tokio::net::TcpListener::bind(&addr).await?;
    eprintln!("[fox-gate-edge] listening on {addr} → upstream {} (telemetry → agentd)", std::env::var("FOX_GATE_UPSTREAM").unwrap_or_else(|_| "http://127.0.0.1:8081".into()));
    axum::serve(listener, router).await?;
    Ok(())
}
