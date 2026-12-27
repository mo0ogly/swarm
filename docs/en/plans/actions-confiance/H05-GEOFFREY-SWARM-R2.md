# APEX — H05-Geoffrey-Swarm-R2 (Post-TCP Gap 2, Post-Unlock Revocation, and Read-Only Recovery)

[Français](../../../plans/actions-confiance/H05-GEOFFREY-SWARM-R2.md) ·
[Parent lot H05-R1](H05-GEOFFREY-SWARM-R1.md) ·
[Authority diagram](../../../diagrams/identity-authority-en.mmd)

Strictly separate from the experimental Swarm-Lite track (`H05-Geoffrey-Lite-R1`,
tracked independently). Initial Git base: `origin/main`
(`f42986e4554a45404787ebc7ed75cd6a7c4dce56`), unified onto `origin/main`
(`cbabace1`, including PR #314 persisted `http_egress` policy), isolated branch
`apex/h05-geoffrey-swarm-r2`.

## Residual Problem (Gap 2) and Reproduced Defect

[H05-Geoffrey-Swarm-R1](H05-GEOFFREY-SWARM-R1.md) (PR #310, `126d0a9a`) closed
the TOCTOU window between contract read and TCP write by holding
`reserve_trust(false)` across full last-use admission and `POST /effects`. It
retained an explicit residual window (**Gap 2**) between releasing
`reserve_trust(false)` and acquiring exclusive `reserve_trust(true)` in
`POST ?action=commit`, plus two evidence and recovery gaps:

1. No end-to-end test exercised a **strict post-unlock revocation race**
   (`mandate-revoke` queued on `LOCK_EX` during `POST /effects`, winning Gap 2
   and producing `trust-bridge-trust-denied`).
2. After `BridgeError::TrustSyncFailedAfterRemote` (whether caused by a
   transient local Trust outage or a post-unlock revocation), the Trust action
   remained `approved` with no local `connector_receipt`: `reconcile_unknown`
   refused (`ActionStateInvalid { expected: "unknown" }`), while retrying
   `commit_approved` risked a second `POST /effects` (or hid remote execution
   behind `MandateUnavailable` once revoked).
3. `TrustEffectAdmissionError<T>` did not implement `std::error::Error`, and
   `.code()` collapsed `Refused(RootStoreError::Cleanup { .. })` to
   `"root-cleanup"`.

Deterministic before-fix reproducer (`repro-before-r2.log`, exit `101`, SHA-256
`09c7fa3b7e892284515cd8f833646d3c78545fce4b639ace26ba701fb64f5c5e`): concurrent
`mandate-revoke` wins Gap 2 (`TrustSyncFailedAfterRemote { remote_outcome:
Committed { receipt_id: "rcpt-post-unlock" }, trust_code:
"trust-bridge-trust-denied" }`), and `reconcile_unknown` then fails with
`ActionStateInvalid { expected: "unknown" }`.

## Architecture Comparison and Decision

- **Route A (rejected)**: call `POST ?action=commit (lose_response: true)`
  *before* `POST /effects`. That mutates `st.ledger` and `connector_receipts`
  before touching the socket, breaks PR #303's `RemoteRefused { trust_mutated:
  false }` invariant on `422`/`400`, and transitions the action to `unknown`
  before remote dispatch.
- **Route B (selected)**: keep the held shared `reserve_trust(false)` barrier
  across `POST /effects` (`with_trust_effect_bridge_commit`) and add a dedicated
  **read-only post-sync recovery path** (`recover_approved_after_sync_failure`)
  backed by an atomic read-only engine preflight (`preflight_post_remote_recovery`):
  - Zero second `POST /effects`: only `GET /receipts/{idempotency_key}` is
    issued after native session verification and `effect` Biba `I2` preflight.
  - When the mandate is **still active** and the peer proves `Committed`
    (matching key + digest), the bridge finalizes `approved -> committed` via
    `POST ?action=commit (lose_response: false)` (`replayed: true`).
  - When the mandate is **still active** and the peer returns `404`
    (`remote-receipt-absent`), `409`, or `5xx`/drop, Trust stays untouched
    (`StillUnknown { trust_mutated: false }`, never inferring non-execution or
    fabricating `committed`).
  - When the mandate became **unavailable (revoked/expired)** in Gap 2, the
    bridge **never** calls `POST ?action=commit` (zero bypass, zero Trust
    mutation) and returns `BridgeError::PostRemoteMandateRevoked {
    remote_outcome, reason }`, surfacing the independently observed remote state
    (`Committed`, `InFlightConcurrent`, or `OutcomeUnknown`).

```mermaid
sequenceDiagram
    participant B as TrustLoopbackEffectBridge
    participant E as swarm-engine (reserve_trust(false))
    participant R as Loopback HTTP/1 peer
    participant T as Trust exclusive (reserve_trust(true))
    B->>E: with_trust_effect_bridge_commit (shared lock held)
    E->>R: POST /effects (Idempotency-Key + action_digest)
    R-->>E: 201 Created (rcpt-post-unlock)
    E-->>B: Releases reserve_trust(false)
    Note over E,T: Gap 2 window: queued mandate-revoke (LOCK_EX) runs here
    T->>T: mandate-revoke persisted (revoked=true)
    B->>T: POST ?action=commit
    T-->>B: 200 denied (mandate revoked, audit event recorded)
    B-->>B: Err(TrustSyncFailedAfterRemote { Committed, "trust-bridge-trust-denied" })
    Note over B,R: Later recovery via recover_approved_after_sync_failure (0 POST /effects)
    B->>E: preflight_trust_post_remote_recovery (session + effect I2 + approved)
    E-->>B: TrustPostRemoteRecoveryPreflight { action, mandate_unavailable_reason }
    B->>R: GET /receipts/{idempotency_key} (read-only)
    alt Mandate revoked/expired (Some(reason))
        B-->>B: Err(PostRemoteMandateRevoked { remote_outcome, reason }) — 0 Trust mutation
    else Mandate active and matching Committed receipt
        B->>T: POST ?action=commit (lose_response=false) -> Committed(replayed=true)
    else Mandate active and 404/409/5xx
        B-->>B: Ok(StillUnknown { trust_mutated: false })
    end
```

## Modified Contracts

- `rust/crates/swarm-engine/src/trust/operations.rs` (+ `trust/mod.rs` and
  `lib.rs` re-exports): `TrustPostRemoteRecoveryPreflight` and
  `preflight_post_remote_recovery`.
- `rust/crates/swarm-engine/src/root_store/trust_store.rs`:
  `RootStore::trust_preflight_post_remote_recovery`, `std::error::Error` for
  `TrustEffectAdmissionError<T>`, non-collapsing `.code()` on
  `Refused(RootStoreError::Cleanup { .. })`
  (`"trust-effect-refused-with-cleanup"`), and `Error::source()` unit tests.
- `rust/crates/swarm-web/src/service/trust.rs`:
  `NativeHttpService::preflight_trust_post_remote_recovery` (Root binding and
  leaf refusal/cleanup preservation via `RefusedWithCleanup`).
- `rust/crates/swarm-web/src/trust_http_connector.rs`:
  `BridgeError::PostRemoteMandateRevoked`
  (`"trust-bridge-post-remote-mandate-revoked"`) and
  `TrustLoopbackEffectBridge::recover_approved_after_sync_failure`.

## Requirement Matrix

| ID | Observable requirement | Check / test | Scope |
| --- | --- | --- | --- |
| H05-R2-01 | Concurrent strict post-unlock revocation winning Gap 2 -> `trust-bridge-trust-denied`, intact `denied` audit chain, read-only `PostRemoteMandateRevoked` recovery (0 second `POST`, 0 Trust mutation) | `h05_r2_01_post_unlock_revocation_race_surfaces_trust_denied_and_recovers_read_only` | Isolated loopback simulation |
| H05-R2-02 | Transient Gap 2 failure (`.initializing`) recovers across reopen via `GET /receipts/{key}` + `commit`, 0 second `POST`, single ledger entry, second call refused pre-socket | `h05_r2_02_transient_gap2_sync_failure_recovers_without_duplicate_post` | Isolated loopback simulation |
| H05-R2-03 | Zero `committed` fabrication or Trust mutation on `404`/`409`/`503`; preserves `OutcomeUnknown("remote-receipt-absent")` under revoked mandate | `h05_r2_03_recovery_never_fabricates_commit_on_absent_or_uncertain_peer` | Isolated loopback simulation |
| H05-R2-04 | Pre-socket guards (`session`, `effect` Biba `I2`, unused `event_id`, `approved`, `grant-access`, `role_separation`, `trust-proof-integrity`, persisted `http_egress` policy) with `0` TCP requests; `std::error::Error` and `.code()` on `TrustEffectAdmissionError<T>` | `h05_r2_04_recovery_enforces_session_auth_event_id_role_separation_integrity_and_connector` + `root_store::trust_store::tests` | Engine + web bridge |
| H05-R2-05 | Portable recipe `h05-geoffrey-swarm-r2.json`, H05-R1 / BIBA regressions, FR/EN docs, `version_history.json`, local Cyber Show private-site packet (no external publishing), and Obsidian fiches | `recipe.py check-portability` / `run` / `verify` + static checks | Repository + Obsidian |

## Explicit Limits

- Post-TCP Gap 2 remains structurally present by Route B design (no exclusive
  lock held across network IO, preserving concurrent task C and IO-free
  `trust/operations.rs`); this lot makes it **reproducibly tested under real
  revocation concurrency** and **recoverable/auditable read-only without
  duplicate writes or mandate bypass**.
- No remote internet egress enabled: loopback HTTP/1 only (same UID, no OS
  confinement).
- `I_COMMIT` (line 32 of `docs/diagrams/identity-authority-en.mmd`) on other
  connectors remains out of scope for this lot.
- The local Cyber Show packet (kept outside Git per `.gitignore`)
  is a **strictly local** deliverable (`published: false`); no external site
  deployment or audience change is performed.
- `H05-Geoffrey-Lite-R1` (Swarm-Lite) remains a separate experimental track.
