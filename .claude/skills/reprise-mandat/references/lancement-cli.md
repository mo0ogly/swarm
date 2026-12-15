# CONT-LAUNCH r1 · tâche CLI inscrite

Le lanceur traite une nouvelle tâche de lecture seule, dédiée à la qualification d’une remise sans outils. Le demandeur, l’exécutant et la révision figurent dans le manifeste. Le superviseur conserve la garde de son processus. Il peut traiter une reprise unique, dans la même session, après réconciliation de l’interruption selon la politique inscrite.

## Manifeste et inscription

Dans un répertoire privé du compte opérateur, créer un fichier JSON avec les champs requis ci-dessous. Les chemins doivent être les chemins absolus résolus. L’exécutable doit correspondre au client sélectionné dans le PATH du service et à l’empreinte revue. Le service utilise le compte, l’authentification, les droits et la configuration autorisés. Contrôler aussi les dépendances du lanceur et les extensions du profil. L’empreinte du lanceur ne couvre pas ses dépendances. Les valeurs d’exemple sont à remplacer par celles du mandat approuvé.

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

Codex et Claude Code sont sélectionnés par `codex` et `claude`. Pour Codex, ajouter au besoin le champ facultatif `"model": "identifiant-catalogue"`. Le modèle fait partie du manifeste approuvé et passe comme argument CLI au lancement et à la reprise de la même session. Le manifeste ne peut pas fournir une option de commande ni un fournisseur. Les manifestes antérieurs conservent le modèle par défaut. Sélectionner une référence disponible pour le compte et vérifier sur un résultat complet : la syntaxe ou la présence au catalogue ne suffit pas. Si le client refuse le modèle, conserver la tentative et son erreur. Toute nouvelle tentative demande une révision attribuée et une précondition corrigée, sans modifier la configuration globale. Le premier lance une session sans option de reprise. Le second reçoit un identifiant neuf. Le compte opérateur inscrit explicitement le manifeste après avoir vérifié l’autorité, le demandeur, les droits et le budget. Le dossier privé de stockage est provisionné une seule fois et partagé par les lanceurs qui coordonnent cette tâche. L’inscription est exclusive pour le triplet projet, tâche, révision dans ce dossier.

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

### Vérifier le reçu unique demandé

Le contrat de cette commande dédiée exige une réponse limitée au reçu inscrit. Pour accepter un flux local, le lecteur compare chaque texte achevé de l’assistant au reçu après retrait des espaces de bord. Deux répétitions identiques restent compatibles avec un seul événement terminal. Un dernier texte juste ne corrige jamais une contradiction antérieure. Le SHA-256 couvre toujours le flux original entier.

- **Codex** exige un début de session, un tour et au moins un `item.completed` de type `agent_message`. Chaque texte terminé doit concorder. Seul un `turn.completed` unique en fin de flux clôt le tour. Un fragment de progression ne suffit pas comme résultat.
- **Claude Code** peut émettre des événements système avant `init`. Après cette initialisation unique, chaque bloc `text` de l’assistant doit concorder avec le reçu. Les blocs de réflexion et le texte synthétique de l’utilisateur ne sont pas des réponses. Le dernier événement doit être l’unique `result`, de la même session, de sous-type `success`, avec le reçu attendu. Si `is_error` est présent, il doit être le booléen `false`. Le résultat terminal peut porter seul le reçu.

En cas d’ambiguïté, `run` conserve le flux et bloque la tentative. Un résultat historique contradictoire provoque un refus de `inspect` (code 1, diagnostic sur stderr, aucun résultat sur stdout). Ne pas modifier le flux, acquitter ni rejouer. Rapprocher l’original, la tentative et le message reçu par le demandeur. Aucun de ces contrôles ne prouve une reprise Desktop.

**EN** · This receipt-only CLI checks every completed Codex assistant message and every Claude assistant text block against the registered receipt. Identical repetitions are compatible with one successful terminal event. Claude system hooks may precede initialization. A synthetic user message never serves as a receipt. A contradictory prefix, malformed text or ambiguous terminal result requires reconciliation without resubmission. Verified local bytes do not establish delivery to the requester.

