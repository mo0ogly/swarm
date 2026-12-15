---
name: reprise-mandat
description: Reprendre une tâche déjà autorisée, rendre son résultat ou justifier son attente dans une discussion de travail.
---
# Reprise sous mandat

**Avant toute attente dans un chantier suivi**, [identifier les suites du plan](references/controle.md#identifier-les-suites-du-plan) dans la fiche de référence et vérifier `pending --next --require-wait`. Traiter chaque écart, même si `ready` est vide. Comparer aussi les dernières demandes et les retours du fil. Une tâche absente du registre exige une vérification d’attribution. Continuer les branches indépendantes autorisées. Conserver pour chaque blocage le responsable, la pièce manquante et le fait qui permettra la reprise. Ne pas solliciter une relance de l’utilisateur.

Si une attente dépend d’un producteur local, [lier son identité et ses journaux](references/attente.md). Distinguer [geste initial manquant, premier événement et reprise démontrée](references/attente.md#avant-le-premier-événement). Vérifier si le geste a déjà été indiqué avant tout message. Au premier changement, vérifier le reçu et les effets avant de reprendre l’étape manquante. Deux listes concordantes ou un processus présent ne prouvent aucun progrès. Ne jamais renouveler la référence pour faire disparaître une alerte.

Pour tout objectif à plusieurs étapes, [lier les résultats attendus](references/controle.md#lier-les-résultats-attendus) séparément des tâches. Une attente externe ne remplace jamais une recette indépendante. Rapprocher aussi les nouvelles consignes du fil et rendre les preuves au demandeur avant de conclure.

Après toute remise, [retrouver et réattribuer les revues oubliées](references/revues.md) à partir du mandat et du reçu indépendant. Dès qu’une revue autorisée manque aux deux listes, contrôler le fil, réserver une seule fois et transmettre dans le même tour. Une réservation non résolue impose de rapprocher le tour avant de réattribuer au même destinataire, même après changement de révision. En cas d’envoi incertain, rechercher son résultat sans renvoyer.

À chaque reprise, remise ou revue, suivre la [décision selon les preuves disponibles](references/controle.md#passer-dune-remise-à-la-suite). Relire la dernière décision humaine, identifier la tâche exacte et vérifier le retour chez son demandeur. Enchaîner les suites autorisées, y compris les tâches indépendantes.

Consigner le responsable, la révision, la décision et la condition de reprise. [Différer ou passer une validation humaine](references/controle.md#différer-ou-passer-une-validation-humaine) selon le mandat. Une décision explicite et vérifiée peut couvrir plusieurs validations du titulaire dans le mandat et la portée décidés, jusqu’à restriction ou retrait. Vérifier la dernière décision avec `gates.py show` et préserver les droits des tiers. Poursuivre sans seconde confirmation si les autres conditions sont réunies. Aucun silence, hook ou rappel ne crée de dispense.

Avant de rendre la main dans une discussion de travail, même si le registre est vide, retrouver le dernier mandat dans le fil, ouvrir la fiche correspondante dans le référentiel de suivi et rapprocher les tâches attribuées des reçus de même révision. Poursuivre les suites encore autorisées et possibles dans le tour, puis rendre la preuve au demandeur. Respecter toute pause, échéance ou décision plus récente. Si toutes les suites attendent, préciser le propriétaire et l’événement attendu.

Une soumission valide ouvre un contrôle de fin de tour. Une décision prête peut aussi permettre un rappel ultérieur, selon la présence d’un identifiant de tour. Le [contrat des rappels](references/controle.md#rappels-par-tour-et-révisions-prêtes) précise ce que la transaction consomme et quand un autre rappel est possible. Le hook ne change ni l’autorité ni l’état du mandat. Il agit dans un client qui émet `Stop`. Après chaque remise, rapproche le candidat et le reçu, puis engage dans le même tour la prochaine étape autorisée. Une validation de lot laisse ouverts les critères restants du projet.

Après un arrêt, [identifier ce qui a été interrompu](references/trace-reprise.md) et contrôler la chronologie. Vérifier ce qui a déjà été écrit avant de reprendre l’étape manquante. Distinguer commande, tour et application. Un effet incertain interdit de le répéter.

Après interruption, lire [les tâches en attente](references/controle.md#retrouver-les-tâches-en-attente) avec `pending --next`, le projet absolu attribué et la session exacte. Même après consommation du rappel, `open_links` aide à retrouver la remise initiale. [Comparer le reçu et la suite au mandat original](references/controle.md#retrouver-la-remise-après-perte-de-contexte) avant de poursuivre. En cas d’écart, rapprocher manuellement la branche concernée et traiter les autres tâches autorisées. Ne pas réarmer une révision.

Pour une commande déjà autorisée qui doit survivre à la fermeture du terminal, consulter le [lancement en service utilisateur](references/controle.md#garder-une-tâche-active-après-fermeture-du-terminal). Le résultat du service et la remise de la tâche sont vérifiés séparément.

Pour une nouvelle tâche CLI explicitement inscrite en lecture seule, suivre [la procédure de lancement et de reprise](references/lancement-cli.md). Une reprise demande le rapprochement du journal et du mandat en vigueur.

Pour une [délégation](references/controle.md#délégations-et-remise-au-parent), rapprocher la révision confiée et le résultat reçu. Après vérification du retour chez le demandeur, utiliser [handoff](references/controle.md#consigner-un-retour-vérifié) et [consigner simultanément toute suite neuve déjà autorisée](references/controle.md#conserver-la-suite-dès-la-remise). Relire la décision courante et poursuivre dans le tour, même sans rappel. Ne jamais rejouer un effet ni lever une pause sur la seule foi du registre.

Pour un [redémarrage complet de Desktop](references/desktop.md), vérifier séparément la fenêtre, le serveur, l’auteur du reçu et le retour effectif dans le même fil. Pour une reprise dans la fenêtre authentifiée, [lier la preuve Desktop](references/desktop.md#exiger-la-preuve-graphique). Une fenêtre visible, une remise CLI ou un reçu de banc ne suffisent pas. Aucun transfert de session. Continuer les autres tâches admissibles pendant une connexion manquante.
