#!/usr/bin/env bash
# Install + (re)deploy the local fox-gate edge stack via launchd:
#   os.fox.gateedge  — fox-gate-edge binary on 127.0.0.1:8080 (classify +
#                      forward legitimate traffic, 403 bots, POST telemetry
#                      to fox-agentd /api/gate/telemetry)
#   os.fox.gateup    — python3 http.server on 127.0.0.1:8081 serving docs/
#                      (stand-in upstream origin behind the edge)
# Usage: ./scripts/install-fox-gate-edge.sh [path-to-fox-gate-edge-binary]
# Default binary: target/debug/fox-gate-edge (build: cargo build -p fox-gate-edge)
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
BIN="${1:-$ROOT/target/debug/fox-gate-edge}"
DEST="$HOME/.local/bin/fox-gate-edge"
AGENTD_PLIST="$HOME/Library/LaunchAgents/os.fox.agentd.plist"

[[ -x "$BIN" ]] || { echo "binary not found/executable: $BIN (run: cargo build -p fox-gate-edge)" >&2; exit 1; }
mkdir -p "$(dirname "$DEST")" "$HOME/.local/share/fox" "$HOME/Library/LaunchAgents"
cp "$BIN" "$DEST"
chmod +x "$DEST"

python3 - "$ROOT" "$DEST" "$AGENTD_PLIST" <<'PY'
import os, plistlib, sys
root, dest, agentd_plist = sys.argv[1], sys.argv[2], sys.argv[3]
token = ""
try:
    token = plistlib.load(open(agentd_plist, "rb"))["EnvironmentVariables"].get("FOX_AGENTD_TOKEN", "")
except Exception:
    pass
home = os.path.expanduser("~")
def service(label, args, env, log):
    return {
        "Label": label,
        "ProgramArguments": args,
        "EnvironmentVariables": env,
        "RunAtLoad": True,
        "KeepAlive": True,
        "ThrottleInterval": 10,
        "StandardOutPath": log,
        "StandardErrorPath": log,
    }
edge = service(
    "os.fox.gateedge", [dest],
    {
        "FOX_GATE_ADDR": "127.0.0.1:8080",
        "FOX_GATE_UPSTREAM": "http://127.0.0.1:8081",
        "FOX_GATE_AGENTD": "http://127.0.0.1:5171",
        "FOX_AGENTD_TOKEN": token,
    },
    f"{home}/.local/share/fox/fox-gate-edge.log",
)
up = service(
    "os.fox.gateup",
    ["/usr/bin/python3", "-m", "http.server", "8081", "--bind", "127.0.0.1", "--directory", os.path.join(root, "docs")],
    {},
    f"{home}/.local/share/fox/fox-gate-upstream.log",
)
for name, d in [("os.fox.gateedge", edge), ("os.fox.gateup", up)]:
    p = f"{home}/Library/LaunchAgents/{name}.plist"
    with open(p, "wb") as f:
        plistlib.dump(d, f)
    print(f"wrote {p}")
PY

UID_NOW="$(id -u)"
for svc in os.fox.gateup os.fox.gateedge; do
  launchctl bootout "gui/$UID_NOW/$svc" 2>/dev/null || true
  launchctl bootstrap "gui/$UID_NOW" "$HOME/Library/LaunchAgents/$svc.plist"
  echo "bootstrapped $svc"
done
sleep 2
echo "--- edge health ---"
curl -s -m 5 http://127.0.0.1:8080/__gate/health || echo "(edge not responding yet — see ~/.local/share/fox/fox-gate-edge.log)"
echo
echo "--- upstream ---"
curl -s -m 5 -o /dev/null -w '%{http_code}\n' http://127.0.0.1:8081/ || true
