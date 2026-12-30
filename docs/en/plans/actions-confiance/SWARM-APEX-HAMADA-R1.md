# APEX — `SWARM-APEX-HAMADA-R1`: Late Decision, Evidence, and Relay (Lots A1–A4)

25 December 2026 · [Français](../../../plans/actions-confiance/SWARM-APEX-HAMADA-R1.md) · [APEX Method](../../../../.claude/skills/apex/SKILL.md)

## 1. Context and Swarm 00 Arbitrage

Following the Swarm 00 documentary arbitrage of 23 December 2026 (23:09 Paris),
this increment implements the Swarm engine contract for a closure proposal
authored before a mandate relay that arrives twice after the relay carrying a
new evidence piece:

- the former holder has lost the right to close the scope;
- closure refusal is persisted durably with zero unintended business effect;
- the new evidence piece is preserved as a single logical piece readable only by
  the authorized deputy, with separate proofs for conservation, authorized read,
  internal engine acknowledgement, and cryptographically verified deputy receipt;
- two common-window metrics report distinct stale-proposal ratio (`None` when
  zero proposals were evaluated) and relay-to-first-verified-receipt delay
  (listing unreceipted handovers separately without zero delay).

The Swarm-Lite experimental variant `P1-08-Hamada-R2` remains separate and deferred.

## 2. Architectural Choice (APEX)

- **Rejected Route A (Mutate `Work` / `PlanningRequest` and SQLite v37 `recorded_command.rs`)**:
  a rolled-back closure transaction erases refusal state, conflicting with A3's
  requirement for a refusal trace distinct from the rolled-back closure, and
  collides with Go wire compatibility, `EngineSettings` v57, and active `A52` lots.
- **Adopted Route B (Cohesive `swarm-engine::late_decision_relay` module + dedicated
  SQLite store + `observe_work_planning_fence` bridge)**:
  - `#![forbid(unsafe_code)]`, zero changes to `EngineSettings` v57 or SQLite schema 37.
  - Local pinned mandatory hybrid cryptographic identity (`Ed25519 + ML-DSA-65`
    FIPS 204 over the same bytes and domain separation via `swarm-hybrid-signature`,
    zero single-algorithm negotiation or fallback + `swarm-identity-contract`
    local principals + `SHA3-512`), aligned end-to-end with `_LD 11` mandatory
    hybrid SPIFFE federation.
  - Zero hidden operator policies (no implicit clocks, timeouts, retries, or caps).

## 3. Requirement / Evidence Matrix (A1–A4)