### Lecture par le superviseur

La commande `launch.py inspect "$JOB"` lit sous verrou l’inscription, la décision et la phase. Une phase `running` demande de vérifier le processus détenu par le superviseur. Ni lancement ni rappel ne découlent de cette lecture. Une pause ou un retrait reste applicable.

En phase `awaiting_reconciliation`, `inspect` et `control … confirm` rapprochent le statut, un code de sortie entier non nul, la session et les octets du flux initial. Après confirmation, `check_supervisor` demande de vérifier le processus sans confirmer une seconde fois. Pour un résultat repris, la lecture exige encore le flux initial lié à la confirmation, le reçu final et la tentative exacte. Si une pause ou un retrait a remplacé la confirmation, préserver la décision et rapprocher manuellement les preuves. Une divergence laisse les originaux intacts et interdit de conclure à une livraison vérifiée.

For resumed results, inspection checks both the confirmed initial trace and the final receipt. Missing confirmation or inconsistent evidence requires reconciliation. Never repeat a claim or infer worker liveness from a stored phase.

Contrôle ciblé sur espace isolé admis depuis `scripts` avec `python3 -B -m unittest -v test_reconcile test_receipt`. Les preuves historiques des clients se relisent avec `inspect` sans exécuter de nouveau client.

En phase `result`, le superviseur relit le flux natif et compare son empreinte au statut. Pour une reprise, il ouvre le journal existant en lecture seule et rapproche projet, session, tâche, révision, tentative et empreinte. Il ne révèle ni la réponse ni la référence privée de remise.

| Champ `delivery` | Suite |
| --- | --- |
| `local` | Résultat initial sans reprise. Chercher la preuve de retour au demandeur séparément. |
| `received` | Résultat de reprise local. Vérifier la remise dans le fil du demandeur avant tout accusé. |
| `delivered` | Référence de retour déjà consignée. Examiner les critères restants sans renvoyer le résultat. La validation humaine demeure distincte. |

Une trace modifiée, une entrée ambiguë ou un journal de reprise absent impose un rapprochement manuel. Le lecteur ne reconstitue ni journal ni code de sortie. Il vérifie la cohérence des fichiers privés et ne certifie pas la véracité de la référence donnée par l’opérateur. Le contrôle sans outils s’applique aussi au flux interrompu. Une invocation d’outil observée, un événement non pris en charge ou des clés JSON dupliquées empêchent de déduire une reprise sûre. Le consommateur rapproche alors les effets possibles avant toute autre décision.

Régression ciblée sur stockage autorisé avec `python3 -B -m unittest -v test_receipt` depuis `scripts/`. Les enfants Python simulent les clients. La relecture de traces natives existantes reste distincte d’une exécution neuve.

## Reprise automatique sans Stop sous Linux

Pour une nouvelle tâche CLI dédiée, le titulaire peut autoriser une seule reprise de lecture sans outil en inscrivant `"recovery": "kernel-crash-v1"` dans le manifeste **avant** l’inscription. Réserver le budget des deux appels et vérifier l’absence de remise par un autre canal. Utiliser uniquement pour un résultat textuel sans effet externe et sous supervision exclusive. Une tâche déjà lancée, une édition, une session Desktop ou un mandat partagé ne sont pas adoptés. L’absence de ce champ conserve la confirmation explicite. Toute autre valeur est refusée.

Le parent doit rester vivant. Il observe l’enfant avant sa collecte avec `waitid(WEXITED | WNOWAIT)`. La politique exige le même PID, `CLD_DUMPED` et le même signal à la collecte, parmi SIGSEGV, SIGBUS, SIGILL et SIGFPE. Cette observation ne prouve ni la cause du signal ni l’existence d’un fichier core. Aucun contenu de core n’est lu. L’opérateur utilise les contrôles de pause et de retrait pour annuler. Ne pas inscrire ce mode si les signaux de faute servent de commandes d’arrêt.

