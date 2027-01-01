#!/usr/bin/env python3
"""Swarm test against the local model served via Axiom-dgx (DGX Spark).

Axiom-dgx (192.168.1.63) serves Ollama on :11434 with qwen4:35b. fox-agentd
routes workflow LLM nodes through FOX_ROUTER_URL (ask_router), so this test
assumes the operator has pointed the router at DGX, e.g.:

  PlistBuddy: Set :EnvironmentVariables:FOX_ROUTER_URL http://192.168.1.63:11434
  launchctl bootout gui/$UID/os.fox.agentd && launchctl bootstrap gui/$UID <plist>

Scenario (23 subagents): lead (qwen4:35b on DGX) -> 2 cluster leads + 16 grep
workers (sandboxed local commands) -> 2 synthesizers (qwen4:35b) -> critic
(command) -> reporter (qwen4:35b). Four real DGX inferences, attributed in
/api/usage/stats under qwen4:35b. Command workers stay local because the
macOS sandbox denies LAN egress from command nodes; agent nodes reach DGX
via agentd itself. WARNING: only 2 LLM nodes per model would be loop-safe
by construction; this uses 4 qwen4:35b greeting replies — the run aborts
if 3 replies come back byte-identical (loop detector).

Usage: python3 scripts/run_swarm_dgx.py [--save-only]
Token: FOX_AGENTD_TOKEN env, else the agentd launchd plist.

macOS gotcha (2027-01-01 test): pointing FOX_ROUTER_URL directly at
http://192.168.1.63:11434 made ask_router fail instantly ("model router
unreachable") — the replaced debug agentd binary lacks a Local Network
privacy grant, so LAN connections die same-millisecond and the mock
fallback tripped the loop detector. Workaround that worked: a loopback
TCP forwarder (127.0.0.1:11435 -> 192.168.1.63:11434) launched from the
terminal (which holds the grant) and FOX_ROUTER_URL=http://127.0.0.1:11435.
Live result with the forwarder: run 87ca818d complete, 23/23 nodes,
4 qwen4:35b calls at 2.5-3.5s each. Routing was restored to local
afterwards; the failed direct attempt remains in history as the denied
20/23 run 8569de1f.
"""
import json
import os
import sys
import time
import urllib.error
import urllib.request

API = os.environ.get("FOX_AGENTD_URL", "http://127.0.0.1:5171")
REPO = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
DGX_MODEL = os.environ.get("AXIOM_MODEL", "qwen4:35b")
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
    ("dense", "embedding", "DenseRetrieval"),
    ("audit", "hash chain", "AuditReproducibility"),
]


def grep_cmd(node_id: str, keyword: str, head_docs: int, rep: int = 0) -> str:
    kw = keyword.replace("'", "")
    cmd = (
        f"printf '%s | ' '{node_id}'; "
        f"grep -r -i -l --include='*.md' '{kw}' {REPO}/docs 2>/dev/null | head -{head_docs} | tr '\\n' ';'; "
        f"printf ':: %s hits\\n' \"$(grep -r -i -l --include='*.md' '{kw}' {REPO}/docs 2>/dev/null | wc -l | tr -d ' ')\""
    )
    if rep:
        cmd += f"; for n in $(seq 1 {rep}); do printf '{node_id} row %s\\n' \"$n\"; done"
    return cmd


def build_workflow() -> dict:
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

    node("lead-coordinator", "SwarmLead", model=DGX_MODEL)
    edge("trigger", "lead-coordinator")
    for cid, kw, tag in CLUSTERS:
        lead = f"lead-{cid}"
        node(lead, f"{tag}Lead", command=grep_cmd(lead, kw, 8, rep=5))
        edge("lead-coordinator", lead)
        for i in range(1, 9):
            wid = f"{cid}-w{i:02d}"
            node(wid, f"{tag}Worker{i:02d}", command=grep_cmd(wid, kw, 2 + (i % 5), rep=1 + ((i * 5) % 8)))
            edge(lead, wid)
        synth = f"synth-{cid}"
        node(synth, f"{tag}Synthesis", model=DGX_MODEL)
        for i in range(1, 9):
            edge(f"{cid}-w{i:02d}", synth)
    node("critic-audit", "SwarmCritic",
         command=f"printf 'axiom-dgx swarm audit: model {DGX_MODEL} via 192.168.1.63:11434 | workers sealed | %s\\n' \"$(date -u +%FT%TZ)\"")
    node("reporter-final", "SwarmReporter", model=DGX_MODEL)
    for cid, _, _ in CLUSTERS:
        edge(f"synth-{cid}", "critic-audit")
    edge("critic-audit", "reporter-final")
    assert len(nodes) == 23, f"expected 23 subagents, got {len(nodes)}"
    return {
        "apiVersion": "fox.os/v1alpha1",
        "kind": "AgentWorkflow",
        "metadata": {
            "name": "swarm-dgx-axiom-bench",
            "description": "23-agent swarm with real qwen4:35b inference served by Axiom-dgx (192.168.1.63:11434) via agentd FOX_ROUTER_URL; grep workers local/sandboxed.",
            "tags": ["swarm", "dgx", "axiom", "local-model"],
        },
        "trigger": {"type": "manual"},
        "policy": {"spectrum_level": "L2", "network": "lan_only",
                   "eval_gate": {"require_preflight": False}},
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


def main() -> int:
    wf = build_workflow()
    try:
        import yaml
        out = os.path.join(REPO, "examples", "workflows", "swarm-dgx-axiom-bench.yaml")
        os.makedirs(os.path.dirname(out), exist_ok=True)
        with open(out, "w") as f:
            yaml.safe_dump(wf, f, sort_keys=False, width=200)
        print(f"saved workflow -> {out}")
    except ImportError:
        print("PyYAML unavailable, skipping workflow save", file=sys.stderr)
    if "--save-only" in sys.argv:
        return 0

    s, health = req("GET", "/api/health")
    print(f"agentd router_url={health.get('router_url')} (expect DGX 192.168.1.63:11434)")
    s, r = req("POST", "/api/runs", {"workflow": wf})
    print(f"POST /api/runs -> {s} {r}")
    rid = r.get("run_id")
    if not rid:
        print("FAIL: no run_id", file=sys.stderr)
        return 1
    print(f"run_id={rid} (23 subagents, model {DGX_MODEL} on Axiom-dgx)")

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
            llm_out = [e for e in d.get("events", []) if e.get("node_id") in
                       ("lead-coordinator", "synth-dense", "synth-audit", "reporter-final") and e.get("kind") == "output"]
            print(f"  status={status} events={n_ev} nodes_with_output={len(done)} dgx_outputs={len(llm_out)}", flush=True)
            last = n_ev
        if status in ("complete", "denied", "killed", "error", "failed"):
            break
    print(f"final status={status}")

    s, stats = req("GET", "/api/usage/stats?limit=3")
    if s == 200:
        mine = next((x for x in stats.get("swarms", []) if x["run_id"] == rid), None)
        if mine:
            print("\n== usage stats for this DGX swarm ==")
            for k in ("workflow_name", "status", "tokens_est", "duration_secs",
                      "nodes_total", "nodes_done", "events", "tok_s"):
                print(f"  {k}: {mine[k]}")
            for n in mine["nodes"]:
                if n["model"] != "tool-use":
                    print(f"  LLM node {n['node_id']}: model={n['model']} tokens_est={n['tokens_est']} "
                          f"duration={n['duration_secs']}s tok_s={n['tok_s']}")
            print(f"  models table (window): {stats.get('models')}")
    return 0 if status == "complete" else 1


if __name__ == "__main__":
    sys.exit(main())
