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

### Capture extérieure en une invocation / One-shot external capture

[Entrée Python](../scripts/desktop_capture.py) · [exemple exécuté sur canaux synthétiques](../scripts/test_desktop_capture.py).

Recette relative à la racine du dépôt Swarm / Recipe path relative to the Swarm repository root: `tools/verification/recipes/pq01-desktop-capture.json`.

Dans la skill utilisateur installée, le lanceur de confiance transmet cinq descripteurs ouverts, distincts et supérieurs à 2, par exemple avec `pass_fds` dans Python. Les variables de la commande représentent leurs numéros. Le lanceur conserve les dossiers ouverts jusqu’à la vérification de la réponse.

```sh
python3 -IB "$HOME/.codex/skills/reprise-mandat/scripts/desktop_capture.py" \
  "$volume_fd" "$directory_fd" "$observe_fd" "$reread_fd" "$state_fd"
```

1. Le lanceur vérifie préalablement le mandat, la tentative unique, le montage et sa politique. Pour cette recette, SWARM2 doit être le volume ext4 accessible en écriture d’UUID `569185ea-9043-4407-a987-83c4bb83ac22`, avec au moins 10 Gio libres sur l’hôte et le volume. Il ouvre un dossier du volume et le dossier privé neuf de cette tentative hors profil, inaccessible au laboratoire, puis synchronise le parent. Il fournit sur stdin un objet JSON UTF-8 suivi de EOF avec exactement `assignment` (les huit champs du mandat ci-dessus), `directory` (chemin absolu canonique), `reserve_bytes` (entier positif issu de la politique, au moins 10737418240 ici). Le pilote vérifie le périphérique, le dossier et la réserve. Le lanceur reste responsable de l’identité du montage et de l’isolement.
2. Les trois derniers descripteurs sont des connexions Unix `SOCK_SEQPACKET` privées et dédiées à `observe`, `reread` et `state`. Chaque requête porte seulement `role` et un `nonce` aléatoire neuf. Sur réception, le lecteur mesure à nouveau la tâche et répond en un paquet JSON UTF-8 de 65 536 octets maximum, limite du tampon de réception. Il reprend ces deux champs et ajoute uniquement `unfinished` (booléen observé) et `observation` (les sept arguments de `publish` hors descripteur, voir ci-dessous). Chaque lecteur doit fournir ses propres valeurs. Un nonce lie la réponse à la demande mais ne prouve ni l’authentification ni l’indépendance des producteurs.
3. Le canal d’état confirme la même étape inachevée avec la même génération avant et après chaque lecture et après confirmation. Les pairs restent ouverts pendant la capture. Toute perte d’observation, fermeture de la tentative ou expiration du mandat impose au lanceur de fermer le canal d’état, même pendant une lecture silencieuse. Sans notification ni réponse, le pilote peut rester en attente. Aucun délai arbitraire, aucun contrôle du client. L’état après le dernier contrôle reste inconnu.
4. Sortie 0 et une seule ligne JSON contenant les cinq champs de l’accusé après confirmation. Sur refus, sortie 1 et diagnostic sans contenu privé sur stderr. Un accusé incomplet ou perdu, une contradiction ou une erreur impose de conserver le dossier et de rapprocher le fichier avec le mandat sans retransmettre. Même en changeant de dossier, ne jamais répéter une tentative incertaine. Le lanceur vérifie l’accusé et l’ordre des événements avant toute décision distincte sur la fermeture.

**EN** · The trusted launcher admits one attempt, verifies mount identity, isolation and policy, syncs the private directory’s parent and holds both directory descriptors through acknowledgement. For this recipe require the writable SWARM2 ext4 UUID above and at least 10 GiB free on host and output. Pass the five inherited FDs in command order. Send UTF-8 JSON on stdin then EOF with exactly `assignment` (task, revision, attempt, step, thread, turn, profile, input_sha256), canonical absolute `directory` and positive policy `reserve_bytes`. The driver checks device, directory and available bytes.

Use distinct private Unix `SOCK_SEQPACKET` channels for initial observation, independent post-publication reread and unfinished state. Each peer must sample afresh upon receiving `role` and `nonce`. Echo both with only boolean `unfinished` and `observation` (all seven publish arguments excluding the FD) in one UTF-8 JSON packet fitting the 65,536-byte receive buffer. Every response must attest the same authenticated unfinished generation. Keep peers connected and close the state channel on exit, loss of observation or expiry, including during silent reads. Otherwise waiting can be indefinite. A challenge cannot establish peer independence or authenticate a real session.

Exit 0 produces one confirmed JSON acknowledgement. Refusal exits 1 with a safe stderr diagnostic. On any failure or lost reply retain and reconcile the original without retry, even in another folder. Check the reply and event order independently. This command never authorizes or controls shutdown and cannot attest events after its final check.

Le même chemin sous `$HOME/.claude/skills` convient si la cible commune est vérifiée. Le dossier du volume et le dossier de tentative doivent être deux répertoires différents, même après duplication ou réouverture. Si le tube de réponse disparaît après publication, conserver le témoin et rapprocher son empreinte avant toute suite.

**EN** · Run the command above from any directory using the installed user skill. The equivalent Claude Code path under `$HOME/.claude/skills` requires the same verified installation. Pass five distinct descriptors above 2. Volume and attempt must identify different directories even after duplication or reopening. A lost reply pipe leaves the original for reconciliation.