Codex doit avoir publié exactement le début de session et de tour. Claude Code doit avoir produit uniquement les événements système initiaux admis et conservé la demande exacte, unique, dans la session du projet. Toute incertitude sur ce prérequis laisse la reprise à rapprocher. Une réponse partielle, un outil, une sortie normale, une interruption clavier, SIGTERM, SIGKILL ou la seule absence de Stop ne déclenchent pas cette confirmation automatique. Une trace terminale ou invalide bloque la reprise. La confirmation lie l’empreinte initiale sous verrou. Le contrôle final relit les droits du mandat inscrit, le binaire, la session et la révision avant la revendication unique. Aucun changement de modèle, d’autorité ou de délai. Sans reçu final exact, rapprocher une éventuelle revendication existante avant toute décision. Ne pas exécuter une nouvelle fois la même inscription.

```mermaid
flowchart TD
    A[Enfant CLI inscrit] --> B{Sortie normale ?}
    B -->|Oui| C[Vérifier le reçu]
    B -->|Non| D{Interruption sans effet connu et trace valide ?}
    D -->|Non| E[Blocage et rapprochement]
    D -->|Oui| F{Politique explicite, faute et début vérifiés ?}
    F -->|Non| G[Attendre la décision du superviseur]
    F -->|Oui| H[Confirmer la trace sous verrou]
    G -->|Confirmation vérifiée| H
    H --> I{Même mandat actif et aucune revendication ?}
    I -->|Oui| J[Reprendre une fois la même session]
    I -->|Non| E
    J --> C
```

**EN** · For an explicitly enrolled, exclusively supervised read-only CLI task, opt into one same-session recovery with `"recovery": "kernel-crash-v1"`. Linux must report a matching core-dump fault and a clean start without output. A signal alone, an absent Stop or a lost supervisor never grants a retry. Other interruptions still require reconciliation. No adoption of existing sessions or tool work. The tests simulate the kernel report without crashing a real user process.

## Réconciliation d’une interruption

Si le processus détenu s’arrête anormalement sans fin native ni reçu attendu détecté, le worker publie `awaiting_reconciliation` avec l’identifiant natif, le code de sortie et le SHA-256 de `initial.jsonl`. Hors confirmation automatique vérifiée, il attend un événement local sur une FIFO. Il n’ouvre aucune nouvelle session pendant cette attente et n’applique aucun délai arbitraire. Si le reçu est déjà visible, si le processus initial n’a pu être enrôlé vivant ou si le flux initial est incohérent, le worker publie `blocked` et ne reprend rien. Pour Codex, la trace doit établir le début d’un seul tour natif. L’événement `thread.started` fournit un identifiant mais n’établit pas à lui seul que le client sait relire la session. Si le client refuse de la retrouver, conserver le refus et la revendication ; le superviseur ne doit pas créer automatiquement une autre session. Après une interruption confirmée et sans reçu initial, le lanceur joint à la demande de reprise le texte exact du mandat de lecture seule. La session peut exister avant que sa demande initiale soit sauvegardée. L’autorité provient du manifeste approuvé, lié par son empreinte et revérifié sous verrou. Le texte ne donne aucun droit d’écriture ou nouvel accès.

Après avoir rapproché le flux initial du reçu chez le demandeur, l’opérateur confirme uniquement une interruption involontaire sans remise. Il relit aussi le mandat courant, les pauses, les retraits, les droits, le budget et l’exclusivité. La référence est une preuve datée et courte, sans donnée sensible. Dans le candidat de durcissement, l’absence de reçu et l’empreinte initiale sont établies sur les mêmes octets. Sous le verrou de décision et avant de revendiquer la reprise, le worker revalide le flux et refuse tout digest différent de celui confirmé. Le reçu final est également contrôlé et empreint à partir d’une seule lecture. Ce changement protège la cohérence de la preuve publiée. Le spool privé reste requis. Un contrôle absent, illisible ou incohérent refuse le lancement ou la reprise. Si l’écriture du statut bloqué échoue, le candidat conserve l’erreur initiale et ajoute la cause du défaut de persistance. Le dernier statut visible peut être ancien : rapprocher le journal et le reçu avant toute action. En cas de doute, l’opérateur peut clore le passage par pause ou retrait. Les contrôles et la création du processus se sérialisent avec le même verrou local.

