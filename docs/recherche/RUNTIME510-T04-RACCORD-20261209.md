# Candidat 510 : raccord ordinary/I0 et indépendance de deux lots — T0.4, V18

9 décembre 2026. Étape T0.4 du [plan S01](RUNTIME-CADRAGE-S01-20261206.md), demandée par Fabrice
(« fais avec apex »). Deux parties distinctes : **une lecture** de code archivé et de preuves déjà
retenues, puis, après l'accord de Fabrice sur la route managed, **l'exécution d'un banc inerte**
décrite dans la section « Exécution du banc deux lots ». Aucun fournisseur payant, SDK, build,
source moteur modifié ou mission réelle. Les sections « Résultat » à « Suite de T0.4 » restent le
texte de la lecture, écrit avant le banc.

## Résultat

**T0.4 partiel : le raccord est tranché par preuve, le parcours à deux lots reste non qualifié.**

1. **Ordinary + contrôle commande n'est pas exécutable dans la référence 510.** La porte d'exécution
   refuse tout contrôle commande dont le job n'a pas de session managed. Ce n'est pas un défaut du
   banc : c'est le contrat écrit de la version (pas de repli non confiné).
2. **Managed n'implique pas une cohorte commune entre deux tâches non acceptées.** Le plan de
   contrôles et le contrat de revue managed contiennent la tâche sélectionnée et les tâches déjà
   `accepted`, pas les autres tâches `submitted`. Le couplage apparaît à l'acceptation d'une voisine.
3. **Les preuves retenues V16/V17 montrent deux candidats séparés dans le même Work**, mais leurs
   contrôles consomment la même entrée de base `tracked.txt`. Ce banc n'est donc pas encore le
   nominal « deux lots indépendants ».

## Preuves et portée

| ID | Affirmation | Source lue | Nature | Verdict |
| --- | --- | --- | --- | --- |
| F1 | `gate_command` calcule le cwd Root pour un job sans session, puis refuse `task-validation-i0-context-required` avant de préparer la commande | Source archivée 510, `root_store/task_validation/process.rs` l.139–142 | Lecture de code | Établi statiquement |
| F2 | Le contrat annonce ce refus : « historical Root-cwd controls refuse without an unconfined fallback » | Même fichier, l.155 (Rustdoc de `execute_gate`) | Lecture de code | Établi statiquement |
| F3 | Un job sans origine de candidat liée n'obtient pas de session (`for_helper` rend `None`) | Source archivée 510, `task_validation/managed_execution.rs` l.402–409 | Lecture de code | Établi statiquement |
| F4 | En ordinary, le premier refus observé est plus tôt : `task-validation-input`/NotFound sur une entrée relative au Root | [Exécution V15](RUNTIME510-EXECUTION-20261207.md) ; `task_validation.rs` l.368 archivé | Observation antérieure + code | Établi (V15), inchangé |
| F5 | Contrat de revue managed = tâche sélectionnée + tâches `accepted`, dans l'ordre du Work | Source archivée 510, `review_contract.rs` l.66 (octets identiques à l'arbre courant) | Lecture de code | Établi statiquement |
| F6 | Plan de contrôles managed = même filtre | Source archivée 510, `managed_repository_controls.rs` l.72 | Lecture de code | Établi statiquement |
| F7 | La clé du candidat lie Work, tâche, agent, tentative, `repo.candidate_commit`, résultat et contrat | Source archivée 510, `managed_repository_candidate_store.rs` l.124 | Lecture de code | Établi statiquement |
| F8 | Work `w-9b2e6aa74f1b4fce69dbe17f` : deux candidats, `previous` commun `19495439…`, `result`/`commit`/copie distincts, plan à une politique et un slot chacun | Deux `candidate.json` retenus du Root de V16/V17 | Donnée retenue relue | Établi pour ces deux fichiers |
| F9 | L'arbre suivi de `task-2` ne contient pas `docs/task.md` ; celui de `task` ne contient pas `docs/task-2.md` | Mêmes fichiers, champ `tracked` | Donnée retenue relue | Établi pour ces deux fichiers |
| F10 | Les deux plans déclarent le même contrôle `check-fbaeb3040d86d86e0d024d23` avec l'entrée `tracked.txt`, de même empreinte dans les deux arbres (préfixe `f388bd51de6897e8`) | Mêmes fichiers | Donnée retenue relue | Établi : entrée de base partagée |

