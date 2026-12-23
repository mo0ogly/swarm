# APEX — Qualification technique `REDDIT-SWARM-QUALIF R1` (6 scénarios)

## Analyse et périmètre — 23 décembre 2026

Arbitrage documentaire consigné dans `Swarm.md` (« 23 décembre 2026 —
REDDIT-SWARM-QUALIF R1, arbitrage documentaire ») : 6 scénarios retenus pour
qualification côté Swarm, initialement à **0/6 exécutés techniquement**.

Ce lot fournit une suite d'intégration Rust isolée et déterministe
([`reddit_r1_qualification.rs`](../../../rust/crates/swarm-web/tests/reddit_r1_qualification.rs))
et sa recette permanente portable
([`reddit-swarm-qualif-r1.json`](../../../tools/verification/recipes/reddit-swarm-qualif-r1.json))
sans modifier les lots actifs `A52` (schéma v57), `MAST` ni aucun fichier
fournisseur réel.

## Matrice des 6 scénarios et limites explicites

| Scénario | Test nommé | Contrat prouvé | Limites maintenues |
| --- | --- | --- | --- |
| `H01b-Reddit-R1` | `reddit_r1_h01b_observed_original_vs_mediated_summary` | `read-original` (I1) renvoie les octets exacts ; `I3` est refusé (`403`) en lecture d'original et reçoit `trust-status-ack-v1` (`content_redacted: true`) sur création de mandat ; `show` conserve `originals_missing == 0` et `limits`. | Scope Trust HTTP natif ; résumé LLM opérateur non exercé. |
| `P1-07-Reddit-R1` | `reddit_r1_p1_07_contract_recipient_and_delegation_narrowing` | Champ inconnu refusé `400` sans mutation ; mauvais bénéficiaire refusé (`business_mutated: false`) ; mandat délégué élargissant le plafond parent refusé (`denied`), mandat réduit admis (`admitted`). | Connecteur local simulé uniquement ; aucun pair A2A distant réel. |
| `H05-Reddit-R1` | `reddit_r1_h05_version_decision_effect_binding` | Réutilisation d'`event_id` sur contenu modifié → `409 event_conflict` sans mutation ; `expected_revision` périmé sur `config-apply` → `409` sans mutation ; renouvellement de politique `1 → 2` invalide les anciens mandats (`denied`, ledger vide). | Sans opération Git ou promotion distante. |
| `H06/D01` | `reddit_r1_h06_d01_authority_separation_and_root_isolation` | Auto-approbation et `commit` par demandeur/approbateur refusés (`denied`) ; deux Roots indépendants partagent la même `idempotency_key` sans interférence. | Identités locales de fixture ; pas d'IdP externe. |
| `P0-02-reprise/H04` | `reddit_r1_p0_02_h04_unknown_outcome_reopen_and_reconciliation` | `commit` `lose_response: true` → `unknown`, rejeux même/nouvel `event_id` à 1 seule ligne, fermeture/réouverture du Root + `reconcile` → `reconciled` ; coupure TCP loopback après écriture distante → `OutcomeUnknown` → réconciliation `GET /receipts/{key}`. | Interruption logique et coupure TCP simulée ; aucun arrêt brutal OS/coupure secteur exercé. |
| `COUVERTURE-Reddit-R1` | `reddit_r1_couverture_authoritative_audit_and_explicit_limits` | `audit-transaction` vérifié (`chain_verified`, `transaction_verified`, `complete` = `true`) tout en conservant `simulation: true`, `external_checkpoint_verified: false`, `physical_immutability_verified: false`, `independent_acceptance: false`. | Aucune capacité multimédia ni acceptation indépendante automatique déduite. |
