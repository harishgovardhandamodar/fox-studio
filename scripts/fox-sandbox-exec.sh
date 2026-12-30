#!/usr/bin/env bash
# macOS sandbox fallback for fox-agentd command nodes (FOX_SANDBOX_BIN
# interface: `run --level <L> --criticality <c> -- <cmd...>`).
#
# On Fox OS the real sandbox agentd is bwrap + nftables fence. On macOS
# this wrapper confines commands with sandbox-exec (deprecated but still
# shipped): network egress denied entirely, writes confined to /tmp,
# the fox state dir, and any FOX_SANDBOX_RW paths (colon-separated,
# set by agentd from the node's isolation filesystem.rw list).
# Reads are unrestricted (dev-runner parity).
#
# Set FOX_SANDBOX_BIN=<this script> explicitly, or rely on agentd's
# built-in macOS default (this repo's scripts dir, baked at build time).
set -euo pipefail

# Skip agentd's flags up to the `--` separator.
while [[ $# -gt 0 && "$1" != "--" ]]; do shift; done
[[ $# -gt 0 ]] && shift

RW_PATHS=("/tmp" "/private/tmp" "$HOME/.local/share/fox")
if [[ -n "${FOX_SANDBOX_RW:-}" ]]; then
  IFS=':' read -ra EXTRA <<<"$FOX_SANDBOX_RW"
  RW_PATHS+=("${EXTRA[@]}")
fi
ALLOW=""
for p in "${RW_PATHS[@]}"; do
  # SBPL string literal: escape backslashes and quotes defensively.
  esc=${p//\\/\\\\}; esc=${esc//\"/\\\"}
  ALLOW="$ALLOW (subpath \"$esc\")"
done

PROFILE="(version 1)
(allow default)
(deny network-outbound)
(deny file-write*)
(allow file-write*$ALLOW)"

exec sandbox-exec -p "$PROFILE" -- "$@"
