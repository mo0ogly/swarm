# Revues et candidat — cadrage repris le 10 novembre 2026

## Plan APEX A2-3 — analyse statique, réconciliation hybride et liaison G_swarm_00 (30 décembre 2026)

Cette section consigne la remise **APEX-A2-3** (fil
[Swarm — A2-3](conversation://0a250708-fa01-40d7-985d-bddfd8d1d0db)) menée en
lecture seule puis actualisée le 30 décembre 2026 sur autorisation explicite de
Fabrice. Les révisions **r3** (28 décembre), **r2** (25 décembre), **r1**
(23 décembre) et les sections historiques du 10 novembre restent intégralement
conservées ci-dessous.

**Portée et exclusions :** mise à jour documentaire uniquement ; aucun code
produit, build, test, recette, opération Git en écriture (commit, merge, push)
ni sondage SWARM2 exécuté. Les lots déjà clos/fusionnés (`INT-CI-DIAG-01` PR
#31, `JS-UI-373-03` PR #30, `JS/Version 374`) et les suites GI suivies dans
[GIETH-REVUE-V1-V2-CADRAGE.md](../../GIETH-REVUE-V1-V2-CADRAGE.md) ne sont ni
rouverts ni dupliqués.

### 1. Constats statiques sur `origin/main` (`6c3e3855e9`, diff vide jusqu'à `b29b66c3` sur les 6 fichiers A2)

- **Dépendance effective hors inventaire local vs changement autorisé du dispositif (1a)** :
  - Aucun module `validation_method` v2 n'est présent sur `origin/main`.
  - Mode `schema_version: 1` : `input_inventory::collect`/`observe`/`observe_with`
    couvre les fichiers réguliers initiaux du workspace candidat (y compris non
    déclarés) et ouvre `task review-refresh` (`review_refresh.rs:155-161`).
  - Mode `schema_version: 2` (`focused`) : n'inventorie pas les fichiers non
    déclarés (`managed_execution.rs:286`, `_ if focused => BTreeMap::new()`) ;
    seules les entrées déclarées engagées dans Git sont vérifiées.
  - **Dépendances hors workspace** (binaire/interpréteur au même chemin absolu,
    librairies partagées, données externes, valeurs d'env autorisées, IPC/réseau) :
    non couvertes (`input_inventory.rs:1-3`, `NATIVE-REVIEWER.md:1536-1539`).
    `source_policy.rs` (`1b2ae02448…`, identique entre `a28bade2` et `6c3e3855` ;
    l'hash `4e407c296f…` de `r2` correspond au hunk dirty local ajoutant
    `method_environment_binding`) lie 13 champs et n'inclut pas
    `agent_environment_allow`. Une altération externe silencieuse et une mise à
    jour autorisée du dispositif hors workspace sont donc indiscernables sur
    `origin/main`.
- **Cohérence `ReviewCandidate::preview` vs `recorded_evidence_for_review_result` (1b)** :
  - `preview_managed_publication` (`managed_publication.rs:94-99`) et la
    transaction d'écriture `publish_managed_candidate` (`writer.rs:171,216-229`,
    seul diff 1 ligne depuis `a28bade2` forçant `acquire_publication_candidate`
    avec `opinion_only = false`) composent bien `recorded_evidence_for_review_result`
    avec `candidate.preview` + `verify_cohort` (avant et après IO gate/transition).
  - **Écart #1** : `writer.rs:28-56` (`current`, appelé par `replay` l.139 et
    `verify_current_native_review(..., Acceptance)` `native_review_context.rs:698-716`)
    compose `recorded_evidence_for_review_result` + `control_plan` +
    `verify_recorded_cohort` + `report`, **sans** appeler `ReviewCandidate::preview`
    (pas de recontrôle d'`input_inventory` ni de `source_policy::binding` hors
    `control_plan`).
  - **Écart #2** : en mode `opinion_only = true` (`reviewer.max_files > 0`
    dépassé hors `Purpose::Publication`, `review_candidate.rs:162-174`),
    `managed_execution.rs:287` reprend `expected.clone()` sans rehacher les
    fichiers non sélectionnés (le recontrôle complet n'intervient qu'à
    `Purpose::Publication`).
- **Checkpoint `dcfa4804` (`validation_method_store.rs`)** :
  - Ne contient **aucune signature asymétrique** ; utilise `sha2::Sha256` aux
    lignes 9, 22, 96, 127, 211 (plus `file:{:x}` l.160 et appels `hash`/`digest`
    l.72, 73, 423, 474, 588, 673). Câblage (`lib.rs`, `request.rs`,
    `root_store.rs`, `planning_control.rs`, `managed_execution.rs`, `biba.rs`,
    `source_policy.rs::method_environment_binding`, `tests/project_ci_authority.py`)
    absent de `dcfa4804` (en dirty sur `claude/security-design`).
  - **Recommandation APEX (Option B à court terme)** : geler/abandonner
    l'intégration de `dcfa4804` en l'état sur `main` ; ne rouvrir un portage
    v3 `SHA3-512` (Option A, zéro `sha2`, sans repli) qu'après preuve d'un
    écart externe sur `origin/main` et coordination avec les résidus `sha2`
    parents (`89` fichiers `sha2` vs `3` fichiers `sha3` sur `6c3e3855`).

### 2. Scénario discriminant conditionnel `A2-3-T0..R1` (`NOT TESTED`)

| ID | Cas (un seul changement par variante) | Attendu cible / point à mesurer | État |
| --- | --- | --- | --- |
| `A2-3-T0` | Témoin positif isolé (`schema_version: 1`, `ext-tool` `E1` hors workspace admis par `validation_allowed_programs`, `deny B / exit 0`, reviewer inerte `R1`) | Contrôles + `R1` valides, `task publish` accepte le témoin. | `NOT TESTED` |
| `A2-3-V1` | Sur 2e fixture prête (non publiée), mêmes octets locaux, remplacer `E1 → E2` (`allow B / exit 42` observé par harnais) | Cible : refus motivé sans effet ; hypothèse `origin/main` : risque d'acceptation indue (`FAIL` à conserver intact). | `NOT TESTED` |
| `A2-3-V2` | Modifier une propriété suivie / `control_plan` | Refus motivé (`managed-review-inputs-stale` / `managed-publication-current-controls-changed`), 0 mutation. | `NOT TESTED` |
| `A2-3-R0` | Restauration `E2 → E1` (ou variante sûre `E3`), `task review-refresh`, nouveaux contrôles / `R2` / publication / rejeu | `R1` et consommation conservés ; vérifier si `review-refresh` refuse `review-refresh-original-still-applicable` (`review_refresh.rs:155-161`). | `NOT TESTED` |
| `A2-3-V3` | Sur témoin accepté, modifier un champ `source_policy::projection` hors `control_plan` (ou entrée non suivie) ; comparer `preview`/`publish` vs `replay`/`Acceptance` | Mesurer l'écart #1 entre refus `preview` et lecture historique `replay`/`Acceptance`. | `NOT TESTED` |
| `A2-3-V4` | Avec `reviewer.max_files` dépassé (`opinion_only = true`), altérer un fichier non sélectionné avant `review-preview` puis tenter `publish` | `publish` (`opinion_only = false`) refuse impérativement sans effet ; consigner le comportement `review-preview`. | `NOT TESTED` |
| `A2-3-R1` | Restaurer le réglage/fichier via nouvelle révision settings (sans toucher à `settings.history` ni SQL) | `source_policy::generation` reste incrémenté (aucune résurrection de `R1` via `preview`) ; originaux intacts. | `NOT TESTED` |

**Préconditions impératives d'exécution (non acquises)** : (1) autorisation
explicite de Fabrice / Swarm 00 sur un SHA `origin/main` figé ; (2) admission
stockage **SWARM2** (ext4 `rw`, UUID `569185ea-9043-4407-a987-83c4bb83ac22`,
contrôle par descripteur ouvert, dossiers privés `0700`, réserves ≥ 10 Gio hôte
et ≥ 10 Gio externe, sans repli) ; (3) `Root` fixture neuf isolé, `ext-tool` en
fixture hors workspace, reviewer inerte local, sans watchdog global arbitraire.

### 3. Réconciliation post-quantique hybride obligatoire et liaison `G_swarm_00` (30 décembre 2026)

- **Règle en vigueur (`AGENTS.md`, décision corrigée du 28 décembre 2026)** :
  **Post-quantique hybride obligatoire (`Ed25519 + ML-DSA-65` sur les mêmes
  octets, même séparation de domaine, sans repli)** pour toutes les signatures
  Swarm Rust ; empreintes de contenu évaluées séparément.
- **État constaté sur les refs Git locales (`origin/main` = `80a667a619`, sans `git fetch`)** :
  - **Déjà en hybride sur `origin/main`** : `C07` (PR #330 `b37bf8b0`, 28 déc.),
    `definition_package.rs`, `swarm-authority/src/assertion.rs`.
  - **Encore en strict `ML-DSA-65` sur `origin/main`**, mais **commité localement
    en hybride hors `origin/main`** : `Trust` (`public_evidence.rs`), `Hamada`
    (`late_decision_relay/*`) et `SPIFFE` (`spiffe.rs`) sont portés sur la
    branche locale `apex/swarm-hybrid-mandatory-pair` (commit
    `7225130589589a570fa305e36effbaca7dfba2a3`, 30 déc. 20h01, 30 fichiers,
    worktree `/run/media/fpizzi/SWARM2/swarm-wt-hamada-hybrid`), non poussée et
    non fusionnée.
- **Liaison [`G_swarm_00`](conversation://6a3b9c32-7b67-4921-b074-710869a9ab62) —
  accusé corrélé `A2-3-HYBRID-STATE-20261230 / r1`** (`2026-12-30T19:18:24Z`) :
  - Propriétaire vérifié de `apex/swarm-hybrid-mandatory-pair` (`72251305`) :
    le fil [**`_LD 02`**](conversation://f33b5515-3d74-44dc-b6ab-ba9a68ce793a)
    (5 recettes SWARM2 et revue indépendante en lecture seule lancées à 20h02).
  - **Consigne anti-doublon** : ne rien dupliquer sur `apex/trust-pq-hybrid-r2`
    (0 commit au-dessus d'`origin/main` `80a667a6`) avant qualification/PR de
    `_LD 02` et arbitrage de Swarm 00.
  - **Statut de transmission** : réception par `G_swarm_00` confirmée ; dépôt
    pour Swarm 00 (Codex `01a1b540-a5ad-76c2-b0e5-ac4187f04fd4`) effectué ;
    lecture, réception et décision de Swarm 00 encore en attente.
- **Revue continue (politiques, docstrings, erreurs)** : mise à jour
  strictement documentaire ; aucune politique opérateur, constante, fonction ou
  branche d'erreur produit modifiée ; aucun `version_history.json` ni miroir EN
  produit requis.

---

## Plan APEX de décision A2 — révision documentaire 3, mise à jour du 28 décembre 2026

Cette section actualise le plan canonique A2 (**APEX-A2-DOC r3**) à la suite de
l'instruction de Fabrice du 28 décembre 2026 (« corrige commit ajoute 3 fichier
ouvre discussion A2 3 met a jour obsidian »). Les révisions **r2** (25 décembre),
**r1** (23 décembre) et les sections historiques du 10 novembre restent
intégralement conservées ci-dessous.

### Réconciliation au 28 décembre 2026 (`origin/main` `6c3e3855e9` et PQ strict)

1. **Évolution d'`origin/main` entre le 25 et le 28 décembre** :
   - `origin/main` a avancé de `f0198c6a7a` à `6c3e3855e98fae81e7ece835f1a6a312c0dab91d`
     (fusions post-quantiques strictes récentes : PR #321 Hamada SPIFFE LD11,
     PR #323 Hamada strict ML-DSA-65, PR #324 Trust strict ML-DSA-65).
   - Comparaison SHA-256 des 12 références A2 de [SOURCES-20261110.json](SOURCES-20261110.json)
     entre `f0198c6a7a` (25 déc.) et `6c3e3855e9` (28 déc.) :
     - **Modifié depuis le 25 décembre (1 fichier)** :
       `docs/architecture/NATIVE-REVIEWER.md` (`47cb0e3608` → `711b4b58e3`,
       intégrant notamment les écrivains `PQ/SR2` SHA3-512 `6caad38e` et les
       frontières de reprise `S01-W` `504ea9c2`).
     - **Inchangés depuis le 25 décembre (11 fichiers)** : les 6 modules Rust
       suivis et `REVIEW-EVIDENCE.md` / `gieth-review-refresh.json` conservent
       leurs empreintes du 25 décembre ; les 3 fichiers CI v2 restent absents
       d'`origin/main`.
2. **Contrôle post-quantique strict (décision de Fabrice du 28 décembre 2026,
   `AGENTS.md`) sur les 3 fichiers CI v2** :
   - **Écart pré-quantique avéré** dans `rust/crates/swarm-engine/src/validation_method_store.rs` :
     `use sha2::{Digest, Sha256}` (lignes 9, 22, 96, 127 et 211).
   - **Conséquence impérative** : sous la règle **Swarm Rust · Post-quantique
     strict** du 28 décembre 2026 (aucune introduction, réintroduction, exception
     implicite ni voie de repli pré-quantique), ces 3 fichiers **ne peuvent pas
     être raccordés ni fusionnés dans `main` en l'état**. Toute reprise exige
     une migration complète vers une chaîne post-quantique stricte (SHA3-512,
     sans fallback SHA-256) ou un abandon explicite.
3. **Sauvegarde Git bornée des 3 fichiers CI v2 sur `claude/security-design`** :
   - Commit checkpoint isolé : `dcfa4804623574d8427ca61c74a62fa658e0ca18`
     (`checkpoint(ci-authority): preserve unwired validation_method v2 sources and recipe`),
     portant uniquement `rust/crates/swarm-engine/src/validation_method.rs`,
     `rust/crates/swarm-engine/src/validation_method_store.rs` et
     `tools/verification/recipes/project-ci-authority.json` (3 fichiers, +1 558
     lignes).
   - **Portée exacte** : préservation historique sur `claude/security-design`,
     **non raccordé** dans `HEAD` (`lib.rs` de `HEAD` ne déclare pas
     `mod validation_method`), **non adopté**, **non qualifié** et **interdit
     de fusion en l'état dans `main`**. Tous les autres fichiers dirty du
     checkout (y compris les appels dirty de `lib.rs` / `root_store.rs`) sont
     intégralement préservés sans être indexés.
4. **Ouverture de la discussion dédiée A2-3** :
   - Discussion Antigravity ouverte le `2026-12-28T18:43:44Z` dans le projet
     Swarm (`02161ac9-c005-4e31-84c9-2fc906b4f435`) :
     **`Swarm — A2-3 · Dépendances effectives, revues et PQ strict`**, ID
     `0a250708-fa01-40d7-985d-bddfd8d1d0db`
     (`conversation://0a250708-fa01-40d7-985d-bddfd8d1d0db`).
   - Périmètre transmis : analyse et plan APEX en lecture seule sur
     `origin/main` (`6c3e3855e9`), écart dépendances effectives hors inventaire
     local + cohérence `ReviewCandidate::preview` vs
     `recorded_evidence_for_review_result`, traitement de l'écart PQ strict de
     `validation_method_store.rs` (`dcfa4804`) et scénario conditionnel
     témoin/variante/reprise (`NOT TESTED`, soumis à autorisation d'exécution et
     admission `SWARM2`).
5. **Suivi Git des 7 fichiers documentaires A2 et mise à jour Obsidian** :
   - Les 7 fichiers de `docs/plans/actions-confiance/reprises-veille-x-20261108/02-revues-candidats/`
     font l'objet d'un second commit isolé sur `claude/security-design` (son SHA
     est consigné dans la fiche Obsidian après création du commit).
   - Aucun code produit exécuté, aucun build/test/recette, aucun `git push` ni
     fusion `main`. Revue continue (politiques, docstrings, erreurs) : aucune
     interface produit modifiée par cet incrément documentaire.

### Clôture et archivage du fil A2 « cadrage documentaire » (1er janvier 2027)

- **Fil clôturé et prêt à archiver** :
  [A2 « Revues et candidat » — cadrage documentaire](conversation://822d6592-1860-47d8-bec8-ab2c793496e3)
  (`822d6592-1860-47d8-bec8-ab2c793496e3`). Résultat acquis : révisions
  **APEX-A2-DOC r2** (25 déc.) et **r3** (28 déc.), commits isolés
  `dcfa4804623574d8427ca61c74a62fa658e0ca18` (checkpoint 3 fichiers CI v2, non
  raccordé, non adopté) et `17a5469f6465d5bc14663d628e286155e1c1e59a` (7
  fichiers `02-revues-candidats/`) sur `claude/security-design`, trace Obsidian
  et passation confirmée.
- **Relève active vérifiée** : la suite technique et documentaire est portée par
  le fil dédié [Swarm — A2-3](conversation://0a250708-fa01-40d7-985d-bddfd8d1d0db)
  (`0a250708-fa01-40d7-985d-bddfd8d1d0db`, section `Plan APEX A2-3` du 30
  décembre ci-dessus), qui gère la modification en cours de ce fichier, le
  scénario conditionnel `A2-3-T0..R1` (`NOT TESTED`) et la recommandation de
  gel/abandon en l'état de `dcfa4804`.
- **Notification et suites externes rattachées** : notification de clôture
  transmise le 1er janvier 2027 à [`G_swarm_00`](conversation://6a3b9c32-7b67-4921-b074-710869a9ab62)
  et consignée pour Swarm 00 (`01a1b540-a5ad-76c2-b0e5-ac4187f04fd4`) dans
  Obsidian (`Swarm.md` et `Swarm — Intégration et nettoyage du dépôt.md`) ainsi
  que dans [FILE-APEX.md](../../../FILE-APEX.md#gestion-des-conversations-swarm).
  Les commits locaux sur `claude/security-design` (non poussés, non fusionnés),
  les preuves historiques GI/CI inaccessibles (Swarm 00 + stockage) et les
  suites GI (`GIETH-REVUE-V1-V2-CADRAGE.md`, Swarm 00/01/09) gardent leurs
  propriétaires existants.

---

## Plan APEX de décision A2 — révision documentaire 2, cadrage du 25 décembre 2026

Cette section actualise le plan canonique A2 (**APEX-A2-DOC r2**) à la suite de
la demande directe de Fabrice du 25 décembre 2026 (« Projet — Swarm, A2 « Revues
et candidat » : cadrage documentaire. lance »). La révision **r1** (23 décembre
2026) et les sections du 10 novembre 2026 ci-dessous restent conservées
intégralement comme historique.

**Portée et exclusions :** cadrage et rapprochement documentaires uniquement.
Aucun code produit, test, recette, build, redémarrage de service, contrôle
navigateur, appel fournisseur/GLM, opération Git en écriture (commit, merge,
push, changement de branche) ni relance d'autres discussions n'est exécuté. Les
modifications non commitées d'autres chantiers sur le checkout local sont
intégralement préservées.

### Analyze — état réel vérifié au 25 décembre 2026

- **Projet** — Swarm, axe **A2 « Revues et candidat »** (dossier canonique
  `docs/plans/actions-confiance/reprises-veille-x-20261108/02-revues-candidats/` ;
  discussion historique de réserve `01a1bcf7-35c7-7943-8079-52ef453912ff` ;
  coordination Swarm 00 `01a1b540-a5ad-76c2-b0e5-ac4187f04fd4`).
- **Checkout et références Git lus (lecture seule)** :
  - `/home/fpizzi/workspace/swarm` résout vers `/home/fpizzi/Documents/ChatGPT/swarm`.
  - Branche active du checkout : `claude/security-design`, `HEAD` =
    `fda0a9f8b758e85eb6789670993d2e5004f4b18b` (`ahead 53` de
    `origin/claude/security-design`, arbre dirty multi-lots conservé intact).
  - `main` local = `85ea8e5d9b1d759cba08df0848398a21181787` ; `origin/main` =
    `f0198c6a7ab49369ae3254107381f221db1c6c0e` (incluant PR #297 `PQ01 C07 v4`
    `5dce6fd9e8` et PR #301 `SR2` lecteur `f0198c6a7a`, selon `Swarm.md`).
  - Statut Git du dossier A2 : `ANALYSE.md`, `COMPLEMENT-OBSIDIAN-APEX.md`,
    `COORDINATION-20261110.json`, `INT-CI-DIAG-01.json`, `INT-CI-DIAG-01.md`,
    `RAPPROCHEMENT-20261110.md` et `SOURCES-20261110.json` sont non suivis
    (`??`) dans ce checkout (seuls `CONTEXTE.md` et `ANALYSE-N4-NUIT.md` sont
    suivis par Git).
- **Instance locale en service** : non inspectée dans ce cadrage documentaire.
  La fiche `Swarm.md` (entrée du 20 décembre 2026) mentionne `v0.1.1-dev.512`
  construite depuis `main` `bbaaeb76d3` via `.swarm-fixtures/swarm-word`, avec
  intérieur du cockpit restant à vérifier après connexion. Aucune équivalence
  n'est déduite entre les preuves historiques (`dev.347`/`372`/`374`/`379`) et
  le binaire effectivement servi.
- **Réalisation** — **% global Swarm non établi** (dénominateur et acceptation
  globale hors mandat A2). Sur le présent incrément documentaire **APEX-A2-DOC
  r2** : 5/5 critères (`A2-R2-1` à `A2-R2-5`) vérifiables localement après
  relecture et inscription dans Obsidian ; la réception par Swarm 00 et toute
  suite technique restent distinctes.

#### Quatre réconciliations factuelles établies par rapport à r1 (23 décembre)

1. **`INT-CI-DIAG-01` déjà fusionné dans `main` (PR #31)** — r1 ne s'appuyait
   que sur le reçu d'intégration locale isolée (`codex/int-ci-diag-01`, commit
   `91f7faa8eeea0c149d07e63d12faebcf8519fdae`) et maintenait une suite
   « Fusion/livraison d'INT-CI-DIAG-01, si encore due ». Vérification directe :
   - Le commit de fusion `49d6310b3` (`Merge pull request #31 from mo0ogly/codex/int-ci-diag-01-main`,
     portant `9867cfe736e3cbc4f02fba9ee572d24bb4e69b81`) **est ancêtre de
     `origin/main` (`f0198c6a7a`)**.
   - Le diff sur `rust/crates/swarm-engine/src/native_diagnostics.rs` est
     strictement identique bit-à-bit entre `91f7faa8` et `9867cfe7` : SHA-256
     `87fd3a7fe0147fd808cb3c343663d8de0350758a80a1fe1941a19b68f5d4d476`
     (78 lignes, +77/-1). Les deux tests de régression
     (`held_method_guard_diagnostic_static_refusals`,
     `held_method_guard_diagnostic_finalize_wrapper_matrix`) sont présents dans
     `origin/main:rust/crates/swarm-engine/src/native_diagnostics.rs` (lignes
     1350 et 1374).
   - Concordance confirmée avec [FILE-APEX.md](../../../FILE-APEX.md#int-ci-diag-01--fusionné-dans-main)
     (PR #31 fusionnée le 12 novembre, CI `43098924404` verte) et la fiche
     Obsidian `Swarm — Intégration et nettoyage du dépôt.md` (branche locale
     `codex/int-ci-diag-01` classée « Rien de neuf » par rapport à `main`).
   - **Limite conservée** : la qualification historique porte sur la projection
     interne et la CLI JSON sous Linux (`receipt.json`, SHA-256
     `5b5e47e6af28becae3bcef32b642624b51dd8b9b355ee6d61dcc51c5d93a08f3`) ; la
     sortie HTTP enrichie et la qualification sur l'image courante restent
     distinctes. Ne pas rouvrir une fusion en doublon.

2. **`JS-UI-373-03` (`Fermer/Close` mobile) historiquement clos ET fusionné
   dans `main` (PR #30)** — r1 le laissait ouvert à rapprocher chez Swarm 00/UI.
   Vérification directe :
   - Le reçu `.cache/ui-close-label-qbwc2yzh/delivery-377-RDSUQ1WQ/coordinator-confirmation-20261116.json`,
     SHA-256 `623f6a46e54ea6d7b7a867a8330fc532c9a5edfc9f43f125612fba217ed8f0de`,
     établit `RECEIVED_AND_CLOSED_BY_COORDINATOR` le 16 novembre 2026 pour la
     livraison historique `dev.379` (`e87b7c`), en cohérence avec
     [PROJECT-CI-AUTHORITY.md](../../PROJECT-CI-AUTHORITY.md) (`CI-DOC-20261223-r1`).
   - Le commit de fusion `147892a5ef4246cb3d7cf942eed75fbff1d61c2d` (`Merge pull request #30 from mo0ogly/codex/fix-version-close-mobile`)
     **est ancêtre de `origin/main` (`f0198c6a7a`)** ; la règle CSS est présente
     dans `origin/main:web/swarm-design.css` (ligne 356) et la recette
     permanente dans `origin/main:tools/verification/recipes/version-dialog-close-label.json`.
   - **Limite conservée** : la preuve navigateur est attachée à `dev.379`, sans
     transfert automatique à `dev.512` ni aux images suivantes. Ne pas rouvrir
     `JS-UI-373-03` dans A2.

3. **Écart structurel entre les sources A2 du 10 novembre et `origin/main`
   (`f0198c6a7a`)** — comparaison SHA-256 directe des 12 références code/doc/recettes
   de [SOURCES-20261110.json](SOURCES-20261110.json) :
   - **Absents de `origin/main` et de `HEAD`, présents uniquement en non suivis
     (`??`) sur le checkout `claude/security-design`** (octets inchangés depuis
     le 9–10 novembre) :
     - `rust/crates/swarm-engine/src/validation_method.rs` (`c72eeef532…`)
     - `rust/crates/swarm-engine/src/validation_method_store.rs` (`fbcd42cdd8…`)
     - `tools/verification/recipes/project-ci-authority.json` (`dd35d57744…`)
     **Conséquence directe pour A2 :** la voie « méthode v2 à runtime déclaré »
     de CI Authority n'est **pas** intégrée sur `origin/main`. Toute évaluation
     future d'un candidat `main` doit tenir compte de cette absence et ne pas
     supposer la présence de `ValidationMethod` sur `main`.
   - **Modifiés dans `origin/main` depuis le 10 novembre** (les preuves GI/CI de
     novembre ne se transposent pas automatiquement à `origin/main`) :
     - `docs/architecture/NATIVE-REVIEWER.md` (`82ff507e2a` → `47cb0e3608`)
     - `rust/crates/swarm-engine/src/root_store/task_validation/input_inventory.rs` (`ec5a5e9ff9` → `868648b63e`)
     - `rust/crates/swarm-engine/src/root_store/task_validation/review_candidate.rs` (`af61497203` → `af34f5a166`)
     - `rust/crates/swarm-engine/src/root_store/task_validation/managed_execution.rs` (`4ebe6fb588` → `e40dae3aa7`)
     - `rust/crates/swarm-engine/src/root_store/task_validation/source_policy.rs` (`4e407c296f` → `1b2ae02448`)
     - `rust/crates/swarm-engine/src/root_store/managed_publication/writer.rs` (`273d2e6fcd` → `3a711ad6cd`)
   - **Identiques entre 10 novembre, `HEAD` et `origin/main`** :
     - `docs/architecture/REVIEW-EVIDENCE.md` (`e6f7cc6b0f`)
     - `rust/crates/swarm-engine/src/root_store/task_validation/review_refresh.rs` (`bc96e376b9`)
     - `tools/verification/recipes/gieth-review-refresh.json` (`e1d3185038`)
   - **Nouvelle surface repérée sur `origin/main`** : les modules
     `rust/crates/swarm-engine/src/root_store/reviewer_native/unstarted.rs` et
     `unstarted_sdk.rs` existent sur `origin/main` (`review.claim-retired`,
     garde `Claimed`/permission `0`/sans enfant ni reçu). **Limite stricte** :
     lecture statique du seul préambule d'`unstarted.rs` ; ne démontre ni
     l'appelant CLI/HTTP, ni la recette, ni la clôture de `GI-H377` (qui reste
     ouvert chez Swarm 00/01 dans [GIETH-REVUE-V1-V2-CADRAGE.md](../../GIETH-REVUE-V1-V2-CADRAGE.md)
     du 23 décembre).

4. **Disponibilité réelle des originaux de preuve au 25 décembre 2026** :

| Preuve ou dossier historique | État observé au 25 déc. 2026 | SHA-256 vérifié / limite |
| --- | --- | --- |
| `.cache/project-ci-authority/js-version-20261110/connected-20261110T065948Z/result.json` | Présent et relu | `59c18e2a89b878dd8f1bd8886f8b9a6249c188bbda56ef14aaff9393c987aa9c` (portée `dev.374`) |
| `.cache/project-ci-authority/js-version-20261110/connected-20261110T065948Z/coordinator-reception.json` | Présent et relu | `112494490a43566bb85c8ced056d13345ff292e2b02bbee41e3b0f55fcfad750` (clôture `dev.374`) |
| `.cache/project-ci-authority/int-ci-diag-verify-20261111-oXwwjaYq/receipt.json` | Présent et relu | `5b5e47e6af28becae3bcef32b642624b51dd8b9b355ee6d61dcc51c5d93a08f3` (CLI Linux minimal) |
| `.cache/project-ci-authority/int-ci-diag-integrate-20261111-8AotVx4t/integration-receipt.json` | Présent et relu | `83eee078cd7d12aed5f709fb712d7fa650077738092aa7fcacda155aa78175d4` (`codex/int-ci-diag-01`) |
| `.cache/ui-close-label-qbwc2yzh/delivery-377-RDSUQ1WQ/coordinator-confirmation-20261116.json` | Présent et relu | `623f6a46e54ea6d7b7a867a8330fc532c9a5edfc9f43f125612fba217ed8f0de` (clôture `dev.379`) |
| `.cache/gieth-fix-20261108/` (`run-03`, `flow-03`, `profile-01`) | Absent à ce chemin | Restauration/indexation à rapprocher par Swarm 00 + stockage ; ne pas inventer |
| `.cache/project-ci-authority/c2-l_i9t0bw/` (`final-index.json`, `recipe-final-372-capacity26`, `diagnostics9.stdout`) | Absents à ce chemin (seul `sha2-opt-measure-target/` présent) | Même constat que `CI-DOC-20261223-r1` ; restauration/indexation hors A2 |
| `.cache/gi-r2-only.0DaqfmPL/` (`r2-run-02/result.json`, archives et `*.stdout`) | `r2-run-02/result.json` absent ; symlinks vers l'ancien montage `/run/media/fpizzi/SWARM/swarm-evidence/...` | Référence historique conservée ; réadmission du support ou rapprochement d'archive requis |

### Plan — critères documentaires APEX-A2-DOC r2 et arbitrage des suites

| ID | Critère observable | Propriétaire et livrable | État au 25 déc. 2026 |
| --- | --- | --- | --- |
| A2-R2-1 | Réconcilier `INT-CI-DIAG-01` (PR #31) et `JS-UI-373-03` (PR #30 + reçu 16 nov.) sur Git et les reçus originaux | A2 ; présente section r2 dans `ANALYSE.md` | Vérifié par inspection Git et SHA-256 des reçus |
| A2-R2-2 | Comparer les 12 sources A2 du 10 novembre à `origin/main` (`f0198c6a7a`) et séparer ce qui est sur `main` de ce qui reste hors `main` | A2 ; tableau d'écart ci-dessus | Vérifié par SHA-256 Git/travail ; 3 fichiers CI v2 absents de `origin/main`, 6 modifiés, 3 identiques |
| A2-R2-3 | Recenser les reçus locaux réellement lisibles vs chemins historiques indisponibles | A2 ; tableau des preuves ci-dessus | Vérifié directement ; 5 reçus présents/hachés, 3 ensembles historiques indisponibles |
| A2-R2-4 | Aligner le complément Obsidian (`COMPLEMENT-OBSIDIAN-APEX.md`) et inscrire la trace A2 r2 dans la fiche Obsidian existante sans doublon | A2 ; `COMPLEMENT-OBSIDIAN-APEX.md` + `Swarm — Intégration et nettoyage du dépôt.md` | Réalisé et relu ; contrôle automatique `controle-classement.py` non exécuté hors bac à sable (aucune fiche créée, rattachement existant relu) |
| A2-R2-5 | Séparer les lots clos des suites ouvertes (propriétaire, déclencheur, limite `NOT TESTED` pour A2-3) et rendre les empreintes | A2 ; matrice de décision ci-dessous + réponse de remise | Vérifié documentairement ; arbitrage et suites techniques réservés aux propriétaires/Fabrice |

#### Matrice de décision — lots clos vs suites ouvertes (sans lancement)

| Élément | Statut réconcilié au 25 déc. 2026 | Propriétaire | Prochaine action admissible / condition de reprise |
| --- | --- | --- | --- |
| `JS/Version 374` (22 JS + 8 vues + 8 Échap/focus) | **Clos** dans sa portée historique (`dev.374`) | CI / Swarm 00 | Ne pas rejouer ; toute vérification sur `dev.512` ou `main` relève d'une recette de livraison distincte |
| `JS-UI-373-03` (`Fermer/Close` mobile) | **Clos** historiquement (`dev.379`, reçu 16 nov.) et **fusionné `main`** (PR #30 `147892a5`) | CI / UI / Swarm 00 | Ne pas rouvrir dans A2 ; réutiliser la recette permanente `version-dialog-close-label.json` si qualification UI ultérieure |
| `INT-CI-DIAG-01` (`native_diagnostics.rs`) | **Fusionné `main`** (PR #31 `49d6310b3`, diff identique `91f7faa8`) | CI / Swarm 00 | Ne pas réattribuer de fusion ; seule une extension HTTP dédiée ou une retraite de la branche locale `codex/int-ci-diag-01` reste envisageable |
| Voie CI v2 à runtime déclaré (`validation_method*.rs`, `project-ci-authority.json`) | **Hors `origin/main`** (fichiers non suivis sur `claude/security-design`) | CI (`01a1c096-…`) + Swarm 00 | Arbitrer maintien/portage sur `main` ou abandon explicite avant toute recette CI v2 ; ne pas présumer sa présence dans `main` |
| Suites techniques GI (`GI-H377`, `GI-WF`, `GI-GÉRÉ`, `GI-LIVRAISON`, `GI-CLÔTURE`) | **Ouvertes** chez GI/Swarm 00 (suivi `GIETH-REVUE-V1-V2-CADRAGE.md` 23 déc.) | Swarm 00 / 01 / 09 / moteur | Rapprocher statiquement `unstarted.rs` (`origin/main`) de `GI-H377` puis décider les lots techniques sur un candidat `main` précis ; ne pas dupliquer dans A2 |
| Preuves historiques indisponibles (`.cache/gieth-fix-20261108/`, `c2-l_i9t0bw`, symlinks `SWARM`) | **Inaccessibles** aux chemins d'origine | Swarm 00 + propriétaire stockage | Rapprocher des index/archives SWARM2 lors d'une reprise stockage autorisée ; ne pas reconstruire ni réécrire les références |
| Scénario conditionnel `A2-3` (dépendance effective hors inventaire local & écart `preview` vs `recorded_evidence_for_review_result` sur `origin/main`) | **Proposition documentaire (`NOT TESTED`)** | Arbitrage Fabrice / Swarm 00 ; exécution GI/CI | Exige (1) décision explicite de levée de pause sur un candidat `main` exact, (2) choix explicite entre voie inventaire `main` et éventuel portage `validation_method`, (3) admission stockage **SWARM2** (ext4 rw UUID `569185ea-9043-4407-a987-83c4bb83ac22`, réserves 10 Gio hôte et externe, sans repli). Voir scénario témoin/variante/reprise conservé ci-dessous |
| Suivi Git des 7 fichiers non suivis `02-revues-candidats/` | **Non suivis (`??`)** sur `claude/security-design` | Swarm 00 / Fabrice | Décider l'inclusion dans un commit/PR dédié ou la conservation en sauvegarde privée lors du nettoyage du checkout principal |

### Execute / Verify — contrôles de l'incrément documentaire r2

- **Modifications effectuées** : ajout de cette section APEX r2 dans `ANALYSE.md`,
  mise à jour alignée de [COMPLEMENT-OBSIDIAN-APEX.md](COMPLEMENT-OBSIDIAN-APEX.md)
  et inscription de la trace dans la fiche Obsidian existante
  `Swarm — Intégration et nettoyage du dépôt.md` (sous
  `Organisation/Swarm/Produit et intégration/`), avec renvoi vers
  `Swarm - Cohérence des mandats 01, 09 et PV2` pour le volet GI/01/09/PV2.
- **Revue continue (politiques, fonctions/docstrings, erreurs)** : aucune
  politique opérateur, constante produit, fonction ou branche d'erreur créée ou
  modifiée ; aucun changement de contrat produit FR/EN ni de `version_history.json`.
  Aucune documentation anglaise produit ni livraison locale requise.
- **Stockage et conservation** : aucun temporaire, log volumineux, archive ou
  reçu d'exécution produit ; seul le texte documentaire local et la fiche
  Obsidian sont mis à jour. Originaux et historiques préservés intacts.
- **Contrôles réalisés** : vérification des empreintes SHA-256 des fichiers A2
  et des cinq reçus accessibles, vérification des ancêtres Git (`origin/main`),
  contrôle des liens locaux et absence de blancs en fin de ligne.

---

## Plan APEX de décision A2 — révision documentaire 1, mandat du 23 décembre 2026

Cette section est le plan canonique actuel de **ce fil de cadrage et de
rapprochement documentaire**, sous la coordination de Swarm 00. Les sections
du 10 novembre ci-dessous restent historiques. La présente révision ne
réactive ni GI, ni CI, ni intégration, ni vérification de l'interface.

**Mandat reçu :** Swarm 00 transmet la demande documentaire de Fabrice du
23 décembre : actualiser effectivement APEX dans le périmètre A2, conserver
les remises, révisions et limites, puis rendre chemin et SHA256 relu.
Protections reçues et appliquées : documentation A2 seule ; aucune action
technique, Git, code, test, build, fournisseur, GLM, privilège, publication
ou délégation. Pause des autres chantiers préservée. Aucun appel de registre
ou de lanceur exécuté ; rapprochement manuel du mandat et des reçus dans
les limites de cette attribution. Aucun reçu de registre fabriqué.

### Analyze — besoin et état réel

- Projet de référence : Swarm, réserve A2 « Revues et candidat », discussion
  `01a1bcf7-35c7-7943-8079-52ef453912ff`. Parent et propriétaire du séquencement :
  Swarm 00, `01a1b540-a5ad-76c2-b0e5-ac4187f04fd4`.
- Réalisation globale Swarm : **% non établi**, faute de dénominateur et de
  preuves consolidées du programme global dans ce mandat. Ne pas utiliser
  les 22 scripts ou huit vues comme pourcentage du programme Swarm.
- État A2 : cadrage et rapprochement historiques remis ; volet UI374 clos
  dans sa portée historique ; actualisation du plan documentaire réalisée.
  Réception de cette nouvelle révision par le parent à constater séparément.
- Dernier mandat humain du fil avant celui-ci : finir les 22 JS et Version374
  sans rejouer les travaux couverts. La dernière remise CI l'a déclaré clos,
  avec réception du coordinateur. Le login manquant n'est plus un blocage à
  reconduire ; aucune connexion ou action navigateur à relancer.
- Aucune observation actuelle du serveur, de HEAD, de branche ou de main
  dans cette reprise. Les révisions ci-dessous proviennent des documents et
  reçus relus, pas d'une nouvelle inspection Git ou d'un contrôle runtime.

| Objet historique | Révision et preuve relue | Portée conservée et limite |
| --- | --- | --- |
| GI-T1–T4 et refus/reprise | ANALYSE-N4-NUIT.md, RAPPROCHEMENT-20261110.md, remises GI/CI dans COORDINATION-20261110.json | Couverture locale historique attribuée à GI ; pas de transfert automatique à une image future, pas de nouvelle expertise de sécurité. |
| JS/dialogue Version374 | `.cache/project-ci-authority/js-version-20261110/connected-20261110T065948Z/result.json`, SHA256 `59c18e2a89b878dd8f1bd8886f8b9a6249c188bbda56ef14aaff9393c987aa9c` | PASS historique : 22/22 corps comparés et huit vues/huit Échap-focus sur SHA `d4caa771eefebe0d404b3767b7c413a2207cfd034071008475ec83982a354822`. Pas état du serveur actuel. |
| Réception de ce volet par Swarm 00 | même dossier, `coordinator-reception.json`, SHA256 `112494490a43566bb85c8ced056d13345ff292e2b02bbee41e3b0f55fcfad750`, tour `01a1c448-e3fe-7051-9d4a-872fecf19898` | Réception et clôture de JS/Version374 établies par reçu ; pas acceptation globale, HTTP exhaustif, WCAG ou vérification sémantique de toutes les notes. |
| Suite diagnostics, distincte du volet UI | INT-CI-DIAG-01.md : préparation puis revue et qualification CLI sur base `2d06746f751703d455668a113cdc8061391cb59e`, binaire `7e1b7dc1d9261d5c08a85d763b7950339d951bea507774ddca12a61733a27d74` | Le reçu CLI existant a été relu. Il ne couvre ni HTTP enrichi ni admission des critères sous pause ; aucun scénario réexécuté. |
| Intégration locale déclarée et reçue | `.cache/project-ci-authority/int-ci-diag-integrate-20261111-8AotVx4t/integration-receipt.json`, SHA256 `83eee078cd7d12aed5f709fb712d7fa650077738092aa7fcacda155aa78175d4` | `COMMITTED_ON_ISOLATED_LOCAL_REF`, commit `91f7faa8eeea0c149d07e63d12faebcf8519fdae`, ref `codex/int-ci-diag-01`. Aucune fusion main, publication ou installation actuelle établie par ce reçu. |

Replan de cette reprise : l'état initial de préparation ne suffisait plus pour
INT-CI-DIAG-01 ; sa fin de note et son reçu local ont été relus avant de définir
la suite. Réécrire le passé ou recommencer la campagne a été écarté ; compléter
le plan A2 et transmettre les limites à Swarm 00 est la solution retenue.

### Plan — critères du présent incrément documentaire

Ces cinq critères portent seulement sur la remise APEX demandée, sans modifier
le périmètre des campagnes historiques. Le cinquième sépare livraison et
réception : un document écrit ne vaut pas avis d'acceptation du parent.

| ID | Critère observable | Propriétaire, entrée et livrable | État |
| --- | --- | --- | --- |
| A2-D1 | Le plan canonique nomme mandat/révision, droits et exclusions | A2 ; présent mandat → cette section APEX r1 | Vérifié par relecture documentaire. |
| A2-D2 | Les dernières remises UI374 et INT-CI sont séparées et reliées à leurs révisions et limites | A2 ; reçus et notes existants → matrice ci-dessus | Vérifié : trois empreintes de reçus concordent à cette lecture ; pas requalification des campagnes. |
| A2-D3 | Chaque suite indique propriétaire, événement et ce qui reste seulement proposé | A2 → tableau PARENT-SUITE ci-dessous et complément Obsidian | Vérifié documentairement ; aucune attribution technique nouvelle. |
| A2-D4 | Les deux documents A2 sont matérialisés et relus, liens locaux et SHA256 rendus | A2 ; ANALYSE.md et COMPLEMENT-OBSIDIAN-APEX.md → remise au parent | Vérifié documentairement : fichiers relus, liens propres présents, aucun blanc final ; empreintes finales rendues dans la réponse. Réception distincte. |
| A2-D5 | Le parent rapproche cette révision et décide du suivi partagé | Swarm 00 ; réponse de ce tour avec chemins/SHA → reçu/acceptation côté parent | En attente de la remise et de son rapprochement, sans réveil ou second envoi automatique. |

### Execute — réalisation strictement documentaire

Section APEX ajoutée au plan A2 existant, sans nouveau plan concurrent. Un
[complément prêt pour Obsidian](COMPLEMENT-OBSIDIAN-APEX.md) est remis à
Swarm 00. Le coffre a été consulté depuis Accueil → Swarm → Produit et
intégration. La fiche partagée « Swarm — Intégration et nettoyage du dépôt »
reste inchangée : son propriétaire reçoit un texte précis et sa destination,
conformément au mandat de ne pas modifier une fiche partagée concurremment.
L'actualisation effective de cette fiche est donc une suite du parent, pas un
effet prétendu de l'écriture du complément. Aucun classement.json ou sommaire
partagé modifié ; aucune nouvelle fiche du coffre créée par A2.

### Verify — contrôles et clôture de la remise

Contrôles autorisés : relecture des deux documents, références locales et
empreintes des trois reçus cités ; aucun test, commande Git ou recette.
Revue de l'incrément : aucune fonction, docstring, politique ou branche
d'erreur produit modifiée ; pas de miroir produit EN ou de version livrée
à changer. Les deux textes sont des sources documentaires persistantes
locales ; aucun JSON de capture, log, archive ou temporaire de recette créé.
SWARM2 et sa réserve restent requis si une future attribution produit de
telles sorties : ext4 rw, UUID `569185ea-9043-4407-a987-83c4bb83ac22`, 10 Gio
sur hôte et externe, descripteurs ouverts, dossiers privés, sans repli. Aucun
support n'est déclaré admis dans cette reprise qui n'y écrit pas.

Archivage : originaux et historiques préservés ; aucune nouvelle exécution ou
sortie temporaire utile à archiver. Le plan et son complément demeurent à leur
destination locale ; aucune archive de preuves ni restauration revendiquée.

### PARENT-SUITE v1 — décision de retour et prochaines conditions

| Suite | Propriétaire | Dernier état et événement attendu | Première action admissible |
| --- | --- | --- | --- |
| Retour APEX-A2-DOC r1 au demandeur | A2 puis Swarm 00 | Document livré dans la réponse de ce tour ; réception pas encore observée localement | Le parent lit chemin/SHA et rapproche la révision, sans relancer A2. |
| Complément Obsidian partagé | Swarm 00, propriétaire du suivi | Texte matérialisé ; insertion/classement non effectués par A2 | Insérer le complément dans la fiche partagée au créneau documentaire du parent et vérifier son rattachement existant. |
| Fusion/livraison d'INT-CI-DIAG-01, si encore due | CI pour la preuve source ; Swarm 00 pour l'intégration | Seul reçu local historique relu. État main/installé actuel non établi ; pause et droits courants prioritaires | Au prochain mandat explicite, rapprocher une éventuelle intégration déjà faite avant toute attribution ; ne pas réexécuter la qualification existante. |
| Réserve cosmétique JS-UI-373-03 | Swarm 00/UI | Observation historique distincte ; résolution ultérieure non établie ici | Rapprocher sa dernière remise lors d'un mandat UI autorisé, sans la rouvrir dans A2. |
| Nouvelle qualification GI/CI ou nouveau candidat | Coordinateur et propriétaire concerné | Aucun écart nouveau ni attribution d'exécution dans ce mandat | Attendre une décision humaine compatible avec la pause ; ne pas déduire d'action d'un hash différent ou d'une date nouvelle. |

Aucune branche indépendante technique déjà attribuée à A2 et encore
exécutable n'est identifiée dans les remises relues. La documentation
indépendante demandée est effectuée, puis le résultat retourne au parent.
Cette conclusion est locale à A2 et ne conclut rien sur l'activité des autres
fils. La réponse finale constitue le retour au demandeur par le canal de
remise de ce tour ; aucun message inter-chat ou mécanisme de rappel créé.

## Décision proposée

Ne pas relancer GI-T1–T4, la correction CI v2 ou les contrôles UI déjà remis.
Le plus petit travail utile est un **rapprochement de preuves sur le prochain
candidat exact**, conduit par leurs propriétaires, avant de décider d'une nouvelle
expérience. Aucun nouvel écart produit reproductible n'est établi par cette
lecture ; les limites documentées restent ouvertes, pas transformées en défauts.
Ce cadrage ne qualifie pas l'image actuellement exécutée.

Demande : lire stratégie/contexte, vérifier existant et proposer la suite ici.
Méthodes replan et swarm-research. Aucun développement, test, recette, build,
service, fournisseur, délégation, changement de droits/budget, Git en écriture
ou publication. Seuls cette note et son inventaire SOURCES-20261110.json sont
créés. CONTEXTE.md et ANALYSE-N4-NUIT.md restent historiques et inchangés.

## État réel et fraîcheur

- `/home/fpizzi/workspace/swarm` résout vers le checkout canonique
  `/home/fpizzi/Documents/ChatGPT/swarm`, branche main, HEAD
  `a28bade231bd41f48a4ba264aa1f8b24f241f399`. Nombreux fichiers dirty moteur,
  tests, recettes, docs et interface : préservés, aucun de leurs résultats
  historiques n'est transféré automatiquement aux octets actuels.
- Inventaire borné : 35 chats récents et les épinglés via list_threads ; deux
  derniers tours des propriétaires GI/CI via read_thread. Aucun message envoyé,
  chat créé ou surveillance organisée. L'activité UI est un instantané.
- « Swarm 01 — Gi.eth · Qualification historique »,
  `01a1bbe3-cea2-7413-998e-6a27656acd69` : idle ; checkout déclaré actuel
  `/home/fpizzi/.codex/worktrees/pr22-main-delivery/swarm`. Dernière remise
  technique terminée `01a1c256-182a-7ba1-862d-4bd58e302dfc` : UI373 bornée,
  puis message utilisateur « Œ » sans nouvel objectif. Ne pas le déplacer vers
  le checkout canonique ni présumer son ancien checkout encore propriétaire.
- « Swarm — CI des projets · Autorité des… » (titre renvoyé par l'outil),
  `01a1c096-b8c5-7f83-958c-067e5e3df101` : actif, checkout canonique ; demande
  courante : avec le coordinateur, terminer export authentifié des22JS et
  dialogue Version sans contournement. Ne pas lancer un contrôle concurrent.
- « Swarm 00 — Plan directeur et coordination »,
  `01a1b540-a5ad-76c2-b0e5-ac4187f04fd4`, et « Swarm 11 — Mikhail · Effets et
  réconciliation », `01a1bbe6-9e55-7150-a909-5734cdca43d4` : actifs selon liste ;
  Mikhail déclaré dans pr20-ci-rotation. Pas de lecture de leurs derniers tours
  ici : leur état de travail détaillé actuel reste non établi.
- DISCUSSIONS.json garde CI en C2/profil5, mais PROJECT-CI-AUTHORITY.md et les
  résultats originaux lus vont jusqu'à372/RETEX. CONCURRENCE.md contient aussi
  la remise UI373. Ce décalage est documentaire ; aucune correction du registre
  partagé depuis A2. Le coordinateur reste propriétaire de sa consolidation.
- Le relevé historique status373.json annonce PID2336522/SHA9ba81aa1… ; ce PID
  est absent à la lecture actuelle. `ps -C swarm` puis `/proc/2516827/exe`
  donnent `bin/swarm`, SHA
  `d4caa771eefebe0d404b3767b7c413a2207cfd034071008475ec83982a354822`.
  Cette empreinte diffère des preuves372 et373. Version, profil, origine du
  build, Root servi et comportement actuels **non établis ici**. Aucun appel
  HTTP ni exécution du binaire. Ne pas annoncer373 encore active.

## Besoin et provenance externe

Les captures locales lot14/lot15-x-sources.json ont été relues par extraits :
Gi.eth évoque l'intérêt d'une revue spécialisée ; Jackson décrit son harness
et son parcours de CI ; Efi recommande de séparer l'autorité de la CI de celle
de l'agent évalué. Ce sont des témoignages/recommandations, pas des preuves de
fonctionnement de leurs produits ni de Swarm. V1→V2 est notre scénario dérivé.
Pas de consultation X actuelle ni publication dans ce cadrage.

Provenances : Gi.eth2119440940641476747, Jackson2119512430552228324,
Efi2119513961821315375. Les URL exactes sont conservées dans CONTEXTE.md et
PROJECT-CI-AUTHORITY.md. Aucun besoin de recommencer les échanges externes.

## Couverture réutilisable et correspondance aux sources

Chemins Rust ci-dessous relatifs à rust/crates/swarm-engine/src. Les empreintes
complètes des fichiers et résultats lus figurent dans SOURCES-20261110.json.
Lecture ciblée uniquement ; aucun audit exhaustif ni vérification récursive
de toutes les archives/preuves n'est revendiqué.

| Proposition et niveau de preuve | Passage actuel lu | Résultat historique relu et limite |
| --- | --- | --- |
| Inventaire des entrées locales initiales, pas graphe hermétique | root_store/task_validation/input_inventory.rs : collect, observe, changed ; managed_execution.rs : capture/inventaire et bindings de méthodes | GI run-03 et flow-03/result.json : PASS, témoin V1 accepté, V2 dangereux et sûr refusés sous R1, R1 conservé, nouveaux contrôles/R2 puis publication/rejeu. Reviewer inerte ; pas toutes les dépendances externes. |
| Renouvellement explicite et conservation des originaux | root_store/task_validation/review_refresh.rs : refresh_task_review ; review_candidate.rs : preview, acquire_using | flow-03 : refresh rejoué sans appel, R2 distinct, tentatives conservées ; pas une nouvelle exécution sur l'image actuelle. |
| Méthode v2 avec runtime déclaré et origine hors candidat | validation_method.rs : ValidationMethod/MethodRuntime/validate ; validation_method_store.rs : stockage et observe ; managed_execution.rs : méthodes acquises et source liée | CI recipe-final-372-capacity26 et enfant ci-61bf…/result.json : PASS/source_stable, quatre cas legacy/witness/attack/invalid-data, SHA4977c71b…a0e99. Pas de migration automatique des contrôles hérités ni preuve avec LLM réel. |
| Liaison des métadonnées à chaque original publié | root_store/managed_publication/writer.rs : current et original ; review_candidate.rs : recorded_metadata | RETEX CI et revue Gi séparée reçue : portée fixture native,14 témoins/refus, reprises et mauvaise donnée ; le résultat résumé est relu, pas l'ensemble des14 traces. Pas expertise sécurité indépendante. |
| Identité et UI de livraison sont un contrat distinct de l'autorité CI | CONCURRENCE.md fin ; gi-final373/result.json et comparison.json | Remise373 :8 vues,8Échap,6/6 ressources concordantes à l'archive373. Cette preuve ne clôt pas par elle-même22JS, ne rejoue pas CI372 et ne qualifie pas le processus actuel. |
| Collecteur/inventaire de recettes distinct du graphe effectif | A3 ETAT-BF-L0-C.md et ARBITRAGE-CD01-C3P.md, passages état/reste à décider | Dernière note lue : A/B historiquement clos ; C/global ouverts, C3-P proposé, R06/R08 et collecte dynamique hors preuve. Propriétaires A3/Mikhail ; état d'exécution ultérieur non vérifié ici. |

Les preuves originales GI sont sous `.cache/gieth-fix-20261108/`, celles de CI
sous `.cache/project-ci-authority/c2-l_i9t0bw/`, celles UI sous
`.cache/ui-version-20261109/gi-final373/`. Leurs archives/restaurations restent
décrites par les propriétaires. Aucun recipe.py verify relancé : PASS signifie
ici « résultat existant lu », pas requalification actuelle.

## Suite minimale, sans attribution ni lancement

| Étape proposée | Propriétaire existant | Livrable/critère observable et condition de reprise |
| --- | --- | --- |
| A2-1 : consolider les états contradictoires | Coordinateur, sur les remises GI/CI et état actuel | Registre commun distinguant372CI,373UI et image courante ; ne pas recopier0/22 comme résultat actuel sans la remise du chat CI actif. Proposition conservée ici, non transmise par message. |
| A2-2 : relier les preuves au candidat réellement visé | CI + coordinateur livraison ; GI pour sa portée | Tableau exact image/profil/inventaire effectif/méthode/revue/ressources servies ; réutiliser chaque preuve uniquement pour ses entrées inchangées. Dernière image présente identifiée mais non qualifiée par A2. Attendre remise du propriétaire actif, pas lancer build ou navigateur en doublon. |
| A2-3 : examiner un seul écart non couvert, si besoin restant | GI/CI et Mikhail selon frontière, arbitrage coordinateur/Fabrice | Avant toute exécution, nommer un consommateur réel et une dépendance effective non déjà couverte par inventaire local OU runtime v2 déclaré. Si déjà couverte, réutiliser la preuve et abandonner le doublon ; sinon cadrer le cas ci-dessous et obtenir l'autorité d'exécution applicable. |

Options examinées : refaire V2/R1 ajouterait un doublon ; étendre immédiatement
à tout graphe externe serait un chantier non borné ; rapprocher les entrées et
preuves existantes est l'option retenue pour ce cadrage. Ni une limite de
l'inventaire initial ni un champ de déclaration ne prouvent une vulnérabilité.
Ne pas proposer d'ajouter une seconde fermeture de runtime déjà suivie par CI.

Fichiers candidats futurs, **non réservés** : suivi GI et PROJECT-CI-AUTHORITY
FR/EN pour rapprochement, DISCUSSIONS.json/CONCURRENCE.md par coordinateur ;
recettes gieth-review-refresh.json/project-ci-authority.json seulement si le
cas choisi n'y existe pas. Pour sources/collecteurs R06/R08, reprendre dans
le suivi Mikhail, sans seconde implémentation A2. Toute évolution produit impose
périmètre explicite et revue politiques/docstrings/erreurs liée aux octets.

## Scénario conditionnel : témoin, variante et reprise

**Proposition uniquement ; toutes les étapes NOT TESTED dans cette reprise.**

1. Précondition : choisir contrôle hérité ou méthode v2 explicitement ; établir
   programme consommateur, dépendance et autorité autorisée à la modifier,
   inventaire réellement retenu et environnement effectif. La dépendance doit
   pouvoir changer dans une fixture, sans toucher runtime partagé ou service.
2. Témoin : V1, méthode M1, R1 valides ; contrôle réellement exécuté et publication
   autorisée. Un témoin refusé impose diagnostic avant toute variante.
3. Variante discriminante : mêmes octets locaux retenus, changement de la seule
   dépendance choisie et démonstration que le consommateur en reçoit l'effet.
   Pour méthode v2, chercher d'abord les preuves de runtime déjà déclarées ;
   un refus à cette frontière est un résultat à réutiliser, pas un défaut nouveau.
   Attendu cible : ancien R1 conservé mais insuffisant avant intégration, refus
   avec cause et sans transition acceptée, consommation/historique conservés.
4. Reprise : restauration exacte ou changement opérateur autorisé documenté ;
   nouveau contrôle/revue applicables, publication puis rejeu/réouverture observés.
   IO impossible/absence/type invalide ne doivent pas devenir un succès vide.
   Aucun correctif n'est décidé avant un contre-exemple et sa cause établis.

Un scénario impossible sous le profil choisi ne prouve pas une vulnérabilité.
Les dépendances créées après capture, environnement, IPC/réseau et code arbitraire
restent des limites à spécifier séparément, pas une campagne automatiquement autorisée.

## Replan, conservation et clôture du cadrage

Incidents de méthode : lectures trop larges tronquées, remplacées par extractions
ciblées ; ancien chemin supposé root_store/review_refresh.rs absent, résolu via
rg --files vers task_validation/review_refresh.rs ; PID historique absent,
remplacé par observation du processus présent, sans rattacher ses preuves.
Ces reprises fournissent des préconditions nouvelles, pas des répétitions de tests.

Lexar est effectivement montée (/dev/sda1, vfat), espace disponible0 au relevé ;
repli local annoncé par cette note. Environ32GiB disponibles sur le volume local.
Pas de nouveau paquet volumineux : sources de cadrage conservées ici, index de
leurs entrées dans SOURCES-20261110.json. Restauration : reprendre ces deux
fichiers depuis leur copie/version conservée ; empreintes des preuves historiques
ne remplacent pas leurs archives propriétaires. Aucun original déplacé/supprimé.

Revue de l'incrément : deux fichiers documentaires internes ; aucune politique
produit, constante, fonction/docstring ou branche d'erreur créée/modifiée.
Pas de modification docs/en ni version_history : aucun contrat produit ou
livraison changé. Contrôles limités à liens locaux, empreintes, contenu et diff.
Aucune recette exécutée. Les états de conformité globaux restent non établis.

Amélioration conservée : éviter de confondre état enregistré et état courant
à travers les versions372/373/image différente ; origine = comparaison du registre,
remises et /proc. Valeur attendue = empêcher doublon et qualification héritée.
Propriétaire coordinateur ; effet futur à vérifier par tableau candidat/preuves
remis. Cette note persiste pour les prochains lecteurs A2 ; aucune réception
par les autres chats ou propagation aux contextes embarqués n'est revendiquée.

Cadrage remis ; mise en œuvre différée conformément à la demande. Prochaine
reprise : lire ANALYSE.md et SOURCES-20261110.json, reprendre la remise CI et
l'identité courante, puis choisir seulement le besoin non déjà couvert.

## Coordination ultérieure demandée par Fabrice — 10 novembre 2026

Les remises GI/CI et la réception du coordinateur sont désormais obtenues :
voir [rapprochement du candidat exécuté374](RAPPROCHEMENT-20261110.md) et
[remises originales](COORDINATION-20261110.json). Les constats antérieurs
ci-dessus restent historiques ; aucune nouvelle qualification ou exécution.
