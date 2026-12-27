# APEX — Profil IETF HTTPAPI -09 et connecteur HTTP externe (`#6` & `#7`)

## Analyse — 23 décembre 2026

Suite directe de [BIBA-HTTP-IDEMPOTENCY-APEX.md](BIBA-HTTP-IDEMPOTENCY-APEX.md)
(PR #293 fusionnée au commit `89e6edc87648397999aea2588507b336345e7440`).
Deux extensions avaient été identifiées comme ouvertes :

1. **Conformité étendue IETF `draft-ietf-httpapi-idempotency-key-header-09`** (`#6`) :
   distinction `422 Unprocessable Content` (réutilisation d'une clé avec
   empreinte différente) vs `409 Conflict` (requête concurrente en cours),
   validation stricte RFC 8941, et future politique de rétention/expiration
   configurable dans Admin.
2. **Propagation d'`Idempotency-Key` vers un connecteur HTTP externe** (`#7`) :
   émission sortante de l'en-tête RFC 8941, conservation du reçu distant,
   classification sûre d'une coupure réseau en `OutcomeUnknown` (jamais en
   annulation présumée) et réconciliation idempotente `GET /receipts/{key}`.

## Décision d'architecture

Deux voies comparées :
- **Voie A (modification immédiate de `POST /api/v1/trust-actions?action=request`
  et sortie réseau libre)** : casserait les clients historiques attendant `409`
  sur `idempotency_conflict`, introduirait une politique TTL/egress non
  administrée dans la modale Admin et ouvrirait un vecteur SSRF sans garde
  TLS/allowlist/BLP. Refusée.
- **Voie B (socle pur `trust_http_connector` + contrat loopback vérifié +
  spécification de migration Admin)** : conserver la rétrocompatibilité `409`
  sur la route Trust existante, implémenter le codec RFC 8941, le classifieur
  IETF -09 (`200`/`201`, `400`, `409`, `422`, `5xx`/reçu discordant →
  `OutcomeUnknown`) et le client HTTP/1 strictement **loopback-only**
  (`SocketAddr::ip().is_loopback()`, timeout explicite fourni par l'appelant,
  zéro constante de délai métier cachée), et prouver le cycle complet (commit,
  rejeu, `422`, `409`, coupure TCP après écriture distante → `OutcomeUnknown` →
  réconciliation `GET`) dans un test d'intégration dédié. Retenue pour ce lot.

## Socle livré et vérifié dans ce lot

- Module pur + client loopback : [`trust_http_connector.rs`](../../../rust/crates/swarm-web/src/trust_http_connector.rs) (`#![forbid(unsafe_code)]`, 3 tests unitaires).
- Témoin HTTP/1 loopback bout-en-bout : [`trust_http_connector_ietf09.rs`](../../../rust/crates/swarm-web/tests/trust_http_connector_ietf09.rs) (refus non-loopback `198.51.100.1:443`, `201` commit, `200` rejeu, `422` discordance, `409` concurrence, coupure TCP après écriture durable → `OutcomeUnknown` → réconciliation `GET /receipts/{key}` à une seule ligne).
- Recette étendue : [`biba-http-idempotency.json`](../../../tools/verification/recipes/biba-http-idempotency.json) (5 étapes nommées).

## Pont Trust ↔ connecteur loopback IETF -09 — 24 décembre 2026

- Politique persistée `http_idempotency.conflict_status` (`409` historique par défaut ou `422` opt-in sur `POST request` avec en-tête) fusionnée dans PR #295 (`84c0af4d42`) avec contrôle Admin Biba.
- Pont `TrustLoopbackEffectBridge` ajouté dans [`trust_http_connector.rs`](../../../rust/crates/swarm-web/src/trust_http_connector.rs) (`#[cfg(target_os = "linux")]`) : relie le cycle protégé `NativeHttpService` (`show`, `commit`, `reconcile` avec session, Host/Origin, CSRF et jeton Bearer `effect`) à `LoopbackEffectClient` sans contourner Biba ni injecter d'IO dans `swarm-engine` :
  - refuse toute adresse non-loopback et toute action non `approved` avant ouverture de socket ;
  - `200`/`201` avec reçu concordant → `commit(lose_response: false)` (`approved -> committed`) ;
  - coupure TCP / `5xx` / `409` concurrent → `commit(lose_response: true)` (`approved -> unknown` durable à travers fermeture/réouverture du Root) ;
  - `422` discordance ou `400` en-tête → aucune mutation Trust (`trust_mutated: false`, action maintenue `approved`) ;
  - `reconcile_unknown` ne passe `unknown -> reconciled` qu'après preuve `GET /receipts/{key}` concordante (`idempotency_key` + `content_digest`), sinon laisse `unknown` intact.
