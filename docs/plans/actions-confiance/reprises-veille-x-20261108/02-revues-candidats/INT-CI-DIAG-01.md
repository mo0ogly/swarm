# INT-CI-DIAG-01 — préparer la remise des diagnostics de refus

Préparé 2026-11-10T09:02:57.203752+00:00. **Préparation seulement ; confirmation du propriétaire et revue de dépendances attendues. Pas prêt à committer par ce seul document.**

## Besoin et choix du lot

Conserver le motif statique d’un refus MutationGuard et les branches indépendantes primaire/nettoyage jusqu’au diagnostic public, sans exposer Display ou SQL privé. Défaut et correction proviennent du lot CI existant, pas nouvelle fonctionnalité. Le diff courant de `rust/crates/swarm-engine/src/native_diagnostics.rs` est limité à la Rustdoc, la projection MutationGuardError et deux régressions. Un fichier source candidat, pas tout le programme CI/Biba/Trust.

Propriétaire source et preuves : chat CI `01a1c096-b8c5-7f83-958c-067e5e3df101`, titre observé « Swarm — CI des projets · Autorité des… ». Swarm00 possède séquencement et intégration ; « Swarm Réserve A2 — Revues et candidat » `01a1bcf7-35c7-7943-8079-52ef453912ff` conserve le rapprochement, sans deuxième implémentation. Chat UI « Swarm 07 — Design UX · Livraison Git » conserve ses remises. Aucun nouveau chat nécessaire.

## Sources et preuves déjà acquises

- Source actuelle SHA256 `61a5d7fa1a4c59c2c312d048c99535e9031a316758b624ce0fb1a0edf64629bd` ; diff exact et références dans [manifest](INT-CI-DIAG-01.json).
- `diagnostics9.stdout` :21tests nommés réussis, dont `held_method_guard_diagnostic_static_refusals` et `held_method_guard_diagnostic_finalize_wrapper_matrix`. Sortie réelle lue ; cas valides SQL avant injection, wrappers, deux causes et non-exposition PRIVATE, reprise SQL après projection.
- Source intégrale recomparée au membre de compile9-sources.tar.gz : identique. Même source dans archives effectives372 et374, comparée sans compilation. Ces comparaisons ne rendent pas identiques les autres dépendances ni le profil d’un futur commit minimal.
- HEAD `1780611662c2e047b6e85bd8c4891fe44e6e84b7` : types MutationGuardError/Finalize et ContractRevisionRefusal existent déjà ; leurs interfaces utilisées ont été lues dans HEAD. Le diff partagé de mutation_guard.rs n’est pas inclus automatiquement.
- CIA2/3/4 et RETEX372 restent dans PROJECT-CI-AUTHORITY.md/.en.md ; JS/Version374 clos, résultat59c18e2a…87aa9c. Aucun rejeu de ces campagnes à lancer.

## Ce qui reste avant une intégration

1. Accusé du propriétaire CI : confirme attribution/stabilité du fichier, provenance des tests et dépendance indispensable éventuelle ; signale uniquement un manque concret, sans outil/exécution demandé par l’accusé.
2. Comparer les interfaces effectivement utilisées par ce diff à la base choisie, notamment MutationGuard, WorkEngineError, RootStoreError, projection/wrappers et chemin CLI/API. Les types déjà présents sont un premier constat, pas une preuve de compatibilité complète. Si dépendance indispensable hors lot : conserver son propriétaire et bloquer la sélection, ne pas absorber ses hunks.
3. Préparer uniquement la sélection du fichier/diff confirmé et sa documentation proportionnée. La Rustdoc et les commentaires des deux tests font partie du diff ; ne pas inclure tout le suiviCI comme contrat autonome de ce petit lot. Le périmètre documentaire produit final reste à confirmer par le propriétaire ; documents historiques ne sont pas à réécrire.
4. Au moment d’une future exécution explicitement attribuée, revalider HEAD, empreintes et activités. Réutiliser21tests dans leur portée d’origine. Un nouveau contrôle n’est proposé que pour une dépendance réellement modifiée ou un critère sans preuve, avec motif précis ; ne pas refaire CIA2/3/4 ou22JS/8vues pour remplir une recette.

Sortie de préparation : un patch attribué, son inventaire/dépendances, matrice preuves réutilisables/limites et reste concret. La qualification d’un candidat minimal reste distincte du PASS du fichier dans les anciens arbres complets. Aucun commit, push, build, installation ou merge dans cette préparation.

## Concurrence et préservation UI

Un seul intégrateur mutateur attribué avant toute future écriture source/index. Aucune réservation moteur/UI ou reprise de service créée ici. Les chats idle ne prouvent pas leurs ressources libérées ; états/remises ont été consultés. PAEA conserve GLM et son blocage amont distinct ; pas d’appel modèle ni reprise.

Préimage des chemins UI/version dans manifest ; ni web/, locales/, version_history.json, tests UI, ni styles/ressources servies à modifier ou sélectionner. Préserver les nouveaux commits UI : historique local PR23/26 visible, remise UI annonçant PR25 intégrée conservée comme déclaration du propriétaire, sans vérification GitHub ni merge ici. HEAD a changé depuis le bilan374 ; ne pas appliquer l’ancien état «7commits en avance». Aucun pull/merge/rebase/stash/reset/git add . ni nouvelle branche/worktree. Index vide à la lecture ; ne pas y toucher.

Exclus : moteur CIv2 complet, Biba null sink, mandats/Trust/Oryh, outillage de stockage, autres recettes, cosmétique Fermer/Close, campagnes modèle et facturation99. La présence dans le dirty n’en transfère pas l’autorité. Facturation reste pour plus tard.