```sh
/usr/bin/python3 -I -B ~/.codex/skills/reprise-mandat/scripts/launch.py control "$JOB" confirm \
  --trace-sha256 "$SHA_INITIAL_VERIFIE" --reference "$DECISION_VERIFIEE"
/usr/bin/python3 -I -B ~/.codex/skills/reprise-mandat/scripts/launch.py control "$JOB" paused
/usr/bin/python3 -I -B ~/.codex/skills/reprise-mandat/scripts/launch.py control "$JOB" withdrawn
```

Un retrait est définitif pour cette inscription. La pause freine la reprise et n’est pas une commande d’arrêt en cours d’exécution. Le superviseur doit traiter séparément toute décision de suspension arrivée après la création du processus, selon ses droits. Une confirmation concurrente qui arrive avant une pause peut être invalidée jusqu’à la création du processus suivant. Seule l’autorité opérateur gère ces commandes sur le magasin privé. Le verrou ne protège pas contre un autre processus du même compte qui contourne ce magasin ou modifie les fichiers directement. Aucune reprise ou restauration automatique après perte du parent. Une revendication passée reste contrôlable dans `attempts.sqlite`. Un second appel `run` sur la même inscription est refusé.

## Preuve attendue si le client s’arrête sans Stop

Pour une qualification, utiliser une tâche de lecture seule autorisée dans une session dédiée. Établir d’abord un témoin qui termine normalement. Si le mandat permet un essai d’interruption, limiter l’arrêt au processus enfant détenu par le conducteur, après identification native et avant résultat. Garder la trace initiale scellée, le code de sortie, l’absence de fin de tour et de reçu initial, puis l’origine précise du déclenchement de reprise. Une trace incomplète laisse l’origine indéterminée.

Au retour, vérifier la même identité native, le même mandat et la même révision, le reçu final dans le flux et sa réception chez le demandeur. Sans reçu final ou si l’effet initial est incertain, garder l’incident ouvert et réconcilier avant toute nouvelle tentative. Un superviseur externe peut reprendre après l’arrêt du client. L’arrêt du superviseur lui-même exige une autre preuve. Une reprise contrôlée en CLI ne qualifie ni une discussion Desktop ni la reprise automatique d’une mission Swarm.

## Vérification

Sur Linux, exécuter `/usr/bin/python3 -B -m unittest -v test_launch` depuis le candidat extrait, avec TMPDIR sur support autorisé. Les tests lancent uniquement des enfants Python de fixture. Ils vérifient l’inscription et la répétition refusée, les deux identités après reprise, une confirmation avec mauvais SHA, la pause, le retrait et un reçu initial malgré code non nul. L’entrée directe sous `-I -B` a été contrôlée avec `--help`. Le fichier `isolated-before.log` conserve le défaut d’import observé avant le raccord. La recette vérifie aussi la séparation entre reçu CLI local et remise au demandeur : avant vérification externe, la tentative est `received`. Une empreinte étrangère refuse l’accusé. La référence du reçu vérifié permet seule de passer à `delivered`, et un deuxième accusé ne remplace pas le premier. Le test utilise un accusé synthétique. Les manifestes et journaux réels restent privés. Aucune couverture Desktop n’est établie.

Revue liée au manifeste de hash : les bornes du manifeste protègent l’entrée en lecture sans ajouter de limite de temps. La lecture seule et les options sont issues de la qualification CLI antérieure et du mandat. La politique d’approbation du client est héritée. L’accès à l’état privé relève du compte opérateur. Les fonctions publiques et non triviales sont documentées. Les erreurs d’autorité, d’identité, de lecture et de persistance conduisent à un refus ou à une tentative bloquée. Les preuves peuvent être incomplètes après interruption à un point d’écriture, dans ce cas la réconciliation opérationnelle précède toute autre demande.
