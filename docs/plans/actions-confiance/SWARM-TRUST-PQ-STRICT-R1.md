# SWARM-TRUST-PQ-STRICT-R1 — Migration post-quantique stricte `ML-DSA-65` des ancres publiques Trust

> **Note historique (remplacé par `SWARM-TRUST-PQ-HYBRID-R2`)** : ce document conserve l’archive du lot transitoire PR #324 (`6c3e3855`), issu de l’interprétation du 28 décembre 2026 matin (`ML-DSA-65` seul). Il a été remplacé par la décision corrigée du 28 décembre 2026 (`AGENTS.md`) exigeant le couple obligatoire `Ed25519 + ML-DSA-65` sur les mêmes octets — voir [SWARM-TRUST-PQ-HYBRID-R2.md](SWARM-TRUST-PQ-HYBRID-R2.md).

Version anglaise : [SWARM-TRUST-PQ-STRICT-R1.md (EN)](../../../en/plans/actions-confiance/SWARM-TRUST-PQ-STRICT-R1.md).

## Contexte et décision

Décision post-quantique stricte du 28 décembre 2026 (`AGENTS.md`) : Swarm Rust exige une chaîne post-quantique stricte de bout en bout, sans Ed25519 ni combinaison hybride `ed25519+ml-dsa-65`, avec parcours positif qualifié, refus sans effet des chaînes classiques, hybrides ou dégradées, et conservation des preuves/empreintes historiques sans droit actuel ni suppression de clés ou données.

Sur `origin/main` (`bf7ecbf0`), le dernier résidu asymétrique pré-quantique du module Trust était `trust/public_evidence.rs` + `root_store/trust_evidence_runtime.rs`, qui générait encore des clés hybrides `ed25519+ml-dsa-65` (1984 octets, `schema_version: 2`, signature 3373 octets) et acceptait les ancres classiques Ed25519 (`schema_version: 1`).

## Architecture cible mise en œuvre

```mermaid
flowchart LR
    P["evidence-key-prepare<br/>(Zeroizing 32 B seed -> ML-DSA-65 1952 B)"] --> A["evidence-key-activate<br/>(refuse non-PQ, retire ancienne clé)"]
    A --> S["public-anchor<br/>(schema 3 · swarm-rust-public-evidence-v3 · 3309 B)"]
    S --> V["verify / verify_checkpoint / retain"]
    V -->|ML-DSA-65 schema 3 valide| OK["verified: true · signature_algorithm: ml-dsa-65 · post_quantum: true"]
    V -->|Classique v1 / 32 B| R1["Refus sans effet: trust-public-anchor-prequantum-refused"]
    V -->|Hybride v2 / 1984 B| R2["Refus sans effet: trust-public-anchor-hybrid-refused"]
    H["Registry persisté (clés historiques 32 B / 1984 B)"] -->|Lisible + key_id préservé| NO["0 droit d'activation/signature/vérification (revoke + rotation autorisés)"]
```

## Contrats modifiés

- **`rust/crates/swarm-engine/src/trust/public_evidence.rs`** :
  - Suppression complète des imports `ed25519_dalek` et `swarm_hybrid_signature` en code de production ; usage exclusif de `ml-dsa = "=0.1.2"` (`MlDsa65`, FIPS 204).
  - Constantes invariantes de protocole : `ALGORITHM = "ml-dsa-65"`, `PUBLIC_KEY_BYTES = 1952`, `SIGNATURE_BYTES = 3309`, `DOMAIN = "swarm-rust-public-evidence-v3"`, `schema_version = 3`.
  - `RecordKey::HistoricalClassical` (32 B) et `RecordKey::HistoricalHybrid` (1984 B) maintiennent la lisibilité de `Registry` et des empreintes `key_id` sans suppression ni droit actif (`PublicKey::is_post_quantum() == false`).
  - `verify_anchor`, `verify`, `verify_checkpoint`, `verify_checkpoint_event`, `PublicCheckpointRetention::retain` n’acceptent que `ML-DSA-65` schéma 3 et refusent classique (`trust-public-anchor-prequantum-refused`) et hybride (`trust-public-anchor-hybrid-refused`) sans effet.
- **`rust/crates/swarm-engine/src/root_store/trust_evidence_runtime.rs`** :
  - Suppression de `swarm_hybrid_signature::SigningKey` ; graine unique `Zeroizing<[u8; 32]>` vers `ml_dsa::SigningKey<MlDsa65>`.
  - `activate()`, `anchor()` et `prune()` exigent `is_post_quantum()` ; `evidence-key-revoke` et la rotation depuis une ancienne clé active classique/hybride vers une clé `ML-DSA-65` conservent les enregistrements historiques et leurs empreintes.
- **Documentation & recette** :
  - Mise à jour de `docs/architecture/BIBA-GOUVERNANCE-RUST.md`, `docs/en/BIBA-GOVERNANCE-RUST.md` et `version_history.json`.
  - Recette portable `tools/verification/recipes/swarm-trust-pq-strict-r1.json` (4 étapes, 8 tests).

## Matrice d’exigences

| ID | Exigence | Couverture |
| --- | --- | --- |
| `TPQ-01` | Émission et vérification positives strictes `ML-DSA-65` (`schema 3`, `1952` B pub, `3309` B sig, `signature_algorithm: "ml-dsa-65"`, `post_quantum: true`, checkpoint et détection 1-bit flip) | `pq_strict_r1_01_*`, `new_anchors_are_strict_ml_dsa_65_and_say_so`, `bf25_checkpoint_event_requires_exact_independent_pq_prefix`, `governance_public_signatures_checkpoints_and_revocation` |
| `TPQ-02` | Refus sans effet des chaînes classiques (`v1`), hybrides (`v2`), réétiquetées (`v3`), rétrogradées et des checkpoints classiques/hybrides (sans mutation de `PublicCheckpointRetention`) | `pq_strict_r1_02_*`, `schema_and_key_shape_cannot_be_mixed_or_downgraded`, `bf25_checkpoint_event_requires_exact_independent_pq_prefix` |
| `TPQ-03` | Conservation des clés/empreintes historiques (32 B et 1984 B) dans `Registry` sans suppression ni droit actif (refus `activate`/`anchor`/`sign`, révocation et rotation vers `ML-DSA-65` autorisées) | `historical_classical_and_hybrid_records_stay_readable_in_registry_without_rights`, `pq_strict_runtime_preserves_historical_records_refuses_rights_and_rotates_to_ml_dsa_65` |
| `TPQ-04` | Zéro dépendance asymétrique pré-quantique dans le code de production `trust/public_evidence.rs` et `root_store/trust_evidence_runtime.rs` | Audit source et revue indépendante |

## Limites explicites

- `ed25519-dalek` et `swarm-hybrid-signature` restent déclarés dans `rust/crates/swarm-engine/Cargo.toml` uniquement pour des modules hors périmètre de ce lot (ex. `definition_package.rs`, lots parallèles de migration), et utilisés uniquement dans les harnais de tests négatifs (`#[cfg(test)]` / `tests/trust_pq_strict_r1.rs`) pour forger des charges classiques/hybrides rejetées.
- `ml-dsa = "=0.1.2"` n’a pas fait l’objet d’un audit cryptographique indépendant tiers.
- Les ancres historiques `v1`/`v2` archivées hors ligne ne confèrent plus aucun droit courant dans `public-verify` / `public-verify-checkpoint`.
