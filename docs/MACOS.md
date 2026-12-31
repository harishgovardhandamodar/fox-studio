# Fox Studio on macOS (Apple Silicon / Metal)

Fox Studio's native macOS build is a **universal-ready, arm64-native Tauri v2
app** (`os.fox.ui`, macOS 13.0+). Rendering runs inside **WKWebView**
(`WebKit.framework`), which uses **Metal** natively on Apple Silicon for GPU
compositing, WebGL and WebGPU — no custom Metal shaders or extra entitlements
are required for the current DOM/SVG UI (`@xyflow/react`).

> A native Mach-O `.app`/`.dmg` **cannot be cross-compiled from Linux**: it
> needs Apple's macOS SDK, Xcode tooling, Apple's linker, and macOS-only
> bundlers (`iconutil`, `codesign`, `hdiutil`). Build on a Mac (or a macOS CI
> runner). See `scripts/build-macos-arm64.sh`.

## Prerequisites (on macOS 13+)

```sh
xcode-select --install                 # Apple SDK, clang, ld64, iconutil, hdiutil
curl -fsSL https://sh.rustup.rs | sh   # rustup (apt/homebrew rustc cannot add Apple targets)
# Node.js 22 LTS from https://nodejs.org (node + npm on PATH)
```

## Build (native Apple Silicon arm64)

```sh
cd /path/to/fox-studio
./scripts/build-macos-arm64.sh
```

Or manually (on Apple Silicon the host triple is already
`aarch64-apple-darwin`, so no `--target` is needed — see the linker
note in `scripts/build-macos-arm64.sh`):

```sh
rustup target add aarch64-apple-darwin
cd fox-ui && npm ci
(cd src-tauri && cargo build --release --bins --features tauri/custom-protocol)
npx tauri build
```

> **macOS 26+ linker note:** the default ld64 on macOS 26/27 emits
> dylibs with a mis-aligned LINKEDIT string pool that dyld rejects, so
> proc-macro `.dylib`s fail to load (`E0463: can't find crate`).
> `scripts/build-macos-arm64.sh` detects macOS ≥ 26 and adds
> `-C link-arg=-ld_classic` via `RUSTFLAGS`, pre-building with cargo
> (the only way Cargo applies `RUSTFLAGS` to host/proc-macro units)
> before letting Tauri bundle. If you hit `E0463` manually, delete the
> corrupt `target/release/deps/lib*_*.dylib` files and rebuild with
> `RUSTFLAGS="-C link-arg=-ld_classic"`.

`fox-ui/src-tauri/tauri.macos.conf.json` is merged automatically on macOS and
enables `.app` + `.dmg` bundling, `icons/icon.icns`, and
`minimumSystemVersion: "13.0"` (Metal 3 / modern WebKit). The Linux base
`tauri.conf.json` keeps `bundle.active: false`.

Outputs (workspace `target/` — `fox-ui/src-tauri` is a root-workspace
member; with an explicit `--target aarch64-apple-darwin` they land in
`target/aarch64-apple-darwin/release/bundle/` instead):

- `target/release/bundle/macos/fox-ui.app`
- `target/release/bundle/dmg/fox-ui_0.1.0_aarch64.dmg`

Verify native arm64 + code signature:

```sh
lipo -archs target/release/bundle/macos/fox-ui.app/Contents/MacOS/fox-ui
# arm64
codesign -dv --verbose=4 target/release/bundle/macos/fox-ui.app
```

Ad-hoc signed `.app` builds may need `xattr -dr com.apple.quarantine /Applications/fox-ui.app`
to open on first launch.

## Control plane (`fox-agentd`) on macOS

The desktop shell talks to `fox-agentd` on `127.0.0.1:5171` (and the same
frontend is served at `127.0.0.1:5170` when `FOX_UI_DIST` is set). Build and
install it as a per-user launchd agent:

```sh
cargo build --release -p fox-agentd
mkdir -p "$HOME/.local/bin" "$HOME/.local/share/fox-studio"
cp target/release/fox-agentd "$HOME/.local/bin/fox-agentd"
cp -r fox-ui/dist "$HOME/.local/share/fox-studio/ui-dist"

cat > "$HOME/Library/LaunchAgents/os.fox.agentd.plist" <<'EOF'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>Label</key><string>os.fox.agentd</string>
  <key>ProgramArguments</key><array><string>/Users/YOUR_USER/.local/bin/fox-agentd</string></array>
  <key>EnvironmentVariables</key><dict>
    <key>FOX_AGENTD_HTTP</key><string>127.0.0.1:5171</string>
    <key>FOX_UI_HTTP</key><string>127.0.0.1:5170</string>
    <key>FOX_UI_DIST</key><string>/Users/YOUR_USER/.local/share/fox-studio/ui-dist</string>
  </dict>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><true/>
</dict></plist>
EOF
# Replace YOUR_USER, then:
launchctl load -w "$HOME/Library/LaunchAgents/os.fox.agentd.plist"
curl -fsS http://127.0.0.1:5171/api/health
```

