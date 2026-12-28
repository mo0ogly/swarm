# H05-Geoffrey-Swarm-R4 — Transactional `I_COMMIT` Wiring Across All 5 Non-HTTP Operation Families (`agent.create`, `tool.invoke`, `memory.read/summarize/transmit`)

French version: [H05-GEOFFREY-SWARM-R4.md (FR)](../../../plans/actions-confiance/H05-GEOFFREY-SWARM-R4.md).

## Context and Objective

Previous lots **H05-Geoffrey-Swarm-R1/R2/R3** wired and exposed in CLI the `I_COMMIT` last-use commitment point (`docs/diagrams/identity-authority-fr.mmd`, lines 32–33) for `effect.execute` (HTTP loopback bridge). On `origin/main` (`b3517ca0`), the pure modules `agent_identity_kernel.rs` (IA2.2) and `memory_usage_decision.rs` (M25+IA2.2) covered the remaining 5 families (`agent.create`, `tool.invoke`, `memory.read`, `memory.summarize`, `memory.transmit`) without a transactional `RootStore` consumer or compiled product CLI surface.

**H05-Geoffrey-Swarm-R4** delivers that transactional `I_COMMIT` wiring end-to-end under the **strict post-quantum** rule of 28 December 2026 (zero pre-quantum asymmetric crypto dependencies, zero classical or hybrid fallback).

## Architecture Comparison (2 Feasible Routes)

- **Route 1 (embed inside `trust-actions.json`)**: extend `trust::state::State` with `agent_identity_kernel::Snapshot`. Rejected: couples the existing Trust wire schema and breaks IA2.2's explicit separation between snapshot data and protected authority.
- **Route 2 chosen (separate sibling files under `reserve_trust(exclusive)`)**:
  - `.swarm/agent-identity-snapshot.json` (`Snapshot`, `deny_unknown_fields`) and `.swarm/agent-identity-authority.json` (`PersistedIdentityAuthority` pinning `snapshot_digest`, `snapshot_revision`, `trust_revision`, `scope`, `roots`, `deny_unknown_fields`).
  - Standalone tampering or import of the snapshot fails immediately (`agent-identity-snapshot-changed`); any Trust `config-apply` bumping `st.revision` immediately invalidates stale authority (`agent-identity-authority-unavailable`).
  - `with_identity_operation_admission` and `with_memory_usage_admission` hold shared `reserve_trust(false)` across full last-use evaluation **and** synchronous `sink` execution, serializing concurrent revocations (`revoke_identity_grant`, `revoke_identity_instance`) while allowing independent authorized tasks C to proceed concurrently.

```mermaid
sequenceDiagram
    participant Admin as Admin I3/admin
    participant Root as RootStore (.swarm/ + trust-actions.lock)
    participant B as Task B (withdrawn)
    participant C as Task C (independent)

    Admin->>Root: apply_identity_authority (reserve_trust(true))
    Root-->>Admin: snapshot.json + authority.json (rev 1)

    par Held shared lock on C
        C->>Root: with_identity_operation_admission (agent.create)
        Note over Root,C: reserve_trust(false) held across IA2.2 evaluation + sink C
    and Concurrent revocation of B
        Admin->>Root: revoke_identity_grant(grant-b) (reserve_trust(true) waits for sink C)
    end
    C-->>Root: sink C finishes -> release reserve_trust(false)
    Root-->>Admin: snapshot rev 2 published atomically (history preserved)

    B->>Root: with_identity_operation_admission (agent.create / tool.invoke / memory.*)
    Root-->>B: Refusal agent-identity-grant-inactive (0 sink calls)
    C->>Root: with_identity_operation_admission (tool.invoke / memory.transmit, rev 2)
    Root-->>C: Admitted (C completes while B stays blocked)
```

## Modified Contracts

- **`rust/crates/swarm-engine/src/root_store/identity_commit.rs`** (re-exported via `root_store.rs` and `swarm-engine/src/lib.rs`):
  - Types: `IdentityAuthorityReceipt`, `IdentityOperationAdmission`, `MemoryUsageAdmission`, `IdentityCommitError<T>` (implementing `Display`, `Debug`, `std::error::Error`, `code()`, `safe_code_chain()`, `is_trust_authorization_refusal()`).
  - `RootStore` methods: `apply_identity_authority`, `revoke_identity_grant`, `revoke_identity_instance`, `with_identity_operation_admission`, `with_memory_usage_admission`.
  - Check order under lock: physical `RootStore::instance()` -> Trust authentication `Source::Local(token)` **before** any revision check -> `actor.subject == caller_actor.principal.id` binding -> expected Trust revision -> persisted `snapshot.revision` + `snapshot_digest` consistency check (before expected snapshot revision or any transition/revocation, preventing tampered snapshot laundering) -> explicit exclusion of `effect.execute` (`identity-commit-operation-unsupported`, routed exclusively through `TrustLoopbackEffectBridge`) -> IA2.2 / M25+IA2.2 evaluation (and optional `Decision` / `MemoryUsageDecision` reuse) -> synchronous `sink`.
  - Initial snapshot record validation (`validate_agent_identity_snapshot`) on first `apply_identity_authority`, and refusal of `revoke_identity_grant` / `revoke_identity_instance` when `authority.trust_revision != st.revision` (`agent-identity-authority-unavailable`) rather than silently advancing `trust_revision`.
  - `#[serde(deny_unknown_fields)]` across `Snapshot`, `Actor`, `Grant`, `Instance`, `Request`, `Decision`, `Principal`, `Scope`, and `Permission`.
