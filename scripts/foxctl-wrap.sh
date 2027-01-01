#!/usr/bin/env bash
# foxctl-wrap.sh — thin shim over scripts/foxctl (Python implementation).
# Usage: scripts/foxctl-wrap.sh wrap <profile> [--workspace DIR] [--policy FILE] -- <cmd...>
exec python3 "$(dirname "$0")/foxctl" "$@"
