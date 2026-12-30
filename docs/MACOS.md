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
(fail-closed), not because the UI is broken.

## Signing and notarization (distribution)

Local builds are ad-hoc signed by default. For distribution outside Xcode:

1. Set `bundle.macOS.signingIdentity` in `fox-ui/src-tauri/tauri.macos.conf.json`
   to your **Developer ID Application** certificate hash/name.
2. Build, then notarize and staple the `.dmg`:

```sh
xcrun notarytool submit path/to/fox-ui_0.1.0_aarch64.dmg \
  --keychain-profile "AC_PASSWORD" --wait
xcrun stapler staple path/to/fox-ui_0.1.0_aarch64.dmg
```

An Intel Mac can also cross-compile the arm64 target with
`--target aarch64-apple-darwin` because Apple's SDK is universal, but building
on Apple Silicon is recommended for testing Metal/WKWebView behavior.