- **`rust/crates/swarm-cli/src/identity_commit.rs` and `rust/crates/swarm-cli/src/lib.rs`**:
  - New Linux product subcommand: `swarm-rust trust identity-commit apply|revoke-grant|revoke-instance|admit --root ROOT --input FILE|- [--json]`.
  - Strict JSON decoding (`deny_unknown_fields`) **before** opening Root (rejects free-text `"reason"` fields, `EXIT:2`, `trust_mutated: false`).
  - Bearer read strictly from `SWARM_TRUST_TOKEN` (`Zeroizing<String>`).
  - Preserves observations across output/flush failure (`Error::OutputAfterOutcome`, `ENOSPC` -> `"storage_unavailable"`), wrapper-safe `error.typed_causes()` traversal, structured markers in `--json` and text mode, aligned `HELP_FR`/`HELP_EN`.
- **Tests & recipe**:
  - 3 engine integration tests in `rust/crates/swarm-engine/tests/h05_geoffrey_swarm_r4_icommit.rs` + 1 engine M25+IA2.2 unit test in `rust/crates/swarm-engine/src/root_store/identity_commit.rs` (`root_store::identity_commit::tests`).
  - 1 CLI unit test in `rust/crates/swarm-cli/src/identity_commit.rs` (`helpers_traverse_wrapped_cli_errors_without_dropping_observation`, including `IdentityCommitError::RefusedWithCleanup`).
  - 3 real-binary CLI + output-failure tests in `rust/crates/swarm-cli/tests/h05_geoffrey_swarm_r4_cli.rs`.
  - Portable recipe `tools/verification/recipes/h05-geoffrey-swarm-r4.json` (5 steps, 13 tests including H05-R3 non-regression).

## Requirement Matrix

| ID | Requirement | Verified Coverage |
| --- | --- | --- |
| `H05-R4-01` | Free-text `"reason"` rejected before opening Root; auth before revision probing; principal spoofing refused | `h05_r4_01_*`, `h05_r4_cli_02_*` |
| `H05-R4-02` | Last-use `I_COMMIT` admission across all 5 families (`agent.create`, `tool.invoke`, `memory.read`, `memory.summarize`, `memory.transmit`) + persistence across reopen + refusal on tampered snapshot or stale Trust revision | `h05_r4_01_*`, `h05_r4_cli_01_*` |
| `H05-R4-03` | Concurrent grant/instance revocation under `reserve_trust(true)` serialized with `reserve_trust(false)`: B blocked at 0 sink calls while C completes; history preserved | `h05_r4_02_*`, `h05_r4_cli_01_*` |
| `H05-R4-04` | Full M25+IA2.2 pipeline (`with_memory_usage_admission`): non-partial refusal after recipient/requester revocation while independent target C succeeds | `h05_r4_03_*` |
| `H05-R4-05` | Output/flush failure observation retention (`BrokenPipe` / `ENOSPC`), structured text markers, wrapper-safe traversal, and zero pre-quantum asymmetric crypto dependencies | `h05_r4_cli_03_*`, `identity_commit::tests::*`, source audit |

## Explicit Limits

- If a write failure occurs between `.swarm/agent-identity-snapshot.json` and `.swarm/agent-identity-authority.json` on an initial `apply` (`trust_publication: "identity-snapshot-recorded"`), the Root fails closed (`identity-commit-authority-incomplete`): the operator must inspect/restore a consistent pair or remove the orphaned file before re-running `apply` at the current Trust revision.
- Size ceilings `MAX_IDENTITY_SNAPSHOT` (8 MiB) and `MAX_IDENTITY_AUTHORITY` (1 MiB) are technical JSON representation bounds, distinct from operator policy.
- Shared `reserve_trust(false)` is a local single-host advisory lock, not a cross-host distributed transaction or OS confinement against same-UID malicious writers.
- Strict post-quantum migration of `trust/public_evidence.rs` anchors (`ML-DSA-65` only without `Ed25519`/hybrid) is handled in a dedicated separate lot (`SWARM-TRUST-PQ-STRICT-R1`).
- The experimental Swarm-Lite bench (`H05-Geoffrey-Lite-R1`) remains strictly separate.