## Prompt de reprise dans le chat propriétaire

> Préparation INT-CI-DIAG-01 seulement. Lire cette fiche et le manifest, préserver UI et index/dirty d’autrui. Rapprocher le seul diff native_diagnostics.rs des interfaces de la base exacte et des21tests historiques existants ; retourner fichiers/hunks possédés, dépendances indispensables, documentation, preuve réutilisable et limite. Aucun code, test, build, provider, service, Git en écriture ou merge. Ne pas relancer CIA2/3/4 ni JS/Version374. Attendre une attribution d’exécution distincte avant intégration. Facturation différée.

Documentation de préparation interne FR ; [English master-plan summary](../../../../en/APEX-QUEUE.md) transmis au plan directeur. Pas de contrat produit changé, donc aucune version livrée à annoncer. Liens/empreintes/diff vérifiés, pas de test exécuté. Preuves locales et originaux conservés ; aucune copie/cleanupUSB.


## Revue de dépendances du 11 novembre 2026

Attribution CI confirmée. La base lue est `2d06746f751703d455668a113cdc8061391cb59e` sur `claude/security-design`. Le fichier et les trois hunks sont identiques au manifeste. Ils restent hors de HEAD et l’index est inchangé. La sélection du seul `native_diagnostics.rs` est justifiée statiquement pour la projection interne et la CLI JSON sous Linux. Les types, réexports et chemins de causes nécessaires sont présents dans la base. La sortie HTTP du refus Guard conserve le code existant. Une raison ou des branches dans le JSON HTTP exigeraient un lot distinct.

Les 21 tests de compile9 et les archives 372/374 restent réutilisables dans leur portée historique. Les octets du fichier candidat correspondent aux trois archives. Compile9 utilisait des versions différentes de `mutation_guard.rs`, `root_store.rs` et `lib.rs`. La matrice `Finalize` construit les erreurs et ne démontre pas un double échec SQLite réel. Le lot minimal reste à qualifier sur un témoin CLI autorisé et un refus sans pause sur fixture isolée. Ce contrôle relève d’une attribution d’exécution séparée.

GLM a terminé l’analyse des dépendances. Deux réserves dues à mes extraits tronqués ont été corrigées à la lecture complète. L’appel CLI générique se trouve hors de `OutputFile` et la déclaration du module limite déjà les tests à Linux. La revue n’a déclenché ni test ni changement produit. Reçu local `.cache/project-ci-authority/int-ci-diag-review-20261111-i4IibAFs/dependency-review.json`, avec réponses, entrées et empreintes. Lexar n’est pas montée.


## Contrôle ciblé du candidat minimal

Le binaire CLI natif du candidat minimal est qualifié sur la base `2d06746f751703d455668a113cdc8061391cb59e`, avec les seuls trois hunks revus. Profil par défaut, 782 entrées effectives, empreinte `7e1b7dc1d9261d5c08a85d763b7950339d951bea507774ddca12a61733a27d74`. Le témoin `task update` en JSON modifie le champ autorisé `next` et enregistre la révision 6 → 7. Sur la même tâche explicitement non suspendue, la demande de changement des critères retourne le code de sortie 2, `failure.code=format` et la cause `contract-public-pause-required`. Le motif privé de fixture n’est pas rendu. La lecture du Work est identique avant/après, révision 7 → 7 et aucun événement du refus.

La première application ignorée dans l’archive imbriquée et la précondition `paused=null` sont conservées. Application stricte dans la copie puis pause/reprise publique sur la même fixture, sans rejouer la préparation. Le témoin porte sur l’édition autorisée de métadonnée, et ne qualifie pas une révision des critères sous pause. Aucun test historique rejoué ni modification produit, intégration ou redémarrage. Reçu local `.cache/project-ci-authority/int-ci-diag-verify-20261111-oXwwjaYq/receipt.json` avec argv, sorties et empreintes.

English scope: isolated native Linux CLI proof only. A permitted metadata update recorded revision 6 → 7. The unpaused criteria update returned exit 2 and the safe pause-required cause. Full Work equality and an absent refused event preserve revision 7. This does not qualify paused criteria admission or HTTP output.


## Intégration locale / Local integration

Le candidat qualifié est intégré sur la référence locale `codex/int-ci-diag-01`, commit `91f7faa8eeea0c149d07e63d12faebcf8519fdae`, parent `2d06746f751703d455668a113cdc8061391cb59e`. Il contient uniquement les trois hunks de `rust/crates/swarm-engine/src/native_diagnostics.rs`, Rustdoc et tests inclus. La branche `claude/security-design` reste à son parent avec les modifications en cours. La comparaison a confirmé l’égalité de l’index et de 97 préimages de chemins de travail, dont les fichiers UI. Les 782 entrées de compilation sont identiques au contenu du commit, ce qui rattache le PASS CLI existant à ce candidat sans rejeu. Périmètre limité à cette référence locale. Reçu `.cache/project-ci-authority/int-ci-diag-integrate-20261111-8AotVx4t/integration-receipt.json`, SHA-256 `83eee078cd7d12aed5f709fb712d7fa650077738092aa7fcacda155aa78175d4`.

The qualified candidate is committed on local ref `codex/int-ci-diag-01` at `91f7faa8eeea0c149d07e63d12faebcf8519fdae` with parent `2d06746f751703d455668a113cdc8061391cb59e`. The commit contains the exact three reviewed hunks in `rust/crates/swarm-engine/src/native_diagnostics.rs`, including Rustdoc and tests. The shared branch, index and all 97 observed worktree preimages were preserved. All 782 effective compiler inputs match the commit. The retained Linux CLI proof applies to that content and carries its original HTTP and execution limits. Scope is local integration only.
