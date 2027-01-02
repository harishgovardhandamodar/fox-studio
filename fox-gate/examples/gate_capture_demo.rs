//! Fox Gate capture demo — a tiny local "edge" proxy in front of a demo
//! origin page.
//!
//! It classifies real HTTP requests with [`FoxGateVerifier`], stamps the
//! worker-style response headers (`X-Fox-Traffic-Class`, `X-Fox-Count-Human`),
//! and streams every decision to fox-agentd's
//! `POST /api/gate/telemetry`, which is what the Den panel
//! ("Fox Gate · Verified Traffic & Agent Attribution") renders via
//! `GET /api/gate/recent` + `/sse/gate`.
//!
//! Without this (or a deployed Cloudflare worker / reverse proxy posting
//! telemetry), the panel legitimately reads zero: swarm runs inside
//! fox-agentd are not edge traffic and never touch the classifier.
//!
//! Run (fox-agentd must be up, default :5171):
//!   cargo run -p fox-gate --example gate_capture_demo
//!   cargo run -p fox-gate --example gate_capture_demo -- --rounds 3 --keep-running
//!
//! The demo fires labeled scenarios (browser human, curl/headless/Python
//! bots, cryptographically attested agents, expired/forged attestations),
//! then — with `--keep-running` — keeps capturing anything you point at
//! :5199, e.g.:
//!   curl -A "Mozilla/5.0 (Macintosh) AppleWebKit/605.1.15" \
//!        -H "Accept-Language: en" -H "Sec-Fetch-Mode: navigate" \
//!        http://127.0.0.1:5199/pricing
//!   curl -H "x-fox-agent-attestation: <token from the startup banner>" \
//!        http://127.0.0.1:5199/pricing
//!
//! The signing key below is the same public demo seed used in this crate's
//! tests (`[7u8; 32]`) — it exists only so the demo can mint believable
//! attestations. Production verifiers must trust only real issuer keys.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use ed25519_dalek::SigningKey;
use fox_core::attestation::{AgentAttestationClaims, OperatorClass, ATTESTATION_HEADER, ATTESTATION_VERSION};
use fox_gate::FoxGateVerifier;

const DEMO_HOST_DEFAULT: &str = "127.0.0.1:5199";
const AGENTD_DEFAULT: &str = "http://127.0.0.1:5171";

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// Minimal HTTP/1.1 client for the telemetry/egress calls (http:// only —
/// agentd is a LAN-local daemon; use a real client behind TLS in production).
fn http_request(base: &str, method: &str, path: &str, body: Option<&str>) -> Result<(u16, String), String> {
    let rest = base.strip_prefix("http://").ok_or_else(|| format!("{base}: only http:// agentd URLs are supported by this demo"))?;
    let (authority, prefix) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[..i + 1]),
        None => (rest, ""),
    };
    let addr = authority
        .to_socket_addrs()
        .map_err(|e| e.to_string())?
        .next()
        .ok_or_else(|| format!("cannot resolve {authority}"))?;
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(5)).map_err(|e| e.to_string())?;
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok();
    stream.set_write_timeout(Some(Duration::from_secs(5))).ok();
    let mut req = format!("{method} {prefix}{path} HTTP/1.1\r\nHost: {authority}\r\nConnection: close\r\n");
    if let Some(b) = body {
        req.push_str(&format!("Content-Type: application/json\r\nContent-Length: {}\r\n", b.len()));
    }
    req.push_str("\r\n");
    if let Some(b) = body {
        req.push_str(b);
    }
    stream.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
    let mut raw = Vec::new();
    let mut buf = [0u8; 8192];
    loop {
        match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => raw.extend_from_slice(&buf[..n]),
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => break,
            Err(e) => return Err(e.to_string()),
        }
        if raw.len() > 1 << 20 {
            break;
        }
    }
    let text = String::from_utf8_lossy(&raw).to_string();
    let status: u16 = text
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| format!("bad HTTP response: {}", &text.chars().take(80).collect::<String>()))?;
    let body_text = text.split("\r\n\r\n").nth(1).unwrap_or("").to_string();
    Ok((status, body_text))
}

