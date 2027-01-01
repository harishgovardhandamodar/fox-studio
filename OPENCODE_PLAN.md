# OpenCode Plan — Zero-Trust Egress, `foxctl wrap`, Governance Receipts

Status: **implemented** on branch `feat/zero-trust-egress` (this file is the
original implementation brief, kept for provenance).

## Repository context

- `fox-core/`: shared Rust types (`fox.os/v1alpha1` schemas, formal validation).
- `fox-agentd/`: Axum control plane (`:5171`), SSE streams, AOS ledger,
  wallets, kill switch, airlock, critic, egress proxy (`src/proxy/`).
- `fox-ui/`: React + TypeScript + Vite + Tailwind frontend.
- `scripts/`, `tests/`, `policies/`: build/sandbox scripts, E2E suites,
  AgentWrapPolicy bundles.

## Coding & safety rules (as implemented)

1. Never store or log raw secret values; resolved secrets are `Zeroizing`
   and exist only for the upstream request.
2. Fail-closed: proxy down, airlock hit, unresolved secret, expired grant
   → deny.
3. macOS (`sandbox-exec`, Keychain) and Linux (`nftables`/`cgroups`, TPM)
   compatibility behind cfg gates; `tpm://` egress refs fail closed on macOS.
4. `cargo test` + `npm run build` after each milestone.

## Milestones (all delivered on the branch)

1. **Shared schemas** — `fox-core/src/egress.rs` (EgressRule/EgressPolicy/
   AgentWrapPolicy + validation), `fox-core/src/receipt.rs`
   (GovernanceReceipt canonical digest + HMAC sign/verify, RFC 4231-tested).
2. **Egress proxy** — `fox-agentd/src/proxy/mod.rs`: loopback
   HTTP + CONNECT MITM (rcgen per-boot CA, leaf cache), grant registry,
   airlock inspection, Keychain/env secret resolution, ledger + SSE audit.
3. **External runs + foxctl** — `/api/runs/external|telemetry|finish|approval`,
   `policies/*.foxpolicy.yaml`, `scripts/foxctl` (`wrap`/`policy export`/`status`).
4. **Receipts + UI** — `GET /api/runs/{id}/receipt`,
   `POST /api/aos/receipts/verify`, Theater egress/receipt panel, Circuits
   egress counters.
5. **Tests** — `tests/test_egress_and_receipt.py` (13 checks) + E2E P12 in
   `tests/e2e_spend_auditor.py`.