#### Raccord des lecteurs / Reader integration

Pour chaque canal dédié, le lanceur de confiance reçoit le paquet complet, refuse toute troncature et transmet `reader_reply(packet, role, sample)` du module `desktop_capture`. Il émet les octets retournés en un seul paquet et ferme le canal sur toute erreur. Chaque appel à `sample()` après le défi doit fournir indépendamment le tuple suivant.

- `observation` complète issue du laboratoire admis. Le fil, le tour, le profil authentifié et les générations de processus doivent être attestés. Une chaîne de PID ne prouve aucune authentification.
- `unfinished` constaté pour cette tentative et cette étape. Contrôler l’activité de la commande et l’absence de fin ou de reçu contradictoire. Un tour actif seul ne suffit pas.
- `public_page` issue d’une lecture fraîche du dernier tour du fil attribué (`read_thread`, une seule entrée dans `turns`). Le contrôle porte sur l’identité du fil et du tour, son état en cours, sans fin ni erreur.
- `checkpoint` du travail observé, objet à quatre champs `task`, `revision`, `thread`, `input` (SHA-256). Il ne porte pas la preuve du profil ou de l’étape. Après publication, obtenir une seconde mesure indépendante hors du dossier de preuve. Ne jamais dériver une mesure de la précédente.

**EN** · On each dedicated channel reject truncated requests, call `desktop_capture.reader_reply(packet, role, sample)`, send its bytes in one packet or close on any error. After each challenge, the trusted sampler must independently return the full authenticated observation, actual unfinished status for this attempt and step, a fresh single latest turn page from `read_thread`, and the work checkpoint with task, revision, thread and input digest. The adapter checks consistency only. A live turn or PID chain cannot establish authentication or unfinished work. Re-observe independently after publication, never from the saved evidence. The adapter neither accesses a client nor supplies the missing live readers.

#### Service Linux des lecteurs / Linux reader service

[Source du service](../scripts/desktop_reader.py) · [cas ciblés](../scripts/test_desktop_reader.py). Préparation en source uniquement. L’installation précédente ne contient pas ce service.

Depuis le répertoire `scripts` de la version examinée, le lanceur admis appelle cette entrée Python dans un contexte indépendant par rôle. Il conserve les trois descripteurs de fichiers ouverts pendant tout l’échange. Chaque service prend possession de deux sockets Unix privées `SOCK_SEQPACKET` distinctes. Le premier pair communique avec le pilote existant, le second avec un observateur authentifié distinct. Ne transmettre aucun secret, texte de conversation ou argument de commande.

```python
from desktop_reader import serve

serve(peer, observer, role, binding=binding, work_fd=work_fd,
      checkpoint_fd=checkpoint_fd, executable_fd=executable_fd)
```

Le lanceur vérifie indépendamment la correspondance de la tentative, de l’étape, de la commande publique et du travailleur avant de fournir les entrées suivantes.

| Entrée / Input | Contrat FR / EN |
|---|---|
| `role` | `observe` avant publication, `reread` après synchronisation, `state` à chaque contrôle. / Initial read, independent post-sync read or repeated state check. |
| `work_fd`, `checkpoint_fd`, `executable_fd` | Dossier de travail dédié et stable, point de reprise original ouvert en lecture seule sans lien symbolique, exécutable attendu du travailleur. / Dedicated stable work directory, original read-only no-follow checkpoint and expected worker executable. |
| `binding.observation` | Les sept arguments de publication déjà attribués, dont la génération initiale attestée. / Seven pinned publication arguments including the independently attested initial generation. |
| `binding.checkpoint`, `binding.terminal` | Nom simple du point de reprise et liste exhaustive non vide des noms de fin ou de reçu dans ce dossier. / Single checkpoint basename and exhaustive nonempty list of completion or receipt basenames in that directory. |
| `binding.ctime_ns`, `binding.work_ctime_ns` | `st_ctime_ns` du fichier et du dossier après création et fermeture en écriture. / File and directory change times pinned after the writer closes. |
| `binding.command_id`, `binding.command_sha256` | Identifiant public de l’événement et SHA-256 hexadécimal minuscule de la commande publique complète autorisée, UTF-8 exact. / Event ID and lowercase SHA-256 of the approved complete public command in exact UTF-8. |

`binding` est un dictionnaire. Utiliser uniquement des PID et naissances visibles et vérifiables dans le même espace que le lecteur Linux, avec le domaine de `wait_watch.domain()`. Les PID internes de l’ancien banc ne conviennent pas directement. Le service vérifie le propriétaire, la filiation, l’exécutable et le dossier courant, sans lire les arguments ou l’environnement. Un interpréteur partagé ne désigne pas le script. Le lien commande–travailleur doit être établi indépendamment à l’admission.

Pour chaque défi valide, l’observateur reçoit uniquement `role` et `nonce`. Il doit mesurer à nouveau puis répondre en un seul paquet JSON UTF-8 de 65 536 octets maximum, avec exactement ces deux champs repris, `observation` et `page`. Aucun booléen d’activité fourni par le pair. Le service transmet la réponse au pilote via `reader_reply` seulement après rapprochement.

