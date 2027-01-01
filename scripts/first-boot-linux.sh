#!/usr/bin/env bash
# first-boot-linux.sh — first boot / bring-up of an installed Fox Studio stack.
#
# Safe to re-run at any time (idempotent). Run by scripts/install-linux.sh by
# default, or directly on its own after installing:
#
#   ./scripts/first-boot-linux.sh
#
# What it does:
#   1. Generates missing local secrets (0600) — never overwrites existing keys:
#        ~/.local/share/fox/memory-master.key   (Hippocampus memory master key)
#        ~/.local/share/fox/archive.key         (archive HMAC signing key)
#   2. Brings up the Ollama model router on 127.0.0.1:11434 (user systemd unit
#      if not already served by another Ollama process).
#   3. Pulls local-friendly models by default: llama3.2:1b (critic) and
#      llama3.1:8b (council seats / extractor / dashboard LLM).
#      (--all-models also pulls qwen3.6:35b-mlx, ~23 GB, and updates chair env.)
#   4. Enables + starts systemd user services:
#        os.fox.evaldash.service   (agent-eval-dashboard on :5176)
#        os.fox.agentd.service     (fox-agentd API :5171 + web UI :5170)
#      (Falls back to detached processes with PID files if `systemctl --user`
#       is unavailable, e.g. a headless container without systemd.)
#   5. Waits for health endpoints, verifies live catalog / memory / Lab bridges,
#      prints /api/setup/status, and opens the Fox Studio window on GUI sessions.
set -euo pipefail

SCRIPT_DIR="$(CDPATH= cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
STUDIO_DIR="$(CDPATH= cd -- "$SCRIPT_DIR/.." && pwd)"

PREFIX="${PREFIX:-$HOME/.local}"
MODELS="${FOX_BOOT_MODELS:-llama3.2:1b llama3.1:8b}"
SKIP_MODELS=0
ALL_MODELS=0
NO_LAUNCH=0

log()  { printf '\033[1;36m[fox-boot]\033[0m %s\n' "$*"; }
warn() { printf '\033[1;33m[fox-boot WARN]\033[0m %s\n' "$*" >&2; }
die()  { printf '\033[1;31m[fox-boot ERROR]\033[0m %s\n' "$*" >&2; exit 1; }

usage() {
  cat <<EOF
Usage: $(basename "$0") [options]

Options:
  --prefix DIR       Install prefix used at install time (default: ~/.local)
  --skip-models      Do not download any Ollama models
  --models "a b"     Space-separated model list to ensure present
                     (default: "llama3.2:1b llama3.1:8b")
  --all-models       Also pull qwen3.6:35b-mlx (~23 GB download, high RAM) and
                     set COUNCIL_CHAIR_MODEL to it in agentd.env
  --no-launch        Do not launch the desktop app window at the end
  -h, --help         Show this help
EOF
}

while [ $# -gt 0 ]; do
  case "$1" in
    --prefix) PREFIX="${2:?--prefix needs a value}"; shift 2 ;;
    --skip-models) SKIP_MODELS=1; shift ;;
    --models) MODELS="${2:?--models needs a value}"; shift 2 ;;
    --all-models) ALL_MODELS=1; shift ;;
    --no-launch) NO_LAUNCH=1; shift ;;
    -h|--help) usage; exit 0 ;;
    *) die "unknown option: $1 (see --help)" ;;
  esac
done

PREFIX="${PREFIX/#\~/$HOME}"
export PATH="$PREFIX/bin:$HOME/.cargo/bin:/usr/local/bin:/usr/bin:/bin:$PATH"
ROUTER_URL="${FOX_ROUTER_URL:-http://127.0.0.1:11434}"

FOX_STATE="$HOME/.local/share/fox"
FOX_SHARE="$HOME/.local/share/fox-studio"
STATE_LOG="$HOME/.local/state/fox-studio"
AGENTD_ENV="$HOME/.config/fox-studio/agentd.env"
EVALDASH_ENV="$HOME/.config/fox-studio/evaldash.env"
UNIT_DIR="$HOME/.config/systemd/user"

mkdir -p "$FOX_STATE/memory" "$FOX_STATE/archive" "$FOX_STATE/eval-dashboard" "$FOX_STATE/eval-runs" "$STATE_LOG"

