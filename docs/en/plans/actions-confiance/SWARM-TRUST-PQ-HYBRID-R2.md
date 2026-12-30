# SWARM-TRUST-PQ-HYBRID-R2 — Mandatory Hybrid `Ed25519 + ML-DSA-65` Pair for Trust Public Evidence Anchors

French version: [SWARM-TRUST-PQ-HYBRID-R2.md (FR)](../../../plans/actions-confiance/SWARM-TRUST-PQ-HYBRID-R2.md).

## Context and Decision

Corrected 28 December 2026 decision (`AGENTS.md`, superseding the morning `ML-DSA-65`-only interpretation in `SWARM-TRUST-PQ-STRICT-R1` / PR #324): across Swarm Rust, every signature requires **both** `Ed25519` and `ML-DSA-65` over the exact same bytes with the same domain separation. Both components must verify before any effect; any missing, invalid, or different-bytes component must refuse with zero fallback or single-algorithm negotiation, while preserving historical keys, anchors, data, and digests without granting active authority.

On `origin/main` (`80a667a6`), `trust/public_evidence.rs` and `root_store/trust_evidence_runtime.rs` still carried PR #324 (`ML-DSA-65` only, `schema_version: 3`, 1952 B / 3309 B, refusing `v2` hybrid anchors).

## Implemented Architecture

```mermaid
flowchart LR
    P["evidence-key-prepare<br/>(2x Zeroizing 32 B seeds -> Ed25519+ML-DSA-65 1984 B)"] --> A["evidence-key-activate<br/>(refuse single-alg, retire prior key)"]
    A --> S["public-anchor<br/>(schema 2 · swarm-rust-public-evidence-v2 · 3373 B)"]
    S --> V["verify / verify_checkpoint / retain"]
    V -->|Valid Ed25519+ML-DSA-65 pair on same bytes| OK["verified: true · signature_algorithm: ed25519+ml-dsa-65 · post_quantum: true"]
    V -->|Classical v1 / 32 B| R1["Zero-effect refusal: trust-public-anchor-prequantum-refused"]
    V -->|ML-DSA-65-only v3 / 1952 B| R2["Zero-effect refusal: trust-public-anchor-mldsa-only-refused"]
    V -->|Missing, tampered, or different-bytes half| R3["Zero-effect refusal: trust-public-signature-size / trust-public-signature"]
    H["Persisted Registry (historical 32 B / 1952 B keys)"] -->|Readable + key_id preserved| NO["0 active activation/signing/verification rights (revoke + rotate allowed)"]
```

## Modified Contracts

- **`rust/crates/swarm-engine/src/trust/public_evidence.rs`**:
  - Exclusively uses `swarm_hybrid_signature` in production code (zero standalone `ed25519_dalek` or `ml_dsa` signers outside `#[cfg(test)]`).
  - Protocol-invariant constants: `ALGORITHM = "ed25519+ml-dsa-65"`, `PUBLIC_KEY_BYTES = 1984` (`32 + 1952`), `SIGNATURE_BYTES = 3373` (`64 + 3309`), `DOMAIN = "swarm-rust-public-evidence-v2"`, `schema_version = 2`.
  - Both components (`Ed25519` and `ML-DSA-65`) sign and verify the exact same canonical preimage prefixed by `domain: "swarm-rust-public-evidence-v2"` and `schema_version: 2`.
  - `RecordKey::HistoricalClassical` (32 B) and `RecordKey::HistoricalMlDsaOnly` (1952 B) preserve persisted `Registry` readability and `key_id` digests without deletion or active rights (`PublicKey::is_hybrid() == false`).
  - `verify_anchor`, `verify`, `verify_checkpoint`, `verify_checkpoint_event`, and `PublicCheckpointRetention::retain` accept only complete `v2` hybrid pairs and refuse with zero effect: classical `v1` (`trust-public-anchor-prequantum-refused`), `ML-DSA-65`-only `v3` (`trust-public-anchor-mldsa-only-refused`), missing/truncated component (`trust-public-signature-size`), 1-bit flip in either half, cross-message different-bytes splice, or single-half key forgery (`trust-public-signature`), with no single-algorithm bridge from `v1` or `v3` checkpoints.
- **`rust/crates/swarm-engine/src/root_store/trust_evidence_runtime.rs`**:
  - Draws two independent 32-byte seeds (`Zeroizing<[[u8; 32]; 2]>`) into `swarm_hybrid_signature::SigningKey::from_seeds`.
  - `activate()`, `anchor()`, and `prune()` require `is_hybrid()`; `evidence-key-revoke` and rotation from a legacy active key (`32` B or `1952` B) to a mandatory hybrid key preserve all historical records and `key_id` digests.
- **Tests, documentation, and recipe**:
  - Replaced `tests/trust_pq_strict_r1.rs` with `tests/trust_pq_hybrid_r2.rs` and `swarm-trust-pq-strict-r1.json` with `tools/verification/recipes/swarm-trust-pq-hybrid-r2.json` (4 steps, 8 tests).
  - Updated FR/EN `docs/architecture/BIBA-GOUVERNANCE-RUST.md`, `docs/en/BIBA-GOVERNANCE-RUST.md`, added supersession callout to `SWARM-TRUST-PQ-STRICT-R1.md` (FR/EN), and prepended `version_history.json` entry.

## Requirement Matrix

| ID | Requirement | Coverage |
| --- | --- | --- |
| `TPH-01` | Positive mandatory hybrid `Ed25519 + ML-DSA-65` issuance & verification (`schema 2`, `1984` B pub, `3373` B sig, `signature_algorithm: "ed25519+ml-dsa-65"`, `post_quantum: true`, checkpoint & governance non-regression) | `pq_hybrid_r2_01_*`, `new_anchors_are_mandatory_hybrid_ed25519_and_ml_dsa_65_and_say_so`, `bf25_checkpoint_event_requires_exact_independent_hybrid_prefix`, `governance_public_signatures_checkpoints_and_revocation` |
| `TPH-02` | Zero-effect refusal of every degraded variant: classical `v1`, `ML-DSA-65`-only `v3`, missing/truncated half, Ed25519 1-bit flip, `ML-DSA-65` 1-bit flip, different-bytes cross-message splice, single-half forger, relabelling/downgrade, wrong domain, and `v1`/`v3` checkpoints (leaving `PublicCheckpointRetention` unchanged) | `pq_hybrid_r2_01_*`, `pq_hybrid_r2_02_*`, `new_anchors_are_mandatory_hybrid_ed25519_and_ml_dsa_65_and_say_so`, `schema_and_key_shape_cannot_be_mixed_or_downgraded`, `bf25_checkpoint_event_requires_exact_independent_hybrid_prefix` |
| `TPH-03` | Historical classical (`32` B) & `ML-DSA-65`-only (`1952` B) `Registry` records and `key_id` digests preserved without deletion or active rights (`activate`/`anchor`/`sign` refused; `revoke` and rotation to hybrid permitted) | `historical_classical_and_mldsa_only_records_stay_readable_in_registry_without_rights`, `pq_hybrid_runtime_preserves_historical_records_refuses_rights_and_rotates_to_hybrid` |
| `TPH-04` | Zero standalone single-algorithm signer imports in production `trust/public_evidence.rs` and `root_store/trust_evidence_runtime.rs` | Source audit & independent review |

## Explicit Limits

- `ml-dsa = "=0.1.2"` has not undergone an independent third-party cryptographic audit; mandating `Ed25519` alongside it bounds that risk, while `ML-DSA-65` bounds a break of `Ed25519` alone.
- In the shared `swarm-hybrid-signature` crate (outside this lot's scope), `SigningKey::from_seeds` builds a temporary stack `ml_dsa::Seed::from(*ml_dsa)`.
- Offline historical single-algorithm `v1` and `v3` anchors confer no active verification verdict in `public-verify` / `public-verify-checkpoint`.
- Other modules outside `trust/public_evidence.rs` and `root_store/trust_evidence_runtime.rs` (including Hamada / SPIFFE `_LD 11`) are tracked in separate dedicated lots.
