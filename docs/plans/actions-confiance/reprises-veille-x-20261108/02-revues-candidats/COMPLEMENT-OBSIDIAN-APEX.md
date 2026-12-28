# Complément Obsidian A2 — remise documentaire APEX r3 (28 décembre 2026)

**État : actualisé en r3 et reporté dans la fiche Obsidian cible le 28 décembre 2026.**
Ce fichier conserve la trace locale du texte inséré dans la fiche Obsidian
existante, à la suite de la révision **APEX-A2-DOC r3** de [ANALYSE.md](ANALYSE.md)
(qui actualise r2 du 25 décembre et r1 du 23 décembre sans réécrire
l'historique). Aucune nouvelle fiche ni modification du classement global
(`Accueil.md`, sommaires ou `classement.json`) n'a été créée.

## Destination et rattachement vérifié

- Fiche partagée mise à jour : `/home/fpizzi/Documents/Pilotage des projets/Swarm — Intégration et nettoyage du dépôt.md`.
- Accès existant relu : `Accueil` → `Organisation/Swarm/Sommaire — Swarm` →
  `Organisation/Swarm/Produit et intégration/Sommaire — Swarm · Produit et intégration`
  → `Swarm — Intégration et nettoyage du dépôt`. Aucun lien direct ajouté à `Accueil.md`.
- Fiche voisine distincte (non modifiée ici) : `Swarm - Cohérence des mandats 01, 09 et PV2.md`
  (porte le rattachement des plans APEX 01/GI, 09 et PV2).
- Source canonique : [ANALYSE.md](ANALYSE.md), section « Plan APEX de décision A2 —
  révision documentaire 3, mise à jour du 28 décembre 2026 ». Historique distinct :
  [INT-CI-DIAG-01.md](INT-CI-DIAG-01.md).
- Limite de contrôle Obsidian : `controle-classement.py` non exécuté hors bac à
  sable du dépôt Swarm ; aucune nouvelle fiche créée, liens et rattachement
  existant relus manuellement.

## Texte inséré dans la fiche Obsidian (r3 — 28 décembre 2026)

### 28 décembre 2026 — A2 « Revues et candidat » : APEX r3, commits isolés et ouverture de la discussion A2-3

Demande directe de Fabrice du 28 décembre 2026 (« corrige commit ajoute 3 fichier
ouvre discussion A2 3 met a jour obsidian »). Révision **APEX-A2-DOC r3**,
complétant r2 du 25 décembre sans réécrire l'historique ni activer de recette.

- **Références Git (`claude/security-design` et `origin/main`)** :
  - `origin/main` : `6c3e3855e98fae81e7ece835f1a6a312c0dab91d` (`docs/architecture/NATIVE-REVIEWER.md`
    actualisé `47cb0e3608` → `711b4b58e3`, intégrant `PQ/SR2` SHA3-512 et
    `S01-W` ; les 11 autres références A2 restent identiques au 25 décembre).
  - **Commit 1 (checkpoint des 3 fichiers CI v2, non raccordé, non adopté)** :
    `dcfa4804623574d8427ca61c74a62fa658e0ca18` sur `claude/security-design`
    (`rust/crates/swarm-engine/src/validation_method.rs`,
    `rust/crates/swarm-engine/src/validation_method_store.rs`,
    `tools/verification/recipes/project-ci-authority.json`).
  - **Commit 2 (7 fichiers documentaires A2 `02-revues-candidats/`)** :
    commit dédié sur `claude/security-design` (SHA exact consigné dans la fiche
    Obsidian dès création ; aucun `git push` ni fusion `main`, autres fichiers
    dirty du checkout préservés).
- **Écart post-quantique strict (règle du 28 décembre 2026)** :
  - `rust/crates/swarm-engine/src/validation_method_store.rs` utilise encore
    `sha2::Sha256` (lignes 9, 22, 96, 127 et 211).
  - Sous la décision **Swarm Rust · Post-quantique strict**, ces 3 fichiers sont
    **bloqués à l'adoption et interdits de fusion en l'état dans `main`** ; leur
    commit `dcfa4804` est un checkpoint de préservation historique uniquement.
- **Discussion A2-3 ouverte** :
  - `Swarm — A2-3 · Dépendances effectives, revues et PQ strict` — ID
    `0a250708-fa01-40d7-985d-bddfd8d1d0db`
    (`conversation://0a250708-fa01-40d7-985d-bddfd8d1d0db`), créée le
    `2026-12-28T18:43:44Z` dans le projet Swarm.
  - Mandat transmis : analyse/plan APEX en lecture seule sur `origin/main`
    `6c3e3855e9` (dépendances effectives hors inventaire local, cohérence
    `ReviewCandidate::preview` vs `recorded_evidence_for_review_result`,
    arbitrage/migration PQ stricte de `validation_method_store.rs` et scénario
    `NOT TESTED` sous admission `SWARM2`).

---

## Archive de référence — état r2 du 25 décembre 2026

Le texte r2 (SHA-256 `8c1616b7eae16a8b9544839a3a14685c2528d8afb63d2cd351b1449260fdb345`)
reste inscrit dans la fiche Obsidian sous la section « 25 décembre 2026 — A2
« Revues et candidat » : cadrage documentaire APEX r2 ».

---

## Texte inséré dans la fiche Obsidian (r2 — 25 décembre 2026)

### 25 décembre 2026 — A2 « Revues et candidat » : cadrage documentaire APEX r2

Mandat direct de Fabrice du 25 décembre 2026 : cadrage documentaire A2
(révision **APEX-A2-DOC r2**, qui réconcilie r1 du 23 décembre sans réécrire
l'historique ni réactiver les campagnes techniques). Source canonique :
`/home/fpizzi/Documents/ChatGPT/swarm/docs/plans/actions-confiance/reprises-veille-x-20261108/02-revues-candidats/ANALYSE.md`
(section APEX r2) · complément local : `COMPLEMENT-OBSIDIAN-APEX.md`.

- **Projet** — Swarm, axe A2 « Revues et candidat » (cadrage et rapprochement
  documentaire ; coordination Swarm 00).
- **Réalisation** — % global Swarm non établi (dénominateur global hors mandat).
  Lot documentaire APEX-A2-DOC r2 : **5/5 critères (`A2-R2-1` à `A2-R2-5`)**
  vérifiés localement (réception/arbitrage ultérieur de Swarm 00 et suites
  techniques distincts).
- **Statut** — cadrage documentaire r2 terminé et vérifié ; aucun code, test,
  build, opération Git en écriture, redémarrage ni appel fournisseur exécuté.
  Pause des autres chantiers et travaux dirty du checkout principal préservés.
- **Réconciliations vérifiées sur Git (`origin/main` `f0198c6a7a`) et reçus** :
  - **`INT-CI-DIAG-01` déjà fusionné dans `main` (PR #31)** : commit de fusion
    `49d6310b3` (`9867cfe7`) ancêtre de `origin/main` ; diff
    `native_diagnostics.rs` identique bit-à-bit à `91f7faa8` (SHA-256
    `87fd3a7f…476`). Limite conservée : portée CLI JSON / projection interne
    Linux (`receipt.json` `5b5e47e6…`), pas sortie HTTP enrichie. Ne pas rouvrir
    de fusion doublon.
  - **`JS-UI-373-03` (`Fermer/Close` mobile) clos et fusionné dans `main`
    (PR #30)** : reçu coordinateur du 16 novembre `coordinator-confirmation-20261116.json`
    (`623f6a46…0de`, `RECEIVED_AND_CLOSED_BY_COORDINATOR`, `dev.379`) et commit
    de fusion `147892a5` ancêtre de `origin/main` (CSS + recette permanente
    `version-dialog-close-label.json` présents). Limite conservée : preuve
    navigateur historique liée à `dev.379`, non transférée à `dev.512` ni aux
    images suivantes.
  - **`JS/Version 374`** : clos dans sa portée historique (`result.json`
    `59c18e2a…`, `coordinator-reception.json` `11249449…`).
  - **Écart des sources A2 vs `origin/main`** : 3 fichiers centraux de la voie
    CI v2 à runtime déclaré (`validation_method.rs`, `validation_method_store.rs`,
    `project-ci-authority.json`) sont **absents de `origin/main` et de `HEAD`**
    (présents uniquement en non suivis `??` sur `claude/security-design`) ;
    6 fichiers de la voie revue/publication gérée ont changé dans `origin/main`
    depuis le 10 novembre (les preuves GI/CI de novembre ne s'y transposent
    pas) ; 3 fichiers restent identiques (`REVIEW-EVIDENCE.md`,
    `review_refresh.rs`, `gieth-review-refresh.json`) ; `reviewer_native/unstarted.rs`
    est présent sur `origin/main` (lecture statique seule, ne clôt pas `GI-H377`).
  - **Preuves historiques indisponibles aux chemins locaux d'origine** :
    `.cache/gieth-fix-20261108/`, `.cache/project-ci-authority/c2-l_i9t0bw/`
    (`final-index.json`, `recipe-final-372-capacity26`, `diagnostics9.stdout`)
    et symlinks `.cache/gi-r2-only.0DaqfmPL/*` vers l'ancien montage `SWARM`.
- **Reste à faire (hors exécution A2)** :
  1. **Swarm 00 + CI** : arbitrer le devenir des 3 fichiers CI v2 non suivis
     (`validation_method*.rs`, `project-ci-authority.json`) par rapport à `main`,
     et décider le suivi Git / la sauvegarde des 7 fichiers non suivis de
     `02-revues-candidats/`.
  2. **Swarm 00 + stockage** : rapprocher les preuves historiques GI/CI
     indisponibles de leurs archives/index SWARM2 lors d'une reprise stockage
     autorisée.
  3. **Swarm 00 / 01 / 09** : traiter les suites techniques GI ouvertes
     (`GI-H377` à rapprocher d'`unstarted.rs`, `GI-WF`, `GI-GÉRÉ`, `GI-LIVRAISON`,
     `GI-CLÔTURE`) dans leur suivi dédié ([[Swarm - Cohérence des mandats 01, 09 et PV2]]).
  4. **Fabrice / Swarm 00 (conditionnel, `NOT TESTED`)** : n'autoriser le
     scénario `A2-3` (dépendance effective hors inventaire local et écart
     `preview` vs `recorded_evidence_for_review_result` sur un candidat `main`
     exact) qu'après décision explicite et admission stockage **SWARM2** (ext4 rw
     UUID `569185ea-9043-4407-a987-83c4bb83ac22`, réserves 10 Gio hôte/externe).

---

## Archive de référence — état r1 du 23 décembre 2026

Le texte initial r1 (SHA-256 `afa055609f3237e3d239c3029ab88c437ef20e91fc7a77e04fda3060d400eed6`,
préparé pour insertion par Swarm 00 avant les vérifications Git/reçus du
25 décembre) est remplacé pour l'insertion Obsidian par la révision r2 ci-dessus,
qui intègre la fusion avérée d'`INT-CI-DIAG-01` (PR #31), la clôture/fusion de
`JS-UI-373-03` (PR #30), la comparaison directe avec `origin/main` et
l'inventaire effectif des reçus locaux.
