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

# Egress-mediated nodes (FOX_SANDBOX_EGRESS_PROXY=1, set by agentd when a
# run holds an egress grant) may reach the loopback mediation proxy only;
# all other outbound stays denied. Verified SBPL: "localhost:*" works,
# "127.0.0.1:*" is rejected by sandbox-exec.
NETWORK_RULE="(deny network-outbound)"
if [[ "${FOX_SANDBOX_EGRESS_PROXY:-}" == "1" ]]; then
  NETWORK_RULE="(deny network-outbound)
(allow network-outbound (remote tcp \"localhost:*\"))"
fi

PROFILE="(version 1)
(allow default)
$NETWORK_RULE
(deny file-write*)
(allow file-write*$ALLOW (literal \"/dev/null\"))"

# Read confinement (only when the workflow declared ro mounts): deny
# reads under $HOME (a global deny aborts sandbox-exec itself), then
# re-allow the fox state dir, /tmp, /dev/null, and the workflow's ro
# paths (FOX_SANDBOX_RO, colon-separated). System paths stay readable
# via the default allow.
if [[ -n "${FOX_SANDBOX_RO:-}" ]]; then
  READ_ALLOW=" (literal \"/dev/null\") (subpath \"/tmp\") (subpath \"/private/tmp\") (subpath \"$HOME/.local/share/fox\")"
  IFS=':' read -ra RO_PATHS <<<"$FOX_SANDBOX_RO"
  for p in "${RO_PATHS[@]}"; do
    esc=${p//\\/\\\\}; esc=${esc//\"/\\\"}
    READ_ALLOW="$READ_ALLOW (subpath \"$esc\")"
  done
  PROFILE="$PROFILE
(deny file-read* (subpath \"$HOME\"))
(allow file-read*$READ_ALLOW)"
fi

exec sandbox-exec -p "$PROFILE" -- "$@"
