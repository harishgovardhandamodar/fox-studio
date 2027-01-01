#!/usr/bin/env python3
"""E2E test: deployed fox-gate-edge proxy (launchd os.fox.gateedge :8080
in front of the docs upstream :8081) + fox-agentd telemetry panel feed.

Prereqs:
  - ./scripts/install-fox-gate-edge.sh deployed (edge + upstream services)
  - fox-agentd on 127.0.0.1:5171
  - egress attestation seed at ~/.local/share/fox/egress/fox-attestation-seed.hex
    (claims are signed with the REAL egress key the edge trusts via
     GET /api/aos/egress/status, exercising fox.os/attestation/v1 end to end)

Usage: python3 tests/test_fox_gate_edge.py
"""
import base64
import hashlib
import json
import os
import plistlib
import time
import urllib.error
import urllib.request

from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

EDGE = "http://127.0.0.1:8080"
API = "http://127.0.0.1:5171"
try:
    TOKEN = os.environ["FOX_AGENTD_TOKEN"]
except KeyError:
    try:
        TOKEN = plistlib.load(open(os.path.expanduser(
            "~/Library/LaunchAgents/os.fox.agentd.plist"), "rb"))["EnvironmentVariables"]["FOX_AGENTD_TOKEN"]
    except Exception:
        TOKEN = ""

SEED_PATH = os.path.expanduser("~/.local/share/fox/egress/fox-attestation-seed.hex")
KEY = Ed25519PrivateKey.from_private_bytes(bytes.fromhex(open(SEED_PATH).read().strip()))
PUB = KEY.public_key().public_bytes_raw()
KEY_ID = hashlib.sha256(PUB).digest()[:8].hex()

RESULTS = []


def record(name, ok, detail=""):
    RESULTS.append((name, ok))
    print(f"[{'PASS' if ok else 'FAIL'}] {name}" + (f" :: {str(detail)[:160]}" if detail else ""), flush=True)


def b64url(b: bytes) -> str:
    return base64.urlsafe_b64encode(b).rstrip(b"=").decode()


def sign(host, operator_class="autonomous-swarm", exp_delta=120, spiffe="spiffe://fox-os.local/gate-edge-test", tamper=False):
    now = int(time.time())
    claims = {
        "ver": "fox.os/attestation/v1",
        "spiffe_id": spiffe,
        "operator_class": operator_class,
        "policy_digest": "0" * 64,
        "receipt_ref": "gate-edge-test",
        "target_host": host,
        "iat": now - 5,
        "exp": now + exp_delta,
        "nonce": "0123456789abcdef",
        "key_id": KEY_ID,
    }
    payload = json.dumps(claims, separators=(",", ":")).encode()
    sig = KEY.sign(payload)
    if tamper:
        sig = bytes([sig[0] ^ 0xFF]) + sig[1:]
    return f"{b64url(payload)}.{b64url(sig)}"


def get(url, headers=None, timeout=15):
    r = urllib.request.Request(url, headers=headers or {})
    try:
        with urllib.request.urlopen(r, timeout=timeout) as resp:
            return resp.status, resp.read().decode(errors="replace")
    except urllib.error.HTTPError as e:
        return e.code, e.read().decode(errors="replace")
    except Exception as e:
        return 0, str(e)


def gate_recent():
    r = urllib.request.Request(f"{API}/api/gate/recent", headers={"Authorization": f"Bearer {TOKEN}"} if TOKEN else {})
    with urllib.request.urlopen(r, timeout=15) as resp:
        return json.loads(resp.read().decode()).get("events", [])


def wait_events(n, timeout=15):
    deadline = time.time() + timeout
    evs = gate_recent()
    while len(evs) < n and time.time() < deadline:
        time.sleep(0.5)
        evs = gate_recent()
    return evs


BROWSER = {
    "User-Agent": "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15",
    "Accept-Language": "en-US,en;q=0.9",
    "Sec-Fetch-Mode": "navigate",
}

