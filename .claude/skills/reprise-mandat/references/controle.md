# Contrôle de reprise

Une tâche reçoit un identifiant stable dans sa discussion. Le coordinateur cite une décision ou une preuve datée dans le registre. Il augmente la révision lorsqu’une décision ou un fait **change**. Une nouvelle journée, un réveil identique ou un déplacement dans le répertoire ne justifient pas de réarmer une tâche. Reprendre le répertoire de travail de la session.

    python3 ~/.codex/skills/reprise-mandat/scripts/reprise.py record --session IDENTIFIANT_REEL --task revue-source --revision 1 --state ready --evidence "Fiche du projet, décision et révision examinées"

Utiliser l’identifiant réel de la session du lanceur. Sous Codex, vérifier la valeur de CODEX_THREAD_ID quand elle est exposée. Dans Claude Code, utiliser l’identifiant de session affiché par le lanceur. Garder les références courtes et sans données sensibles. Le travail de saisie relève du coordinateur qui connaît le mandat. Le registre technique ne déduit aucun droit du texte d’une note.

| État | Condition à inscrire dans Obsidian |
| --- | --- |
| ready | Action précise, autorité, droits et préconditions vérifiés |
| human | Décision attendue, autorité compétente et périmètre affecté |
| external | Événement externe attendu et révision concernée, par exemple la CI |
| withdrawn | Retrait humain et portée ; conserver la décision |
| delivered | Preuve de remise au demandeur et éventuelle acceptation distincte |

Une nouvelle consigne humaine invalide les rappels prêts de cette session et de ce répertoire. Requalifier la tâche après lecture de la consigne. Le hook Stop consomme au plus un rappel prêt par passage. Il n’exécute aucun travail, ne contacte aucun agent et ne réveille pas une session déjà arrêtée. Un rappel consommé ne prouve aucune livraison, son émission n’est pas atomique avec sa réception par le lanceur. En cas d’arrêt entre les deux, rapprocher le journal et la fiche avant toute reprise. Plusieurs tâches prêtes doivent être examinées par le coordinateur. Si le registre est inaccessible, le diagnostic Python conserve l’erreur ; rapprocher manuellement les preuves.

Pour la recette de continuité, partir d’une tâche suspendue et d’une suite indépendante prête. Vérifier la révision du mandat, le rejeu, le retrait et l’isolement entre sessions et répertoires. Sur un cas réel, relever la décision de reprise et le résultat remis au demandeur pendant que la suspension reste en vigueur. Ce contrôle fonctionne au niveau du lanceur.

Le chemin historique du registre reste `~/.local/state/swarm-continuity/decisions.sqlite3` pour retrouver les décisions existantes. Il ne prescrit aucun produit, dépôt ni service particulier.

Le hook UserPromptSubmit valide invalide les rappels disponibles pour la session et le répertoire résolu, et ouvre un contrôle de fin de tour dans la table distincte turn_checks. Il ajoute au message le rappel de rapprochement via hookSpecificOutput.additionalContext. Le premier Stop valide réclame ce contrôle dans la même transaction que l’éventuelle consommation d’un rappel prêt. Avec une tâche prête, il demande aussi de vérifier la révision. Avec uniquement des lignes historiques, il demande le rapprochement général. Les statuts et révisions restent intacts. Les états human, external et withdrawn ne rendent aucune tâche prête.

### Rappels par tour et révisions prêtes

Le registre utilise le répertoire résolu et l’identifiant natif de session. Une soumission valide invalide les rappels disponibles et ouvre le contrôle suivant. Avec `turn_id`, une soumission déjà connue est ignorée. Un Stop d’un autre tour ne peut pas consommer un contrôle identifié en attente. Un identifiant absent ou JSON `null` utilise le parcours sans identifiant. Une chaîne vide ou blanche, ou une valeur non nulle d’un autre type, fait ignorer l’événement. Stop exige `stop_hook_active: false`. Si le champ est absent ou si le rappel est déjà actif, le script laisse terminer.

| Cas | Rappel et effet sur le registre |
| --- | --- |
| Premier Stop valide pour le contrôle en attente | Un rappel. S’il existe plusieurs tâches disponibles, la transaction sélectionne la première par identifiant de tâche et consomme uniquement sa disponibilité. Le rappel demande de relire toutes les suites du mandat. |
| Tours identifiés successifs sans soumission | Premier rappel conservé. Pour une attente vérifiée identique, la réponse suivante est `{}`. Le contrôle du tour reste enregistré. |
| Sans identifiant, aucun contrôle antérieur et aucune soumission observée | Le premier Stop admissible demande un contrôle général si le registre est vide, si une tâche est encore ouverte ou si un plan a été lié. Un historique entièrement retiré ou livré sans plan reste silencieux. |
| Tour identifié déjà contrôlé | Aucun rejeu pour cet identifiant. Un autre tour identifié admissible peut consommer une tâche encore disponible, même sans nouvelle soumission. |
| Sans identifiant, contrôle déjà effectué | Un rappel devient possible si une nouvelle révision prête a été enregistrée après le contrôle. Ce rappel sélectionne une tâche et efface les marques du lot. Les autres tâches gardent leur disponibilité mais ne rouvrent pas le contrôle avec leurs anciennes marques. |
| Retrait ou remplacement avant Stop | La marque de la révision supplantée disparaît. Le retrait laisse la tâche indisponible. Une autre tâche prête peut toujours être sélectionnée. |

Une révision identique rejouée est inerte. Sans identifiant, le script ne peut pas distinguer une soumission retransmise d’une nouvelle, ni rattacher un Stop retardé à son tour d’origine. La transaction empêche deux Stop concurrents de réclamer le même contrôle. L’émission du rappel, sa réception et la remise effective de la tâche sont trois observations distinctes.

#### Attentes identiques et supervision

Après un premier contrôle sans soumission, le hook conserve une empreinte par répertoire et session dans `wait_notices`. Il compare dans la transaction les critères liés, le résultat de la vérification du plan et des remises, les révisions y compris closes et les versions des décisions humaines du projet. Il ne réduit que les rappels généraux de tours identifiés sans soumission observée. Pas de réduction sur tâche prête, lien de suite ouvert, contrôle en attente, critères absents, écart ou revue APEX manquante. Une nouvelle soumission valide ou une délégation nouvellement enregistrée efface le repère. Une erreur SQLite annule la transaction. Aucun délai, aucune lecture du texte de la réponse, aucune dispense de contrôle.

Une absence de soumission observée ne permet pas de reconnaître l’origine d’un tour. Le hook ne voit ni l’espace disque, ni les nouveaux tours distants, ni tous les changements hors registre. Avant chaque bilan, le superviseur compare les derniers retours originaux, la commande et ses exécutables, les entrées, les propriétaires et les conditions réelles. Un échec de prévol ne doit pas masquer un changement indépendant. Ne pas rejouer le travail. La preuve attendue reste le résultat vérifié chez le demandeur.

**English.** When identified turns arrive without a submission, the first check remains visible. Only an unchanged, verified wait with pinned criteria and no ready work or open successor can suppress a duplicate prompt. New submissions, delegation events, policy revisions or mismatches require a fresh check. Supervisors still check external returns, executable identity and storage separately. Deduplication cannot recover an interrupted client.

Un Stop ne peut prolonger qu’un tour dont le client traite encore cet événement. Si le client s’arrête sans émettre Stop, le registre reste consultable, mais ce hook ne redémarre ni le processus ni le tour. Une reprise externe doit respecter la dernière décision humaine, vérifier la révision et exclure un autre exécutant actif.

