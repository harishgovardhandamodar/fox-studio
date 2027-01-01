#!/usr/bin/env python3
"""100-agent swarm routed through fox-gate: every tool-use node fetches via
the agentd egress mediation proxy (attestation injected, rule.attest=true)
to the fox-gate edge (:8080), which verifies fox.os/attestation/v1 and
forwards to the docs upstream (:8081), POSTing VERIFIED_AGENT telemetry
for each transit — the Den Fox Gate panel counts the whole swarm.

Same topology as scripts/run_swarm100.py (lead LLM -> 8 cluster leads ->
80 workers -> 8 synthesizers -> critic -> reporter LLM -> scribe = 100
subagents), except leads/workers/synthesizers/critic are curl command
nodes fetching distinct docs/ paths through the proxy+edge instead of
local greps. Sandbox note: mediated command nodes may reach loopback
only, which is exactly where proxy and edge listen.

Prereqs: fox-agentd :5171 (egress proxy up), fox-gate-edge deployed
(./scripts/install-fox-gate-edge.sh), dispatch router local.

Usage: python3 scripts/run_swarm100_gate.py [--save-only]
"""
import glob
import json
import os
import sys
import time
import urllib.error
import urllib.request
import urllib.parse

API = os.environ.get("FOX_AGENTD_URL", "http://127.0.0.1:5171")
REPO = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
try:
    TOKEN = os.environ["FOX_AGENTD_TOKEN"]
except KeyError:
    try:
        import plistlib
        TOKEN = plistlib.load(open(os.path.expanduser(
            "~/Library/LaunchAgents/os.fox.agentd.plist"), "rb"))["EnvironmentVariables"]["FOX_AGENTD_TOKEN"]
    except Exception:
        TOKEN = ""

CLUSTERS = [
    ("dense", "DenseRetrieval"),
    ("rerank", "RerankerGuided"),
    ("vector", "VectorFeedback"),
    ("paper", "PriorPaper"),
    ("audit", "AuditReproducibility"),
    ("bench", "BenchmarkReplication"),
    ("patent", "PatentPriorArt"),
    ("dice", "DICEAttestation"),
]


def doc_paths():
    files = sorted(glob.glob(os.path.join(REPO, "docs", "**", "*.md"), recursive=True))
    files += [os.path.join(REPO, "README.md")]
    rel = []
    for f in files:
        r = os.path.relpath(f, os.path.join(REPO, "docs")) if f.startswith(os.path.join(REPO, "docs")) else os.path.basename(f)
        rel.append("/" + urllib.parse.quote(r))
    return rel or ["/"]


def curl_cmd(node_id, path, nbytes):
    return (
        f"printf '{node_id} | '; "
        f"curl -s -x \"$HTTPS_PROXY\" -H \"Authorization: Bearer $FOX_EGRESS_TOKEN\" "
        f"'http://127.0.0.1:8080{path}' | head -c {nbytes} | tr '\\n' ' '"
    )