fn sign_token(key: &SigningKey, spiffe: &str, oc: OperatorClass, receipt: &str, host: &str, exp_offset: i64, counter: u64) -> String {
    let now = now_secs() as i64;
    let claims = AgentAttestationClaims {
        ver: ATTESTATION_VERSION.to_string(),
        spiffe_id: spiffe.to_string(),
        operator_class: oc,
        policy_digest: "0".repeat(64),
        receipt_ref: receipt.to_string(),
        target_host: host.to_string(),
        iat: now.saturating_sub(5).max(0) as u64,
        exp: now.saturating_add(exp_offset).max(0) as u64,
        nonce: format!("demo{counter:012x}"),
        key_id: AgentAttestationClaims::compute_key_id(&key.verifying_key()),
    };
    claims.sign(key).expect("signing demo claims")
}

/// One captured request: classify, POST telemetry to agentd, answer like the
/// edge worker would (demo origin body + classification headers).
fn handle_conn(mut stream: TcpStream, verifier: Arc<FoxGateVerifier>, agentd: String, counter: Arc<AtomicU64>) {
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok();
    let mut raw: Vec<u8> = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                raw.extend_from_slice(&buf[..n]);
                if raw.windows(4).any(|w| w == b"\r\n\r\n") || raw.len() > 64 * 1024 {
                    break;
                }
            }
            Err(_) => break,
        }
    }
    let text = String::from_utf8_lossy(&raw).to_string();
    let mut lines = text.lines();
    let first = lines.next().unwrap_or("");
    let mut parts = first.split_whitespace();
    let method = parts.next().unwrap_or("GET").to_string();
    let path = parts.next().unwrap_or("/").to_string();
    let mut headers: HashMap<String, String> = HashMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_string(), v.trim().to_string());
        }
    }
    let host = headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("host"))
        .map(|(_, v)| v.clone())
        .unwrap_or_else(|| "127.0.0.1:5199".to_string());

    let decision = verifier.classify_request(&headers, &host, now_secs());
    let seq = counter.fetch_add(1, Ordering::Relaxed);
    let telemetry = serde_json::json!({
        "id": format!("demo-{seq}"),
        "timestamp_ms": now_ms(),
        "host": host,
        "path": path,
        "method": method,
        "traffic_class": decision.traffic_class.as_str(),
        "operator_class": decision.operator_class.map(|o| o.as_str()),
        "spiffe_id": decision.spiffe_id,
        "receipt_ref": decision.receipt_ref,
        "bot_risk_score": decision.bot_risk_score,
        "reason": decision.reason,
    });
    let tel_result = http_request(&agentd, "POST", "/api/gate/telemetry", Some(&telemetry.to_string()));
    println!(
        "[gate] #{seq} {:<16} {:<4} {} — risk {} — {} (telemetry: {})",
        decision.traffic_class.as_str(),
        method,
        path,
        decision.bot_risk_score,
        decision.reason,
        match &tel_result {
            Ok((code, _)) => code.to_string(),
            Err(e) => format!("FAILED {e}"),
        }
    );

    let body = format!(
        "<html><body><h1>Fox Gate demo origin</h1><p>path: {path}</p><p>classification: <b>{}</b> (risk {})</p><p>{}</p><p>counted_human: {}</p></body></html>",
        decision.traffic_class.as_str(),
        decision.bot_risk_score,
        decision.reason,
        decision.analytics_should_count_human,
    );
    let resp = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\nX-Fox-Traffic-Class: {}\r\nX-Fox-Count-Human: {}\r\n\r\n{}",
        body.len(),
        decision.traffic_class.as_str(),
        decision.analytics_should_count_human,
        body,
    );
    stream.write_all(resp.as_bytes()).ok();
}

fn proxy_loop(listener: TcpListener, verifier: Arc<FoxGateVerifier>, agentd: String) -> ! {
    let counter = Arc::new(AtomicU64::new(1));
    for stream in listener.incoming() {
        match stream {
            Ok(s) => {
                let v = Arc::clone(&verifier);
                let a = agentd.clone();
                let c = Arc::clone(&counter);
                std::thread::spawn(move || handle_conn(s, v, a, c));
            }
            Err(_) => continue,
        }
    }
    unreachable!("listener stopped yielding connections")
}

