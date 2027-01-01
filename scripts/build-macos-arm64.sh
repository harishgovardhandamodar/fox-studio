#!/usr/bin/env bash
# Build a native Apple Silicon (arm64) Fox Studio .app + .dmg on macOS.
# GPU rendering uses WKWebView's native Metal compositing (WebKit.framework).
# Set UNIVERSAL=1 for a universal binary (arm64 + x86_64 via lipo).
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
if [[ "${UNIVERSAL:-0}" == "1" ]]; then
  rustup target add x86_64-apple-darwin
fi

# macOS 26+ ld64 bug: the default linker emits dylibs with a mis-aligned
# LINKEDIT string pool, which dyld rejects ("mis-aligned LINKEDIT string
# pool") — every proc-macro .dylib then fails to dlopen (E0463). The
# classic linker lays out LINKEDIT compatibly. Cargo only applies
# RUSTFLAGS to proc-macro/build-script (host) units in a plain host
# build, so pre-build with cargo below and let Tauri reuse the good
# artifacts when bundling.
MACOS_MAJOR="$(sw_vers -productVersion 2>/dev/null | cut -d. -f1)"
if [[ "${MACOS_MAJOR:-0}" -ge 26 ]]; then
  # RUSTC_WRAPPER (not RUSTFLAGS): Cargo skips RUSTFLAGS for host units
  # (proc-macros/build scripts) in cross/universal builds, and those are
  # exactly the dylibs dyld must be able to dlopen. The wrapper injects
  # -ld_classic into every rustc invocation. The pre-build below still
  # warms host artifacts so Tauri's bundling step reuses them.
  export RUSTC_WRAPPER="$ROOT/scripts/rustc-classic-wrapper.sh"
  # Cargo skips RUSTFLAGS for host units (proc-macros) in cross builds;
  # CARGO_ENCODED_RUSTFLAGS is honored through tauri build's nested cargo
  # invocations, so host proc-macro dylibs are also linked classically.
  export CARGO_ENCODED_RUSTFLAGS=$'-C\x1flink-arg=-ld_classic'
  echo "macOS $MACOS_MAJOR: using classic linker via RUSTC_WRAPPER + CARGO_ENCODED_RUSTFLAGS"

fi

# Updater artifacts are signed at build time; with a pubkey configured
# Tauri fails without the private key. Reuse the local keypair if present
# (CI passes TAURI_SIGNING_PRIVATE_KEY from secrets instead).
if [[ -z "${TAURI_SIGNING_PRIVATE_KEY:-}" && -f "$HOME/.local/share/fox-studio/updater.key" ]]; then
  export TAURI_SIGNING_PRIVATE_KEY="$HOME/.local/share/fox-studio/updater.key"
  echo "Updater signing: using local key ~/.local/share/fox-studio/updater.key"
fi

# No signing key anywhere (e.g. CI without secrets): disable updater
# artifact creation for this build instead of failing post-bundle.
# The app still builds (ad-hoc signed); signed updates resume once
# TAURI_SIGNING_PRIVATE_KEY is configured.
TAURI_CONFIG_ARGS=()
if [[ -z "${TAURI_SIGNING_PRIVATE_KEY:-}" ]]; then
  echo "Updater signing: NO key configured - building without signed updater artifacts"
  TAURI_CONFIG_ARGS=(--config '{"bundle":{"createUpdaterArtifacts":false}}')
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

# Clear any stale proc-macro dylib whose fingerprint is still considered
# fresh by Cargo (it would otherwise skip rebuilding it through the wrapper).
python3 - "$ROOT/target" <<'PYEOF'
import ctypes, glob, os, shutil, sys
root = sys.argv[1]
for dylib in glob.glob(os.path.join(root, "release/deps/*.dylib")):
    if os.path.basename(dylib).startswith("libfox_ui_lib"):
        continue
    try:
        ctypes.CDLL(dylib)
        continue
    except OSError:
        pass
    base = os.path.basename(dylib)[:-len(".dylib")]
    namehash = base[3:] if base.startswith("lib") else base
    for fp in glob.glob(os.path.join(root, "release/.fingerprint/" + namehash + "-*")):
        shutil.rmtree(fp, ignore_errors=True)
    for extra in glob.glob(os.path.join(os.path.dirname(dylib), base + ".*")):
        try: os.unlink(extra)
        except OSError: pass
    print("cleared stale proc-macro dylib:", os.path.basename(dylib))
PYEOF

# Pre-build host artifacts with cargo so proc-macro dylibs are linked
# with the classic linker (see above); `tauri build` then reuses them.
(cd "$TAURI_DIR" && RUSTFLAGS="${RUSTFLAGS:-} -C link-arg=-ld_classic" cargo build --release --bins --features tauri/custom-protocol)

