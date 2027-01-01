#!/usr/bin/env bash
# install-linux.sh — full Linux installer for Fox Studio + all prerequisites.
#
# Installs (idempotent, per-user binaries/configs; root only for apt packages):
#   * System packages: C/Rust build toolchain deps, GTK3, WebKitGTK 4.1, OpenSSL,
#     Ayatana AppIndicator, librsvg, patchelf, python3-yaml, python3-cryptography,
#     bubblewrap/nftables/tpm2-tools (Linux drivers/sandbox tools).
#   * Rust stable (rustup, ~/.cargo) and Node.js 22 LTS (~/.local/opt/node).
#   * Ollama binary (user-local ~/.local/bin + lib, unless already installed).
#   * Sibling fox-os checkout (encrypted memory fox.memoryd, Fox Lab, eval packs).
#   * AI-Agents-security-privacy-evaluation -> builds `agent-eval` and
#     `agent-eval-dashboard` and installs them to ~/.local/bin.
#   * AI-Agents-Patterns live catalog data (sparse checkout of data/ only, ~1 MB;
#     falls back to downloading the four JSON files directly).
#   * Fox Studio itself: fox-agentd + fox-ui Tauri release binary, frontend dist,
#     GNOME desktop entry + icon, env files and systemd user units.
#
# By default this finishes by running scripts/first-boot-linux.sh (secrets,
# service startup, model pulls, health checks). Pass --no-first-boot to stop
# after installation.
#
# Re-running upgrades in place. Existing env files and secret key files are
# preserved unless --force-env is given.
set -euo pipefail

SCRIPT_DIR="$(CDPATH= cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
STUDIO_DIR="$(CDPATH= cd -- "$SCRIPT_DIR/.." && pwd)"

EVAL_REPO_URL_DEFAULT="https://github.com/harishgovardhandamodar/AI-Agents-security-privacy-evaluation"
FOX_OS_REPO_URL_DEFAULT="https://github.com/harishgovardhandamodar/fox-os"
PATTERNS_REPO_URL_DEFAULT="https://github.com/harishgovardhandamodar/AI-Agents-Patterns"

PREFIX="${PREFIX:-$HOME/.local}"
FOX_OS_DIR="${FOX_OS_DIR:-$(dirname "$STUDIO_DIR")/fox-os}"
EVAL_REPO_URL="${EVAL_REPO_URL:-$EVAL_REPO_URL_DEFAULT}"
EVAL_BRANCH="${EVAL_BRANCH:-}"
EVAL_DIR="${EVAL_DIR:-}"
EVAL_DIR_EXPLICIT=0
[ -n "$EVAL_DIR" ] && EVAL_DIR_EXPLICIT=1
FOX_OS_BRANCH="${FOX_OS_BRANCH:-}"

WITH_SYSTEM_DEPS=1
WITH_FOX_OS=1
WITH_PATTERNS=1
WITH_OLLAMA=1
RUN_FIRST_BOOT=1
UPDATE_REPOS=0
FORCE_ENV=0
SKIP_MODELS=0
NO_LAUNCH=0

log()  { printf '\033[1;36m[fox-install]\033[0m %s\n' "$*"; }
warn() { printf '\033[1;33m[fox-install WARN]\033[0m %s\n' "$*" >&2; }
die()  { printf '\033[1;31m[fox-install ERROR]\033[0m %s\n' "$*" >&2; exit 1; }