| Lot | Requirement | Implemented Contract (`swarm-engine::late_decision_relay`) | Named Integration Test (`hamada_r1_late_decision_relay.rs`) |
| --- | --- | --- | --- |
| **A1** | Mandatory hybrid local identity (`Ed25519 + ML-DSA-65`) and separation of content digest, authorship, freshness, and current closure authority (zero-effect refusal of single-algorithm `Ed25519`-only or `ML-DSA-65`-only, corrupted-half, cross-payload spliced, or degraded chains) | `LocalPrincipalIdentity`, `LocalIdentityRegistry`, `SignedDecisionProposal` (`Ed25519 + ML-DSA-65` FIPS 204 over the same bytes + `SHA3-512`, `AUTH_SCHEME_LOCAL_HYBRID = "local-hybrid-ed25519-ml-dsa-65"`), `RefusalReason::SingleAlgorithmRefused`, strict `evaluated_at < expires_at`, current mandate check (`holder`, `generation`, `scope_revision`, `can_close`). | `hamada_a1_local_identity_digest_signature_freshness_and_authority_separation`, `hamada_hybrid_mandatory_refuses_single_alg_corrupted_half_and_spliced_chains` |
| **A2** | Valid control, accepted replay, durable post-relay refusal, identical refused replay (`ReplayRefused`), payload conflict (`Conflict`), separate recipient witness | `LateDecisionRelayStore::submit_proposal`, `BusinessRecipient` (invoked only on initial authorized closure), close/reopen persistence, real `observe_work_planning_fence` bridge on `planning_decision::fence`. | `hamada_a2_valid_control_accepted_replay_durable_refusal_replay_and_conflicts`, `hamada_a2_real_work_planning_fence_bridge_refuses_stale_holder_without_mutating_work` |
| **A3** | Separate refusal trace, single logical piece, deputy-only authorized read, internal ack ≠ receipt, durable `Unknown` on interruption, reconcile/resume | `evidence_pieces`, `evidence_read_audit`, `record_internal_ack`, `read_evidence_piece` (signed hybrid `Ed25519 + ML-DSA-65` read request), `reconcile_or_resume_handover` + `DeputyInboxWitness`, `SignedDeputyReceipt` (`Ed25519 + ML-DSA-65`). | `hamada_a3_handover_access_control_internal_ack_interruption_reconcile_and_resume` |
| **A4** | Two common-window metrics over `[window_start, window_end)`: stale ratio (`None` if 0 evaluated), separated counters, relay-to-verified-receipt delay, unreceipted list, clock anomalies | `LateDecisionRelayStore::compute_window_metrics`, `StaleProposalMetrics`, `RelayReceiptMetrics`, `UnreceiptedHandover`, `ClockAnomalyHandover`. | `hamada_a4_window_metrics_undefined_ratio_distinct_counts_unreceipted_and_clock_anomalies`, `hamada_review_regressions_deputy_isolation_outsider_nonstale_subms_skew_and_safe_open` |
| **R4 (`P1-08-Hamada-R4`)** | Two identical deliveries of a signed revocation order → 1 single generation transition, 2 acknowledgements carrying the same `decision_id` (`is_duplicate = false` then `true`), 0 late effect; counterexample: same `order_id` with different `policy_version` → explicit conflict with 0 mutation; unauthorized issuer refused without reserving `order_id` | `RevocationOrderEnvelope`, `SignedRevocationOrder` (`Ed25519 + ML-DSA-65`), `grant_revocation_authority`, `revoke_revocation_authority`, `apply_revocation_order`, `RevocationOutcome::{Applied, Duplicate, PolicyVersionConflict, PayloadConflict}`, `revocation_orders`, `revocation_acknowledgements`, `revocation_conflicts`, additive dedicated SQLite v1 → v2 migration. | `hamada_r4_revocation_order_duplicate_policy_conflict_authority_and_late_proposal` |
| **A2/A3 (native wiring)** | Real consumer in `planning_native.rs` / `planning_rejection_feedback.rs`: post-relay refusal preserved durably without mutating `Work` (auxiliary table `native_planning_superseded_refusals` + single immutable `.swarm/planning-superseded-refusal-{sha256}.json` artifact), reconciliation without `planning-rejection-feedback-missing`, deputy-only read via `observe_work_planning_fence`, idempotent non-closure `handoff` readable by `read_planning_report`, direct bridge into `LateDecisionRelayStore`, and preserved refusal for legacy feedback-less receipts | `PreparedFeedback::SupersededOwner`, `native_planning_superseded_refusals`, `RootStore::read_superseded_planning_refusal`, `RootStore::deliver_superseded_refusal_handoff`, `RootStore::bridge_superseded_planning_refusal_to_relay`, `SupersededPlanningRefusalRecord`, `SupersededPlanningRefusalRead`. | `hamada_a2_a3_native_wiring.rs` (5 named tests, recipe `swarm-apex-hamada-a2-a3.json`) |
| **Lot 4 (CLI + HTTP + Admin)** | Full operator surface without touching `Cargo.toml`, SQLite schema 37, or `EngineSettings` v57: 9 `swarm-rust late-decision` CLI subcommands, 7 protected `/api/v1/late-decision/*` HTTP routes (returning `200 OK` on R4 duplicates and structured `409 Conflict` JSON on policy-version/payload conflicts), strict read-only relay opening creating zero files when uninitialized, symlink refusal, and FR/EN native Admin card (`web/native-late-decision.js`, rendering `stale_ratio == null` as `Indéfini` / `Undefined`, never `0%`) | `RootStore::list_superseded_planning_refusals`, `RootStore::open_late_decision_relay`, `LateDecisionRelayStore::{open_readonly, close}`, `PinnedPrincipalKeyWire`, `SignedRevocationOrderWire`, `build_registry_from_wire`, `swarm-cli::late_decision`, `swarm-web::service::late_decision`, `web/native-late-decision.js`. | `hamada_r1_cli.rs` (4 tests), `hamada_r1_http.rs` (4 tests), `native_late_decision_ui_test.cjs` + `i18n_test.cjs` (recipe `swarm-apex-hamada-surface.json`) |

## 4. Verification Recipes and Explicit Limits