# Self-heal: Cargo may consider a previously-built corrupt proc-macro
# dylib "fresh" (the wrapper is not in host-unit fingerprints), so
# delete every dylib dyld cannot load and let Cargo rebuild it
# through the wrapper. Do NOT delete dylibs here: the host build above
# already produced them through the wrapper, and deleting them makes
# Cargo rebuild inside `tauri build` (whose host units ignore RUSTC_WRAPPER).
# Instead fail loud if an unloadable dylib remains.
# Verify every proc-macro dylib built above is dlopen-able. Do NOT delete
# unloadable dylibs here: Cargo considers their fingerprints fresh and
# would rebuild them inside `tauri build` (whose host units ignore the
# wrapper), recreating the corrupt artifact.
python3 - "$ROOT/target" <<'PYEOF'
import ctypes, glob, os, sys
root = sys.argv[1]
bad = []
for dylib in glob.glob(os.path.join(root, "**/release/deps/*.dylib"), recursive=True):
  # libfox_ui_lib.dylib loads only with the Tauri app's embedded frameworks;
  # dlopen from plain python lacks those and is not a proc-macro dylib.
  if os.path.basename(dylib).startswith("libfox_ui_lib"):
      continue
  try:
      ctypes.CDLL(dylib)
  except OSError:
      bad.append(os.path.basename(dylib))
if bad:
  print("FATAL: unloadable proc-macro dylibs (macOS 26+ LINKEDIT bug):", bad[:8], file=sys.stderr)
  sys.exit(1)
print("classic-linker check: all release dylibs load cleanly")
PYEOF


# On an arm64 host the host triple already is aarch64-apple-darwin;
# passing --target would make cargo skip RUSTFLAGS for host units.
# UNIVERSAL=1 overrides: build both slices and lipo them together
# (host proc-macro artifacts from the pre-build above are reused).
TAURI_TARGET_ARGS=(--target "$TARGET")
if [[ "${UNIVERSAL:-0}" == "1" ]]; then
  TAURI_TARGET_ARGS=(--target universal-apple-darwin)
elif [[ "$(uname -m)" == "arm64" ]]; then
  TAURI_TARGET_ARGS=()
fi

# bundle.active, targets, icon, and minimumSystemVersion come from
# tauri.macos.conf.json (merged automatically on macOS).
# macOS 26+: `tauri build --target universal-apple-darwin` compiles host
# proc-macro units (curve25519_dalek_derive) via a nested rustc that ignores
# RUSTC_WRAPPER; pass -ld_classic through RUSTFLAGS so that unit is linked
# classically too (otherwise dyld rejects its dylib with mis-aligned LINKEDIT).
RUSTFLAGS="${RUSTFLAGS:-} -C link-arg=-ld_classic" \
  npx tauri build ${TAURI_TARGET_ARGS[@]+"${TAURI_TARGET_ARGS[@]}"} ${TAURI_CONFIG_ARGS[@]+"${TAURI_CONFIG_ARGS[@]}"}

# Workspace builds land in $ROOT/target (fox-ui/src-tauri is a member of
# the root workspace); look there and in the per-package dir just in case.
echo
echo "Built bundles:"
find "$ROOT/target" "$TAURI_DIR/target" -maxdepth 5 \( -name '*.app' -o -name '*.dmg' \) -print 2>/dev/null | sort -u || true

if [[ "${UNIVERSAL:-0}" == "1" ]]; then
  APP="$(find "$ROOT/target" -maxdepth 6 -path '*universal-apple-darwin/release/bundle/macos/*.app' -print 2>/dev/null | head -1 || true)"
else
  APP="$(find "$ROOT/target" "$TAURI_DIR/target" -maxdepth 6 -path '*bundle/macos/*.app' -print 2>/dev/null | head -1 || true)"
fi
if [[ -n "$APP" && -f "$APP/Contents/MacOS/fox-ui" ]]; then
  echo
  echo "Binary architecture: $(lipo -archs "$APP/Contents/MacOS/fox-ui")"
  codesign -dv --verbose=2 "$APP" 2>&1 | head -8 || true
fi

# Keep the web-mode copy (served by fox-agentd on :5170) in sync with the
# freshly built frontend — otherwise :5170 silently serves a stale UI
# (this bit us repeatedly; the Tauri app embeds fresh assets regardless).
UI_DIST_LIVE="$HOME/.local/share/fox-studio/ui-dist"
if [[ -d "$UI_DIST_LIVE" && -d "$ROOT/fox-ui/dist" ]]; then
  echo "Syncing web-mode UI copy -> $UI_DIST_LIVE"
  rm -rf "$UI_DIST_LIVE"
  cp -R "$ROOT/fox-ui/dist" "$UI_DIST_LIVE"
fi
