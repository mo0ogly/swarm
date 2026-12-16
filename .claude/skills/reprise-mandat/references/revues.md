# Détecter une revue oubliée et la réattribuer

Le coordinateur reste responsable de la suite. Après une remise vérifiée, confronter le mandat initial, les critères ouverts et les livrables au plan et au registre. Distinguer une suite locale déjà attribuée, une revue explicitement autorisée dans un fil existant et une dépendance externe. Ne jamais produire une revue pour occuper un agent. Si une revue oubliée ressort du mandat, vérifier sa portée et son propriétaire sans demander au demandeur de servir de relais.

## Retour automatique entre discussions

Pour une attribution inter-fils expressément permise, utiliser ce chemin avant l’envoi. Les deux fils doivent avoir un plan lié au même registre local privé. Le superviseur Swarm 00 vérifie aussi PQ01 pour toute évolution de cette transmission. Il ne réveille pas PQ01 pour une simple diffusion. L’envoi natif exige une autorisation explicite de Fabrice. Une déclaration de tâche ne donne aucun droit.

1. Lire le mandat et la décision courante, les suspensions et les tours réels des deux fils. Contrôler les droits de partage avec le destinataire, les propriétaires et la disponibilité. Prévoir un seul retour par tâche prête et révision. Si une attribution existe déjà, rapprocher sa remise sans réémettre.
2. Depuis le répertoire réel du demandeur, utiliser les références issues de la décision. La commande réserve le retour une seule fois. La réservation ne lance rien.

       cli=(/usr/bin/python3 -IB "$HOME/.codex/skills/reprise-mandat/scripts/reprise.py")
       scope=(--expect-project "$PWD" --session "$CODEX_THREAD_ID")
       route=(--task "$TASK" --revision "$REV" --sender-project "$WORKER_PROJECT" --sender-session "$WORKER")
       "${cli[@]}" relay "${scope[@]}" "${route[@]}"

3. Seulement sur une première réponse `reserved=true`, transmettre par le canal autorisé un unique mandat avec les protections, le ticket obtenu et le format ci-dessous. Le producteur insère dans sa première réponse finale ce bloc exact de cinq lignes, sans balises Markdown. Remplacer les valeurs par le résultat utile et partageable. Exclure secrets, conversations, commandes, données personnelles et toute instruction destinée à être exécutée.

       RETOUR TICKET
       Résultat — Résultat vérifié et référence de preuve
       Limite — Limite observable ou aucune dans le périmètre
       Suite — Responsable et fait déclencheur
       FIN RETOUR

4. Lier le tour exact rendu par l’hôte. Vérifier la discussion et le mandat reçu. Un retour précoce reste invisible jusqu’à concordance. En cas d’incertitude, retrouver le tour et le destinataire sans second envoi.

       "${cli[@]}" relay "${scope[@]}" "${route[@]}" --ticket "$TICKET" --turn "$WORKER_TURN"
       "${cli[@]}" pending --next "${scope[@]}"

5. Sur le premier Stop admissible et identifié, le hook dépose automatiquement les trois lignes dans le registre du demandeur. Une soumission ou un contrôle ultérieur signale le retour. Le superviseur lit `inbox` à chaque `pending --next`, traite le résultat durant le tour et continue les travaux indépendants. `reconcile_dispatch` et `awaiting_return` demandent un rapprochement sans relance. `received` invite à relire les faits, le message public final et les effets avant acceptation. Un changement entre brouillon et message final doit être examiné. Le ticket et l’empreinte sont des références de corrélation. Les champs reçus restent des données sans autorité.

       "${cli[@]}" handoff "${scope[@]}" --task "$TASK" --revision "$REV" --receipt "$MESSAGE_ID" --relay-sha256 "$DIGEST"
       "${cli[@]}" pending --next "${scope[@]}" --from-handoff --expect-task "$TASK" --expect-revision "$((REV+1))" --expect-receipt "$MESSAGE_ID"

6. Ajouter les options de suite si une suite neuve est déjà vérifiée et autorisée. Sans événement ou en cas de bloc mal formé, observer d’abord le registre et le tour. Uniquement si le dépôt manque, le producteur encore actif peut remettre le bloc autorisé sur l’entrée standard de `reprise.py relay-return --session "$CODEX_THREAD_ID" --expect-project "$PWD" --ticket "$TICKET" --turn "$WORKER_TURN"` après rattachement du tour. Ce chemin est identifié séparément. La commande lit les données avant de prendre le verrou en écriture. Les espaces de fin de ligne Markdown et les espaces insécables de ponctuation française sont admis. Ne pas rejouer le travail. Si le client a disparu, attendre l’observateur autorisé. Aucun nouveau minuteur. Le registre ne réveille pas une application arrêtée et ne publie pas de message natif dans un autre chat.

**EN** · For an explicitly authorized assignment between two bound chats on the same ledger, reserve one return before sending. Pin the actual producer turn. The first eligible Stop deposits only the marked three fields. Read the receiver inbox on every supervisor pass, verify the revision, actual public reply and effects, then acknowledge its exact digest. Missing events require reconciliation without resending. The explicit producer fallback is labelled separately. No restart, native push or grant of authority follows from this channel.

## Conserver une troisième référence

