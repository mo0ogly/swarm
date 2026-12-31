# SWARM-TRUST-PQ-HYBRID-R2 — Couple obligatoire hybride `Ed25519 + ML-DSA-65` sur les ancres publiques Trust

Version anglaise : [SWARM-TRUST-PQ-HYBRID-R2.md (EN)](../../../en/plans/actions-confiance/SWARM-TRUST-PQ-HYBRID-R2.md).

## Contexte et décision

Décision corrigée du 28 décembre 2026 (`AGENTS.md`, remplaçant l’interprétation du matin `SWARM-TRUST-PQ-STRICT-R1` / PR #324) : dans tout Swarm Rust, pour chaque signature, **`Ed25519` ET `ML-DSA-65` sont obligatoires sur les mêmes octets**, avec la même séparation de domaine. Les deux composantes doivent être vérifiées avant tout effet ; toute composante absente, invalide ou portant sur des octets différents est refusée sans négociation vers un seul algorithme ni repli, tout en préservant les clés, ancrages, données et empreintes historiques sans leur conférer d’autorité courante.

Sur `origin/main` (`80a667a6`), `trust/public_evidence.rs` et `root_store/trust_evidence_runtime.rs` appliquaient encore PR #324 (`ML-DSA-65` seul, `schema_version: 3`, 1952 o / 3309 o, refus des ancres hybrides `v2`).

## Architecture cible mise en œuvre

```mermaid
flowchart LR
    P["evidence-key-prepare<br/>(2x Zeroizing 32 B seeds -> Ed25519+ML-DSA-65 1984 B)"] --> A["evidence-key-activate<br/>(refuse mono-alg, retire ancienne clé)"]
    A --> S["public-anchor<br/>(schema 2 · swarm-rust-public-evidence-v2 · 3373 B)"]
    S --> V["verify / verify_checkpoint / retain"]
    V -->|Couple Ed25519+ML-DSA-65 valide sur mêmes octets| OK["verified: true · signature_algorithm: ed25519+ml-dsa-65 · post_quantum: true"]
    V -->|Classique v1 / 32 B| R1["Refus sans effet: trust-public-anchor-prequantum-refused"]
    V -->|ML-DSA-65 seul v3 / 1952 B| R2["Refus sans effet: trust-public-anchor-mldsa-only-refused"]
    V -->|Moitié absente, altérée ou octets différents| R3["Refus sans effet: trust-public-signature-size / trust-public-signature"]
    H["Registry persisté (clés historiques 32 B / 1952 B)"] -->|Lisible + key_id préservé| NO["0 droit d'activation/signature/vérification (revoke + rotation autorisés)"]
```

## Contrats modifiés

- **`rust/crates/swarm-engine/src/trust/public_evidence.rs`** :
  - Usage exclusif de `swarm_hybrid_signature` en code de production (zéro signataire mono-algorithme `ed25519_dalek` ou `ml_dsa` hors `#[cfg(test)]`).
  - Constantes invariantes de protocole : `ALGORITHM = "ed25519+ml-dsa-65"`, `PUBLIC_KEY_BYTES = 1984` (`32 + 1952`), `SIGNATURE_BYTES = 3373` (`64 + 3309`), `DOMAIN = "swarm-rust-public-evidence-v2"`, `schema_version = 2`.
  - Les deux composantes (`Ed25519` et `ML-DSA-65`) signent et vérifient exactement la même préimage canonique préfixée par `domain: "swarm-rust-public-evidence-v2"` et `schema_version: 2`.
  - `RecordKey::HistoricalClassical` (32 B) et `RecordKey::HistoricalMlDsaOnly` (1952 B) préservent la lisibilité de `Registry` et des empreintes `key_id` sans suppression ni droit actif (`PublicKey::is_hybrid() == false`).
  - `verify_anchor`, `verify`, `verify_checkpoint`, `verify_checkpoint_event`, `PublicCheckpointRetention::retain` n’acceptent que le couple hybride `v2` complet et refusent sans effet : classique `v1` (`trust-public-anchor-prequantum-refused`), `ML-DSA-65` seul `v3` (`trust-public-anchor-mldsa-only-refused`), composante manquante/tronquée (`trust-public-signature-size`), bit altéré dans l’une ou l’autre moitié, greffe d’octets différents entre deux ancres, ou clé partielle (`trust-public-signature`), sans aucun pont depuis un checkpoint `v1` ou `v3`.
- **`rust/crates/swarm-engine/src/root_store/trust_evidence_runtime.rs`** :
  - Deux graines indépendantes de 32 octets (`Zeroizing<[[u8; 32]; 2]>`) vers `swarm_hybrid_signature::SigningKey::from_seeds`.
  - `activate()`, `anchor()` et `prune()` exigent `is_hybrid()` ; `evidence-key-revoke` et la rotation depuis une ancienne clé active (`32` B ou `1952` B) vers une clé hybride conservent les enregistrements historiques et leurs empreintes `key_id`.
- **Tests, documentation et recette** :
  - Remplacement de `tests/trust_pq_strict_r1.rs` par `tests/trust_pq_hybrid_r2.rs` et de la recette `swarm-trust-pq-strict-r1.json` par `tools/verification/recipes/swarm-trust-pq-hybrid-r2.json` (4 étapes, 8 tests).
  - Mise à jour FR/EN de `docs/architecture/BIBA-GOUVERNANCE-RUST.md`, `docs/en/BIBA-GOVERNANCE-RUST.md`, bandeau de remplacement sur `SWARM-TRUST-PQ-STRICT-R1.md` (FR/EN) et entrée `version_history.json`.

## Matrice d’exigences

| ID | Exigence | Couverture |
| --- | --- | --- |
| `TPH-01` | Émission et vérification positives du couple obligatoire `Ed25519 + ML-DSA-65` (`schema 2`, `1984` B pub, `3373` B sig, `signature_algorithm: "ed25519+ml-dsa-65"`, `post_quantum: true`, checkpoint et non-régression gouvernance) | `pq_hybrid_r2_01_*`, `new_anchors_are_mandatory_hybrid_ed25519_and_ml_dsa_65_and_say_so`, `bf25_checkpoint_event_requires_exact_independent_hybrid_prefix`, `governance_public_signatures_checkpoints_and_revocation` |
| `TPH-02` | Refus sans effet de chaque variante dégradée : classique `v1`, `ML-DSA-65` seul `v3`, moitié absente/tronquée, 1-bit flip Ed25519, 1-bit flip `ML-DSA-65`, greffe sur octets différents, forgeron mono-clé, réétiquetage/rétrogradation, domaine erroné et checkpoints `v1`/`v3` (zéro mutation de `PublicCheckpointRetention`) | `pq_hybrid_r2_01_*`, `pq_hybrid_r2_02_*`, `new_anchors_are_mandatory_hybrid_ed25519_and_ml_dsa_65_and_say_so`, `schema_and_key_shape_cannot_be_mixed_or_downgraded`, `bf25_checkpoint_event_requires_exact_independent_hybrid_prefix` |
| `TPH-03` | Conservation sans suppression des clés et empreintes `key_id` historiques (`32` B et `1952` B) dans `Registry` sans droit actif (`activate`/`anchor`/`sign` refusés ; `revoke` et rotation vers hybride autorisés) | `historical_classical_and_mldsa_only_records_stay_readable_in_registry_without_rights`, `pq_hybrid_runtime_preserves_historical_records_refuses_rights_and_rotates_to_hybrid` |
| `TPH-04` | Zéro signataire mono-algorithme en code de production dans `trust/public_evidence.rs` et `root_store/trust_evidence_runtime.rs` | Audit source et revue indépendante |

## Limites explicites

- `ml-dsa = "=0.1.2"` n’a pas fait l’objet d’un audit cryptographique indépendant tiers ; l’exigence conjointe d’`Ed25519` borne ce risque, et `ML-DSA-65` borne réciproquement une rupture d’`Ed25519` seul.
- Dans la crate partagée `swarm-hybrid-signature` (hors périmètre de ce lot), `SigningKey::from_seeds` construit une valeur temporaire `ml_dsa::Seed::from(*ml_dsa)` sur la pile.
- Les ancres mono-algorithme `v1` et `v3` archivées hors ligne ne confèrent aucun droit courant dans `public-verify` / `public-verify-checkpoint`.
- Les autres modules hors `trust/public_evidence.rs` et `root_store/trust_evidence_runtime.rs` (notamment Hamada / SPIFFE `_LD 11`) font l’objet de lots dédiés séparés.