def main():
    # Edge health first (no telemetry expected for /__gate/health).
    s, b = get(f"{EDGE}/__gate/health")
    try:
        h = json.loads(b)
    except Exception:
        h = {}
    record("edge health endpoint", s == 200 and h.get("trusted_keys", 0) >= 1, f"{s} {b[:120]}")

    before = len(gate_recent())
    n = before

    # 1. Browser posture -> HUMAN, forwarded upstream.
    s, b = get(f"{EDGE}/", BROWSER)
    record("browser UA forwarded (200)", s == 200 and "Directory listing" in b, f"HTTP {s}")
    n += 1
    evs = wait_events(n)
    record("HUMAN telemetry recorded", len(evs) >= n and evs[0]["traffic_class"] == "HUMAN" if evs else False,
           evs[0] if evs else "none")

    # 2. curl UA -> bot blocked.
    s, b = get(f"{EDGE}/", {"User-Agent": "curl/8.7.1"})
    record("curl UA blocked (403)", s == 403 and "UNVERIFIED_BOT" in b, f"HTTP {s} {b[:100]}")
    n += 1
    evs = wait_events(n)
    record("UNVERIFIED_BOT telemetry (curl)", len(evs) >= n and evs[0]["traffic_class"] == "UNVERIFIED_BOT", evs[0].get("reason") if evs else "none")

    # 3. Headless Chrome -> bot blocked.
    s, b = get(f"{EDGE}/", {"User-Agent": "Mozilla/5.0 (X11; Linux x86_64) HeadlessChrome/126.0"})
    record("headless Chrome blocked (403)", s == 403, f"HTTP {s}")
    n += 1
    evs = wait_events(n)
    record("UNVERIFIED_BOT telemetry (headless)", len(evs) >= n and evs[0]["traffic_class"] == "UNVERIFIED_BOT", evs[0].get("reason") if evs else "none")

    # 4. Valid attestation (real egress key, bound to Host "127.0.0.1") -> VERIFIED_AGENT forwarded.
    s, b = get(f"{EDGE}/", {"User-Agent": "curl/8.7.1", "X-Fox-Agent-Attestation": sign("127.0.0.1")})
    record("valid attestation forwarded (200)", s == 200, f"HTTP {s} {b[:100]}")
    n += 1
    evs = wait_events(n)
    last = evs[0] if evs else {}
    record("VERIFIED_AGENT telemetry w/ spiffe+class",
           last.get("traffic_class") == "VERIFIED_AGENT" and last.get("operator_class") == "autonomous-swarm"
           and (last.get("spiffe_id") or "").endswith("gate-edge-test"), last)

    # 5. Human-delegated attestation variant.
    s, b = get(f"{EDGE}/", {"User-Agent": "curl/8.7.1",
                            "X-Fox-Agent-Attestation": sign("127.0.0.1", operator_class="human-delegated", spiffe="spiffe://fox-os.local/gate-edge-test/human")})
    record("human-delegated attestation forwarded (200)", s == 200, f"HTTP {s}")
    n += 1
    evs = wait_events(n)
    last = evs[0] if evs else {}
    record("VERIFIED_AGENT human-delegated telemetry", last.get("operator_class") == "human-delegated", last.get("operator_class"))

    # 6. Expired attestation -> blocked score 95.
    s, b = get(f"{EDGE}/", {"User-Agent": "curl/8.7.1", "X-Fox-Agent-Attestation": sign("127.0.0.1", exp_delta=-60)})
    record("expired attestation blocked (403)", s == 403, f"HTTP {s} {b[:100]}")
    n += 1
    evs = wait_events(n)
    last = evs[0] if evs else {}
    record("expired -> UNVERIFIED_BOT score 95", last.get("traffic_class") == "UNVERIFIED_BOT" and last.get("bot_risk_score") == 95, last.get("bot_risk_score"))

    # 7. Wrong-host binding -> blocked.
    s, b = get(f"{EDGE}/", {"User-Agent": "curl/8.7.1", "X-Fox-Agent-Attestation": sign("example.com")})
    record("wrong-host attestation blocked (403)", s == 403, f"HTTP {s}")
    n += 1
    evs = wait_events(n)
    record("wrong-host telemetry bot", (evs[0].get("traffic_class") == "UNVERIFIED_BOT") if evs else False, evs[0].get("reason") if evs else "none")

    # 8. Tampered signature -> blocked.
    s, b = get(f"{EDGE}/", {"User-Agent": "curl/8.7.1", "X-Fox-Agent-Attestation": sign("127.0.0.1", tamper=True)})
    record("tampered signature blocked (403)", s == 403, f"HTTP {s}")
    n += 1
    evs = wait_events(n)
    record("tampered telemetry bot", (evs[0].get("traffic_class") == "UNVERIFIED_BOT") if evs else False, evs[0].get("reason") if evs else "none")

    passed = sum(1 for _, ok in RESULTS if ok)
    print(f"\nSUMMARY: {passed} PASS · {len(RESULTS)-passed} FAIL ({len(RESULTS)} checks)")
    return 0 if passed == len(RESULTS) else 1


if __name__ == "__main__":
    raise SystemExit(main())
