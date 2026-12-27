# APEX — H05-Geoffrey-Swarm-R2 (Gap 2 post-TCP, révocation post-déverrouillage et récupération lecture seule)

[English](../../en/plans/actions-confiance/H05-GEOFFREY-SWARM-R2.md) ·
[Lot parent H05-R1](H05-GEOFFREY-SWARM-R1.md) ·
[Schéma d’autorité](../../diagrams/identity-authority-fr.mmd)

Périmètre strictement distinct du volet expérimental Swarm-Lite
(`H05-Geoffrey-Lite-R1`, suivi séparément). Base Git initiale : `origin/main`
(`f42986e4554a45404787ebc7ed75cd6a7c4dce56`), unifiée sur `origin/main`
(`cbabace1`, incluant PR #314 politique persistée `http_egress`), branche isolée
`apex/h05-geoffrey-swarm-r2`.

## Problème résiduel (Gap 2) et défaut reproduit

Le lot [H05-Geoffrey-Swarm-R1](H05-GEOFFREY-SWARM-R1.md) (PR #310, `126d0a9a`)
a fermé la fenêtre TOCTOU entre lecture et écriture TCP en maintenant
`reserve_trust(false)` pendant le contrôle au dernier usage et `POST /effects`.
Il conservait un écart résiduel explicite (**Gap 2**) entre le relâchement de
`reserve_trust(false)` et l’acquisition exclusive de `reserve_trust(true)` par
`POST ?action=commit`, ainsi que deux limites de preuve et de récupération :

1. Aucun test E2E ne reproduisait une **révocation concurrente strictement
   post-déverrouillage** (`mandate-revoke` bloqué en attente de `LOCK_EX`
   pendant `POST /effects`, gagnant la fenêtre Gap 2 et produisant
   `trust-bridge-trust-denied`).
2. Après un `BridgeError::TrustSyncFailedAfterRemote` (qu’il soit dû à une
   panne transitoire locale ou à une révocation post-déverrouillage), l’action
   Trust reste en état `approved` sans `connector_receipt` local :
   `reconcile_unknown` refuse (`ActionStateInvalid { expected: "unknown" }`), et
   rappeler `commit_approved` réémettrait un second `POST /effects` (ou
   masquerait la divergence distante sous `MandateUnavailable` si le mandat a
   été révoqué).
3. `TrustEffectAdmissionError<T>` n’implémentait pas `std::error::Error`, et
   `.code()` sur `Refused(RootStoreError::Cleanup { .. })` se réduisait à
   `"root-cleanup"`.

Reproduction déterministe avant correctif (`repro-before-r2.log`, exit `101`,
SHA-256 `09c7fa3b7e892284515cd8f833646d3c78545fce4b639ace26ba701fb64f5c5e`) :
une révocation concurrente gagne Gap 2 (`TrustSyncFailedAfterRemote {
remote_outcome: Committed { receipt_id: "rcpt-post-unlock" }, trust_code:
"trust-bridge-trust-denied" }`), puis `reconcile_unknown` refuse
(`ActionStateInvalid { expected: "unknown" }`).

## Comparaison d’architectures et choix retenu

- **Voie A (écartée)** : exécuter `POST ?action=commit (lose_response: true)`
  *avant* `POST /effects`. Ce schéma insère une écriture `st.ledger` et un reçu
  `connector_receipts` avant tout contact TCP, casse l’invariant
  `RemoteRefused { trust_mutated: false }` sur `422`/`400` (PR #303) et laisse
  l’action passer en `unknown` avant l’envoi réseau.
- **Voie B (retenue)** : conserver la réservation partagée `reserve_trust(false)`
  pendant `POST /effects` (`with_trust_effect_bridge_commit`) et ajouter une
  **récupération lecture seule dédiée** `recover_approved_after_sync_failure`
  appuyée sur un pré-contrôle moteur atomique (`preflight_post_remote_recovery`) :
  - Zéro second `POST /effects` : seul `GET /receipts/{idempotency_key}` est
    émis après authentification de session et pré-contrôle `effect` Biba `I2`.
  - Si le mandat est **toujours actif** et que le pair confirme `Committed`
    (clé + digest identiques), le pont finalise `approved -> committed` via
    `POST ?action=commit (lose_response: false)` (`replayed: true`).
  - Si le mandat est **toujours actif** et que le pair renvoie `404`
    (`remote-receipt-absent`), `409` ou `5xx`/coupure, Trust reste strictement
    intact (`StillUnknown { trust_mutated: false }`, sans jamais inférer une
    non-exécution ni fabriquer un `committed`).
  - Si le mandat est devenu **indisponible (révoqué/expiré)** dans Gap 2, le
    pont n’appelle **jamais** `POST ?action=commit` (zéro contournement, zéro
    mutation Trust) et renvoie `BridgeError::PostRemoteMandateRevoked {
    remote_outcome, reason }`, exposant de façon indépendante le reçu distant
    observé (`Committed`, `InFlightConcurrent` ou `OutcomeUnknown`).

```mermaid
sequenceDiagram
    participant B as TrustLoopbackEffectBridge
    participant E as swarm-engine (reserve_trust(false))
    participant R as Pair loopback HTTP/1
    participant T as Trust exclusive (reserve_trust(true))
    B->>E: with_trust_effect_bridge_commit (verrou partagé tenu)
    E->>R: POST /effects (Idempotency-Key + action_digest)
    R-->>E: 201 Created (rcpt-post-unlock)
    E-->>B: Libère reserve_trust(false)
    Note over E,T: Fenêtre Gap 2 : mandate-revoke en attente de LOCK_EX passe ici
    T->>T: mandate-revoke enregistré (revoked=true)
    B->>T: POST ?action=commit
    T-->>B: 200 denied (mandat révoqué, audit journalisé)
    B-->>B: Err(TrustSyncFailedAfterRemote { Committed, "trust-bridge-trust-denied" })
    Note over B,R: Reprise ultérieure via recover_approved_after_sync_failure (0 POST /effects)
    B->>E: preflight_trust_post_remote_recovery (session + effect I2 + approved)
    E-->>B: TrustPostRemoteRecoveryPreflight { action, mandate_unavailable_reason }
    B->>R: GET /receipts/{idempotency_key} (lecture seule)
    alt Mandat révoqué/expiré (Some(reason))
        B-->>B: Err(PostRemoteMandateRevoked { remote_outcome, reason }) — 0 mutation Trust
    else Mandat actif et reçu Committed conforme
        B->>T: POST ?action=commit (lose_response=false) -> Committed(replayed=true)
    else Mandat actif et 404/409/5xx
        B-->>B: Ok(StillUnknown { trust_mutated: false })
    end
```

## Contrats modifiés

- `rust/crates/swarm-engine/src/trust/operations.rs` (+ ré-exports `trust/mod.rs`
  et `lib.rs`) : `TrustPostRemoteRecoveryPreflight` et
  `preflight_post_remote_recovery`.
- `rust/crates/swarm-engine/src/root_store/trust_store.rs` :
  `RootStore::trust_preflight_post_remote_recovery`, implémentation
  `std::error::Error` pour `TrustEffectAdmissionError<T>`, non-écrasement de
  `code()` sur `Refused(RootStoreError::Cleanup { .. })`
  (`"trust-effect-refused-with-cleanup"`), et tests unitaires de traversée
  `Error::source()`.
- `rust/crates/swarm-web/src/service/trust.rs` :
  `NativeHttpService::preflight_trust_post_remote_recovery` (liaison Root,
  conservation des codes feuilles et erreurs de fermeture via
  `RefusedWithCleanup`).
- `rust/crates/swarm-web/src/trust_http_connector.rs` :
  `BridgeError::PostRemoteMandateRevoked`
  (`"trust-bridge-post-remote-mandate-revoked"`) et
  `TrustLoopbackEffectBridge::recover_approved_after_sync_failure`.

## Matrice d’exigences

| ID | Exigence observable | Vérification / test | Portée |
| --- | --- | --- | --- |
| H05-R2-01 | Révocation concurrente strictement post-déverrouillage gagnant Gap 2 → `trust-bridge-trust-denied`, audit `denied` intact, récupération lecture seule `PostRemoteMandateRevoked` (0 second `POST`, 0 mutation Trust) | `h05_r2_01_post_unlock_revocation_race_surfaces_trust_denied_and_recovers_read_only` | Simulation loopback isolée |
| H05-R2-02 | Panne transitoire Gap 2 (`.initializing`) récupérée après réouverture via `GET /receipts/{key}` + `commit`, 0 second `POST`, exactement 1 écriture ledger, second appel refusé pré-socket | `h05_r2_02_transient_gap2_sync_failure_recovers_without_duplicate_post` | Simulation loopback isolée |
| H05-R2-03 | Aucune fabrication de `committed` ni mutation Trust sur `404`/`409`/`503` ; conservation de `OutcomeUnknown("remote-receipt-absent")` sous mandat révoqué | `h05_r2_03_recovery_never_fabricates_commit_on_absent_or_uncertain_peer` | Simulation loopback isolée |
| H05-R2-04 | Gardes pré-socket (`session`, `effect` Biba `I2`, `event_id` inutilisé, `approved`, `grant-access`, `role_separation`, intégrité `trust-proof-integrity`, politique `http_egress` persistée) avec `0` requête TCP ; `std::error::Error` et `.code()` sur `TrustEffectAdmissionError<T>` | `h05_r2_04_recovery_enforces_session_auth_event_id_role_separation_integrity_and_connector` + `root_store::trust_store::tests` | Moteur + pont web |
| H05-R2-05 | Recette portable `h05-geoffrey-swarm-r2.json`, non-régression H05-R1 / BIBA, docs FR/EN, `version_history.json`, paquet local site privé Cyber Show (sans publication externe) et fiches Obsidian | `recipe.py check-portability` / `run` / `verify` + contrôles statiques | Dépôt + Obsidian |

## Limites explicites

- Le Gap 2 post-TCP reste structurellement présent par choix de Voie B (pas de
  verrou exclusif sur l’IO réseau afin de préserver la concurrence de C et la
  pureté sans IO de `trust/operations.rs`) ; ce lot le rend **prouvé en
  concurrence réelle** et **récupérable/auditable en lecture seule sans double
  écriture ni contournement de révocation**.
- Aucune sortie internet distante activée : pont loopback HTTP/1 uniquement
  (même UID, aucun confinement OS).
- `I_COMMIT` (ligne 32 de `docs/diagrams/identity-authority-fr.mmd`) sur d’autres
  connecteurs reste hors périmètre de ce lot.
- Le paquet local Cyber Show (hors dépôt Git conformément à `.gitignore`)
  est un livrable **strictement local** (`published: false`) ; aucune
  publication externe ni changement d’audience n’est effectué.
- `H05-Geoffrey-Lite-R1` (Swarm-Lite) demeure un périmètre expérimental distinct.