- `page` est la projection minimale du dernier tour complet de `read_thread` sur le fil attribué. Conserver `thread.id`, un seul élément dans `turns`, ses champs `id`, `status`, `error`, `completedAt`, `nextItemCursor` et les `items` ordonnés avec identifiants uniques et types. Exiger un tour `inProgress` sans erreur, fin ni page manquante.
- Le dernier élément doit être le `commandExecution` attendu, `inProgress`, avec `exitCode` et `durationMs` nuls. Pour chaque commande, exiger `commandTruncated` faux et remplacer localement le texte par `command_sha256`. Ce dernier champ est produit par l’observateur. Il ne fait pas partie de la réponse brute. Une autre occurrence de la même commande ou une observation incomplète bloque la capture. La disponibilité réelle de cette projection pendant l’action reste à démontrer.
- Le service rouvre le point de reprise avant et après la mesure puis avant la réponse. Il vérifie son identité, ses quatre champs, l’absence des marqueurs terminaux et la stabilité du dossier. Une modification étrangère dans ce dossier impose aussi un refus. Les dates de changement ne prouvent pas un historique exhaustif.
- Toute perte de source, de processus surveillé ou de réponse impose la fermeture du canal et le rapprochement du témoin sans répétition. Le lanceur intercepte les exceptions et ne journalise que leur catégorie, jamais leur contenu. Un pair silencieux toujours connecté peut bloquer si aucun autre événement ne survient. Le propriétaire du canal doit le fermer en cas de perte d’observation ou d’expiration. Aucun arrêt ni redémarrage du client.

**EN** · Source preparation only. From the reviewed scripts directory use the Python call above once per independent role. The caller pins the mapping from attempt and step to public command and worker, keeps the three file descriptors open and transfers two dedicated Unix sequenced-packet sockets per role. Supply a dictionary for `binding`. Use the reader’s own Linux PID namespace, birth ticks and `wait_watch.domain()`, never historical lab PIDs. An interpreter alone does not identify a script.

On each challenge the distinct authenticated observer must sample afresh and return only the echoed role and nonce, observation and page in one UTF-8 JSON packet up to 65,536 bytes. Never send text, arguments, credentials or an activity flag. Project the latest complete public turn using the fields above. Include every item ID and type in order. Replace each complete command text with its digest locally. The final item must be the unique matching running command without exit or duration. Live availability of that projection remains unverified. Authentication and independent rereading cannot be inferred from this protocol.

The service checks the pinned process tree and reopens the checkpoint around the observation and before replying. Any terminal entry or directory change invalidates this dedicated scope. Metadata is not a complete event history. Process exit, socket loss or inconsistent data disconnects the reader. Log only the exception category. The owner must close a silent peer on observation loss or expiry. Preserve and reconcile any previous publication without retry. Nothing here stops, launches or authenticates a client.

#### Projection du dernier tour / Latest-turn projection

Entrée réservée à l’observateur habilité, sur le pair opposé à `observer`. Le lanceur fournit un canal et des sources distinctes par rôle. Il doit avoir vérifié l’hôte, le mandat et l’empreinte de la commande **avant** de consulter la réponse à vérifier.

```python
from desktop_reader import serve_observer

serve_observer(channel, role, host_id=host_id, binding=binding,
               read_thread=read_thread, observe=observe)
```

- `read_thread(**request)` est un pont de confiance à fournir par l’hôte. Après chaque défi, il appelle réellement l’interface publique et retourne son texte JSON brut, sans le consigner ni le mettre en cache. `observe()` atteste séparément la génération authentifiée actuelle. Le module ne fournit aucun transport vers le client et ne peut pas établir qu’un pont a effectué une nouvelle lecture.
- `observer_reply` construit la requête sans curseur entrant sur l’hôte et le fil attribués. Elle demande le dernier tour, les événements sans sorties, et les maxima publics de 100 éléments et 20 000 caractères. Le schéma v1 doit indiquer `newest_first`, une limite de tour égale à 1 et une pagination cohérente. Un `page.nextCursor` vers des tours antérieurs est compatible avec un tour complet. Tout `nextItemCursor` non nul impose un refus. Les valeurs aux plafonds sont refusées par prudence en l’absence de preuve de complétude supplémentaire.
- Les données publiques observées omettent parfois `nextItemCursor` et `commandTruncated`. Le service ne produit les valeurs normalisées `null` et `false` qu’après les contrôles de forme, d’identité, d’ordre, de taille, d’état et d’empreinte. Une commande tronquée, un indicateur ambigu, un doublon de clé JSON, un préfixe sans indicateur ou une identité contradictoire ne doivent jamais suffire. Les tests reproduisent les formes de page et de troncature avec des données synthétiques. Le statut de commande en cours sur une vraie tentative reste à vérifier.
- Seule la projection minimale quitte l’observateur. Aucun texte de commande, aperçu, chemin courant ou curseur historique n’est renvoyé. Sur erreur, conserver uniquement la phase du diagnostic. Une fermeture isolée du pilote entre deux échanges peut terminer le lecteur. Une disparition simultanée de la source dans le même relevé ou une coupure pendant une réponse impose un refus. Une fermeture propre ne prouve aucune livraison.

**EN** · Only the independently authorized observer may run the entry above. The host supplies a private endpoint per role, a fresh public `read_thread(**request)` bridge returning raw JSON text and a separate authenticated generation sampler. No profile access, logging of raw data or cached response. The host must pin the expected command digest before reading. The module cannot prove the bridge actually performed a fresh read.

