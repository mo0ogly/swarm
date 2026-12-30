# APEX — `SWARM-APEX-HAMADA-R1` : décision tardive, preuve et relais (lots A1–A4)

25 décembre 2026 · [English](../../en/plans/actions-confiance/SWARM-APEX-HAMADA-R1.md) · [Méthode APEX](../../../.claude/skills/apex/SKILL.md)

## 1. Contexte et arbitrage Swarm 00

Suite à l'arbitrage documentaire rendu par Swarm 00 le 23 décembre 2026 à 23 h 09
(fiche Obsidian `APEX Swarm — Décision tardive, preuve et relais — Hamada R1`),
le scénario cible traite une proposition de clôture produite avant un relais de
mandat qui arrive deux fois après le relais avec une pièce justificative nouvelle :

- l'ancien titulaire a perdu le droit de clore ;
- le refus de clôture doit être conservé durablement sans effet métier indu ;
- la pièce nouvelle doit être conservée en un seul exemplaire logique, consultable
  par le seul suppléant habilité, avec preuve de remise distincte de la clôture et
  de l'acquittement interne ;
- deux mesures observables sur fenêtre commune doivent distinguer taux indéfini,
  rejeux, conflits, remises sans reçu et anomalies d'horloge.

Le scénario expérimental Lite `P1-08-Hamada-R2` reste distinct et différé.

## 2. Comparaison d'architecture (APEX)

| Critère | Voie A : muter `Work` / `PlanningRequest` et SQLite v37 (`recorded_command.rs`) | Voie B (retenue) : module cohésif `late_decision_relay` + base SQLite dédiée + pont `observe_work_planning_fence` |
| --- | --- | --- |
| Exactitude et séparation | Une transaction de clôture annulée (`rollback`) efface le refus ; mélanger la trace de refus au même chemin contredit A3. | Trace de refus et remise au suppléant persistées dans un magasin SQLite dédié hors transaction de clôture annulée. |
| Identité locale (A1) | `planning_decision::fence` compare un titulaire auto-déclaré ; modifier son filaire casserait la parité Go et les tests existants. | Identité locale épinglée post-quantique stricte (`swarm-identity-contract` + signatures `ML-DSA-65` FIPS 204 uniquement, zéro `Ed25519` ni hybride `ed25519+ml-dsa-65` + SHA3-512), avec pont explicite `observe_work_planning_fence` sur `planning_decision::fence` et fédération SPIFFE `_LD 11` également strictement `ML-DSA-65`. |
| Compatibilité | Risque de collision avec `EngineSettings` v57, `A52`, `RECORDED_COMMAND_SCHEMA_VERSION = 37` et les travaux concurrents. | Zéro modification de `EngineSettings` v57, du schéma SQLite 37 ou des lots actifs `A52`/`MAST`/`PQ`. |
| Politiques opérateur | Risque d'introduire des délais/fenêtres implicites dans le moteur. | Aucun délai, tentative ou plafond caché : clés, mandats, horodatages et bornes de fenêtre sont fournis explicitement. |

## 3. Matrice exigences / preuves (A1–A4)

