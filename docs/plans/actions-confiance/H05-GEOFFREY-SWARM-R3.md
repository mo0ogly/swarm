# APEX — H05-Geoffrey-Swarm-R3 (Surface CLI produit `trust effect-bridge`, raccord `I_COMMIT` et clôture P3 r2)

[English](../../en/plans/actions-confiance/H05-GEOFFREY-SWARM-R3.md) ·
[Lot parent H05-R2](H05-GEOFFREY-SWARM-R2.md) ·
[Lot fondateur H05-R1](H05-GEOFFREY-SWARM-R1.md) ·
[Schéma d’autorité](../../diagrams/identity-authority-fr.mmd)

Périmètre strictement distinct du volet expérimental Swarm-Lite
(`H05-Geoffrey-Lite-R1`, suivi séparément). Base Git initiale : `origin/main`
(`b88a610be53f4118889a7ccc55f9d67cc57d5a4d`, PR #316 fusionnée, CI post-merge
`52160315336` 2/2 `PASS`), unifiée sur `origin/main` (`bba0ac4d`, PR #318
verrou partagé `reconcile_unknown_at_revision`), branche isolée
`apex/h05-geoffrey-swarm-r3`.

## Problème produit reproduit avant correctif

Après [H05-Geoffrey-Swarm-R1](H05-GEOFFREY-SWARM-R1.md) (PR #310) et
[H05-Geoffrey-Swarm-R2](H05-GEOFFREY-SWARM-R2.md) (PR #316), le pont loopback
`TrustLoopbackEffectBridge` (`I_COMMIT` au dernier usage, réconciliation
`unknown`, et récupération lecture seule post-Gap-2) restait une API
bibliothèque `swarm-web` sans point d’entrée opérateur compilé dans le binaire
`swarm-rust` (`swarm-cli`) :

1. Un opérateur configurant la politique persistée `http_egress` (PR #314)
   disposait de `swarm-rust trust config-apply|mandate-create|request|approve`,
   mais d’aucune sous-commande CLI pour exécuter le pont loopback (`commit` à
   révision exacte, `reconcile`, `recover-post-sync`).
2. Par conséquence directe, le code du pont et ses codes `trust-bridge-*`
   étaient absents (élagués au link) du binaire livré `swarm-rust`.
3. Deux observations `P3` non bloquantes de la revue indépendante R2 r2
   restaient à clôturer : documenter `peer_port` / `require_configured_egress` /
   `http_egress` sur les trois helpers Rustdoc de pré-contrôle de récupération,
   et couvrir directement `EgressPortDenied` ainsi que
   `require_idempotency_key_echo` sur la récupération post-Gap-2.

Reproduction déterministe avant correctif (`repro-before-r3.log`, exit `2`,
SHA-256 `b5cde46562c05d295c9996085f17374299d2ab889e09e4cdf4e10e546912a10b`) :
l’appel `swarm-rust trust effect-bridge recover-post-sync 127.0.0.1:1 --root ...
--input ... --json` sur `b88a610b` échoue en `command_failed` (`USAGE`).

## Comparaison d’architectures et choix retenu

- **Voie A (écartée)** : exposer des appels TCP loopback sortants depuis la
  route HTTP `/api/v1/trust-actions` du serveur `swarm-web`. Écartée car
  `service/trust.rs` interdit explicitement qu’une requête HTTP sélectionne une
  socket/URL sortante (surface SSRF) et maintient le serveur web en mode
  simulation.
- **Voie B (retenue)** : exposer une sous-commande CLI opérateur locale dédiée
  (Linux) dans `swarm-rust` (`swarm-cli`), reliée directement à
  `TrustLoopbackEffectBridge::for_policy_peer` et à trois nouvelles méthodes
  `*_on_root` partageant exactement les mêmes gardes moteur/connecteur :
  ```
  swarm-rust trust effect-bridge commit|reconcile|recover-post-sync LOOPBACK_ADDR --root ROOT --input FILE|- [--json]
  ```
  - **Fail-closed sur `http_egress` persisté** : zéro timeout codé en dur,
    refus pré-Root de toute adresse non loopback
    (`trust-connector-non-loopback-refused`), refus pré-socket si `http_egress`
    est absent/désactivé (`trust-bridge-egress-disabled`, exit `4`) ou si le
    port est hors liste blanche (`trust-bridge-egress-port-denied`, exit `4`).
  - **Entrée JSON stricte (`#[serde(deny_unknown_fields)]`)** : `schema_version:
    1`, `event_id`, `action_id`, `expected_revision` (autorisé sur `commit` et
    `reconcile` sous verrou partagé `reserve_trust(false)`, refusé sur
    `recover-post-sync`). Tout champ libre (tel que `reason`) ou secret en
    entrée est refusé avant ouverture du Root (`trust-bridge-input-invalid`,
    exit `2`, `0` TCP).
  - **Isolation du jeton `effect`** : lu uniquement depuis `SWARM_TRUST_TOKEN`
    (zéroïsé à la libération), jamais accepté en argument/JSON ni rendu sur
    stdout/stderr.
  - **Diagnostics structurés conservés (JSON, texte et échec de sortie)** : sur
    échec post-distant (`PostRemoteMandateRevoked`,
    `TrustSyncFailedAfterRemote`, `TrustStateUncertain`) ou échec
    d’écriture/flush stdout après un résultat connu (`OutputAfterOutcome`,
    incluant `storage_unavailable` sur `ENOSPC`), la sortie JSON attache
    `trust_effect_bridge`, `trust_publication` et
    `trust_state_may_be_recorded: true` (via traversée wrapper-safe
    `typed_causes`) et la sortie texte conserve explicitement les marqueurs
    sûrs (`remote_outcome`, `receipt_id`, `trust_publication`,
    `trust_state_may_be_recorded=true`), sans jamais prétendre à un rollback ni
    transformer un refus en succès vide.

```mermaid
flowchart LR
    CLI["swarm-rust trust effect-bridge<br/>(commit | reconcile | recover-post-sync)"] -->|"strict JSON + SWARM_TRUST_TOKEN<br/>+ for_policy_peer(loopback)"| B["TrustLoopbackEffectBridge<br/>(*_on_root)"]
    B -->|"reserve_trust(false) + http_egress<br/>+ expected_revision + Biba I2"| E["RootStore (swarm-engine)"]
    B -->|"commit: POST /effects<br/>reconcile / recover-post-sync: GET /receipts/{key} seul"| P["Pair loopback HTTP/1"]
    B -->|"store.trust_as_principal(commit | reconcile)<br/>(jamais appelé si mandat révoqué)"| E
    B -->|"JSON structuré + trust_effect_bridge"| OUT["Sortie / codes retour 0 | 2 | 3 | 4"]
```

## Contrats modifiés

- `rust/crates/swarm-engine/src/trust/operations.rs`,
  `rust/crates/swarm-engine/src/root_store/trust_store.rs`,
  `rust/crates/swarm-web/src/service/trust.rs` : mise à jour Rustdoc (clôture
  P3 r2 #1 sur `peer_port`, `require_configured_egress` et `http_egress`).
- `rust/crates/swarm-web/src/trust_http_connector.rs` : ajout de
  `commit_approved_at_revision_on_root`, `reconcile_unknown_on_root` et
  `recover_approved_after_sync_failure_on_root`, factorisation des helpers
  partagés (`map_preflight_refusal`, `map_commit_admission`,
  `map_recovery_preflight`, `finalize_*_remote_outcome`, `call_root_trust` avec
  préservation `trust_publication()`).
- `rust/crates/swarm-cli/src/trust_effect_bridge.rs` et
  `rust/crates/swarm-cli/src/lib.rs` : nouvelle sous-commande Linux
  `swarm-rust trust effect-bridge`, variante `CliError::TrustEffectBridge`,
  traversée `safe_causes`/`typed_causes`, codes retour `2`/`3`/`4`, champ JSON
  `trust_effect_bridge`, mise à jour `USAGE` / `HELP_FR` / `HELP_EN`.
- `rust/crates/swarm-cli/tests/h05_geoffrey_swarm_r3.rs` : 4 tests E2E sur le
  binaire réel `CARGO_BIN_EXE_swarm-rust` + clôture P3 r2 #2.

## Matrice d’exigences

| ID | Exigence observable | Vérification / test | Portée |
| --- | --- | --- | --- |
| H05-R3-01 | Binaire réel `swarm-rust trust effect-bridge commit` : refus pré-socket sur non-loopback, champ libre `reason`, `http_egress` absent/port refusé, jeton absent, `expected_revision` périmée, mandat B révoqué (`0` TCP), tandis que C autorisée aboutit et persiste ; zéro fuite `SWARM_TRUST_TOKEN` | `h05_r3_01_cli_effect_bridge_enforces_http_egress_strict_input_revision_and_revocation_while_c_commits` | Binaire CLI réel + pair loopback |
| H05-R3-02 | Binaire réel `commit` (coupure TCP → `unknown_recorded`) puis `reconcile` sous verrou partagé `reserve_trust(false)`, `expected_revision` et `require_idempotency_key_echo: true` (révision périmée refusée pré-socket, omission d’écho sans mutation, puis `reconciled`, `0` second `POST`), rejet de `expected_revision` sur `recover-post-sync` | `h05_r3_02_cli_effect_bridge_tcp_drop_records_unknown_and_reconciles_with_echo_guard` | Binaire CLI réel + pair loopback |
| H05-R3-03 | Binaire réel `recover-post-sync` : (a) révocation concurrente Gap 2 → exit `3`, `trust-bridge-post-remote-mandate-revoked` + `trust_effect_bridge.remote_outcome` (`Committed`, reçu intact, `0` mutation Trust, `0` second `POST`) ; (b) panne transitoire → `committed` (`replayed: true`, second appel refusé pré-socket) ; (c) `404`/`503` → `still_unknown` (`trust_mutated: false`) | `h05_r3_03_cli_effect_bridge_recover_post_sync_handles_revoked_transient_and_404_without_second_post` | Binaire CLI réel + pair loopback |
| H05-R3-04 | Clôture P3 r2 et revue r1 : `EgressPortDenied` (`0` TCP) et `require_idempotency_key_echo` sur récupération ; préservation `OutputAfterOutcome` (`BrokenPipe` / `ENOSPC`), traversée wrapper-safe `typed_causes` et mode texte sans `--json` ; Rustdoc à jour (`cargo doc --no-deps` exit `0`) | `h05_r3_04_*` + `h05_r3_05_*` + `trust_effect_bridge::tests` + `cargo doc` | Moteur + pont web + binaire CLI |
| H05-R3-05 | Recette portable `h05-geoffrey-swarm-r3.json` (`check-portability` + `run` + `verify` sur espace isolé), non-régression H05-R2/R1/IETF-09 (5 tests), docs FR/EN, `version_history.json`, revue indépendante, PR fusionnée, fiches Obsidian et paquet local Cyber Show (`published: false`) | `recipe.py` + `code-reviewer` + CI GitHub | Dépôt + Obsidian |

## Limites explicites

- Pont **boucle locale HTTP/1 uniquement** (même UID, aucune sortie internet
  distante activée, aucun confinement OS contre un écrivain de même UID).
- Sous-commande disponible sous Linux (`#[cfg(target_os = "linux")]`, où
  `swarm-cli` lie `swarm-web`).
- Le Gap 2 post-TCP reste structurellement présent par choix de Voie B (H05-R2)
  et désormais exécutable/auditable en lecture seule via la CLI produit
  `recover-post-sync`.
- `I_COMMIT` sur d’autres familles d’opérations (`agent.create`, `tool.invoke`,
  `memory.*`) et l’installation locale sur le serveur actif restent suivis
  séparément.
- Le paquet local Cyber Show (`published: false`) reste hors Git sans aucune
  publication externe ; `H05-Geoffrey-Lite-R1` (Swarm-Lite) demeure distinct.
