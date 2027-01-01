#!/usr/bin/env python3
"""100-agent swarm visualization test for the Usage & Swarms cockpit.

Scenario ("prior-art sweep", mirroring reference subagent dashboards):
  lead-coordinator (real llama3.1:8b)
  -> 8 cluster leads -> 80 workers (10/cluster, real grep sweeps over this
     repo's docs/src/tests, varied hit counts -> varied token burn)
  -> 8 synthesizers -> critic-audit (real llama3.2:1b)
  -> reporter-final (real llama3.1:8b) -> scribe-ledger
= exactly 100 subagent nodes. Runs against live fox-agentd, polls to
completion, then prints the /api/usage/stats slice for the run and saves
the workflow to examples/workflows/swarm-100-prior-art-sweep.yaml.

Usage: python3 scripts/run_swarm100.py [--save-only]
Token: FOX_AGENTD_TOKEN env, else read from the agentd launchd plist.
"""
import json
import os
import sys
import time
import urllib.error
import urllib.request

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
    # (id, grep keyword, worker label)
    ("dense", "embedding", "Dense retrieval"),
    ("rerank", "rerank", "Reranker-guided search"),
    ("vector", "vector", "Independent vector feedback"),
    ("paper", "prior art", "Prior paper overview"),
    ("audit", "hash chain", "Audit reproducibility"),
    ("bench", "benchmark", "Benchmark replication"),
    ("patent", "claim", "Patent prior art"),
    ("dice", "attestation", "DICE attestation"),
]


def grep_cmd(node_id: str, keyword: str, head_docs: int, head_src: int, rep: int = 0) -> str:
    kw = keyword.replace("'", "")
    cmd = (
        f"printf '%s | ' '{node_id}'; "
        f"grep -r -i -l --include='*.md' '{kw}' {REPO}/docs 2>/dev/null | head -{head_docs} | tr '\\n' ';'; "
        f"grep -r -i -l --include='*.rs' --include='*.py' '{kw}' {REPO}/fox-core/src {REPO}/fox-agentd/src {REPO}/tests 2>/dev/null | head -{head_src} | tr '\\n' ';'; "
        f"printf ':: %s hits\\n' \"$(grep -r -i -l --include='*.md' '{kw}' {REPO}/docs 2>/dev/null | wc -l | tr -d ' ')\""
    )
    if rep:
        # Per-node row padding: same-cluster workers otherwise grep identical
        # file sets and produce clone token counts/waveforms. rep varies by
        # worker index at the call sites below.
        cmd += f"; for n in $(seq 1 {rep}); do printf '{node_id} row %s\\n' \"$n\"; done"
    return cmd


def build_workflow() -> dict:
    nodes = []
    edges = []

    def node(nid, ntype, role, command=None, model=None):
        n = {"id": nid, "type": ntype, "role": role}
        if command:
            n["command"] = command
        if model:
            n["model"] = {"provider": "sparkdash", "model_id": model, "node_affinity": "local-first"}
        nodes.append(n)

    def edge(a, b):
        edges.append({"from": a, "to": b})

    node("lead-coordinator", "agent", "SwarmLead", model="llama3.1:8b")
    edge("trigger", "lead-coordinator")
    for cid, kw, label in CLUSTERS:
        tag = label.replace(" ", "")
        lead = f"lead-{cid}"
        node(lead, "agent", f"{tag}Lead", command=grep_cmd(lead, kw, 10, 5, rep=6))
        edge("lead-coordinator", lead)
        for i in range(1, 11):
            wid = f"{cid}-w{i:02d}"
            node(wid, "agent", f"{tag}Worker{i:02d}",
                 command=grep_cmd(wid, kw, 2 + (i % 7), 1 + (i % 3), rep=1 + ((i * 7) % 9)))
            edge(lead, wid)
        synth = f"synth-{cid}"
        node(synth, "agent", f"{tag}Synthesis", command=grep_cmd(synth, kw, 12, 6, rep=8))
        for i in range(1, 11):
            edge(f"{cid}-w{i:02d}", synth)

    node("critic-audit", "agent", "SwarmCritic", model="llama3.2:1b")
    node("reporter-final", "agent", "SwarmReporter", model="llama3.1:8b")
    node("scribe-ledger", "agent", "LedgerScribe",
         command=f"printf 'swarm-100 prior-art sweep sealed: 100 subagents | clusters: {','.join(c[0] for c in CLUSTERS)} | repo: {REPO}\\n'")
    for cid, _, _ in CLUSTERS:
        edge(f"synth-{cid}", "critic-audit")
    edge("critic-audit", "reporter-final")
    edge("reporter-final", "scribe-ledger")

    assert len(nodes) == 100, f"expected exactly 100 subagent nodes, got {len(nodes)}"
    return {
        "apiVersion": "fox.os/v1alpha1",
        "kind": "AgentWorkflow",
        "metadata": {
            "name": "swarm-100-prior-art-sweep",
            "description": "100-subagent prior-art sweep swarm (1 lead + 8 cluster leads + 80 grep workers + 8 synthesizers + critic + reporter + scribe) built to stress the Usage & Swarms visualization.",
            "tags": ["swarm", "visualization", "100-agents"],
        },
        "trigger": {"type": "manual"},
        "policy": {
            "spectrum_level": "L2",
            "network": "lan_only",
            "eval_gate": {"require_preflight": False},
        },
        "nodes": nodes,
        "edges": edges,
    }


