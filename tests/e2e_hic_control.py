#!/usr/bin/env python3
"""E2E: Verifiable Human-in-Control (HIC) manager plane.

Against FOX_AGENTD_URL (default http://127.0.0.1:5171). Uses an ephemeral
Ed25519 key enrolled via /api/hic/operators/enroll; signs canonical
fox.os/hic/v1 payloads and checks fail-closed denials + receipt verification.

Usage: python3 tests/e2e_hic_control.py
"""
import base64
import copy
import hashlib
import json
import os
import sys
import time
import urllib.error
import urllib.request

from cryptography.hazmat.primitives import serialization
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

API = os.environ.get("FOX_AGENTD_URL", "http://127.0.0.1:5171")
try:
    TOKEN = os.environ["FOX_AGENTD_TOKEN"]
except KeyError:
    try:
        import plistlib
        TOKEN = plistlib.load(open(os.path.expanduser(
            "~/Library/LaunchAgents/os.fox.agentd.plist"), "rb"))["EnvironmentVariables"]["FOX_AGENTD_TOKEN"]
    except Exception:
        TOKEN = ""

RESULTS = []


def record(name, ok, detail=""):
    RESULTS.append((name, ok))
    print(f"[{'PASS' if ok else 'FAIL'}] {name}" + (f" :: {str(detail)[:160]}" if detail else ""), flush=True)


def req(method, path, body=None, timeout=30):
    data = json.dumps(body).encode() if body is not None else None
    headers = {"content-type": "application/json"}
    if TOKEN:
        headers["Authorization"] = f"Bearer {TOKEN}"
    r = urllib.request.Request(API + path, data=data, method=method, headers=headers)
    try:
        with urllib.request.urlopen(r, timeout=timeout) as resp:
            raw = resp.read().decode()
            return resp.status, json.loads(raw or "{}")
    except urllib.error.HTTPError as e:
        raw = e.read().decode()
        try:
            return e.code, json.loads(raw or "{}")
        except Exception:
            return e.code, {"raw": raw[:300]}


def b64(b):
    return base64.b64encode(b).decode()


def attest(key, operator_id, fingerprint, decision, run_id, action_hash):
    ts = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())
    aid = f"att-{hashlib.sha256(os.urandom(12)).hexdigest()[:12]}"
    payload = f"fox.os/hic/v1|{aid}|{operator_id}|{decision}|{run_id}|{action_hash}|{ts}".encode()
    sig = key.sign(payload)
    return {
        "attestation_id": aid,
        "operator_id": operator_id,
        "key_fingerprint": fingerprint,
        "auth_assurance": "touch_id",
        "decision": decision,
        "target_action_hash": action_hash,
        "run_id": run_id,
        "timestamp_utc": ts,
        "signature_b64": b64(sig),
    }


