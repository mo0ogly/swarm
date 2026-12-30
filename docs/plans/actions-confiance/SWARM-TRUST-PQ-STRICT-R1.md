# SWARM-TRUST-PQ-STRICT-R1 — Post-quantique hybride obligatoire (`Ed25519 + ML-DSA-65`) des ancres publiques Trust

Version anglaise : [SWARM-TRUST-PQ-STRICT-R1.md (EN)](../../../en/plans/actions-confiance/SWARM-TRUST-PQ-STRICT-R1.md).

## Contexte et décision corrigée du 28 décembre 2026

Décision corrigée du 28 décembre 2026 (`AGENTS.md`, remplaçant l’interprétation temporaire du matin) : pour chaque signature dans Swarm Rust, **Ed25519 ET ML-DSA-65 sont obligatoires sur les mêmes octets, avec la même séparation de domaine**. Vérifier les deux signatures avant tout effet ; refuser toute composante absente, invalide ou portant sur des octets différents, sans négociation vers un seul algorithme ni repli. Conserver clés, ancrages, données et preuves historiques sans leur conférer d’autorité courante.

## Architecture mise en œuvre

```mermaid
flowchart LR
    P["evidence-key-prepare<br/>(2x Zeroizing 32 B seeds -> Ed25519+ML-DSA-65 1984 B)"] --> A["evidence-key-activate<br/>(refuse mono-algo, retire ancienne clé)"]
    A --> S["public-anchor<br/>(schema 2 · swarm-rust-public-evidence-v2 · 3373 B)"]
    S --> V["verify / verify_checkpoint / retain"]
    V -->|Ed25519 + ML-DSA-65 schema 2 valide| OK["verified: true · signature_algorithm: ed25519+ml-dsa-65 · post_quantum: true"]
    V -->|Classique v1 / 32 B| R1["Refus sans effet: trust-public-anchor-prequantum-refused"]
    V -->|ML-DSA-65 seul v3 / 1952 B / 64 ou 3309 B| R2["Refus sans effet: trust-public-anchor-single-algorithm-refused"]
    V -->|Moitié corrompue ou épissure| R3["Refus sans effet: trust-public-signature"]
    H["Registry persisté (clés historiques 32 B / 1952 B)"] -->|Lisible + key_id préservé| NO["0 droit d'activation/signature/vérification (revoke + rotation autorisés)"]
```

## Contrats modifiés

- **`rust/crates/swarm-engine/src/trust/public_evidence.rs`** :
  - Usage obligatoire de `swarm_hybrid_signature` (`Ed25519 + ML-DSA-65`, FIPS 204) sur `b"swarm-rust-public-evidence-v2\0" || preimage`.
  - Constantes invariantes de protocole : `ALGORITHM = "ed25519+ml-dsa-65"`, `PUBLIC_KEY_BYTES = 1984`, `SIGNATURE_BYTES = 3373`, `DOMAIN = "swarm-rust-public-evidence-v2"`, `schema_version = 2`.
  - `RecordKey::HistoricalClassical` (32 B) et `RecordKey::HistoricalPostQuantumOnly` (1952 B) maintiennent la lisibilité de `Registry` et des empreintes `key_id` sans suppression ni droit actif (`PublicKey::is_hybrid() == false`).
  - `verify_anchor`, `verify`, `verify_checkpoint`, `verify_checkpoint_event`, `PublicCheckpointRetention::retain` n’acceptent que le couple hybride schéma 2 et refusent classique (`trust-public-anchor-prequantum-refused`), `ML-DSA-65` seul (`trust-public-anchor-single-algorithm-refused`), moitié corrompue et épissure (`trust-public-signature`) sans effet.
- **`rust/crates/swarm-engine/src/root_store/trust_evidence_runtime.rs`** :
  - Deux graines système indépendantes `Zeroizing<[u8; 32]>` vers `swarm_hybrid_signature::SigningKey`.
  - `activate()`, `anchor()` et `prune()` exigent `is_hybrid()` ; `evidence-key-revoke` et la rotation depuis une ancienne clé active classique ou `ML-DSA-65` seul vers une clé hybride conservent les enregistrements historiques et leurs empreintes.
- **Documentation & recette** :
  - Mise à jour de `docs/architecture/BIBA-GOUVERNANCE-RUST.md`, `docs/en/BIBA-GOVERNANCE-RUST.md` et `version_history.json`.
  - Recette portable `tools/verification/recipes/swarm-trust-pq-strict-r1.json` (4 étapes, 8 tests).

## Matrice d’exigences

| ID | Exigence | Couverture |
| --- | --- | --- |
| `THYB-01` | Émission et vérification positives hybrides obligatoires `Ed25519 + ML-DSA-65` (`schema 2`, `1984` B pub, `3373` B sig, `signature_algorithm: "ed25519+ml-dsa-65"`, `post_quantum: true`, checkpoint et détection 1-bit flip sur chaque moitié + épissure inter-ancres) | `hybrid_r1_01_*`, `new_anchors_are_mandatory_hybrid_ed25519_ml_dsa_65_and_refuse_corrupted_or_spliced_halves`, `bf25_checkpoint_event_requires_exact_independent_hybrid_prefix`, `governance_public_signatures_checkpoints_and_revocation` |
| `THYB-02` | Refus sans effet des chaînes classiques (`v1`), `ML-DSA-65` seul (`v3`), réétiquetées (`v2`), rétrogradées et des checkpoints mono-algorithme (sans mutation de `PublicCheckpointRetention`) | `hybrid_r1_02_*`, `schema_and_key_shape_cannot_be_mixed_or_downgraded`, `bf25_checkpoint_event_requires_exact_independent_hybrid_prefix` |
| `THYB-03` | Conservation des clés/empreintes historiques (32 B et 1952 B) dans `Registry` sans suppression ni droit actif (refus `activate`/`anchor`/`sign`, révocation et rotation vers hybride autorisées) | `historical_classical_and_pq_only_records_stay_readable_in_registry_without_rights`, `hybrid_runtime_preserves_historical_records_refuses_rights_and_rotates_to_hybrid` |

## Limites explicites

- `ml-dsa = "=0.1.2"` n’a pas fait l’objet d’un audit cryptographique indépendant tiers ; la co-signature obligatoire `Ed25519` borne ce risque.
- Les ancres historiques mono-algorithme `v1`/`v3` archivées hors ligne ne confèrent plus aucun droit courant dans `public-verify` / `public-verify-checkpoint`.