| Lot | Exigence | Contrat implémenté (`swarm-engine::late_decision_relay`) | Test nommé (`hamada_r1_late_decision_relay.rs`) |
| --- | --- | --- | --- |
| **A1** | Identité locale post-quantique stricte (`ML-DSA-65`) et séparation intégrité / auteur / fraîcheur / droit de clôture (refus sans effet de toute chaîne classique, hybride `ed25519+ml-dsa-65` ou dégradée) | `LocalPrincipalIdentity`, `LocalIdentityRegistry`, `SignedDecisionProposal` (`ML-DSA-65` FIPS 204 + `SHA3-512`, `AUTH_SCHEME_LOCAL_PQ = "local-ml-dsa-65-strict"`), `RefusalReason::PreQuantumOrHybridRefused`, contrôle strict `evaluated_at < expires_at` et contrôle de mandat courant (`holder`, `generation`, `scope_revision`, `can_close`). | `hamada_a1_local_identity_digest_signature_freshness_and_authority_separation`, `hamada_strict_pq_refuses_classical_hybrid_and_degraded_chains_without_effect` |
| **A2** | Témoin valide, rejeu accepté, refus conservé durablement après relais, répétition identique (`ReplayRefused`), conflit sur ID enregistré (`Conflict`), effet destinataire séparé | `LateDecisionRelayStore::submit_proposal`, `BusinessRecipient` (invoqué uniquement sur clôture autorisée initiale), persistance SQLite vérifiée après fermeture/réouverture, pont réel `observe_work_planning_fence` sur `planning_decision::fence`. | `hamada_a2_valid_control_accepted_replay_durable_refusal_replay_and_conflicts`, `hamada_a2_real_work_planning_fence_bridge_refuses_stale_holder_without_mutating_work` |
| **A3** | Trace de refus distincte, conservation unique, lecture restreinte au seul suppléant habilité, acquittement interne ≠ reçu, interruption `Unknown` puis réconciliation/reprise | `evidence_pieces`, `evidence_read_audit`, `record_internal_ack`, `read_evidence_piece` (requête signée `ML-DSA-65`), `reconcile_or_resume_handover` + `DeputyInboxWitness`, `SignedDeputyReceipt` (`ML-DSA-65`). | `hamada_a3_handover_access_control_internal_ack_interruption_reconcile_and_resume` |
| **A4** | Deux mesures sur fenêtre commune `[window_start, window_end)` : taux périmé (`None` si 0 évaluée), compteurs séparés, délai transfert → premier reçu vérifié, remises sans reçu à part, anomalies d'horloge | `LateDecisionRelayStore::compute_window_metrics`, `StaleProposalMetrics`, `RelayReceiptMetrics`, `UnreceiptedHandover`, `ClockAnomalyHandover`. | `hamada_a4_window_metrics_undefined_ratio_distinct_counts_unreceipted_and_clock_anomalies`, `hamada_review_regressions_deputy_isolation_outsider_nonstale_subms_skew_and_safe_open` |
| **R4 (`P1-08-Hamada-R4`)** | Deux livraisons identiques d'un ordre de révocation signé → 1 seule transition de génération, 2 accusés portant la même décision (`is_duplicate = false` puis `true`), 0 effet tardif ; contre-exemple : même `order_id` avec `policy_version` différente → conflit explicite sans mutation ; autorité non habilitée refusée sans réservation d'`order_id` | `RevocationOrderEnvelope`, `SignedRevocationOrder` (`ML-DSA-65`), `grant_revocation_authority`, `revoke_revocation_authority`, `apply_revocation_order`, `RevocationOutcome::{Applied, Duplicate, PolicyVersionConflict, PayloadConflict}`, `revocation_orders`, `revocation_acknowledgements`, `revocation_conflicts`, migration additive SQLite dédiée v1 → v2. | `hamada_r4_revocation_order_duplicate_policy_conflict_authority_and_late_proposal` |
| **A2/A3 (raccord natif)** | Consommateur réel dans `planning_native.rs` / `planning_rejection_feedback.rs` : refus après changement de titulaire/génération conservé durablement sans muter `Work` (table auxiliaire `native_planning_superseded_refusals` + 1 artefact immuable `.swarm/planning-superseded-refusal-{sha256}.json`), réconciliation sans `planning-rejection-feedback-missing`, lecture restreinte au seul suppléant actif via `observe_work_planning_fence`, remise `handoff` idempotente lisible par `read_planning_report`, pont direct vers `LateDecisionRelayStore`, et maintien du refus sur les reçus legacy sans retour | `PreparedFeedback::SupersededOwner`, `native_planning_superseded_refusals`, `RootStore::read_superseded_planning_refusal`, `RootStore::deliver_superseded_refusal_handoff`, `RootStore::bridge_superseded_planning_refusal_to_relay`, `SupersededPlanningRefusalRecord`, `SupersededPlanningRefusalRead`. | `hamada_a2_a3_native_wiring.rs` (5 tests nommés, recette `swarm-apex-hamada-a2-a3.json`) |
| **Lot 4 (CLI + HTTP + Admin)** | Exposition opérateur complète sans modifier `Cargo.toml`, SQLite v37 ni `EngineSettings` v57 : 9 sous-commandes CLI `swarm-rust late-decision`, 7 routes HTTP protégées `/api/v1/late-decision/*` (dont `200 OK` sur doublon R4 et `409 Conflict` JSON structuré sur conflit de version de politique ou de contenu), ouverture strictement lecture seule du relais sans création de fichier si absent, refus des liens symboliques, et carte Admin native FR/EN (`web/native-late-decision.js`, `stale_ratio == null` rendu `Indéfini` / `Undefined`, jamais `0 %`) | `RootStore::list_superseded_planning_refusals`, `RootStore::open_late_decision_relay`, `LateDecisionRelayStore::{open_readonly, close}`, `PinnedPrincipalKeyWire`, `SignedRevocationOrderWire`, `build_registry_from_wire`, `swarm-cli::late_decision`, `swarm-web::service::late_decision`, `web/native-late-decision.js`. | `hamada_r1_cli.rs` (4 tests), `hamada_r1_http.rs` (4 tests), `native_late_decision_ui_test.cjs` + `i18n_test.cjs` (recette `swarm-apex-hamada-surface.json`) |
| **`_LD 12` Lot D1 (voie directe `planning.decide`, schéma 38)** | Conservation durable des refus tardifs post-relais sur la voie directe `planning.decide` (`fence.is_none()`, post-relais strict `scope.generation > 0 && (generation != req.generation || holder != req.holder)` sur `stale_lease` / `revision_conflict`) : évolution additive du schéma `state.db` `37 → 38` (`direct_planning_superseded_refusals` + `direct_planning_superseded_refusal_events`, compatibilité lecture seule v37 + migration atomique sérialisée en `IMMEDIATE` à l’ouverture en écriture), artefact immuable `.swarm/planning-direct-refusal-{sha3_512}.json` borné par `planning_report_limit`, refus primaire conservé et 0 mutation `Work`, suivi `recorded` / `replay_refused` / `payload_conflict` sans écraser la 1re pièce, lecture/remise protégées par `observe_work_planning_fence` avant lecture disque, et pont post-quantique strict `ML-DSA-65` vers `LateDecisionRelayStore` | `RECORDED_COMMAND_SCHEMA_VERSION = 38`, `LEGACY_RECORDED_COMMAND_SCHEMA_VERSION = 37`, `upgrade_37_to_38.sql`, `initial_schema_38.sql`, `RootStore::list_direct_planning_superseded_refusals`, `RootStore::list_direct_planning_superseded_refusal_events`, `RootStore::read_direct_superseded_planning_refusal`, `RootStore::deliver_direct_superseded_refusal_handoff`, `RootStore::bridge_direct_superseded_planning_refusal_to_relay`. | `hamada_direct_planning_decide.rs` (7 tests nommés, recette `swarm-apex-hamada-direct-decide.json`) |