La table turn_checks est créée à la première utilisation sur le chemin normal. La base existante reste compatible et les erreurs SQLite remontent au lanceur. Aucun fichier de transcription n’est lu. Le contrôle ne crée aucun droit, ne réveille pas un client fermé, et ne déclenche aucun travail à lui seul. Pour qualifier un client, rapprocher une trace native et le résultat réellement rendu au demandeur.

Pour la recette `reprise-apex`, le lanceur doit d’abord admettre le volume externe,
la réserve et les dossiers privés, puis les garder ouverts pendant l’exécution.
Les scénarios de commande, délégation et plan utilisent explicitement le dossier
`TMPDIR` existant, absolu et canonique, sur un autre système de fichiers que la
racine. Si ce dossier est absent, relatif, indirect, sur la racine ou inutilisable,
la préparation échoue avant le registre de test. Python ne doit chercher aucun
répertoire de secours. La comparaison de périphériques ne vérifie ni l’UUID du
support ni sa capacité. Ces contrôles restent à la charge du lanceur.

Régression à qualifier sur le support admis. Vérifier le témoin et son emplacement,
puis dans un enfant isolé retirer `TMPDIR`, fournir un chemin relatif, un lien,
un chemin local et un répertoire externe inexistant. Observer le refus avant toute
création et l’absence de repli, y compris si `TEMP` et `TMP` restent définis.
Revenir au chemin admis et contrôler la reprise. Ne pas déplacer un dossier actif.

Recette isolée depuis scripts, avec TMPDIR sur un volume de test autorisé : /usr/bin/python3 -B -m unittest -v. Les cas historiques reproduisent l’invalidation d’une révision prête et contrôlent les états de pause, de retrait et d’attente externe. Les appels concurrents couvrent le registre initialement absent et la séparation des sessions et des répertoires. La suite portable vérifie aussi le rejeu, le retard et la nouvelle révision prête sur des bases temporaires. La vérification des points d’entrée de chaque lanceur relève de sa recette d’intégration.

## Dépendance externe

Avant de classer une tâche en attente, séparer la preuve extérieure des actions qui restent au coordinateur.