`fox-agentd` stores its state under `$HOME/.local/share/fox/` on macOS as well
(override with `FOX_RUNS_DIR`).

The Memory Inspector (`/api/aos/memory/*`) bridges to the Python
`fox.memoryd` package from the sibling `fox-os` checkout. If `fox-os` sits
next to `fox-studio` (`~/codebase/fox-os`), it is auto-discovered
(`fox_os_lib()`); otherwise set `FOX_OS_LIB` to its `daemons/` dir in the
plist. The encrypted store also needs `FOX_MEMORY_MASTER_KEY` in the
plist environment. Without the package the endpoints return 503 by design
(fail-closed), not because the UI is broken. Prefer
`FOX_MEMORY_MASTER_KEY_FILE` (path to a 0600 hex key file) over an inline
master key in the plist. Or store the key in the login Keychain with
`scripts/memory_keychain.sh store --from-file <keyfile>` and set
`FOX_MEMORY_KEYCHAIN_SERVICE=fox-studio-memory` in the plist — agentd
fetches it via `security find-generic-password` and injects it for
`fox.memoryd` (key-file env remains as fallback if the item is absent).

### agent-eval dashboard (:5176) + eval binaries

The Swarm Lab embeds the upstream `agent-eval-dashboard` on `:5176` and
preflight/gold runs shell out to the `agent-eval` CLI. Both come from the
public `AI-Agents-security-privacy-evaluation` repo (cloned into
`fox-os/external/` by `fox-os/build/build.sh`):

```sh
git clone --depth 1 https://github.com/harishgovardhandamodar/AI-Agents-security-privacy-evaluation \
  ~/codebase/fox-os/external/AI-Agents-security-privacy-evaluation
cd ~/codebase/fox-os/external/AI-Agents-security-privacy-evaluation
RUSTFLAGS="-C link-arg=-ld_classic" cargo build --release -p agent-eval-cli -p agent-eval-dashboard
cp target/release/agent-eval target/release/agent-eval-dashboard ~/.local/bin/
# plist env for os.fox.agentd: FOX_AGENT_EVAL_BIN=~/.local/bin/agent-eval
#   FOX_EVAL_PACKS_DIR=~/codebase/fox-os/examples/eval-packs
# + a second launchd agent os.fox.evaldash running
#   ~/.local/bin/agent-eval-dashboard --host 127.0.0.1 --port 5176
#   (WorkingDirectory ~/.local/share/fox/eval-dashboard, RunAtLoad+KeepAlive)
```

## Troubleshooting (macOS)

Local processes: `fox-ui.app` → `fox-agentd` (:5171 API, :5170 web UI) →
`agent-eval-dashboard` (:5176) · Ollama router (:11434) · `python3 -m
fox.memoryd` (on-demand, from the fox-os checkout). The Den **Setup** button
runs `GET /api/setup/status` and diagnoses all of these; the failures below
are the ones it exists for.

