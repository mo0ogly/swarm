# Détecter une revue oubliée et la réattribuer

Le coordinateur reste responsable de la suite. Après une remise vérifiée, confronter le mandat initial, les critères ouverts et les livrables au plan et au registre. Distinguer une suite locale déjà attribuée, une revue explicitement autorisée dans un fil existant et une dépendance externe. Ne jamais produire une revue pour occuper un agent. Si une revue oubliée ressort du mandat, vérifier sa portée et son propriétaire sans demander au demandeur de servir de relais.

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

UserPromptSubmit, Stop et le retour Agent de Claude ne diffusent que la conduite à tenir. Le hook ne contacte aucun fil. Les gardes contre les relectures et stop_hook_active restent applicables. L’agent actif utilise les outils autorisés. Un rappel ignoré, une panne du client et une intention absente de toutes les sources restent des limites. Comparer les pièces métier en plus des listes, sans réarmer une révision.