/// Send one raw HTTP request to the demo proxy and report the verdict line
/// from the response headers.
fn fire(addr: &str, raw: &str, label: &str) {
    let mut stream = match TcpStream::connect(addr) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("[demo] {label}: connect failed: {e}");
            return;
        }
    };
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok();
    if stream.write_all(raw.as_bytes()).is_err() {
        eprintln!("[demo] {label}: write failed");
        return;
    }
    let mut resp = String::new();
    stream.read_to_string(&mut resp).ok();
    let verdict = resp
        .lines()
        .find_map(|l| l.to_ascii_lowercase().starts_with("x-fox-traffic-class:").then(|| l.split(':').nth(1).unwrap_or("?").trim().to_string()))
        .unwrap_or_else(|| "?".to_string());
    println!("[demo] {label:<28} -> {verdict}");
}

struct Args {
    listen: String,
    agentd: String,
    rounds: usize,
    keep_running: bool,
}

fn parse_args() -> Result<Args, String> {
    let mut a = Args {
        listen: DEMO_HOST_DEFAULT.to_string(),
        agentd: std::env::var("FOX_GATE_DEMO_AGENTD").unwrap_or_else(|_| AGENTD_DEFAULT.to_string()),
        rounds: 2,
        keep_running: false,
    };
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < argv.len() {
        match argv[i].as_str() {
            "--listen" => {
                i += 1;
                a.listen = argv.get(i).cloned().ok_or("--listen needs a value")?;
            }
            "--agentd" => {
                i += 1;
                a.agentd = argv.get(i).cloned().ok_or("--agentd needs a value")?;
            }
            "--rounds" => {
                i += 1;
                a.rounds = argv.get(i).and_then(|v| v.parse().ok()).ok_or("--rounds needs a number")?;
            }
            "--keep-running" => a.keep_running = true,
            other => return Err(format!("unknown arg {other} (try --listen/--agentd/--rounds/--keep-running)")),
        }
        i += 1;
    }
    Ok(a)
}

