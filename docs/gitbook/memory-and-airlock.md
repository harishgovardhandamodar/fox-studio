# Memory & Airlock

## Hippocampus — encrypted per-agent memory

Each agent (SPIFFE ID) gets an append-only encrypted store. The per-agent
Fernet key is derived (HMAC-SHA-256) from a host master key bound to the
SPIFFE ID, so one agent's key cannot decrypt another's store. Revocation
is cryptographic: the namespace file is shredded and the ID enters a
revocation list checked on every operation — permanently inaccessible.

- **Master key source (macOS):** the login Keychain
  (`FOX_MEMORY_KEYCHAIN_SERVICE`, via `scripts/memory_keychain.sh`),
  injected by agentd per call. A 0600 key file
  (`FOX_MEMORY_MASTER_KEY_FILE`) remains as fallback; TPM unsealing is
  Linux-only. The key never appears in logs, ledgers, or API responses.
- **Inspector:** Memory view queries by SPIFFE ID (substring search over
  key/value), revoke requires explicit confirmation (`confirm=true`).
- **At rest:** `~/.local/share/fox/memory/*.json.enc`, mode 0600, one
  Fernet token per line. Council syntheses and spend-auditor fragments
  live here too — try querying `spiffe://fox-os.local/spend-auditor`.

## Prompt airlock

External data (receipts, web pages, tool output) is sanitized **before**
it enters an agent context (`POST /api/aos/airlock/sanitize`, and as the
`fox-airlockd` node in workflows):

| Layer | What happens | Mode behavior |
|---|---|---|
| Hidden Unicode / ANSI / control chars | stripped | always |
| Injection patterns (ChatML, system tags, role override, jailbreak personas, instruction override) | redacted with `[REDACTED BY FOX AIRLOCK]` | `reject` mode fails closed on critical patterns |
| **PII** (email, SSN, payment card, phone) | always redacted | both modes; never rejects on PII alone |
| Length | truncated at `max_length` with marker | always |

Every result carries SHA-256 hashes of both sides so callers can ledger
the event without storing the raw payload. The Rust (`fox-core`) and
Python (`fox.airlockd`) implementations are pattern-identical and
unit-tested on both sides.

## Sandbox confinement (macOS)

Command nodes run behind `scripts/fox-sandbox-exec.sh` by default on
macOS: network egress denied entirely, writes confined to `/tmp`, the fox
state dir, and the node's declared `rw` paths; when the workflow declares
`ro` mounts, reads under `$HOME` are denied except those paths. On Fox OS
the real sandbox is bwrap + nftables fence (`FOX_SANDBOX_BIN`).
