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
- Recette étendue : [`biba-http-idempotency.json`](../../../tools/verification/recipes/biba-http-idempotency.json) (4 étapes nommées).

## Ce qui reste explicitement non activé en production (lot ultérieur si mandaté)

- Aucun appel HTTP sortant vers internet : toute adresse non-loopback est
  refusée avant socket (`trust-connector-non-loopback-refused`).
- Aucun changement de statut `409` → `422` sur les clients existants de
  `POST /api/v1/trust-actions?action=request` sans profil opt-in explicite.
- Toute future politique d'expiration/rétention de clés HTTP, timeout sortant,
  liste blanche TLS/hôtes et contrôle d'egress Biba+BLP devra être persistée
  dans `.swarm/engine-settings.json` et éditable dans la modale Admin avant
  activation en production.
