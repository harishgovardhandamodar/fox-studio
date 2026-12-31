# Troubleshooting

The Den's **Setup & health** card (`GET /api/setup/status`) diagnoses every
local dependency with a remediation hint. This page is the manual version.

## “Den offline — fox-agentd (:5171) unreachable”

agentd isn't running. On macOS:

```sh
launchctl bootstrap gui/$(id -u) ~/Library/LaunchAgents/os.fox.agentd.plist
curl -fsS http://127.0.0.1:5171/api/health
```

Editing the plist env requires **bootout + bootstrap** — plain `kickstart`
reuses the old environment.

## 401s on Run / Approve (reads still work)

`FOX_AGENTD_TOKEN` is set on the server. Paste the same token into the
sidebar footer field (sent as Bearer; SSE uses `?token=`). Plain GETs stay
open by design; the UI toast will say “401 — paste the agentd token…”.

## agent-eval dashboard panel blank

Nothing is listening on :5176, or the served web UI is stale. Check
`curl -s -o /dev/null -w '%{http_code}' http://127.0.0.1:5176/` (expect 200)
and the evaldash launchd service. The embedded toggle needs the dashboard
running; the Swarm Lab preview iframe needs it too.

## Web UI (:5170) shows an old version after rebuilding

agentd serves the copied `FOX_UI_DIST`, which goes stale:

```sh
rm -rf ~/.local/share/fox-studio/ui-dist
cp -R fox-ui/dist ~/.local/share/fox-studio/ui-dist
```

(The Tauri app embeds fresh assets regardless.)

## Memory 503 / 502

- **503 “fox-os python package not found”** — clone `fox-os` as a sibling
  of `fox-studio` (auto-discovered) or set `FOX_OS_LIB=<fox-os>/daemons`.
- **502 “cryptography package required”** — install it for the system
  python launchd uses: `/usr/bin/python3 -m pip install --user cryptography`.
- **502 “master key required”** — set `FOX_MEMORY_KEYCHAIN_SERVICE`
  (recommended, `scripts/memory_keychain.sh store`) or
  `FOX_MEMORY_MASTER_KEY_FILE` in the agentd plist, then bootout+bootstrap.
  TPM sealing is Linux-only.

## Agent nodes return empty output; critic always soft-kills

Pinned models aren't installed. The Setup card lists exactly which:
`ollama pull llama3.2:1b llama3.1:8b qwen3.6:35b-mlx`. Until then the
critic fail-closes (by design) and agent nodes get empty router replies.

## Eval preflight “skipped”, gold run 503

`agent-eval` binary not found: build it in
`fox-os/external/AI-Agents-security-privacy-evaluation`
(`cargo build --release -p agent-eval-cli -p agent-eval-dashboard`) and
set `FOX_AGENT_EVAL_BIN`, or put it on PATH.

## Patterns list is empty (counts only)

The dashboard serves pinned fallback counts until it finds live catalog
data (`patterns.json` etc.). Clone `AI-Agents-Patterns` into
`fox-os/external/` (sibling of the eval repo — auto-discovered) or set
`AGENT_EVAL_CATALOG_DIR` on the dashboard service.

## Build fails with “mis-aligned LINKEDIT string pool” / E0463

The macOS 26+ ld64 bug. Use `./scripts/build-macos-arm64.sh` — it injects
the classic linker via `RUSTC_WRAPPER` and deletes unloadable proc-macro
dylibs before compiling (Cargo otherwise treats corrupt artifacts as fresh).

## First launch blocked by Gatekeeper

Local builds are ad-hoc signed: `xattr -dr com.apple.quarantine /Applications/fox-ui.app`,
or right-click → Open. Distribution builds need a Developer ID identity —
see [Development & Releases](development.md).

## Circuit breaker open (503 on run start)

Three failures tripped it. Wait out the cooldown (default 120s) for a
half-open trial, let successes close it, or reset it deliberately from
AOS → Circuit Breakers. The breaker state (including last trip reason)
is listed there and in the Canvas ⚡ Circuits view.