Each challenge requests the latest turn without incoming cursors or outputs. Require schema v1, newest first, one turn and consistent pagination. A cursor to older turns differs from an item cursor. Refuse incomplete items and ambiguous boundaries at the public limits of 100 items or 20,000 characters. Omitted item-cursor and truncation fields can be normalized only with corroborating identity, shape, length, order, state and exact command digest. Reject duplicate keys, marked truncation and unmarked prefixes. Return no command text, preview, working directory or older-turn cursor. The live running-command shape remains unverified. Only isolated idle driver EOF can end a reader normally. Concurrent source loss in the same event batch or mid-response disconnect fails closed. EOF never constitutes a receipt.

#### Pont sur descripteurs hérités / Inherited descriptor bridge

Depuis la racine de la skill, le lanceur habilité fournit à chaque processus
une entrée standard privée JSON UTF-8 suivie d’EOF. Il passe les numéros de
descripteurs ouverts, distincts et supérieurs à 2. Il ferme les doubles après
transmission. Les deux commandes décrivent des processus concurrents par rôle.

```sh
python3 -IB scripts/desktop_bridge.py observer "$ROLE" "$CHANNEL" "$PUBLIC" "$GENERATION"
python3 -IB scripts/desktop_bridge.py reader "$ROLE" "$PILOT" "$OBSERVER" "$WORK" "$CHECKPOINT" "$EXECUTABLE"
```

- `ROLE` vaut `observe`, `reread` ou `state`. Le lecteur reçoit uniquement
  `{"binding":…}` selon le contrat Linux ci-dessus. Il dessert le pilote et
  conserve les trois objets locaux. `OBSERVER` et `CHANNEL` sont les extrémités
  opposées d’une même paire. L’observateur reçoit `{"binding":…,"host_id":…}`.
  Les sockets Unix connectées bloquantes `SOCK_SEQPACKET` sont privées et dédiées.
  Garder les sources ouvertes jusqu’à la déconnexion du lecteur. Le contrôleur
  doit fermer en cas de perte, d’expiration ou d’annulation, même si un pair se tait.
- [desktop_bridge.py](../scripts/desktop_bridge.py) envoie au contrôleur un
  paquet JSON UTF-8 par demande. Le format v1 proposé pour les deux voies est
  `{version:1,id,role,nonce,method,params}` (noms de champs). Chaque `id` est
  neuf, 32 octets aléatoires en hexadécimal. Renvoyer exactement
  `{id,request_sha256,result}` où le condensat hexadécimal minuscule porte sur
  les octets reçus sans réencodage. La limite technique du tampon par paquet
  est de 65 536 octets, enveloppe et échappements inclus. Refuser tout excès.
- Sur `PUBLIC`, `method=read_thread` transmet les paramètres publics ci-dessus.
  Le contrôleur doit faire une lecture fraîche et rendre dans `result` le texte
  JSON brut unique d’une réponse réussie. Ne transmettre ni enveloppe MCP,
  ni erreur, ni contenu privé dans les journaux. Le texte reste dans le périmètre
  habilité. Avec `inProgress`, exiger explicitement `exitCode` et `durationMs`
  nuls sur la commande, `completedAt` et `error` nuls sur le tour. Ne jamais
  compléter les clés manquantes. La forme réelle d’une commande active reste à établir.
- Après projection seulement, sur `GENERATION`, `method=observe` reçoit
  `params={hostId,threadId,turnId,commandId,read_id}` avec l’identifiant de
  la lecture précédente et le même défi. Renvoyer l’objet `observation`
  fraîchement mesuré par une source authentifiée indépendante. Le contrôleur
  doit lier le canal à la tentative admise. Ni l’écho ni le condensat ne prouvent
  la fraîcheur, les droits ou l’indépendance.
- Refus du fournisseur par fermeture ou réponse d’erreur sans données sensibles.
  Canal absent, réponse décalée, troncature ou contradiction entraînent une fermeture
  sans répétition et un diagnostic générique sur stderr (code 1). Aucun résultat
  sur stdout. Le code 0 après déconnexion normale ne confirme aucune publication.
  Le [test source](../scripts/test_desktop_bridge.py) utilise le consommateur
  de capture et des fournisseurs simulés. Le contrôleur réel reste à raccorder.

**EN** · Run the two commands concurrently per role from the skill root.
Supply private UTF-8 JSON on stdin through EOF, binding only for the reader,
binding and host_id for the observer. Pass distinct inherited FDs above 2,
including the three local objects described above. Use dedicated connected
blocking Unix sequenced packet pairs, with OBSERVER opposite CHANNEL. Close
duplicate handles. Keep providers open until reader disconnect and cancel by
closing channels on loss or expiry. The proposed v1 field lists above apply
to both private providers. Echo each fresh 32-byte hex ID and lowercase SHA-256
of the exact request bytes. The entire encoded packet must fit 65,536 bytes.

PUBLIC must perform a fresh public read and return only the successful raw JSON
text as result. Never log the payload. Require explicit null command exitCode
and durationMs and turn completedAt and error even with inProgress. Never fill
missing fields. After projection GENERATION must independently measure the
authenticated observation for the admitted attempt, same challenge and read_id.
Correlation cannot prove freshness or identity. Close or return a safe error
on refusal. Missing channels, inconsistent or truncated responses fail closed
without retry (generic stderr, exit 1). No stdout. Normal exit is no receipt.
The source regression uses simulated providers with the capture consumer.
Actual controller integration and the live running-command shape remain open.