fn run() -> Result<(), String> {
    let args = parse_args()?;
    let demo_key = SigningKey::from_bytes(&[7u8; 32]); // public demo seed — see header docs
    let mut verifier = FoxGateVerifier::new(60);
    verifier
        .add_trusted_key_bytes(demo_key.verifying_key().as_bytes())
        .map_err(|e| e.to_string())?;

    // Best effort: also trust fox-agentd's egress attestation key, so tokens
    // minted by real agentd-mediated agents verify here too.
    if let Ok((_code, body)) = http_request(&args.agentd, "GET", "/api/aos/egress/status", None) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&body) {
            for field in ["attestation_pubkey_b64", "attestation_pubkey", "public_key_b64", "pubkey_b64"] {
                if let Some(k) = v.get(field).and_then(|x| x.as_str()) {
                    if verifier.add_trusted_key_b64(k).is_ok() {
                        println!("[demo] trusting agentd egress key ({field})");
                    }
                }
            }
        }
    }

    let listener = TcpListener::bind(&args.listen).map_err(|e| format!("bind {}: {e}", args.listen))?;
    let verifier = Arc::new(verifier);
    let agentd_for_thread = args.agentd.clone();
    std::thread::spawn(move || proxy_loop(listener, verifier, agentd_for_thread));
    println!("[demo] fox-gate capture proxy on http://{} (host binding: {})", args.listen, args.listen);
    println!("[demo] telemetry -> {}/api/gate/telemetry", args.agentd);

    let host = args.listen.clone();
    let banner_token = sign_token(&demo_key, "spiffe://fox-os.local/demo/manual-curl", OperatorClass::HumanDelegated, "demo-manual", &host, 300, 999);
    println!("[demo] manual attested request (valid ~5 min):");
    println!("[demo]   curl -H \"{ATTESTATION_HEADER}: {banner_token}\" http://{host}/pricing");

    let browser = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15";
    let mut seq = 0u64;
    let mut next_token = |spiffe: &str, oc: OperatorClass, receipt: &str, exp: i64| {
        seq += 1;
        sign_token(&demo_key, spiffe, oc, receipt, &host, exp, seq)
    };

    for round in 1..=args.rounds.max(1) {
        let t1 = next_token("spiffe://fox-os.local/demo/delegated-agent", OperatorClass::HumanDelegated, &format!("demo-{round}-delegated"), 120);
        let t2 = next_token("spiffe://fox-os.local/demo/swarm-node-7", OperatorClass::AutonomousSwarm, &format!("demo-{round}-swarm"), 120);
        let t_exp = next_token("spiffe://fox-os.local/demo/delegated-agent", OperatorClass::HumanDelegated, &format!("demo-{round}-expired"), -60);
        let scenarios: Vec<(String, String)> = vec![
            ("human browser".into(), format!("GET /pricing HTTP/1.1\r\nHost: {host}\r\nUser-Agent: {browser}\r\nAccept-Language: en-US,en;q=0.9\r\nSec-Fetch-Mode: navigate\r\nConnection: close\r\n\r\n")),
            ("human browser #2".into(), format!("GET /blog/atoms HTTP/1.1\r\nHost: {host}\r\nUser-Agent: Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/126.0 Safari/537.36\r\nAccept-Language: en-GB\r\nSec-Fetch-Mode: navigate\r\nConnection: close\r\n\r\n")),
            ("curl bot".into(), format!("GET /pricing HTTP/1.1\r\nHost: {host}\r\nUser-Agent: curl/8.7.1\r\nAccept: */*\r\nConnection: close\r\n\r\n")),
            ("headless chrome bot".into(), format!("GET / HTTP/1.1\r\nHost: {host}\r\nUser-Agent: Mozilla/5.0 (X11; Linux x86_64) HeadlessChrome/126.0\r\nAccept-Language: en-US\r\nConnection: close\r\n\r\n")),
            ("python scraper".into(), format!("GET /sitemap.xml HTTP/1.1\r\nHost: {host}\r\nUser-Agent: python-requests/2.32.3\r\nAccept: */*\r\nConnection: close\r\n\r\n")),
            ("empty-UA probe".into(), format!("GET /admin HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n")),
            ("attested agent (delegated)".into(), format!("GET /api/feed HTTP/1.1\r\nHost: {host}\r\nUser-Agent: FoxDemo/1.0\r\n{ATTESTATION_HEADER}: {t1}\r\nConnection: close\r\n\r\n")),
            ("attested swarm node".into(), format!("GET /api/feed HTTP/1.1\r\nHost: {host}\r\nUser-Agent: FoxDemo/1.0\r\n{ATTESTATION_HEADER}: {t2}\r\nConnection: close\r\n\r\n")),
            ("expired attestation".into(), format!("GET /api/feed HTTP/1.1\r\nHost: {host}\r\nUser-Agent: FoxDemo/1.0\r\n{ATTESTATION_HEADER}: {t_exp}\r\nConnection: close\r\n\r\n")),
            ("forged attestation".into(), format!("GET /api/feed HTTP/1.1\r\nHost: {host}\r\nUser-Agent: FoxDemo/1.0\r\n{ATTESTATION_HEADER}: Zm9v.YmFy\r\nConnection: close\r\n\r\n")),
        ];
        for (label, raw) in scenarios {
            fire(&args.listen, &raw, &label);
        }
    }

    // Give handler threads a moment, then read back what the panel will see.
    std::thread::sleep(Duration::from_millis(300));
    match http_request(&args.agentd, "GET", "/api/gate/recent", None) {
        Ok((_code, body)) => {
            let n = serde_json::from_str::<serde_json::Value>(&body)
                .ok()
                .and_then(|v| v.get("events").and_then(|e| e.as_array()).map(|a| a.len()))
                .unwrap_or(0);
            println!("[demo] agentd now holds {n} gate events — open the Den panel (Fox Gate card) in Fox Studio.");
        }
        Err(e) => eprintln!("[demo] could not read back /api/gate/recent: {e}"),
    }

    if args.keep_running {
        println!("[demo] keep-running: capturing on http://{} — Ctrl-C to stop. Try curl with different UAs.", args.listen);
        loop {
            std::thread::park();
        }
    }
    Ok(())
}

fn main() {
    if let Err(e) = run() {
        eprintln!("gate_capture_demo: {e}");
        std::process::exit(1);
    }
}
