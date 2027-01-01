# SWARM-ENROLLMENT-PROOF-HYBRID-V2 — Mandatory Hybrid `Ed25519 + ML-DSA-65` Enrollment Challenge Proof

French version: [SWARM-ENROLLMENT-PROOF-HYBRID-V2.md (FR)](../../../plans/actions-confiance/SWARM-ENROLLMENT-PROOF-HYBRID-V2.md).

## Context and decision

Corrected 28 December 2026 decision (`AGENTS.md`): across Swarm Rust, every signature requires **both Ed25519 AND ML-DSA-65 over the exact same bytes**, with identical domain separation, verifying both signatures before any effect, and refusing any missing, invalid, or different-bytes component without fallback or single-algorithm negotiation, while preserving historical keys, data, and proofs.

Previously, `swarm-enrollment-proof` (`swarm-enrollment-statement-v1`), `Journal::sign_active`, and `publication::Prepared::{new_challenge, check_active}` only supported classical Ed25519 (32-byte key / 64-byte signature), even when the enrollment journal itself was opened in paired mode (`Journal::open_paired`, 1984-byte hybrid key).

## Mandatory hybrid flow `swarm-enrollment-statement-v2`

```mermaid
flowchart LR
    P["Prepared::new_challenge_hybrid<br/>(HybridVerifier · 1984 B key = 32 Ed25519 + 1952 ML-DSA-65)"]
    J["Journal::sign_active_paired<br/>(requires open_paired journal + v2 protocol + exact key)"]
    S["sign_response_hybrid<br/>(domain swarm-enrollment-statement-v2\\0response\\0 · 3373 B)"]
    V["HybridVerifier::verify<br/>(verifies Ed25519 AND ML-DSA-65 over identical bytes)"]
    A["Prepared::check_active_hybrid / decode_active_hybrid<br/>(distinct HybridStatement type · session window + digest)"]
    R["Zero-effect refusal<br/>(v1, Ed25519-only, ML-DSA-only, 1-bit flip, spliced halves, replay, revoked)"]

    P --> J --> S --> V
    V -->|Valid pair| A
    V -->|Degraded variant| R
```

## Contracts added

- **`rust/crates/swarm-enrollment-proof`** (`Cargo.toml`, `src/lib.rs`):
  - Added workspace dependency `swarm-hybrid-signature`.
  - Public constants `PROTOCOL_HYBRID = "swarm-enrollment-statement-v2"` and `HYBRID_DOMAIN = b"swarm-enrollment-statement-v2\0response\0"` shared by Ed25519 and ML-DSA-65 over the exact same canonical unsigned response JSON bytes.
  - Distinct opaque types `HybridVerifier` (enforces exact canonical JSON on the response envelope before cryptographic checks), `HybridChallenge` (single-use, marked spent only after both signatures verify and payload decodes canonically), and `HybridStatement` (constructible only by `HybridVerifier::verify`, preventing classical `v1` statements from entering hybrid consumers at compile time).
  - `sign_response_hybrid` requires `PROTOCOL_HYBRID`, the SHA-256 `key_id` of the full 1984-byte hybrid public key, and a canonical 32-byte nonce.
  - Historical `v1` path (`PROTOCOL`, `Verifier`, `Challenge`, `Statement`, `sign_response`) remains preserved for existing tests and legacy proofs, with no bridge to `v2`.
- **`rust/crates/swarm-enrollment-state/src/lib.rs`**:
  - `Journal::sign_active_paired` requires a paired journal (`self.key.len() == PUBLIC_KEY_BYTES`), matching hybrid signing key, matching `project_digest`, and `request.protocol == PROTOCOL_HYBRID`, signing `ActiveReply` via `sign_response_hybrid`. Refuses classical 32-byte journals (`Error::Context`), v1 challenges (`Error::Proof(Challenge)`), and revoked or stale-head records (`Error::Revoked` / `Error::Head`).
- **`rust/crates/swarm-enrollment-authority`** (`src/lib.rs`, `src/publication.rs`):
  - `decode_active_hybrid(&HybridStatement, &Expected, at)` and `Prepared::{new_challenge_hybrid, check_active_hybrid}` accept only verified v2 hybrid types with no fallback to v1.

## Requirements matrix

| ID | Requirement | Coverage |
| --- | --- | --- |
| `EPH-01` | Full 1984-byte hybrid key required (`HybridVerifier::new` refuses 32 B Ed25519, 1952 B ML-DSA-65, weak Ed25519, or malformed keys) | `proof_hybrid::hybrid_key_validation_rejects_classical_only_ml_dsa_only_and_malformed_keys` |
| `EPH-02` | Valid `Ed25519 + ML-DSA-65` pair over identical bytes succeeds with owned data, single-use replay rejection, and concurrent single-winner semantics | `proof_hybrid::hybrid_round_trip_owns_data_and_rejects_replay_and_wrong_owner`, `proof_hybrid::hybrid_clones_share_consumption_with_exactly_one_concurrent_success` |
| `EPH-03` | Zero-effect refusal (challenge left unspent) of v1, Ed25519-only (64 B), ML-DSA-only (3309 B), 1-bit flip in either half, cross-payload spliced halves, wrong domain, wrong key, and wrong challenge binding | `proof_hybrid::hybrid_refuses_single_algorithm_bit_flips_and_mismatched_bytes_without_spending`, `proof_hybrid::sign_response_hybrid_rejects_v1_wrong_key_and_bad_nonce` |
| `EPH-04` | Paired journal `Journal::sign_active_paired` positive path and refusal of classical downgrades (`sign_active` on paired journal, `sign_active_paired` on classical journal or v1 challenge), revocation, and stale head | `journal_hybrid_proof::paired_journal_signs_active_hybrid_response_and_refuses_downgrades_and_revocations` |
| `EPH-05` | End-to-end `Journal::open_paired` -> `sign_enrollment_paired` -> `Prepared::new_challenge_hybrid` -> `sign_active_paired` -> `HybridVerifier::verify` -> `Prepared::check_active_hybrid` plus 1-bit flip, out-of-session, digest-mismatch, and revocation refusals | `publication_hybrid::hybrid_publication_end_to_end_verifies_valid_pair_and_refuses_degraded_and_revoked` |

## Portable recipe and explicit limits

- Recipe: `tools/verification/recipes/pq-enrollment-proof-hybrid-v2.json`.
- Limits: a `HybridStatement` authenticates bytes under a pinned hybrid key only; it does not establish freshness after subsequent revocations, OS confinement, or production deployment. `ml-dsa = "=0.1.2"` has not undergone an independent third-party cryptographic audit; requiring Ed25519 simultaneously bounds that exposure.