def build_workflow():
    paths = doc_paths()
    counter = [0]

    def next_path():
        p = paths[(counter[0] * 7) % len(paths)]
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

    node("lead-coordinator", "SwarmLead", model="llama3.1:8b")
    edge("trigger", "lead-coordinator")
    for cid, tag in CLUSTERS:
        lead = f"lead-{cid}"
        node(lead, f"{tag}Lead", command=curl_cmd(lead, next_path(), 2500))
        edge("lead-coordinator", lead)
        for i in range(1, 11):
            wid = f"{cid}-w{i:02d}"
            node(wid, f"{tag}Worker{i:02d}", command=curl_cmd(wid, next_path(), 300 + ((i * 137) % 1700)))
            edge(lead, wid)
        synth = f"synth-{cid}"
        node(synth, f"{tag}Synthesis", command=curl_cmd(synth, next_path(), 3000))
        for i in range(1, 11):
            edge(f"{cid}-w{i:02d}", synth)
    node("critic-audit", "SwarmCritic", command=curl_cmd("critic-audit", next_path(), 1200))
    node("reporter-final", "SwarmReporter", model="llama3.1:8b")
    node("scribe-ledger", "LedgerScribe", command=curl_cmd("scribe-ledger", next_path(), 800))
    for cid, _ in CLUSTERS:
        edge(f"synth-{cid}", "critic-audit")
    edge("critic-audit", "reporter-final")
    edge("reporter-final", "scribe-ledger")
    assert len(nodes) == 100, f"expected 100 subagents, got {len(nodes)}"
    return {
        "apiVersion": "fox.os/v1alpha1",
        "kind": "AgentWorkflow",
        "metadata": {
            "name": "swarm-100-gate-routed",
            "description": "100-agent prior-art sweep routed through fox-gate edge: tool-use nodes fetch via egress mediation proxy (attestation injected) to fox-gate :8080 -> docs upstream :8081; every transit is a VERIFIED_AGENT gate event.",
            "tags": ["swarm", "fox-gate", "egress", "100-agents"],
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


def req(method, path, body=None, timeout=60):
    data = json.dumps(body).encode() if body is not None else None
    headers = {"content-type": "application/json"}
    if TOKEN:
        headers["Authorization"] = f"Bearer {TOKEN}"
    r = urllib.request.Request(API + path, data=data, method=method, headers=headers)
    try:
        with urllib.request.urlopen(r, timeout=timeout) as resp:
            raw = resp.read().decode()
            return resp.status, (json.loads(raw) if raw.strip() else {})
    except urllib.error.HTTPError as e:
        raw = e.read().decode()
        try:
            return e.code, json.loads(raw or "{}")
        except Exception:
            return e.code, {"raw": raw[:300]}


def gate_counts():
    s, d = req("GET", "/api/gate/recent", timeout=15)
    evs = d.get("events", [])
    counts = {}
    for e in evs:
        counts[e.get("traffic_class")] = counts.get(e.get("traffic_class"), 0) + 1
    return len(evs), counts


def main() -> int:
    wf = build_workflow()
    try:
        import yaml
        out = os.path.join(REPO, "examples", "workflows", "swarm-100-gate-routed.yaml")
        os.makedirs(os.path.dirname(out), exist_ok=True)
        with open(out, "w") as f:
            yaml.safe_dump(wf, f, sort_keys=False, width=200)
        print(f"saved workflow -> {out}")
    except ImportError:
        print("PyYAML unavailable, skipping workflow save", file=sys.stderr)
    if "--save-only" in sys.argv:
        return 0

    before_total, before = gate_counts()
    print(f"gate events before: total={before_total} {before}")
    s, r = req("POST", "/api/runs", {"workflow": wf})
    print(f"POST /api/runs -> {s} {r}")
    rid = r.get("run_id")
    if not rid:
        print("FAIL: no run_id", file=sys.stderr)
        return 1
    print(f"run_id={rid} (100 subagents, 97 gate-routed curl nodes)")

    deadline = time.time() + 900
    last = -1
    status = "running"
    while time.time() < deadline:
        time.sleep(2)
        try:
            s, d = req("GET", f"/api/runs/{rid}", timeout=60)
        except Exception as e:
            print(f"  poll retry ({e})", flush=True)
            continue
        if s != 200:
            continue
        status = d.get("status", "?")
        n_ev = len(d.get("events", []))
        if n_ev != last:
            done = {e["node_id"] for e in d.get("events", []) if e.get("kind") == "output"}
            print(f"  status={status} events={n_ev} nodes_with_output={len(done)}", flush=True)
            last = n_ev
        if status in ("complete", "denied", "killed", "error", "failed"):
            break
    print(f"final status={status}")

    time.sleep(3)  # let telemetry POSTs land
    after_total, after = gate_counts()
    print(f"gate events after:  total={after_total} (+{after_total - before_total}) {after}")
    for k in sorted(set(before) | set(after)):
        print(f"  {k}: {before.get(k, 0)} -> {after.get(k, 0)}")
    s, stats = req("GET", "/api/usage/stats?limit=2")
    if s == 200:
        mine = next((x for x in stats.get("swarms", []) if x["run_id"] == rid), None)
        if mine:
            print("\n== usage stats for this swarm ==")
            for k in ("status", "tokens_est", "duration_secs", "nodes_total", "nodes_done", "events"):
                print(f"  {k}: {mine[k]}")
    return 0 if status == "complete" else 1


if __name__ == "__main__":
    sys.exit(main())
