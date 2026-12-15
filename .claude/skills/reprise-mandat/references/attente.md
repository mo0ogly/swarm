# Vérifier une attente externe sous Linux

Utiliser cette procédure quand une tâche déjà attribuée dépend d’un processus local identifié et d’un journal local dédié. Une dépendance de gouvernance sans producteur local conserve son propre contrôle. Un blocage dans une branche laisse les autres suites autorisées disponibles.

## Établir le témoin

1. Vérifier la révision, le répertoire, la session, le dernier reçu et l’identité réelle du producteur dans le parcours autorisé. Lire le dernier événement avant de prendre la référence. Un processus lancé ou une fenêtre ouverte ne prouvent ni travail utile ni authentification.
2. Sur un volume admis, utiliser [wait_watch.py](../scripts/wait_watch.py) avec chaque PID et chaque journal privé canonique du lot. Garder la sortie dans le suivi privé. N’utiliser ni profil, ni secret, ni partage réseau. Les journaux doivent être des fichiers réguliers du titulaire, sans lien symbolique ni accès en écriture pour le groupe ou les autres. Le producteur doit appartenir au même utilisateur et être visible dans le même espace de PID.

    /usr/bin/python3 -IB "$scripts/wait_watch.py" --pid "$producteur" --journal "$journal"

3. Après comparaison avec le témoin d’origine, placer l’objet JSON retourné dans le champ facultatif `watch` du critère `external` exact du bloc `reprise-criteria`. Conserver les autres champs, y compris `proof`. Relire l’événement pour écarter un changement pendant la préparation. [Lier les résultats attendus](controle.md#lier-les-résultats-attendus) avec l’ancienne empreinte vérifiée. Le lien refuse une référence déjà périmée. Ne jamais actualiser le témoin pour effacer une alerte.
4. Appeler `pending --next --require-wait` avec le projet et la session exacts. Comparer les résultats aux nouvelles demandes, travaux indépendants et reçus hors registre. `observed_waits` indique les critères munis du témoin. Une attente cohérente au moment de la lecture ne démontre ni progrès, ni fin, ni fonctionnement futur. L’absence de mouvement ne justifie aucun redémarrage arbitraire.

## Quand le témoin change

Le code 3 refuse de conclure à l’attente. Examiner tous les motifs de `plan_check.checks`. Les hooks signalent le problème sans recopier de chemin ni d’identifiant. Le diagnostic privé `reconcile_producer_and_receipt` demande une vérification dans cet ordre.

- `result_journal_changed` indique une évolution du fichier. Lire en priorité la remise et vérifier le reçu de la même révision, même si le producteur est sorti. Une écriture, y compris une erreur, ne suffit pas à valider le résultat.
- `result_journal_unavailable` indique une perte d’accès ou d’identité. Vérifier le volume et l’original sans repli. Conserver l’effet comme inconnu si les preuves manquent.
- `result_producer_lost` indique une disparition, suspension, incohérence d’identité ou impossibilité de vérifier. Rechercher la sortie, l’état réel du propriétaire et les effets avant toute reprise. Ne pas déduire une panne d’un simple changement de PID.

Poursuivre la première étape manquante autorisée après rapprochement. Si une nouvelle phase est réellement en attente, justifier sa référence avec le dernier reçu et la décision du coordinateur. Pour une livraison, retirer `watch` du critère devenu `delivered` et appliquer les exigences de preuve et de remise, notamment [la preuve Desktop](desktop.md#exiger-la-preuve-graphique). Ne jamais assimiler une mise à jour du témoin à une autorisation ou à un reçu.

Le contrôle compare le domaine de démarrage et l’espace de PID, les PID et leurs dates de création en ticks, puis les métadonnées des journaux (périphérique, inode, taille, dates de modification et de changement en nanosecondes). Il ne lit pas leur contenu. Les lectures successives ne forment pas une transaction avec le producteur. Les références ne certifient pas les octets. Un processus bloqué peut encore être présent. Le contrôle agit lors des appels existants et ne lance aucun service, minuterie ou hook supplémentaire.

## English

For a known local producer, attach a reviewed `watch` snapshot to its pinned external criterion. A changed journal or unverified process invalidates waiting on the next check. Inspect receipts first, then reconcile the exact revision, owner and effects. Continue independent work. Never renew a baseline to silence a warning. A stable snapshot establishes neither progress nor acceptance. This check creates no scheduler or automatic restart.
