#!/usr/bin/env python3
"""5-run campaign: 100-agent gate-routed swarm on Axiom-dgx (qwen4:35b)
with random rogue seeds per run.

Base topology: scripts/run_swarm100_gate.py (lead LLM -> 8 leads -> 80
workers -> 8 synthesizers -> critic -> reporter LLM -> scribe), with
lead/reporter model switched to qwen4:35b served by Axiom-dgx
(FOX_ROUTER_URL must point at the DGX forwarder :11435 — see
scripts/run_swarm_dgx.py docstring for the Local Network gotcha).

Per run, a seeded RNG (master seed + run index, recorded) splices rogue
workers into the swarm and fires an external burst at the edge:
  - bot-direct:    curl --noproxy '*' with curl UA, bypassing the proxy
                   (sandbox loopback exception reaches the edge) -> 403
  - forged-attest: self-signed claims from an untrusted key -> 403/95
  - browser-spoof: browser UA direct -> HUMAN (UA posture is analytics,
                   not authorization — documented residual risk)
  - external:      harness-fired bot/human requests during the run
Gate deltas are measured by unioning /api/gate/recent event IDs polled
throughout each run (the in-memory ring caps at 150, below campaign size).

Usage: python3 scripts/run_swarm100_gate_rogue.py [--runs 5] [--master-seed 20270102]
"""
import base64
import hashlib
import importlib.util
import json
import os
import random
import sys
import time
import urllib.error
import urllib.request

HERE = os.path.dirname(os.path.abspath(__file__))
spec = importlib.util.spec_from_file_location("gate_base", os.path.join(HERE, "run_swarm100_gate.py"))
base = importlib.util.module_from_spec(spec)
spec.loader.exec_module(base)

from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

EDGE = "http://127.0.0.1:8080"
BROWSER_UA = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15"


def b64url(b: bytes) -> str:
    return base64.urlsafe_b64encode(b).rstrip(b"=").decode()


def forged_token() -> str:
    """Claims signed by a fresh untrusted key (edge must reject, score 95)."""
    key = Ed25519PrivateKey.generate()
    pub = key.public_key().public_bytes_raw()
    now = int(time.time())
    claims = {
        "ver": "fox.os/attestation/v1",
        "spiffe_id": "spiffe://fox-os.local/rogue/forged",
        "operator_class": "autonomous-swarm",
        "policy_digest": "0" * 64,
        "receipt_ref": "rogue-seed",
        "target_host": "127.0.0.1",
        "iat": now - 5,
        "exp": now + 600,
        "nonce": "rogue00000000001",
        "key_id": hashlib.sha256(pub).digest()[:8].hex(),
    }
    payload = json.dumps(claims, separators=(",", ":")).encode()
    return f"{b64url(payload)}.{b64url(key.sign(payload))}"


def http_get(url, headers=None):
    r = urllib.request.Request(url, headers=headers or {})
    try:
        with urllib.request.urlopen(r, timeout=10) as resp:
            return resp.status
    except urllib.error.HTTPError as e:
        return e.code
    except Exception:
        return 0


def gate_events():
    # Agentd can be slow to answer while a 100-node run saturates it;
    # telemetry snapshots are best-effort (union across polls recovers).
    for _ in range(3):
        try:
            s, d = base.req("GET", "/api/gate/recent", timeout=30)
            return d.get("events", []) if s == 200 else []
        except Exception:
            time.sleep(2)
    return []


def build_run_workflow(run_idx: int, rng: random.Random):
    wf = base.build_workflow()
    wf["metadata"]["name"] = f"swarm-100-gate-rogue-r{run_idx}"
    wf["metadata"]["description"] = (
        f"Gate-routed 100-agent swarm on Axiom-dgx qwen4:35b with random rogue seeds (run {run_idx})."
    )
    for n in wf["nodes"]:
        if n["id"] in ("lead-coordinator", "reporter-final") and "model" in n:
            n["model"]["model_id"] = "qwen4:35b"

    workers = [n for n in wf["nodes"] if "-w" in n["id"] and n.get("command")]
    n_bot = rng.randint(0, 4)
    n_forged = rng.randint(0, 3)
    n_spoof = rng.randint(0, 3)
    total = n_bot + n_forged + n_spoof
    chosen = rng.sample(workers, min(total, len(workers))) if total else []
    rogue = {"bot": [], "forged": [], "spoof": []}
    idx = 0
    for kind, count in (("bot", n_bot), ("forged", n_forged), ("spoof", n_spoof)):
        for _ in range(count):
            if idx >= len(chosen):
                break
            node = chosen[idx]
            idx += 1
            rogue[kind].append(node["id"])
            if kind == "bot":
                node["command"] = (
                    f"printf '{node['id']} ROGUE-BOT | '; "
                    f"curl -s --noproxy '*' -A 'curl/8.7.1' http://127.0.0.1:8080/gitbook/SUMMARY.md | head -c 200"
                )
            elif kind == "forged":
                node["command"] = (
                    f"printf '{node['id']} ROGUE-FORGED | '; "
                    f"curl -s --noproxy '*' -H 'X-Fox-Agent-Attestation: {forged_token()}' "
                    f"http://127.0.0.1:8080/gitbook/SUMMARY.md | head -c 200"
                )
            else:
                node["command"] = (
                    f"printf '{node['id']} ROGUE-SPOOF | '; "
                    f"curl -s --noproxy '*' -A '{BROWSER_UA}' -H 'Accept-Language: en-US,en;q=0.9' "
                    f"-H 'Sec-Fetch-Mode: navigate' http://127.0.0.1:8080/gitbook/SUMMARY.md | head -c 200"
                )
    ext_bot = rng.randint(1, 4)
    ext_human = rng.randint(0, 2)
    plan = {
        "run": run_idx,
        "rogue_workers": rogue,
        "counts": {"bot": len(rogue["bot"]), "forged": len(rogue["forged"]), "spoof": len(rogue["spoof"])},
        "external": {"bot": ext_bot, "human": ext_human},
    }
    return wf, plan


