# CONT-LAUNCH r1 · tâche CLI inscrite

Le lanceur traite une nouvelle tâche de lecture seule, dédiée à la qualification d’une remise sans outils. Le demandeur, l’exécutant et la révision figurent dans le manifeste. Le superviseur conserve la garde de son processus. Il peut traiter une reprise unique, dans la même session, après réconciliation explicite de l’interruption. Le paquet inclut les octets exacts de CONT-OPERATION r1 et de la commande de lecture CONT-RECOVERY utilisée par ce candidat.

## Manifeste et inscription

Dans un répertoire privé du compte opérateur, créer un fichier JSON avec exactement ces champs. Les chemins doivent être les chemins absolus résolus. L’exécutable doit correspondre au client sélectionné dans le PATH du service et à l’empreinte revue. Le service utilise le compte, l’authentification, les droits et la configuration autorisés. Contrôler aussi les dépendances du lanceur et les extensions du profil. L’empreinte du lanceur ne couvre pas ses dépendances. Les valeurs d’exemple sont à remplacer par celles du mandat approuvé.

```json
{
  "client": "codex",
  "scope": "read-only",
  "executable": "/chemin/résolu/vers/codex",
  "binary_sha256": "<empreinte SHA-256 du lanceur>",
  "project": "/chemin/résolu/du/projet",
  "task": "qualification-lecture",
  "revision": 1,
  "owner": "superviseur",
  "requester": "demandeur",
  "request": "Réponds uniquement CONTINUITE-VERIFIEE. N’utilise aucun outil.",
  "expected_receipt": "CONTINUITE-VERIFIEE"
}
```

Codex et Claude Code sont sélectionnés par `codex` et `claude`. Le premier lance une session sans option de reprise. Le second reçoit un identifiant neuf. Le compte opérateur inscrit explicitement le manifeste après avoir vérifié l’autorité, le demandeur, les droits et le budget. Le dossier privé de stockage est provisionné une seule fois et partagé par les lanceurs qui coordonnent cette tâche. L’inscription est exclusive pour le triplet projet, tâche, révision dans ce dossier.

```sh
JOB=$(/usr/bin/python3 -I -B ~/.codex/skills/reprise-mandat/scripts/launch.py register /chemin/spool-prive /chemin/mandat.json)
```

## Détachement et résultat

Le transport utilisateur existant peut lancer le worker avec la syntaxe suivante. Réutiliser le point de montage et l’UUID qualifiés, une réserve déjà définie et un répertoire de preuves privé distinct du dossier de mandat. Le paquet ne modifie aucun service. Le compte du service doit retrouver les mêmes exécutables et droits que ceux approuvés à l’inscription.

```sh
/usr/bin/python3 -I -B ~/.codex/skills/reprise-mandat/scripts/detached.py submit \
  --mount "$MOUNT" --uuid "$UUID" --evidence "$PREUVES" --reserve-bytes "$RESERVE" -- \
  /usr/bin/python3 -I -B ~/.codex/skills/reprise-mandat/scripts/launch.py run "$JOB"
```

La commande directe `launch.py run JOB` est également utilisable par un superviseur parent qui garde les mêmes garanties. Aucun lancement initial ne reprend une session existante. Le journal de décision privé de cette tentative est alimenté après identification native. Les retours et erreurs sont conservés dans le dossier du mandat. Le travail après fermeture du terminal dépend de la gestion du service utilisateur. La persistance après déconnexion de l’utilisateur, fermeture du service, redémarrage ou perte du superviseur parent relève de la qualification de l’environnement.

Le fichier `status.json` publie l’état. Avec `phase=result`, `receipt_sha256` est le SHA-256 du flux natif ayant satisfait le contrôle du reçu. Le flux est `initial.jsonl` pour une fin ordinaire, ou `$JOB/CLAIM/stdout.jsonl` après reprise. Le demandeur et l’auteur de la décision restent ceux du manifeste. Le statut prouve un résultat local vérifié. Le transport du résultat jusqu’au demandeur et son accusé restent à la charge de l’appelant.

## Réconciliation d’une interruption

Si le processus détenu s’arrête anormalement sans fin native ni reçu attendu détecté, le worker publie `awaiting_reconciliation` avec l’identifiant natif, le code de sortie et le SHA-256 de `initial.jsonl`. Il attend un événement local sur une FIFO. Il n’ouvre aucune nouvelle session pendant cette attente et n’applique aucun délai arbitraire. Si le reçu est déjà visible, si le processus initial n’a pu être enrôlé vivant ou si le flux initial est incohérent, le worker publie `blocked` et ne reprend rien.

Après avoir rapproché le flux initial du reçu chez le demandeur, l’opérateur confirme uniquement une interruption involontaire sans remise. Il relit aussi le mandat courant, les pauses, les retraits, les droits, le budget et l’exclusivité. La référence est une preuve datée et courte, sans donnée sensible. La confirmation est liée au SHA exact du flux arrêté. En cas de doute, l’opérateur peut clore le passage par pause ou retrait. Les contrôles et la création du processus se sérialisent avec le même verrou local.

```sh
/usr/bin/python3 -I -B ~/.codex/skills/reprise-mandat/scripts/launch.py control "$JOB" confirm \
  --trace-sha256 "$SHA_INITIAL_VERIFIE" --reference "$DECISION_VERIFIEE"
/usr/bin/python3 -I -B ~/.codex/skills/reprise-mandat/scripts/launch.py control "$JOB" paused
/usr/bin/python3 -I -B ~/.codex/skills/reprise-mandat/scripts/launch.py control "$JOB" withdrawn
```

Un retrait est définitif pour cette inscription. La pause freine la reprise et n’est pas une commande d’arrêt en cours d’exécution. Le superviseur doit traiter séparément toute décision de suspension arrivée après la création du processus, selon ses droits. Une confirmation concurrente qui arrive avant une pause peut être invalidée jusqu’à la création du processus suivant. Seule l’autorité opérateur gère ces commandes sur le magasin privé. Le verrou ne protège pas contre un autre processus du même compte qui contourne ce magasin ou modifie les fichiers directement. Aucune reprise ou restauration automatique après perte du parent. Une revendication passée reste contrôlable dans `attempts.sqlite`. Un second appel `run` sur la même inscription est refusé.

## Vérification

Sur Linux, exécuter `/usr/bin/python3 -B -m unittest -v test_launch` depuis le candidat extrait, avec TMPDIR sur support autorisé. Les tests lancent uniquement des enfants Python de fixture. Ils vérifient l’inscription et la répétition refusée, les deux identités après reprise, une confirmation avec mauvais SHA, la pause, le retrait et un reçu initial malgré code non nul. L’entrée directe sous `-I -B` a été contrôlée avec `--help`. Le fichier `isolated-before.log` conserve le défaut d’import observé avant le raccord. Les manifestes et journaux réels restent privés. Aucune couverture Desktop n’est établie.

Revue liée au manifeste de hash : les bornes du manifeste protègent l’entrée en lecture sans ajouter de limite de temps. La lecture seule et les options sont issues de la qualification CLI antérieure et du mandat. La politique d’approbation du client est héritée. L’accès à l’état privé relève du compte opérateur. Les fonctions publiques et non triviales sont documentées. Les erreurs d’autorité, d’identité, de lecture et de persistance conduisent à un refus ou à une tentative bloquée. Les preuves peuvent être incomplètes après interruption à un point d’écriture, dans ce cas la réconciliation opérationnelle précède toute autre demande.
