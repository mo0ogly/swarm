# SWARM-TRUST-PQ-STRICT-R1 — Mandatory Hybrid Post-Quantum (`Ed25519 + ML-DSA-65`) for Trust Public Evidence Anchors

French version: [SWARM-TRUST-PQ-STRICT-R1.md (FR)](../../../plans/actions-confiance/SWARM-TRUST-PQ-STRICT-R1.md).

## Context and Corrected Decision (28 December 2026)

Corrected decision of 28 December 2026 (`AGENTS.md`, superseding the temporary morning interpretation): for every signature in Swarm Rust, **BOTH Ed25519 AND ML-DSA-65 are mandatory over the same bytes with the same domain separation**. Verify both signatures before any effect; refuse any missing, invalid, or mismatched-bytes component with zero single-algorithm negotiation or fallback. Preserve historical keys, anchors, data, and proofs without granting current authority.

## Implemented Architecture

```mermaid
flowchart LR
    P["evidence-key-prepare<br/>(2x Zeroizing 32 B seeds -> Ed25519+ML-DSA-65 1984 B)"] --> A["evidence-key-activate<br/>(refuse single-alg, retire prior key)"]
    A --> S["public-anchor<br/>(schema 2 · swarm-rust-public-evidence-v2 · 3373 B)"]
    S --> V["verify / verify_checkpoint / retain"]
    V -->|Valid Ed25519+ML-DSA-65 schema 2| OK["verified: true · signature_algorithm: ed25519+ml-dsa-65 · post_quantum: true"]
    V -->|Classical v1 / 32 B| R1["Zero-effect refusal: trust-public-anchor-prequantum-refused"]
    V -->|ML-DSA-65-only v3 / 1952 B / 64 or 3309 B| R2["Zero-effect refusal: trust-public-anchor-single-algorithm-refused"]
    V -->|Corrupted half or splice| R3["Zero-effect refusal: trust-public-signature"]
    H["Persisted Registry (historical 32 B / 1952 B keys)"] -->|Readable + key_id preserved| NO["0 active activation/signing/verification rights (revoke + rotate allowed)"]
```

## Modified Contracts

- **`rust/crates/swarm-engine/src/trust/public_evidence.rs`**:
  - Mandatory use of `swarm_hybrid_signature` (`Ed25519 + ML-DSA-65`, FIPS 204) over `b"swarm-rust-public-evidence-v2\0" || preimage`.
  - Protocol-invariant constants: `ALGORITHM = "ed25519+ml-dsa-65"`, `PUBLIC_KEY_BYTES = 1984`, `SIGNATURE_BYTES = 3373`, `DOMAIN = "swarm-rust-public-evidence-v2"`, `schema_version = 2`.
  - `RecordKey::HistoricalClassical` (32 B) and `RecordKey::HistoricalPostQuantumOnly` (1952 B) preserve persisted `Registry` readability and `key_id` digests without deletion or active rights (`PublicKey::is_hybrid() == false`).
  - `verify_anchor`, `verify`, `verify_checkpoint`, `verify_checkpoint_event`, and `PublicCheckpointRetention::retain` accept only mandatory hybrid schema 2 and refuse classical (`trust-public-anchor-prequantum-refused`), `ML-DSA-65`-only (`trust-public-anchor-single-algorithm-refused`), corrupted-half, and spliced (`trust-public-signature`) chains with zero effect.
- **`rust/crates/swarm-engine/src/root_store/trust_evidence_runtime.rs`**:
  - Two independent `Zeroizing<[u8; 32]>` entropy seeds deriving `swarm_hybrid_signature::SigningKey`.
  - `activate()`, `anchor()`, and `prune()` require `is_hybrid()`; `evidence-key-revoke` and rotation from a legacy active classical or `ML-DSA-65`-only key to a hybrid key preserve all historical records and `key_id` digests.
- **Documentation & recipe**:
  - Updated `docs/architecture/BIBA-GOUVERNANCE-RUST.md`, `docs/en/BIBA-GOVERNANCE-RUST.md`, and `version_history.json`.
  - Portable recipe `tools/verification/recipes/swarm-trust-pq-strict-r1.json` (4 steps, 8 tests).

## Requirement Matrix

| ID | Requirement | Coverage |
| --- | --- | --- |
| `THYB-01` | Positive mandatory hybrid `Ed25519 + ML-DSA-65` issuance & verification (`schema 2`, `1984` B pub, `3373` B sig, `signature_algorithm: "ed25519+ml-dsa-65"`, `post_quantum: true`, checkpoint, 1-bit tamper detection on each half, and cross-anchor splice refusal) | `hybrid_r1_01_*`, `new_anchors_are_mandatory_hybrid_ed25519_ml_dsa_65_and_refuse_corrupted_or_spliced_halves`, `bf25_checkpoint_event_requires_exact_independent_hybrid_prefix`, `governance_public_signatures_checkpoints_and_revocation` |
| `THYB-02` | Zero-effect refusal of classical (`v1`), `ML-DSA-65`-only (`v3`), relabelled (`v2`), downgraded anchors and single-algorithm checkpoints (leaving `PublicCheckpointRetention` unchanged) | `hybrid_r1_02_*`, `schema_and_key_shape_cannot_be_mixed_or_downgraded`, `bf25_checkpoint_event_requires_exact_independent_hybrid_prefix` |
| `THYB-03` | Historical classical (32 B) & `ML-DSA-65`-only (1952 B) `Registry` records and `key_id` digests preserved without deletion or active rights (`activate`/`anchor`/`sign` refused; `revoke` and rotation to hybrid permitted) | `historical_classical_and_pq_only_records_stay_readable_in_registry_without_rights`, `hybrid_runtime_preserves_historical_records_refuses_rights_and_rotates_to_hybrid` |

## Explicit Limits

- `ml-dsa = "=0.1.2"` has not undergone an independent third-party cryptographic audit; requiring co-signed `Ed25519` bounds that risk.
- Offline historical single-algorithm `v1`/`v3` anchors no longer confer any active verification verdict in `public-verify` / `public-verify-checkpoint`.