## 4. Flux d'exécution et états de remise

```mermaid
flowchart LR
    P["Proposition signée (ML-DSA-65 strict + SHA3-512)"] --> R{"Déjà évaluée ?"}
    R -- "Même ID + mêmes octets (acceptée)" --> RA["ReplayAccepted (0 clôture)"]
    R -- "Même ID + mêmes octets (refusée)" --> RR["ReplayRefused (0 clôture, même piece_id)"]
    R -- "Même ID + octets modifiés" --> CF["Conflict (verdict conservé, 0 mutation)"]
    R -- "Nouvelle" --> A1["A1 : digest + signature locale + fraîcheur + mandat courant"]
    A1 -- "Valide" --> AC["BusinessRecipient.apply_scope_closure() → Accepted"]
    A1 -- "Refusée (périmée post-relais + pièce)" --> PR["Refused + 1 pièce logique (Preserved)"]
    PR --> ACK["record_internal_ack (ne vaut pas reçu)"]
    PR --> RD["read_evidence_piece (seul suppléant habilité)"]
    PR --> HD["reconcile_or_resume_handover"]
    HD -- "Interruption" --> UNK["Unknown (durable après réouverture)"]
    UNK -- "Reçu trouvé chez suppléant" --> REC["ReceiptVerified (0 doublon)"]
    UNK -- "Absent chez suppléant" --> RES["Reprise unique → ReceiptVerified (0 perte)"]
```

## 5. Recettes permanentes et limites explicites

- **Recettes portables** :
  - [`tools/verification/recipes/swarm-apex-hamada-r1.json`](../../../tools/verification/recipes/swarm-apex-hamada-r1.json) (lots A1–A4 + `P1-08-Hamada-R4` + refus post-quantique strict, 8 tests nommés), exécutée sur `SWARM2` via `tools/verification/build_storage.py external-run`.
  - [`tools/verification/recipes/swarm-apex-hamada-a2-a3.json`](../../../tools/verification/recipes/swarm-apex-hamada-a2-a3.json) (raccordement consommateur natif A2/A3 dans `planning_native.rs` / `planning_rejection_feedback.rs`, 5 tests nommés), exécutée sur `SWARM2` via `tools/verification/build_storage.py external-run`.
  - [`tools/verification/recipes/swarm-apex-hamada-surface.json`](../../../tools/verification/recipes/swarm-apex-hamada-surface.json) (surfaces CLI, HTTP, carte Admin et parité i18n FR/EN, 4 étapes), exécutée sur `SWARM2` via `tools/verification/build_storage.py external-run`.
  - [`tools/verification/recipes/swarm-apex-hamada-spiffe.json`](../../../tools/verification/recipes/swarm-apex-hamada-spiffe.json) (`_LD 11` SPIFFE/SVID post-quantique strict `ML-DSA-65`, migration additive SQLite v2 → v3, politique opérateur persistée `EngineSettings` v57, client natif Workload API gRPC HTTP/2 UDS, et surfaces CLI/HTTP `spiffe-*`).
  - [`tools/verification/recipes/swarm-apex-hamada-direct-decide.json`](../../../tools/verification/recipes/swarm-apex-hamada-direct-decide.json) (`_LD 12` Lot D1 voie directe `planning.decide`, schéma `state.db` `37 → 38`, post-relais strict, `replay_refused`/`payload_conflict`, `SHA3-512` + pont `ML-DSA-65` strict, 7 tests nommés).
