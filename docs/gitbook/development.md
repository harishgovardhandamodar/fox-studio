# Development & Releases

## Repository layout

| Path | What |
|---|---|
| `fox-ui/` | React + TypeScript frontend (`src/views/`, `src/components/`); `src-tauri/` is the native shell |
| `fox-agentd/` | Rust control plane (axum): workflows, runs+SSE, approvals, eval, AOS, Lab bridge, council runner, setup status |
| `fox-core/` | Shared schema (`fox.os/v1alpha1`), validation, ledger, wallets, critic, kill-switch, airlock, circuit breakers |
| `tests/` | Live E2E suite (65 checks: spend auditor, thinking plane, Fox Lab) |
| `scripts/` | macOS build (universal), signing/notarization, Keychain helper, sandbox wrapper, council runners |
| `docs/gitbook/` | This book |

State lives outside the repo under `~/.local/share/fox/` (see
[Configuration](configuration.md)).

## Build & test

```sh
# Rust unit tests (fox-core 32 incl. circuit breakers; agentd runner engine)
RUSTFLAGS="-C link-arg=-ld_classic" cargo test -p fox-core -p fox-agentd   # flag only needed on macOS 26+

# Frontend typecheck + build
cd fox-ui && npm ci && npm run build

# Native macOS app (universal)
UNIVERSAL=1 ./scripts/build-macos-arm64.sh

# Live E2E suite (needs the local stack; see Getting Started)
FOX_AGENTD_TOKEN=… FOX_OPERATOR_TOKEN=… python3 tests/e2e_spend_auditor.py
```

> macOS 26+ only: the default ld64 produces dylibs dyld rejects
> (“mis-aligned LINKEDIT string pool”). The build script injects the
> classic linker via `RUSTC_WRAPPER` and self-heals stale artifacts —
> don't compile proc-macro consumers without it on macOS 26+.

## CI

`.github/workflows/ci.yml`:

- **linux** — `cargo test` (fox-core + fox-agentd), frontend build.
- **macos** — fox-core tests + native arm64 Tauri build, artifacts uploaded.
- **e2e** (manual `workflow_dispatch`) — builds agentd and runs the full
  suite; results uploaded as an artifact.
- **release** (on `v*` tags) — universal build, optional Developer ID
  signing/notarization from secrets, updater `latest.json` generation,
  draft GitHub release with `.app`/`.dmg`/updater artifacts.

## Cutting a release

1. Bump `version` in `fox-ui/src-tauri/tauri.conf.json`,
   `fox-ui/package.json`, and workspace `Cargo.toml`.
2. `git tag v1.2.3 && git push origin v1.2.3`
3. Publish the draft release in the GitHub web UI (the updater endpoint
   `releases/latest/download/latest.json` resolves only once published).

Signing secrets (repo *Settings → Secrets and variables → Actions*):
`TAURI_SIGNING_PRIVATE_KEY` (contents of your local updater key),
`APPLE_CERTIFICATE_P12` (base64), `APPLE_CERTIFICATE_PASSWORD`,
`APPLE_SIGNING_IDENTITY`, `NOTARY_KEYCHAIN_PROFILE`. Without them the
release ships ad-hoc signed — functional, with Gatekeeper friction.

## GitBook

The manual in this folder is plain Markdown + `SUMMARY.md` (GitBook/HonKit
format). Preview locally with `npx honkit serve docs/gitbook`
(`http://localhost:4000`), or sync `docs/gitbook/` as the root of a
GitBook.com space. Diagram sources live in `diagrams/*.mmd`; the pages
embed pre-rendered SVGs (`images/diagram-*.svg`, produced with
`npx @mermaid-js/mermaid-cli -i diagrams/<page>-1.mmd -o images/diagram-<page>-1.svg`)
so they render identically everywhere — regenerate after editing a source.

## Conventions

- **Fail closed everywhere:** ledger startup, critic, constitution,
  breakers, airlock reject-mode. New failure paths should deny-by-default
  and emit a typed event.
- **Hash-only audit:** never store raw prompts/secrets in the ledger,
  logs, or telemetry — hashes and counts only.
- **Sibling layout:** `fox-studio`, `fox-os`, and
  `AI-Agents-security-privacy-evaluation` are sibling checkouts; path
  resolution (`fox_os_lib()`, agent-eval discovery, catalog sibling)
  assumes it, with env overrides (`FOX_OS_LIB`, `FOX_AGENT_EVAL_BIN`,
  `AGENT_EVAL_CATALOG_DIR`) for other layouts.