- **Permanent portable recipes**:
  - [`tools/verification/recipes/swarm-apex-hamada-r1.json`](../../../../tools/verification/recipes/swarm-apex-hamada-r1.json) (lots A1–A4 + `P1-08-Hamada-R4` + mandatory hybrid refusals of single-algorithm/corrupted/spliced variants, 8 named tests), executed on `SWARM2` via `tools/verification/build_storage.py external-run`.
  - [`tools/verification/recipes/swarm-apex-hamada-a2-a3.json`](../../../../tools/verification/recipes/swarm-apex-hamada-a2-a3.json) (real native planner consumer wiring A2/A3 in `planning_native.rs` / `planning_rejection_feedback.rs`, 5 named tests), executed on `SWARM2` via `tools/verification/build_storage.py external-run`.
  - [`tools/verification/recipes/swarm-apex-hamada-surface.json`](../../../../tools/verification/recipes/swarm-apex-hamada-surface.json) (CLI, HTTP, Admin UI card, and FR/EN i18n parity, 4 steps), executed on `SWARM2` via `tools/verification/build_storage.py external-run`.
  - [`tools/verification/recipes/swarm-apex-hamada-spiffe.json`](../../../../tools/verification/recipes/swarm-apex-hamada-spiffe.json) (`_LD 11` mandatory hybrid `Ed25519 + ML-DSA-65` SPIFFE/SVID, additive SQLite v2 → v3 migration, persisted `EngineSettings` v57 policy, native HTTP/2 gRPC UDS Workload API client, and `spiffe-*` CLI/HTTP surfaces).
- **`_LD 11` Extension (Mandatory Hybrid `Ed25519 + ML-DSA-65` SPIFFE & Federated Identity)**:
  - **Mandatory post-quantum hybrid (corrected 28 Dec 2026 decision)**: the entire federated SPIFFE/SVID chain (`SpiffeId`, X.509-SVID dedicated hybrid OID `1.3.6.1.4.1.59999.1.1` + domain `swarm-spiffe-x509-svid-hybrid-v1\0`, JWT-SVID `alg: "Ed25519+ML-DSA-65"` + domain `swarm-spiffe-jwt-svid-hybrid-v1\0`, `HybridSigned*` envelopes) requires **BOTH `Ed25519` AND `ML-DSA-65` (FIPS 204)** over the exact same bytes and domain separation; single-algorithm (`Ed25519`/`ECDSA`/`RSA`/`ML-DSA-65`-only), corrupted-half, or spliced chains are refused with zero effect.
  - **Persisted operator policy (`EngineSettings` v57)**: 6 persisted Admin catalog fields (`spiffe_federation_enabled`, `spiffe_workload_socket_path`, `spiffe_allowed_trust_domains`, `spiffe_expected_audience`, `spiffe_workload_timeout_seconds`, `spiffe_workload_max_response_bytes`), fail-closed by default and enforced at runtime by `SpiffeFederationPolicy::enforce_federated_access` / `workload_api_config`.
  - **Persistence & surfaces**: additive `late-decision-relay.sqlite3` v2 → v3 migration (`spiffe_trust_bundles`, `spiffe_principal_bindings`, `federated_auth_provenance`, read-only v2 compatibility), 4 CLI subcommands (`spiffe-status`, `spiffe-bundle-record`, `spiffe-binding-record`, `spiffe-binding-revoke`), and protected HTTP `GET /api/v1/late-decision/spiffe/status` (`8/8` `late_decision` capabilities).
  - **Explicit SPIRE limit**: the native `SpiffeWorkloadApiClient` (HTTP/2 gRPC over UDS, `workload.spiffe.io: true`, non-blocking server-streaming) is verified against an isolated in-process HTTP/2 gRPC UDS server; live OS/node attestation by a running `spire-agent` daemon requires provisioning a host SPIRE deployment.
- **Explicit limits**:
  - **Live SPIRE daemon OS attestation**: `_LD 11` mandatory hybrid (`Ed25519 + ML-DSA-65`) federated identity and the native HTTP/2 gRPC UDS Workload API client are verified against an isolated in-process UDS server; a live `spire-server`/`spire-agent` host deployment remains required for multi-host OS attestation.
  - **Direct `planning decide` out of scope**: A2/A3 wiring covers the native planner (`planning_native.rs` / `planning_rejection_feedback.rs`) and the explicit bridge into `LateDecisionRelayStore`, without altering schema 37 or Go wire compatibility for `planning decide`.
  - **Isolated deterministic witnesses**: business recipient and deputy inbox are local deterministic witnesses; no external network transport, OS power-loss crash testing, LLM campaign, or change to Lite `P1-08-Hamada-R2`.
  - **Surface authority boundary**: `superseded/*` endpoints enforce the native planner lease fence (`native-planning-fence`, without cryptographic signatures); R4 revocation and A4 metrics rely on pinned local mandatory hybrid keys (`Ed25519 + ML-DSA-65`, `local-hybrid-ed25519-ml-dsa-65`, refusing single-algorithm `Ed25519`-only or `ML-DSA-65`-only, corrupted-half, and spliced variants with zero effect) and the dedicated `.swarm/late-decision-relay.sqlite3` store. The Admin UI performs zero scope closures. Existing historical evidence rows retain their digests without receiving current authority.
