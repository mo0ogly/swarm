# Données préparatoires S01 : deux lots dans un même Work

6 décembre 2026. **Données fictives et fragment de plan proposés, non validés par le moteur, non exécutés.** Aucun Work, ledger SQLite, job, reçu, mission ou banque créé. Aucun code de test ou programme ajouté dans ce dossier. Contrat/questions dans [Obsidian](</home/fpizzi/Documents/Pilotage des projets/Runtime — Quiescence et deux lots dans un Work.md>) ; [relevé de sources](../RUNTIME-QUIESCENCE-DEUX-LOTS-20261206.md).

## Fichiers et destination future

| Original préparé | Rôle / destination prévue dans un Root isolé futur |
| --- | --- |
| [A.snapshot.json](A.snapshot.json) | Snapshot de contrôle A ; `docs/facturation/a/snapshot.json` |
| [A.lot.json](A.lot.json) | Contenu attendu du livrable A ; `docs/facturation/a/lot.md` |
| [B.snapshot.json](B.snapshot.json) | Snapshot de contrôle B ; `docs/facturation/b/snapshot.json` |
| [B.lot.json](B.lot.json) | Contenu attendu du livrable B ; `docs/facturation/b/lot.md` |
| [operations.fragment.json](operations.fragment.json) | Fragment `operations` seulement ; **pas un PlanningRequest complet ni une commande exécutable** |

Les `.md` de livraison contiendront le lot JSON complet comme dans le banc existant, mais devront être produits/remis par les vrais parcours de fixture. Copier un fichier dans `.swarm` ou fabriquer un statut/reçu ne remplace jamais cette remise. Les montants, noms et bénéficiaires sont des données d’essai ; les chaînes SIMULATION ne sont pas des IBAN bancaires réels. Les snapshots ne sont pas des balances comptables certifiées.

## Raccord à spécifier avant usage

- Un Root/Work/scope commun, deux critères générant les exigences effectivement observées. `req-1`/`req-2` sont les références proposées ; les lier aux exigences réelles à création, sans inventer d’IDs d’instance. Les objets `kind=task`, `requirements`, `deliverable`, `criteria`, `depends` et `next` correspondent aux champs lus dans PlanningOperation ; cela ne prouve pas l’admission du fragment.
- Deux contrôles distincts : contrôle A déclare le lot A **et** son snapshot A comme `inputs`, contrôle B les deux entrées B. Pas d’input partagé dans le nominal. Les règles de complétude/trésorerie restent celles de `bench/check_lot.py::problems`. Le `dir`, argv, environnement, codes de sortie, sortie probante et toute borne doivent être qualifiés avec leurs sources ; aucune commande finale n’est encore fournie.
- La CLI historique `check_lot.py` exige une API. Le premier témoin offline nécessite un adaptateur de fixture à développer ; aucune option `--snapshot` supposée existante. Ne pas importer ses timeouts et retries historiques comme politiques Swarm.
- Aucun paiement nécessaire pour S01-A. Les deux états de ledger sont représentés par des snapshots locaux déclarés ; deux API vivantes ne seraient une variante sûre qu’avec leur stabilité/versionnement explicités. L’URL seule dans argv ne lie pas l’état distant au contrôle.
- Préparations séquentielles admises, producteurs terminés avant la comparaison des revues. Le profil parent partagé ne prouve pas des workers parallèles. Un futur test de workers simultanés exige des workspaces distincts **et** leur configuration publique réellement prise en charge.

## Vérifications préparées

Nominal : chaque lot égale l’ensemble des factures de son snapshot, aucun paiement, total couvert. Négatifs : facture omise/doublonnée, mauvais snapshot, montant/bénéficiaire altéré, trésorerie insuffisante, fichier manquant ou modifié après contrôle. Ces cas doivent passer par le futur contrôle/publication, pas uniquement une comparaison Python des données.

Quiescence Q-D : vrai reviewer inerte, reçu complet synchronisé avant tentative de publication terminale, propriétaire et enfant exacts absents, réservations conservées. Frontière de faute et preuve publique au profil normal encore à établir. S0 doit rencontrer A en premier ; S01-A doit élire B uniquement sous Q1–Q7, sans réinvocation d’A. Activity/Unknown/U2 conservent leurs refus ; pas de simples sleeps ni de modification privée du stockage.

La connaissance de cette frontière par une fixture n’est pas une preuve Q5 déjà transportée par le reçu/job actuel. Le classificateur normal exigera un producteur de preuve qualifié : E0 réconciliation explicite vérifiée ou protocole E1 à cadrer ; aucune permission de skip déduite des seules données préparées.

Les empreintes des données et sources figurent dans [le manifest d’intrants](../RUNTIME-QUIESCENCE-DEUX-LOTS-INTRANTS-20261206.json). Une vérification statique des JSON ne vaut ni exécution du validateur existant, ni validation native, ni preuve de quiescence/parallélisme. Ces fichiers locaux sont des intrants préparatoires maintenus, pas des sorties de campagne à archiver.
