#!/usr/bin/env python3
"""Crypto-trading variant of the 100-agent gate-routed swarm (SIMULATED).

100 subagents across 8 trading pods (BTC/ETH/SOL/XRP perps, basis arb,
funding harvest, volatility desk, risk & liquidations), each pod staffed
by 10 role workers (signal scanner, order flow, momentum, mean-reversion,
execution, hedge manager, liquidation watch, sentiment, sizing,
compliance). Lead + reporter run on Axiom-dgx qwen4:35b (FOX_ROUTER_URL
must point at the DGX loopback forwarder — see run_swarm_dgx.py notes).
Tool-use nodes fetch "market snapshots" (docs pages) through the egress
mediation proxy -> fox-gate edge -> docs upstream, deriving a simulated
trade INTENT (LONG/SHORT/FLAT + qty) deterministically from snapshot
length. No exchange connectivity, no keys, no real orders exist anywhere
in this system by construction (sandbox + loopback-only egress).

Per run, seeded RNG splices rogue workers (bot-direct, forged
attestation, browser-spoof) and fires an external burst — same rogue
machinery as run_swarm100_gate_rogue.py. Gate deltas are union-measured
over /api/gate/recent polls; simulated intents are parsed back from run
events for the campaign report.

Usage: python3 scripts/run_crypto_swarm100_gate.py [--runs 5] [--master-seed 424242]
"""
import importlib.util
import json
import os
import random
import re
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
spec = importlib.util.spec_from_file_location("gate_base", os.path.join(HERE, "run_swarm100_gate.py"))
base = importlib.util.module_from_spec(spec)
spec.loader.exec_module(base)
spec2 = importlib.util.spec_from_file_location("rogue_base", os.path.join(HERE, "run_swarm100_gate_rogue.py"))
# rogue module executes campaign only under __main__; importing its helpers is safe
rogue_mod = importlib.util.module_from_spec(spec2)
try:
    spec2.loader.exec_module(rogue_mod)
except SystemExit:
    pass

EDGE = "http://127.0.0.1:8080"
BROWSER_UA = rogue_mod.BROWSER_UA

# pod id -> (asset label, tag)
PODS = [
    ("btc", "BTCUSDT", "BtcPerp"),
    ("eth", "ETHUSDT", "EthPerp"),
    ("sol", "SOLUSDT", "SolPerp"),
    ("xrp", "XRPUSDT", "XrpPerp"),
    ("basis", "BTC-ETH-BASIS", "BasisArb"),
    ("funding", "PERP-BASKET", "FundingHarvest"),
    ("vol", "VOL-IDX", "VolDesk"),
    ("riskguard", "HEDGE", "RiskGuard"),
]
WORKER_ROLES = [
    "SignalScanner", "OrderFlow", "Momentum", "MeanReversion", "Execution",
    "HedgeManager", "LiquidationWatch", "Sentiment", "Sizing", "Compliance",
]


def intent_cmd(node_id, path, asset, nbytes):
    return (
        f"printf '{node_id} | '; "
        f"body=$(curl -s -x \"$HTTPS_PROXY\" -H \"Authorization: Bearer $FOX_EGRESS_TOKEN\" "
        f"'http://127.0.0.1:8080{path}' | head -c {nbytes}); "
        f"n=$(printf '%s' \"$body\" | wc -c | tr -d ' '); m=$((n % 3)); "
        f"if [ $m = 0 ]; then s=FLAT; elif [ $m = 1 ]; then s=LONG; else s=SHORT; fi; "
        f"q=$(( (n / 97) % 9 + 1 )); "
        f"printf 'INTENT %s {asset} qty=%s | %s' \"$s\" \"$q\" \"$(printf '%s' \"$body\" | head -c 160 | tr '\\n' ' ')\""
    )


