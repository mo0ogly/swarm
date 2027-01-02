# SWARM-TRUST-PQ-STRICT-R1 — Strict Post-Quantum `ML-DSA-65` Migration for Trust Public Evidence Anchors

> **Historical note (superseded by `SWARM-TRUST-PQ-HYBRID-R2`)**: this file archives the transitional PR #324 lot (`6c3e3855`), implemented under the morning 28 December 2026 `ML-DSA-65`-only interpretation. It has been superseded by the corrected 28 December 2026 decision (`AGENTS.md`) mandating **both** `Ed25519` and `ML-DSA-65` on the exact same bytes — see [SWARM-TRUST-PQ-HYBRID-R2.md](SWARM-TRUST-PQ-HYBRID-R2.md).

French version: [SWARM-TRUST-PQ-STRICT-R1.md (FR)](../../../plans/actions-confiance/SWARM-TRUST-PQ-STRICT-R1.md).

## Context and Decision

Strict post-quantum decision of 28 December 2026 (`AGENTS.md`): Swarm Rust requires an end-to-end strict post-quantum chain with zero Ed25519 or `ed25519+ml-dsa-65` hybrid fallback, requiring a qualified positive path, zero-effect refusals of classical/hybrid/downgraded chains, and preservation of historical proofs and digests without active rights or deletion of keys/data.

On `origin/main` (`bf7ecbf0`), the sole remaining pre-quantum asymmetric residual inside `trust/` was `trust/public_evidence.rs` + `root_store/trust_evidence_runtime.rs`, which still issued hybrid `ed25519+ml-dsa-65` keys (1984 bytes, `schema_version: 2`, 3373-byte signature) and accepted classical Ed25519 anchors (`schema_version: 1`).

## Implemented Architecture

```mermaid
flowchart LR
    P["evidence-key-prepare<br/>(Zeroizing 32 B seed -> ML-DSA-65 1952 B)"] --> A["evidence-key-activate<br/>(refuse non-PQ, retire prior key)"]
    A --> S["public-anchor<br/>(schema 3 · swarm-rust-public-evidence-v3 · 3309 B)"]
    S --> V["verify / verify_checkpoint / retain"]
    V -->|Valid ML-DSA-65 schema 3| OK["verified: true · signature_algorithm: ml-dsa-65 · post_quantum: true"]
    V -->|Classical v1 / 32 B| R1["Zero-effect refusal: trust-public-anchor-prequantum-refused"]
    V -->|Hybrid v2 / 1984 B| R2["Zero-effect refusal: trust-public-anchor-hybrid-refused"]
    H["Persisted Registry (historical 32 B / 1984 B keys)"] -->|Readable + key_id preserved| NO["0 active activation/signing/verification rights (revoke + rotate allowed)"]
```

## Modified Contracts

- **`rust/crates/swarm-engine/src/trust/public_evidence.rs`**:
  - Completely removed `ed25519_dalek` and `swarm_hybrid_signature` imports from production code; exclusively uses `ml-dsa = "=0.1.2"` (`MlDsa65`, FIPS 204).
  - Protocol-invariant constants: `ALGORITHM = "ml-dsa-65"`, `PUBLIC_KEY_BYTES = 1952`, `SIGNATURE_BYTES = 3309`, `DOMAIN = "swarm-rust-public-evidence-v3"`, `schema_version = 3`.
  - `RecordKey::HistoricalClassical` (32 B) and `RecordKey::HistoricalHybrid` (1984 B) preserve persisted `Registry` readability and `key_id` digests without deletion or active rights (`PublicKey::is_post_quantum() == false`).
  - `verify_anchor`, `verify`, `verify_checkpoint`, `verify_checkpoint_event`, and `PublicCheckpointRetention::retain` accept only pure `ML-DSA-65` schema 3 and refuse classical (`trust-public-anchor-prequantum-refused`) and hybrid (`trust-public-anchor-hybrid-refused`) chains with zero effect.
- **`rust/crates/swarm-engine/src/root_store/trust_evidence_runtime.rs`**:
  - Replaced `swarm_hybrid_signature::SigningKey` with a single `Zeroizing<[u8; 32]>` seed deriving `ml_dsa::SigningKey<MlDsa65>`.
  - `activate()`, `anchor()`, and `prune()` require `is_post_quantum()`; `evidence-key-revoke` and rotation from a legacy active key to a pure `ML-DSA-65` key preserve all historical records and `key_id` digests.
- **Documentation & recipe**:
  - Updated `docs/architecture/BIBA-GOUVERNANCE-RUST.md`, `docs/en/BIBA-GOVERNANCE-RUST.md`, and `version_history.json`.
  - Portable recipe `tools/verification/recipes/swarm-trust-pq-strict-r1.json` (4 steps, 8 tests).

## Requirement Matrix

| ID | Requirement | Coverage |
| --- | --- | --- |
| `TPQ-01` | Positive strict `ML-DSA-65` issuance & verification (`schema 3`, `1952` B pub, `3309` B sig, `signature_algorithm: "ml-dsa-65"`, `post_quantum: true`, checkpoint & 1-bit tamper detection) | `pq_strict_r1_01_*`, `new_anchors_are_strict_ml_dsa_65_and_say_so`, `bf25_checkpoint_event_requires_exact_independent_pq_prefix`, `governance_public_signatures_checkpoints_and_revocation` |
| `TPQ-02` | Zero-effect refusal of classical (`v1`), hybrid (`v2`), relabelled (`v3`), downgraded anchors and classical/hybrid checkpoints (leaving `PublicCheckpointRetention` unchanged) | `pq_strict_r1_02_*`, `schema_and_key_shape_cannot_be_mixed_or_downgraded`, `bf25_checkpoint_event_requires_exact_independent_pq_prefix` |
| `TPQ-03` | Historical classical (32 B) & hybrid (1984 B) `Registry` records and `key_id` digests preserved without deletion or active rights (`activate`/`anchor`/`sign` refused; `revoke` and rotation to `ML-DSA-65` permitted) | `historical_classical_and_hybrid_records_stay_readable_in_registry_without_rights`, `pq_strict_runtime_preserves_historical_records_refuses_rights_and_rotates_to_ml_dsa_65` |
| `TPQ-04` | Zero pre-quantum asymmetric crypto imports in production `trust/public_evidence.rs` and `root_store/trust_evidence_runtime.rs` | Source audit & independent review |

## Explicit Limits

- `ed25519-dalek` and `swarm-hybrid-signature` remain in `rust/crates/swarm-engine/Cargo.toml` solely for unrelated modules outside this lot's scope (e.g., `definition_package.rs`, parallel migration lots), and are used only in negative test harnesses (`#[cfg(test)]` / `tests/trust_pq_strict_r1.rs`) to craft rejected classical/hybrid payloads.
- `ml-dsa = "=0.1.2"` has not undergone an independent third-party cryptographic audit.
- Offline historical `v1`/`v2` anchors no longer confer any active verification verdict in `public-verify` / `public-verify-checkpoint`.