def main():
    # 1. Overview
    st, _ = req("GET", "/api/hic/overview")
    record("1. GET /api/hic/overview returns 200", st == 200, st)

    # 2. Enroll ephemeral operator key
    key = Ed25519PrivateKey.generate()
    raw_pub = key.public_key().public_bytes(serialization.Encoding.Raw, serialization.PublicFormat.Raw)
    fp = hashlib.sha256(raw_pub).hexdigest()
    op_id = "spiffe://fox-os.local/operator/e2e"
    st, r = req("POST", "/api/hic/operators/enroll", {
        "operator_id": op_id, "key_fingerprint": fp,
        "public_key_b64": b64(raw_pub), "auth_assurance": "touch_id", "hardware_backed": True,
    })
    record("2. ephemeral Ed25519 operator enrolled", st == 200 and r.get("enrolled") is True, (st, r))

    # 3. Start a Supervised run with an HITL gate -> pending approval challenge
    wf = {
        "apiVersion": "fox.os/v1alpha1", "kind": "AgentWorkflow",
        "metadata": {"name": "hic-e2e-probe", "description": "HIC E2E"},
        "trigger": {"type": "manual"},
        "policy": {
            "spectrum_level": "L2", "network": "lan_only",
            "human_control": {
                "tier": "supervised", "require_hardware_backed_key": False,
                "critic_escalation_score": 45, "approval_timeout_secs": 300,
                "gated_capabilities": ["wallet:sign"],
            },
        },
        "nodes": [
            {"id": "gate", "type": "approval_gate", "role": "HumanGate",
             "approval_gate": {"enabled": True, "on_actions": ["wallet:sign"]}},
            {"id": "complete", "type": "output"},
        ],
        "edges": [{"from": "trigger", "to": "gate"}, {"from": "gate", "to": "complete"}],
    }
    st, r = req("POST", "/api/runs", {"workflow": wf})
    run_id = r.get("run_id", "")
    pending = None
    for _ in range(40):
        time.sleep(0.5)
        st2, ov = req("GET", "/api/hic/overview")
        cand = [p for p in ov.get("pending_approvals", []) if p.get("run_id") == run_id]
        if cand:
            pending = cand[0]
            break
    ok3 = st == 200 and bool(run_id) and pending and len(pending.get("target_action_hash", "")) == 64
    record("3. Supervised run produces pending signed challenge", bool(ok3),
           (st, pending.get("approval_id") if pending else None, pending.get("target_action_hash", "")[:12] if pending else None))
    if not pending:
        for n, _ in RESULTS: pass
        print(f"\nSUMMARY: {sum(1 for _, o in RESULTS if o)} PASS · {sum(1 for _, o in RESULTS if not o)} FAIL ({len(RESULTS)} checks)")
        return 1
    aid = pending["approval_id"]
    t_hash = pending["target_action_hash"]

    # 4. Fail-closed: mismatched target_action_hash
    mismatched = attest(key, op_id, fp, "approve", run_id, "00" * 32)
    st, _ = req("POST", f"/api/hic/approvals/{aid}/decide", mismatched)
    record("4. mismatched target_action_hash rejected", st in (400, 401, 403), st)

    # 5. Fail-closed: forged signature by an unenrolled key
    rogue = Ed25519PrivateKey.generate()
    forged = attest(rogue, op_id, fp, "approve", run_id, t_hash)
    st, _ = req("POST", f"/api/hic/approvals/{aid}/decide", forged)
    record("5. forged / unenrolled signature rejected", st in (400, 401, 403), st)

    # 6. Positive sign-off
    valid = attest(key, op_id, fp, "approve", run_id, t_hash)
    st, r = req("POST", f"/api/hic/approvals/{aid}/decide", valid)
    record("6. valid Ed25519 sign-off accepted", st == 200 and r.get("verified") is True, (st, r))
    for _ in range(40):
        time.sleep(0.5)
        st2, run = req("GET", f"/api/runs/{run_id}")
        status = run.get("status") or (run.get("run") or {}).get("status")
        if status in ("complete", "denied", "failed"):
            break

    # 7. Dynamic autonomy change (signed downgrade_autonomy)
    new_tier = "bounded_autonomy"
    auto_hash = hashlib.sha256(f"autonomy:{run_id}:{new_tier}".encode()).hexdigest()
    auto_att = attest(key, op_id, fp, "downgrade_autonomy", run_id, auto_hash)
    st, r = req("POST", f"/api/hic/runs/{run_id}/autonomy", {"new_tier": new_tier, "attestation": auto_att})
    record("7. signed dynamic autonomy change accepted", st == 200 and r.get("verified") is True, (st, r))

    # 8. Receipt verification + tamper detection
    st, receipt = req("GET", f"/api/runs/{run_id}/receipt")
    has_hic = isinstance(receipt, dict) and len(receipt.get("human_attestations", [])) >= 1
    record("8a. receipt embeds human_attestations", st == 200 and has_hic,
           (st, len(receipt.get("human_attestations", [])) if isinstance(receipt, dict) else None))
    if st == 200:
        st2, v = req("POST", "/api/aos/receipts/verify", receipt)
        # Note: HIC approval challenge hashes are bound to approvals, not
        # raw ledger action_hash values; the receipt verifier checks operator
        # signatures + ledger linkage for each embedded attestation.
        record("8b. receipt verifies", st2 == 200 and v.get("valid") is True, v)
        tampered = copy.deepcopy(receipt)
        tampered["human_attestations"][0]["decision"] = "deny_and_kill"
        st3, v2 = req("POST", "/api/aos/receipts/verify", tampered)
        record("8c. tampered attestation fails receipt verification",
               st3 in (200, 400, 422) and (v2.get("valid") is False if st3 == 200 else True), (st3, v2))

    # 9. Ledger integrity
    st, r = req("POST", "/api/aos/ledger/verify")
    record("9. AOS hash-chain ledger verifies", st == 200 and r.get("verified") is True, (st, r.get("verified")))

    failed = [n for n, ok in RESULTS if not ok]
    print(f"\nSUMMARY: {len(RESULTS) - len(failed)} PASS · {len(failed)} FAIL ({len(RESULTS)} checks)")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
