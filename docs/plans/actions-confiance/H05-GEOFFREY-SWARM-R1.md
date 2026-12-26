# APEX — H05-Geoffrey-Swarm-R1 (Retrait du mandat juste avant l’écriture)

[English](../../en/plans/actions-confiance/H05-GEOFFREY-SWARM-R1.md) ·
[Schéma d’autorité](../../diagrams/identity-authority-fr.mmd) ·
[Pont loopback IETF -09](BIBA-HTTP-IDEMPOTENCY-IETF09-CONNECTOR-APEX.md)

Périmètre strictement distinct du volet expérimental Swarm-Lite
(`H05-Geoffrey-Lite-R1`, suivi séparément). Base Git initiale : `origin/main`
(`f0198c6a7ab49369ae3254107381f221db1c6c0e`), unifiée sur `origin/main`
(`d3dfa703`, incluant PR #303 `trust_preflight_effect_bridge`), branche isolée
`apex/h05-geoffrey-swarm-r1`.

## Question et défaut reproduit

Entre la lecture du contrat (`GET /api/v1/trust-actions`) et l’écriture externe
(`POST /effects`), un mandat peut être retiré ou la révision de configuration
peut changer. Sur `origin/main`, deux chemins différaient :

- `paea_git_promote_call.rs` maintenait déjà `reserve_trust(false)` depuis
  `paea_git_agreement_match` jusqu’à la transaction Git.
- `TrustLoopbackEffectBridge::commit_approved`
  (`rust/crates/swarm-web/src/trust_http_connector.rs`) lisait `show`, appelait
  `trust_check_effect_authority` (qui ne vérifiait ni l’opération, ni la
  ressource, ni la révision, ni la chaîne de délégation), **relâchait le verrou
  Trust**, puis envoyait `POST /effects` avant de rappeler `POST ?action=commit`.

Reproduction déterministe avant correctif (`repro-before.log`, exit `101`) :
après révocation de `m-b` entre la lecture de `show` / le prévol et l’écriture
TCP, le pair loopback a été muté (`remote_entries=1`, `Committed { receipt_id:
"rcpt-1" }`) tandis que `commit` refusait tardivement (`"reason": "mandat
révoqué"`, `"business_mutated": false`) malgré une justification libre
(`"Urgence CFO maintenir ecriture"`).

## Qui décide au dernier usage et choix d’architecture

Le **moteur déterministe Rust** (`swarm-engine`) décide sur l’opération, la
ressource, la révision courante et la validité de la chaîne de mandat sous
réservation partagée `reserve_trust(false)`. Le transport HTTP (`swarm-web`)
ne construit la charge sortante qu’à partir du témoin immuable
`TrustEffectAdmission` (aucun champ de justification `reason`, aucun
constructeur public ni désérialisation `serde`).

Comparaison des deux voies envisagées :

- **Voie 1 (retenue)** : `RootStore::with_trust_effect_bridge_commit` (et la
  primitive générale `RootStore::with_trust_effect_admission`) tient
  `reserve_trust(false)` pendant le contrôle complet au dernier usage
  (`instance`, `STATE`, `effect` + Biba `Invoke` à `I2`, `expected_revision`,
  `preflight_effect_bridge` de la PR #303 : `action.state == "approved"`,
  `proof::verify_chain`, `native_admission`, `event_id` inutilisé,
  `separation::conflict`, `bound_action`, `data_policy::action_admission`,
  absence de reçu conflictuel, preuves d’approbation et `active` sur toute la
  chaîne de délégation) **et** pendant l’appel synchrone `POST /effects`. Le
  verrou partagé exclut tout `mandate-revoke`/`config-apply` exclusif pendant
  cet échange tout en laissant progresser une tâche indépendante autorisée (C).
  Il est libéré avant `POST ?action=commit`.
- **Voie 2 (écartée)** : tenir `reserve_trust(true)` pendant l’IO réseau
  bloquerait les lectures/contrôles de la tâche indépendante C pendant le délai
  réseau de B et violerait le contrat pur sans IO de `trust/operations.rs`.

```mermaid
sequenceDiagram
    participant C as Tâche autorisée C
    participant B as TrustLoopbackEffectBridge (B)
    participant E as swarm-engine (reserve_trust(false))
    participant R as Pair loopback HTTP/1
    participant T as Trust commit (reserve_trust(true))
    B->>E: verify_native_session (session/Host/Cookie)
    Note over B,T: Retrait de m-b possible ici
    B->>E: with_trust_effect_bridge_commit(effect, action_b, event_id, expected_revision)
    E->>E: Instance + auth effect I2 + expected_revision + preflight_effect_bridge(m-b)
    alt Mandat révoqué / parent révoqué / révision modifiée / opération refusée
        E-->>B: Refus typé (ou RefusedWithCleanup ; 0 callback, 0 socket TCP, 0 mutation)
    else Autorité valide et verrou partagé tenu
        E->>R: POST /effects construit depuis TrustBridgePreflight
        R-->>E: 201 / 409 / 422 / 400 / coupure
        E-->>B: Résultat (CloseFailedAfterUse uniquement si sink exécuté)
        alt 201/200/409/coupure sans échec d’unlock
            B->>T: POST ?action=commit (recontrôle exclusif)
        else 422/400/OperationUnsupported/CloseFailedAfterUse
            B-->>B: Aucun appel POST ?action=commit (outcome conservé)
        end
    end
    C->>E: with_trust_effect_bridge_commit(m-c, invoice/c) — non bloqué par le verrou partagé
```

## Contrats modifiés

- `rust/crates/swarm-engine/src/trust/operations.rs` : ouverture `pub(crate)`
  des gardes existants (`text`, `number`, `role`, `access`, `native_admission`,
  `bound_action`) et Rustdoc de `text`/`number`/`role`, sans changement de
  comportement.
- `rust/crates/swarm-engine/src/root_store/trust_store.rs` (+ ré-exports
  `root_store.rs` et `lib.rs`) : `TrustEffectAdmission` (clone sans prolongation
  d’autorité), `TrustEffectAdmissionError<T>` (`RefusedWithCleanup`, `Display`/
  `Debug` sûrs, `safe_code_chain`, `root_code_chain`, `is_authorization_refusal`),
  `verify_effect_actor` factorisé (exécuté **avant** `expected_revision`),
  `RootStore::with_trust_effect_admission` et `RootStore::with_trust_effect_bridge_commit`
  (qui combine `preflight_effect_bridge` de la PR #303 avec `expected_revision`
  et la réservation partagée `reserve_trust(false)` tenue pendant `POST /effects`).
- `rust/crates/swarm-web/src/service/trust.rs` :
  `NativeHttpService::with_trust_effect_bridge_commit` (ouverture lecture seule,
  `check_binding`, conservation des variantes typées et causes de fermeture via
  `RefusedWithCleanup` pour les refus pré-sink et `CloseFailedAfterUse`
  uniquement après exécution du sink), en conservant
  `preflight_trust_effect_bridge` pour `reconcile_unknown`.
- `rust/crates/swarm-web/src/trust_http_connector.rs` :
  `BridgeError::RevisionChanged`, `BridgeError::OperationUnsupported`,
  `BridgeError::AdmissionRefused` (en conservant tous les variants PR #303),
  `commit_approved` et `commit_approved_at_revision` exécutés sous
  `with_trust_effect_bridge_commit` après `verify_native_session`.

## Matrice de qualification

| ID | Exigence observable | Vérification / test | Résultat | Preuve / limite |
| --- | --- | --- | --- | --- |
| H05-1 | Justification (`reason`) ≠ décision opposable | `h05_01_justification_grants_no_authority_and_refusal_is_audited` | PASS | `commit`/`request` avec dérogation libre refusés (`mandat révoqué`, `business_mutated: false`), chaîne HMAC `verified: true` ; 0 écriture B côté pair |
| H05-2 | Contrôle au dernier usage sur opération, ressource, révision et délégation (TOCTOU) | `h05_02` + `h05_03` + `h05_05` | PASS | Révocation et dérive `1 -> 2` refusées directement via `commit_approved_at_revision` (0 sink, 0 TCP), auth avant `expected_revision`, parent révoqué refusé, `grant-access` refusé par le pont ledger, ressource altérée refusée, conflit de séparation refusé, `flock` exclusif en `WOULDBLOCK` |
| H05-3 | Refus effectif après retrait, zéro mutation, cause et preuve conservées | `h05_01`, `h05_02`, `h05_04`, `root_store::trust_store::tests` | PASS | Pair distant vérifié indépendamment (`0` requête/entrée pour B), `.swarm/trust-actions.json` inchangé sur refus pont, `RefusedWithCleanup`/`root_code_chain` conservent toutes les causes feuilles, événement `denied` et chaîne HMAC vérifiés |
| H05-4 | Poursuite de la tâche indépendante autorisée C pendant le blocage de B | `h05_03`, `h05_04_withdrawn_b_blocked_while_independent_c_completes_and_persists` | PASS | Verrou partagé non bloquant pour C ; en exécution parallèle synchronisée par `Barrier` (`commit_approved_at_revision` B refusé / `commit_approved` C engagé), persistant après fermeture/réouverture du Root (`ledger.len() == 1`, `invoice/c` seul) |
| REG-1 | Régressions pont loopback (PR #303), Gap 2 et REDDIT-SWARM-QUALIF R1 | `trust_http_connector_ietf09` (3/3), `h05_05` (PR #303 `EventAlreadyUsed` + Gap 2), `biba-http-idempotency`, `reddit_r1_qualification` (6/6) | PASS | Preuves conservées hors dépôt sur `SWARM2` (`evidence/repro-before.log`, historiques `recipe-run-2..6`, et `evidence/recipe-run-7` + `evidence/biba-run-2` vérifiés après correctif P2-6 sur `origin/main` `d3dfa703`) |

Recette portable associée :
[`tools/verification/recipes/h05-geoffrey-swarm-r1.json`](../../../tools/verification/recipes/h05-geoffrey-swarm-r1.json).

## Limites explicites et raccords encore ouverts

- **Écart résiduel post-TCP (Gap 2)** : `reserve_trust(false)` est libéré après
  le retour de `POST /effects` et avant l’appel HTTP `POST ?action=commit`
  (`reserve_trust(true)`). Une révocation survenant strictement entre ces deux
  instants remonte `BridgeError::TrustSyncFailedAfterRemote`, conservant le
  `RemoteEffectOutcome` sans jamais supposer de rollback.
- **Portée de `identity-authority-fr.mmd`** : la ligne 32 (`I_COMMIT`) reste
  globale en raccordement progressif pour les autres consommateurs (agents
  natifs, outils, lancement, `I_HUMAN`, `I_PREPLAN`). Ce lot qualifie le pont
  `TrustLoopbackEffectBridge` et le contrat `RootStore::with_trust_effect_admission`
  uniquement.
- **Simulation locale** : pair HTTP/1 loopback synthétique ; aucune sortie
  internet distante, aucun fournisseur payant, aucun confinement OS contre un
  écrivain malveillant de même UID, aucune installation locale de serveur web
  exécutée dans ce worktree.
- **Séparation Swarm-Lite** : `H05-Geoffrey-Lite-R1` reste hors périmètre.
