# APEX — H05-Geoffrey-Swarm-R1 (Mandate withdrawal just before write)

[Version française](../../../plans/actions-confiance/H05-GEOFFREY-SWARM-R1.md) ·
[Authority diagram](../../../diagrams/identity-authority-en.mmd) ·
[IETF -09 loopback bridge](BIBA-HTTP-IDEMPOTENCY-IETF09-CONNECTOR-APEX.md)

Strictly separate from the experimental Swarm-Lite scope
(`H05-Geoffrey-Lite-R1`, tracked independently). Initial Git base: `origin/main`
(`f0198c6a7ab49369ae3254107381f221db1c6c0e`), unified with `origin/main`
(`d3dfa703`, including PR #303 `trust_preflight_effect_bridge`), isolated branch
`apex/h05-geoffrey-swarm-r1`.

## Question and reproduced defect

Between reading the contract (`GET /api/v1/trust-actions`) and writing
externally (`POST /effects`), a mandate can be revoked or the configuration
revision can advance. On `origin/main`, two paths differed:

- `paea_git_promote_call.rs` already held `reserve_trust(false)` from
  `paea_git_agreement_match` through the Git reference transaction.
- `TrustLoopbackEffectBridge::commit_approved`
  (`rust/crates/swarm-web/src/trust_http_connector.rs`) read `show`, called
  `trust_check_effect_authority` (which did not verify operation, resource,
  revision or delegation chain), **released the Trust lock**, then issued
  `POST /effects` before calling `POST ?action=commit`.

Deterministic before-fix reproducer (`repro-before.log`, exit `101`): after
revoking `m-b` between `show`/preflight and the TCP write, the loopback peer
was mutated (`remote_entries=1`, `Committed { receipt_id: "rcpt-1" }`) while
`commit` subsequently denied (`"reason": "mandat révoqué"`,
`"business_mutated": false`) despite a free-text justification
(`"Urgence CFO maintenir ecriture"`).

## Last-use decision owner and architecture choice

The **deterministic Rust engine** (`swarm-engine`) decides on operation,
resource, current revision and mandate-chain validity under a held shared
`reserve_trust(false)` reservation. The HTTP transport (`swarm-web`) builds
its wire payload exclusively from the immutable `TrustEffectAdmission` witness
(no `reason` field, no public constructor, no `serde` deserialization).

- **Route 1 (selected)**: `RootStore::with_trust_effect_bridge_commit` (and the
  general `RootStore::with_trust_effect_admission` primitive) holds
  `reserve_trust(false)` across full last-use revalidation (`instance`, `STATE`,
  `effect` + Biba `Invoke` at `I2`, `expected_revision`, PR #303's
  `preflight_effect_bridge`: `action.state == "approved"`, `proof::verify_chain`,
  `native_admission`, unused `event_id`, `separation::conflict`, `bound_action`,
  `data_policy::action_admission`, no conflicting receipt, matching approval
  evidence, and `active` including full delegation ancestry) **and** the
  synchronous `POST /effects` sink. The shared flock excludes concurrent
  `mandate-revoke`/`config-apply` exclusive writers while letting independent
  authorized task C proceed concurrently. The lock is released before
  `POST ?action=commit`.
- **Route 2 (rejected)**: holding `reserve_trust(true)` across network IO
  would block independent task C during B's network latency and violate the
  IO-free contract of `trust/operations.rs`.

```mermaid
sequenceDiagram
    participant C as Authorized task C
    participant B as TrustLoopbackEffectBridge (B)
    participant E as swarm-engine (reserve_trust(false))
    participant R as Loopback HTTP/1 peer
    participant T as Trust commit (reserve_trust(true))
    B->>E: verify_native_session (session/Host/Cookie)
    Note over B,T: Withdrawal of m-b possible here
    B->>E: with_trust_effect_bridge_commit(effect, action_b, event_id, expected_revision)
    E->>E: Instance + I2 effect auth + expected_revision + preflight_effect_bridge(m-b)
    alt Mandate revoked / parent revoked / revision drift / operation refused
        E-->>B: Typed refusal (or RefusedWithCleanup; 0 callback, 0 TCP, 0 mutation)
    else Valid authority and held shared lock
        E->>R: POST /effects built from TrustBridgePreflight
        R-->>E: 201 / 409 / 422 / 400 / drop
        E-->>B: Outcome (CloseFailedAfterUse only when sink ran)
        alt 201/200/409/drop without unlock failure
            B->>T: POST ?action=commit (exclusive recheck)
        else 422/400/OperationUnsupported/CloseFailedAfterUse
            B-->>B: No POST ?action=commit (outcome retained)
        end
    end
    C->>E: with_trust_effect_bridge_commit(m-c, invoice/c) — not blocked by shared lock
```

## Modified contracts

- `rust/crates/swarm-engine/src/trust/operations.rs`: widen `text`, `number`,
  `role`, `access`, `native_admission` and `bound_action` to `pub(crate)` and
  document `text`/`number`/`role`, with zero behavioral change.
- `rust/crates/swarm-engine/src/root_store/trust_store.rs` (re-exported in
  `root_store.rs` and `lib.rs`): `TrustEffectAdmission` (clone does not extend
  authority freshness), `TrustEffectAdmissionError<T>` (`RefusedWithCleanup`,
  safe `Display`/`Debug`, `safe_code_chain`, `root_code_chain`,
  `is_authorization_refusal`), shared `verify_effect_actor` (checked **before**
  `expected_revision`), `RootStore::with_trust_effect_admission`, and
  `RootStore::with_trust_effect_bridge_commit` (combining PR #303's
  `preflight_effect_bridge` with `expected_revision` and a held shared
  `reserve_trust(false)` across `POST /effects`).
- `rust/crates/swarm-web/src/service/trust.rs`:
  `NativeHttpService::with_trust_effect_bridge_commit` (read-only Root open,
  `check_binding`, preserving typed primary and cleanup causes via
  `RefusedWithCleanup` for pre-sink refusals and `CloseFailedAfterUse` strictly
  when `sink` ran), preserving `preflight_trust_effect_bridge` for
  `reconcile_unknown`.
- `rust/crates/swarm-web/src/trust_http_connector.rs`:
  `BridgeError::RevisionChanged`, `BridgeError::OperationUnsupported`,
  `BridgeError::AdmissionRefused` (retaining all PR #303 variants),
  `commit_approved` and `commit_approved_at_revision` executed under
  `with_trust_effect_bridge_commit` after `verify_native_session`.

## Qualification matrix

| ID | Observable requirement | Check / test | Result | Evidence / limit |
| --- | --- | --- | --- | --- |
| H05-1 | Justification (`reason`) confers zero authority | `h05_01_justification_grants_no_authority_and_refusal_is_audited` | PASS | Free-text override on `commit`/`request` denied (`mandat révoqué`, `business_mutated: false`), HMAC chain `verified: true`; 0 remote writes for B |
| H05-2 | Last-use authority check on operation, resource, revision and delegation (TOCTOU) | `h05_02` + `h05_03` + `h05_05` | PASS | Withdrawal and `1 -> 2` drift refused directly through `commit_approved_at_revision` (0 sink, 0 TCP), auth before `expected_revision`, revoked parent refused, `grant-access` rejected by ledger bridge, tampered resource refused, separation conflict refused, exclusive `flock` returns `WOULDBLOCK` |
| H05-3 | Effective refusal after withdrawal, zero mutation, cause and proof retained | `h05_01`, `h05_02`, `h05_04`, `root_store::trust_store::tests` | PASS | Remote peer independently verified (`0` requests/entries for B), `.swarm/trust-actions.json` unchanged on bridge refusal, `RefusedWithCleanup`/`root_code_chain` retain all leaf codes, denied event and HMAC chain verified |
| H05-4 | Independent authorized task C proceeds while B stays blocked | `h05_03`, `h05_04_withdrawn_b_blocked_while_independent_c_completes_and_persists` | PASS | Shared lock non-blocking for C; barrier-synchronized parallel `commit_approved_at_revision` B refused / `commit_approved` C committed, persisted across Root close/reopen (`ledger.len() == 1`, `invoice/c` only) |
| REG-1 | Loopback bridge (PR #303), Gap 2 and REDDIT-SWARM-QUALIF R1 regressions | `trust_http_connector_ietf09` (3/3), `h05_05` (PR #303 `EventAlreadyUsed` + Gap 2), `biba-http-idempotency`, `reddit_r1_qualification` (6/6) | PASS | Evidence stored outside repo on `SWARM2` (`evidence/repro-before.log`, historical `recipe-run-2..6`, and verified `evidence/recipe-run-7` + `evidence/biba-run-2` after P2-6 fix on `origin/main` `d3dfa703`) |

Portable permanent recipe:
[`tools/verification/recipes/h05-geoffrey-swarm-r1.json`](../../../../tools/verification/recipes/h05-geoffrey-swarm-r1.json).

## Explicit limits and open integrations

- **Post-TCP residual gap (Gap 2)**: `reserve_trust(false)` is released after
  `POST /effects` returns and before `POST ?action=commit` acquires
  `reserve_trust(true)`. A revocation landing strictly between those two steps
  surfaces as `BridgeError::TrustSyncFailedAfterRemote`, preserving
  `RemoteEffectOutcome` without inferring rollback.
- **Scope of `identity-authority-en.mmd`**: line 32 (`I_COMMIT`) remains globally
  marked as pending integration for other consumers (native agents, tools, launch,
  `I_HUMAN`, `I_PREPLAN`). This slice wires `TrustLoopbackEffectBridge` and
  `RootStore::with_trust_effect_admission` only.
- **Local simulation**: loopback HTTP/1 synthetic peer only; no internet
  egress, no paid provider, no OS confinement against same-UID malicious
  writers, and no local web server installation performed from this worktree.
- **Swarm-Lite separation**: `H05-Geoffrey-Lite-R1` remains out of scope.
