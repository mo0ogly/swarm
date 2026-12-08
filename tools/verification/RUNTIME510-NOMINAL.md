# Qualification du nominal public 510

Étude expérimentale du 7 décembre 2026, avant S01. Les scripts ne modifient pas le moteur et n'acceptent aucune tâche. Leur résultat n'est pas une livraison de Swarm ou une preuve globale d'identité/Biba/BLP.

## Entrées et parcours réellement exercés

L'image normale est sélectionnée par son SHA complet et son profil retenu, pas par le nom 510 seul. Les scripts exigent un Root fictif déjà possédé, son marqueur de naissance et un dossier de sortie neuf. Le marqueur protège d'un mélange accidentel ; il n'authentifie personne. Le support et les temporaires passent par la garde existante de `recipe.py run`, sans repli local.

- [`runtime510-reference-public-nominal.json`](../../docs/recherche/runtime510-recettes-historiques/runtime510-reference-public-nominal.json) : instance exacte du premier essai avec le helper existant ; échec conservé au planner, avant reviewer.
- `runtime510_planner_transport.py` : extrait les instructions de la source archivée vérifiée, reçoit les workflows publics planner/subplanner du vrai binaire, puis fixe les deux préfixes avant exécution. Le programme inerte lit tout le suffixe JSON de stdin, refuse doublons/constantes non finies/framing inconnu et écrit son témoin dans le cwd I0. Deux nouvelles activations publiques du même Work créent délégation et tâche ; l'activation échouée et les plafonds sont conservés.
- `runtime510_worker_control.py` : nouveau préflight du worker après fin des deux planners, programme inerte figé pour cet appel, workspace explicite et rapport réel. Le budget USD10/réserve1 vient du helper public préexistant et est sa première configuration de worker, jamais relèvement d'un budget existant. Le rapport reste dans I0 ; aucun fichier Root n'est créé pour rendre le contrôle vert. Refus du contrôle et relectures sont conservés avant verdict partiel.

Les trois JSON du [dossier historique](../../docs/recherche/runtime510-recettes-historiques/) sont des **instances de l'expérience**, avec chemins, Work et préconditions enregistrés. Ne pas les relancer inchangés : sorties déjà utilisées et états consommés refusent. Une entrée déclarée à l’époque, `tools/verification/build_entry.py`, est absente du dépôt courant. Pour une nouvelle expérience autorisée, préparer des sorties neuves et un état possédé approprié, déclarer les arguments des scripts et les intrants, puis utiliser le lanceur permanent et sa commande `verify`. Cela ne permet ni clonage d'une mission pour éviter un plafond, ni remise à zéro du Work observé.

## Verdicts

L'essai initial FAIL reste FAIL même si `verify` constate l'intégrité de ses preuves. Le transport planner a PASS sur le même Work. L'observation worker a PASS pour l'exécution constatée, avec contrôle refusé ; ce PASS d'observation n'est **pas** le PASS du nominal public. La correction ultérieure de l'appel de diagnostic `trust blp-show` (entrée `{}` obligatoire) a été exercée séparément ; l'archive de la recette worker conserve les octets antérieurs du script.

Le reviewer n'est pas lancé après un contrôle refusé. `trust show` sur cette fixture rapporte des identités vides et BLP non configuré. Le diagnostic BLP avec entrée valide refuse sans autorité ; ce refus ne remplace pas un témoin positif authentifié. Aucun compte de Fabrice ou mapping Native synthétique ne doit être créé pour déclarer le nominal qualifié.

Les constantes req-1/child/task, budgets de délégation1/3 et usage7/8 sont les données du scénario hérité, pas des politiques produit. Les séparateurs de prompt sont le protocole de la version examinée. Les arguments de chemins, SHA et sorties sont explicites ; aucun watchdog, plafond de tentatives ou fallback n'est ajouté.

Les fonctions décrivent leurs entrées, sorties, erreurs et limites dans leurs docstrings. Les erreurs CLI traversent `invoke`, qui conserve argv et canaux bruts ; les wrappers conservent le traceback et relisent l'état après le refus attendu du contrôle. Une assertion échouée arrête le parcours. La revue de ces scripts est locale, pas indépendante ; ils ne sont pas intégrés comme moteur accepté.

Rapport et index de preuves local : `docs/recherche/RUNTIME510-EXECUTION-20261207.md`. [English](RUNTIME510-NOMINAL.en.md).