usage() {
  cat <<EOF
Usage: $(basename "$0") [options]

Options:
  --prefix DIR          User install prefix for binaries (default: ~/.local)
  --fox-os-dir DIR      fox-os checkout (default: sibling ../fox-os next to fox-studio)
  --eval-repo URL       Eval suite git URL (default: $EVAL_REPO_URL_DEFAULT)
  --eval-branch NAME    Eval suite branch (default: remote default, master)
  --eval-dir DIR        Eval suite checkout dir (default: <fox-os>/external/AI-Agents-security-privacy-evaluation)
  --no-fox-os           Skip fox-os clone (memory & Lab bridges stay disabled)
  --no-patterns         Skip AI-Agents-Patterns live catalog data fetch
  --no-ollama           Do not install user-local Ollama binary/unit
  --no-system-deps      Skip apt system package installation
  --update              Pull --ff-only existing clean git checkouts before building
  --force-env           Overwrite existing ~/.config/fox-studio/*.env files
  --skip-models         Forward --skip-models to first boot (do not pull Ollama models)
  --no-launch           Forward --no-launch to first boot (do not open app window)
  --no-first-boot       Install only; do not run first-boot-linux.sh
  -h, --help            Show this help

Environment equivalents: PREFIX, FOX_OS_DIR, FOX_OS_BRANCH, EVAL_REPO_URL, EVAL_BRANCH, EVAL_DIR.
EOF
}

while [ $# -gt 0 ]; do
  case "$1" in
    --prefix) PREFIX="${2:?--prefix needs a value}"; shift 2 ;;
    --fox-os-dir) FOX_OS_DIR="${2:?--fox-os-dir needs a value}"; shift 2 ;;
    --eval-repo) EVAL_REPO_URL="${2:?--eval-repo needs a value}"; shift 2 ;;
    --eval-branch) EVAL_BRANCH="${2:?--eval-branch needs a value}"; shift 2 ;;
    --eval-dir) EVAL_DIR="${2:?--eval-dir needs a value}"; EVAL_DIR_EXPLICIT=1; shift 2 ;;
    --no-fox-os) WITH_FOX_OS=0; shift ;;
    --no-patterns) WITH_PATTERNS=0; shift ;;
    --no-ollama) WITH_OLLAMA=0; shift ;;
    --no-system-deps) WITH_SYSTEM_DEPS=0; shift ;;
    --update) UPDATE_REPOS=1; shift ;;
    --force-env) FORCE_ENV=1; shift ;;
    --skip-models) SKIP_MODELS=1; shift ;;
    --no-launch) NO_LAUNCH=1; shift ;;
    --no-first-boot) RUN_FIRST_BOOT=0; shift ;;
    -h|--help) usage; exit 0 ;;
    *) die "unknown option: $1 (see --help)" ;;
  esac
done

# Expand ~ if user passed a literal ~/... path from non-shell contexts
PREFIX="${PREFIX/#\~/$HOME}"
FOX_OS_DIR="${FOX_OS_DIR/#\~/$HOME}"
[ -z "$EVAL_DIR" ] && EVAL_DIR="$FOX_OS_DIR/external/AI-Agents-security-privacy-evaluation"
EVAL_DIR="${EVAL_DIR/#\~/$HOME}"

[ -f "$STUDIO_DIR/Cargo.toml" ] && [ -f "$STUDIO_DIR/fox-ui/package.json" ] || \
  die "could not locate fox-studio checkout root (got $STUDIO_DIR)"

export PATH="$HOME/.cargo/bin:$PREFIX/bin:/usr/local/bin:$PATH"
mkdir -p "$PREFIX/bin" "$PREFIX/opt"

# ---------------------------------------------------------------------------
# 1. OS + system packages (only privileged step)
# ---------------------------------------------------------------------------
detect_root_cmd() {
  ROOT_CMD=()
  if [ "$(id -u)" -eq 0 ]; then
    return 0
  elif command -v sudo >/dev/null 2>&1 && sudo -n true 2>/dev/null; then
    ROOT_CMD=(sudo -n)
  elif [ -t 0 ] && command -v sudo >/dev/null 2>&1; then
    ROOT_CMD=(sudo)
  elif command -v pkexec >/dev/null 2>&1; then
    ROOT_CMD=(pkexec)
  else
    die "root privileges needed for apt packages; run in a terminal with sudo, via pkexec (desktop), or pass --no-system-deps"
  fi
}

if [ "$WITH_SYSTEM_DEPS" -eq 1 ]; then
  command -v apt-get >/dev/null 2>&1 || die "automatic system deps support apt-get (Debian/Ubuntu); re-run with --no-system-deps on other distros"
  PKGS=(
    build-essential pkg-config curl git ca-certificates xz-utils zstd openssl
    python3 python3-yaml python3-cryptography file desktop-file-utils
    libssl-dev libgtk-3-dev libwebkit2gtk-4.1-dev libayatana-appindicator3-dev
    librsvg2-dev libsoup-3.0-dev libglib2.0-dev patchelf
    bubblewrap nftables tpm2-tools
  )
  ROOT_SCRIPT="$(mktemp)"
  chmod 700 "$ROOT_SCRIPT"
  {
    echo "set -euo pipefail"
    echo "export DEBIAN_FRONTEND=noninteractive"
    printf 'PKGS=('
    printf "'%s' " "${PKGS[@]}"
    printf ')\n'
    cat <<'EOS'
apt-get update
avail=()
for p in "${PKGS[@]}"; do
  if apt-cache show "$p" >/dev/null 2>&1; then
    avail+=("$p")
  else
    echo "WARN: package $p not in apt repositories — skipping" >&2
  fi
done
apt-get install -y -o Dpkg::Options::=--force-confdef -o Dpkg::Options::=--force-confold "${avail[@]}"
EOS
  } > "$ROOT_SCRIPT"
  detect_root_cmd
  log "Installing system packages via apt (root prompt may appear)..."
  "${ROOT_CMD[@]}" bash "$ROOT_SCRIPT"
  rm -f "$ROOT_SCRIPT"
else
  log "Skipping system packages (--no-system-deps)"
fi

# ---------------------------------------------------------------------------
# 2. Rust toolchain (rustup) and Node.js 22 LTS
# ---------------------------------------------------------------------------
if ! command -v cargo >/dev/null 2>&1 && [ ! -x "$HOME/.cargo/bin/cargo" ]; then
  log "Installing Rust stable via rustup..."
  curl --proto '=https' --tlsv1.2 -fsSL https://sh.rustup.rs -o /tmp/rustup-init-fox.sh
  sh /tmp/rustup-init-fox.sh -y --profile default --default-toolchain stable
  rm -f /tmp/rustup-init-fox.sh
else
  log "Rust already installed: $(command -v cargo || echo "$HOME/.cargo/bin/cargo")"
fi
export PATH="$HOME/.cargo/bin:$PREFIX/bin:$PATH"
rustc --version
cargo --version

node_ok() {
  command -v node >/dev/null 2>&1 && node -e 'process.exit(parseInt(process.versions.node.split(".")[0], 10) >= 20 ? 0 : 1)' 2>/dev/null
}

if ! node_ok; then
  log "Installing Node.js 22 LTS into $PREFIX/opt/node..."
  NODE_TMP="$(mktemp -d)"
  (
    cd "$NODE_TMP"
    case "$(uname -m)" in
      x86_64)  NODE_ARCH="linux-x64" ;;
      aarch64) NODE_ARCH="linux-arm64" ;;
      *) echo "Unsupported CPU arch for Node tarball: $(uname -m)" >&2; exit 1 ;;
    esac
    curl -fsSL https://nodejs.org/dist/index.json -o index.json
    VER="$(grep -o '"version":"v22\.[0-9.]*"' index.json | head -n 1 | cut -d'"' -f4)"
    [ -n "$VER" ] || { echo "Could not determine latest Node v22 release" >&2; exit 1; }
    log "Downloading Node $VER ($NODE_ARCH)..."
    curl -fsSLO "https://nodejs.org/dist/$VER/node-$VER-$NODE_ARCH.tar.xz"
    curl -fsSL "https://nodejs.org/dist/$VER/SHASUMS256.txt" -o SHASUMS256.txt
    grep "node-$VER-$NODE_ARCH.tar.xz" SHASUMS256.txt | sha256sum -c - >/dev/null
    mkdir -p "$PREFIX/opt"
    tar -xJf "node-$VER-$NODE_ARCH.tar.xz" -C "$PREFIX/opt"
    ln -sfn "$PREFIX/opt/node-$VER-$NODE_ARCH" "$PREFIX/opt/node"
  )
  rm -rf "$NODE_TMP"
  ln -sf "$PREFIX/opt/node/bin/node" "$PREFIX/bin/node"
  ln -sf "$PREFIX/opt/node/bin/npm" "$PREFIX/bin/npm"
  ln -sf "$PREFIX/opt/node/bin/npx" "$PREFIX/bin/npx"
fi
hash -r
node_ok || die "Node.js >= 20 not available after install attempt"
log "Using Node $(node --version), npm $(npm --version)"

# ---------------------------------------------------------------------------
# 3. Helper: clone or update git repo without clobbering local edits
# ---------------------------------------------------------------------------
clone_or_update() {
  local url="$1" dir="$2" branch="${3:-}" label="$4"
  if [ -d "$dir/.git" ]; then
    log "Using existing $label checkout at $dir"
    if [ "$UPDATE_REPOS" -eq 1 ]; then
      if git -C "$dir" diff --quiet && git -C "$dir" diff --cached --quiet; then
        git -C "$dir" pull --ff-only || warn "could not fast-forward $label (continuing with local HEAD)"
      else
        warn "$label checkout has local edits — skipping update"
      fi
    fi
  else
    if [ -e "$dir" ] && [ -n "$(ls -A "$dir" 2>/dev/null)" ]; then
      die "$dir exists and is not empty (not a git checkout)"
    fi
    log "Cloning $label from $url -> $dir"
    mkdir -p "$(dirname "$dir")"
    if [ -n "$branch" ]; then
      git clone --depth 1 --branch "$branch" "$url" "$dir"
    else
      git clone --depth 1 "$url" "$dir"
    fi
  fi
}

# ---------------------------------------------------------------------------
# 4. Companion checkouts: fox-os + AI-Agents-security-privacy-evaluation
# ---------------------------------------------------------------------------
if [ "$WITH_FOX_OS" -eq 1 ]; then
  clone_or_update "$FOX_OS_REPO_URL_DEFAULT" "$FOX_OS_DIR" "$FOX_OS_BRANCH" "fox-os"
elif [ "$EVAL_DIR_EXPLICIT" -eq 0 ]; then
  EVAL_DIR="$HOME/.local/share/fox-studio/src/AI-Agents-security-privacy-evaluation"
fi

clone_or_update "$EVAL_REPO_URL" "$EVAL_DIR" "$EVAL_BRANCH" "AI-Agents-security-privacy-evaluation"

log "Building agent-eval CLI and dashboard (release)..."
(cd "$EVAL_DIR" && cargo build --release -p agent-eval-cli -p agent-eval-dashboard)
install -Dm755 "$EVAL_DIR/target/release/agent-eval" "$PREFIX/bin/agent-eval"
install -Dm755 "$EVAL_DIR/target/release/agent-eval-dashboard" "$PREFIX/bin/agent-eval-dashboard"
log "Installed agent-eval and agent-eval-dashboard -> $PREFIX/bin"

# ---------------------------------------------------------------------------
# 5. AI-Agents-Patterns live catalog data (patterns.json etc.)
# ---------------------------------------------------------------------------
CATALOG_DIR=""
if [ "$WITH_PATTERNS" -eq 1 ]; then
  PATTERNS_DIR="$HOME/.local/share/fox-studio/src/AI-Agents-Patterns"
  PATTERNS_DATA="$PATTERNS_DIR/data"
  log "Fetching AI-Agents-Patterns catalog data (sparse: data/ only)..."
  if [ -d "$PATTERNS_DIR/.git" ]; then
    git -C "$PATTERNS_DIR" sparse-checkout set data || true
    git -C "$PATTERNS_DIR" checkout || true
  elif [ ! -e "$PATTERNS_DIR" ] || [ -z "$(ls -A "$PATTERNS_DIR" 2>/dev/null)" ]; then
    rm -rf "$PATTERNS_DIR"
    git clone --depth 1 --filter=blob:none --sparse "$PATTERNS_REPO_URL_DEFAULT" "$PATTERNS_DIR" && \
      git -C "$PATTERNS_DIR" sparse-checkout set data || true
  fi
  if [ -f "$PATTERNS_DATA/patterns.json" ] && [ -f "$PATTERNS_DATA/scenarios.json" ] && [ -f "$PATTERNS_DATA/cascades.json" ]; then
    CATALOG_DIR="$PATTERNS_DATA"
    log "Live catalog data ready at $CATALOG_DIR"
  else
    warn "sparse git checkout of catalog failed — downloading JSON files directly"
    CATALOG_DIR="$HOME/.local/share/fox-studio/catalog"
    mkdir -p "$CATALOG_DIR"
    PATTERNS_REF="$(curl -fsSL https://api.github.com/repos/harishgovardhandamodar/AI-Agents-Patterns | python3 -c "import sys,json; print(json.load(sys.stdin).get('default_branch','feat/architect-copilot'))")"
    for f in patterns.json scenarios.json cascades.json traces.json; do
      curl -fsSL "https://raw.githubusercontent.com/harishgovardhandamodar/AI-Agents-Patterns/$PATTERNS_REF/data/$f" -o "$CATALOG_DIR/$f" || true
    done
    [ -f "$CATALOG_DIR/patterns.json" ] || { CATALOG_DIR=""; warn "could not fetch live catalog — dashboard uses pinned fallback counts"; }
  fi
fi

# ---------------------------------------------------------------------------
# 6. Ollama (user-local install if missing and no router already on :11434)
# ---------------------------------------------------------------------------
router_up() { curl -fsS --max-time 2 http://127.0.0.1:11434/api/tags >/dev/null 2>&1; }

if [ "$WITH_OLLAMA" -eq 1 ]; then
  if command -v ollama >/dev/null 2>&1; then
    log "Ollama binary already available: $(command -v ollama)"
  elif router_up; then
    log "An Ollama router is already responding on 127.0.0.1:11434"
  else
    log "Installing user-local Ollama binary into $PREFIX (no root required)..."
    case "$(uname -m)" in
      x86_64)  OL_ARCH="amd64" ;;
      aarch64) OL_ARCH="arm64" ;;
      *) warn "unsupported arch $(uname -m) for prebuilt Ollama; install from https://ollama.com yourself"; OL_ARCH="" ;;
    esac
    if [ -n "$OL_ARCH" ]; then
      OL_TMP="$(mktemp -d)"
      if curl -fL --retry 3 -o "$OL_TMP/ollama.tar.zst" "https://ollama.com/download/ollama-linux-${OL_ARCH}.tar.zst"; then
        tar --zstd -xf "$OL_TMP/ollama.tar.zst" -C "$PREFIX"
      elif curl -fL --retry 3 -o "$OL_TMP/ollama.tgz" "https://ollama.com/download/ollama-linux-${OL_ARCH}.tgz"; then
        tar -xzf "$OL_TMP/ollama.tgz" -C "$PREFIX"
      else
        die "failed to download Ollama release tarball"
      fi
      rm -rf "$OL_TMP"
      [ -x "$PREFIX/bin/ollama" ] || die "Ollama extraction did not produce $PREFIX/bin/ollama"
      log "Installed Ollama $(ollama --version 2>/dev/null | head -n 1 || true)"
    fi
  fi
fi

# ---------------------------------------------------------------------------
# 7. Build Fox Studio frontend + release binaries
# ---------------------------------------------------------------------------
SCHEMA_REL="fox-ui/src-tauri/gen/schemas/linux-schema.json"
SCHEMA_WAS_CLEAN=0
if [ -d "$STUDIO_DIR/.git" ] && git -C "$STUDIO_DIR" diff --quiet -- "$SCHEMA_REL" 2>/dev/null; then
  SCHEMA_WAS_CLEAN=1
fi

log "Building fox-ui frontend (npm ci + npm run build)..."
(cd "$STUDIO_DIR/fox-ui" && npm ci --no-audit --no-fund && npm run build)

log "Building fox-agentd (release)..."
(cd "$STUDIO_DIR" && cargo build --release -p fox-agentd)

log "Building fox-ui Tauri desktop binary (release, custom-protocol)..."
(cd "$STUDIO_DIR/fox-ui" && npx tauri build)

if [ "$SCHEMA_WAS_CLEAN" -eq 1 ] && [ -d "$STUDIO_DIR/.git" ]; then
  git -C "$STUDIO_DIR" checkout -- "$SCHEMA_REL" 2>/dev/null || true
fi

TARGET_DIR="${CARGO_TARGET_DIR:-$STUDIO_DIR/target}"
FOX_UI_BIN="$TARGET_DIR/release/fox-ui"
FOX_AGENTD_BIN="$TARGET_DIR/release/fox-agentd"
[ -x "$FOX_UI_BIN" ] || FOX_UI_BIN="$STUDIO_DIR/fox-ui/src-tauri/target/release/fox-ui"
[ -x "$FOX_AGENTD_BIN" ] || die "fox-agentd release binary not found"

# ---------------------------------------------------------------------------
# 8. Install user files: binaries, web dist, icon, desktop entry, state dirs
# ---------------------------------------------------------------------------
log "Installing per-user files..."
install -Dm755 "$FOX_UI_BIN" "$PREFIX/bin/fox-ui"
install -Dm755 "$FOX_AGENTD_BIN" "$PREFIX/bin/fox-agentd"
chmod +x "$STUDIO_DIR/scripts/foxctl"
ln -sf "$STUDIO_DIR/scripts/foxctl" "$PREFIX/bin/foxctl"

FOX_SHARE="$HOME/.local/share/fox-studio"
mkdir -p "$FOX_SHARE"
rm -rf "$FOX_SHARE/ui-dist"
cp -R "$STUDIO_DIR/fox-ui/dist" "$FOX_SHARE/ui-dist"

install -Dm644 "$STUDIO_DIR/fox-ui/src-tauri/icons/icon.png" \
  "$HOME/.local/share/icons/hicolor/512x512/apps/os.fox.ui.png"

mkdir -p "$HOME/.local/share/applications"
cat > "$HOME/.local/share/applications/os.fox.ui.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=Fox Studio
GenericName=Fox OS Agentic Shell
Comment=Fox Studio — Fox OS agentic shell (Ember Den)
Exec=$PREFIX/bin/fox-ui
Icon=os.fox.ui
Terminal=false
Categories=Development;Utility;
Keywords=fox;agents;workflow;
StartupNotify=true
StartupWMClass=fox-ui
EOF
update-desktop-database "$HOME/.local/share/applications" 2>/dev/null || true

mkdir -p "$HOME/.local/share/fox/memory" \
         "$HOME/.local/share/fox/archive" \
         "$HOME/.local/share/fox/eval-dashboard" \
         "$HOME/.local/share/fox/eval-runs" \
         "$HOME/.local/state/fox-studio" \
         "$HOME/.config/fox-studio" \
         "$HOME/.config/systemd/user"

# ---------------------------------------------------------------------------
# 9. Environment files (preserved on re-install unless --force-env)
# ---------------------------------------------------------------------------
AGENTD_ENV="$HOME/.config/fox-studio/agentd.env"
EVALDASH_ENV="$HOME/.config/fox-studio/evaldash.env"

if [ ! -f "$AGENTD_ENV" ] || [ "$FORCE_ENV" -eq 1 ]; then
  {
    echo "# fox-agentd environment (systemd EnvironmentFile: KEY=value, no export)."
    echo "# Edit this file and run: systemctl --user restart os.fox.agentd.service"
    echo "FOX_AGENTD_HTTP=127.0.0.1:5171"
    echo "FOX_UI_HTTP=127.0.0.1:5170"
    echo "FOX_UI_DIST=$FOX_SHARE/ui-dist"
    echo "PATH=$PREFIX/bin:/usr/local/bin:/usr/bin:/bin"
    echo "FOX_AGENT_EVAL_BIN=$PREFIX/bin/agent-eval"
    if [ "$WITH_FOX_OS" -eq 1 ] && [ -d "$FOX_OS_DIR/daemons/fox" ]; then
      echo "FOX_OS_LIB=$FOX_OS_DIR/daemons"
    fi
    if [ -d "$FOX_OS_DIR/examples/eval-packs" ]; then
      echo "FOX_EVAL_PACKS_DIR=$FOX_OS_DIR/examples/eval-packs"
    fi
    echo "FOX_MEMORY_MASTER_KEY_FILE=$HOME/.local/share/fox/memory-master.key"
    echo "FOX_ARCHIVE_KEY_FILE=$HOME/.local/share/fox/archive.key"
    [ -n "$CATALOG_DIR" ] && echo "AGENT_EVAL_CATALOG_DIR=$CATALOG_DIR"
    echo "FOX_ROUTER_URL=http://127.0.0.1:11434"
    echo "AOS_CRITIC_MODEL=llama3.2:1b"
    echo "COUNCIL_SEAT_MODEL=llama3.1:8b"
    echo "# Local chair default fits laptop RAM. For the 23 GB chair model, pull qwen3.6:35b-mlx and set it below:"
    echo "COUNCIL_CHAIR_MODEL=llama3.1:8b"
    # Optional hardening (loopback-only by default; set to enable bearer auth):
    # FOX_AGENTD_TOKEN=change-me
    # AOS_LIVE_ENFORCEMENT=1  (Linux only: live nftables/cgroups kill switch — off/dry-run by default)
  } > "$AGENTD_ENV"
  chmod 600 "$AGENTD_ENV"
  log "Wrote $AGENTD_ENV"
else
  chmod 600 "$AGENTD_ENV" 2>/dev/null || true
  log "Preserving existing $AGENTD_ENV"
fi

if [ ! -f "$EVALDASH_ENV" ] || [ "$FORCE_ENV" -eq 1 ]; then
  {
    echo "# agent-eval-dashboard environment (systemd EnvironmentFile)."
    echo "# Edit and run: systemctl --user restart os.fox.evaldash.service"
    echo "HOST=127.0.0.1"
    echo "PORT=5176"
    echo "AGENT_STORE=$HOME/.local/share/fox/eval-dashboard/agents.json"
    echo "DASHBOARD_EXTENSIONS_DIR=$EVAL_DIR/extensions"
    [ -n "$CATALOG_DIR" ] && echo "AGENT_EVAL_CATALOG_DIR=$CATALOG_DIR"
    echo "OLLAMA_URL=http://127.0.0.1:11434"
    # Point the dashboard's OpenAI-compatible LLM backend at local Ollama
    # instead of the upstream non-local Tailscale default (100.101.3.115).
    echo "LLM_PRIMARY=fox"
    echo "FOX_LLM_URL=http://127.0.0.1:11434"
    echo "AXIOM_LLM_URL="
    echo "LLM_MODEL=llama3.1:8b"
    # Optional: set OPERATOR_TOKEN=... if ever exposing beyond loopback.
  } > "$EVALDASH_ENV"
  chmod 600 "$EVALDASH_ENV"
  log "Wrote $EVALDASH_ENV"
else
  chmod 600 "$EVALDASH_ENV" 2>/dev/null || true
  log "Preserving existing $EVALDASH_ENV"
fi

# ---------------------------------------------------------------------------
# 10. systemd user service units
# ---------------------------------------------------------------------------
cat > "$HOME/.config/systemd/user/os.fox.agentd.service" <<EOF
[Unit]
Description=Fox Studio Control Plane (fox-agentd)
After=network.target
Wants=os.fox.evaldash.service
After=os.fox.evaldash.service

[Service]
Type=simple
ExecStart=$PREFIX/bin/fox-agentd
WorkingDirectory=$STUDIO_DIR
EnvironmentFile=-$AGENTD_ENV
Restart=on-failure
RestartSec=3

[Install]
WantedBy=default.target
EOF

cat > "$HOME/.config/systemd/user/os.fox.evaldash.service" <<EOF
[Unit]
Description=Fox Studio agent-eval dashboard (:5176)
After=network.target

[Service]
Type=simple
ExecStart=$PREFIX/bin/agent-eval-dashboard --host 127.0.0.1 --port 5176
WorkingDirectory=$HOME/.local/share/fox/eval-dashboard
EnvironmentFile=-$EVALDASH_ENV
Restart=on-failure
RestartSec=3

[Install]
WantedBy=default.target
EOF

if [ "$WITH_OLLAMA" -eq 1 ] && [ -x "$PREFIX/bin/ollama" ]; then
  cat > "$HOME/.config/systemd/user/os.fox.ollama.service" <<EOF
[Unit]
Description=Fox Studio local Ollama router (user-local, :11434)
After=network.target

[Service]
Type=simple
ExecStart=$PREFIX/bin/ollama serve
WorkingDirectory=$HOME
Environment=OLLAMA_HOST=127.0.0.1:11434
Restart=on-failure
RestartSec=3

[Install]
WantedBy=default.target
EOF
fi

if command -v systemctl >/dev/null 2>&1 && systemctl --user list-unit-files >/dev/null 2>&1; then
  systemctl --user daemon-reload
fi

log "Installation phase complete."
log "Installed: $PREFIX/bin/fox-ui, $PREFIX/bin/fox-agentd, $PREFIX/bin/agent-eval, $PREFIX/bin/agent-eval-dashboard"

if [ "$RUN_FIRST_BOOT" -eq 1 ]; then
  FB_ARGS=(--prefix "$PREFIX")
  [ "$SKIP_MODELS" -eq 1 ] && FB_ARGS+=(--skip-models)
  [ "$NO_LAUNCH" -eq 1 ] && FB_ARGS+=(--no-launch)
  log "Running first-boot bring-up..."
  exec "$STUDIO_DIR/scripts/first-boot-linux.sh" "${FB_ARGS[@]}"
fi
