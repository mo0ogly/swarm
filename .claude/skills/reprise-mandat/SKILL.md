---
name: reprise-mandat
description: Reprendre une tâche déjà autorisée, rendre son résultat ou justifier son attente dans une discussion de travail.
---
# Reprise sous mandat

À chaque reprise, remise ou revue, suivre la [décision selon les preuves disponibles](references/controle.md#passer-dune-remise-à-la-suite). Relire la dernière décision humaine, identifier la tâche exacte et vérifier le retour chez son demandeur. Enchaîner les suites autorisées, y compris les tâches indépendantes.

Inscrire dans la fiche de suivi du projet le responsable, la révision, la décision, la dépendance et le fait qui autorisera la reprise. Enregistrer les tâches suivies avec la procédure du [contrôle de fin de tour](references/controle.md). Vérifier toute évolution sur le parcours concerné.

Avant de rendre la main dans une discussion de travail, même si le registre est vide, retrouver le dernier mandat dans le fil, ouvrir la fiche correspondante dans le référentiel de suivi et rapprocher les tâches attribuées des reçus de même révision. Poursuivre les suites encore autorisées et possibles dans le tour, puis rendre la preuve au demandeur. Respecter toute pause, échéance ou décision plus récente. Si toutes les suites attendent, préciser le propriétaire et l’événement attendu.

Une soumission valide ouvre un contrôle de fin de tour. Une décision prête peut aussi permettre un rappel ultérieur, selon la présence d’un identifiant de tour. Le [contrat des rappels](references/controle.md#rappels-par-tour-et-révisions-prêtes) précise ce que la transaction consomme et quand un autre rappel est possible. Le hook ne change ni l’autorité ni l’état du mandat. Il agit dans un client qui émet `Stop`. Après chaque remise, rapproche le candidat et le reçu, puis engage dans le même tour la prochaine étape autorisée. Une validation de lot laisse ouverts les critères restants du projet.

Si un rappel a été consommé sans remise, utiliser [la lecture des tâches en attente](references/controle.md#retrouver-les-tâches-en-attente). Pour une discussion déjà inscrite, utiliser `pending --expect-project` avec le chemin absolu de l’attribution et la session exacte. Une incohérence impose un rapprochement manuel. Vérifier aussi les tâches sans rappel et les retours externes déjà arrivés, sans réarmer la révision.

Pour une commande déjà autorisée qui doit survivre à la fermeture du terminal, consulter le [lancement en service utilisateur](references/controle.md#garder-une-tâche-active-après-fermeture-du-terminal). Le résultat du service et la remise de la tâche sont vérifiés séparément.

Pour une nouvelle tâche CLI explicitement inscrite en lecture seule, suivre [la procédure de lancement et de reprise](references/lancement-cli.md). Une reprise demande le rapprochement du journal et du mandat en vigueur.

Pour une [délégation](references/controle.md#délégations-et-remise-au-parent), rapprocher la révision confiée et le résultat reçu. Après vérification du retour chez le demandeur, utiliser [handoff](references/controle.md#consigner-un-retour-vérifié) puis traiter les contrôles restants. Ne jamais rejouer un effet ni lever une pause sur la seule foi du registre.