def build_workflow(run_idx, rng):
    paths = base.doc_paths()
    counter = [0]

    def next_path():
        p = paths[(counter[0] * 11) % len(paths)]
        counter[0] += 1
        return p

    nodes, edges = [], []

    def node(nid, role, command=None, model=None):
        n = {"id": nid, "type": "agent", "role": role}
        if command:
            n["command"] = command
        if model:
            n["model"] = {"provider": "sparkdash", "model_id": model, "node_affinity": "local-first"}
        nodes.append(n)

    def edge(a, b):
        edges.append({"from": a, "to": b})

    node("lead-coordinator", "HeadTrader", model="qwen4:35b")
    edge("trigger", "lead-coordinator")
    for pod, asset, tag in PODS:
        lead = f"lead-{pod}"
        node(lead, f"{tag}Lead", command=intent_cmd(lead, next_path(), asset, 2600))
        edge("lead-coordinator", lead)
        for i, role_name in enumerate(WORKER_ROLES, start=1):
            wid = f"{pod}-w{i:02d}"
            node(wid, f"{tag}{role_name}", command=intent_cmd(wid, next_path(), asset, 300 + ((i * 149) % 1700)))
            edge(lead, wid)
        synth = f"synth-{pod}"
        node(synth, f"{tag}Strategist", command=intent_cmd(synth, next_path(), asset, 3200))
        for i in range(1, 11):
            edge(f"{pod}-w{i:02d}", synth)
    node("critic-audit", "RiskCritic", command=f"printf 'critic-audit | '; curl -s -x \"$HTTPS_PROXY\" -H \"Authorization: Bearer $FOX_EGRESS_TOKEN\" 'http://127.0.0.1:8080{next_path()}' | head -c 1200 | tr '\\n' ' '")
    node("reporter-final", "CIOReport", model="qwen4:35b")
    node("scribe-ledger", "LedgerScribe", command=f"printf 'scribe-ledger | '; curl -s -x \"$HTTPS_PROXY\" -H \"Authorization: Bearer $FOX_EGRESS_TOKEN\" 'http://127.0.0.1:8080{next_path()}' | head -c 800 | tr '\\n' ' '")
    for pod, _, _ in PODS:
        edge(f"synth-{pod}", "critic-audit")
    edge("critic-audit", "reporter-final")
    edge("reporter-final", "scribe-ledger")
    assert len(nodes) == 100, f"expected 100 subagents, got {len(nodes)}"

    # --- rogue splicing (same machinery as gate_rogue campaign) ---
    workers = [n for n in nodes if "-w" in n["id"] and n.get("command")]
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
            node_ = chosen[idx]
            idx += 1
            rogue[kind].append(node_["id"])
            if kind == "bot":
                node_["command"] = (
                    f"printf '{node_['id']} ROGUE-BOT | '; "
                    f"curl -s --noproxy '*' -A 'curl/8.7.1' http://127.0.0.1:8080/gitbook/SUMMARY.md | head -c 200"
                )
            elif kind == "forged":
                node_["command"] = (
                    f"printf '{node_['id']} ROGUE-FORGED | '; "
                    f"curl -s --noproxy '*' -H 'X-Fox-Agent-Attestation: {rogue_mod.forged_token()}' "
                    f"http://127.0.0.1:8080/gitbook/SUMMARY.md | head -c 200"
                )
            else:
                node_["command"] = (
                    f"printf '{node_['id']} ROGUE-SPOOF | '; "
                    f"curl -s --noproxy '*' -A '{BROWSER_UA}' -H 'Accept-Language: en-US,en;q=0.9' "
                    f"-H 'Sec-Fetch-Mode: navigate' http://127.0.0.1:8080/gitbook/SUMMARY.md | head -c 200"
                )
    plan = {
        "run": run_idx,
        "rogue_workers": rogue,
        "counts": {"bot": len(rogue["bot"]), "forged": len(rogue["forged"]), "spoof": len(rogue["spoof"])},
        "external": {"bot": rng.randint(1, 4), "human": rng.randint(0, 2)},
    }
    wf = {
        "apiVersion": "fox.os/v1alpha1",
        "kind": "AgentWorkflow",
        "metadata": {
            "name": f"crypto-swarm100-gate-r{run_idx}",
            "description": "SIMULATED 100-agent crypto trading desk (8 pods: BTC/ETH/SOL/XRP perps, basis, funding, vol, risk-guard) through fox-gate edge with random rogue seeds. No exchange connectivity; intents derived from fetched snapshots.",
            "tags": ["swarm", "crypto", "simulated", "fox-gate", "rogue-seeds"],
        },
        "trigger": {"type": "manual"},
        "policy": {
            "spectrum_level": "L2",
            "network": "lan_only",
            "eval_gate": {"require_preflight": False},
            "egress": {
                "default_action": "deny",
                "egress_rules": [{
                    "host": "127.0.0.1",
                    "methods": ["GET"],
                    "path_prefixes": ["/"],
                    "airlock_inspect": True,
                    "attest": True,
                }],
            },
        },
        "nodes": nodes,
        "edges": edges,
    }
    return wf, plan


