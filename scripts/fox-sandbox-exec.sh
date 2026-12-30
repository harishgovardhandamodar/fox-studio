#!/usr/bin/env bash
# macOS sandbox fallback for fox-agentd command nodes (FOX_SANDBOX_BIN
# interface: `run --level <L> --criticality <c> -- <cmd...>`).
#
# On Fox OS the real sandbox agentd is bwrap + nftables fence. On macOS
# this wrapper confines commands with sandbox-exec (deprecated but still
# shipped): network egress denied entirely, writes confined to /tmp and
# the fox state dir. Reads are unrestricted (dev-runner parity with the
# ro/rw mount declarations is best-effort — the profile cannot see the
# workflow's paths because agentd passes only level/criticality).
#
# Set FOX_SANDBOX_BIN=<this script> explicitly, or rely on agentd's
# built-in macOS default (this repo's scripts dir, baked at build time).
set -euo pipefail

# Skip agentd's flags up to the `--` separator.
while [[ $# -gt 0 && "$1" != "--" ]]; do shift; done
[[ $# -gt 0 ]] && shift

PROFILE="(version 1)
(allow default)
(deny network-outbound)
(deny file-write*)
(allow file-write* (subpath \"/tmp\") (subpath \"/private/tmp\") (subpath \"$HOME/.local/share/fox\"))"

exec sandbox-exec -p "$PROFILE" -- "$@"
