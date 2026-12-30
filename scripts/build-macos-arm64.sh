#!/usr/bin/env bash
# Build a native Apple Silicon (arm64) Fox Studio .app + .dmg on macOS.
# GPU rendering uses WKWebView's native Metal compositing (WebKit.framework).
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
UI_DIR="$ROOT/fox-ui"
TAURI_DIR="$UI_DIR/src-tauri"
TARGET="aarch64-apple-darwin"

if [[ "$(uname -s)" != "Darwin" ]]; then
  echo "error: native macOS .app/.dmg builds require macOS (Xcode SDK, iconutil, codesign, hdiutil)." >&2
  echo "This host is $(uname -sm). Run this script on an Apple Silicon Mac." >&2
  exit 1
fi

if ! xcode-select -p >/dev/null 2>&1; then
  echo "Xcode Command Line Tools are missing; starting the installer..."
  xcode-select --install
  echo "Finish the installer, then re-run this script." >&2
  exit 1
fi

if ! command -v npm >/dev/null 2>&1; then
  echo "error: Node.js 22 LTS + npm are required (https://nodejs.org)." >&2
  exit 1
fi

if ! command -v rustup >/dev/null 2>&1; then
  echo "error: rustup is required to add the $TARGET target (https://sh.rustup.rs)." >&2
  exit 1
fi

rustup target add "$TARGET"

# macOS 26+ ld64 bug: the default linker emits dylibs with a mis-aligned
# LINKEDIT string pool, which dyld rejects ("mis-aligned LINKEDIT string
# pool") — every proc-macro .dylib then fails to dlopen (E0463). The
# classic linker lays out LINKEDIT compatibly. Cargo only applies
# RUSTFLAGS to proc-macro/build-script (host) units in a plain host
# build, so pre-build with cargo below and let Tauri reuse the good
# artifacts when bundling.
MACOS_MAJOR="$(sw_vers -productVersion 2>/dev/null | cut -d. -f1)"
if [[ "${MACOS_MAJOR:-0}" -ge 26 ]]; then
  export RUSTFLAGS="${RUSTFLAGS:+$RUSTFLAGS }-C link-arg=-ld_classic"
  echo "macOS $MACOS_MAJOR: using classic linker (RUSTFLAGS=$RUSTFLAGS)"
fi

cd "$UI_DIR"
npm ci --no-audit --no-fund

# A committed icon.icns is included; regenerate it from icon.png if missing.
if [[ ! -f "$TAURI_DIR/icons/icon.icns" ]]; then
  ICONSET="$(mktemp -d)"
  trap 'rm -rf "$ICONSET"' EXIT
  for s in 16 32 64 128 256 512; do
    sips -z "$s" "$s" "$TAURI_DIR/icons/icon.png" --out "$ICONSET/icon_${s}x${s}.png" >/dev/null
  done
  sips -z 1024 1024 "$TAURI_DIR/icons/icon.png" --out "$ICONSET/icon_512x512@2x.png" >/dev/null
  iconutil -c icns "$ICONSET" -o "$TAURI_DIR/icons/icon.icns"
fi

# Pre-build host artifacts with cargo so proc-macro dylibs are linked
# with the classic linker (see above); `tauri build` then reuses them.
(cd "$TAURI_DIR" && cargo build --release --bins --features tauri/custom-protocol)

# On an arm64 host the host triple already is aarch64-apple-darwin;
# passing --target would make cargo skip RUSTFLAGS for host units.
TAURI_TARGET_ARGS=(--target "$TARGET")
if [[ "$(uname -m)" == "arm64" ]]; then
  TAURI_TARGET_ARGS=()
fi

# bundle.active, targets, icon, and minimumSystemVersion come from
# tauri.macos.conf.json (merged automatically on macOS).
npx tauri build "${TAURI_TARGET_ARGS[@]}"

# Workspace builds land in $ROOT/target (fox-ui/src-tauri is a member of
# the root workspace); look there and in the per-package dir just in case.
echo
echo "Built bundles:"
find "$ROOT/target" "$TAURI_DIR/target" -maxdepth 5 \( -name '*.app' -o -name '*.dmg' \) -print 2>/dev/null | sort -u

APP="$(find "$ROOT/target" "$TAURI_DIR/target" -maxdepth 6 -path '*bundle/macos/*.app' -print -quit 2>/dev/null || true)"
if [[ -n "$APP" && -f "$APP/Contents/MacOS/fox-ui" ]]; then
  echo
  echo "Binary architecture: $(lipo -archs "$APP/Contents/MacOS/fox-ui")"
  codesign -dv --verbose=2 "$APP" 2>&1 | head -8 || true
fi