#### Capture intégrée sur Linux / Integrated Linux capture

[Lanceur source](../scripts/desktop_pipeline.py) · [régression à exécuter sous garde](../scripts/test_desktop_pipeline.py).
Depuis la racine de la skill, pour une seule tentative déjà admise, le contrôleur
transmet douze descripteurs ouverts, distincts et supérieurs à 2 dans cet ordre.

```sh
python3 -IB scripts/desktop_pipeline.py \
  "$VOLUME" "$DIRECTORY" "$WORK" "$CHECKPOINT" "$EXECUTABLE" "$CONTROL" \
  "$OBSERVE_PUBLIC" "$OBSERVE_GENERATION" "$REREAD_PUBLIC" "$REREAD_GENERATION" \
  "$STATE_PUBLIC" "$STATE_GENERATION"
```

1. Épingler le volume et le dossier privé vide hors profil selon la règle
   SWARM2 ci-dessus, puis les trois objets du lecteur Linux. Garder les objets
   jusqu’au rapprochement. Le contrôleur vérifie le montage, la réserve et
   l’isolement pendant toute la tentative. Le lanceur impose au moins 10 Gio
   sur l’hôte et le volume, conserve la garde et la transmet à chaque enfant.
2. Fournir sept connexions privées bloquantes Unix `SOCK_SEQPACKET`. Fermer
   les doubles inutiles. Le destinataire unique envoie sur `CONTROL` un paquet
   JSON UTF-8 de 65 536 octets maximum contenant exactement `admission` (objet
   du pilote), `binding` (objet du lecteur) et `host_id` (hôte non vide).
   Avant de lancer les enfants, comparer exactement les types et valeurs de
   `task`, `revision`, `attempt`, `step` de `binding.observation` et de
   `thread`, `turn`, `profile`, `input_sha256` de son champ `first` aux huit
   clés de `admission.assignment`. Un booléen ne vaut jamais une révision.
   Une concordance ne confère aucun droit.
3. Le lanceur démarre un observateur et un lecteur du pont par rôle. Chaque
   observateur reçoit ses deux sources indépendantes du protocole v1. Seuls
   les lecteurs reçoivent les trois objets locaux. Aucun enfant ne reçoit
   `CONTROL` ou le descripteur du dossier de publication. Le pilote conserve
   ses contrôles tardifs. Il interroge successivement `state`, `observe`,
   `state`, publie une fois, puis interroge `state`, `reread`, `state`,
   confirme et interroge encore `state`.
4. Garder `CONTROL` ouvert dans les deux sens sans autre envoi. À perte de
   source ou expiration, fermer le canal pour annuler. Le lanceur surveille
   cette fermeture pendant les échanges et coupe les trois connexions du
   pilote. Il ferme les connexions locales avant d’attendre les enfants.
   Aucun délai implicite. Une source silencieuse exige l’annulation externe.
   Une coupure concurrente ne garantit pas l’absence d’écriture.
5. Après confirmation, sortie normale des six enfants et nouveau contrôle de
   stockage, un seul paquet JSON d’accusé peut revenir sur `CONTROL`. Aucun
   accusé sur stdout. Exiger aussi la sortie 0 et la vérification indépendante
   de l’original. Refus ou incertitude donnent un diagnostic générique et une
   sortie 1. Sur perte du retour, conserver même un fichier partiel, rapprocher
   l’identité et les octets sans recréer l’accusé ni republier ailleurs.

**EN** · Use the command above once per independently admitted attempt.
Pass twelve distinct inherited FDs above 2 in the shown order. Hold the
verified SWARM2 volume, empty private evidence directory and three pinned
reader objects through reconciliation. The controller owns mount identity,
isolation and continuous storage supervision. The launcher checks at least
10 GiB free on host and volume and passes the volume guard to all children.

Use seven connected private blocking Unix sequenced packet sockets. Close
unused duplicates. The sole recipient sends one UTF-8 JSON packet up to 65,536
bytes on CONTROL with exactly admission, binding and nonblank host_id. Before
spawning, require the exact eight assignment keys, types and values listed
above from the validated observation and first generation. A boolean revision
fails. Matching inputs grant no authority. Each role gets its own bridge reader
and observer with separate v1 PUBLIC and GENERATION providers. Only readers
inherit the three local objects. No child gets CONTROL or the evidence folder
FD. The capture driver retains its later checks and sole publication path.

Keep CONTROL open in both directions without further input. Close it on
expiry or loss to cancel even silent exchanges. The launcher shuts down pilot
links on cancellation and closes local links before waiting for children.
There is no internal deadline. After confirmation, six clean exits and a final
storage check, expect one JSON acknowledgement on CONTROL, no stdout, exit 0
and independent verification. Refusal or uncertainty yields generic stderr
and exit 1. Cancellation can race publication. Preserve partial files and
reconcile original identity and bytes on lost replies. Never regenerate a
receipt or repeat publication. The regression uses simulated providers.
The authorized Desktop controller still has to supply fresh public reads and
independently authenticated measurements for all three roles.

#### Réception par l’hôte / Host receipt

