//! Cloudflare Worker entrypoint (feature `worker`, wasm32 only).
//!
//! Deploy in front of a website: attach `X-Fox-Traffic-Class` +
//! `X-Fox-Count-Human` to every request so analytics snippets can count
//! only genuine humans, and optionally 403 unattested bots at the edge.
//! Trusted attestation public keys come from the `FOX_TRUSTED_PUBKEYS`
//! worker secret (comma-separated standard-base64 Ed25519 keys — the
//! value published by fox-agentd at GET /api/aos/egress/status).

use std::collections::HashMap;

use worker::*;

use crate::{FoxGateVerifier, TrafficClass};

#[event(fetch)]
pub async fn main(req: Request, env: Env, _ctx: Context) -> Result<Response> {
    let mut verifier = FoxGateVerifier::new(60);
    if let Ok(keys_var) = env.var("FOX_TRUSTED_PUBKEYS") {
        for k in keys_var.to_string().split(',') {
            if !k.trim().is_empty() {
                let _ = verifier.add_trusted_key_b64(k);
            }
        }
    }

    let url = req.url()?;
    let host = url.host_str().unwrap_or_default().to_string();

    let mut header_map: HashMap<String, String> = HashMap::new();
    for (k, v) in req.headers() {
        header_map.insert(k.to_string(), v.to_string());
    }

    let now_secs = (Date::now().as_millis() / 1000) as u64;
    let decision = verifier.classify_request(&header_map, &host, now_secs);

    let strict_block = env
        .var("FOX_STRICT_BLOCK_BOTS")
        .map(|v| v.to_string() == "true")
        .unwrap_or(false);

    if strict_block && decision.traffic_class == TrafficClass::UnverifiedBot {
        let mut resp = Response::error(
            "Blocked by Fox Gate: unattested automated traffic. Present a valid X-Fox-Agent-Attestation header.",
            403,
        )?;
        resp.headers_mut().set("X-Fox-Traffic-Class", "UNVERIFIED_BOT")?;
        return Ok(resp);
    }

    let mut origin_headers = req.headers().clone();
    let class_str = decision.traffic_class.as_str();
    origin_headers.set("X-Fox-Traffic-Class", class_str)?;
    origin_headers.set(
        "X-Fox-Count-Human",
        if decision.analytics_should_count_human { "true" } else { "false" },
    )?;
    if let Some(spiffe) = &decision.spiffe_id {
        origin_headers.set("X-Fox-Agent-SPIFFE", spiffe)?;
    }
    if let Some(oc) = &decision.operator_class {
        origin_headers.set("X-Fox-Agent-Operator-Class", oc.as_str())?;
    }

    let mut init = RequestInit::new();
    init.with_method(req.method());
    init.with_headers(origin_headers);
    let forward_req = Request::new_with_init(url.as_str(), &init)?;

    let mut resp = Fetch::Request(forward_req).send().await?;
    resp.headers_mut().set("X-Fox-Traffic-Class", class_str)?;
    resp.headers_mut().set(
        "X-Fox-Count-Human",
        if decision.analytics_should_count_human { "true" } else { "false" },
    )?;
    Ok(resp)
}
