# Swarm-Lite dans un projet Swarm

`AGENTS.md` et le contrat routent les revues en lecture seule vers la skill partagée. Les deux exemples de hooks sont inactifs. Depuis la racine d'un projet d'essai de confiance, fusionner uniquement l'entrée `UserPromptSubmit` dans `.codex/hooks.json` ou `.claude/settings.json`. Vérifier l'interpréteur Python et le répertoire de travail. Ne pas remplacer les réglages existants ou globaux ; retirer cette seule entrée pour annuler.

Le hook signale la skill et ne journalise pas la demande. Il ne consulte pas de registre, ne lance pas Lite, ne réveille pas de fil et n'accorde aucun droit. La limite technique de 64 Kio évite d'utiliser une entrée démesurée pour un rappel fixe ; un événement inattendu, invalide ou trop volumineux ne produit rien et ne bloque pas la session. Aucun diagnostic sensible n'est écrit. Le traitement réel utilise le coordinateur Lite décrit dans la skill.

Vérification en client : tester dans un projet isolé. Vérifier la réception du rappel, puis une revue sans effet métier, réellement prête dans Swarm. Relever l'identité de la tentative, la révision, le fil, le livrable ouvert et le reçu unique. Tester aussi le refus d'une révision périmée. Ne pas activer sur PQ01 pour créer artificiellement une tâche prête. La présence de ces fichiers ou un test du script ne suffit pas à démontrer leur chargement par le client.