[API Linux](../scripts/desktop_controller.py) · [cas de régression](../scripts/test_desktop_pipeline.py).
L’hôte habilité importe le module depuis le dossier de scripts de confiance.
Exemple de correspondance pour la recette Swarm, avec des objets déjà admis.

```python
from pathlib import Path
from desktop_controller import Storage, capture, Unconfirmed

mount = Path("/run/media/fpizzi/SWARM2")
policy = Storage(mount=mount, uuid="569185ea-9043-4407-a987-83c4bb83ac22",
                 temporary_root=mount / "tmp", temporary=private_tmp,
                 evidence_root=mount / "swarm-evidence", reserve_bytes=10 << 30)
ack = capture(objects=(volume, folder, work, checkpoint, program),
              providers=(observe_public, observe_generation,
                         reread_public, reread_generation,
                         state_public, state_generation),
              cancel_fd=cancel_fd, storage=policy, admission=admission,
              binding=binding, host_id=host_id, observe=independent_read)
```

- L’hôte épingle l’identité de l’hôte Desktop, les droits, la tentative, les
  fournisseurs et l’affectation indépendamment. Il prête cinq FD et un FD
  d’annulation distinct, tous supérieurs à 2. Il en transfère six autres sous
  forme de sockets dans un tuple, consommées même sur refus. Aucun double
  conservé côté appelant. Maintenir ouverts les objets prêtés jusqu’au
  rapprochement. L’hôte fournit les chemins absolus canoniques et la réserve
  effective, identique dans `admission`, au moins 10 Gio sur les deux volumes.
- Le volume est la racine du montage ext4 rw. Vérifier UUID, périphérique,
  numéro de montage Linux et identité des dossiers. Créer sous les deux racines
  distinctes un temporaire privé neuf `private_tmp` et un dossier privé vide
  d’observation hors profil. L’hôte surveille les réserves, l’isolement et les
  changements de support. Fixer `TMPDIR`, `TMP`, `TEMP` au temporaire admis.
  Le contrôleur les fixe aussi pour le pilote et ses enfants, sans repli.
  Les captures du banc restent sous la racine de preuves. Leur présence dans
  un dossier privé ne qualifie ni l’identité ni le reçu.
- L’API vérifie l’affectation et le stockage, précharge un seul paquet sans
  blocage, puis démarre le pilote. Cet ordre est déterministe. Le premier
  `initial.poll()` du pilote attend déjà les données. Aucune course initiale
  démontrée. Le canal privé de retour reste interne. L’API exige un seul paquet
  complet, EOF, sortie 0 et concordance exacte des champs et de l’empreinte.
- Rendre le FD d’annulation lisible durablement ou fermer son pair en cas de
  perte ou d’expiration. Le contrôleur ferme le canal de commande avant
  d’attendre le pilote sur erreur. Après le retour normal, `independent_read(cancel_fd)`
  doit mesurer la génération à nouveau, respecter l’annulation et fournir un
  nouvel objet complet sans utiliser l’accusé ni copier l’admission. L’API
  compare les octets puis appelle `desktop_witness.confirm` sur l’original.
  L’indépendance réelle reste à établir par l’hôte. Aucun délai interne.
- Sur `Unconfirmed`, conserver la phase, les originaux et l’incertitude.
  Aucun renvoi, aucune création de reçu de remplacement. Ne pas exporter
  les exceptions internes ni les données privées. La recette simule les
  fournisseurs et la vérification finale. Une confirmation de fichier ne
  démontre aucune reprise Desktop.

**EN** · The authorized Linux host supplies the storage policy shown above
for Swarm. It independently admits the identity, scope, attempt and providers.
Lend five pinned descriptors and one dedicated level-triggered cancellation FD.
Transfer six connected sockets in the shown order, with no retained duplicates.
All FDs must be distinct and above 2. The API consumes the sockets even on
refusal. Hold borrowed objects through reconciliation.

Use the ext4 rw mount root, canonical paths, distinct scratch and evidence
roots, a fresh private temporary directory and an empty private evidence
folder outside the profile. Match the admission reserve, at least 10 GiB on
host and output. Check UUID, device and mount identity. The host supervises
isolation and free space continuously. Set TMPDIR, TMP and TEMP explicitly.
The controller passes the same private path to children without fallback.

Nonblocking preloading before launch establishes deterministic ordering.
The original initial poll already waits for input. No startup race was
demonstrated. Require one complete matching packet, EOF and exit 0. Signal
cancellation persistently or close its peer on loss or expiry. On failure,
close control before waiting. After normal return the host must independently
sample again via independent_read(cancel_fd), honor cancellation and return a
fresh observation without copying admission. The controller checks canonical
bytes and calls desktop_witness.confirm on the retained original. No built-in
deadline. On Unconfirmed retain the phase and original evidence without
retry or reconstruction. Private fixture directories and simulated providers
cannot establish authenticated receipt or Desktop recovery.

#### Service des six sources / Serving the six sources

L’hôte qui dispose des opérations habilitées peut utiliser directement
[desktop_sources.capture](../scripts/desktop_sources.py) avec la politique et
les cinq objets ouverts ci-dessus. Choisir cette entrée ou celle qui reçoit
les sockets. Ne jamais enchaîner les deux sur la même tentative.