- **Extension `_LD 11` (SPIFFE & identité fédérée post-quantique stricte `ML-DSA-65`)** :
  - **Post-quantique strict (décision du 28 déc. 2026)** : toute la chaîne fédérée SPIFFE/SVID (`SpiffeId`, X.509-SVID OID `2.16.840.1.101.3.4.3.18`, JWT-SVID `alg: "ML-DSA-65"`, enveloppes fédérées `PqSigned*`) exige exclusivement **`ML-DSA-65` (FIPS 204)** ; toute chaîne classique (`Ed25519`/`ECDSA`/`RSA`), hybride (`ed25519+ml-dsa-65`) ou dégradée est refusée sans effet.
  - **Politique opérateur persistée (`EngineSettings` v57)** : 6 champs persistés dans le catalogue Admin (`spiffe_federation_enabled`, `spiffe_workload_socket_path`, `spiffe_allowed_trust_domains`, `spiffe_expected_audience`, `spiffe_workload_timeout_seconds`, `spiffe_workload_max_response_bytes`), fail-closed par défaut et appliqués par `SpiffeFederationPolicy::enforce_federated_access` / `workload_api_config`.
  - **Persistance & surfaces** : migration additive `late-decision-relay.sqlite3` v2 → v3 (`spiffe_trust_bundles`, `spiffe_principal_bindings`, `federated_auth_provenance`, compatibilité `open_readonly` sur v2), 4 sous-commandes CLI (`spiffe-status`, `spiffe-bundle-record`, `spiffe-binding-record`, `spiffe-binding-revoke`) et route HTTP protégée `GET /api/v1/late-decision/spiffe/status` (`8/8` capacités `late_decision`).
  - **Limite explicite SPIRE** : le client natif `SpiffeWorkloadApiClient` (gRPC HTTP/2 UDS, `workload.spiffe.io: true`, server-streaming sans blocage sur `trailers`) est qualifié contre un serveur HTTP/2 gRPC UDS isolé en mémoire ; l’attestation OS/nœud par un démon `spire-agent` vivant reste conditionnée au provisionnement d’une infrastructure SPIRE hôte.
- **Limites maintenues** :
  - **Attestation OS SPIRE en démon vivant** : l’identité fédérée `_LD 11` (post-quantique strict `ML-DSA-65`) et le client Workload API gRPC HTTP/2 UDS sont qualifiés sur serveur UDS isolé en mémoire ; un déploiement hôte `spire-server`/`spire-agent` vivant reste requis pour l’attestation OS multi-hôtes.
  - **Voie directe `planning decide` (`_LD 12` Lot D1)** : la conservation durable post-relais moteur est implémentée en schéma `state.db` 38 (`direct_planning_superseded_refusals` + `direct_planning_superseded_refusal_events`, `SHA3-512` + pont `ML-DSA-65` strict), sans modifier le filaire 10 champs de `PlanningRequest` ni `EngineSettings` v57 ; l’exposition CLI/HTTP/Admin correspondante (Lot D2) reste différée jusqu’à arbitrage dédié. Fenêtre de crash processus assumée entre `tx.rollback()` de `WorkEngine` et la transaction post-rollback `IMMEDIATE` (toute erreur de persistance hors crash est chaînée dans `RootStoreError::Cleanup`, jamais avalée).
  - **Simulation locale isolée** : destinataire métier et boîte du suppléant sont des témoins déterministes locaux en mémoire/disque isolé ; aucun réseau externe, aucun arrêt brutal OS/coupure secteur, aucune campagne LLM ni modification du cas Lite `P1-08-Hamada-R2`.
  - **Séparation des autorités de surface** : les opérations `superseded/*` appliquent la barrière de bail native (`native-planning-fence`, sans signature cryptographique) ; les révocations R4 et métriques A4 reposent sur les clés locales épinglées post-quantiques strictes (`ML-DSA-65`, `local-ml-dsa-65-strict`, zéro `swarm_hybrid_signature` ni `Ed25519` dans Hamada, refus sans effet des clés/signatures classiques ou hybrides) et la base dédiée `.swarm/late-decision-relay.sqlite3`. L'interface Admin n'exécute aucune clôture de portée. Les preuves historiques déjà enregistrées en base conservent leurs empreintes sans recevoir de droit actuel.
