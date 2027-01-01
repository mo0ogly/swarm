# SWARM-AUTHORITY-JOURNAL-HYBRID-R1 — Journal de comptes, groupes et clés API `swarm-authority` en hybride obligatoire `Ed25519 + ML-DSA-65`

Version anglaise : [SWARM-AUTHORITY-JOURNAL-HYBRID-R1.md (EN)](../../../en/plans/actions-confiance/SWARM-AUTHORITY-JOURNAL-HYBRID-R1.md).

## Contexte et décision

Décision corrigée du 28 décembre 2026 (`AGENTS.md`) : pour tout Swarm Rust, chaque signature exige **Ed25519 ET ML-DSA-65 sur les mêmes octets**, avec la même séparation de domaine, vérification des deux signatures avant tout effet, refus sans effet de toute composante absente, invalide ou portant sur des octets différents, sans négociation ni repli, tout en préservant les clés, données et bases existantes.

Jusqu’ici, `swarm-authority` signait déjà les assertions HTTP en hybride obligatoire (`assertion.rs`), mais son propre journal SQLite de comptes, groupes et clés API (`accounts.rs`, `keys.rs`) ne disposait que de `Accounts::open` en Ed25519 seul (`Journal::open` + `sign_change`, clé 32 octets / signature 64 octets).

## Architecture mise en œuvre

```mermaid
flowchart LR
    OP["Accounts::open_paired<br/>(HybridSigningKey · clé 1984 o = 32 Ed25519 + 1952 ML-DSA-65)"]
    J["Journal::open_paired<br/>(vérifie tout l'historique Ed25519 ET ML-DSA-65)"]
    W["sign_journal_change<br/>(comptes, mots de passe, profils, groupes, clés API -> sign_change_paired 3373 o)"]
    R["Refus sans mutation<br/>(base classique 32 o, clé/moitié forgée, Ed25519 seul, ML-DSA seul, 1-bit flip, greffe)"]
    L["Accounts::open (hérité)<br/>(préserve les bases accounts.sqlite existantes sans pont vers paired)"]

    OP --> J --> W
    J -->|Base classique / altérée| R
    L -. "Aucun pont / aucune négociation" .- OP
```

## Contrats modifiés

- **`rust/crates/swarm-authority/src/accounts.rs`** :
  - Mode de signature explicite et scellé (`AccountKey::{LegacyClassical, HybridPaired}`) sans conversion ni repli implicite entre modes.
  - Ajout de `Accounts::open_paired(ctx, path, key: swarm_hybrid_signature::SigningKey, project, installation)` s’appuyant sur `Journal::open_paired` (clé publique complète de 1984 octets).
  - Ajout de `Accounts::is_paired(&self) -> bool`.
  - Unification des 7 écritures de `accounts.rs` (création, rotation de mot de passe, mise à jour de profil, désactivation, création/renommage/mise à jour/suppression de groupe) sur `sign_journal_change` (`sign_change_paired` en mode appairé).
  - Voie historique `Accounts::open` conservée intacte pour la préservation non destructive des bases `accounts.sqlite` existantes.
- **`rust/crates/swarm-authority/src/keys.rs`** :
  - Unification des 2 écritures de clés API personnelles (`create_key`, `revoke_key`) sur `sign_journal_change`, afin que toute clé API créée ou révoquée sur un registre `open_paired` soit signée en `Ed25519 + ML-DSA-65`.

## Matrice d’exigences

| ID | Exigence | Couverture |
| --- | --- | --- |
| `AJH-01` | Cycle complet comptes, rotation mot de passe, profils, groupes (rôles effectifs, renommage, suppression), clés API (`create_key`, `resolve_key`, `revoke_key`), sessions et persistance après réouverture sur `Accounts::open_paired` (`is_paired() == true`) | `accounts_hybrid::paired_accounts_groups_api_keys_and_sessions_persist_under_mandatory_hybrid` |
| `AJH-02` | Refus sans mutation entre modes : `Accounts::open_paired` refuse une base classique 32 o (`context`), `Accounts::open` refuse une base appairée 1984 o (`context`), et les clés fausses ou forgerons mono-moitié refusent (`context`) | `accounts_hybrid::cross_mode_and_degraded_hybrid_signatures_refuse_without_mutation` |
| `AJH-03` | Refus sans mutation sur le journal appairé de toute proposition classique, Ed25519 seul (64 o), ML-DSA seul (3309 o), 1-bit flip par moitié, greffe de moitiés sur octets différents et forgerons mono-moitié | `accounts_hybrid::cross_mode_and_degraded_hybrid_signatures_refuse_without_mutation` |
| `AJH-04` | Non-régression complète des suites existantes `accounts` et `sessions` | `accounts`, `sessions` |

## Recette portable et limites explicites

- Recette : `tools/verification/recipes/pq-authority-journal-hybrid-r1.json`.
- Limites : ce lot dote `swarm-authority::accounts::Accounts` d’un journal appairé obligatoire `Ed25519 + ML-DSA-65` sans casser ni migrer de force les bases `accounts.sqlite` en production ; le raccordement du démon CLI (`swarm-authority prepare/init/serve`) et de sa déclaration d’installation v2/hybride fera l’objet d’un lot séparé sans suppression de clés ni données existantes. `ml-dsa = "=0.1.2"` n’a pas fait l’objet d’un audit cryptographique tiers indépendant, risque borné par l’obligation simultanée d’Ed25519.
