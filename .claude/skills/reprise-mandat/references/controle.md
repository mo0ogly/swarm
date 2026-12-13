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

Pour la recette APEX, rejouer la suspension de compilation avec une revue indépendante prête, puis un événement dupliqué, un retrait plus récent, une autre session et une autre racine. Avant d’attribuer l’effet à Swarm 00, observer une réception réelle, la décision, le retour de la preuve et le maintien de la suspension. Un registre SQLite du lanceur n’est pas la base de missions Swarm Rust.
