# Configuration

## Ports

| Port | Service |
|---|---|
| 5170 | Web UI (agentd serves `FOX_UI_DIST`) |
| 5171 | fox-agentd API + SSE |
| 5176 | agent-eval dashboard |
| 11434 | Model router (Ollama) |

## fox-agentd environment

| Variable | Default | Meaning |
|---|---|---|
| `FOX_AGENTD_HTTP` | `127.0.0.1:5171` | API bind |
| `FOX_UI_HTTP` | `127.0.0.1:5170` | Web UI bind |
| `FOX_UI_DIST` | — | Built frontend dir to serve |
| `FOX_LEDGER_MAX_ENTRIES` | `100000` | Ledger segment rotation cap (`0` = never rotate); archives are `<stem>-NNNNNN.jsonl` with hash-chain continuity, in-memory retention prunes to ~2 segments |
| `FOX_GITBOOK_DIR` | `<repo>/docs/gitbook` | GitBook directory served by the Help tab (`/api/docs/*`) |
| `FOX_ALLOW_WAN_INFERENCE` | unset | Set `1` to allow `wan_approved` inference routing in generated defaults (otherwise clamped to `lan_only`) |
| `FOX_BREAKER_*` / council models | see Safety chapter | Breaker thresholds/cooldown and council chair/seat models |
| `FOX_AGENTD_TOKEN` | *(unset = open loopback)* | Bearer token required for mutating + SSE endpoints |
| `FOX_OS_LIB` | sibling `../fox-os/daemons` auto-detected | fox-os Python package root (memory, Lab bridge) |
| `FOX_MEMORY_KEYCHAIN_SERVICE` | — | macOS Keychain service holding the memory master key |
| `FOX_MEMORY_MASTER_KEY_FILE` | — | Fallback key file (0600 hex) |
| `FOX_ARCHIVE_KEY_FILE` | — | HMAC key file for signed archive entries |
| `FOX_AGENT_EVAL_BIN` | auto-detected | Path to `agent-eval` |
| `FOX_EVAL_PACKS_DIR` | auto-detected | Vendored eval packs root |
| `FOX_EVAL_RUNS_DIR` | `~/.local/share/fox/eval-runs` | Gold/run outputs |
| `FOX_SANDBOX_BIN` | repo `scripts/fox-sandbox-exec.sh` on macOS | Sandbox wrapper for command nodes |
| `FOX_BREAKER_FAILURE_THRESHOLD` | `3` | Consecutive failures to open a breaker |
| `FOX_BREAKER_COOLDOWN_SECS` | `120` | Open → half-open cooldown |
| `FOX_BREAKER_HALF_OPEN_SUCCESSES` | `2` | Half-open successes to close |
| `COUNCIL_CHAIR_MODEL` / `COUNCIL_SEAT_MODEL` | `qwen3.6:35b-mlx` / `llama3.1:8b` | Council runner models |
| `AOS_CRITIC_MODEL` / `AOS_CRITIC_TIMEOUT_MS` | `llama3.2:1b` / `30000` | Semantic critic (one retry on cold-model timeouts; startup warm-up preloads the model) |
| `AOS_LIVE_ENFORCEMENT` | unset (dry-run) | Set `1` on Linux/Fox OS for live kill/snapshot drivers |

## Dashboard environment

| Variable | Meaning |
|---|---|
| `OPERATOR_TOKEN` | Bearer token for mutating dashboard endpoints (same-origin UI calls bypass via Sec-Fetch-Site) |
| `AGENT_EVAL_CATALOG_DIR` | Live catalog data dir (patterns/scenarios/cascades/traces JSON); default: sibling `AI-Agents-Patterns/data` |

## State directories

All under `~/.local/share/fox/` unless overridden: `runs/`, `state/`
(wallets/critic/snapshots/approvals/breakers), `ledger/`, `memory/`,
`eval-runs/`, `council-sessions/`, `checkpoints/`, `archive/`, `publish/`,
`gym/`, `logs.jsonl`.

## UI preferences (localStorage)

`fox.theme` (dark/light), `fox.view` (last view), `fox.appMode`
(studio/eval), `fox.workflow` (canvas state), `fox.token` (agentd bearer),
`fox.api` (remote API base), `fox.researcher` (Researcher Mode).
