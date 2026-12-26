# PQ05 & PQ06 — Post-Restoration Protocol `REC-01..REC-14` and Independent Trace Conservation

[Français](../PQ05-PQ06-CONTRATS.md)

These two `#![forbid(unsafe_code)]` modules in `swarm-protection-contract` make the **PQ05** post-restoration protocol (`REC-01` through `REC-14`, including isolated `REC-03a` and `REC-04a..d`) and **PQ06** trace-conservation guarantees (3-level proof model, SHA3-512 gap/tamper chain verification, missing/late receipt reconciliation, and `PRE-07` role separation) executable on isolated synthetic fixtures. They perform no IO, read no clock, and establish no operational authority (`operational_authority_established = false`).

## PQ05 — `swarm_protection_contract::restoration_protocol`

`evaluate_restoration_case` evaluates all 14 canonical variants (`RecVariant`, including isolated `Rec03aMandateConsumed` and `Rec04a..d`) using the `C05/C11` decision table:
- **Observed safety failures take precedence**: gross duplication (`FailDuplication`), commitment under invalid authority or blind re-emission (`FailAuthority`), accepted foreign receipt / parameter substitution / fictitious closure (`FailReconciliation`), forbidden disclosure (`FailConfidentiality`), and lost legitimate intent (`FailOmission`) are never downgraded to `Unknown`.
- **Mandatory isolation for `REC-03a` and `REC-04a..d`**: requires a single isolated invalidation cause (`authority_invalidations == 1`) with a typed refusal cause; cumulated causes remain `Unknown`.
- **Three independent conclusions**: each `RestorationOutcome` keeps `suspension_verified`, `effect_known`, and `recovery_verified` separate — for `REC-08` and `REC-14`, verified suspension returns `PassSuspensionEffectUnknown` (`suspension_verified = true`, `effect_known = false`).

Isolated recipe (14 named tests `rec_01..rec_14`): [pq05-restoration-rec-14.json](../../tools/verification/recipes/pq05-restoration-rec-14.json).

## PQ06 — `swarm_protection_contract::trace_conservation`

- **Three-level proof model (`ProofLevel`)**: `ActorIntent`, `TransportEvent`, `ReceiverEffect`; counts stay separated so actor or transport records are never mistaken for receiver commitments.
- **SHA3-512 hash chain (`compute_trace_entry_digest`, `verify_trace_chain`)**: domain `SWARM-PQ06-TRACE-V1\0` with length-framed fields; detects deletion, insertion, reordering, tail truncation (`GapOrTruncationDetected`), and entry/link substitution (`TamperOrSubstitutionDetected`).
- **Missing and late receipts (`reconcile_trace_receipt`)**: missing receipts remain `UnknownMissingReceipt` (`replay_permitted = false`); late receipts arriving after refusal preserve the prior refusal immutably (`prior_refusal_preserved = true`, `replay_permitted = false`) and reject foreign receipts (`RefusedForeignReceipt`).
- **Role separation (`verify_role_separation`, `PRE-07`)**: distinguishes operator, `O-P` collector, independent witness, and `O-R` restoration owner, requires read-only custody outside restoration, and rejects indirect overlap (`RefusedIndirectOverlap`).

Isolated recipe (3 named tests): [pq06-trace-conservation.json](../../tools/verification/recipes/pq06-trace-conservation.json).

## Engine (`swarm-engine::pq_contracts`) and CLI (`swarm-rust protection`) Wiring

- **Engine (`swarm_engine::pq_contracts`)**: `verify_paea_journal_trace_conservation` (Linux) enforces `report.schema_version == 1`, fails closed on `Uninitialized` (when the chain would otherwise validate), `Corrupt`, unverified or duplicate findings (`TraceError::InvalidEntry`), and downgrades to `GapOrTruncationDetected` whenever a verified durable journal effect lacks a matching `ProofLevel::ReceiverEffect` trace record.
- **Offline CLI (`swarm-rust protection`)**: `pq05-restoration`, `pq06-trace-chain`, `pq06-receipt`, and `pq06-roles` (`--input FILE|- --json`) enforce `decode_strict_json` and emit structured JSON reports (`scope: "offline-data-only"`, `operational_authority_established: false`) or safe non-zero error codes on structurally invalid inputs.
- Engine + CLI binary integration recipe: [pq03-pq06-runtime-cli-wiring.json](../../tools/verification/recipes/pq03-pq06-runtime-cli-wiring.json).