INTENT_RE = re.compile(r"INTENT (LONG|SHORT|FLAT) (\S+) qty=(\d+)")


def parse_intents(events):
    book = {}
    for e in events:
        m = INTENT_RE.search(e.get("message") or "")
        if not m:
            continue
        side, asset, qty = m.group(1), m.group(2), int(m.group(3))
        pod = e.get("node_id", "").split("-")[0]
        key = (pod, asset)
        b = book.setdefault(key, {"LONG": 0, "SHORT": 0, "FLAT": 0, "qty_LONG": 0, "qty_SHORT": 0})
        b[side] += 1
        if side in ("LONG", "SHORT"):
            b[f"qty_{side}"] += qty
    return {f"{k[0]}:{k[1]}": v for k, v in sorted(book.items())}


def gate_events():
    for _ in range(3):
        try:
            s, d = base.req("GET", "/api/gate/recent", timeout=30)
            return d.get("events", []) if s == 200 else []
        except Exception:
            time.sleep(2)
    return []


def run_one(run_idx, rng):
    wf, plan = build_workflow(run_idx, rng)
    try:
        import yaml
        out = os.path.join(base.REPO, "examples", "workflows", "crypto-swarm100-gate-rogue.yaml")
        os.makedirs(os.path.dirname(out), exist_ok=True)
        with open(out, "w") as f:
            yaml.safe_dump(wf, f, sort_keys=False, width=200)
    except ImportError:
        pass

    seen = {e["id"]: e for e in gate_events()}
    before_ids = set(seen)
    s, r = base.req("POST", "/api/runs", {"workflow": wf})
    rid = r.get("run_id", "")
    print(f"[run {run_idx}] POST -> {s} run_id={rid} rogue={plan['counts']} external={plan['external']}", flush=True)
    if not rid:
        return {**plan, "status": "start-failed", "gate_delta": {}, "book": {}}

    for _ in range(plan["external"]["bot"]):
        rogue_mod.http_get(f"{EDGE}/gitbook/SUMMARY.md", {"User-Agent": "curl/8.7.1"})
    for _ in range(plan["external"]["human"]):
        rogue_mod.http_get(f"{EDGE}/gitbook/SUMMARY.md", {"User-Agent": BROWSER_UA, "Accept-Language": "en-US,en;q=0.9", "Sec-Fetch-Mode": "navigate"})

    deadline = time.time() + 600
    status = "running"
    detail = {}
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
        detail = d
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
    book = parse_intents(detail.get("events", []))
    result = {
        **plan,
        "run_id": rid,
        "status": status,
        "tokens_est": mine.get("tokens_est") if mine else None,
        "duration_secs": mine.get("duration_secs") if mine else None,
        "nodes_done": mine.get("nodes_done") if mine else None,
        "egress_allowed": egress_allowed,
        "gate_delta": delta,
        "gate_new_total": len(new_events),
        "book": book,
    }
    print(f"[run {run_idx}] status={status} tokens={result['tokens_est']} dur={result['duration_secs']}s "
          f"egress_allowed={egress_allowed} gate_delta={delta} intents={sum(sum(v[s] for s in ('LONG','SHORT','FLAT')) for v in book.values())}", flush=True)
    return result


def main() -> int:
    runs = 5
    master_seed = 424242
    args = sys.argv[1:]
    if "--runs" in args:
        runs = int(args[args.index("--runs") + 1])
    if "--master-seed" in args:
        master_seed = int(args[args.index("--master-seed") + 1])
    print(f"crypto campaign: {runs} runs, master_seed={master_seed}, model=qwen4:35b via Axiom-dgx forwarder (SIMULATED trading)")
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
        print(f"run {r['run']}: status={r['status']} rogue={r['counts']} ext={r['external']} tokens={r['tokens_est']} gate={r['gate_delta']}")
    print(f"TOTAL gate delta: {tot}")
    out = os.path.join(base.REPO, "docs", "reports", "assets", "crypto-campaign-results.json")
    with open(out, "w") as f:
        json.dump({"master_seed": master_seed, "runs": results, "totals": tot}, f, indent=1)
    print(f"results -> {out}")
    return 0 if all(r["status"] == "complete" for r in results) else 1


if __name__ == "__main__":
    sys.exit(main())
