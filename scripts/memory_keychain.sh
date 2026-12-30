#!/usr/bin/env bash
# Store the Hippocampus memory master key in the macOS login Keychain
# instead of (or in addition to) a plaintext key file.
#
#   ./scripts/memory_keychain.sh store --from-file ~/.local/share/fox/memory-master.key
#   ./scripts/memory_keychain.sh store            # generate a fresh key
#   ./scripts/memory_keychain.sh check            # verify retrievable (never prints it)
#   ./scripts/memory_keychain.sh delete
#
# Then point agentd at it (either plist env or export before manual runs):
#   FOX_MEMORY_KEYCHAIN_SERVICE=fox-studio-memory
# agentd fetches the key via `security find-generic-password` and injects
# FOX_MEMORY_MASTER_KEY into the fox.memoryd child. If the item is missing
# or the keychain is locked, agentd falls back to FOX_MEMORY_MASTER_KEY_FILE.
set -euo pipefail

SERVICE="${FOX_MEMORY_KEYCHAIN_SERVICE:-fox-studio-memory}"
ACCOUNT="${FOX_MEMORY_KEYCHAIN_ACCOUNT:-fox-studio-memory}"

case "${1:-check}" in
  store)
    if [[ "${2:-}" == "--from-file" && -n "${3:-}" ]]; then
      KEY="$(tr -d '[:space:]' < "$3")"
    else
      KEY="$(openssl rand -hex 32)"
      echo "Generated a new master key (existing encrypted fragments under the old key will NOT decrypt)."
    fi
    [[ -n "$KEY" ]] || { echo "error: empty key" >&2; exit 1; }
    security add-generic-password -U -a "$ACCOUNT" -s "$SERVICE" -w "$KEY" >/dev/null
    echo "Stored master key in login Keychain (service=$SERVICE account=$ACCOUNT, ${#KEY} chars)."
    ;;
  check)
    if security find-generic-password -a "$ACCOUNT" -s "$SERVICE" -w >/dev/null 2>&1; then
      echo "Keychain item present (service=$SERVICE account=$ACCOUNT)."
    else
      echo "No Keychain item (service=$SERVICE account=$ACCOUNT) — run: $0 store --from-file <keyfile>" >&2
      exit 1
    fi
    ;;
  delete)
    security delete-generic-password -a "$ACCOUNT" -s "$SERVICE" >/dev/null 2>&1 || true
    echo "Deleted Keychain item (service=$SERVICE account=$ACCOUNT)."
    ;;
  *)
    echo "usage: $0 store [--from-file <keyfile>] | check | delete" >&2
    exit 2
    ;;
esac
