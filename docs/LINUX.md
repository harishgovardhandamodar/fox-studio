# Fox Studio on Linux — Full Install & First Boot

This guide covers installing Fox Studio **plus every local prerequisite and
companion service** on Linux (Debian/Ubuntu tested, including Ubuntu 26.10),
with no Fox OS image build required. The macOS equivalent (`.app` bundles,
`launchd` agents, Keychain keys) is in [MACOS.md](MACOS.md).

Two idempotent scripts in `scripts/` do the whole job:

| Script | Role |
|---|---|
| `scripts/install-linux.sh` | Installs all OS/toolchain prerequisites, clones and builds companions, builds and installs Fox Studio, writes env files, systemd user units and the desktop launcher, then runs first boot by default. |
| `scripts/first-boot-linux.sh` | First-boot bring-up (also safe to re-run any time): generates missing secrets, starts the model router, pulls default models, enables and restarts services, runs end-to-end health and bridge checks, and opens the app window on GUI sessions. |

## Quickstart

```sh
git clone https://github.com/harishgovardhandamodar/fox-studio
cd fox-studio
./scripts/install-linux.sh
```

Root is needed **only** for `apt-get install`. Privilege escalation picks, in
order: root itself → `sudo -n` (cached credentials) → interactive `sudo` when
run in a terminal → `pkexec` (a desktop password dialog appears when running
non-interactively, e.g. from an IDE or agent). Everything else is installed
per-user under your home directory.

To install without immediately running first boot:

```sh
./scripts/install-linux.sh --no-first-boot
./scripts/first-boot-linux.sh            # bring the stack up when ready
```

## What gets installed

### System packages (via `apt`, root)
- Rust/C build prerequisites: `build-essential`, `pkg-config`, `libssl-dev`,
  `patchelf`, `file`
- Tauri v2 desktop stack: `libgtk-3-dev`, `libwebkit2gtk-4.1-dev`,
  `libayatana-appindicator3-dev`, `librsvg2-dev`, `libsoup-3.0-dev`,
  `libglib2.0-dev`
- Python bridge dependencies: `python3`, `python3-yaml`, `python3-cryptography`
  (used by `fox.memoryd` Fernet encryption via `PYTHONPATH` — uses system
  `/usr/bin/python3` dist-packages)
- Host tooling and Linux primitives: `curl`, `git`, `ca-certificates`,
  `xz-utils`, `zstd`, `openssl`, `desktop-file-utils`, `bubblewrap`,
  `nftables`, `tpm2-tools`

### Toolchains and model router (per-user, no root)
- **Rust stable** via `rustup` into `~/.cargo` if `cargo` is missing.
- **Node.js 22 LTS** into `~/.local/opt/node-v22.*` (symlinked at
  `~/.local/opt/node` and `~/.local/bin/{node,npm,npx}`) if Node < 20 or missing.
- **Ollama** user-local release tarball extracted into `~/.local`
  (`~/.local/bin/ollama`, `~/.local/lib/ollama`) when no `ollama` binary exists,
  plus user unit `os.fox.ollama.service` bound to `127.0.0.1:11434`.
  If an Ollama router is already serving `127.0.0.1:11434`, first boot uses it.