Empreintes des octets lus : [index V18](RUNTIME510-T04-RACCORD-20261209.json).

**Non établi par cette lecture :**

- l'assemblage de la revue managed dans 510 (`assemble_managed_using`) n'a pas été relu dans
  l'archive ; F5/F6 portent sur le contrat et le plan, pas sur toutes les lectures du reviewer ;
- le couplage à l'acceptation est déduit de F5/F6, jamais observé ;
- le comportement du sélecteur de revue avec A `running` et B candidate n'est pas exercé ;
- l'exécution simultanée de deux workers n'est ni requise ni démontrée ;
- la référence 510 ne connaît pas de contrôle « méthode » ; l'arbre courant en porte un
  (`method-managed-candidate-required`), hors portée de cette comparaison.

L'arbre courant du dépôt diffère de l'archive pour `process.rs`, `task_validation.rs` et
`managed_repository_candidate_store.rs` (changements d'autres chantiers) ; le passage F1 y est
présent à l'identique (l.156–159). Les affirmations ci-dessus visent l'archive 510.

## Comportement vérifié de la porte de contrôle

Schéma du comportement lu dans la source archivée de 510 (F1–F4). Il ne décrit pas une exécution
nouvelle.

```mermaid
flowchart TD
    J[Job de contrôles Active] --> H{Origine SQL liée<br/>à un candidat ?}
    H -- non : ordinary --> S0[Pas de session managed]
    H -- oui : managed --> S1[Session : copie possédée<br/>du candidat]
    S0 --> P0[Observation des sources<br/>entrées relatives au Root]
    P0 -- entrée absente --> R0[Refus task-validation-input<br/>observé en V15]
    P0 -- entrées présentes --> G0[Porte d'exécution]
    G0 --> R1[Refus task-validation-i0-context-required<br/>lu, non observé]
    S1 --> P1[Observation des sources<br/>dans la copie du candidat]
    P1 --> G1[Porte d'exécution :<br/>cwd et confinement I0 du candidat]
    G1 --> X[Commande exécutée<br/>observé en V16/V17]
```

## Deux routes comparées

| Critère | R-ORD : ouvrir ordinary/I0 | R-MAN : managed, un candidat par lot |
| --- | --- | --- |
| Exactitude vis-à-vis de 510 | Impossible sans changer le moteur : F1/F2 | Parcours déjà observé pour une tâche (V16) puis la seconde (V17) |
| Sécurité | Demanderait un nouveau contrat de confinement d'un contrôle au cwd Root | Réutilise le confinement I0 existant, sans relâchement |
| Reprise | Aucune base observée | Original, réconciliation et rejeux observés en E0 (V17) |
| Effort | Évolution moteur + revue de sécurité + nouvelle référence | Adaptation du banc : entrées propres à chaque lot, ressources dès l'origine |
| Compatibilité S01 | Ferait de S01 un changement de frontière de sécurité | Garde les huit exigences inchangées ; ajoute le cas « acceptation d'une voisine » |

**Choix de cadrage du coordinateur, révisable, à adopter par Fabrice : R-MAN.** R-ORD reste une
limitation de référence consignée, pas un travail de T0. Ce choix révise la proposition V3
« aucun dépôt géré/cohorte dans ce nominal » ; cette proposition reste dans l'historique.

## Indépendance sous R-MAN — état cible, non vérifié

```mermaid
flowchart LR
    subgraph Work[Un Root, un Work, un dépôt managed]
      B0[(Commit de base commun)]
      B0 --> CA[Candidat A<br/>docs/facturation/a/*]
      B0 --> CB[Candidat B<br/>docs/facturation/b/*]
      CA --> KA[Contrôle A :<br/>lot A + snapshot A]
      CB --> KB[Contrôle B :<br/>lot B + snapshot B]
      KA --> RA[Revue A en attente]
      KB --> RB[Revue B]
    end
    RB -. acceptation de B .-> X[Cohorte de A change :<br/>cas de conflit I-03, à refuser ou reprendre]
```

Schéma **cible**. Rien de ce second schéma n'est exécuté ; seule la séparation des deux candidats
sur une base commune est appuyée par F8/F9.

| Dimension | État sous R-MAN | Reste à prouver |
| --- | --- | --- |
| Métier | Deux lots complets aux données distinctes déjà préparés ([dossier](s01-deux-lots-20261206/README.md)) | Contrôle hors ligne au même contrat que `check_lot.problems`, sans faux PASS (QQ-04) |
| Preuves et autorité | Candidats et copies séparés (F8/F9) ; cohorte sans la voisine non acceptée (F5/F6) | Entrées propres à chaque lot au lieu de `tracked.txt` (F10) ; sources et prompt de A identiques avant/après la revue de B |
| Exécution et ressources | Un seul reviewer actif, writer commun, plafond de revues commun | Ressources réservées dès la création du Work ; aucune hausse, remise ou duplication ensuite |

## Suite de T0.4 — non exécutée

1. **Banc deux lots managed** — helpers/vérification : nouveau Work de fixture, deux tâches
   `prepare-a`/`prepare-b`, entrées `docs/facturation/{a,b}/` déclarées par lot, plafond de revues
   prévu à la création pour A, B et les reprises. Nominal valide avant toute faute.
2. **Adaptateur de contrôle hors ligne (QQ-04)** — fixtures : mêmes règles de complétude et de
   trésorerie que le banc historique, refus et diagnostics conservés.
3. **Comparaison I-01** — coordinateur : sources et prompt de A avant/après la revue de B.
4. **Variante I-03 reformulée** — moteur/sécurité : effet de l'acceptation de B sur l'original de A.

Condition de reprise : accord de Fabrice sur R-MAN et sur l'exécution d'un nouveau Work de fixture
inerte sur l'image 510 retenue. Un nouveau Work sert un cas distinct annoncé ; il ne remplace pas
`w-9b2e6aa74f1b4fce69dbe17f`, dont les revues restent consommées 2/2.

## Exécution du banc deux lots — 9 décembre 2026

Décision de Fabrice dans la session : route managed adoptée, banc autorisé. Helper
`tools/verification/runtime510_two_lots.py`, recette `tools/verification/recipes/runtime510-two-lots.json`,
image 510 retenue (SHA `fb1b4046420b41c69d6168fa73311c1624824b9e41d3c49e13536cfbf0a80911`, profil
normal sans feature de fixture). Preuves sous
`/run/media/fpizzi/SWARM2/swarm-evidence/runtime510-retention-6jd6k_zt/`.

**Résultat : PASS au second essai, pour un parcours séquentiel.** Statut enregistré
`PASS_TWO_MANAGED_LOTS_SEQUENTIAL_ONLY`, Work `w-11bdf840da8b01d9964e5776`, Root fictif
`/run/media/fpizzi/SWARM2/tmp/swarm-model83-lnjo8og_`.

| Critère | Observation | Verdict |
| --- | --- | --- |
| Règle de contrôle hors ligne (QQ-04) | `check_lot.problems` extraite octet pour octet ; lots A et B conformes à leur snapshot ; lot A contre snapshot B refusé ; lot tronqué refusé « lot incomplet » | PASS, vérification locale de la règle, hors moteur |
| Deux exigences, une tâche par lot | `task` → req-1, `task-2` → req-2, relu par `work show` | PASS |
| Candidats séparés | Base commune `25ee67e299…`, résultats `60aff6211e…` et `d2f706729d…`, copies distinctes | PASS |
| Entrées de contrôle propres | Contrôle A : `docs/facturation/a/{lot,snapshot}.json` ; contrôle B : `docs/facturation/b/…` ; identifiants de contrôle distincts ; témoin de chaque contrôle présent dans sa seule copie | PASS |
| Contrôles réels I0 | `controls_passed` pour chaque lot, aucune tâche acceptée | PASS |
| I-01 : entrées de revue de A avant/après la revue réelle de B | Protocole managed identique (`7e90a750…`) ; seules différences de la réponse : `remaining_review_calls` 4→3 et `work_revision` 28→30 | PASS |
| Revues réelles | B puis A, originaux SR1 relus, protocole et prompt liés ; A revue avec le protocole lu avant B | PASS |
| Ressources | Plafond 4 fixé à l'activation du planning, 2 appels consommés, plafond inchangé ; journal Trust/BLP identique | PASS |
| Acceptation | Les deux tâches restent `submitted` | Aucune acceptation |

**Portée et limites.**

- Les lots et snapshots sont des données de fixture commitées dans la base du dépôt, pas une
  production des workers. L'arbre suivi de chaque candidat contient donc aussi les fichiers de
  l'autre lot, à l'identique ; seul le contrôle est limité à son lot.
- Parcours séquentiel : deux workers l'un après l'autre, puis contrôles, puis revues. Aucun
  parallélisme, aucune revue A non terminale pendant la revue de B. **S01-R1 n'est pas testé.**
- Le plafond de revues est une ressource commune observée (4→3) : B consomme un appel que A
  aurait pu utiliser. Ce n'est pas un conflit de sources, c'est une réserve partagée.
- Variantes I-02 (entrée partagée modifiée) et I-03 (acceptation d'une voisine) non exécutées ;
  deux appels de revue restent prévus pour elles sur ce Work.
- Aucun fournisseur réel, aucune identité de Fabrice ; BLP globale toujours non qualifiée par 510.

**Premier essai FAIL, conservé** (`two-lots-01`, `two-lots-recipe-01`, diagnostic
`two-lots-01-diagnostic`). Cause établie : la fixture partagée `tests/rust_managed_auto_worker.py`
exigeait que le tour de l'autre tâche soit encore `waiting` après la pause. Le journal des tours
montre sa libération sans agent 1,0 s après `mission.pause`, le serveur n'étant arrêté que 2,5 s
après. C'est le comportement écrit de 510 (`mission_workspace_fifo.rs`, synchronisation d'un
ensemble vide après retrait de la permission) ; en V16 le serveur s'arrêtait avant ce passage.
Course de la fixture, ni effet des deux lots ni défaut moteur. Correction générale : l'assertion
accepte un tour `waiting` intact ou un tour `released` sans propriétaire ; un tour acquis ou
attribué reste un échec. Le second message de l'échec (« unknown adopted live child ») est une
conséquence du chemin d'erreur ; le processus n'existait plus au contrôle suivant. Le Root du
premier essai n'a pas été réutilisé ni modifié après diagnostic en lecture seule.

`recipe.py verify` : intégrité VERIFIED des deux dossiers, statut enregistré FAIL pour 01 et PASS
pour 02. La base de fixture a été lue en lecture seule pour le diagnostic du premier essai.

**État de T0.4 après le banc** : raccord tranché, indépendance des entrées de contrôle et des
sources de revue établie pour ce parcours séquentiel managed. I-02 et I-03 sont exécutés dans la section suivante. Restent ouverts la
baseline où A est non terminale et masque B (S01-A), la reprise de A après acceptation de B, et T0.5.

## Variantes I-02 et I-03 — nuit du 9 décembre 2026

Helper `tools/verification/runtime510_two_lots_variants.py`, recette
`tools/verification/recipes/runtime510-two-lots-variants.json`, même image, même Work
`w-11bdf840da8b01d9964e5776`. Aucun appel de revue, fournisseur, écriture SQL ou SDK : seulement des
aperçus publics et une publication publique. **PASS au premier essai**, statut
`PASS_VARIANTS_I02_I03_OBSERVED`, intégrité du dossier de recette VERIFIED.

| Cas | Observation | Verdict |
| --- | --- | --- |
| Témoin | Aperçu de publication de A puis de B : original natif et candidat courant vérifiés, avis `passed` ; Work, ledger et journal Trust inchangés | PASS |
| I-02 — entrée consommée altérée | `docs/facturation/a/snapshot.json` modifié sur place dans la copie du candidat de A. Aperçu et publication de A refusés `managed-candidate-raw-source-changed` ; aperçu de B toujours vérifié ; état inchangé ; octets et horodatages restaurés, aperçu de A de nouveau vérifié | PASS : refus limité au lot touché |
| I-03 — acceptation de la voisine | `task publish` de B : `task-2` `accepted`, commit candidat du Work = commit revu de B, révision 33, appels de revue toujours 2/4, ledger identique, enregistrement de revue de A conservé | PASS |
| I-03 — effet sur A | Aperçu et publication de A refusés `managed-candidate-directory` (ouverture de répertoire, ENOENT). Entrées de revue de A refusées `task-validation-review-recovery-unported`. Work inchangé par ces refus ; A reste `submitted` | PASS : A n'est plus publiable avec sa revue d'avant |

**Lecture du refus I-03.** Le répertoire du candidat revu de A existe toujours, intact, sous
`candidates/bd93fce301a8…`. Le refus ne vient donc pas d'une suppression. Explication cohérente avec
F5 à F7, non démontrée pas à pas : les coordonnées du candidat de A sont recalculées avec le nouveau
commit de base et une cohorte qui contient maintenant B, et désignent un candidat qui n'existe pas.

**Ce que cela établit pour S01.**

- Le couplage à l'acceptation, déduit en V18, est maintenant **observé** : accepter B rend la revue
  de A inutilisable pour une publication.
- Dans 510, le chemin qui permettrait de reprendre A après cela répond
  `task-validation-review-recovery-unported`. La reprise de A n'a pas été exercée ; ce code est une
  limite de la référence à instruire, pas une conclusion sur le moteur courant.
- Conséquence pour S01-R1 : « A intacte » doit être précisé. Laisser B avancer jusqu'à sa revue ne
  touche pas A (banc du 9 décembre) ; laisser B être acceptée invalide la publication de A.

**Limites.** Un seul fichier altéré, par un écrivain de même UID et sur place ; pas de substitution
d'inode, de lien ou de modification de la base du dépôt. L'acceptation de B est un état irréversible
de ce Work fictif. Aucune reprise de A, aucun worker relancé. Revue de même session.

## Baseline S01-A — la revue non terminale de A masque B (nuit du 9 décembre 2026)

Helper `tools/verification/runtime510_masked_baseline.py`, recette
`tools/verification/recipes/runtime510-masked-baseline.json`, préparation par
`runtime510_two_lots.py --stop-after-controls`. Nouveau Work de fixture annoncé
`w-ef23769dfce4968e354658b9`, plafond de revues 4 fixé à la création. Aucun changement du moteur.

**Sélecteur lu dans l'archive 510** : `RootStore::run_next_mission_review`
(`root_store/reviewer_native/runtime.rs` l.367–384) parcourt les tâches `submitted` contrôlées dans
l'ordre du Work ; si la revue de la tentative courante est `running`, il retourne
`review-running-state-requires-reconciliation` sans examiner les tâches suivantes.

| Étape | Observation | Verdict |
| --- | --- | --- |
| Préparation | Deux lots contrôlés, aucune revue, 0 appel | PASS |
| Vidage du planner | Deux pas de planning publics ; le programme inerte acquitte exactement les événements livrés sur stdin, sans opération ; 6 puis 1 événements en attente, puis 0 | PASS |
| A non terminale | Vraie revue de A, original SR1 complet (`waited`, sortie 0), publication empêchée par un répertoire vide possédé ; revue `running`, 1 appel | PASS |
| Témoin B | Entrées de revue de B lisibles, cohorte = B seule, B sans revue | PASS |
| `mission watch` réel | Échec dont les causes contiennent `review-running-state-requires-reconciliation` ; B non revue ; appels inchangés (1) ; aucun fournisseur de revue lancé ; original de A et ledger identiques | PASS : B masquée |
| Revue directe de B | `task review` de B par son identifiant **admise** pendant que A reste `running` : revue `passed`, 2 appels, original de A inchangé, aucune acceptation | Observé |

**Ce que la baseline établit.** Le masquage de B vient du sélecteur automatique : le moteur admet la
revue de B quand elle est demandée directement, A étant toujours non terminale. C'est le
reproducteur attendu pour S01-A (T2) : même état, sélection automatique refusée avant B.

**Défauts de méthode et limites, à lire avec le PASS.**

- Premier essai de la recette FAIL, conservé (`baseline-01`, `baseline-recipe-01`) : ma proposition
  de planner acquittait un événement du scope `root` alors que le moteur a servi `child` ;
  refus `planning-decision-input-not-delivered`, état conservé, une activation consommée. Corrigé
  dans le helper, reprise sur le même Work.
- Dans le run PASS, le helper a interrompu le watch par SIGINT trop tôt : sa condition d'arrêt
  cherchait « review » dans tout l'enregistrement et a rencontré le champ `automatic_reviewer`.
  Corrigé (nom d'événement seulement). Observation complémentaire hors recette
  (`baseline-02-watch-rerun`) : le watch sort de lui-même, code 2, sans signal du helper.
- Le refus du sélecteur n'est pas isolé comme cause unique : il est accompagné de
  `native-validation-source-changed` dans le premier watch et de
  `planning-activation-budget-exhausted` dans le second. Il est la cause commune aux deux.
- L'événement `mission-watch-blocked` annonce `automatic_reviewer: false` alors que la cause du
  sélecteur apparaît dans l'échec. Lu ensuite dans l'archive 510 : ce champ est une constante
  littérale des enregistrements (`swarm-cli/src/mission_watch.rs` l.660, 702, 786), pas un état
  calculé. Il ne dit donc pas si le rôle de revue s'exécute ; ne pas s'en servir comme témoin.
- La revue de A est laissée non terminale, non réconciliée ; l'obstacle possédé est retiré.
  Quiescence, Q5 et E0/E1 non traités. Revue de même session.

## Revue de l'incrément

- **Politiques codées en dur** : `REVIEW_CALLS = 4` est une entrée de fixture déclarée (une revue
  par lot, plus une par lot pour les variantes annoncées), pas une politique produit. Les tâches
  `task`/`task-2` et exigences `req-1`/`req-2` sont les identifiants de la fixture réutilisée. Aucun
  délai, watchdog, plafond de tentatives ou repli ajouté.
- **Fonctions** : toutes les fonctions du helper portent une docstring (entrées, erreurs, effets, limites) ;
  commentaire de contrat ajouté à l'assertion corrigée de la fixture partagée.
- **Erreurs** : tout refus CLI arrête le parcours et publie `failure.json` ; le contrôle sort en
  échec avec la cause sur stderr ; un lot non conforme ne peut pas donner un PASS vide.
- **Version EN** : les notes de `docs/recherche/RUNTIME*` sont tenues en français seulement ;
  le contrat du helper est ajouté en FR et EN dans `tools/verification/RUNTIME510-NOMINAL*.md`.
- **Revue** : lecture de cette session, non indépendante. S01-R1 à R8 restent **NON TESTÉS** ;
  SA-06/SQ-08 et T0.5 restent ouverts.