have_systemd_user() {
  command -v systemctl >/dev/null 2>&1 && systemctl --user list-unit-files >/dev/null 2>&1
}

# ---------------------------------------------------------------------------
# 1. Secrets (0600, atomic write, never clobber existing)
# ---------------------------------------------------------------------------
gen_key_file() {
  local path="$1"
  if [ -s "$path" ]; then
    chmod 600 "$path"
    return 0
  fi
  log "Generating new key file $path (0600)..."
  local tmp
  tmp="$(mktemp "$(dirname "$path")/.key.XXXXXX")"
  if command -v openssl >/dev/null 2>&1; then
    openssl rand -hex 32 > "$tmp"
  else
    python3 -c "import secrets; print(secrets.token_hex(32))" > "$tmp"
  fi
  chmod 600 "$tmp"
  mv "$tmp" "$path"
}

gen_key_file "$FOX_STATE/memory-master.key"
gen_key_file "$FOX_STATE/archive.key"

# ---------------------------------------------------------------------------
# 2. Model router (Ollama on 127.0.0.1:11434)
# ---------------------------------------------------------------------------
router_up() { curl -fsS --max-time 2 "$ROUTER_URL/api/tags" >/dev/null 2>&1; }

if router_up; then
  log "Model router already responding at $ROUTER_URL"
else
  if ! command -v ollama >/dev/null 2>&1; then
    warn "ollama binary not found — skipping model router startup"
  else
    log "Starting local Ollama router on 127.0.0.1:11434..."
    if have_systemd_user && [ -f "$UNIT_DIR/os.fox.ollama.service" ]; then
      systemctl --user daemon-reload
      systemctl --user enable os.fox.ollama.service >/dev/null 2>&1 || true
      systemctl --user start os.fox.ollama.service
    else
      ( OLLAMA_HOST=127.0.0.1:11434 nohup ollama serve >> "$STATE_LOG/ollama.log" 2>&1 & echo $! > "$STATE_LOG/ollama.pid" )
    fi
  fi
fi

if command -v ollama >/dev/null 2>&1; then
  for _ in $(seq 1 30); do
    router_up && break
    sleep 1
  done
  if router_up; then
    log "Model router is up at $ROUTER_URL"
  else
    warn "model router did not respond within 30s (critic fails closed until router is up)"
  fi
fi

# ---------------------------------------------------------------------------
# 3. Models (critic llama3.2:1b + seat llama3.1:8b by default)
# ---------------------------------------------------------------------------
model_present() {
  local model="$1"
  python3 - "$ROUTER_URL" "$model" <<'PYEOF'
import json, sys, urllib.request
url, want = sys.argv[1].rstrip('/'), sys.argv[2]
try:
    with urllib.request.urlopen(url + "/api/tags", timeout=3) as r:
        names = [m.get("name", "") for m in json.load(r).get("models", [])]
except Exception:
    sys.exit(1)
ok = want in names or (":" not in want and (want + ":latest") in names)
sys.exit(0 if ok else 1)
PYEOF
}

if [ "$SKIP_MODELS" -eq 0 ] && router_up && command -v ollama >/dev/null 2>&1; then
  export OLLAMA_HOST="$ROUTER_URL"
  PULL_LIST="$MODELS"
  [ "$ALL_MODELS" -eq 1 ] && PULL_LIST="$PULL_LIST qwen3.6:35b-mlx"
  for m in $PULL_LIST; do
    if model_present "$m"; then
      log "Model present: $m"
    else
      if [ "$m" = "qwen3.6:35b-mlx" ]; then
        warn "Pulling qwen3.6:35b-mlx (~23 GB download; requires substantial RAM)..."
      else
        log "Pulling model $m..."
      fi
      ollama pull "$m" || warn "failed to pull $m — continuing (see Den Setup & health hints)"
    fi
  done
  unset OLLAMA_HOST

  if [ "$ALL_MODELS" -eq 1 ] && model_present "qwen3.6:35b-mlx" && [ -f "$AGENTD_ENV" ]; then
    python3 - "$AGENTD_ENV" <<'PYEOF'
