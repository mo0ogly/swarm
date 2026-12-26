# Vérifier une attente externe sous Linux

Utiliser cette procédure quand une tâche déjà attribuée dépend d’un processus local identifié et d’un journal local dédié. Une dépendance de gouvernance sans producteur local conserve son propre contrôle. Un blocage dans une branche laisse les autres suites autorisées disponibles.

## Établir le témoin

1. Vérifier la révision, le répertoire, la session, le dernier reçu et l’identité réelle du producteur dans le parcours autorisé. Lire le dernier événement avant de prendre la référence. Un processus lancé ou une fenêtre ouverte ne prouvent ni travail utile ni authentification.
2. Sur un volume admis, utiliser [wait_watch.py](../scripts/wait_watch.py) avec chaque PID et chaque journal privé canonique du lot. Garder la sortie dans le suivi privé. N’utiliser ni profil, ni secret, ni partage réseau. Les journaux doivent être des fichiers réguliers du titulaire, sans lien symbolique ni accès en écriture pour le groupe ou les autres. Le producteur doit appartenir au même utilisateur et être visible dans le même espace de PID.

    /usr/bin/python3 -IB "$scripts/wait_watch.py" --pid "$producteur" --journal "$journal"

3. Après comparaison avec le témoin d’origine, placer l’objet JSON retourné dans le champ facultatif `watch` du critère `external` exact du bloc `reprise-criteria`. Conserver les autres champs, y compris `proof`. Relire l’événement pour écarter un changement pendant la préparation. [Lier les résultats attendus](controle.md#lier-les-résultats-attendus) avec l’ancienne empreinte vérifiée. Le lien refuse une référence déjà périmée. Ne jamais actualiser le témoin pour effacer une alerte.
4. Appeler `pending --next --require-wait` avec le projet et la session exacts. Comparer les résultats aux nouvelles demandes, travaux indépendants et reçus hors registre. `observed_waits` indique les critères munis du témoin. Une attente cohérente au moment de la lecture ne démontre ni progrès, ni fin, ni fonctionnement futur. L’absence de mouvement ne justifie aucun redémarrage arbitraire.

## Avant le premier événement

Un banc prêt ne prouve aucun démarrage. À la première observation, chercher la commande de la tâche dans le fil attribué, puis ses traces et son premier résultat. Si le coordinateur peut agir dans son mandat, il le fait. Si le titulaire doit intervenir personnellement, décrire le geste indispensable et comment reconnaître le premier événement. Une dispense de validation personnelle ne fournit pas une session authentifiée.

Pour un critère externe avec `watch` et `proof` égal à `authenticated_desktop`, documenter le démarrage dans le champ `startup` du critère. Ce champ est facultatif pour les autres attentes avec `watch`. Son absence pour le banc graphique surveillé provoque `result_start_unclassified` et le code 3. Conserver la référence des journaux, sans la renouveler pour contourner un changement.

- Avant la première preuve, si un geste extérieur est indispensable, indiquer `phase` valant `needs_operator`, `operator` (rôle compétent) et `event` (premier fait observable). Sans `notice`, le code 3 et `result_start_notice_missing` demandent de chercher le message déjà transmis. S’il manque réellement, le coordinateur le présente une seule fois.
- Ajouter à `notice` la référence non sensible du message vérifié dans le fil. L’état `awaiting_start` et la suite `check_first_event_no_resend` signalent la dépendance. Ils permettent d’attendre si aucune autre action n’est prête. Le message ne prouve ni lecture par son destinataire, ni exécution.
- Dès qu’un journal change ou qu’un producteur manque, la vérification des effets et du reçu prime. Ne jamais en déduire une réussite ou une autorisation de rejouer. Après rapprochement indépendant avec le mandat, pour une nouvelle phase externe avérée, remplacer le bloc par `phase` valant `started`, `event` et `evidence` (référence du premier travail utile) et justifier le nouveau témoin. `start_reported` est une déclaration, sans valeur de livraison.
- À la livraison, retirer ensemble `startup` et `watch` du critère. La preuve complète du redémarrage, la revue et le reçu restent exigés. Chaque évolution passe par la liaison explicite du nouveau critère avec l’ancienne empreinte vérifiée.

Les valeurs sont des chaînes non vides et imprimables sans espace en bordure. Le programme contrôle leur structure. Le coordinateur vérifie le contenu et l’attribution des pièces dans le parcours d’origine. Les hooks n’affichent ni référence du message, ni identité, ni texte de la demande. Le contrôle ne suggère aucune attente globale quand une branche indépendante est prête.

## Quand le témoin change

Le code 3 refuse de conclure à l’attente. Examiner tous les motifs de `plan_check.checks`. Les hooks signalent le problème sans recopier de chemin ni d’identifiant. Le diagnostic privé `reconcile_producer_and_receipt` demande une vérification dans cet ordre.

- `result_journal_changed` indique une évolution du fichier. Lire en priorité la remise et vérifier le reçu de la même révision, même si le producteur est sorti. Une écriture, y compris une erreur, ne suffit pas à valider le résultat.
- `result_journal_unavailable` indique une perte d’accès ou d’identité. Vérifier le volume et l’original sans repli. Conserver l’effet comme inconnu si les preuves manquent.
- `result_producer_lost` indique une disparition, suspension, incohérence d’identité ou impossibilité de vérifier. Rechercher la sortie, l’état réel du propriétaire et les effets avant toute reprise. Ne pas déduire une panne d’un simple changement de PID.

Poursuivre la première étape manquante autorisée après rapprochement. Si une nouvelle phase est réellement en attente, justifier sa référence avec le dernier reçu et la décision du coordinateur. Pour une livraison, retirer `watch` du critère devenu `delivered` et appliquer les exigences de preuve et de remise, notamment [la preuve Desktop](desktop.md#exiger-la-preuve-graphique). Ne jamais assimiler une mise à jour du témoin à une autorisation ou à un reçu.

Le contrôle compare le domaine de démarrage et l’espace de PID, les PID et leurs dates de création en ticks, puis les métadonnées des journaux (périphérique, inode, taille, dates de modification et de changement en nanosecondes). Il ne lit pas leur contenu. Les lectures successives ne forment pas une transaction avec le producteur. Les références ne certifient pas les octets. Un processus bloqué peut encore être présent. Le contrôle agit lors des appels existants et ne lance aucun service, minuterie ou hook supplémentaire.

## English

For a known local producer, attach a reviewed `watch` snapshot to its pinned external criterion. A changed journal or unverified process invalidates waiting on the next check. Inspect receipts first, then reconcile the exact revision, owner and effects. Continue independent work. Never renew a baseline to silence a warning. A stable snapshot establishes neither progress nor acceptance. This check creates no scheduler or automatic restart.

A watched Desktop must distinguish a required operator gesture, the first observed event and verified recovery. Record an existing notice once. Reconcile any producer or journal change before trusting an earlier phase. A reported start does not prove delivery.

## Fiches associées

Une remise peut arriver sur une fiche secondaire alors que le plan et le registre restent identiques. Lire les mises à jour de chaque source autorisée, y compris les ajouts après le tableau de tête. Identifier le propriétaire et la tentative. Rapprocher la sortie, l’état de l’exécution et le reçu de cette même tentative. Une sortie vide ne prouve ni arrêt ni succès. Suivre la tentative active, sans la renvoyer. Si le propriétaire reste externe, poursuivre les contrôles de lecture autorisés et les branches indépendantes.

Pour surveiller ce décalage à chaque contrôle, ajouter au niveau racine du bloc `reprise-criteria` la clé facultative `sources`. C’est un objet non vide associant chaque chemin canonique autorisé à son empreinte de métadonnées. Depuis le répertoire des scripts, obtenir la valeur pour une fiche locale régulière, détenue par le compte et non modifiable par le groupe ou les autres.

    /usr/bin/python3 -IB -c 'import json,sys,os;sys.path.insert(0,os.getcwd());import wait_watch;print(json.dumps({p:wait_watch.identity(p) for p in sys.argv[1:]}))' "$fiche"

Relire la fiche et vérifier la stabilité de la référence avant de [lier les critères](controle.md#lier-les-résultats-attendus). Exclure les deux notes qui portent le plan et les critères. Garder les références antérieures pour les chemins inchangés. Vérifier tout retrait de source contre le mandat. Le contrôle observe les métadonnées sans charger le texte. Il n’explore pas le coffre et ne lance aucune tâche.

Une source changée ou inaccessible impose le code 3 de `pending --next --require-wait`. Lire `result_input_changed` ou `result_input_unavailable` et retrouver la fiche par `source_index` (position à partir de 1 dans les chemins triés par Python). Relire le contenu et les résultats originaux avant de décider. Si une nouvelle tentative est attribuée, la consigner avec le reçu attendu et le témoin du producteur quand il est disponible. Mettre à jour la projection et vérifier sa relecture avant de réviser la référence. Une source perdue ne peut être ignorée pour rétablir l’attente.

Le contrôle des fiches associées porte sur l’attente du fil. Le compteur `plan_check.graph` vérifie séparément chaque remise du registre à sa révision. Une fiche modifiée ou indisponible laisse les reçus indépendants vérifiables. Un reçu absent ou différent bloque son unité et les consommateurs déclarés dans `requires`. Même avec tous les reçus vérifiés, l’attente reste refusée tant que la fiche exige un rapprochement.

**EN** · A changed or unavailable linked note blocks waiting. The graph still checks each receipt against its delivery revision. A missing or mismatched receipt blocks that unit and its declared consumers.

Une empreinte stable ne prouve ni le contenu ni son authenticité. Sans `sources`, le contrôle historique reste limité aux entrées déclarées. Une alerte ne réveille pas un client fermé. Le rappel ne divulgue aucun chemin et ne confère aucun droit.
