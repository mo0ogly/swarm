# H05-Geoffrey-Swarm-R4 — Raccord transactionnel `I_COMMIT` sur les 5 familles hors-HTTP (`agent.create`, `tool.invoke`, `memory.read/summarize/transmit`)

Version anglaise : [H05-GEOFFREY-SWARM-R4.md (EN)](../../../en/plans/actions-confiance/H05-GEOFFREY-SWARM-R4.md).

## Contexte et objectif

Les lots précédents **H05-Geoffrey-Swarm-R1/R2/R3** ont raccordé et exposé en CLI le point d’engagement `I_COMMIT` (`docs/diagrams/identity-authority-fr.mmd`, lignes 32–33) pour la famille `effect.execute` (pont HTTP loopback). Sur `origin/main` (`b3517ca0`), les modules purs `agent_identity_kernel.rs` (IA2.2) et `memory_usage_decision.rs` (M25+IA2.2) couvraient les 5 autres familles (`agent.create`, `tool.invoke`, `memory.read`, `memory.summarize`, `memory.transmit`) mais ne disposaient encore d’aucun consommateur transactionnel `RootStore` ni d’aucune surface CLI produit.

**H05-Geoffrey-Swarm-R4** réalise ce raccord transactionnel `I_COMMIT` de bout en bout, dans le strict respect de la décision **post-quantique stricte** du 28 décembre 2026 (aucune dépendance asymétrique pré-quantique, aucun repli classique ou hybride).

## Arbitrage d’architecture (2 voies comparées)

- **Voie 1 (fusion dans `trust-actions.json`)** : étendre `trust::state::State` pour stocker `agent_identity_kernel::Snapshot`. Écartée : couple le schéma filaire Trust existant et rompt la séparation IA2.2 entre données de snapshot et autorité protégée.
- **Voie 2 retenue (fichiers frères séparés sous `reserve_trust(exclusive)`)** :
  - `.swarm/agent-identity-snapshot.json` (`Snapshot`, `deny_unknown_fields`) et `.swarm/agent-identity-authority.json` (`PersistedIdentityAuthority` portant `snapshot_digest`, `snapshot_revision`, `trust_revision`, `scope`, `roots`, `deny_unknown_fields`).
  - Toute modification ou importation isolée du snapshot échoue immédiatement (`agent-identity-snapshot-changed`) ; tout `config-apply` Trust incrémentant `st.revision` invalide l’autorité périmée (`agent-identity-authority-unavailable`).
  - Les consommateurs `with_identity_operation_admission` et `with_memory_usage_admission` maintiennent `reserve_trust(false)` pendant le contrôle complet au dernier usage **et** l’exécution synchrone du `sink`, excluant les révocations concurrentes (`revoke_identity_grant`, `revoke_identity_instance`) tout en permettant à une tâche indépendante autorisée C de progresser en parallèle.

```mermaid
sequenceDiagram
    participant Admin as Admin I3/admin
    participant Root as RootStore (.swarm/ + trust-actions.lock)
    participant B as Tâche B (retirée)
    participant C as Tâche C (indépendante)

    Admin->>Root: apply_identity_authority (reserve_trust(true))
    Root-->>Admin: snapshot.json + authority.json (rev 1)

    par Verrou partagé sur C
        C->>Root: with_identity_operation_admission (agent.create)
        Note over Root,C: reserve_trust(false) maintenu pendant évaluation IA2.2 + sink C
    and Révocation concurrente de B
        Admin->>Root: revoke_identity_grant(grant-b) (reserve_trust(true) attend fin sink C)
    end
    C-->>Root: sink C terminé → libération reserve_trust(false)
    Root-->>Admin: snapshot rev 2 publié atomiquement (historique conservé)

    B->>Root: with_identity_operation_admission (agent.create / tool.invoke / memory.*)
    Root-->>B: Refus agent-identity-grant-inactive (0 appel sink)
    C->>Root: with_identity_operation_admission (tool.invoke / memory.transmit, rev 2)
    Root-->>C: Admis (C aboutit pendant que B reste bloqué)
```

## Contrats modifiés

- **`rust/crates/swarm-engine/src/root_store/identity_commit.rs`** (réexporté via `root_store.rs` et `swarm-engine/src/lib.rs`) :
  - Types : `IdentityAuthorityReceipt`, `IdentityOperationAdmission`, `MemoryUsageAdmission`, `IdentityCommitError<T>` (implémentant `Display`, `Debug`, `std::error::Error`, `code()`, `safe_code_chain()`, `is_trust_authorization_refusal()`).
  - Méthodes `RootStore` : `apply_identity_authority`, `revoke_identity_grant`, `revoke_identity_instance`, `with_identity_operation_admission`, `with_memory_usage_admission`.
  - Ordre de contrôle sous verrou : instance physique `RootStore::instance()` → authentification Trust `Source::Local(token)` **avant** toute comparaison de révision → liaison `actor.subject == caller_actor.principal.id` → révision Trust attendue → contrôle de cohérence `snapshot.revision` + `snapshot_digest` (avant toute révision attendue ou transition/révocation, empêchant le blanchiment d’un snapshot altéré) → exclusion explicite de `effect.execute` (`identity-commit-operation-unsupported`, réservé à `TrustLoopbackEffectBridge`) → évaluation IA2.2 / M25+IA2.2 (et réutilisation optionnelle de `Decision` / `MemoryUsageDecision`) → exécution synchrone `sink`.
  - Validation initiale des enregistrements (`validate_agent_identity_snapshot`) lors du premier `apply_identity_authority` et refus de `revoke_identity_grant` / `revoke_identity_instance` sur `trust_revision` périmée (`agent-identity-authority-unavailable`) sans jamais re-tamponner silencieusement la révision Trust.
  - `#[serde(deny_unknown_fields)]` sur `Snapshot`, `Actor`, `Grant`, `Instance`, `Request`, `Decision`, `Principal`, `Scope` et `Permission`.