- Témoin bout-en-bout ajouté dans [`trust_http_connector_ietf09.rs`](../../../rust/crates/swarm-web/tests/trust_http_connector_ietf09.rs) (`trust_loopback_effect_bridge_commit_drop_reopen_reconcile_and_refusals`) et verrouillé dans l'étape 5 de `biba-http-idempotency.json`.
- **Durcissement pré-contrôle atomique, HTTP/1 et portabilité (24 décembre 2026)** :
  - Pré-contrôle moteur unique en lecture seule `RootStore::trust_preflight_effect_bridge` (`swarm-engine` → `NativeHttpService::preflight_trust_effect_bridge`) vérifiant **avant toute socket TCP** : chaîne de preuve, autorité `effect` Biba `I2`, `native_admission`, réutilisation d'`event_id`, `role_separation`, `data_policy`, état action, fraîcheur moteur `active(mandate)` sans dépendance à un libellé localisé, absence/présence de reçu connecteur et délai `unknown_reconcile_seconds`.
  - Unification du parseur RFC 8941 `Idempotency-Key` (`service/trust/idempotency.rs` réutilise `trust_http_connector::parse_idempotency_key_header`), rejet des lignes d'en-tête HTTP/1 sans `:` et validation stricte de tout en-tête `Idempotency-Key` réémis en réponse (rejet en `OutcomeUnknown` en cas de doublon ou divergence).
  - Témoin dédié `trust_loopback_effect_bridge_preflight_guards_409_and_sync_failure` (gardes pré-socket `0` requête TCP sur séparation des rôles, réutilisation d'`event_id`, cooldown `unknown_reconcile_seconds`, cycle `409 -> unknown -> reconciled`, rétention `TrustSyncFailedAfterRemote`, et divergence d'en-tête `Idempotency-Key` réémis) verrouillé dans `biba-http-idempotency.json`.
  - Durcissement de `tools/verification/recipe.py check-portability` contre les chemins machine/temporaires codés en dur (`/home/`, `/Users/`, `/run/media/`, `/mnt/`, `/tmp`, `/var/tmp`) et échappements `..` hors `{root}` (`test_recipe_portability.py`, 5/5 tests).
- **Durcissement H05-Geoffrey-Swarm-R1 (25 décembre 2026)** : `commit_approved` et `commit_approved_at_revision` exécutent désormais `POST /effects` sous `RootStore::with_trust_effect_bridge_commit` (verrou partagé `reserve_trust(false)` tenu pendant le pré-contrôle complet PR #303 + `expected_revision` après authentification + l’échange TCP, avec conservation des causes de fermeture via `RefusedWithCleanup`/`CloseFailedAfterUse`). Voir [H05-GEOFFREY-SWARM-R1.md](H05-GEOFFREY-SWARM-R1.md) pour les preuves et l'écart résiduel post-TCP.
- **Politique persistée `http_egress` et UI Admin Biba (26 décembre 2026)** :
  - Module pur [`http_egress.rs`](../../../rust/crates/swarm-engine/src/trust/http_egress.rs) persisté dans `.swarm/trust-actions.json` (`enabled`, `allowed_loopback_ports`, `io_timeout_ms`, `require_idempotency_key_echo`, bornes techniques exposées dans `policy_bounds.http_egress` : 64 ports max, 300 000 ms max, `loopback_only: true` ; omission préserve 100 % des `ConfigDigest` historiques).
  - Consommateur réel atomique sous verrou partagé : `RootStore::with_trust_effect_bridge_commit_for_port` et `RootStore::trust_preflight_effect_bridge_for_port` vérifient `enabled` et `allowed_loopback_ports` avant toute socket TCP ; `TrustLoopbackEffectBridge::for_policy_peer` consomme directement `io_timeout_ms` (zéro constante de délai cachée, fail-closed si absent/désactivé) et `require_idempotency_key_echo`.
  - Administration Biba câblée (`web/trust-native.html`, `web/trust-native.js`, `web/trust-workbench.js`, `locales/en.json` → `web/i18n-en.js`) et qualification bout-en-bout (`trust_http_egress_policy_persisted_reopen_allowlist_timeout_and_echo_enforcement`, étape 6 de `biba-http-idempotency.json`).
- **Durcissement `reconcile_unknown` sous verrou partagé, parité CLI et reçu `build_native.py` (27 décembre 2026)** :
  - `RootStore::with_trust_effect_bridge_reconcile_for_port` (`swarm-engine`) et `NativeHttpService::with_trust_effect_bridge_reconcile` (`swarm-web`) exécutent désormais `GET /receipts/{key}` dans `reconcile_unknown` et `reconcile_unknown_at_revision` sous la même réservation partagée `reserve_trust(false)` que `commit_approved` (auth avant révision `expected_revision`, pré-contrôle `reconcile`, politique `http_egress`, conservation des causes de nettoyage et d’issue `TrustSyncFailedAfterRemote`).
  - Témoin concurrent déterministe `trust_reconcile_unknown_holds_shared_lock_enforces_revision_and_egress_policy` (étape 5 de `biba-http-idempotency.json` et étape 3 de `h05-geoffrey-swarm-r1.json`) et témoin CLI réel `rust/crates/swarm-cli/tests/trust_http_policies.rs` (`config-preview`, 5 refus négatifs sans fuite ni mutation, `config-apply`, `show` frais, `mandate-create`, `export`/`anchor`/`verify`, étape 7 de `biba-http-idempotency.json`).
  - Correctif `tools/rust-migration/build_native.py` : `--output` explicite n’est plus ignoré silencieusement lorsque `--install-candidate` est également fourni (refus avant compilation si les deux chemins se chevauchent ; repli `.cache/local-delivery` préservé sans `--output` pour `build.sh`), couvert par `tests/test_native_build_outcomes.py` (6/6 tests, recette `native-build-outcomes.json`).

## Ce qui reste explicitement non activé en production (lot ultérieur si mandaté)

- Aucun appel HTTP sortant vers internet : toute adresse non-loopback est
  refusée avant socket (`trust-connector-non-loopback-refused`).
- Toute future ouverture vers un pair non-loopback / internet exigera un
  contrat distinct de liste blanche d'hôtes TLS, d'épinglage certificats et
  d'admission BLP d'egress.
