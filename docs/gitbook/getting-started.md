# Getting Started

Fox Studio is a small constellation of **local, loopback-only** processes.
The app window is only one of them — this page gets all five running.

```mermaid
flowchart TD
    APP["fox-ui.app<br/>(Tauri shell)"] --> AD["fox-agentd :5171"]
    APP -. toggle .-> DB["agent-eval-dashboard :5176"]
    AD --> RT["model router :11434 (Ollama)"]
    AD --> MEM["fox.memoryd (python, on demand)"]
    AD --> EV["agent-eval CLI (gold runs)"]
    DB --> RT
```

## Prerequisites

| Need | macOS | Linux |
|---|---|---|
| Rust + rustup (aarch64/x86_64 apple-darwin targets for macOS) | ✔ | ✔ |
| Node.js 22 LTS + npm | ✔ | ✔ |
| Xcode Command Line Tools (`xcode-select --install`) | ✔ | — |
| Ollama model router | `ollama serve` | `ollama serve` |
| Sibling checkouts (for memory + eval packs) | `../fox-os` next to `../fox-studio` | same |

## 1 · Build the app (macOS)

```sh
./scripts/build-macos-arm64.sh           # arm64 .app + .dmg
UNIVERSAL=1 ./scripts/build-macos-arm64.sh   # universal arm64+x86_64
cp -R target/release/bundle/macos/fox-ui.app /Applications/   # or the universal/ dir with UNIVERSAL=1
```

On macOS 26+ the script automatically uses a classic-linker rustc wrapper
(the default ld64 emits dylibs dyld rejects) and self-heals stale
proc-macro artifacts. Linux: `cd fox-ui && cargo tauri dev` (needs
webkit2gtk-4.1).

## 2 · Run the control plane (launchd on macOS)

`fox-agentd` serves the API on **:5171** and this same UI on **:5170**:

```sh
cargo build --release -p fox-agentd
mkdir -p ~/.local/bin ~/.local/share/fox-studio
cp target/release/fox-agentd ~/.local/bin/fox-agentd
cp -R fox-ui/dist ~/.local/share/fox-studio/ui-dist
# write ~/Library/LaunchAgents/os.fox.agentd.plist (see docs/MACOS.md for the full plist),
# then:
launchctl bootstrap gui/$(id -u) ~/Library/LaunchAgents/os.fox.agentd.plist
curl -fsS http://127.0.0.1:5171/api/health
```

## 3 · Optional but recommended sidecars

- **agent-eval dashboard (:5176)** — clone `AI-Agents-security-privacy-evaluation`
  into `fox-os/external/`, build `agent-eval-cli` + `agent-eval-dashboard`,
  install to `~/.local/bin`, run under its own launchd agent (`os.fox.evaldash`).
  Also clone `AI-Agents-Patterns` next to it for the live 107-pattern catalog.
- **Encrypted memory** — needs the sibling `fox-os` checkout (`fox.memoryd`),
  the Python `cryptography` package for the *system* python launchd uses
  (`/usr/bin/python3 -m pip install --user cryptography`), and a master key:
  `scripts/memory_keychain.sh store --from-file <keyfile>` puts it in the
  macOS login Keychain (agentd injects it per memory call).

Full plist examples and env vars: [Configuration](configuration.md) and
`docs/MACOS.md` in the repository.

## 4 · First launch

1. Open **Fox Studio** — the Den's **Setup & health** card diagnoses every
   dependency above and tells you exactly what is missing.
2. If you set `FOX_AGENTD_TOKEN`, paste the token into the sidebar footer
   field (reads work without it; Run/Approve need it).
3. Deploy the **Corporate Spend Auditor** starter (Den card) — a read-only
   receipt auditor with airlock PII redaction and HITL flagging over $500.

## Web mode (no Tauri build)

```sh
cargo run -p fox-agentd                                   # :5171 API + :5170 UI
cd fox-ui && npm ci && npm run dev                        # dev UI on :5173
```