def req(method, path, body=None, timeout=30):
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


def main() -> int:
    wf = build_workflow()
    # Save the workflow YAML (re-runnable from Canvas / scripts).
    try:
        import yaml
        out = os.path.join(REPO, "examples", "workflows", "swarm-100-prior-art-sweep.yaml")
        os.makedirs(os.path.dirname(out), exist_ok=True)
        with open(out, "w") as f:
            yaml.safe_dump(wf, f, sort_keys=False, width=200)
        print(f"saved workflow -> {out}")
    except ImportError:
        print("PyYAML unavailable, skipping workflow save", file=sys.stderr)
    if "--save-only" in sys.argv:
        return 0

    s, r = req("POST", "/api/runs", {"workflow": wf})
    print(f"POST /api/runs -> {s} {r}")
    rid = r.get("run_id")
    if not rid:
        print("FAIL: no run_id returned", file=sys.stderr)
        return 1
    print(f"run_id={rid} (100 subagents)")

    deadline = time.time() + 900
    last_events = -1
    status = "running"
    while time.time() < deadline:
        time.sleep(2)
        try:
            s, d = req("GET", f"/api/runs/{rid}", timeout=60)
        except Exception as e:  # agentd busy serializing a 300-event run; retry
            print(f"  poll retry ({e})", flush=True)
            continue
        if s != 200:
            print(f"poll HTTP {s}")
            continue
        status = d.get("status", "?")
        n_ev = len(d.get("events", []))
        if n_ev != last_events:
            done_nodes = len({e["node_id"] for e in d.get("events", []) if e.get("kind") == "output"})
            print(f"  status={status} events={n_ev} nodes_with_output={done_nodes}", flush=True)
            last_events = n_ev
        if status in ("complete", "denied", "killed", "error", "failed"):
            break
    print(f"final status={status}")

    s, stats = req("GET", "/api/usage/stats?limit=3")
    if s == 200:
        mine = next((x for x in stats.get("swarms", []) if x["run_id"] == rid), None)
        if mine:
            print("\n== usage stats for this swarm ==")
            for k in ("workflow_name", "status", "tokens_est", "duration_secs",
                      "nodes_total", "nodes_done", "events", "tok_s"):
                print(f"  {k}: {mine[k]}")
            print(f"  lanes_secs: {mine.get('lanes_secs')}")
            models = {}
            for n in mine["nodes"]:
                m = n.get("model") or "tool-use"
                models[m] = models.get(m, 0) + n["tokens_est"]
            print(f"  tokens by model(node-attributed): {models}")
    return 0 if status == "complete" else 1


if __name__ == "__main__":
    sys.exit(main())
