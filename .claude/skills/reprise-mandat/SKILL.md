---
name: reprise-mandat
description: Reprendre une tâche déjà autorisée, rendre son résultat ou justifier son attente dans une discussion de travail.
---
# Reprise sous mandat

À la remise d’un résultat, à une revue ou avant de conclure à une attente, relire la dernière décision humaine et la tâche exacte. Examiner aussi les tâches indépendantes. Rendre la preuve au demandeur.

Inscrire dans la fiche de suivi du projet le responsable, la révision, la décision, la dépendance et le fait qui autorisera la reprise. Enregistrer les tâches suivies avec la procédure du [contrôle de fin de tour](references/controle.md). Vérifier toute évolution sur le parcours concerné.

Avant de rendre la main dans une discussion de travail, même si le registre est vide, retrouver le dernier mandat dans le fil, ouvrir la fiche correspondante dans le référentiel de suivi et rapprocher les tâches attribuées des reçus de même révision. Poursuivre les suites encore autorisées et possibles dans le tour, puis rendre la preuve au demandeur. Respecter toute pause, échéance ou décision plus récente. Si toutes les suites attendent, préciser le propriétaire et l’événement attendu.

Une soumission valide ouvre un contrôle de fin de tour. Une décision prête peut aussi permettre un rappel ultérieur, selon la présence d’un identifiant de tour. Le [contrat des rappels](references/controle.md#rappels-par-tour-et-révisions-prêtes) précise ce que la transaction consomme et quand un autre rappel est possible. Le hook ne change ni l’autorité ni l’état du mandat. Il agit dans un client qui émet `Stop`. Après chaque remise, rapproche le candidat et le reçu, puis engage dans le même tour la prochaine étape autorisée. Une validation de lot laisse ouverts les critères restants du projet.

Si un rappel a été consommé sans remise, utiliser [la lecture des tâches en attente](references/controle.md#retrouver-les-tâches-en-attente). Depuis le répertoire réel de la discussion, identifier la révision à rapprocher du dernier mandat et des reçus. La disponibilité du rappel ne détermine pas les droits de reprise.

Pour une commande déjà autorisée qui doit survivre à la fermeture du terminal, consulter le [lancement en service utilisateur](references/controle.md#garder-une-tâche-active-après-fermeture-du-terminal). Le résultat du service et la remise de la tâche sont vérifiés séparément.

Pour une nouvelle tâche CLI explicitement inscrite en lecture seule, suivre [la procédure de lancement et de reprise](references/lancement-cli.md). Une reprise demande le rapprochement du journal et du mandat en vigueur.

Pour une [délégation](references/controle.md#délégations-et-remise-au-parent), rapprocher la révision confiée et le résultat reçu. Poursuivre les étapes inachevées autorisées sans rejouer un effet ni lever une pause.
