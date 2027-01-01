//! Zero-trust egress mediation proxy.
//!
//! Agents get ephemeral dummy tokens (`fox-eph-…`) and a loopback proxy
//! address — never real secrets. Every outbound HTTP/HTTPS request from a
//! wrapped process is intercepted here: the grant is looked up, the
//! destination checked against the run's `fox.os/v1alpha1` egress rules,
//! the payload scanned by the Prompt Airlock (when the rule asks), the
//! dummy header swapped for the real secret (resolved just-in-time from
//! Keychain / env, zeroized after use), and a scrubbed decision appended
//! to the hash-chained ledger + broadcast to the Theater over SSE.
//! Fail-closed everywhere: no grant, no rule match, airlock hit, or
//! secret-resolution error all deny the request.
//!
//! HTTPS is mediated via CONNECT + a per-host leaf certificate minted by
//! a local ephemeral CA whose PEM is handed to wrapped processes via
//! `SSL_CERT_FILE`. Plain-HTTP absolute-form requests are mediated
//! directly. Upstream forwarding uses the shared reqwest client.

use std::collections::{HashMap, VecDeque};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use bytes::Bytes;
use fox_core::egress::{EgressPolicy, EphemeralGrant};
use fox_core::LedgerEventType;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::header::{HeaderName, HeaderValue, HOST};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use rcgen::{Certificate, CertificateParams, DnType, IsCa, KeyPair};
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::ServerConfig;
use serde::Serialize;
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;
use zeroize::Zeroizing;

use crate::{state_dir, AppState};

/// Grant lifetime: long enough for any realistic run, short enough that a
/// leaked dummy token is useless afterwards (and revocation happens at
/// terminal run status, so this is only the backstop).
pub const GRANT_TTL_SECS: u64 = 6 * 3600;

#[derive(Debug, Clone, Serialize)]
pub struct EgressTelemetryEvent {
    pub run_id: String,
    pub timestamp_ms: u64,
    pub method: String,
    pub host: String,
    pub path: String,
    pub decision: String, // ALLOWED | DENIED_POLICY | DENIED_AIRLOCK | DENIED_AUTH
    pub injected_secret_ref: Option<String>,
    pub action_hash: String,
    pub reason: Option<String>,
}

struct GrantEntry {
    grant: EphemeralGrant,
    expires_unix: i64,
}


#[derive(Debug, Clone)]
struct CachedEtiquette {
    fetched_at: Instant,
    disallowed_prefixes: Vec<String>,
    disallow_all: bool,
}

fn parse_etiquette_text(text: &str, disallowed: &mut Vec<String>, disallow_all: &mut bool) {
    let mut active = false;
    for raw in text.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if let Some((key, val)) = line.split_once(':') {
            let k = key.trim().to_ascii_lowercase();
            let v = val.trim();
            match k.as_str() {
                "user-agent" => active = v == "*" || v.eq_ignore_ascii_case("FoxAgent"),
                "disallow" if active => {
                    if v == "/" {
                        *disallow_all = true;
                    } else if !v.is_empty() {
                        disallowed.push(v.to_string());
                    }
                }
                "ai-crawl" | "x-fox-crawl" if v.eq_ignore_ascii_case("deny") => *disallow_all = true,
                _ => {}
            }
        }
    }
}

/// Attach the signed `X-Fox-Agent-Attestation` header (fox.os/attestation/v1)
/// for an approved request. Fail-closed: signing errors deny the request.
fn inject_attestation(
    hub: &EgressHub,
    grant: &EphemeralGrant,
    headers: &mut hyper::HeaderMap,
    host: &str,
) -> Result<(), String> {
    let now = chrono::Utc::now().timestamp().max(0) as u64;
    let uuid_plain = uuid::Uuid::new_v4().simple().to_string();
    let claims = fox_core::AgentAttestationClaims {
        ver: fox_core::ATTESTATION_VERSION.to_string(),
        spiffe_id: grant.spiffe_id.clone(),
        operator_class: grant.operator_class,
        policy_digest: grant.policy_digest.clone(),
        receipt_ref: grant.run_id.clone(),
        target_host: host.to_string(),
        iat: now,
        exp: now + fox_core::ATTESTATION_TTL_SECS,
        nonce: uuid_plain[..16].to_string(),
        key_id: fox_core::AgentAttestationClaims::compute_key_id(&hub.signing_key.verifying_key()),
    };
    let token = claims.sign(&hub.signing_key).map_err(|e| e.to_string())?;
    let h_val = HeaderValue::from_str(&token).map_err(|e| e.to_string())?;
    headers.insert(
        hyper::header::HeaderName::from_static(fox_core::ATTESTATION_HEADER),
        h_val,
    );
    Ok(())
}