### Companion repositories
- **`fox-os`** cloned to `../fox-os` (a sibling of `fox-studio`, matching
  `fox-agentd`'s auto-discovery) — override with `--fox-os-dir` / `FOX_OS_DIR`.
  Provides `daemons/fox` (`fox.memoryd` encrypted memory and Fox Lab
  `bench`/`archive`/`constitution`/`gamelab`/`longhorizon`/`publish` modules)
  and `examples/eval-packs`.
- **`AI-Agents-security-privacy-evaluation`** cloned to
  `<fox-os>/external/AI-Agents-security-privacy-evaluation` (already in
  `fox-os`'s `.gitignore`) — override with `--eval-dir` or `--eval-repo` /
  `--eval-branch`. Builds `-p agent-eval-cli -p agent-eval-dashboard` in
  release mode and installs:
  - `~/.local/bin/agent-eval`
  - `~/.local/bin/agent-eval-dashboard`
- **`AI-Agents-Patterns`** live catalog data (sparse checkout of `data/` only)
  into `~/.local/share/fox-studio/src/AI-Agents-Patterns/data` so the eval
  dashboard and `agent-eval catalog` run with `live=true` (107 patterns)
  instead of pinned fallback data. Falls back to fetching the JSON files
  directly if sparse checkout fails; skipped with `--no-patterns`.

### Fox Studio app (per-user)
- `fox-ui` frontend (`npm ci && npm run build`), `fox-agentd` release binary,
  and `fox-ui` Tauri release binary (`npx tauri build`).
- Installed to:
  - `~/.local/bin/fox-ui`, `~/.local/bin/fox-agentd`
  - `~/.local/bin/foxctl` → `scripts/foxctl` in this checkout
  - `~/.local/share/fox-studio/ui-dist` (served by `fox-agentd` on `:5170`)
  - `~/.local/share/icons/hicolor/512x512/apps/os.fox.ui.png`
  - `~/.local/share/applications/os.fox.ui.desktop` ("Fox Studio" launcher)

## Running services (`systemd --user`)

First boot enables and starts three user units (all bind loopback only):

| Unit | What | Endpoints |
|---|---|---|
| `os.fox.agentd.service` | `fox-agentd` control plane (`EnvironmentFile=~/.config/fox-studio/agentd.env`, `WorkingDirectory` = fox-studio checkout) | API `127.0.0.1:5171`, web UI `127.0.0.1:5170` |
| `os.fox.evaldash.service` | `agent-eval-dashboard` (`EnvironmentFile=~/.config/fox-studio/evaldash.env`, `WorkingDirectory=~/.local/share/fox/eval-dashboard`, `DASHBOARD_EXTENSIONS_DIR=<eval-suite>/extensions`) | Dashboard + Swarm iframe `127.0.0.1:5176` |
| `os.fox.ollama.service` | User-local `ollama serve` (`OLLAMA_HOST=127.0.0.1:11434`), only when installed user-locally | Model router `127.0.0.1:11434` |

Desktop session: units are `WantedBy=default.target`, so they start at login
and stop at logout. For a headless server where services must keep running
after logout (or start before login):

```sh
sudo loginctl enable-linger "$USER"
```

On hosts without a working `systemctl --user` instance (e.g. minimal
containers), `first-boot-linux.sh` falls back to detached background
processes and writes PID/log files under `~/.local/state/fox-studio/`.

Common management commands:

```sh
systemctl --user status os.fox.agentd.service os.fox.evaldash.service os.fox.ollama.service
journalctl --user -u os.fox.agentd.service -f
systemctl --user restart os.fox.agentd.service   # after editing agentd.env
```

## Secrets and environment files

### Generated secrets (0600, never overwritten)
First boot creates them only if missing (via `openssl rand -hex 32`):

- `~/.local/share/fox/memory-master.key` — hex-encoded 32-byte master key read
  by `fox.memoryd` via `FOX_MEMORY_MASTER_KEY_FILE` (Fernet keys are derived
  per SPIFFE ID). Keep this file backed up and private: rotating it makes
  previously stored encrypted memory undecryptable.
- `~/.local/share/fox/archive.key` — HMAC signing key for Fox Lab archive
  entries (`FOX_ARCHIVE_KEY_FILE` is read by `fox-agentd` and injected as
  `FOX_ARCHIVE_KEY`).

### `~/.config/fox-studio/agentd.env`
Preserved on re-install unless `--force-env` is passed. Defaults set by the
installer:

- `FOX_AGENTD_HTTP=127.0.0.1:5171`, `FOX_UI_HTTP=127.0.0.1:5170`,
  `FOX_UI_DIST=~/.local/share/fox-studio/ui-dist` (expanded path), `PATH`
  including `~/.local/bin` so child processes find `agent-eval` and `ollama`.
- `FOX_AGENT_EVAL_BIN=~/.local/bin/agent-eval`
- `FOX_OS_LIB=<fox-os>/daemons` (enables `fox.memoryd` and `/api/lab/*`)
- `FOX_EVAL_PACKS_DIR=<fox-os>/examples/eval-packs` (sample eval packs)
- `FOX_MEMORY_MASTER_KEY_FILE`, `FOX_ARCHIVE_KEY_FILE`
- `AGENT_EVAL_CATALOG_DIR=<...>/AI-Agents-Patterns/data` (live catalog)
- `FOX_ROUTER_URL=http://127.0.0.1:11434`, `AOS_CRITIC_MODEL=llama3.2:1b`
- `COUNCIL_SEAT_MODEL=llama3.1:8b` and `COUNCIL_CHAIR_MODEL=llama3.1:8b`
  (overrides the macOS/Metal default chair `qwen3.6:35b-mlx` so councils run
  comfortably on a Linux laptop; see `--all-models` below).

Format rules: systemd `EnvironmentFile` syntax (`KEY=value`, **no `export`**,
no inline shell expansion). Edit and run
`systemctl --user restart os.fox.agentd.service`.

### `~/.config/fox-studio/evaldash.env`
Configures `agent-eval-dashboard` on loopback with local Ollama as its LLM
backend (avoids upstream non-local defaults):

- `HOST=127.0.0.1`, `PORT=5176`
- `AGENT_STORE=~/.local/share/fox/eval-dashboard/agents.json`
- `DASHBOARD_EXTENSIONS_DIR=<eval-suite>/extensions` (container dir of sample
  extensions) and `AGENT_EVAL_CATALOG_DIR`
- `OLLAMA_URL=http://127.0.0.1:11434`, `LLM_MODEL=llama3.1:8b`
- `LLM_PRIMARY=fox`, `FOX_LLM_URL=http://127.0.0.1:11434` (dashboard appends
  `/v1/chat/completions` and `/v1/models` itself — do **not** add `/v1`), and
  `AXIOM_LLM_URL=` (empty, dropping the non-local default fallback).

## Model downloads (`first-boot-linux.sh`)

Default model pulls (only if not already present in `/api/tags`):

| Model | Size | Role |
|---|---|---|
| `llama3.2:1b` | ~1.3 GB | Semantic critic (`CriticConfig` default, loopback `/api/generate`) |
| `llama3.1:8b` | ~4.9 GB | Council seats, extractor slot, dashboard LLM, default local chair |

The third pinned model in `fox-agentd`'s Den Setup check, `qwen3.6:35b-mlx`,
is ~23 GB (`nvfp4` MLX weights) and targets high-memory Apple Silicon / GPU
hosts. It is **not** pulled by default, so on a normal Linux laptop
`/api/setup/status` shows one expected `WARN` on "model router (:11434)" for
that tag only. To opt in (downloads ~23 GB and switches `COUNCIL_CHAIR_MODEL`
to `qwen3.6:35b-mlx`):

```sh
./scripts/first-boot-linux.sh --all-models
```

Other model options:

```sh
./scripts/first-boot-linux.sh --skip-models                  # pull nothing
./scripts/first-boot-linux.sh --models "llama3.2:1b qwen2.5:7b"
FOX_BOOT_MODELS="llama3.2:1b llama3.1:8b" ./scripts/first-boot-linux.sh
```

## Options reference

### `scripts/install-linux.sh`
| Flag | Effect |
|---|---|
| `--prefix DIR` | User binary install prefix (default `~/.local`) |
| `--fox-os-dir DIR` | `fox-os` checkout path (default sibling `../fox-os`) |
| `--eval-repo URL`, `--eval-branch NAME`, `--eval-dir DIR` | Customize the eval suite clone |
| `--no-fox-os` | Skip `fox-os` clone (memory & Lab bridges stay disabled; eval repo goes to `~/.local/share/fox-studio/src/...` unless `--eval-dir` given) |
| `--no-patterns` | Skip `AI-Agents-Patterns` catalog fetch |
| `--no-ollama` | Do not install user-local Ollama binary/unit |
| `--no-system-deps` | Skip `apt` packages (for non-apt distros where you installed equivalents yourself) |
| `--update` | `git pull --ff-only` clean existing checkouts before building |
| `--force-env` | Overwrite existing `~/.config/fox-studio/*.env` files (normally preserved) |
| `--skip-models`, `--no-launch` | Forwarded to first boot |
| `--no-first-boot` | Stop after installation without running first boot |

Environment equivalents: `PREFIX`, `FOX_OS_DIR`, `FOX_OS_BRANCH`,
`EVAL_REPO_URL`, `EVAL_BRANCH`, `EVAL_DIR`.

### `scripts/first-boot-linux.sh`
| Flag | Effect |
|---|---|
| `--prefix DIR` | Prefix used at install time (default `~/.local`) |
| `--skip-models` | Skip model pulls |
| `--models "a b"` | Space-separated model list to ensure present |
| `--all-models` | Also pull `qwen3.6:35b-mlx` (~23 GB) and set it as `COUNCIL_CHAIR_MODEL` |
| `--no-launch` | Do not launch the desktop window at the end |

Both scripts support `-h` / `--help`.

## Upgrading / re-running

Re-running `./scripts/install-linux.sh` rebuilds and reinstalls everything in
place, preserving existing env files and secret keys. Add `--update` to also
fast-forward clean `fox-os` and eval checkouts. Never use `--force-env` if you
have hand-edited `~/.config/fox-studio/*.env` and want to keep your edits.

## Security and expected `setup_status` warnings on Linux

By default everything binds `127.0.0.1` and the following `/api/setup/status`
entries report `WARN` on a fresh Linux desktop install — all intentional:

- **`agentd auth token` / `dashboard operator token` (unset)** — keeps bearer
  tokens unset on loopback so the Tauri webview, web UI (`:5170`), and the
  Swarm tab's embedded dashboard iframe (`:5176`) work out of the box without
  extra header/token plumbing. Before exposing any port beyond loopback, set
  `FOX_AGENTD_TOKEN` in `agentd.env` and `OPERATOR_TOKEN` in `evaldash.env`
  and restart the services (put an authenticated reverse proxy in front for
  non-local access).
- **`model router (:11434)` missing `qwen3.6:35b-mlx`** — expected unless you
  passed `--all-models` (see above).
- **`command sandbox` (none — direct shell fallback)** — `scripts/fox-sandbox-exec.sh`
  is macOS `sandbox-exec` only. On Linux, `fox-agentd` runs command nodes via
  `sh -c` unless `FOX_SANDBOX_BIN` points to a wrapper speaking the
  `run --level <L> --criticality <c> -- <cmd...>` interface (respecting
  `FOX_SANDBOX_RW` / `FOX_SANDBOX_RO`). `bubblewrap` and `nftables` are
  installed by the script as host prerequisites, but agentd does not
  auto-wrap commands with `bwrap` by default.
- **`enforcement drivers` (`kill=dry_run snapshots=dry_run`)** — fail-closed
  simulation is the safe default. Live nftables/cgroup enforcement on a real
  Fox OS host is opt-in via `AOS_LIVE_ENFORCEMENT=1` (requires appropriate
  privileges/CAP_NET_ADMIN and cgroup setup; a plain unprivileged systemd
  user service cannot apply nftables rules).
- **Keychain-backed master key row is absent** — `keychain_master_key()` uses
  macOS `security`. On Linux `fox.memoryd` reads
  `FOX_MEMORY_MASTER_KEY_FILE` directly; verified by first boot's live
  `POST /api/aos/memory/query` smoke test.

## What first boot verifies

After waiting for HTTP 200 on `:5176/api/health`, `:5171/api/health` and
`:5170/`, `first-boot-linux.sh` runs live checks through `fox-agentd` and
`:5176` and prints `PASS`/`WARN` lines:

1. `agent-eval` binary (`/api/eval/catalog` → `catalog live=true patterns=107 ...`).
2. Dashboard live catalog (`:5176/api/patterns` → `total=107 live=True`).
3. Encrypted memory bridge (`POST /api/aos/memory/query` using `fox.memoryd` +
   the generated master key + `python3-cryptography`).
4. Fox Lab `fox-os` bridge (`/api/lab/bench/packs` → 8 bench packs).

It also prints the full `/api/setup/status` card summary and launches the
desktop app via `gtk-launch os.fox.ui` on graphical sessions unless
`--no-launch` is given.

## Troubleshooting

- **`fox-agentd` failed to start / port already in use**: check
  `journalctl --user -u os.fox.agentd.service -n 100` and
  `ss -ltnp | grep -E '5170|5171|5176|11434'`. If you previously started a
  manual `cargo run -p fox-agentd` or `ollama serve` in a terminal, stop it or
  switch to systemd-managed services so only one instance binds each port.
- **`python3` cryptography errors from `fox.memoryd`**: confirm
  `/usr/bin/python3 -c "import cryptography, yaml; print('ok')"` succeeds.
  The service `PATH` intentionally prefers system `/usr/bin/python3` over
  virtualenvs so apt's `python3-cryptography` is visible.
- **Manual CLI use of `foxctl`, `ollama`, `agent-eval`**: make sure
  `~/.local/bin` is on your shell `PATH` (`~/.profile` / `~/.bashrc` normally
  include it on Ubuntu; re-login if you just added it).
- **Non-Debian/Ubuntu distro**: run with `--no-system-deps` after installing
  your distro's equivalents of the packages listed at the top (especially
  WebKitGTK 4.1, libsoup 3, OpenSSL headers, Python `cryptography` and `yaml`,
  `patchelf`, `zstd`).