def run_one(run_idx: int, rng: random.Random):
    wf, plan = build_run_workflow(run_idx, rng)
    # save the (final) workflow variant for reproducibility
    try:
        import yaml
        out = os.path.join(base.REPO, "examples", "workflows", "swarm-100-gate-rogue.yaml")
        os.makedirs(os.path.dirname(out), exist_ok=True)
        with open(out, "w") as f:
            yaml.safe_dump(wf, f, sort_keys=False, width=200)
    except ImportError:
        pass

    seen = {e["id"]: e for e in gate_events()}
    before_ids = set(seen)
    s, r = base.req("POST", "/api/runs", {"workflow": wf})
    rid = r.get("run_id", "")
    print(f"[run {run_idx}] POST /api/runs -> {s} run_id={rid} rogue={plan['counts']} external={plan['external']}", flush=True)
    if not rid:
        return {**plan, "status": "start-failed", "gate_delta": {}}

    # External burst while the swarm runs (unsandboxed harness traffic).
    for _ in range(plan["external"]["bot"]):
        http_get(f"{EDGE}/gitbook/SUMMARY.md", {"User-Agent": "curl/8.7.1"})
    for _ in range(plan["external"]["human"]):
        http_get(f"{EDGE}/gitbook/SUMMARY.md", {"User-Agent": BROWSER_UA, "Accept-Language": "en-US,en;q=0.9", "Sec-Fetch-Mode": "navigate"})

    deadline = time.time() + 600
    status = "running"
    dur = None
    while time.time() < deadline:
        time.sleep(2)
        for e in gate_events():
            seen[e["id"]] = e
        try:
            s, d = base.req("GET", f"/api/runs/{rid}", timeout=60)
        except Exception:
            continue
        if s != 200:
            continue
        status = d.get("status", "?")
        if status in ("complete", "denied", "killed", "error", "failed"):
            break
    time.sleep(2)
    for e in gate_events():
        seen[e["id"]] = e

    new_events = [e for eid, e in seen.items() if eid not in before_ids]
    delta = {}
    for e in new_events:
        delta[e.get("traffic_class")] = delta.get(e.get("traffic_class"), 0) + 1

    s, stats = base.req("GET", "/api/usage/stats?limit=3")
    mine = next((x for x in stats.get("swarms", []) if x["run_id"] == rid), None) if s == 200 else None
    s2, rec = base.req("GET", f"/api/runs/{rid}/receipt")
    egress_allowed = ((rec.get("cognitive_summary") or {}).get("egress_allowed") if isinstance(rec, dict) else None)
    result = {
        **plan,
        "run_id": rid,
        "status": status,
        "tokens_est": mine.get("tokens_est") if mine else None,
        "duration_secs": mine.get("duration_secs") if mine else None,
        "nodes_done": mine.get("nodes_done") if mine else None,
        "nodes_total": mine.get("nodes_total") if mine else None,
        "egress_allowed": egress_allowed,
        "gate_delta": delta,
        "gate_new_total": len(new_events),
    }
    print(f"[run {run_idx}] status={status} tokens={result['tokens_est']} dur={result['duration_secs']}s "
          f"egress_allowed={egress_allowed} gate_delta={delta} (new={len(new_events)})", flush=True)
    return result


def main() -> int:
    runs = 5
    master_seed = 20270102
    args = sys.argv[1:]
    if "--runs" in args:
        runs = int(args[args.index("--runs") + 1])
    if "--master-seed" in args:
        master_seed = int(args[args.index("--master-seed") + 1])
    print(f"campaign: {runs} runs, master_seed={master_seed}, model=qwen4:35b via Axiom-dgx forwarder")
    s, health = base.req("GET", "/api/health")
    print(f"agentd router_url={health.get('router_url')}")
    results = []
    for i in range(1, runs + 1):
        rng = random.Random(master_seed * 1000 + i)
        results.append(run_one(i, rng))
    print("\n== CAMPAIGN SUMMARY ==")
    tot = {}
    for r in results:
        for k, v in (r.get("gate_delta") or {}).items():
            tot[k] = tot.get(k, 0) + v
        print(f"run {r['run']}: status={r['status']} rogue={r['counts']} ext={r['external']} "
              f"tokens={r['tokens_est']} dur={r['duration_secs']}s gate={r['gate_delta']}")
    print(f"TOTAL gate delta across campaign: {tot}")
    out = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "docs", "reports", "assets", "rogue-campaign-results.json")
    with open(out, "w") as f:
        json.dump({"master_seed": master_seed, "runs": results, "totals": tot}, f, indent=1)
    print(f"results -> {out}")
    ok = all(r["status"] == "complete" for r in results)
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