import sys
p = sys.argv[1]
lines = open(p).read().splitlines(keepends=True)
out, seen = [], False
for ln in lines:
    if ln.startswith("COUNCIL_CHAIR_MODEL="):
        out.append("COUNCIL_CHAIR_MODEL=qwen3.6:35b-mlx\n")
        seen = True
    else:
        out.append(ln)
if not seen:
    out.append("COUNCIL_CHAIR_MODEL=qwen3.6:35b-mlx\n")
open(p, "w").write("".join(out))
PYEOF
    log "Set COUNCIL_CHAIR_MODEL=qwen3.6:35b-mlx in $AGENTD_ENV"
  fi
fi

# ---------------------------------------------------------------------------
# 4. Start dashboard (:5176) and control plane (:5171 + web :5170)
# ---------------------------------------------------------------------------
[ -f "$AGENTD_ENV" ] || die "missing $AGENTD_ENV — run scripts/install-linux.sh first"
[ -x "$PREFIX/bin/fox-agentd" ] || die "missing $PREFIX/bin/fox-agentd — run scripts/install-linux.sh first"
[ -x "$PREFIX/bin/agent-eval-dashboard" ] || warn "$PREFIX/bin/agent-eval-dashboard missing — dashboard service may not start"

start_detached() {
  # Fallback for hosts without systemd --user: source KEY=value env file safely.
  local name="$1" pidfile="$STATE_LOG/$1.pid" logfile="$STATE_LOG/$1.log" envfile="$2"
  shift 2
  if [ -f "$pidfile" ] && kill -0 "$(cat "$pidfile" 2>/dev/null)" 2>/dev/null; then
    kill "$(cat "$pidfile")" 2>/dev/null || true
    sleep 1
  fi
  log "Starting $name (detached, no systemd --user)..."
  (
    set -a
    # shellcheck disable=SC1090
    . "$envfile"
    set +a
    cd "$HOME"
    nohup "$@" >> "$logfile" 2>&1 &
    echo $! > "$pidfile"
  )
}

if have_systemd_user && [ -f "$UNIT_DIR/os.fox.agentd.service" ]; then
  USE_SYSTEMD=1
  log "Enabling and starting systemd user services..."
  systemctl --user daemon-reload
  systemctl --user enable os.fox.agentd.service os.fox.evaldash.service >/dev/null 2>&1 || true
  systemctl --user restart os.fox.evaldash.service
  # Restart agentd after model pulls so the critic warm-up sees llama3.2:1b.
  systemctl --user restart os.fox.agentd.service
else
  USE_SYSTEMD=0
  warn "systemd --user not available — falling back to detached processes (logs/PIDs in $STATE_LOG)"
  [ -x "$PREFIX/bin/agent-eval-dashboard" ] && start_detached agent-eval-dashboard "$EVALDASH_ENV" \
    "$PREFIX/bin/agent-eval-dashboard" --host 127.0.0.1 --port 5176
  start_detached fox-agentd "$AGENTD_ENV" "$PREFIX/bin/fox-agentd"
fi

# ---------------------------------------------------------------------------
# 5. Health checks and end-to-end bridge verification
# ---------------------------------------------------------------------------
wait_http() {
  local url="$1" label="$2" code=0
  for _ in $(seq 1 40); do
    code="$(curl -s -o /dev/null -w '%{http_code}' --max-time 2 "$url" 2>/dev/null || echo 000)"
    if [ "$code" = "200" ]; then
      log "OK: $label ($url)"
      return 0
    fi
    sleep 1
  done
  warn "not ready: $label ($url, last HTTP $code)"
  return 1
}

wait_http "http://127.0.0.1:5176/api/health" "agent-eval dashboard (:5176)" || true
wait_http "http://127.0.0.1:5171/api/health" "fox-agentd API (:5171)" || true
wait_http "http://127.0.0.1:5170/" "fox-ui web mode (:5170)" || true

log "Verifying companion integrations..."
python3 - <<'PYEOF'
import json, urllib.request

def get(path):
    with urllib.request.urlopen("http://127.0.0.1:5171" + path, timeout=30) as r:
        return r.status, json.load(r)

