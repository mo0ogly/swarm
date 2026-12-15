# Redémarrage complet sur banc isolé

La recette distingue trois questions. L’interface et son serveur ont-ils redémarré ? Qui a produit le reçu de lecture ? Le fil authentifié a-t-il poursuivi sa tâche ? Le vérificateur hors ligne ne peut répondre positivement qu’aux deux premières.

## Avant la recette

Réserver une instance de laboratoire explicitement attribuée. Refuser tout partage avec le profil de travail, son serveur, ses identifiants, ses bus ou son affichage. Isoler les espaces de noms Linux, le réseau, les fichiers temporaires et le dossier utilisateur. Contrôler le lanceur et les empreintes des trois fichiers installés avant et après. Ne viser aucun PID fourni par l’opérateur. Le conducteur ne peut interrompre que son propre enfant isolé après un témoin positif. Il doit constater la disparition du groupe entier avant la seconde ouverture. Un arrêt involontaire en exploitation relève du [protocole de trace](trace-reprise.md).

## Conserver le premier témoin hors du banc

Avant toute recette autorisée, vérifier le propriétaire, le mandat et la révision, l’identité de tentative neuve, la portée de l’isolement et le sort des effets antérieurs. Si une tentative antérieure est incertaine, rapprocher le fil et le récepteur sans rejouer. Un réveil, une commande déjà transmise ou une fenêtre visible ne prouvent aucun début de travail.