| Symptom | Cause / fix |
|---|---|
| “Den offline — fox-agentd (:5171) unreachable” | agentd not running. `launchctl bootstrap gui/$(id -u) ~/Library/LaunchAgents/os.fox.agentd.plist` (or dev: `cargo run -p fox-agentd`). Note plain `launchctl kickstart` reuses the *old* plist env — bootout+bootstrap after editing the plist. |
| agent-eval dashboard panel blank | Nothing on :5176 (see above) or the Tauri CSP lacks `frame-src http://127.0.0.1:5176` (fixed in `tauri.conf.json`). `curl -s -o /dev/null -w '%{http_code}' http://127.0.0.1:5176/` should be 200. |
| Memory view 503 “fox-os python package not found” | `fox_os_lib()` found no package. Clone `fox-os` as a sibling of `fox-studio`, or set `FOX_OS_LIB=<fox-os>/daemons`. The child also needs the `cryptography` pip package under the *system* python launchd uses: `/usr/bin/python3 -m pip install --user cryptography`. |
| Memory 502 “FOX_MEMORY_MASTER_KEY not set…” | Set `FOX_MEMORY_MASTER_KEY_FILE` (0600 hex key) in the agentd plist env, then bootout+bootstrap. TPM sealing is Linux-only. |
| Agent nodes return empty output; critic always soft-kills | Pinned models not installed (`llama3.2:8b`, critic `llama3.2:1b`, pattern default `qwen2.5-32b-instruct`). `ollama pull …` each (Setup card lists what's missing). Critic fail-closed on missing model is by design. |
| Build fails `E0463: can't find crate` / “mis-aligned LINKEDIT string pool” | macOS 26+ ld64 bug. Use `./scripts/build-macos-arm64.sh` (adds `-C link-arg=-ld_classic` on macOS ≥26); if a stale corrupt dylib is cached, `cargo clean` and rebuild. |
| First launch blocked by Gatekeeper | Local builds are ad-hoc signed: `xattr -dr com.apple.quarantine /Applications/fox-ui.app`. Distribution builds need a Developer ID identity + notarization (below). |
| Eval preflight “skipped”, gold run 503 | `agent-eval` binary not found — see dashboard section above (`FOX_AGENT_EVAL_BIN`). |
| 401 from mutating agentd calls | `FOX_AGENTD_TOKEN` is set on the server but the token isn't pasted into the sidebar footer field (sent as Bearer; SSE uses `?token=`). Unset the env to return to open loopback dev mode. Plain GETs stay open by design. |
| Web UI (:5170) shows an old version after rebuilding | agentd serves the FOX_UI_DIST copy, which goes stale: refresh it with `rm -rf ~/.local/share/fox-studio/ui-dist && cp -R fox-ui/dist ~/.local/share/fox-studio/ui-dist` (the Tauri app embeds fresh assets regardless). |
| Cmd+Space doesn't open the palette | macOS reserves Cmd+Space for Spotlight — the palette is Ctrl+Space in-window and **Alt+Space** system-wide (global-shortcut plugin). HITL arrivals also fire native notifications when permission is granted. |

## Signing and notarization (distribution)

Local builds are ad-hoc signed by default. `scripts/sign-and-notarize.sh`
wraps the steps below (no-op with instructions when
`APPLE_SIGNING_IDENTITY` is unset). CI's `release` job (tags `v*` or
`Beta_*`) builds a universal binary, runs that script when the
`APPLE_SIGNING_IDENTITY` / `NOTARY_KEYCHAIN_PROFILE` secrets are
configured, and drafts a GitHub release — without secrets it ships
ad-hoc signed (the build script disables signed updater artifacts when
no updater key is configured instead of failing).
For distribution outside Xcode:

1. Set `bundle.macOS.signingIdentity` in `fox-ui/src-tauri/tauri.macos.conf.json`
   to your **Developer ID Application** certificate hash/name.
2. Build, then notarize and staple the `.dmg`:

```sh
xcrun notarytool submit path/to/fox-ui_0.1.0_aarch64.dmg \
  --keychain-profile "AC_PASSWORD" --wait
xcrun stapler staple path/to/fox-ui_0.1.0_aarch64.dmg
```

**Auto-updates:** the updater plugin is wired (sidebar → *Check for
updates*, endpoint = GitHub Releases `latest.json`, pubkey in
`tauri.conf.json`). The private key lives **outside the repo** at
`~/.local/share/fox-studio/updater.key` — back it up somewhere safe;
losing it means users can't verify future updates. For CI releases, add
that file's contents as the `TAURI_SIGNING_PRIVATE_KEY` repo secret
(+ optional password secret); tagged builds then emit signed
`.app.tar.gz` artifacts + `latest.json` for the updater. Until a tagged
release is published with those artifacts, “Check for updates” simply
reports no update available.

**Release checklist:**

1. Bump `version` in `fox-ui/src-tauri/tauri.conf.json`, `fox-ui/package.json`,
   and workspace `Cargo.toml` to the same value.
2. `git tag v0.1.0 && git push origin v0.1.0` — CI `release` job builds the
   universal binary and drafts a GitHub release.
3. Publish the draft in the GitHub web UI (the updater endpoint
   `releases/latest/download/latest.json` resolves only once published).
4. Optional but recommended: add repo secrets via *Settings → Secrets and
   variables → Actions* — `TAURI_SIGNING_PRIVATE_KEY` (contents of your local
   updater key), `APPLE_CERTIFICATE_P12` (base64), `APPLE_CERTIFICATE_PASSWORD`,
   `APPLE_SIGNING_IDENTITY`, `NOTARY_KEYCHAIN_PROFILE`. Without them releases
   ship ad-hoc signed with no updater artifacts (build still succeeds).
5. Code-required secrets cannot be set from a machine without `gh` CLI or
   browser access — that step is manual by necessity, not oversight. The
   generated updater keypair itself never enters the repo.

An Intel Mac can also cross-compile the arm64 target with
`--target aarch64-apple-darwin` because Apple's SDK is universal, but building
on Apple Silicon is recommended for testing Metal/WKWebView behavior.
