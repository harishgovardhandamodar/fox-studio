#!/usr/bin/env bash
# Sign + notarize the macOS build (distribution).
#
# Without a Developer ID certificate this script is a no-op that explains
# what is needed — local ad-hoc signed builds (build-macos-arm64.sh) are
# unaffected. With one, it signs the .app, notarizes + staples the .dmg:
#
#   APPLE_SIGNING_IDENTITY="Developer ID Application: Your Name (TEAMID)" \
#   NOTARY_KEYCHAIN_PROFILE="AC_PASSWORD" \
#   ./scripts/sign-and-notarize.sh
#
# TEAM_ID / notarytool auth can also come from a keychain profile created
# once with: xcrun notarytool store-credentials "AC_PASSWORD"
#   --apple-id you@example.com --team-id TEAMID --password <app-specific-pw>
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
APP="$(find "$ROOT/target" -maxdepth 6 -path '*bundle/macos/*.app' -print -quit 2>/dev/null || true)"
DMG="$(find "$ROOT/target" -maxdepth 6 -path '*bundle/dmg/*.dmg' -print -quit 2>/dev/null || true)"

if [[ -z "${APPLE_SIGNING_IDENTITY:-}" ]]; then
  cat >&2 <<'EOF'
No APPLE_SIGNING_IDENTITY set — skipping signing/notarization.
Local builds stay ad-hoc signed (works on this Mac; other Macs need
right-click → Open, or: xattr -dr com.apple.quarantine fox-ui.app).

To distribute properly:
  1. Enroll in the Apple Developer Program and create a
     "Developer ID Application" certificate for your team.
  2. xcrun notarytool store-credentials "AC_PASSWORD" \
       --apple-id you@example.com --team-id TEAMID --password <app-specific-pw>
  3. APPLE_SIGNING_IDENTITY="Developer ID Application: Name (TEAMID)" \
     NOTARY_KEYCHAIN_PROFILE="AC_PASSWORD" ./scripts/sign-and-notarize.sh
CI does the same from repo secrets (see .github/workflows/ci.yml, release job).
EOF
  exit 0
fi

[[ -n "$APP" && -d "$APP" ]] || { echo "error: .app bundle not found under $ROOT/target — run the build first" >&2; exit 1; }
[[ -n "$DMG" && -f "$DMG" ]] || { echo "error: .dmg not found under $ROOT/target" >&2; exit 1; }

echo "Signing $APP with identity: $APPLE_SIGNING_IDENTITY"
codesign --force --deep --options runtime --timestamp \
  --sign "$APPLE_SIGNING_IDENTITY" "$APP"
codesign --verify --deep --strict "$APP"

if [[ -n "${NOTARY_KEYCHAIN_PROFILE:-}" ]]; then
  echo "Notarizing $DMG (profile: $NOTARY_KEYCHAIN_PROFILE)…"
  xcrun notarytool submit "$DMG" --keychain-profile "$NOTARY_KEYCHAIN_PROFILE" --wait
  xcrun stapler staple "$DMG"
  echo "Notarized + stapled: $DMG"
else
  echo "Signed, but NOTARY_KEYCHAIN_PROFILE unset — .dmg not notarized (Gatekeeper will warn on other Macs)."
fi
