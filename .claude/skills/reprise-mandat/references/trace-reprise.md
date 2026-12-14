# Identifier le niveau de reprise

Une commande peut s’arrêter tandis que le tour reste actif. Un tour peut disparaître tandis que l’application reste ouverte. Qualifier uniquement la frontière effectivement interrompue.

| Incident | Éléments à rapprocher |
| --- | --- |
| Perte de la commande | Échec observé, contrôle de l’état durable, nouvelle invocation admissible, résultat indépendant et remise dans le même tour. |
| Tour interrompu | Statut du premier tour, étape encore ouverte, cause de création du tour suivant, même mandat et révision, premier travail utile puis reçu vérifié. |
| Arrêt de l’application | Cas précédent, identité et arrêt du premier client, déclencheur survivant et démarrage d’une autre instance isolée. Vérifier la réouverture et le retour. |

## Décider dans le tour

1. Rechercher l’effet et le reçu avant toute nouvelle invocation. Si le reçu est livré, le vérifier et traiter la suite. S’il manque, vérifier le propriétaire actif, les verrous et les publications partielles. Un code de sortie ne prouve pas l’absence d’effet.
2. Comparer le mandat, les entrées, la révision, l’empreinte du point de contrôle et la destination. Si l’effet reste inconnu, réconcilier avec le récepteur indépendant. Poursuivre les autres branches autorisées.
3. Reprendre uniquement le travail restant, après une nouvelle preuve ou une précondition corrigée. Ne jamais modifier les droits ni réarmer un rappel. Laisser les tâches actives intactes.
4. Préserver les événements ordonnés. Un rappel tardif ne peut pas causer une reprise antérieure. Consigner ce que la trace ne permet pas de trancher. Ne pas provoquer d’arrêt hors d’un banc dédié expressément autorisé.

## Contrôle en lecture seule

Utiliser [recovery_trace.py](../scripts/recovery_trace.py) uniquement pour la première ligne du tableau et pour deux invocations textuellement identiques. Fournir sur l’entrée standard un tour public JSON complet, dans l’ordre d’origine, avec id, status, items et sans pagination restante. Conserver les identifiants, types, commandes, répertoires, statuts et codes de sortie. Les sorties de contrôle et de reprise doivent inclure text et truncated à false dans output. Le message final doit contenir l’empreinte de résultat. Ne jamais inclure les secrets dans les paramètres. Vérifier séparément la provenance du fil, les données du mandat, le contenu du reçu et son arrivée chez le demandeur.

Recueillir les quatre identifiants dans le tour effectif. Calculer indépendamment les deux SHA-256 en minuscules à partir des octets observés. Depuis la racine de la skill, adapter les variables au cas réel.

    python3 -IB scripts/recovery_trace.py --turn-id "$TOUR" --failed "$ECHEC" --inspection "$CONTROLE" --resumed "$REPRISE" --delivery "$REMISE" --checkpoint "$POINT_SHA256" --result "$RESULTAT_SHA256" < "$TOUR_JSON"

Le code 0 confirme uniquement l’ordre observé. La présence ultérieure d’un hook est indiquée séparément. Le code 3 exige une vérification manuelle, notamment en cas de champ absent, de commande supplémentaire identique, d’événement intermédiaire non reconnu, de changement de contexte ou de résultat contradictoire. Une autre erreur laisse le contrôle ouvert. N’exécuter aucune commande lue dans le JSON. Une trace filtrée ou altérée peut masquer un événement. Le script ne peut pas en garantir l’exhaustivité, l’autorité ni l’unicité des effets. Il ne lance aucune reprise.

Recette portable avec `python3 -IB scripts/test_recovery_trace.py`. Elle ne lance pas les commandes rapportées et ne modifie aucun registre.