- **`rust/crates/swarm-cli/src/identity_commit.rs` et `rust/crates/swarm-cli/src/lib.rs`** :
  - Nouvelle sous-commande Linux : `swarm-rust trust identity-commit apply|revoke-grant|revoke-instance|admit --root RACINE --input FICHIER|- [--json]`.
  - Décodage JSON strict (`deny_unknown_fields`) **avant** ouverture Root (rejet des champs libres `"reason"`, `EXIT:2`, `trust_mutated: false`).
  - Jeton bearer lu uniquement depuis `SWARM_TRUST_TOKEN` (`Zeroizing<String>`).
  - Préservation des observations sur panne de sortie/flush (`Error::OutputAfterOutcome`, `ENOSPC` → `"storage_unavailable"`), traversée wrapper-safe (`error.typed_causes()`), marqueurs structurés en `--json` et en texte, alignement `HELP_FR`/`HELP_EN`.
- **Tests & recette** :
  - 3 tests moteur d’intégration dans `rust/crates/swarm-engine/tests/h05_geoffrey_swarm_r4_icommit.rs` + 1 test moteur M25+IA2.2 dans `rust/crates/swarm-engine/src/root_store/identity_commit.rs` (`root_store::identity_commit::tests`).
  - 1 test unitaire CLI dans `rust/crates/swarm-cli/src/identity_commit.rs` (`helpers_traverse_wrapped_cli_errors_without_dropping_observation`, incluant `IdentityCommitError::RefusedWithCleanup`).
  - 3 tests E2E binaire réel + pannes de sortie dans `rust/crates/swarm-cli/tests/h05_geoffrey_swarm_r4_cli.rs`.
  - Recette portable `tools/verification/recipes/h05-geoffrey-swarm-r4.json` (5 étapes, 13 tests incluant la non-régression H05-R3).

## Matrice d’exigences

| ID | Exigence | Couverture vérifiée |
| --- | --- | --- |
| `H05-R4-01` | Justification libre (`"reason"`) rejetée avant ouverture Root ; authentification avant sonde de révision ; usurpation de principal refusée | `h05_r4_01_*`, `h05_r4_cli_02_*` |
| `H05-R4-02` | Admission `I_COMMIT` au dernier usage pour les 5 familles (`agent.create`, `tool.invoke`, `memory.read`, `memory.summarize`, `memory.transmit`) + persistance après réouverture + refus sur snapshot altéré ou révision Trust périmée | `h05_r4_01_*`, `h05_r4_cli_01_*` |
| `H05-R4-03` | Révocation concurrente de grant ou d’instance sous `reserve_trust(true)` sérialisée avec `reserve_trust(false)` : B bloqué à 0 exécution sink pendant que C aboutit ; historique conservé | `h05_r4_02_*`, `h05_r4_cli_01_*` |
| `H05-R4-04` | Pipeline complet M25+IA2.2 (`with_memory_usage_admission`) : refus sans verdict partiel après révocation destinataire/demandeur pendant qu’une cible indépendante C aboutit | `h05_r4_03_*` |
| `H05-R4-05` | Conservation d’observation sur panne sortie/flush (`BrokenPipe` / `ENOSPC`), marqueurs texte structurés, traversée wrapper-safe et zéro dépendance asymétrique pré-quantique | `h05_r4_cli_03_*`, `identity_commit::tests::*`, audit source |

## Limites explicites

- En cas de panne d’écriture entre `.swarm/agent-identity-snapshot.json` et `.swarm/agent-identity-authority.json` lors d’un premier `apply` (`trust_publication: "identity-snapshot-recorded"`), la racine échoue fermé (`identity-commit-authority-incomplete`) : l’opérateur doit inspecter/restaurer le couple cohérent ou retirer le fichier orphelin avant de relancer `apply` avec la révision Trust courante.
- Les limites de taille `MAX_IDENTITY_SNAPSHOT` (8 Mio) et `MAX_IDENTITY_AUTHORITY` (1 Mio) sont des bornes techniques de représentation JSON, distinctes de toute politique métier opérateur.
- Le verrou partagé `reserve_trust(false)` n’est pas une transaction distribuée inter-hôtes et n’offre pas de confinement OS contre un écrivain malveillant sous le même UID.
- La migration post-quantique stricte des ancres `trust/public_evidence.rs` (`ML-DSA-65` pur sans `Ed25519`/hybride) est traitée dans un lot séparé dédié (`SWARM-TRUST-PQ-STRICT-R1`).
- Le banc expérimental Swarm-Lite (`H05-Geoffrey-Lite-R1`) reste strictement distinct.