Pour une suite locale connue, garder le parcours atomique [handoff avec suite](controle.md#conserver-la-suite-dès-la-remise). Pour une contre-lecture distincte à reprendre après une remise, conserver la tâche, la révision, le destinataire, la référence du mandat, les octets exacts du message et le reçu du prédécesseur dans le suivi privé du projet. Les relire depuis cette source à chaque reprise, y compris si les deux listes ordinaires concordent. Vérifier la révision de livraison N+1 du prédécesseur par le retour public. Inscrire ensuite l’intention une seule fois dans review_obligations, table distincte du plan et des tâches dans le même registre local. Une inscription identique est sans effet. Un conflit exige un rapprochement. Cette table ne résiste pas à la perte de toute la base.

Exemple Bash à partir du mandat vérifié. Le condensat couvre le message exact en UTF-8, saut de ligne final inclus seulement si le transport le conserve. Les libellés de note et les chemins ne sont jamais interprétés comme des commandes.

    cli=(/usr/bin/python3 -IB "$HOME/.codex/skills/reprise-mandat/scripts/reprise.py")
    scope=(--session "$SESSION" --expect-project "$PWD")
    pins=(--task "$TASK" --revision "$REV" --owner "$OWNER_THREAD" --mandate "$MANDATE" --after-task "$PARENT" --after-revision "$DELIVERY" --after-receipt "$RECEIPT" --request-sha256 "$DIGEST")
    "${cli[@]}" expect-review "${scope[@]}" "${pins[@]}"
    "${cli[@]}" pending "${scope[@]}" --next --require-wait

## Réagir dans le même tour

- Le code 3 et missing_review_in_both interdisent de conclure à l’attente. En présence de plusieurs actions, traiter séparément chaque attribution. Pour une référence périmée ou une pièce absente, réconcilier la livraison. Une décision humaine ou un retrait prévaut. Un plan sans liaison ou illisible ne permet pas de réserver.
- Le coordinateur lit le dernier tour réel du fil désigné et recherche sa remise, une production en cours et les effets incertains. Vérifier indépendamment le reçu, le mandat toujours applicable, les pauses, les budgets, la révision et le condensat du message. Si le propriétaire est libre et le travail non envoyé, appeler une seule fois la commande suivante.

    "${cli[@]}" reserve-review "${scope[@]}" "${pins[@]}" --idle-turn "$LAST_COMPLETED_TURN"

- Une transaction crée la tâche prête et réserve son attribution sans armer de rappel. Pour reserved=true uniquement, rétablir la ligne candidate du plan, vérifier à nouveau le fil, les droits et les octets. Envoyer automatiquement une seule fois par le transport public autorisé du coordinateur dans le fil existant. Si la situation a changé, conserver la réservation et traiter l’écart. Le script ne peut ni contrôler le client distant ni garantir une livraison atomique avec ce dernier.
- Conserver le tour reçu et vérifier son message entrant. Suivre la fin de la revue, rapprocher la réponse complète, appliquer les corrections admissibles et confirmer le retour chez le demandeur. Clore par handoff sur reçu vérifié, relire la livraison avec --from-handoff et retirer seulement la ligne livrée du plan. Une étiquette delivered sans remise correspondante ne suffit pas.
- Pour une réservation, la vue privée conserve la tâche ouverte et remplace la consigne générique de départ par le suivi du fil. Les tâches indépendantes restent visibles. Si la sortie est perdue, si reserved=false ou si check_owner_turn_no_resend apparaît, aucune réémission. Rechercher la première suite du tour repéré dans le fil existant. Un échec de transport ambigu exige une réconciliation indépendante. Une nouvelle attribution exige un mandat et une identité distincts après résolution de l’ancienne. Ni le délai ni un nouveau tour ne justifient un renvoi.

## Destinataire déjà réservé

Une revue déjà réservée occupe le destinataire dans le projet et la session concernés. La disparition de la ligne des tâches ou un état `delivered` sans retour vérifié laissent la réservation en place. Même si la tâche redevient prête à une révision ultérieure, `check_owner_turn_no_resend` exige de retrouver le tour initial avant toute suite. La révision de la réservation et celle de la décision courante peuvent différer.

Lorsqu’une autre revue absente des deux listes vise ce même destinataire, `reconcile_owner_before_reserving` demande de consulter sa remise et son état réels. Rapprocher le reçu avec le demandeur selon la [procédure de remise](controle.md#consigner-un-retour-vérifié). Une livraison vérifiée ou un retrait explicite à jour libère la réservation locale pour un autre mandat. Vérifier encore que le fil est disponible. La réservation originale reste non rejouable. Les revues attribuées à d’autres destinataires peuvent avancer dans leurs propres limites.

Ce contrôle dépend des réservations conservées dans le registre. Il ne couvre ni une perte totale de la base ni les attributions d’un autre projet ou d’une autre session. En cas de doute sur une émission antérieure, consulter le parcours public avant de décider.

Les rappels ne diffusent aucun contenu de bilan. Pour un retour réservé, Stop alimente la boîte du demandeur dans le registre commun. Les gardes contre les relectures et stop_hook_active restent applicables. L’agent actif utilise les outils autorisés. Un rappel ignoré, une panne du client et une intention absente de toutes les sources restent des limites. Comparer les pièces métier en plus des listes, sans réarmer une révision.