1. Nommer la pièce manquante, le critère bloqué et la raison vérifiable. Chercher dans le mandat, les sources habilitées et les dernières remises qui peut la fournir et par quel canal. Un rôle théorique ne désigne personne.
2. Inscrire et exécuter les actions indépendantes dans le plan, les critères et le registre de même révision. Une ligne dans les notes ne suffit pas. Vérifier d’abord le travail en cours et les reçus. Réutiliser le fil responsable. Pour une suite neuve autorisée, [lier la suite à la remise](#conserver-la-suite-dès-la-remise). Si elle a été omise, la récupérer sans rejouer la remise. Ne pas attendre le prochain réveil si elle est réalisable maintenant.
3. Préparer la demande exacte. Si seul l’utilisateur connaît le titulaire, demander en une phrase qui décide ou où se trouve la désignation. Expliquer ce que sa réponse permettra et ce qui restera à vérifier. Ne jamais lui demander de créer une discussion, de relancer une équipe ou de refaire un contrôle accessible. Ne pas redemander une décision acquise.
4. Distinguer identité déclarée, habilitation vérifiée, autorisation d’envoi et preuve de réception. Ne rien envoyer à un tiers sans autorisation explicite. Pour un relais autorisé, [lier le retour](revues.md), vérifier le message de même révision et appliquer la décision dans les droits existants.
5. Conserver le responsable, le prochain fait vérifiable et la première action à son arrivée. Contrôler le chemin réellement exécuté. Une minuterie active ne prouve ni reprise après panne ni livraison.

**Cas de contrôle** — Si une habilitation manque et qu’un essai isolé est autorisé, l’attente globale est refusée. Le coordinateur exécute l’essai, prépare la demande et identifie l’autorité. Si le titulaire est déjà établi, aucune question d’identité. Si le reçu est incertain, rapprocher les deux fils sans renvoi.

**EN** · Separate external evidence from work the coordinator can do now. Check authorized sources and existing receipts, record and execute independent tasks, prepare the request and ask only for the missing decision or identity. Verify authority, permission to send and receipt separately. A scheduled wakeup is not recovery evidence.

## Portée de l’attente

`pending --next` et `handoff` renvoient `coordination`. Le champ `scope=project_session` désigne uniquement le répertoire et la session examinés. Le statut global reste `project_status=not_established`. Une file vide et le code 0 de `--require-wait` ne vérifient ni les autres fils ni la réception d’un message. Même un reçu rapproché localement reste à vérifier chez son destinataire.

1. Lire `coordination.sources` avant de reconduire une attente. Ces positions désignent les fiches [associées](attente.md#fiches-associées) modifiées ou indisponibles. Identifier la dernière action et son auteur, le tour effectivement reçu et le résultat. Conserver les états inconnus. Une référence inaccessible interdit de conclure à l’absence de remise. Les tâches indépendantes restent à vérifier dans `next_checks`.
2. Un agent délégué consulte son mandat et la dernière décision du coordinateur par le canal autorisé. Il livre le travail possible, puis indique la pièce précise attendue, son propriétaire et la suite de son fil. Si le reçu précède une mise à jour, la nouvelle pièce reste à rapprocher. Ne conclure ni à l’inactivité globale ni à une absence de message sur la seule foi d’une note.
3. Le coordinateur vérifie les remises sur le parcours du demandeur, contrôle les branches indépendantes et décide dans ses droits. Séparer la revue d’un échec passé de la qualification suivante. Deux résultats distincts ont des identifiants distincts. Aucune répétition d’un envoi ni changement de référence sans preuve.
4. Si deux fiches se surveillent, la révision d’une référence peut modifier l’autre fiche sans nouveau fait métier. Comparer les résultats et les déclencheurs. Conserver les références techniques dans une note de critères séparée si nécessaire, sans écrire dans le registre d’autrui. Ne pas entretenir une boucle de mises à jour réciproques.

**EN** · The check covers one project directory and session. A local wait does not establish project status or delivery to another thread. Check changed sources, the requester’s actual turn and independent assignments before waiting. A source change is never permission to resend.

## APEX et discussions filles

**PARENT-SUITE v1** s’applique à tous les projets, aux nouvelles discussions et aux fils déjà ouverts lors de la prochaine remise utile. Lire la skill APEX du projet si elle existe. À défaut reproduire les quatre contrôles ci-dessous. Une mission documentaire reste documentaire. Aucun rappel ne donne autorité pour exécuter, réémettre, modifier une configuration ou contacter un tiers.

1. Analyser la demande originale et le dernier résultat reçu dans le fil du demandeur. Identifier ce que le client ou l’utilisateur doit constater une fois l’objectif atteint.
2. Préparer le plan par critère, chemin, responsable, révision, préconditions et preuve. Vérifier si une tentative existe et qui la détient. Distinguer une suite locale, une délégation, une dépendance et une décision réservée.
3. Réaliser les étapes admises. Transmettre au producteur le mandat, sa révision, les protections applicables et leur version. La discussion fille confirme, applique APEX elle-même et fournit les références de l’application, les limites et la suite. Contrôler le retour dans le fil destinataire. Sur réponse incertaine, rapprocher sans renvoyer. Ne réveiller personne pour distribuer une règle.
4. Vérifier le véritable appelant hors test. Quand seul le test appelle le lecteur, conserver la preuve du banc et identifier la tâche de raccord. Séparer source, recette, installation et observation. Pour chaque branche indépendante, vérifier son propriétaire, sa tentative et son reçu. Inscrire chaque étape réalisable avant toute attente. Comparer les pièces originales, y compris si plusieurs remises sont intervenues entre deux contrôles.

Les hooks de soumission et de fin de tour donnent cette consigne, ainsi que les événements de délégation pris en charge par le client. Pour une conversation séparée, la transmettre explicitement dans le mandat. Un accusé ne prouve ni le chargement du hook ni une reprise après extinction. Le superviseur reste chargé de la transmission et de la vérification.

### Contrôle de la remise

Chaque réponse de suivi produite par `pending --next` et `handoff` contient la consigne `apex_check`, même si les listes sont vides ou concordantes. Cette consigne commune ne contient aucun identifiant du dossier. Elle ne constitue pas un verdict. La vérification des preuves reste nécessaire, y compris si `wait_allowed` vaut vrai.

**EN** · Every follow-up from `pending --next` and `handoff` includes the same `apex_check` instruction, even on an empty or matching list. It records no evidence or verdict.

Contrôler la version effectivement installée. En l’absence du module `return_audit.py` ou du champ `apex_snapshot` lors d’une attente concordante après remise, appliquer manuellement le contrôle complet et documenter la limite. Ne pas ajouter un champ inconnu à un lecteur ancien.

Avec le contrat v1, `pending --next --require-wait` conserve les refus existants. Avant d’accepter une attente concordante après un `handoff`, le script compare aussi le registre des retours au bilan APEX dans le bloc `reprise-criteria`. Même si les trois listes omettent une suite, une remise sans bilan courant empêche l’attente. Le code 3 appelle une revue. Une lecture impossible ne vaut jamais permission. Rapprocher d’abord les autres écarts. Une tâche prête est à traiter immédiatement.

Relire en privé `plan_check.apex_return` et les originaux. Une nouvelle empreinte seule ne justifie jamais de remplacer l’ancienne. Après cette revue, ajouter au niveau de `criteria` le champ `apex` suivant en adaptant toutes les valeurs. Relier par `bind-criteria` avec l’ancienne empreinte puis vérifier à nouveau le résultat. Les identifiants restent privés. Ne pas enregistrer de secret.

```json
{
  "snapshot": "<apex_snapshot du même état après revue>",
  "analysis": "<besoin et écarts>",
  "plan": "<critères et propriétaires>",
  "delivery": {
    "task": "A", "revision": 2, "receipt": "<retour vérifié>", "mode": "delegated",
    "thread": "<fil fille>", "turn": "<tour>", "protection": "PARENT-SUITE v1",
    "ack": "<accusé distinct>", "application": "<pièce vérifiée>"
  },
  "stages": {
    "source": {"state": "todo", "task": "B", "revision": 1, "owner": "Producteur", "evidence": "seul le test appelle la fonction"},
    "recipe": {"state": "verified", "evidence": "témoin de banc uniquement"},
    "installation": {"state": "excluded", "evidence": "hors du mandat de cette livraison"},
    "observation": {"state": "blocked", "task": "C", "revision": 1, "owner": "Superviseur", "evidence": "fenêtre isolée requise"}
  }
}
```

Ici B interdit l’attente. Vérifier le mandat et l’absence de tentative, puis attribuer B une seule fois. Un état `verified` de la source exige aussi `caller`, référence vérifiée distincte de la preuve du code. Pour un retour local, `mode` vaut `local` et ne conserver que `task`, `revision`, `receipt` et `mode`. Une attente `blocked` doit correspondre aux critères, au plan et au registre. Justifier chaque exclusion. Une attestation structurelle ne peut ni découvrir seule un besoin implicite ni authentifier le contenu des références. Vérifier le rôle du producteur et la réalité de chaque référence. Les tests de régression sont dans [test_return_audit.py](../scripts/test_return_audit.py).

**EN** · Check APEX on every resumption, assignment, return and before waiting. Pass the applicable protections to each child on its next authorized assignment. Verify acknowledgement and application separately. Trace the non-test caller and account for source, recipe, installation and live observation. A missing, stale or incomplete review prevents an otherwise matching wait after a recorded return. An unassigned step requires reconciliation, never blind dispatch. A manual review remains necessary on older installations and to establish the truth of every reference.

### Préparer une recette dont l’exécution est différée

Quand `apex.stages.recipe.state` vaut `blocked`, ajouter à `stages` une entrée
`preparation` avec sa propre preuve. L’ancien format reste lisible. Son attente
est refusée si cette entrée manque ou répète la preuve du blocage.
`pending --next --require-wait` rend alors 3 et indique
`review_preparation_before_wait`. Le rappel ne donne aucun droit.

Vérifier la source, le sélecteur et l’appelant réel avant de déclarer
`{"state":"verified","evidence":"<référence exacte de préparation relue>"}`.
Pour une préparation encore due, déclarer `todo` avec `task`, `revision`,
`owner` et `evidence`. Rapprocher les tentatives et mandats existants. Si
la suite est neuve et autorisée, la lier à la remise avec `--follow-task`
et `--follow-evidence`, puis l’engager une seule fois. Une attribution
préexistante exige la lecture de son retour. Une issue incertaine exige
un rapprochement sans renvoi. Un vrai blocage de la préparation exige
`blocked` avec sa décision, son propriétaire et son déclencheur concordants.
Justifier `excluded` par le périmètre. Ne pas déduire une exécution de la préparation.

**EN** · A blocked recipe requires a separate `preparation` stage. A missing
or repeated hold reference prevents waiting. Use the existing stage fields
and check the owner and original evidence. Bind a new authorized step once,
then act on it. Reconcile existing or uncertain effects without reissuing.
The reader checks declarations and cannot authenticate the references.

### Recette PARENT-SUITE v1

Le manifeste `tools/verification/recipes/pq01-desktop-readers.json` comporte trois étapes pour les lecteurs, le pont et la [capture intégrée](../scripts/test_desktop_pipeline.py). Vérifier la réserve sur l’hôte et le volume selon le [contrat du pilote](desktop.md#pilote-extérieur) avant toute exécution et jusqu’à la fin des écritures. Comparer les sources du lanceur et du résolveur de temporaires aux entrées effectivement déclarées. Une garde du lanceur inférieure à la réserve de la recette ne suffit pas.

Pour la troisième étape, vérifier le témoin positif avant chaque refus. Un mandat incohérent doit être rejeté avant toute interrogation du fournisseur. La perte avant publication laisse le dossier vide. La perte du retour après publication doit conserver le témoin, relu et rapproché sans second envoi. Un succès sur les fournisseurs simulés n’établit ni l’identité de la fenêtre Desktop ni une reprise automatique sans Stop.

**EN** · `pq01-desktop-readers.json` covers the readers, bridge and integrated capture. Check the actual runner and temporary directory resolver. Enforce both storage reserves throughout the run. Require a positive control before each fault, no provider request on a mismatched assignment, no file on pre-publication loss and the original witness without retry on return loss. Simulated providers cannot establish authenticated Desktop recovery without Stop.

Pour vérifier uniquement la liaison entre une mesure et sa demande, choisir le manifeste distinct `tools/verification/recipes/pq01-desktop-measure.json` et la relecture `--profile pq01-desktop-measure` décrite dans `tools/verification/PQ01-READBACK.md`. Contrôler au préalable le mandat, les empreintes des programmes et des entrées, l’absence de dérogation et les 10 Gio à préserver après sorties sur l’hôte et SWARM2, ou tout minimum supérieur. Le lanceur enregistre l’empreinte de `/usr/bin/env`. Relever séparément celle de `/usr/bin/python3` avant et après. Les deux méthodes sélectionnées doivent réussir. La première prévoit cinq paires témoin et défaut, soit huit témoins conservés et deux dossiers vides. La seconde contrôle le protocole sans créer de dossier. Un refus après publication impose de rapprocher le témoin original sans le republier. Cette recette ne valide ni le profil complet ni la reprise Desktop.

**EN** · For measurement binding only, use the separate `pq01-desktop-measure.json` manifest and explicit `--profile pq01-desktop-measure` readback. Verify authority, inputs, both storage floors and absence of a reserve waiver first. The runner records the hash of `/usr/bin/env`. Pin `/usr/bin/python3` separately before and after the run. Both selected methods must pass. Five control and fault pairs yield eight retained witnesses and two empty directories. Protocol checks create none. Reconcile a published original without retry. This does not qualify the full profile or Desktop recovery.

Dans le dépôt qui fournit la skill, le manifeste `tools/verification/recipes/reprise-apex.json` demande huit groupes de contrôles ciblés. Il vérifie la commande Python, les retours des discussions, le bilan APEX, les critères, les réservations, le graphe, le rapprochement des tours et bilans et le retour entre discussions. Utiliser uniquement le lanceur du projet après admission du stockage et vérification du mandat. Il exige les noms des méthodes, le compte exact par groupe, le succès du groupe et des entrées stables. Sur erreur conserver la sortie et vérifier pourquoi la première étape a échoué avant tout nouvel essai. Les événements JSON utilisent un registre jetable. Ils ne prouvent pas le chargement du hook dans une session existante. Pour un autre projet sans ce lanceur, appliquer le contrôle documentaire et vérifier le parcours de ce projet.

**EN** · The source repository provides an eight-step manifest for isolated command, delegation, APEX review, criteria, reservation, graph, continuity and return channel checks. Use its authorized runner after checking storage. Inspect named results, counts, exit status, input stability and retained failures. Synthetic events cannot establish hook loading in a real client.

## Suites omises

Relire la dernière remise et son prochain résultat, même si les listes concordent. Vérifier le mandat et le propriétaire de chaque suite. Inscrire le résultat indépendant en `required` avant la tâche candidate, ou la dépendance réelle avec sa pièce et son déclencheur. Distinguer travail de source, installation et observation. Conserver la remise déjà acquise. Contrôler le reçu de la suite avant de déclarer celle-ci livrée.

Dans `pending --next`, `verify_missing_assignment_no_dispatch` identifie en privé un résultat absent du plan et du registre ou une action candidate sans décision. Distinguer le mandat manquant du travail autorisé omis. Vérifier les tentatives, les effets et le dernier reçu. Ne pas émettre de demande sur ce seul signal. Le rappel partagé ne diffuse aucun identifiant. Si la suite manque aussi aux critères, seule la confrontation avec la dernière remise révèle l’oubli. Un code 0 ne dispense jamais de cette lecture.

**EN** · Compare each handoff’s remaining steps against the independently bound outcomes, action plan and decisions. A missing assignment requires reconciliation only. A matching wait cannot rule out work omitted from all lists. Prepare independent steps even when installation or observation is blocked.

## Identifier les suites du plan

Le coordinateur recense les actions encore ouvertes à partir du mandat, du plan de référence et des remises en cours. Séparer chaque branche indépendante, notamment la revue de source, la compilation et la livraison. Mettre à jour la fiche dès qu’une attribution, une décision ou une preuve change. Ne jamais produire la liste en copiant uniquement le registre des rappels.

Dans une fiche locale choisie par le coordinateur, décrire les actions du périmètre dans un seul bloc JSON délimité par une ligne de trois accents graves suivis de `reprise-plan` et une ligne de trois accents graves pour le fermer. Le fichier Markdown doit appartenir à l’utilisateur, sans droit d’écriture du groupe ni des autres utilisateurs. Utiliser un chemin absolu canonique sans lien symbolique. Aucune exploration automatique du coffre. Pour plusieurs sessions, utiliser une fiche par périmètre et relier les fiches au suivi commun.

Exemple à adapter au répertoire résolu, à la session réelle et aux décisions de la discussion.

```reprise-plan
{"version":1,"project":"/projets/exemple","session":"session-exemple","actions":[
  {"task":"A","revision":4,"state":"external","owner":"Coordination","trigger":"Réception de la décision externe et de sa preuve"},
  {"task":"B","revision":1,"state":"candidate","owner":"Relecture","trigger":"Vérifier la remise du candidat exact sur la source attribuée"}
]}
```

Les identifiants sont uniques et les révisions positives. `candidate` indique une action à examiner. Pour une attribution prête déjà inscrite, reprendre sa révision. `human` et `external` exigent une attente justifiée et une décision correspondante au registre. Après retrait ou remise vérifiée, conserver la preuve dans l’historique, retirer la ligne du bloc ouvert et vérifier les suites. Un bloc vide ne justifie ni attente ni clôture.

Lier explicitement la fiche depuis le répertoire du projet. Une nouvelle liaison au même chemin est sans effet. Un déplacement exige `--previous` suivi du chemin précédent. La commande mémorise uniquement le chemin dans le registre local de ce projet et de cette session. Le bloc est relu à chaque contrôle. Aucune commande ne s’exécute depuis le texte.

    /usr/bin/python3 -IB ~/.codex/skills/reprise-mandat/scripts/reprise.py bind-plan --expect-project "$PWD" --session "$SESSION" --file "$FICHE"
    /usr/bin/python3 -IB ~/.codex/skills/reprise-mandat/scripts/reprise.py pending --expect-project "$PWD" --session "$SESSION" --next --require-wait

| Résultat | Action du coordinateur |
| --- | --- |
| Code 3, `unbound` ou `unreadable_or_invalid` | Lier ou réparer la fiche après contrôle du mandat. En attendant, identifier les actions manuellement. |
| Code 3, `review` | Lire `plan_check.checks`. Examiner les actions absentes dans les deux sens, les révisions divergentes et les tâches prêtes même après consommation du rappel. Confirmer l’attribution et la disponibilité du propriétaire, les effets, les pauses et les droits. Poursuivre ce qui est admissible. |
| Code 0 avec `--require-wait` | Seules des attentes concordantes existent dans le périmètre déclaré. Vérifier encore les sources et les nouveaux retours. Une [revue attendue enregistrée séparément](revues.md) reste détectable si elle manque aux deux listes. Vérifier aussi les obligations absentes des trois sources. |
| Code 1 ou 2 | Erreur de lecture ou d’utilisation. Ne pas déduire une absence de travail. |

Le contrôle strict est obligatoire avant une déclaration d’attente. Sans cette option, `pending --next` reste une inspection et conserve son code habituel. La CLI affiche les identifiants privés. Les hooks UserPromptSubmit et Stop ne renvoient que le nombre d’écarts et la procédure. Ils conservent les protections contre les doublons. Une soumission humaine, un retrait ou une suspension prévaut toujours. Un client peut ignorer le rappel ou ne jamais émettre Stop. Aucun processus n’est réveillé par ce contrôle.

**EN** · Bind a single owner-controlled Markdown plan explicitly to the exact project and session. Derive open actions from the mandate, independent work and receipts. Before declaring a wait, use `pending --next --require-wait`. Exit 3 requires reconciliation of missing actions, inconsistent revisions, ready work or an unavailable plan. Exit 0 only covers the declared waiting rows. Verify new facts independently. Hooks expose counts and guidance only. The plan never creates authority or reactivates a withdrawn decision.

## Lier les résultats attendus

Pour chaque nouvelle unité, appliquer [Boucles et graphe v1](boucles-graphe.md). La section 9 décrit le champ facultatif `unit`, le contrôle des dépendances, les retours, les budgets et les diagnostics de `pending --next`. Conserver les reçus antérieurs. Lors du prochain mandat utile, transmettre cette méthode et contrôler son application dans le plan suivant.

Le mandat prime. Décomposer la demande en résultats observables, y compris les travaux possibles pendant une attente. Une panne naturelle et une reprise sur banc sont deux critères. Une démonstration du protocole et un affichage dans le client en sont deux autres. Une liste de tâches cohérente ne garantit pas la couverture de ces critères.

Dans une autre note privée que le plan, utiliser un bloc JSON `reprise-criteria` par projet et session selon l’exemple. Un identifiant de tâche distinct par résultat. Éviter les secrets. Le contrôle ne lit aucun autre texte de la note comme instruction.

```reprise-criteria
{"version":1,"project":"/chemin/absolu","session":"session-attribuee","criteria":[
  {"task":"controle","revision":1,"owner":"coordinateur","trigger":"demande initiale","state":"required","result":"relecture du dossier sur banc"},
  {"task":"observation","revision":1,"owner":"observateur","trigger":"incident réel sur le parcours désigné","state":"external","result":"retour au demandeur après incident"}
]}
```

Une fois le plan lié et le mandat vérifié, utiliser la CLI depuis le répertoire du projet.

    cli=(/usr/bin/python3 -IB "$HOME/.codex/skills/reprise-mandat/scripts/reprise.py")
    scope=(--session "$SESSION" --expect-project "$PWD")
    "${cli[@]}" bind-criteria "${scope[@]}" --file "$NOTE"
    "${cli[@]}" pending "${scope[@]}" --next --require-wait

- `required` conserve le résultat ouvert, même si les deux listes l’oublient ou si une attente a remplacé la tâche. Vérifier la dernière instruction, le titulaire et les effets avant de poursuivre, sans réarmer une révision.
- `external` et `human` n’autorisent l’attente pour ce critère que si la décision et le plan correspondent à la révision, avec responsable et déclencheur du plan identiques à ceux de la fiche. Une restriction plus récente prévaut toujours.
- `delivered` exige le champ supplémentaire `receipt` et la révision de livraison N+1. Confirmer le résultat au bon niveau de preuve et son retour dans le fil avant de rapprocher le reçu de handoff. Un titre, un état de processus ou une ligne sans reçu ne suffisent pas.
- Si le contrat change, examiner l’écart avec la demande d’origine et la dernière consigne. Conserver l’historique puis relier la version revue avec `bind-criteria` et `--previous-sha256` suivi de l’empreinte antérieure vérifiée. Le condensat concerne le JSON normalisé, pas le reste de la note. Une modification non rapprochée refuse l’attente. Ne jamais approuver mécaniquement une suppression ou modifier le périmètre pour obtenir le code 0.

Le code 3 demande un rapprochement. Les rappels restent génériques, aucun texte du dossier ni identifiant du résultat n’est transmis au hook. L’absence de lien conserve la compatibilité avec les anciens plans et impose une relecture manuelle du mandat. Le contrôle local ne prouve ni l’exhaustivité des consignes capturées, ni le contenu ou l’authenticité d’un reçu, ni un démarrage autonome du client.

## Retrouver les tâches en attente

Pour une attribution déjà enregistrée, renseigner le chemin absolu tiré du mandat, indépendamment du répertoire courant. Exécuter depuis ce projet avec la session native.

    /usr/bin/python3 -I -B ~/.codex/skills/reprise-mandat/scripts/reprise.py pending --expect-project "$PROJET_ATTRIBUE" --session "$SESSION"

Quand l’attribution est précise, ajouter `--expect-task "$TACHE" --expect-revision "$REVISION"` à cette commande. La révision doit être un entier positif. Le champ `expected_state` expose l’état de cette seule révision dans la même lecture, y compris `delivered` ou `withdrawn`. Une autre tâche de la session ne suffit jamais. Une révision manquante ou remplacée donne le code 1 sans JSON. Un groupe d’options incomplet donne le code 2. Relire le mandat actuel avant toute décision, sans réinscrire la révision périmée.

Le mode strict refuse avec le code 1 un autre répertoire, une base absente ou une paire projet/session inconnue. Une paire dont toutes les décisions sont closes peut renvoyer des listes vides. Dans les deux modes, une tâche dupliquée ou invalide, une révision non positive, un état inconnu ou une disponibilité incohérente empêchent la lecture. Rapprocher alors manuellement le mandat et les reçus. Aucun autre projet n’est interrogé pour retrouver une décision.

Les contrôles `UserPromptSubmit` et `Stop` rapportent les effectifs par état et le nombre de tâches avec rappel encore disponible après traitement, sans nom de tâche ni preuve. Une soumission inédite invalide les rappels des tâches prêtes même si une décision est incohérente et signale alors le défaut. Dans ce cas un Stop admissible échoue avant consommation. Une erreur de lecture SQLite remonte au lanceur. Un répertoire sans décision donne une consigne de vérification du périmètre. Aucun contrôle ne redémarre un client disparu.

For an existing assignment, pass the independently known absolute path to `--expect-project` and the exact session to `--session`. Unknown scope or inconsistent rows require manual reconciliation. Counts include open work without reminders. A withdrawn or suspended task stays inactive.

Pour découvrir un registre éventuellement absent, exécuter depuis le répertoire réel de la discussion

    python3 ~/.codex/skills/reprise-mandat/scripts/reprise.py pending --session IDENTIFIANT_REEL

Utiliser l’identifiant natif de la discussion Codex ou Claude Code. La commande sélectionne le répertoire courant résolu et l’identifiant exact, selon la même clé que l’écriture du registre. Elle retourne un objet JSON avec les clés `register`, `ready`, `human` et `external`. `register` vaut `present` ou `absent`. Chaque tableau est trié par identifiant de tâche et contient des objets avec `task`, `revision` et `available` (booléen de disponibilité du rappel). Les références de preuve restent dans le registre. Les états `delivered` et `withdrawn` sont exclus.

Une tâche `ready` dont `available` vaut `false` reste visible. Ce cas couvre un rappel consommé ou invalidé. La lecture ne distingue pas ces causes et ne prouve aucun résultat. Avant de reprendre, rapprocher la révision du dernier mandat et des reçus, vérifier les droits et s’assurer qu’aucun autre exécutant n’agit sur la même attribution. `human` indique une décision attendue, `external` un événement attendu.

Sur base absente, la commande renvoie les trois tableaux vides avec `register: "absent"`, sans créer le registre ni son répertoire. Elle ouvre la base existante en lecture seule. Une base illisible, corrompue, au schéma incompatible ou en mode WAL produit un code 1, un diagnostic sur stderr et aucune sortie JSON. La prise en charge ciblée du registre à journal de rollback évite les fichiers auxiliaires WAL. Les arguments invalides produisent le code 2. La commande conserve les décisions et la disponibilité des rappels et ne lance aucune tâche.


## Garder une tâche active après fermeture du terminal

Le lanceur `scripts/detached.py` soumet une commande déjà autorisée au gestionnaire de services utilisateur Linux. Il demande un montage ext4 en écriture, son UUID exact, une réserve en octets et un répertoire privé neuf sous ce montage. Il tient un descripteur du volume pendant l'enfant et enregistre ses sorties et son code de retour dans le répertoire choisi.

```bash
python3 -I -B ~/.codex/skills/reprise-mandat/scripts/detached.py submit \
  --mount "$VOLUME" --uuid "$VOLUME_UUID" --evidence "$PREUVES" \
  --reserve-bytes "$RESERVE_OCTETS" -- /chemin/absolu/commande argument
```

Le retour de soumission identifie l'unité de service et le répertoire de preuves. Lire `worker-result.json` et les sorties `worker.stdout` et `worker.stderr` pour établir la fin de la commande. Si `worker-started.json` existe sans résultat, rapprocher l'état du processus et les reçus avant toute autre tentative. Un deuxième lancement dans un dossier déjà commencé est refusé. Le lanceur déporte la durée de vie de la commande. Le programme supervisé reste responsable de l'identité de la session, des droits, de la décision de reprise et du reçu chez le demandeur.

### Passer d’une remise à la suite

Partir du dernier mandat et du suivi du projet. Avant la délégation, noter le projet, le répertoire, la session, la tâche, la révision, le propriétaire, le candidat et le résultat attendu. Au retour, ajouter le tour, le dernier effet observé, la preuve et l’étape manquante. Les identifiants de tâches restent dans le suivi privé.

| Observation | Action du coordinateur | Preuve pour changer d’état |
| --- | --- | --- |
| Registre vide ou rappel consommé | Relire le mandat et vérifier le projet, la session et les reçus de même révision | Attribution rapprochée ou écart identifié |
| Accusé seul ou exécution en cours | Suivre le tour attribué, traiter les autres suites autorisées | Résultat complet du même tour ou refus explicite |
| Interruption sans Stop | Vérifier le propriétaire, le processus et les effets avant toute tentative. Pour une commande inscrite, suivre [la procédure CLI](lancement-cli.md) | Session et trace initiales, cause de reprise, tentative unique et reçu corrélé |
| Résultat reçu | Vérifier le candidat, la portée, les échecs et les critères ouverts. Transmettre uniquement le complément nécessaire | Verdict sur la révision exacte et message visible chez le demandeur |
| Dépendance bloquée | Consigner le responsable, la pièce manquante et le changement observable. Choisir la prochaine action indépendante déjà autorisée | Pièce nouvelle ou précondition corrigée, sans répétition à l’identique |
| Aucun travail technique restant | Relire la fiche, le registre et les remises. Présenter les critères couverts et les limites | Validation finale du titulaire quand elle est requise |

Si une observation manque, indiquer « indéterminé ». Un réveil planifié, une consigne humaine et une reprise causée par un hook ont des origines distinctes. Ne jamais provoquer une interruption pour satisfaire la preuve. Ne créer aucun superviseur, droit, budget ou rappel supplémentaire à partir de cette table.

**EN —** Link each decision to its project, exact revision, owner, session and expected receipt. Check the original turn before any retry. If an effect is uncertain, reconcile it and continue independent authorized work. Record the result in the requester’s thread and distinguish human input, scheduled wakeups and verified hook events.

Le rappel Stop indique le nombre de tâches prêtes, en attente humaine ou en attente externe dans le répertoire et la session courants. Le nombre de tâches prêtes inclut celles dont le rappel a été consommé. Les identifiants, les textes de preuve et les autres sessions restent absents de la réponse. Les règles de déclenchement et de dédoublonnage restent celles décrites ci-dessus.

Dès réception d’une remise, confronter le candidat, la révision, le verdict et le reçu au mandat. Noter la suite autorisée dans le même tour et l’engager si ses préconditions sont satisfaites. Une acceptation intermédiaire conserve les autres critères ouverts. Pour une validation finale requise, poursuivre les travaux intermédiaires autorisés et présenter les preuves sur la révision exacte à la fin.

**EN —** The Stop reminder exposes only aggregate counts for the current project and session. Ready includes already-consumed reminders. After a verified handback, evaluate and take the next authorized action in the same turn. Keep final human acceptance, blocked dependencies and intermediate results distinct.

### Consigner un retour vérifié

1. Retrouver la révision **en cours** avec `pending --expect-project … --session … --expect-task … --expect-revision …`. Vérifier l’attribution d’origine. Lire le résultat complet, confronter le candidat et les preuves, puis vérifier le reçu visible dans le fil du demandeur. Sans preuve, garder la tâche ouverte.
2. Depuis le répertoire attribué, inscrire une référence courte et non sensible. Le script ne vérifie pas lui-même le contenu d’un fil.

       /usr/bin/python3 -I -B ~/.codex/skills/reprise-mandat/scripts/reprise.py handoff --expect-project "$PROJET_ATTRIBUE" --session "$SESSION" --task "$TACHE" --revision "$REVISION" --receipt "$REFERENCE_VERIFIEE"

3. La commande exige un registre existant. Une transaction SQLite relit la révision sous verrou et n’accepte que `ready` ou `external`. Elle conserve l’ancienne décision et les références dans `verified_returns`, inscrit `delivered` à la révision suivante et retire la seule marque concernée. La limite de révision est celle de l’entier signé SQLite. Un conflit, un doublon ou une erreur pendant la transaction ne valide aucune remise. Après erreur ou perte de la sortie, relire la révision persistée et le reçu avant de décider. Ne jamais incrémenter à l’aveugle.
4. Reprendre chaque élément de `next_checks`. Pour `recheck_authority_and_effects`, vérifier les droits et les effets avant d’engager la suite, même si le rappel est consommé. Pour `read_owner_receipt`, lire le tour attribué avant tout renvoi. Les attentes humaines figurent séparément dans `deferred`. `final_check` impose le rapprochement du projet et du demandeur même quand la liste est vide. Ces indications ne portent aucune décision de métier et ne lancent rien.

### Conserver la suite dès la remise

Si la suite est **nouvelle, attribuée et déjà admissible**, enregistrer les deux opérations ensemble. Vérifier au préalable le reçu chez le demandeur, le mandat distinct de la suite, les pauses, les réservations et l’absence de doublon. Utiliser des références non sensibles. Les options ne confèrent aucun droit.

    /usr/bin/python3 -I -B ~/.codex/skills/reprise-mandat/scripts/reprise.py handoff --expect-project "$PROJET_ATTRIBUE" --session "$SESSION" --task "$TACHE" --revision "$REVISION_CONFIEE" --receipt "$RECU_VERIFIE" --follow-task "$SUITE_NEUVE" --follow-evidence "$MANDAT_SUITE"

La transaction conserve la livraison à la révision suivante et la suite neuve à sa première révision. Une paire incomplète donne le code 2. Un identifiant déjà utilisé dans cette discussion, une référence vide ou identique au reçu et une écriture refusée font échouer la commande sans livraison partielle. Pour une suite existante, relire sa décision sans la réinscrire. Un arrêt après validation SQLite peut masquer la réponse. Avant toute répétition, [relire la remise](#relire-une-remise) et le reçu original. Le champ facultatif `successor` indique l’identifiant, la révision initiale, la révision courante et l’état courant. Un retrait ou une suspension prévaut. Les livraisons historiques sans lien restent lisibles.

Avec `pending --next`, `continuation=review_ready_now` demande de vérifier les tâches prêtes tout de suite, y compris les rappels consommés. `compare_plan_and_assignments` exige de comparer les travaux indépendants du plan au registre avant de conclure à une attente. Une attente externe ne doit pas masquer la préparation déjà permise. Si le fait attendu n’a pas changé, ne pas rejouer le travail. La suite doit être traitée dans le tour si possible. Après interruption, le prochain passage autorisé peut la retrouver même sans Stop. Le script ne démarre aucun client. Les hooks gardent les identifiants et les preuves hors des messages.

**EN** · After verifying the receipt and an independently authorized, fresh next step, pass both follow options to commit them together. On lost output, check the exact delivered revision with `pending --from-handoff --next` and inspect the successor’s current state before acting. A failed insert rolls back both steps. Never revive an existing task or infer permission from this link. If no ready item is recorded, check the independent assignments in the plan. Recovery still requires a running client or an authorized wake-up.

### Retrouver la remise après perte de contexte

Depuis le répertoire attribué, retrouver les liens encore ouverts sans connaître l’identifiant du parent.

    /usr/bin/python3 -IB ~/.codex/skills/reprise-mandat/scripts/reprise.py pending --next --expect-project "$PROJET_ATTRIBUE" --session "$SESSION"

Dans `open_links`, relever `parent` et `delivery` pour retrouver le reçu original chez le demandeur. Vérifier aussi `child`, `state` et `current_revision` dans le plan. Si `parent_current=false`, la décision du parent a changé. Réexaminer la dépendance avant toute action. Une suite retirée ou livrée disparaît de cette liste. Une liste vide laisse les autres attributions et les remises historiques à vérifier.

Prendre la référence non sensible du reçu et l’identifiant de la suite dans les pièces originales indépendantes du registre. Ne jamais les déduire du seul lien affiché. Les arguments d’une commande peuvent être visibles localement.

    /usr/bin/python3 -IB ~/.codex/skills/reprise-mandat/scripts/reprise.py pending --next --expect-project "$PROJET_ATTRIBUE" --session "$SESSION" --expect-task "$TACHE" --expect-revision "$REVISION_LIVREE" --from-handoff --expect-receipt "$REFERENCE_VERIFIEE" --expect-follow-task "$SUITE_ATTRIBUEE"

Omettre la dernière option si aucune suite n'était attendue. Dans ce cas seul le reçu est comparé, examiner toute suite inattendue. `receipt_matched=true` atteste une égalité de références dans la même lecture, sans authentifier la pièce. Contrôler séparément le mandat courant, les effets et l’absence de doublon. Une référence différente, une suite demandée absente ou remplacée, ou un lien orphelin imposent un rapprochement manuel (code 1, aucun JSON). Une combinaison incomplète donne le code 2. Continuer les actions indépendantes dont les préconditions sont établies. La lecture ne réactive rien.

**EN** · Discover active successors in `pending --next` via `open_links`. A replaced parent requires reconciliation. Supply the original non-secret receipt reference with `--expect-receipt` and the assigned next ID with `--expect-follow-task` on an exact `--from-handoff` read. Never copy those expectations from the ledger itself. Matching references do not authenticate evidence or authorize an effect. On mismatch, preserve the original and continue unrelated authorized work.

### Relire une remise

Après une sortie perdue ou un changement de tour, vérifier la livraison courante depuis le répertoire du coordinateur avec la session qui a enregistré la remise. Ne pas recopier une attente d’un mandat vers un autre. Les identifiants restent dans la lecture privée du registre. Le hook ne les affiche pas.

    /usr/bin/python3 -I -B ~/.codex/skills/reprise-mandat/scripts/reprise.py pending --next --expect-project "$PROJET_ATTRIBUE" --session "$SESSION" --expect-task "$TACHE" --expect-revision "$REVISION_LIVREE" --from-handoff

Pour une attribution r1 livrée en r2, demander 2. Attendre `expected_state=delivered` et `handoff_from_revision=1`. Une transaction de lecture compare le reçu courant au retour enregistré et vérifie que la référence antérieure était distincte. Un état livré saisi manuellement, une association absente, altérée ou dépassée échouent sans JSON (code 1). Options manquantes ou association avec `--defer` donnent le code 2. Une ancienne attribution retirée ou remplacée ne doit pas être réarmée. Comparer les pièces originales et le retour effectif au demandeur avant toute décision. Sans fait nouveau, éviter de répéter un bilan. Aucune modification du registre, relance, validation technique ou signature de preuve par cette lecture.

**EN** · Read the current delivery revision with `pending --next --from-handoff` and the exact assignment scope. The previous revision is reported only for a matching recorded transition. Check original evidence and subsequent decisions independently. Counts can include unrelated work. Do not retry an uncertain effect.

**EN** · After independently checking the result in the requester’s thread, use `handoff` with the current assignment revision. The local ledger preserves the old assignment and returns all outstanding checks. Re-read persisted state after any lost response. No automatic retry or acceptance.

### Différer ou passer une validation humaine

**Différer** est automatique dans `handoff` et dans `pending --next` avec projet et session exacts. La variante `pending --defer` exige aussi `--expect-task` et `--expect-revision` et vérifie que la décision attendue est toujours humaine. Ces lectures ne changent aucune ligne. Conserver dans le suivi le titulaire, la portée, la dépendance et son événement de reprise. Traiter les tâches indépendantes après vérification de leur autonomie. Si aucune suite ne reste possible, finir le tour sans exiger une réponse. Une question déjà transmise ne doit pas revenir sans fait nouveau.

**Passer** exige une instruction explicite du titulaire. Une seule décision peut couvrir toutes ses validations dans un mandat et un périmètre définis. Vérifier la source originale et les droits en dehors du script. Ne jamais déduire une dispense d’une consigne de méthode, d’un silence, d’une étiquette de rôle ou d’un hook. La mention d’un auteur n’authentifie personne. Le coordinateur reste responsable de rapprocher les instructions plus récentes du registre avant chaque effet.

1. Depuis le répertoire de référence, lire la décision durable, même après redémarrage ou transmission. La clé associe projet résolu, mandat stable et titulaire. Un autre répertoire, y compris un autre checkout, ne reprend pas cette clé automatiquement. Pour une transmission, le coordinateur retrouve le projet de référence sans copier les droits. Utiliser uniquement des identifiants et références non sensibles, visibles sur la ligne de commande.

       G="$HOME/.codex/skills/reprise-mandat/scripts/gates.py"
       python3 -I -B "$G" show --expect-project "$PROJET_ATTRIBUE" --mandate "$MANDAT" --author "$TITULAIRE"

2. Consigner une seule fois la décision vérifiée. La version antérieure est celle retournée par `show`, zéro pour une première décision. La portée est un identifiant exact et stable, sans joker ni héritage de préfixe. Un mandat ne possède qu’une portée active par titulaire. Pour la restreindre, remplacer la portée par une plus étroite avec une instruction nouvelle. Pour retirer la dispense, utiliser `revoke` au lieu de `allow` avec la portée courante et la référence du retrait. Le retrait ou la restriction humaine prime immédiatement. Une nouvelle version suspend les anciennes applications encore courantes et conserve les remises et décisions ultérieures. Un travail déjà en cours doit être rapproché séparément.

       python3 -I -B "$G" allow --expect-project "$PROJET_ATTRIBUE" --mandate "$MANDAT" --author "$TITULAIRE" --scope "$PORTEE" --previous "$VERSION" --instruction-ref "$INSTRUCTION" --authority-ref "$HABILITATION"

3. À chaque attente humaine relevant de ce titulaire, vérifier la portée et l’état des effets puis appliquer la décision existante sans nouvelle sollicitation. La référence de validation correspond exactement au champ evidence de la ligne human. Elle désigne une occurrence unique. Ne jamais présenter comme sienne une décision d’un tiers. Le registre historique ne contient pas l’identité du titulaire de chaque ligne. Le coordinateur doit la vérifier dans la pièce d’origine.

       python3 -I -B "$G" skip --expect-project "$PROJET_ATTRIBUE" --mandate "$MANDAT" --author "$TITULAIRE" --scope "$PORTEE" --session "$SESSION" --task "$TACHE" --revision "$REVISION" --gate-ref "$REFERENCE_VALIDATION" --checks-ref "$CONTROLES"

4. Si une pièce technique ou externe manque, utiliser `--blocked-ref "$PIECE_MANQUANTE"` à la place de `--checks-ref`. La transaction relit la politique et l’attente, puis consigne une application dans `human_waivers` liée à `human_policies`. La tâche passe à la révision suivante en `ready` après revalidation ou `external` s’il manque la pièce. Pour la suite autorisée, avancer sans seconde confirmation. Après une erreur, relire la décision et la tâche avant toute reprise. Le script ne crée aucun droit, ne qualifie aucun contrôle et ne lance pas un client. Un hook guide le coordinateur, sans interpréter les mots d’une conversation.
5. Pour une décision hors mandat, rechercher les pièces, préparer une recommandation motivée et ses conséquences, puis vérifier le reçu du demandeur avant tout autre envoi. Ne pas solliciter la personne sans fait nouveau. Si seule une décision différée subsiste, le tour peut se terminer.

**EN** · One explicit instruction can cover the owner's human gates throughout a named mandate. Consult the current policy on each handover, validate ownership and scope independently and apply it once per gate, without asking again. A newer restriction or revocation takes priority. Deferral leaves human gates intact. No hook authenticates an instruction or overrides a third party or technical check.

### Délégations et remise au parent

Configuration utilisateur commune à tous les répertoires où les hooks sont chargés et approuvés. Utiliser la même commande que Stop pour SubagentStop dans les deux clients. Pour Claude Code ajouter PostToolUse avec le matcher ^Agent$ et la même commande. Préserver les autres déclarations. Dans Codex vérifier chaque nouvelle définition par /hooks. Une session déjà ouverte peut conserver l’ancienne configuration.

- Un Stop identifié inédit sans soumission peut demander un contrôle même après un contrôle antérieur. Un autre tour identifié encore en attente reste prioritaire. Sans identifiant, conserver les protections historiques. Un rappel demande de vérifier le travail autorisé, sans accorder de droits.
- SubagentStop exige agent_id, agent_type non vide et stop_hook_active faux. Un contrôle par répertoire résolu, session, événement, tour éventuel et identifiant natif. Une reprise du même agent sans nouvel identifiant de tour ne rouvre pas ce contrôle. Un agent interne nommé peut aussi recevoir le rappel. Ne poursuivre que le mandat reçu.
- PostToolUse pour Agent côté Claude fournit au parent un contexte par appel identifié, y compris si une remise précoce a déjà eu lieu. Pour un enfant en arrière-plan, attendre le résultat réel. Le parent rapproche les preuves avant de poursuivre. Ne pas prendre un accusé de démarrage pour un résultat.
- La table delegation_checks ne conserve que les clés de dédoublonnage. Les décisions des enfants ne consomment aucune tâche du parent. Une erreur SQLite remonte au client. Une décision enregistrée ne prouve ni lecture ni résultat. En cas de doute, réconcilier la même révision avant toute nouvelle action.

Le coordinateur reste responsable de rapprocher mandat, état des effets, résultat et reçu du demandeur. Aucun redémarrage de processus par ces hooks. Pour une interruption sans événement, voir le lanceur de lecture seule. La reprise d’écriture interrompue n’est pas qualifiée.

### Delegations and handback

Use the trusted Stop command for SubagentStop in both clients and for Claude PostToolUse matching ^Agent$. A fresh identified Stop can request one check without a user submission. Child and parent return keys are distinct from task readiness. Reconcile early reports, completion, permissions and effects before continuing. A reminder is neither a receipt nor permission to retry. Without an event the hooks cannot restart a process. Interrupted writes remain unqualified.

#### Remise anticipée de Claude Code

Ajouter à PreToolUse le matcher ^SubagentHandback$ sur la même commande. Pour un enfant identifié, le contrôle intervient au premier de deux événements, SubagentHandback avant remise ou SubagentStop avant arrêt. Si la remise arrive en premier, le script refuse ce premier appel et son rejeu exact, afin de faire vérifier le mandat. Il laisse le nouvel appel sous les contrôles normaux du client. Ce refus attendu peut être visible et entraîner un tour de modèle supplémentaire, même si le rapport était déjà complet. La vérification est une consigne, sans validation automatique du fond. Aucun outil métier n’est visé par ce refus. Sans identifiant exploitable ou si le client ignore les hooks, aucune garantie de reprise.

Déploiement et retrait. Vérifier la commande réelle et la confiance de chaque nouvelle entrée Codex via /hooks. Pour retirer ce raccord, supprimer uniquement les entrées ajoutées de la commande de reprise sur SubagentStop, PreToolUse/SubagentHandback et PostToolUse/Agent, puis restaurer le script précédent vérifié sans modifier le registre. Vérifier dans une nouvelle session. Les preuves existantes restent consultables.

#### Early handback in Claude Code

Match ^SubagentHandback$ in PreToolUse with the same command. An identified child gets a single check at the first opportunity. If handback comes first, its first call and exact replays are denied to request review. A fresh call proceeds through normal client policy. This may cost an extra model turn even for complete reports. No automatic verification of the content or recovery after process loss is implied.

#### Recette de vérification / Verification

Dans scripts, lancer `python3 -B -m unittest -v test_delegation test_reprise test_turn test_command test_pending` avec un répertoire temporaire admis. Comparer les journaux enfant et parent sur un calcul incomplet, puis avec A suspendue et B autorisée dans un second dossier. Vérifier une seule continuation, le résultat de B et aucune réponse pour A. Ne pas répéter une délégation inter-fils sans mandat.

Use an admitted temporary root for the named tests. Check both child and parent transcripts for a partial calculation and a second independent task with the first suspended. Require one continuation and the authorized result only. Inter-thread delivery needs a separate authorized observation.

**Initialisation concurrente.** Le schéma de base est créé en une transaction SQLite. Un conflit de schéma remonte et annule les créations partielles. Un disque durablement indisponible peut toujours empêcher la décision. Aucun allongement de délai ni relance aveugle.

**Concurrent initialization.** One SQLite transaction initializes the core schema. Conflicts roll back partial creation and propagate to the caller. Prolonged storage unavailability can still prevent a decision. No timeout change or blind retry.

## Vérifier le tour du demandeur

Pour une continuité à prouver, relever l’identifiant du tour sur le parcours public du demandeur, avant de consulter le registre. Utiliser le répertoire et la session attribués. Ne pas prendre le dernier tour connu du registre comme valeur attendue.

    /usr/bin/python3 -IB "$scripts/reprise.py" pending --session "$session" --expect-project "$PWD" --next --require-wait --expect-turn "$tour"

Le champ privé `turn_marker` décrit seulement la ligne du triplet projet, session, tour. `pending` signifie qu’un contrôle est inscrit et ouvert. `cleared_or_superseded` indique un marqueur fermé ou remplacé par une autre soumission. Aucun des deux ne démontre à lui seul un rappel Stop, une continuation ou une livraison.

Sans ligne exacte, y compris avec un registre ancien sans table des tours, `unobserved` ajoute `reconcile_unobserved_turn` et interdit de conclure à l’attente sur cette seule lecture (code 3). Une erreur de lecture reste une erreur. Relire le tour, les consignes, le propriétaire, les effets et le reçu. Poursuivre les suites admissibles et conserver l’origine de la reprise comme indéterminée si le client ne fournit pas de trace. Ne pas déclencher le hook ni réarmer une révision pour obtenir le marqueur. L’absence de marqueur ne vaut ni panne établie ni autorisation de réémettre.

Sans option de tour, le contrôle garde la portée du plan. Pour les clients sans identifiant de tour, rapprocher manuellement les preuves. Une demande humaine ou un réveil programmé reste distinct d’une continuation causée par Stop.
