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
| Aucun contrôle antérieur et aucune soumission observée | Sans historique de tâche, le premier Stop admissible peut demander un contrôle général. Avec un historique, un rappel exige une tâche prête disponible. |
| Tour identifié déjà contrôlé | Aucun rejeu pour cet identifiant. Un autre tour identifié admissible peut consommer une tâche encore disponible, même sans nouvelle soumission. |
| Sans identifiant, contrôle déjà effectué | Un rappel devient possible si une nouvelle révision prête a été enregistrée après le contrôle. Ce rappel sélectionne une tâche et efface les marques du lot. Les autres tâches gardent leur disponibilité mais ne rouvrent pas le contrôle avec leurs anciennes marques. |
| Retrait ou remplacement avant Stop | La marque de la révision supplantée disparaît. Le retrait laisse la tâche indisponible. Une autre tâche prête peut toujours être sélectionnée. |

Une révision identique rejouée est inerte. Sans identifiant, le script ne peut pas distinguer une soumission retransmise d’une nouvelle, ni rattacher un Stop retardé à son tour d’origine. La transaction empêche deux Stop concurrents de réclamer le même contrôle. L’émission du rappel, sa réception et la remise effective de la tâche sont trois observations distinctes.

Un Stop ne peut prolonger qu’un tour dont le client traite encore cet événement. Si le client s’arrête sans émettre Stop, le registre reste consultable, mais ce hook ne redémarre ni le processus ni le tour. Une reprise externe doit respecter la dernière décision humaine, vérifier la révision et exclure un autre exécutant actif.

La table turn_checks est créée à la première utilisation sur le chemin normal. La base existante reste compatible et les erreurs SQLite remontent au lanceur. Aucun fichier de transcription n’est lu. Le contrôle ne crée aucun droit, ne réveille pas un client fermé, et ne déclenche aucun travail à lui seul. Pour qualifier un client, rapprocher une trace native et le résultat réellement rendu au demandeur.

Recette isolée depuis scripts, avec TMPDIR sur un volume de test autorisé : /usr/bin/python3 -B -m unittest -v. Les cas historiques reproduisent l’invalidation d’une révision prête et contrôlent les états de pause, de retrait et d’attente externe. Les appels concurrents couvrent le registre initialement absent et la séparation des sessions et des répertoires. La suite portable vérifie aussi le rejeu, le retard et la nouvelle révision prête sur des bases temporaires. La vérification des points d’entrée de chaque lanceur relève de sa recette d’intégration.

## Retrouver les tâches en attente

Depuis le répertoire réel de la discussion, exécuter :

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
