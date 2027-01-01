# Zero-Trust Egress, `foxctl wrap` & Governance Receipts

Fox Studio's guardian stack extended out-of-process: **no agent ever holds a
raw API key**. Outbound traffic from command-node subprocesses and wrapped
CLIs is mediated by a loopback proxy in fox-agentd that swaps ephemeral
dummy tokens for real secrets in flight — and proves it afterwards with
signed receipts.

![Egress and receipt panel in the Theater](images/theater-egress-receipt.png)

## How mediation works

1. A workflow with `policy.egress` rules (or a `foxctl wrap` session) gets a
   **run grant**: dummy token `fox-eph-…` mapped to its rules (revoked at
   terminal run status, 6h TTL backstop).
2. Command nodes receive `HTTPS_PROXY`, `SSL_CERT_FILE` (the proxy's local
   CA), and dummy tokens in declared env vars — never real secrets.
3. Each outbound request is checked: grant → (method, host, path-prefix)
   rule → Prompt Airlock scan of the body (when the rule asks) → secret
   resolved just-in-time (`keychain://` via macOS Keychain, `env://`,
   `tpm://` fail-closed on macOS) → header injected → forwarded upstream.
4. Every decision appends a hash-only `EgressMediated` ledger entry and
   streams to the Theater/Circuits view as `egress_mediation` events.

```mermaid
flowchart LR
    subgraph Agent["Wrapped agent process"]
        E["env: ANTHROPIC_API_KEY=fox-eph-…<br/>HTTPS_PROXY=127.0.0.1:&lt;port&gt;"]
    end
    subgraph Proxy["fox-agentd egress proxy (loopback)"]
        G{"grant valid?"}
        P{"rule match<br/>method+host+path"}
        A{"airlock clean?"}
        S["resolve secret<br/>keychain/env (zeroized)"]
        F["forward upstream<br/>with real secret"]
    end
    U["api.anthropic.com"]
    L[("SHA-256 ledger<br/>+ SSE to Theater")]
    E --> G
    G -- no --> D1["403 DENIED_AUTH"]
    G -- yes --> P
    P -- no --> D2["403 DENIED_POLICY"]
    P -- yes --> A
    A -- injection --> D3["403 DENIED_AIRLOCK"]
    A -- clean --> S --> F --> U
    D1 & D2 & D3 & F -.-> L
```

On macOS the sandbox wrapper denies network egress *except* loopback to the
proxy (`FOX_SANDBOX_EGRESS_PROXY=1` adds a `localhost:*` outbound exception);
direct egress from sandboxed nodes stays denied. HTTPS is mediated via
CONNECT with per-host leaf certificates from a per-boot ephemeral CA.

## `foxctl wrap` — third-party CLI agents

```sh
scripts/foxctl wrap opencode --workspace . -- opencode run "refactor auth module"
scripts/foxctl wrap custom --policy ./my.foxpolicy.yaml -- python3 my_agent.py
scripts/foxctl policy export --profile claude > claude.foxpolicy.yaml
```

Built-in bundles live in `policies/*.foxpolicy.yaml` (`AgentWrapPolicy`:
egress rules, wallet budget, critic thresholds, regex tripwires). Wrap
registers an external run, binds wallet + egress grant, snapshots the
workspace when configured, streams stdout/stderr into the Theater, and
honors Den-side deny/kill (child terminated, workspace rolled back).
External runs are first-class: HITL approvals, kill switch, receipts.

## Signed Proof-of-Governance receipts

`GET /api/runs/{id}/receipt` seals a run into a tamper-evident bundle:
hardware posture (platform, sandbox mode, Keychain attestation), policy
digest, disk-verified ledger slice proof for the run, and cognitive
metrics (critic evaluations/max score, airlock redactions, egress
allowed/denied, constitution violations, eval-gate pass rate) —
HMAC-SHA256-signed with `FOX_RECEIPT_KEY_FILE` (fallback:
`FOX_ARCHIVE_KEY_FILE`). `POST /api/aos/receipts/verify` re-checks digest
+ signature; the Theater panel shows the verified badge and offers JSON
download for offline audit.

## Honest residuals

- `tpm://` secret refs fail closed on macOS (Linux TPM sealing is future work).
- The mediation CA is per-boot ephemeral: restarting agentd invalidates
  in-flight wrapped sessions (their runs are interrupted anyway).
- Client side speaks HTTP/1.1 (CONNECT + absolute-form); HTTP/2 upstream is
  handled by the forwarding client, not mediated h2 frames.
- Payloads over 4 MiB are denied at the proxy.
