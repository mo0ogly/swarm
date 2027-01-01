# SWARM-ENROLLMENT-PROOF-HYBRID-V2 — Preuve défi-réponse d’enrôlement en hybride obligatoire `Ed25519 + ML-DSA-65`

Version anglaise : [SWARM-ENROLLMENT-PROOF-HYBRID-V2.md (EN)](../../../en/plans/actions-confiance/SWARM-ENROLLMENT-PROOF-HYBRID-V2.md).

## Contexte et décision

Décision corrigée du 28 décembre 2026 (`AGENTS.md`) : pour tout Swarm Rust, chaque signature exige **Ed25519 ET ML-DSA-65 sur les mêmes octets**, avec la même séparation de domaine, vérification des deux signatures avant tout effet, refus sans effet de toute composante absente, invalide ou portant sur des octets différents, sans négociation ni repli, tout en préservant les clés, données et preuves historiques.

Jusqu’ici, `swarm-enrollment-proof` (`swarm-enrollment-statement-v1`), `Journal::sign_active` et `publication::Prepared::{new_challenge, check_active}` restaient limités à Ed25519 seul (32 octets / 64 octets), même lorsque le journal d’enrôlement était ouvert en mode appairé (`Journal::open_paired`, 1984 octets).

## Flux hybride obligatoire `swarm-enrollment-statement-v2`

```mermaid
flowchart LR
    P["Prepared::new_challenge_hybrid<br/>(HybridVerifier · clé 1984 o = 32 Ed25519 + 1952 ML-DSA-65)"]
    J["Journal::sign_active_paired<br/>(exige journal open_paired + protocole v2 + clé exacte)"]
    S["sign_response_hybrid<br/>(domaine swarm-enrollment-statement-v2\\0response\\0 · 3373 o)"]
    V["HybridVerifier::verify<br/>(vérifie Ed25519 ET ML-DSA-65 sur les mêmes octets)"]
    A["Prepared::check_active_hybrid / decode_active_hybrid<br/>(type HybridStatement distinct · fenêtre session + digest)"]
    R["Refus sans effet<br/>(v1, Ed25519 seul, ML-DSA seul, 1-bit flip, greffe d'octets différents, rejeu, révoqué)"]

    P --> J --> S --> V
    V -->|Couple valide| A
    V -->|Variante dégradée| R
```

## Contrats ajoutés

- **`rust/crates/swarm-enrollment-proof`** (`Cargo.toml`, `src/lib.rs`) :
  - Ajout de la dépendance workspace `swarm-hybrid-signature`.
  - Constantes publiques `PROTOCOL_HYBRID = "swarm-enrollment-statement-v2"` et `HYBRID_DOMAIN = b"swarm-enrollment-statement-v2\0response\0"` partagées par Ed25519 et ML-DSA-65 sur les mêmes octets JSON canoniques non signés.
  - Types distincts `HybridVerifier` (impose le JSON canonique exact de l’enveloppe avant tout contrôle cryptographique), `HybridChallenge` (usage unique consommé uniquement après vérification complète des deux signatures et du décodage canonique du payload) et `HybridStatement` (constructible uniquement par `HybridVerifier::verify`, empêchant par typage de confondre un reçu classique `v1` avec un reçu hybride `v2`).
  - `sign_response_hybrid` exige `PROTOCOL_HYBRID`, le `key_id` SHA-256 de la clé publique hybride complète (1984 octets) et un nonce canonique de 32 octets.
  - Voie historique `v1` (`PROTOCOL`, `Verifier`, `Challenge`, `Statement`, `sign_response`) conservée intacte pour la lisibilité/compatibilité des preuves et tests antérieurs, sans pont vers `v2`.
- **`rust/crates/swarm-enrollment-state/src/lib.rs`** :
  - `Journal::sign_active_paired` exige un journal appairé (`self.key.len() == PUBLIC_KEY_BYTES`), une clé de signature hybride concordante, le même `project_digest` et `request.protocol == PROTOCOL_HYBRID`, puis signe `ActiveReply` via `sign_response_hybrid`. Refuse tout journal classique 32 octets (`Error::Context`), tout défi `v1` (`Error::Proof(Challenge)`) et tout enregistrement révoqué ou tête périmée (`Error::Revoked` / `Error::Head`).
- **`rust/crates/swarm-enrollment-authority`** (`src/lib.rs`, `src/publication.rs`) :
  - `decode_active_hybrid(&HybridStatement, &Expected, at)` et `Prepared::{new_challenge_hybrid, check_active_hybrid}` consomment exclusivement les types hybrides `v2`, sans négociation vers `v1`.

## Matrice d’exigences

| ID | Exigence | Couverture |
| --- | --- | --- |
| `EPH-01` | Clé hybride complète 1984 o obligatoire (`HybridVerifier::new` refuse 32 o Ed25519, 1952 o ML-DSA-65, clé faible ou malformée) | `proof_hybrid::hybrid_key_validation_rejects_classical_only_ml_dsa_only_and_malformed_keys` |
| `EPH-02` | Succès du couple valide `Ed25519 + ML-DSA-65` sur les mêmes octets, propriété des données, usage unique et concurrence multi-thread | `proof_hybrid::hybrid_round_trip_owns_data_and_rejects_replay_and_wrong_owner`, `proof_hybrid::hybrid_clones_share_consumption_with_exactly_one_concurrent_success` |
| `EPH-03` | Refus sans effet (défi non consommé) de v1, Ed25519 seul (64 o), ML-DSA seul (3309 o), 1-bit flip par moitié, greffe de moitiés sur octets différents, mauvais domaine, mauvaise clé et liaison défi erronée | `proof_hybrid::hybrid_refuses_single_algorithm_bit_flips_and_mismatched_bytes_without_spending`, `proof_hybrid::sign_response_hybrid_rejects_v1_wrong_key_and_bad_nonce` |
| `EPH-04` | Journal appairé `Journal::sign_active_paired` positif et refus de rétrogradation classique (`sign_active` sur journal appairé, `sign_active_paired` sur journal classique ou défi v1), révocation et tête périmée | `journal_hybrid_proof::paired_journal_signs_active_hybrid_response_and_refuses_downgrades_and_revocations` |
| `EPH-05` | Parcours complet `Journal::open_paired` → `sign_enrollment_paired` → `Prepared::new_challenge_hybrid` → `sign_active_paired` → `HybridVerifier::verify` → `Prepared::check_active_hybrid` + refus 1-bit flip, hors session, digest divergent et révocation | `publication_hybrid::hybrid_publication_end_to_end_verifies_valid_pair_and_refuses_degraded_and_revoked` |

## Recette portable et limites explicites

- Recette : `tools/verification/recipes/pq-enrollment-proof-hybrid-v2.json`.
- Limites : une `HybridStatement` authentifie des octets sous une clé épinglée ; elle n’établit ni la fraîcheur après une révocation ultérieure, ni le confinement OS, ni le déploiement en production. La crate `ml-dsa = "=0.1.2"` n’a pas fait l’objet d’un audit cryptographique tiers indépendant, risque borné par l’obligation simultanée d’Ed25519.
