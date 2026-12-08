# Choisir un parcours fournisseur

[English](../en/PROVIDER-PATHS.md)

| Besoin | Parcours | Limite |
| --- | --- | --- |
| Lancer un agent dans une mission native | Utiliser un fournisseur CLI pris en charge par le lancement natif. | La sélection d’une connexion API active est refusée avec `agent-api-provider-execution-unported`. Aucun basculement automatique vers le CLI. |
| Préparer un texte avec une connexion API | Le worker de préparation vérifie l’autorisation d’envoi, puis utilise le transport HTTP JSON ou SSE de la requête admise. | Le résultat appartient au tour de préparation. Ce parcours ne démarre aucun agent dans une mission native. |
| Vérifier manuellement une connexion API | La sonde de connexion dans Admin effectue une requête HTTP JSON distincte et rend un diagnostic. | Le résultat porte sur cette sonde. La disponibilité future du compte et l’admission d’un lancement natif restent à vérifier. |

Sources et contrat : [Garde de lancement](../../rust/crates/swarm-engine/src/provider_connection_catalogue.rs) · [Worker de préparation](../../rust/crates/swarm-cli/src/preparation_worker.rs) · [Sonde Admin](../../rust/crates/swarm-web/src/service/api_connection_probe.rs) · [Résolution des fournisseurs](NATIVE-PROVIDER-RESOLUTION.md).