def post(path, body):
    req = urllib.request.Request("http://127.0.0.1:5171" + path, data=json.dumps(body).encode(),
                                 headers={"content-type": "application/json"}, method="POST")
    try:
        with urllib.request.urlopen(req, timeout=30) as r:
            return r.status, json.load(r)
    except urllib.error.HTTPError as e:
        return e.code, json.loads(e.read().decode() or "{}")

checks = []
try:
    s, d = get("/api/eval/catalog")
    checks.append(("agent-eval binary (via /api/eval/catalog)", s == 200 and d.get("available") is True,
                   str(d.get("raw") or d.get("error") or "")[:120]))
except Exception as e:
    checks.append(("agent-eval binary (via /api/eval/catalog)", False, str(e)))

try:
    with urllib.request.urlopen("http://127.0.0.1:5176/api/patterns", timeout=10) as r:
        p = json.load(r)
    checks.append(("agent-eval dashboard live catalog (:5176/api/patterns)",
                   p.get("total", 0) > 0, f"total={p.get('total')} live={p.get('live')}"))
except Exception as e:
    checks.append(("agent-eval dashboard live catalog", False, str(e)))

try:
    s, d = post("/api/aos/memory/query", {"spiffe_id": "spiffe://fox-os.local/first-boot", "query": ""})
    checks.append(("encrypted memory bridge (fox.memoryd)", s == 200 and "error" not in d,
                   "ok" if s == 200 else str(d)[:120]))
except Exception as e:
    checks.append(("encrypted memory bridge (fox.memoryd)", False, str(e)))

try:
    s, d = get("/api/lab/bench/packs")
    checks.append(("Fox Lab fox-os bridge (/api/lab/bench/packs)", s == 200 and "packs" in d,
                   f"{len(d.get('packs', []))} bench packs" if s == 200 else str(d)[:120]))
except Exception as e:
    checks.append(("Fox Lab fox-os bridge", False, str(e)))

for name, ok, detail in checks:
    print(f"  {'PASS' if ok else 'WARN'}  {name}: {detail}")

print("\n  Den Setup & health (/api/setup/status):")
try:
    _, st = get("/api/setup/status")
    for c in st.get("checks", []):
        tag = {"ok": "OK  ", "warn": "WARN", "fail": "FAIL"}.get(c.get("status"), c.get("status", "")[:4].upper())
        print(f"  [{tag}] {c.get('name')}: {c.get('detail')}")
        if c.get("hint") and c.get("status") != "ok":
            print(f"          hint: {c['hint']}")
except Exception as e:
    print(f"  could not fetch /api/setup/status: {e}")
PYEOF

log "Service summary:"
if [ "${USE_SYSTEMD:-0}" -eq 1 ]; then
  systemctl --user --no-pager --lines=0 status os.fox.agentd.service os.fox.evaldash.service 2>/dev/null | grep -E "●|Active:" || true
fi

# Optional linger hint for headless servers (services surviving logout):
CURRENT_USER="${USER:-$(id -un)}"
if ! loginctl show-user "$CURRENT_USER" 2>/dev/null | grep -q "Linger=yes"; then
  log "Tip (headless servers only): run 'sudo loginctl enable-linger $CURRENT_USER' to keep services running after logout."
fi

# ---------------------------------------------------------------------------
# 6. Launch desktop app on GUI sessions unless disabled
# ---------------------------------------------------------------------------
update-desktop-database "$HOME/.local/share/applications" 2>/dev/null || true

if [ "$NO_LAUNCH" -eq 0 ] && [ -n "${WAYLAND_DISPLAY:-}${DISPLAY:-}" ] && command -v gtk-launch >/dev/null 2>&1; then
  log "Launching Fox Studio desktop window..."
  gtk-launch os.fox.ui > "$STATE_LOG/fox-studio-ui.log" 2>&1 &
  disown 2>/dev/null || true
fi

cat <<EOF

Fox Studio bring-up complete.
  Desktop app : gtk-launch os.fox.ui  (or "Fox Studio" in your app launcher)
  Web UI      : http://127.0.0.1:5170/
  API health  : http://127.0.0.1:5171/api/health
  Dashboard   : http://127.0.0.1:5176/
  Model router: http://127.0.0.1:11434/

  Config env files (edit then restart service):
    $AGENTD_ENV
    $EVALDASH_ENV
EOF
