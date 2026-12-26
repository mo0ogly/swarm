# Index APEX — Série PQ (Post-quantique Swarm)

25 décembre 2026 · [English](../../en/plans/actions-confiance/PQ-SERIES-APEX-INDEX.md) · [File APEX](../FILE-APEX.md) · [Méthode APEX](../../../.claude/skills/apex/SKILL.md)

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

## 2. Les 6 fils de la série PQ — état technique fusionné dans `main` (25 décembre 2026)

Toutes les preuves ci-dessous portent sur des **fixtures synthétiques isolées** qualifiées sur `SWARM2`, revues indépendamment (`approve`) et validées en CI GitHub. Les voies classiques v1/v3 et les écrivains primaires `SR1` restent préservés ; aucune installation binaire locale ni gouvernance tiers externe (`PRE-01..PRE-08`) n’est revendiquée.

| Lot | Intitulé et thread Codex | État technique `main` | Périmètre fusionné, PR, SHA et recettes de référence |
| --- | --- | --- | --- |
| **PQ 01** | **Identité, mandat et délégation** (`01a266d1-ee1d-7930-9a20-4903c6225d27`) | `Fusionné main (PR #297 & #304)` | **Chaîne hybride v4 isolée + 7 sous-commandes CLI v4** (`hybrid-service-{install,resume,reconcile}` + `hybrid-personal-{enroll,observe,recover,resume}` ; `personal-confirm-v2` hors décompte) : [PR #297](https://github.com/mo0ogly/swarm/pull/297) (`5dce6fd9e8`, `personal-pending-v2.bin`, déclaration/chargeur v4, `CurrentJournal`, `HybridEnrollmentCoordinator` + `resume_pending` H0, `ObserverChallenge`, `HybridServiceArtifact`, installateur `.paea-stage-v4`, `hybrid-service-{install,resume,reconcile}` et `hybrid-personal-{recover,resume}`) et [PR #304](https://github.com/mo0ogly/swarm/pull/304) (`c779067712`, `hybrid-personal-{enroll,observe}`, revue `approve`, CI verte). Recette `pq01-isolated-c07-cli-v4` requalifiée sur `main` intégré `d3dfa703` (`r4` `a7cf19af…`, 0 écart d’entrée ; `r3` candidat `bf11fd98…`). Voies classiques v1/v3 inchangées ; historique Draft PR #296 conservé. |
| **PQ 02** | **Provenance et intégrité** (`01a266d1-f540-7323-b127-9e675cf08ab9`) | `SR2 lecteur + écrivains fusionnés main (PR #301 & #302)` | **Lecteur dual `SR1`/`SR2` SHA3-512** ([PR #301](https://github.com/mo0ogly/swarm/pull/301), `f0198c6a7a`, `VERIFIED_DEFAULT_NATIVE_PROFILE` `e6dbbf08…`, 4/4 unit + 94/94 CLI/HTTP `70786955…`) et **écrivains `SR2` + activation compagnon BF25 `custody::stage`** ([PR #302](https://github.com/mo0ogly/swarm/pull/302), `d257e726a1`, recette `native-receipt-sr2-writers` requalifiée sur `main` intégré `d3dfa703` `r5` `3e5fed08…` à 0 écart d’entrée et `r4` candidat `8d35d287…`, 6/6 `native_receipt` + 1/1 `custody`, lecture héritée `SR1` et écrivains primaires `SR1` préservés). |
| **PQ 03** | **Confidentialité et mémoire** (`01a266d1-fc23-7f92-8a86-8b6262c06da6`) | `Contrat pur fusionné main (PR #305)` | **`swarm_protection_contract::output_disclosure`** ([PR #305](https://github.com/mo0ogly/swarm/pull/305), `11c66068df`) : matrice O-D 7 surfaces fail-closed (`ProviderCli`, `ProviderHttp`, `CliReturn`, `WebResponse`, `HistoryDialogue`, `UserDiagnostics`, `InternalTraces`), révision/fraîcheur, destination canonique, dominance Bell-LaPadula, exclusions universelles secrets/révisions retirées/prompts privés ; recette `pq03-preparation-outputs` (`r2` `7d00e3c4…`, `r3` `6aedc134…`), `docs/PQ03-PQ04-CONTRATS.md`, revue 2 passes `approve`, CI 3/3 verte. |
| **PQ 04** | **Accord exact et contrôle…** (`01a266d2-00e0-7d11-b566-8806bd2ab7e5`) | `Contrat pur fusionné main (PR #305)` | **`swarm_protection_contract::effect_ordering`** ([PR #305](https://github.com/mo0ogly/swarm/pull/305), `11c66068df`) : `AgreementBinding`, `evaluate_commitment_order` (retrait avant démarrage vs après confirmation vs inconnu obligatoire sur écriture démarrée non confirmée), `reconcile_independent_effect` (validation intégrale du registre E1, détection substitution/hors-fenêtre/duplication/incomplet) ; recette `pq04-e1-ordering` (`r2` `7cf702a2…`, `r3` `dc1706a7…`), revue 2 passes `approve`, CI 3/3 verte. |
| **PQ 05** | **Rejeux et reprises** (`01a266d2-0829-7720-9e3a-21c10c5422d6`) | `Protocole REC-01..14 fusionné main (PR #306)` | **`swarm_protection_contract::restoration_protocol`** ([PR #306](https://github.com/mo0ogly/swarm/pull/306), `ab52109f6a`) : protocole post-restauration exécutable `REC-01..REC-14` avec isolation `REC-03a` et `REC-04a..d`, priorité aux échecs observés sur `Unknown`, séparation des 3 conclusions (`suspension_verified`, `effect_known`, `recovery_verified`) ; recette `pq05-restoration-rec-14` `r2` (`20285bb0…`, **14/14** `rec_01..rec_14`), `docs/PQ05-PQ06-CONTRATS.md`, revue 2 passes `approve`, CI 3/3 verte. |
| **PQ 06** | **Confinement, traces et…** (`01a266d2-0f71-7132-a28f-f7a059353079`) | `Conservation traces fusionnée main (PR #306)` | **`swarm_protection_contract::trace_conservation`** ([PR #306](https://github.com/mo0ogly/swarm/pull/306), `ab52109f6a`) : modèle 3 niveaux (`ActorIntent`, `TransportEvent`, `ReceiverEffect`), chaîne SHA3-512 domaine `SWARM-PQ06-TRACE-V1\0` anti-lacunes/réordonnancement/substitution, réconciliation des reçus absents/tardifs sans rejeu, séparation des rôles `PRE-07` (6 paires + chevauchement indirect) ; recette `pq06-trace-conservation` `r2` (`5ac3a0f9…`, **3/3**), revue 2 passes `approve`, CI 3/3 verte. |

## 3. Plans et incréments APEX transverses de la série PQ

1. **APEX H-PQ (r2 / r3 — 14 décembre 2026)** — [PLAN-HARNAIS-RUST-PQ-20261214.md](../../recherche/PLAN-HARNAIS-RUST-PQ-20261214.md)
   Harnais de programmation Rust postquantique (`HP0.1` à `HP0.5`) et reçu **B2** (noyau SQLite du journal d’enrôlement).
2. **APEX transverse SHA / SR2 (22–25 décembre 2026)** — [SHA256-IDENTITE-CADRAGE-R1-20261209.md](SHA256-IDENTITE-CADRAGE-R1-20261209.md)
   Lecteur dual `SR1`/`SR2` SHA3-512 ([PR #301](https://github.com/mo0ogly/swarm/pull/301), `f0198c6a7a`) et écrivains `SR2` + compagnon BF25 `custody::stage` ([PR #302](https://github.com/mo0ogly/swarm/pull/302), `d257e726a1`) fusionnés dans `main` ; écrivains primaires `SR1` maintenus intacts pour compatibilité de l’ensemble des recettes existantes.
3. **Jalons transverses PQ** : `PQ-P1` à `PQ-P7`, `PQ-SITE-01/02`, et suivi historique [DAT-BIBA-BLP-execution-20261122.md](../../recherche/biba-blp-swarm-20261119/DAT-BIBA-BLP-execution-20261122.md).

## 4. Branches Git notables de la série PQ

- `pq01/c07-hybrid-v4-main`, `pq/pq01-hybrid-personal-cli-main`, `pq/sr2-native-receipt-reader-main`, `pq/sr2-native-receipt-writers-main`, `pq/pq03-pq04-contracts-main`, `pq/pq05-pq06-contracts-main` — toutes fusionnées dans `main` (PR #297, #301, #302, #304, #305, #306).
- `claude/operator-correction-receipt` (historique Draft PR #296), `codex/bf25-qualification-r2`, `codex/pq02-lite-rust`, `origin/codex/pq02-swarm-lite-native`.
