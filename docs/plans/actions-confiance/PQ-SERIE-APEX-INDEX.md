# Index APEX — Série PQ (Post-quantique Swarm)

23 décembre 2026 · [English](../../en/plans/actions-confiance/PQ-SERIES-APEX-INDEX.md) · [File APEX](../FILE-APEX.md) · [Méthode APEX](../../../.claude/skills/apex/SKILL.md)

Index de repérage documentaire destiné aux autres discussions Swarm pour retrouver
les plans, règles, fils, branches et documents canoniques de la **série PQ**.
Cet index ne crée aucune autorisation, ne réveille aucune discussion et ne
requalifie aucune preuve : avant d’agir, relire le plan source, le registre de
supervision et l’état Git effectif.

> **Repère de numérotation :** la série compte **6 fils (`PQ 01` à `PQ 06`)**.
> Il n’existe pas de fil `PQ 07` ou `PQ 08`. Le compteur `PQ 0/8` figurant dans
> les suivis désigne les **8 critères globaux `C1–C8`** définis dans
> [SHA256-IDENTITE-CADRAGE-R1-20261209.md](SHA256-IDENTITE-CADRAGE-R1-20261209.md#critères-proposés-pour-la-livraison-future--08-vérifiés).

## 1. Règle cadre APEX pour tous les lots PQ

- **Décision de Fabrice (15 décembre 2026)**, message `01a27a35-cfab-7250-a307-b430f43ed66f` :
  chaque fil PQ actuel ou futur applique lui-même la skill APEX
  ([SKILL.md](../../../.claude/skills/apex/SKILL.md)) pour chaque mandat ou
  reprise. **Swarm 00** (`01a1b540-a5ad-76c2-b0e5-ac4187f04fd4`) supervise,
  vérifie les remises et tient le suivi commun.
- **Sources canoniques à consulter en premier :**
  - [PLAN-HARNAIS-RUST-PQ-20261214.md](../../recherche/PLAN-HARNAIS-RUST-PQ-20261214.md) — règle « APEX pour tous les lots PQ », suivi `PQ01`, `APEX H-PQ`, `C07` et `BF25 / PQ02`.
  - [REPRISE-SUPERVISION-20261115.json](reprises-veille-x-20261108/REPRISE-SUPERVISION-20261115.json) — clé `active_work.continuity_recovery.pq_apex` et entrées `pq01_*`, `pq02_*`, `pq03_*`, `pq04_*`, `pq05_*`, `bf25_*`.
  - [SUPERVISION-SWARM00-20261215.md](reprises-veille-x-20261108/SUPERVISION-SWARM00-20261215.md) — consignes actives de supervision Swarm 00.
  - [SHA256-IDENTITE-CADRAGE-R1-20261209.md](SHA256-IDENTITE-CADRAGE-R1-20261209.md) — cadrage `ID-HASH-01`, `BF25`, `PQ03-C1`, `C05/C11` et **APEX transverse SHA / SR2**.
  - [ED25519-HYBRID-INVENTAIRE-R1-20261212.md](ED25519-HYBRID-INVENTAIRE-R1-20261212.md) — inventaire Ed25519 seul et lots hybrides `H1–H8`.

## 2. Les 6 fils de la série PQ

Recensés dans `active_work.continuity_recovery.pq_apex.threads_at_decision` de
[REPRISE-SUPERVISION-20261115.json](reprises-veille-x-20261108/REPRISE-SUPERVISION-20261115.json) :

| Lot | Intitulé et thread Codex | Accusé APEX | Périmètre, branches et documents de référence |
| --- | --- | --- | --- |
| **PQ 01** | **Identité, mandat et délégation** (`01a266d1-ee1d-7930-9a20-4903c6225d27`) | `acknowledged` | `C01/C07/C11`, `PRE-02` (banc isolé C01/C11 r3 validé le 14 déc., banc VM r4 rapporté le 16 déc., exploitation ouverte), raccord `B2/C07` (branche `claude/operator-correction-receipt`, doc `docs/PQ01-C07-ENGAGEMENT.md` sur cette branche), chaîne Python lecteurs/reprise Desktop ([PQ01-READBACK.md](../../../tools/verification/PQ01-READBACK.md), recettes [pq01-desktop-readers.json](../../../tools/verification/recipes/pq01-desktop-readers.json), [pq01-desktop-measure.json](../../../tools/verification/recipes/pq01-desktop-measure.json), [pq01-desktop-generation.json](../../../tools/verification/recipes/pq01-desktop-generation.json)) et cas graphe ([boucles-graphe.md](../../../.claude/skills/reprise-mandat/references/boucles-graphe.md)). |
| **PQ 02** | **Provenance et intégrité** (`01a266d1-f540-7323-b127-9e675cf08ab9`) | `pending_next_assignment` | Revue indépendante du candidat complet **BF25** (migration SHA3-512 / Native 4 / admission v2 ; suivi PR #283 jusqu’au 22 déc. dans [PLAN-HARNAIS-RUST-PQ-20261214.md](../../recherche/PLAN-HARNAIS-RUST-PQ-20261214.md), en attente de la garde indépendante hors restauration et de l’attestation de destination CLI), suivi provenance PR #282 (`active_work.pq02_provenance_282`), branches `codex/pq02-lite-rust` et `origin/codex/pq02-swarm-lite-native`, contrats `SR1/SR2` et paquets de définition. |
| **PQ 03** | **Confidentialité et mémoire** (`01a266d1-fc23-7f92-8a86-8b6262c06da6`) | `pending_next_assignment` | Remises documentaires `PQ03-N2/N3/N4` intégrées ; **PQ03-C1** (`C1a` codec `AdmissionBinding` revu en source, `C1b` reprise d’envoi / liaison BF25 / Native 4) dans [SHA256-IDENTITE-CADRAGE-R1-20261209.md](SHA256-IDENTITE-CADRAGE-R1-20261209.md) ; documents chiffrés et clés éphémères (`PQ-P4/P5`). |
| **PQ 04** | **Accord exact et contrôle…** (`01a266d2-00e0-7d11-b566-8806bd2ab7e5`) | `pending_next_assignment` | Décision **BF-25 / D** sur `stdout` CLI et HTTP (« Retrait après D » — suspension du reliquat sous droit retiré, cible documentaire non qualifiée dans [SHA256-IDENTITE-CADRAGE-R1-20261209.md](SHA256-IDENTITE-CADRAGE-R1-20261209.md)), ordre chez le récepteur, sceau d’action en mémoire, packs et format Git. |
| **PQ 05** | **Rejeux et reprises** (`01a266d2-0829-7720-9e3a-21c10c5422d6`) | `pending_next_assignment` | Protocole **REC-01 à REC-14** après restauration (`C05/C11`, 14/14 variantes documentées et relues, 0 exécutée), frontière `S0`, mandats d’observateurs (`O-R`, etc.) dans [SHA256-IDENTITE-CADRAGE-R1-20261209.md](SHA256-IDENTITE-CADRAGE-R1-20261209.md) ; reçus natifs `SR1/SR2` et journaux de fin. |
| **PQ 06** | **Confinement, traces et…** (`01a266d2-0f71-7132-a28f-f7a059353079`) | `pending_next_assignment` | Contre-lecture `REC-01…14` et mandats `C05/C11`, remise raccord `BF-25 / PQ-P1 / PQ-P7` dans [SHA256-IDENTITE-CADRAGE-R1-20261209.md](SHA256-IDENTITE-CADRAGE-R1-20261209.md), chaîne de journal d’autorité et ancres locales/publiques. |

## 3. Plans et incréments APEX transverses de la série PQ

1. **APEX H-PQ (r2 / r3 — 14 décembre 2026)** — [PLAN-HARNAIS-RUST-PQ-20261214.md](../../recherche/PLAN-HARNAIS-RUST-PQ-20261214.md)  
   Harnais de programmation Rust postquantique (`HP0.1` à `HP0.5`) : rapprochement
   des preuves sans relancer Cargo et reçu **B2** (noyau SQLite du journal
   d’enrôlement, 14/14 cas SQLite + 5/5 régressions harnais + contre-lecture
   Swarm 00 `HP0.5`).
2. **APEX transverse — Décisions de migration SHA par usage (22–23 décembre 2026)** — [SHA256-IDENTITE-CADRAGE-R1-20261209.md](SHA256-IDENTITE-CADRAGE-R1-20261209.md)  
   Registre de **21 contrats** complétant `ID-HASH-01` et `H1–H8`, avec premier
   incrément préparé **SR2 r1 / r2** (lecteur dual de reçus natifs `SR1/SR2`,
   diff et archive privés relus par Swarm 00, qualification en attente).
3. **Jalons transverses PQ** :
   - `PQ-P1` à `PQ-P7` (dont `PQ-P7`, retrait des dépendances SHA-256, distinct
     du lot historique `P7` retiré du périmètre).
   - `PQ-SITE-01/02` (garde et rotation de procédures signées avec source de
     retrait indépendante de la restauration).
   - Suivi historique BIBA/BLP/PQ : [DAT-BIBA-BLP-execution-20261122.md](../../recherche/biba-blp-swarm-20261119/DAT-BIBA-BLP-execution-20261122.md).

## 4. Branches Git notables de la série PQ (relevé du 23 décembre 2026)

- `claude/operator-correction-receipt` — travaux `PQ01 B2/C07` et recettes `pq01-isolated-*` (dont `docs/PQ01-C07-ENGAGEMENT.md`).
- `codex/bf25-qualification-r2` (et série `codex/bf25-*`) — lots de qualification BF25 liés à `PQ02` / PR #283.
- `codex/pq02-lite-rust` et `origin/codex/pq02-swarm-lite-native` — travaux Swarm-Lite rattachés à `PQ02`.
