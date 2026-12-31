#!/usr/bin/env bash
# Pull the Ollama models Fox Studio pins (see /api/setup/status):
#   critic   llama3.2:1b      (AOS_CRITIC_MODEL)
#   seats    llama3.1:8b      (COUNCIL_SEAT_MODEL)
#   chair    qwen3.6:35b-mlx  (COUNCIL_CHAIR_MODEL, think:false)
# Env overrides win; missing models elsewhere degrade to fail-closed
# critic scores / WARNs in setup health rather than hard failures.
set -u

CRITIC="${AOS_CRITIC_MODEL:-llama3.2:1b}"
SEAT="${COUNCIL_SEAT_MODEL:-llama3.1:8b}"
CHAIR="${COUNCIL_CHAIR_MODEL:-qwen3.6:35b-mlx}"

command -v ollama >/dev/null || { echo "ollama not found on PATH — install from https://ollama.com then re-run"; exit 1; }

for m in "$CRITIC" "$SEAT" "$CHAIR"; do
  if ollama list 2>/dev/null | awk '{print $1}' | grep -qx "${m%%:*}:*" || ollama list 2>/dev/null | grep -q "^${m%%:*}"; then
    echo "present: $m"
  else
    echo "pulling: $m"
    ollama pull "$m" || echo "WARN: pull failed for $m (registry tag may have moved; check setup status hints)"
  fi
done
echo "done — verify in Fox Studio ▸ Den ▸ Setup & health (model router row)"