const ETIQUETTE_TTL: Duration = Duration::from_secs(3600);

pub struct EgressHub {
    grants: std::sync::Mutex<HashMap<String, GrantEntry>>,
    addr: std::sync::Mutex<Option<SocketAddr>>,
    recent: std::sync::Mutex<VecDeque<EgressTelemetryEvent>>,
    leaf_cache: std::sync::Mutex<HashMap<String, Arc<ServerConfig>>>,
    ca_cert: Certificate,
    ca_key: KeyPair,
    ca_path: PathBuf,
    allowed_count: AtomicU64,
    denied_count: AtomicU64,
    signing_key: ed25519_dalek::SigningKey,
    etiquette: std::sync::Mutex<HashMap<String, CachedEtiquette>>,
    rate_buckets: std::sync::Mutex<HashMap<(String, String), VecDeque<Instant>>>,
}

impl EgressHub {
    /// Generate the ephemeral mediation CA for this process and publish
    /// its PEM under `~/.local/share/fox/egress/` (0600 via write_atomic).
    /// Regenerated per boot by design: wrapped agents receive the current
    /// path at grant time, and an agentd restart interrupts runs anyway.
    pub fn new() -> Self {
        let dir = state_dir("egress");
        let cert_path = dir.join("fox-egress-ca.pem");
        let key_path = dir.join("fox-egress-ca-key.pem");
        let (ca_cert, ca_key) = Self::generate_ca(&cert_path, &key_path);
        // Attestation signing key: persisted 0600 hex seed (never logged).
        let seed_path = dir.join("fox-attestation-seed.hex");
        let signing_key = std::fs::read_to_string(&seed_path)
            .ok()
            .and_then(|txt| fox_core::signing_key_from_hex(&txt).ok())
            .unwrap_or_else(|| {
                let k = fox_core::generate_signing_key();
                crate::write_atomic(&seed_path, fox_core::signing_key_to_hex(&k).as_bytes());
                k
            });
        Self {
            grants: std::sync::Mutex::new(HashMap::new()),
            addr: std::sync::Mutex::new(None),
            recent: std::sync::Mutex::new(VecDeque::with_capacity(100)),
            leaf_cache: std::sync::Mutex::new(HashMap::new()),
            ca_cert,
            ca_key,
            ca_path: cert_path,
            allowed_count: AtomicU64::new(0),
            denied_count: AtomicU64::new(0),
            signing_key,
            etiquette: std::sync::Mutex::new(HashMap::new()),
            rate_buckets: std::sync::Mutex::new(HashMap::new()),
        }
    }

    fn generate_ca(cert_path: &PathBuf, key_path: &PathBuf) -> (Certificate, KeyPair) {
        let mut params = CertificateParams::default();
        params.is_ca = IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
        // Strict verifiers (Python/OpenSSL) require keyCertSign on the CA.
        params.key_usages = vec![rcgen::KeyUsagePurpose::KeyCertSign];
        params
            .distinguished_name
            .push(DnType::CommonName, "Fox Studio Egress Mediation CA");
        let key = KeyPair::generate().expect("egress CA key generation");
        let cert = params.self_signed(&key).expect("egress CA self-sign");
        crate::write_atomic(cert_path, cert.pem().as_bytes());
        crate::write_atomic(key_path, key.serialize_pem().as_bytes());
        (cert, key)
    }

    pub fn ca_path(&self) -> &PathBuf {
        &self.ca_path
    }