```python
import desktop_sources

ack = desktop_sources.capture(
    objects=(volume, folder, work, checkpoint, program),
    cancel_fd=cancel_fd, storage=policy, admission=admission,
    binding=binding, host_id=host_id, observe=independent_read,
    sources={
        "observe": (first_read, first_measure),
        "reread": (second_read, second_measure),
        "state": (state_read, state_measure),
    })
```

Le service crée six paires Unix privées, traite les demandes en série dans un
fil de travail et appelle une fois le contrôleur. Chaque couple contient deux
capacités distinctes. Elles reçoivent le FD d’annulation comme premier argument.

- La lecture reçoit en arguments nommés `hostId`, `threadId`, `includeTurns=True`,
  `includeOutputs=False`, `turnLimit=1`, `itemLimit` et `maxOutputCharsPerItem`
  aux limites du lecteur. Elle retourne le texte JSON brut de la lecture publique
  fraîche. Le service vérifie la projection et transmet le texte original sur
  la connexion privée du pont, sans en reconstruire les champs.
- À l’entrée `desktop_sources.capture`, chaque mesure reçoit le FD d’annulation
  puis neuf arguments nommés de type chaîne. Le contexte contient exactement
  `hostId`, `threadId`, `turnId`, `commandId`, `command_sha256`, `attempt`,
  `role`, `nonce` et `read_id`. La réponse est un dictionnaire avec les seules
  clés `context` (ces mêmes champs et valeurs) et `observation` (mesure
  indépendante au format du témoin). Une observation seule est refusée.
  La lecture publique ne reçoit aucun champ supplémentaire. Seule
  l’observation validée revient au pont v1.
- Après fermeture normale des six voies et retour du pilote, `observe` reçoit
  le même contrat avec le rôle `final`, le dernier `read_id` validé et un
  nouveau `nonce` de 32 octets en hexadécimal. Toute collision avec un défi ou
  identifiant déjà consommé impose le refus. Cette référence ne constitue pas
  une nouvelle lecture publique. L’API directe de `desktop_controller.capture`
  conserve son propre rappel à un seul argument.
- Le contrôle corrèle la réponse à la demande. Un fournisseur qui recopie
  le contexte autour de données anciennes peut satisfaire cette comparaison.
  L’hôte doit authentifier la source et vérifier qu’elle mesure réellement
  la génération liée à la commande à chaque défi, y compris au dernier.
- Avant chaque appel, exiger la voie et le rôle attendus dans l’ordre du pilote,
  les clés, types et valeurs exacts du protocole v1 et un identifiant neuf.
  Chaque lecture ouvre un défi neuf. Seule la mesure suivante reprend son
  nonce et son identifiant de lecture sur le pont. Refuser données anticipées, identifiants
  réutilisés, troncature et paquets de plus de 65 536 octets, enveloppe comprise.
- Les opérations doivent respecter le signal d’annulation persistant sans le
  consommer, libérer leurs ressources et ne pas attendre une requête suivante.
  Une opération bloquée qui ignore le signal peut empêcher la fin du service.
  Aucun délai interne ni arrêt forcé. Sur refus, fermer les canaux, conserver
  uniquement la phase de `Unconfirmed` et rapprocher l’original sans renvoi.
  L’hôte habilité et l’observation Desktop réelle restent à établir.

Les [lecteurs](../scripts/test_desktop_reader.py), le
[pont](../scripts/test_desktop_bridge.py) et le
[pilote](../scripts/test_desktop_pipeline.py) partagent la préparation de la
recette. Avant création, `fixture` exige un même chemin canonique pour
`TMPDIR`, `TMP` et `TEMP`. `desktop_controller.roots` vérifie le montage,
l’UUID de SWARM2, les racines admises et la réserve. Un lien, une base hors
du volume ou des variables divergentes imposent le refus sans repli.
Chaque tentative réserve un nouveau dossier privé sous le temporaire admis
du lanceur. Les enfants utilisent son sous-dossier `tmp` pour les trois
variables. Dans le test du pont, le serveur et son worker travaillent sous
`work`, le lecteur et l’observateur sous `tmp`. Le test compare les dossiers
courants et le descripteur du volume des quatre processus via `/proc` avant
chaque échange. Après le cas valide, il redirige uniquement la vue de `TEMP`
dans le test et exige un refus avant création ou lancement.

Le pont exerce le canal `state` sans publier de témoin. Les six connexions
sont exercées ensemble par le scénario intégré du pilote. Quand le pilote
publie, le témoin reste dans un dossier privé
neuf sous `swarm-evidence/`, même après refus. La sortie de recette indique
`fixture` et `directory` relatif au volume, puis `retained` et, si présent,
`sha256` après synchronisation et relecture. Une référence initiale seule
impose de vérifier le dossier. Aucune valeur du témoin n’est imprimée.

**EN** · The example uses admitted host operations in place of caller-supplied
sockets. Use one entry point per attempt. The service owns six private socket
pairs, processes requests serially in one worker thread and invokes the
controller once. Each role provides distinct public read and measurement
capabilities. Both take the persistent cancellation FD first, followed by
the exact keyword arguments listed above. Public reads still return fresh
raw JSON text without additional parameters. Each measurement at the
`desktop_sources.capture` boundary takes exactly nine string keywords,
`hostId`, `threadId`, `turnId`, `commandId`, `command_sha256`, `attempt`,
`role`, `nonce` and `read_id`. Return exactly two dictionary entries,
`context` containing those exact fields and values, and `observation`
containing the independent witness sample. Bare observations are rejected.
Only the validated observation is sent back to the v1 bridge.

