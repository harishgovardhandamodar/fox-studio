# Fox Studio

Fox Studio is the Fox OS agentic shell: a **native Linux desktop app**
(Tauri v2: Rust shell + TypeScript/React web UI) that also runs
**web-based** (the same UI served by the Rust control plane). This is a
separate, local-first **private** repo (no remotes); Fox OS builds its
image from this sibling checkout at `../fox-studio`.

## Layout

| Path | What |
|---|---|
| `fox-ui/` | TypeScript + React + Vite + Tailwind frontend (`src/`), `@xyflow/react` canvas; `src-tauri/` is the native Tauri shell (Rust) |
| `fox-agentd/` | Rust control-plane API (axum): workflows/eval/pentest/cluster APIs + SSE, serves the web UI on `:5170`, API on `:5171` |
| `fox-core/` | Shared Rust types (serde) used by fox-agentd and by Fox OS's `foxctl` (via sibling path dep) |

## Run (web mode)

```sh
# terminal 1: control plane (API :5171, web dist :5170 when built)
cargo run -p fox-agentd            # env: FOX_AGENTD_HTTP=127.0.0.1:5171 FOX_UI_HTTP=127.0.0.1:5170
# terminal 2: frontend dev server (proxies to agentd)
cd fox-ui && npm ci && npm run dev # http://localhost:5173
```

Production web build: `cd fox-ui && npm run build` → `dist/` (served by
fox-agentd at `:5170` in Fox OS via `FOX_UI_DIST`).

## Run (native Linux app)

```sh
cd fox-ui && npm ci
cargo tauri dev                    # desktop window (needs webkit2gtk-4.1 etc.)
cargo tauri build                  # release binary/bundles
```

In Fox OS the desktop entry launches the Tauri binary (`fox-ui`); the
image's primary path is web mode through fox-agentd.

## Build (macOS / Apple Silicon)

Native arm64 `.app` + `.dmg` (WKWebView/Metal on macOS 13+):
`./scripts/build-macos-arm64.sh` on a Mac. See [docs/MACOS.md](docs/MACOS.md)
for Xcode/rustup prerequisites, launchd setup for `fox-agentd`, and signing.
macOS builds cannot be cross-compiled from Linux.

## AOS System Requirements (branch `aos-srs-foundation`)

- [AOS SRS v1.0](docs/srs/AOS-SRS-v1.md) — full requirements specification.
- [Machine-readable registry](docs/srs/requirements.yaml) — `REQ-*` IDs, priorities, status.
- [Traceability matrix](docs/srs/TRACEABILITY.md) — mapping to Fox Studio code and follow-up work.
- [AOS control plane](docs/AOS.md) — ledger, kill switch, env vars, API usage.

## Relation to Fox OS

Fox OS (`../fox-os`) treats this repo like its other sibling checkouts:
image build (builder, studio mounted at `/fox-studio`) runs
`npm run build` here and `cargo build --release -p fox-agentd`, then
installs `fox-ui/dist` → `/usr/share/fox-os/ui-dist` and the agentd
binary → `/usr/local/bin/fox-agentd-rust`. Runtime state/env contracts
live in Fox OS `configs/systemd/fox-agentd-http.service`.
