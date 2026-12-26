# PQ03 & PQ04 — Pure Output-Disclosure and E1 Effect-Ordering Contracts

[Français](../PQ03-PQ04-CONTRATS.md)

These two `#![forbid(unsafe_code)]` modules in `swarm-protection-contract` formalize the pure, deterministic decision boundaries for **PQ03** (the seven O-D preparation output surfaces) and **PQ04** (exact agreement binding, withdrawal-vs-commitment ordering, and independent E1 effect-ledger reconciliation). They perform no IO, authenticate no caller, and grant no operational authority (`operational_authority_established = false`).

## PQ03 — `swarm_protection_contract::output_disclosure`

`evaluate_output_disclosure` gates all seven surfaces (`ProviderCli`, `ProviderHttp`, `CliReturn`, `WebResponse`, `HistoryDialogue`, `UserDiagnostics`, `InternalTraces`) before any byte is emitted:
- positive and current policy revision (`PolicyRevisionInvalid`, `PolicyRevisionStale`);
- verified canonical destination, trimmed and free of control characters (`DestinationUnverified`);
- canonical compartment names on both label and clearance (`InvalidLabel`);
- active, non-withdrawn reader clearance (`ClearanceWithdrawn`, never reactivated by restoration);
- **universal fail-closed content exclusions across all seven surfaces**: secret/raw content (`SecretOrRawForbidden`), revoked revisions (`RevokedRevisionForbidden`), and unadmitted private prompts (`PrivatePromptForbidden`; admitted provider payloads carry `admission_present: true` and `contains_private_prompt: false`);
- mandatory admission on `ProviderCli` and `ProviderHttp` (`AdmissionRequired`);
- strict Bell-LaPadula dominance (level + compartment subset, `ClearanceInsufficient`).

Isolated recipe: [pq03-preparation-outputs.json](../../tools/verification/recipes/pq03-preparation-outputs.json).

## PQ04 — `swarm_protection_contract::effect_ordering`

- `AgreementBinding::validate` checks canonical representation of every agreement field (trimmed, non-empty, control-free `intent_id`, `attempt_id`, `sink_id`, `authority_version > 0`, 64- or 128-hex lowercase `action_digest` and `parameters_digest`).
- `evaluate_commitment_order` rejects zero or inconsistent sequence observations (`OrderError::InconsistentObservation`) and strictly separates:
  - withdrawal prior to any write start (`!write_started` → `RefusedWithdrawnBeforeCommit`): zero effect guaranteed;
  - withdrawal strictly after a confirmed commitment (`CommittedPreservedPriorToWithdrawal`): prior effect preserved, new attempt blocked;
  - ambiguous order or any already-started unconfirmed write, including `withdrawal_seq < commit_seq` (`UnknownReconciliationRequired`): blind replay forbidden and E1 reconciliation required.
- `reconcile_independent_effect` validates every ledger entry (`seq > 0`, unique `seq`, canonical IDs/digests, `authority_version > 0`), compares **every** bound agreement field across `(before_seq, after_seq]`, and distinguishes `AbsentVerified`, `CommittedExact`, `RefusedParameterSubstitution`, `RefusedOutOfWindow`, `RefusedDuplicateCommitment`, and `UnknownIncompleteObservation` (never silent empty success on incomplete observations or corrupted ledgers).

Isolated recipe: [pq04-e1-ordering.json](../../tools/verification/recipes/pq04-e1-ordering.json).

## Engine (`swarm-engine::pq_contracts`) and CLI (`swarm-rust protection`) Wiring

- **Engine (`swarm_engine::pq_contracts`)**:
  - `evaluate_preparation_turn_disclosure` (via `TurnDisclosureInput`) inspects a real `PreparationTurn` DTO, preserves `envelope_policy_revision` for staleness detection (`PolicyRevisionStale`), and forces `contains_private_prompt = true` whenever `!turn.prompt.is_empty()` (`PrivatePromptForbidden`).
  - `reconcile_paea_journal_with_pq04` (Linux) enforces `report.schema_version == 1`, refuses `Corrupt` journals, unverified findings, and non-target duplicates (`InconsistentObservation`), surfaces observed local duplication/substitution ahead of `UnknownIncompleteObservation`, never downgrades `Uninitialized` to `AbsentVerified`, and rejects local-vs-external split-brain divergence.
- **Offline CLI (`swarm-rust protection`)**: `pq03-disclosure`, `pq04-order`, and `pq04-reconcile` (`--input FILE|- --json`) enforce `decode_strict_json` (rejecting duplicate keys, floats, and unknown fields), return a safe non-zero diagnostic code on structurally invalid inputs, and emit a typed JSON verdict (`scope: "offline-data-only"`, `operational_authority_established: false`) on valid inputs.
- Engine + CLI binary integration recipe: [pq03-pq06-runtime-cli-wiring.json](../../tools/verification/recipes/pq03-pq06-runtime-cli-wiring.json).