After clean source shutdown and pipeline return, the final callback follows
the same contract with role `final`, the last validated read ID and a fresh
32-byte hex nonce. A collision with any prior ID or nonce fails without
retry. This does not fetch another public page. The lower-level controller
still calls its own wrapper with only the cancellation FD. Correlation cannot
detect a provider attaching a fresh context to a stale observation. The host
must authenticate the independent provider and verify a new measurement of
the command's process generation on every challenge, including the final one.

Before each operation enforce the driver's order, endpoint, role, exact v1
fields, scalar types, pinned values and unique request IDs. Only the immediately
following measurement may echo a read nonce and read ID. Reject unsolicited,
truncated or oversized packets (65,536 bytes including envelope). Operations
must honor cancellation without draining it or waiting for the next request.
An uncooperative call can delay shutdown. No built-in deadline or forced stop.
On Unconfirmed retain only the safe phase and reconcile originals without
replay. Actual Desktop capabilities and authenticated observation remain open.

Reader, bridge and pipeline fixtures require matching canonical TMPDIR, TMP
and TEMP before creation. The shared guard checks the SWARM2 mount, UUID,
approved roots and free space. Reject symlinks, wrong volumes and inconsistent
paths without fallback. Each attempt gets a fresh private tmp directory for
all three child variables. In the bridge test the server and worker run in
work, the observer and reader in tmp. Before each exchange the test checks
all four working directories and inherited volume descriptors via /proc.
After a valid run, redirect only the test's TEMP view and require refusal
before directory creation or launch. The bridge exercises state without
publishing a witness. The integrated pipeline covers all six connections. Published
files survive failure under swarm-evidence. Recipe stdout identifies the case
and volume-relative directory, then retention and the digest when present
after sync and reread. A locator alone requires inspection. Fixture retention
does not qualify a Desktop receipt.

#### Génération Linux / Linux generation

L’hôte habilité peut appeler [desktop_generation.capture](../scripts/desktop_generation.py)
une seule fois à la place de l’appel direct ci-dessus. Il conserve les cinq
objets, les deux exécutables de référence et les trois pidfd de processus
ouverts indépendamment lors de la liaison à la commande. Fournir des numéros
de FD distincts supérieurs à 2, stables jusqu’au retour. Linux doit exposer
pidfd_open, fdinfo/Pid et une vue /proc de confiance dans le même espace PID.

```python
import desktop_generation

ack = desktop_generation.capture(
    objects=(volume, folder, work, checkpoint, program),
    cancel_fd=cancel_fd, storage=policy, admission=admission,
    binding=binding, host_id=host_id,
    readers=dict(observe=first_read, reread=second_read, state=state_read),
    attestors=dict(observe=first_attest, reread=second_attest,
                   state=state_attest, final=final_attest),
    pidfds=dict(client=client_pidfd, server=server_pidfd, worker=worker_pidfd),
    client_exe=client_program_fd, server_exe=server_program_fd)
```

Les sept opérations sont distinctes. Chaque attestation reçoit le FD
d’annulation persistante puis les neuf arguments nommés du service, y compris
au défi final. L’autorité indépendante doit vérifier à neuf le profil, le tour
et la commande exacte liée aux processus. Elle retourne exactement
`{"context": contexte, "facts": faits}`. Le contexte reprend tout le défi.
Les seuls faits sont `task, revision, step, profile, authenticated, start,
input_sha256, client, server, worker` aux types du témoin. Les trois PID
doivent correspondre aux pidfd. Le champ `start` vient de cette autorité.
La lecture publique seule ne fournit ni ces descripteurs ni cette attestation.

Le module mesure le domaine et les ticks, remonte du travailleur au client
par les parents avec le serveur à l’intérieur, garde les pidfd intermédiaires,
compare les trois exécutables et le répertoire du travailleur puis vérifie
de nouveau la génération. Le service compare le résultat au témoin admis.
Ces lectures ne sont pas atomiques. L’identité de l’interpréteur ne prouve
pas celle du script. Les opérations doivent respecter l’annulation sans la
consommer. En cas de perte, refus ou divergence, conserver les originaux et
rapprocher tout effet avant décision. Aucun rejeu automatique.

**EN.** The authorized host calls the wrapper above once. Keep the five
objects, both trusted executable FDs and three independently bound process
pidfds open and stable until return. Use distinct FD numbers above 2, Linux
pidfd_open and trusted procfs with fdinfo/Pid in the same PID namespace.
Supply seven distinct operations. Each attestor takes the persistent cancel
FD and all nine service keywords, including on the final challenge. It must
freshly authenticate the profile and bind the actual turn and command to
the processes. Return exactly `context` (full challenge) and `facts` (the ten
witness fields listed above, including the host start value and three PIDs
matching the handles). Public reads alone cannot supply this authority.

For each challenge the wrapper measures domain and birth ticks, walks parents
from worker through server to client, retains intermediate pidfds, checks all
three executable objects and worker cwd and rechecks the generation. The
service compares the result with admission. Sampling is non-atomic and an
interpreter does not identify a script. Honor cancellation without draining
it. On Unconfirmed preserve originals and reconcile possible publication
without replay. [Source regressions](../scripts/test_desktop_generation.py)
exercise reconstruction and refusals without qualifying an authenticated host.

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