1. L’observateur extérieur relie l’identifiant du fil constaté sur le parcours public, le tour, la tâche et la révision, la tentative, l’empreinte de l’entrée et la première action inachevée à la chaîne client, serveur et commande de la génération initiale. Conserver les identités de processus avec leur génération et l’ordre des événements. Exclure les secrets.
2. Sur le support de preuve autorisé, hors du profil jetable, conserver ce témoin sans écraser un précédent. Synchroniser fichier et dossier, puis rouvrir et comparer les octets et les identifiants. Le conducteur doit obtenir l’accusé de cette relecture pour la même tentative **avant** une fermeture contrôlée. Un simple message écrit en sortie standard ne suffit pas. Si cet échange manque, ne pas programmer de fermeture. En observation naturelle, ne jamais provoquer l’incident.
3. Le coordinateur rapproche le témoin avec le mandat. Il peut lier sa référence et la fiche du responsable concerné parmi les [fiches associées](attente.md#fiches-associées). La détection d’une modification impose la relecture. Elle n’authentifie pas les pièces.
4. Si le banc disparaît, vérifier les derniers événements encore disponibles et l’état du récepteur. Distinguer « interruption avant premier témoin », « commande commencée », « reprise automatique » et « reçu visible ». Conserver l’incertitude si la fin du processus et un signal de travail sont simultanés. Si le fil initial est introuvable, ne pas créer un doublon.

Ces conditions décrivent la recette à réaliser. Le script de comparaison et le rappel ne ferment ni ne redémarrent un client. Ils ne prouvent pas la durabilité du témoin ni l’indépendance du lecteur.

## Pilote extérieur

Le module [desktop_driver.py](../scripts/desktop_driver.py) fournit `capture(fd, assignment=..., observe=..., reread=..., still_open=...)`. Appeler cette fonction uniquement sur une tentative distincte déjà admise. Le descripteur désigne le dossier privé extérieur décrit ci-dessous. Le mandat vérifié fixe exactement `task`, `revision`, `attempt`, `step`, `thread`, `turn`, `profile` et `input_sha256`.

Deux lecteurs sans argument, distincts et de confiance, fournissent chacun les paramètres de `publish`, sans reprendre l’objet ou l’accusé de l’autre. Le premier précède la publication. Le second suit la synchronisation. `still_open()` doit rendre le booléen vrai pendant l’observation, jusqu’au dernier contrôle après relecture. Le pilote conserve le fichier ouvert pendant la comparaison des identités et des octets. L’accusé retourné ne concerne que le premier témoin. En cas d’exception conserver le fichier, même partiel, et rapprocher la tentative sans la réémettre.

Les [cas synthétiques](../scripts/test_desktop_driver.py) ne vérifient ni l’indépendance réelle des lecteurs, ni l’authentification, ni un événement après le dernier contrôle. Aucun processus n’est lancé, arrêté ou autorisé par cette fonction.

**EN** · Supply a pinned assignment, private external directory FD, two independently trusted readers and a live unfinished-step check. An exception withholds the acknowledgement and requires reconciliation. Fixture coverage cannot establish actual reader independence, a lifecycle transition or authenticated recovery.

## Publication et relecture par le conducteur

Le module [desktop_witness.py](../scripts/desktop_witness.py) fournit les contrôles suivants au pilote extérieur. Il ne lance pas Desktop. Le pilote doit avoir vérifié le support, l’espace, l’isolation, le mandat et l’absence de tentative concurrente. Il ouvre un dossier privé neuf hors du profil, le synchronise dans son parent et garde son descripteur pendant tout le protocole. Le laboratoire ne doit pas pouvoir y écrire.

1. L’observateur appelle `publish(fd, **observation)`. Les champs sont `task`, `revision`, `first` (première génération décrite plus bas), `attempt` (référence unique attribuée), `step` (étape inachevée), `domain` (SHA-256 du domaine de démarrage et d’espace de PID observé), `ticks` (naissances Linux dans l’ordre de `first.ancestry`). Ne jamais y inscrire de secret. Le fichier privé `desktop-first.json` est créé une seule fois, synchronisé avec son dossier, rouvert puis comparé octet par octet. Toute exception interdit d’en déduire un accusé. Préserver tout fichier partiel.
2. Le pilote reçoit l’accusé par le canal attribué et appelle `confirm(fd, ack, **observation_fraîche)` avec les identités qu’il vient de vérifier indépendamment, sans les déduire de l’accusé. La fonction renvoie le SHA-256 seulement après une nouvelle lecture. Une exception, la perte du canal ou un ordre douteux impose la suspension de la fermeture et la réconciliation. Aucun de ces appels ne confère un droit d'interruption.
3. Pour chaque nouvelle remise, la revue ajoute dans `trace.checkpoint` les cinq champs de l’accusé (`attempt`, `step`, `domain`, `ticks`, `sha256`) et `directory`, chemin absolu canonique du dossier d’origine privé. Le vérificateur de remise ouvre ce dossier sans suivre de lien, reconstruit les octets à partir de la première génération et les compare à l’original. Il vérifie également les sources liées après cette lecture. Une pièce manquante ou une modification impose de réexaminer l’original avant toute nouvelle remise. Les anciennes traces restent lisibles. Un contrôle de structure ou un hook seul ne valide pas cette livraison.

La preuve de l’antériorité du témoin à la fermeture exige toujours le journal ordonné du pilote et une revue indépendante. Le module ne garantit ni l’identité du producteur, ni la séparation des comptes, ni la stabilité d’une source après la dernière lecture. Le banc de décembre arrêté avant capture n’a fourni aucun premier témoin récupérable. Ne pas en reconstituer un à partir de la suite.

**EN** · The external observer creates and syncs a unique first-step record. Before any separately authorized closure the driver must match the reply to fresh observations and reopen the same private file. New authenticated handoffs require the original, matching generation and unchanged linked sources. Historical traces remain readable. A structurally consistent file proves neither real client activity nor event order.

## Rapprocher les pièces

Le conducteur produit un journal JSONL continu. Le premier événement controller contient fresh, profile (périphérique et inode), binaries (chemins et SHA-256), ns (pid, net, ipc, mnt, user). Pour chaque génération, contrôler isolated, started, visible (fenêtre liée au processus et serveur identifié), checkpoint puis exited et reaped. En seconde génération receipt remplace checkpoint. Le dernier événement est complete. Les temps monotones sont en nanosecondes. Vérifier indépendamment la provenance des pièces, l’absence de travail concurrent et les mesures de confinement. Les identifiants de namespaces recyclés donnent une trace insuffisante. Un PID local peut se répéter.

Utiliser le reçu JSON de l’observateur et les valeurs attendues prises dans le mandat, le résultat source vérifié et les fichiers installés. Ne pas les déduire du journal à contrôler.

```sh
python3 -IB scripts/desktop_restart.py --trace "$TRACE" --receipt "$RECEIPT" \
  --task "$TASK" --revision "$REV" --step "$STEP" --recipe "$RECIPE" \
  --sha256 "$INPUT_SHA256" --desktop "$CLIENT_SHA256" --server "$SERVER_SHA256" --assets "$ASAR_SHA256"
```

Le contrôle lit uniquement les fichiers indiqués. Le code 2 signale un refus avant remise. Conserver les originaux et examiner la cause. Une absence de reçu ne justifie aucun rejeu. Le code 0 confirme la cohérence de la trace et du reçu de fixture-observer. Il ne garantit ni l’authenticité du journal ni une absence de double effet hors du banc.

## Lever la réserve sur le fil

Retrouver dans le parcours public du client isolé le même fil et la même révision, le travail resté ouvert, le déclencheur du nouveau tour sans message humain ni Stop, sa première action utile et un reçu unique visible chez le demandeur. Sans ces témoins, conserver native_thread=unverified. Ne jamais copier le profil de travail pour faciliter cet essai.

## Exiger la preuve graphique

Appliquer ce contrôle lorsque le mandat porte sur la reprise automatique dans une **fenêtre authentifiée**. Avant l’essai, ajouter `"proof":"authenticated_desktop"` au résultat concerné dans le bloc indépendant [reprise-criteria](controle.md#lier-les-résultats-attendus). Relier ce bloc avec `bind-criteria`. Conserver cette protection sur les révisions suivantes. Le nom de tâche reste protégé même après retrait. Le retrait explicite de la décision permet de retirer la ligne du document. La rupture du lien, une modification du fichier ou l’absence de source imposent un rapprochement.

- Pour une attente externe exacte, `pending --next` indique `verify_authenticated_desktop`. Le code 0 de `--require-wait` concerne seulement la légitimité de l’attente. Les hooks rappellent les vérifications, sans diffuser les données privées ni provoquer de redémarrage.
- Vérifier le client, le serveur **de la fenêtre**, la commande et leur chaîne de parenté dans chaque génération. Conserver les identifiants avec un temps de démarrage comparable. Une liste des descendants instantanée peut omettre des auxiliaires réattribués au système. Contrôler tout le groupe isolé avant la seconde ouverture. Vérifier le même fil par une source indépendante du marqueur de la commande.
- Observer d’abord la reprise sans aucune entrée. Un lien ouvert, un message de poursuite, un Stop ou un changement de fil impose de qualifier séparément le mécanisme observé. Une trace lacunaire garde le critère ouvert. Authentification interactive dans un profil de test distinct uniquement. Exclure sessions, secrets et cookies des preuves.
- Une fois les originaux revus indépendamment, conserver la référence du message visible unique dans `receipt`, passer le critère en `delivered` à N+1, joindre `trace` puis relier le bloc avec le précédent condensat vérifié. La décision du registre reste à N jusqu’à `handoff` de la tâche à N avec ce reçu exact. Vérifier le retour à N+1 avant de retirer l’action du plan. `record` ne peut pas déclarer cette livraison. Un échec conserve la décision et n’autorise aucun rejeu.

### Forme de la trace relue

Le champ `trace` est une synthèse privative des observations du relecteur. Les références et les empreintes des originaux doivent être contrôlées indépendamment. Le script vérifie la cohérence structurelle. Il ne consulte aucun compte, ne valide aucune signature et ne constate pas lui-même l’affichage. La revue et le message visible sont deux références distinctes.

| Champs | Valeur exigée |
| --- | --- |
| `task`, `revision`, `thread`, `before`, `after` | Identifiant du lot, N, fil de laboratoire observé, tour interrompu, tour repris distinct |
| `input_sha256`, `archive_sha256`, `review` | Empreintes en minuscules de l’entrée et de l’archive vérifiée, référence de revue indépendante |
| `first`, `second` | Deux générations décrites ci-dessous |
| `messages`, `visible` | Liste du seul identifiant de reçu et booléen vrai |
| `previous_group_empty`, `complete_trace`, `source`, `human`, `stop` | Groupe éteint et trace complète attestés, origine `automatic`, aucune relance humaine ni Stop, deux booléens faux |

Chaque génération contient les PID positifs `client`, `server`, `worker` et la chaîne `ancestry` allant de la commande au client via le serveur, sans cycle. Ajouter `start` croissant, `authenticated` vrai, `profile` sous forme de référence non sensible identique, le même `thread`, la même `input_sha256` et `turn` égal au tour de la génération. Utiliser uniquement des observations attestées. Le [test synthétique](../scripts/test_authenticated.py) précise la forme et les refus.

**EN** · Pin the authenticated Desktop outcome separately. Observe both command-to-server-to-window chains, complete shutdown, the same authenticated profile, thread and input, a distinct automatic turn without Stop or a human prompt and exactly one visible message. Review the original evidence independently before binding the delivery at N+1 and handing back revision N. Structural checks cannot prove the evidence authentic. Unrelated work remains available.