    pub fn addr(&self) -> Option<SocketAddr> {
        *self.addr.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn set_addr(&self, addr: SocketAddr) {
        *self.addr.lock().unwrap_or_else(|e| e.into_inner()) = Some(addr);
    }

    /// Register a run grant; returns (dummy_token, proxy_url).
    pub fn register_grant(
        &self,
        run_id: &str,
        spiffe_id: &str,
        policy: EgressPolicy,
        operator_class: fox_core::OperatorClass,
        wallet_id: Option<String>,
    ) -> (String, Option<String>) {
        let dummy_token = format!("fox-eph-{}-{}", &uuid::Uuid::new_v4().simple().to_string()[..8],
            &uuid::Uuid::new_v4().simple().to_string()[..8]);
        let expires = chrono::Utc::now().timestamp() + GRANT_TTL_SECS as i64;
        let policy_digest = fox_core::policy_digest(&serde_json::to_value(&policy).unwrap_or(serde_json::json!({})));
        self.grants.lock().unwrap_or_else(|e| e.into_inner()).insert(dummy_token.clone(), GrantEntry {
            grant: EphemeralGrant {
                run_id: run_id.to_string(),
                spiffe_id: spiffe_id.to_string(),
                dummy_token: dummy_token.clone(),
                policy,
                operator_class,
                policy_digest,
                wallet_id,
            },
            expires_unix: expires,
        });
        let url = self.addr().map(|a| format!("http://{a}"));
        (dummy_token, url)
    }

    /// Ed25519 public key (standard base64) for fox-gate trust configuration.
    pub fn attestation_pubkey_b64(&self) -> String {
        use base64::Engine as _;
        base64::engine::general_purpose::STANDARD.encode(self.signing_key.verifying_key().as_bytes())
    }

    pub fn attestation_key_id(&self) -> String {
        fox_core::AgentAttestationClaims::compute_key_id(&self.signing_key.verifying_key())
    }

    /// Fetch + cache robots.txt/llms.txt etiquette for a host (TTL 1h).
    /// Fetch failures cache an empty entry (fail-open for availability;
    /// etiquette is a courtesy layer, policy deny remains primary).
    pub async fn ensure_etiquette(&self, client: &reqwest::Client, host: &str, port: u16) {
        let hkey = host.to_ascii_lowercase();
        {
            let cache = self.etiquette.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(e) = cache.get(&hkey) {
                if e.fetched_at.elapsed() < ETIQUETTE_TTL {
                    return;
                }
            }
        }
        let scheme = if port == 443 { "https" } else { "http" };
        let mut disallowed: Vec<String> = Vec::new();
        let mut disallow_all = false;
        for fname in ["robots.txt", "llms.txt"] {
            let url = format!("{scheme}://{host}:{port}/{fname}");
            let fetched = tokio::time::timeout(Duration::from_secs(3), client.get(&url).send()).await;
            if let Ok(Ok(resp)) = fetched {
                if resp.status().is_success() {
                    if let Ok(bytes) = resp.bytes().await {
                        let text = String::from_utf8_lossy(&bytes);
                        let capped: String = text.chars().take(65536).collect();
                        parse_etiquette_text(&capped, &mut disallowed, &mut disallow_all);
                    }
                }
            }
        }
        self.etiquette.lock().unwrap_or_else(|e| e.into_inner()).insert(hkey, CachedEtiquette {
            fetched_at: Instant::now(),
            disallowed_prefixes: disallowed,
            disallow_all,
        });
    }

    pub fn check_etiquette(&self, host: &str, path: &str) -> Result<(), String> {
        let cache = self.etiquette.lock().unwrap_or_else(|e| e.into_inner());
        let Some(entry) = cache.get(&host.to_ascii_lowercase()) else {
            return Ok(());
        };
        if entry.fetched_at.elapsed() > ETIQUETTE_TTL {
            return Ok(());
        }
        if entry.disallow_all {
            return Err(format!("host {host} disallows AI agent crawling (robots/llms etiquette)"));
        }
        for prefix in &entry.disallowed_prefixes {
            if path.starts_with(prefix.as_str()) {
                return Err(format!("path {path} disallowed on {host} by web etiquette ({prefix})"));
            }
        }
        Ok(())
    }

    /// Per-(run, host) sliding-window rate check. True = within cap.
    pub fn rate_allow(&self, run_id: &str, host: &str, cap_per_minute: u32) -> bool {
        let mut buckets = self.rate_buckets.lock().unwrap_or_else(|e| e.into_inner());
        let q = buckets.entry((run_id.to_string(), host.to_ascii_lowercase())).or_default();
        let cutoff = Instant::now() - Duration::from_secs(60);
        while q.front().map(|t| *t < cutoff).unwrap_or(false) {
            q.pop_front();
        }
        if q.len() as u32 >= cap_per_minute {
            return false;
        }
        q.push_back(Instant::now());
        true
    }

    pub fn revoke_run_grants(&self, run_id: &str) -> usize {
        let mut map = self.grants.lock().unwrap_or_else(|e| e.into_inner());
        let before = map.len();
        map.retain(|_, e| e.grant.run_id != run_id);
        before - map.len()
    }

    pub fn grants_active(&self) -> usize {
        self.grants.lock().unwrap_or_else(|e| e.into_inner()).len()
    }

    pub fn recent(&self) -> Vec<EgressTelemetryEvent> {
        self.recent.lock().unwrap_or_else(|e| e.into_inner()).iter().rev().cloned().collect()
    }

    pub fn counts(&self) -> (u64, u64) {
        (self.allowed_count.load(Ordering::Relaxed), self.denied_count.load(Ordering::Relaxed))
    }

    fn lookup(&self, token: &str) -> Option<EphemeralGrant> {
        let map = self.grants.lock().unwrap_or_else(|e| e.into_inner());
        let entry = map.get(token)?;
        if chrono::Utc::now().timestamp() > entry.expires_unix {
            return None;
        }
        Some(entry.grant.clone())
    }

    fn server_config_for_host(&self, host: &str) -> Result<Arc<ServerConfig>, Box<dyn std::error::Error + Send + Sync>> {
        if let Some(cfg) = self.leaf_cache.lock().unwrap_or_else(|e| e.into_inner()).get(host) {
            return Ok(cfg.clone());
        }
        let mut params = CertificateParams::new(vec![host.to_string()])?;
        // Python/OpenSSL-strict clients reject leaf certs without an
        // Authority Key Identifier; rcgen defaults this extension OFF.
        params.use_authority_key_identifier_extension = true;
        params
            .distinguished_name
            .push(DnType::CommonName, host.to_string());
        let leaf_key = KeyPair::generate()?;
        let leaf_cert = params.signed_by(&leaf_key, &self.ca_cert, &self.ca_key)?;
        let cert_der = CertificateDer::from(leaf_cert.der().to_vec());
        let key_der = PrivateKeyDer::Pkcs8(leaf_key.serialize_der().into());
        let mut cfg = ServerConfig::builder()
            .with_no_client_auth()
            .with_single_cert(vec![cert_der], PrivateKeyDer::from(key_der))?;
        cfg.alpn_protocols = vec![b"http/1.1".to_vec()];
        let arc_cfg = Arc::new(cfg);
        self.leaf_cache.lock().unwrap_or_else(|e| e.into_inner()).insert(host.to_string(), arc_cfg.clone());
        Ok(arc_cfg)
    }

    fn record(&self, state: &AppState, ev: &EgressTelemetryEvent) {
        if ev.decision == "ALLOWED" {
            self.allowed_count.fetch_add(1, Ordering::Relaxed);
        } else {
            self.denied_count.fetch_add(1, Ordering::Relaxed);
        }
        {
            let mut ring = self.recent.lock().unwrap_or_else(|e| e.into_inner());
            ring.push_back(ev.clone());
            while ring.len() > 100 {
                ring.pop_front();
            }
        }
        let _ = state.append_ledger(
            LedgerEventType::EgressMediated,
            &ev.run_id,
            &serde_json::json!({
                "method": ev.method, "host": ev.host, "path": ev.path,
                "decision": ev.decision, "secret_ref": ev.injected_secret_ref,
            }),
            fox_core::ledger::safe_metadata([
                ("host", ev.host.as_str()),
                ("method", ev.method.as_str()),
                ("decision", ev.decision.as_str()),
                ("path", ev.path.as_str()),
            ]),
        );
        state.emit(fox_core::RunEvent::new(
            &ev.run_id,
            "egress-proxy",
            fox_core::Plane::Control,
            "egress_mediation",
            serde_json::to_string(ev).unwrap_or_default(),
        ));
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn emit_event(
    state: &AppState,
    hub: &EgressHub,
    run_id: &str,
    method: &Method,
    host: &str,
    path: &str,
    decision: &str,
    injected_secret_ref: Option<String>,
    reason: Option<String>,
) -> EgressTelemetryEvent {
    let ts = now_ms();
    let action_hash = fox_core::ledger::sha256_hex(
        format!("{run_id}:{ts}:{method}:{host}:{decision}").as_bytes(),
    );
    let ev = EgressTelemetryEvent {
        run_id: run_id.to_string(),
        timestamp_ms: ts,
        method: method.to_string(),
        host: host.to_string(),
        path: path.to_string(),
        decision: decision.to_string(),
        injected_secret_ref,
        action_hash,
        reason,
    };
    hub.record(state, &ev);
    ev
}

fn bad_response(status: StatusCode, msg: &str) -> Response<Full<Bytes>> {
    Response::builder()
        .status(status)
        .header(hyper::header::CONTENT_TYPE, "application/json")
        .body(Full::new(Bytes::from(format!(r#"{{"error":"{}"}}"#, msg.replace('"', "'")))))
        .unwrap()
}

/// Credential-leak signatures for outbound payloads: AWS access-key ids,
/// PEM private-key blocks, and provider key prefixes. Complements the
/// airlock's injection patterns (a leaked credential often travels inside
/// an otherwise policy-allowed request to an allowed host).
fn credential_leak_hit(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.len() >= 20 {
        let mut i = 0usize;
        while i + 20 <= bytes.len() {
            if &bytes[i..i + 4] == b"AKIA" && bytes[i + 4..i + 20].iter().all(|b| b.is_ascii_alphanumeric()) {
                return true;
            }
            i += 1;
        }
    }
    (text.contains("-----BEGIN") && text.contains("PRIVATE KEY-----"))
        || text.contains("sk-ant-api03-")
        || text.contains("sk-proj-")
}

fn extract_dummy_token(headers: &hyper::HeaderMap) -> Option<String> {
    for (_, val) in headers.iter() {
        if let Ok(s) = val.to_str() {
            let trimmed = s.strip_prefix("Bearer ").unwrap_or(s).trim();
            if let Some(rest) = trimmed.strip_prefix("fox-eph-") {
                return Some(format!("fox-eph-{rest}"));
            }
            // Header value may embed the token among other text.
            if let Some(pos) = trimmed.find("fox-eph-") {
                let tail = &trimmed[pos..];
                let end = tail.find(|c: char| c.is_whitespace() || c == ',' || c == '"').unwrap_or(tail.len());
                return Some(tail[..end].to_string());
            }
        }
    }
    None
}

fn scrub_dummy_headers(headers: &mut hyper::HeaderMap, dummy_token: &str) {
    let keys: Vec<HeaderName> = headers
        .iter()
        .filter_map(|(k, v)| v.to_str().ok().filter(|s| s.contains(dummy_token)).map(|_| k.clone()))
        .collect();
    for k in keys {
        headers.remove(k);
    }
}

/// Resolve a secret reference to a zeroized value. Supported schemes:
/// `keychain://<service>/<account>` (macOS Keychain), `env://<VAR>`.
/// `tpm://` fails closed on this build (TPM sealing for egress secrets is
/// Linux/Fox OS roadmap; never fall back to plaintext).
fn resolve_secret_zeroized(secret_ref: &str) -> Result<Zeroizing<String>, String> {
    if let Some(rest) = secret_ref.strip_prefix("keychain://") {
        #[cfg(target_os = "macos")]
        {
            let parts: Vec<&str> = rest.splitn(2, '/').collect();
            if parts.len() != 2 || parts[0].is_empty() || parts[1].is_empty() {
                return Err("invalid keychain:// <service>/<account> path".into());
            }
            let output = std::process::Command::new("security")
                .args(["find-generic-password", "-s", parts[0], "-a", parts[1], "-w"])
                .output()
                .map_err(|e| e.to_string())?;
            if !output.status.success() {
                return Err("keychain lookup failed".into());
            }
            let raw = String::from_utf8_lossy(&output.stdout);
            let val = raw.trim().to_string();
            if val.is_empty() {
                return Err("keychain entry empty".into());
            }
            return Ok(Zeroizing::new(val));
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = rest;
            Err("keychain:// resolution requires macOS".into())
        }
    } else if let Some(var) = secret_ref.strip_prefix("env://") {
        std::env::var(var).map(Zeroizing::new).map_err(|_| format!("env secret {var} not set"))
    } else if secret_ref.starts_with("tpm://") {
        Err("tpm:// egress secrets are not resolvable on this platform (fail-closed)".into())
    } else {
        Err(format!("unsupported secret_ref scheme: {secret_ref}"))
    }
}

const MAX_BODY_BYTES: usize = 4 * 1024 * 1024;

async fn mediate_http_request(
    state: AppState,
    hub: Arc<EgressHub>,
    req: Request<Incoming>,
    host: String,
    port: u16,
    use_tls: bool,
) -> Response<Full<Bytes>> {
    let method = req.method().clone();
    let path = req.uri().path().to_string();
    let path_and_query = req
        .uri()
        .path_and_query()
        .map(|pq| pq.as_str().to_string())
        .unwrap_or_else(|| "/".to_string());

    // 1. Ephemeral grant token
    let dummy_token = extract_dummy_token(req.headers());
    let Some(grant) = dummy_token.as_ref().and_then(|t| hub.lookup(t)) else {
        emit_event(&state, &hub, "unknown", &method, &host, &path, "DENIED_AUTH", None,
            Some("missing or invalid fox-eph ephemeral grant token".into()));
        return bad_response(StatusCode::FORBIDDEN, "egress denied: invalid ephemeral grant");
    };

    // 2. Policy match (method/host/path-prefix)
    let matched = grant.policy.match_rule(method.as_str(), &host, &path).cloned();
    let Some(rule) = matched else {
        let allowed_all = grant.policy.default_action == "allow";
        if !allowed_all {
            emit_event(&state, &hub, &grant.run_id, &method, &host, &path, "DENIED_POLICY", None,
                Some(format!("no egress rule permits {method} {host}{path}")));
            return bad_response(StatusCode::FORBIDDEN, "egress denied by fox.os/v1alpha1 policy");
        }
        // default_action=allow: audit-only mode, forward without injection.
        return forward_upstream(state, hub, grant, None, &host, port, use_tls, method, &path_and_query, req).await;
    };

    // 2b. Web etiquette (robots/llms) + per-domain rate cap
    if rule.enforce_etiquette {
        hub.ensure_etiquette(&state.client, &host, port).await;
        if let Err(reason) = hub.check_etiquette(&host, &path) {
            emit_event(&state, &hub, &grant.run_id, &method, &host, &path, "DENIED_ETIQUETTE", rule.secret_ref.clone(), Some(reason));
            return bad_response(StatusCode::FORBIDDEN, "egress denied by web etiquette (robots/llms)");
        }
    }
    if let Some(cap) = rule.rate_per_minute {
        if !hub.rate_allow(&grant.run_id, &host, cap) {
            emit_event(&state, &hub, &grant.run_id, &method, &host, &path, "DENIED_POLICY", rule.secret_ref.clone(),
                Some(format!("rate limit exceeded for {host} ({cap}/min)")));
            return bad_response(StatusCode::TOO_MANY_REQUESTS, "egress rate limit exceeded");
        }
    }

    // 3. Body + airlock
    let (mut parts, body) = req.into_parts();
    let collected = match body.collect().await {
        Ok(c) => c.to_bytes(),
        Err(_) => return bad_response(StatusCode::BAD_REQUEST, "failed reading outbound payload"),
    };
    if collected.len() > MAX_BODY_BYTES {
        emit_event(&state, &hub, &grant.run_id, &method, &host, &path, "DENIED_AIRLOCK", rule.secret_ref.clone(),
            Some(format!("payload {} bytes exceeds mediation cap", collected.len())));
        return bad_response(StatusCode::FORBIDDEN, "egress denied: payload too large");
    }
    if rule.airlock_inspect {
        let text = String::from_utf8_lossy(&collected);
        if credential_leak_hit(&text) {
            emit_event(&state, &hub, &grant.run_id, &method, &host, &path, "DENIED_AIRLOCK", rule.secret_ref.clone(),
                Some("credential exfiltration signature in outbound payload".into()));
            return bad_response(StatusCode::FORBIDDEN, "egress denied by Fox Prompt Airlock");
        }
        if fox_core::airlock::is_injection(&text) {
            emit_event(&state, &hub, &grant.run_id, &method, &host, &path, "DENIED_AIRLOCK", rule.secret_ref.clone(),
                Some("prompt airlock detected injection/exfiltration pattern in outbound payload".into()));
            return bad_response(StatusCode::FORBIDDEN, "egress denied by Fox Prompt Airlock");
        }
    }

    // 4. Scrub dummy, inject real secret (zeroized after use)
    scrub_dummy_headers(&mut parts.headers, &grant.dummy_token);
    if let (Some(secret_ref), Some(header_name)) = (&rule.secret_ref, &rule.inject_header) {
        match resolve_secret_zeroized(secret_ref) {
            Ok(secret_val) => {
                let formatted = match &rule.inject_prefix {
                    Some(prefix) => Zeroizing::new(format!("{prefix}{}", *secret_val)),
                    None => secret_val,
                };
                let (Ok(h_name), Ok(h_val)) = (
                    HeaderName::from_bytes(header_name.as_bytes()),
                    HeaderValue::from_str(&formatted),
                ) else {
                    return bad_response(StatusCode::INTERNAL_SERVER_ERROR, "invalid injection header config");
                };
                parts.headers.insert(h_name, h_val);
            }
            Err(err) => {
                emit_event(&state, &hub, &grant.run_id, &method, &host, &path, "DENIED_AUTH", Some(secret_ref.clone()),
                    Some(format!("secret broker fail-closed: {err}")));
                return bad_response(StatusCode::BAD_GATEWAY, "secret broker fail-closed");
            }
        }
    }

    // 4b. Outbound attestation (fox.os/attestation/v1) when the rule asks.
    if rule.attest {
        if let Err(e) = inject_attestation(&hub, &grant, &mut parts.headers, &host) {
            emit_event(&state, &hub, &grant.run_id, &method, &host, &path, "DENIED_AUTH", rule.secret_ref.clone(),
                Some(format!("attestation signing failed (fail-closed): {e}")));
            return bad_response(StatusCode::BAD_GATEWAY, "attestation signer fail-closed");
        }
    }

    // 5. Forward upstream
    forward_with_parts(state, hub, grant, rule.secret_ref.clone(), &host, port, use_tls, method, &path_and_query, parts, collected).await
}

async fn forward_upstream(
    state: AppState,
    hub: Arc<EgressHub>,
    grant: EphemeralGrant,
    secret_ref: Option<String>,
    host: &str,
    port: u16,
    use_tls: bool,
    method: Method,
    path_and_query: &str,
    req: Request<Incoming>,
) -> Response<Full<Bytes>> {
    let (mut parts, body) = req.into_parts();
    scrub_dummy_headers(&mut parts.headers, &grant.dummy_token);
    let collected = match body.collect().await {
        Ok(c) => c.to_bytes(),
        Err(_) => return bad_response(StatusCode::BAD_REQUEST, "failed reading outbound payload"),
    };
    forward_with_parts(state, hub, grant, secret_ref, host, port, use_tls, method, path_and_query, parts, collected).await
}

#[allow(clippy::too_many_arguments)]
async fn forward_with_parts(
    state: AppState,
    hub: Arc<EgressHub>,
    grant: EphemeralGrant,
    secret_ref: Option<String>,
    host: &str,
    port: u16,
    use_tls: bool,
    method: Method,
    path_and_query: &str,
    parts: hyper::http::request::Parts,
    body: Bytes,
) -> Response<Full<Bytes>> {
    let scheme = if use_tls { "https" } else { "http" };
    let url = format!("{scheme}://{host}:{port}{path_and_query}");
    let mut rb = state.client.request(method.clone(), &url);
    for (k, v) in parts.headers.iter() {
        let lk = k.as_str().to_ascii_lowercase();
        if lk == "proxy-connection" || lk == "proxy-authorization" || lk == "host" {
            continue;
        }
        rb = rb.header(k.as_str(), v);
    }
    let resp = rb.body(body.to_vec()).send().await;
    match resp {
        Ok(resp) => {
            let status = StatusCode::from_u16(resp.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
            let mut builder = Response::builder().status(status);
            for (k, v) in resp.headers().iter() {
                let lk = k.as_str().to_ascii_lowercase();
                if lk == "content-length" || lk == "transfer-encoding" || lk == "connection" {
                    continue;
                }
                builder = builder.header(k.as_str(), v);
            }
            let bytes = match resp.bytes().await {
                Ok(b) => b,
                Err(_) => Bytes::new(),
            };
            emit_event(&state, &hub, &grant.run_id, &method, host,
                path_and_query.split('?').next().unwrap_or(path_and_query),
                "ALLOWED", secret_ref, None);
            match builder.body(Full::new(bytes)) {
                Ok(r) => r,
                Err(_) => bad_response(StatusCode::BAD_GATEWAY, "invalid upstream response"),
            }
        }
        Err(err) => {
            emit_event(&state, &hub, &grant.run_id, &method, host,
                path_and_query.split('?').next().unwrap_or(path_and_query),
                "DENIED_POLICY", secret_ref, Some(format!("upstream error: {err}")));
            bad_response(StatusCode::BAD_GATEWAY, "upstream connection error")
        }
    }
}

async fn handle_tls_tunnel(
    state: AppState,
    hub: Arc<EgressHub>,
    upgraded: hyper::upgrade::Upgraded,
    authority: String,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) if p.chars().all(|c| c.is_ascii_digit()) => (h.to_string(), p.parse::<u16>().unwrap_or(443)),
        _ => (authority.clone(), 443),
    };
    let server_cfg = hub.server_config_for_host(&host)?;
    let acceptor = TlsAcceptor::from(server_cfg);
    let tls_stream = acceptor.accept(TokioIo::new(upgraded)).await?;
    let io = TokioIo::new(tls_stream);
    let host_clone = host.clone();
    let svc = service_fn(move |inner_req: Request<Incoming>| {
        let st = state.clone();
        let hb = hub.clone();
        let h = host_clone.clone();
        async move { Ok::<_, hyper::Error>(mediate_http_request(st, hb, inner_req, h, port, true).await) }
    });
    http1::Builder::new().serve_connection(io, svc).await?;
    Ok(())
}

async fn handle_proxy_request(
    state: AppState,
    hub: Arc<EgressHub>,
    req: Request<Incoming>,
) -> Result<Response<Full<Bytes>>, hyper::Error> {
    if req.method() == Method::CONNECT {
        let authority = match req.uri().authority() {
            Some(a) => a.to_string(),
            None => return Ok(bad_response(StatusCode::BAD_REQUEST, "missing CONNECT authority")),
        };
        let st = state.clone();
        let hb = hub.clone();
        tokio::spawn(async move {
            match hyper::upgrade::on(req).await {
                Ok(upgraded) => {
                    if let Err(err) = handle_tls_tunnel(st, hb, upgraded, authority).await {
                        tracing::debug!(?err, "egress TLS tunnel terminated");
                    }
                }
                Err(err) => tracing::warn!(?err, "egress CONNECT upgrade failed"),
            }
        });
        return Ok(Response::builder().status(StatusCode::OK).body(Full::new(Bytes::new())).unwrap());
    }
    let host = req
        .uri()
        .host()
        .map(|h| h.to_string())
        .or_else(|| req.headers().get(HOST).and_then(|v| v.to_str().ok()).map(|s| s.split(':').next().unwrap_or(s).to_string()))
        .unwrap_or_default();
    let has_explicit_port = req.uri().port_u16().is_some();
    let port = req.uri().port_u16().unwrap_or(80);
    let _ = has_explicit_port;
    Ok(mediate_http_request(state, hub, req, host, port, false).await)
}

/// Bind the mediation proxy on an ephemeral loopback port and serve until
/// the process exits. Returns the bound address (also stored in the hub).
pub async fn start_egress_proxy(state: AppState) -> Result<SocketAddr, Box<dyn std::error::Error + Send + Sync>> {
    // rustls needs a process-wide crypto provider before building configs.
    let _ = rustls::crypto::ring::default_provider().install_default();
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let local_addr = listener.local_addr()?;
    state.egress.set_addr(local_addr);
    let hub = state.egress.clone();
    tokio::spawn(async move {
        loop {
            let Ok((stream, _peer)) = listener.accept().await else { continue };
            let st = state.clone();
            let hb = hub.clone();
            tokio::spawn(async move {
                let io = TokioIo::new(stream);
                let svc = service_fn(move |req| handle_proxy_request(st.clone(), hb.clone(), req));
                if let Err(err) = http1::Builder::new()
                    .preserve_header_case(true)
                    .title_case_headers(true)
                    .serve_connection(io, svc)
                    .with_upgrades()
                    .await
                {
                    tracing::debug!(?err, "egress proxy connection closed");
                }
            });
        }
    });
    Ok(local_addr)
}
