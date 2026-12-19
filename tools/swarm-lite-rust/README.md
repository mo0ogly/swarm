# Rust handoff for isolated Lite reviews

[Français](#passation-rust)

This Linux CLI uses the Swarm identity contract and the task, attempt, producer and report_sha256 fields of ManagedTaskReview. It needs a trusted, current source projection from Swarm 00. It cannot authenticate labels, poll the live engine, close a Swarm review or install an event source. The sender must verify the source report digest, thread and permissions. One trusted publisher per assignment must lock the private directory with flock before updating any input. The reviewer must have no access to this directory. This is a cooperative protocol, with no same-UID isolation or cross-database atomicity.

Use a separate canonical 0700 directory D per assignment, outside the project. Pin a trusted Lite checkout L and Python interpreter. See [flow.rs](tests/flow.rs) for the complete source.json schema, fixture and invocation. The controller and lab interface exercised here are from swarm-lite 34c422165feffc6a20996b59ef37da3b3e9597253e194521836f47584f1a37a5. Never supply worker commands, paths or credentials as configuration.

1. Run `swarm-lite-handoff plan D L - -`. The operator initializes D/lite.sqlite3 and approves the exact plan via the Lite controller. Keep one ledger and key per assignment. Every subsequent coordinator command takes `ACTION D L KEY REVISION`. The key hashes the entire typed v1 projection, including the thread.
2. An authorized event source may invoke `ready` before claim. It needs a matching ready record in the separate continuity lab and a trusted private D/resume.json with project, session and fixed argv including a {session} argument. The real fire trigger checks availability and deduplicates launches. Its process result cannot prove native resumption. Recheck the assignment in the resumed client. No listener is installed.
3. `claim` persists a private token and returns the prepared envelope. `prepare` rereads it without a second claim. Send only the envelope to the verified thread. The reviewer runs `swarm-lite-handoff result KEY REVISION ARTIFACT` and returns the exact UTF-8 bytes and JSON.
4. The coordinator copies these into review.txt and result.json, checks authenticated provenance and reads `inspect`. After independent review the coordinator supplies decision.json with coordinator, reviewer, thread and the inspected receipt object. `accept` snapshots the bytes, records the Lite receipt and checks the ledger. `verify` rereads the receipt without replaying acceptance. Swarm retains all business decisions.
5. On nonzero exit, inspect the cause, source and ledger. A failed operation may have persisted a claim or receipt. Reconcile an unknown outcome manually. Never recreate the ledger or blindly retry. No automatic retry or timeout policy is introduced.

## Passation Rust

La CLI Linux utilise le contrat d’identité Swarm et les champs task, attempt, producer et report_sha256 de ManagedTaskReview. Swarm 00 fournit une projection courante source.json et vérifie le rapport, les droits et le fil. Aucun lecteur du moteur actif, service ou abonnement automatique n’est installé. Les libellés ne prouvent pas l’identité. Le protocole suppose un éditeur de confiance qui prend le verrou flock du dossier avant toute mise à jour. Il ne garantit ni isolation entre processus du même UID ni atomicité entre les registres.

Utiliser un dossier canonique privé D en mode 0700 par attribution, séparé du projet et inaccessible au relecteur. Vérifier Python et la révision de Lite L ci-dessus. [Le test Rust](tests/flow.rs) fournit la projection complète et les appels. Seul l’opérateur choisit la configuration et les commandes.

1. `swarm-lite-handoff plan D L - -` produit le plan. L’opérateur initialise D/lite.sqlite3 et approuve cette attribution via Lite. Un seul registre et une seule clé par attribution. Les commandes du coordinateur prennent `ACTION D L KEY REVISION`. La clé lie toute la projection v1 au fil.
2. Avant réservation, une source d’événements autorisée peut appeler `ready`. Il faut aussi une tâche prête dans le registre du laboratoire et D/resume.json privé avec project, session et argv fixe incluant {session}. Le déclencheur fire contrôle la disponibilité et les doublons. La reprise native exige une observation dans le fil et une nouvelle vérification du mandat.
3. `claim` conserve le jeton privé et prépare l’enveloppe. `prepare` permet sa relecture. Seule l’enveloppe est transmise au fil vérifié. Le relecteur utilise `swarm-lite-handoff result KEY REVISION ARTIFACT` et remet les octets UTF-8 et le JSON.
4. Le coordinateur copie ces entrées dans review.txt et result.json, vérifie leur provenance et lit `inspect`. Après revue indépendante, il fournit decision.json avec coordinator, reviewer, thread et receipt issu de la lecture. `accept` conserve les octets et vérifie le reçu Lite. `verify` le relit sans nouvelle acceptation. Swarm conserve la clôture.
5. En cas d’erreur, examiner la cause, la source et le registre. Une réservation ou un reçu peut avoir persisté. Rapprocher les preuves avant toute reprise. Ne pas recréer le registre. Aucune politique de relance ou de délai ajoutée.

## Verification / Vérification

Use the managed Cargo entry with an admitted target, LITE pointing to L and PQ02_TEST_ROOT to a private fixture root on SWARM2. Utiliser le lanceur Cargo géré, une cible admise, LITE vers L et PQ02_TEST_ROOT vers un dossier privé sur SWARM2.

```sh
cargo test --offline --locked --manifest-path tools/swarm-lite-rust/Cargo.toml --test flow -- --nocapture
```

The trigger runs an argument recorder only. Le déclencheur lance uniquement un enregistreur d’arguments. No production, native thread or independent approval is exercised. Aucune action de production, reprise native ou approbation indépendante réelle.

## Reprise native Codex sur événement

Sur Linux, le coordinateur contrôle le fil avec le client public. Il reste seul habilité à lancer le parcours après un arrêt observé. La commande générique ready reste distincte. La commande codex utilise le déclencheur du laboratoire et l’exécutable Rust courant comme adaptateur du client. Ne jamais appeler codex-client directement.

1. Préparer l’attribution approuvée ci-dessus, avec le chemin canonique du projet, le véritable UUID de session et la même clé dans le registre du laboratoire. La tâche Swarm conserve son identifiant métier. Le contrôleur Lite et le laboratoire utilisent la clé opaque dérivée. Exécuter `swarm-lite-handoff codex-check D L KEY REVISION` pour vérifier la projection, le contrôleur et la décision active de reprise-mandat. Ce contrôle ne réserve rien. Le champ reminder_available du registre source décrit le rappel. Une tâche prête peut avoir un rappel consommé ou invalidé. Si requires_reconciliation vaut true, le coordinateur rapproche à nouveau le dernier mandat, les droits, la révision, les reçus et les autres exécutants. Après ce contrôle uniquement, ajouter à stop.json le champ reconciled_turn égal à turn. Ne jamais réarmer le rappel. Le registre de lancement du laboratoire garde son propre contrôle de disponibilité.
2. Après vérification du dernier tour terminé, du statut idle, de la décision, des octets du rapport et de l’absence de lancement concurrent, publier une fois D/stop.json privé en mode 0600. Les champs obligatoires sont schema (1), thread (UUID du fil), turn (UUID du dernier tour achevé), status (idle), task (KEY), revision (entier), coordinator (identifiant source), client (chemin canonique absolu vers codex) et client_sha256 (empreinte vérifiée du binaire). Une attestation locale ne prouve pas sa propre fraîcheur. Garder le dossier inaccessible au relecteur et exclure toute mutation concurrente.
3. Sur cet événement, exécuter une seule fois `swarm-lite-handoff codex D L KEY REVISION`. La configuration codex.json est générée sans shell. Le déclencheur vérifie le laboratoire et réserve un lancement. L’adaptateur revalide le mandat, réserve la revue, prépare l’enveloppe et relit la décision avant `codex exec resume --json UUID -`. Le message passe sur stdin sans jeton. L’observation du tour par le coordinateur et le démarrage du client ne sont pas atomiques. Le contrôle complémentaire des processus du laboratoire reste partiel.
4. Si les événements JSONL identifient le même fil et un tour terminé, native.json enregistre ce constat. Les sorties privées sont écartées. Un refus, une interruption, un flux non reconnu ou une sortie non nulle imposent de rapprocher le journal et le fil avant toute autre action. Ne pas rejouer une réservation incertaine. Lire par le client public le nouveau tour, son premier acte, le livrable et le résultat structuré puis appliquer inspect, accept et verify comme décrit plus haut. Seul Swarm valide le résultat.

## Event-driven native Codex resume

On Linux the coordinator checks the public client and owns the idle observation. The generic ready command is separate. Never invoke the internal codex-client callback directly.

1. Prepare the approved assignment with the canonical project and actual session UUID. Register the opaque plan key in the lab ledger at the same revision. Swarm retains the original task ID. Run `swarm-lite-handoff codex-check D L KEY REVISION` for a non-claiming projection, controller and current reprise-mandat decision check. The source reminder_available flag describes a reminder which can be consumed or invalidated while the task remains ready. When requires_reconciliation is true, the coordinator must recheck the latest mandate, rights, revision, receipts and other workers. Only after these checks may the coordinator include reconciled_turn matching turn in stop.json. Never rearm a reminder. Lab launch availability remains independently enforced.
2. After checking the latest completed turn, idle state, source bytes, decision and absence of concurrent launches, publish D/stop.json once with mode 0600. Required fields are schema (1), thread (session UUID), turn (last completed turn UUID), status (idle), task (KEY), revision (integer), coordinator (source ID), client (canonical absolute path to codex) and client_sha256 (verified executable digest). The file cannot prove its own freshness. Keep it private and prevent concurrent changes.
3. Invoke `swarm-lite-handoff codex D L KEY REVISION` once for that event. The generated codex.json routes the lab trigger through this Rust executable without a shell. After the lab reserves a launch, the adapter rechecks the mandate, claims the review, prepares the envelope and rechecks the current decision before `codex exec resume --json UUID -`. The token-free message travels on stdin. Observation and client startup are not atomic. Lab process detection is best effort.
4. A matching JSONL thread and completed turn produce native.json. Private output is discarded. Reconcile refusals, interruptions, unexpected events and nonzero exits with the public thread and ledger. Do not retry an uncertain reservation. Independently check the new turn, first useful act, artifact and structured result before inspect, accept and verify. Swarm owns final acceptance.

```sh
cargo test --offline --locked --manifest-path tools/swarm-lite-rust/Cargo.toml --bin swarm-lite-handoff --test flow -- --nocapture
```

## Diagnostic et récupération après réservation

Le code de sortie du déclencheur ne suffit pas. En mode codex, le rappel Rust transmet par sa sortie standard un diagnostic JSON strict en cas d’erreur. Le pont lit le code du rappel et ce diagnostic dans la réponse de fire. Il conserve la phase, le code de sortie ou le signal du client si disponibles, le numéro d’erreur système éventuel et une catégorie indicative. Le texte des erreurs du client, les arguments et les événements bruts restent exclus. Une catégorie déduite des messages ne prouve pas la cause. Un diagnostic absent, illisible ou perdu sur une ancienne version ne peut pas être reconstitué.

Si le contrôleur indique claimed après un échec, suspendre toute nouvelle émission. Le coordinateur rapproche le dernier tour public, la décision courante, le journal de lancement, les autres exécutants, les livrables et les reçus. En cas d’incertitude, conserver le dossier et la réservation. Si le destinataire est déjà actif et que la récupération est autorisée, le coordinateur peut utiliser `swarm-lite-handoff prepare D L KEY REVISION` pour relire la même enveloppe sans jeton. L’inspection et le reçu portent sur la réservation initiale. La récupération dans un tour humain ne démontre pas une reprise autonome. Aucune bascule vers une autre file ou un autre client n’est automatique.

## Diagnostics and recovery after a claim

Trigger exit alone is insufficient. In codex mode a failed Rust callback emits a strict JSON diagnostic to stdout. The bridge reads this and the callback exit code from the fire response. It reports the stage, client exit code or signal when available, optional OS error number and a classification hint. Raw client messages, arguments and events are excluded. Hints do not establish cause. Missing or invalid diagnostics and historical losses cannot be reconstructed.

If the controller still reports claimed after failure, suspend dispatch. The coordinator reconciles the last public turn, current decision, launch ledger, other workers, artifacts and receipts. Preserve the directory and claim on uncertainty. For an already active recipient and authorized recovery, the coordinator can use `swarm-lite-handoff prepare D L KEY REVISION` to reopen the same token-free envelope. Inspect and receipt the original claim. Recovery in a human-initiated turn does not prove autonomous resumption. There is no automatic failover to another queue or client.

## Client fourni par Desktop

Depuis le contexte du coordinateur, `swarm-lite-handoff desktop-identity` lit le chemin absolu indiqué par CODEX_APP_RUNTIME_CLI_PATH et calcule son empreinte. Cette opération ne lance aucun client. Comparer les trois champs avec l’installation approuvée indépendamment. Pour choisir cette voie, inclure explicitement `"client_origin":"desktop"` avec client et client_sha256 dans stop.json. Le pont compare le chemin canonique et les octets avant la réservation du lancement, avant celle de la revue et avant exec resume. Il refuse une divergence sans chercher un autre client dans PATH. Un refus tardif peut laisser une réservation à rapprocher. Une observation sans client_origin conserve le mode historique de sélection explicite.

Après un tour achevé, native.json lie le choix Desktop, l’empreinte du client vérifié, la tentative et le rapport au fil et à la révision. Cette trace locale ne garantit pas l’origine d’une variable d’environnement ou l’absence de remplacement concurrent. Elle ne prouve ni l’affichage du tour dans le client public ni l’effet de sa première action. Comparer le fil public et le reçu indépendant. Aucun démon ou envoi inter-fils n’est activé par la commande d’identification.

## Desktop-provided client

In the coordinator context, `swarm-lite-handoff desktop-identity` reads the absolute CODEX_APP_RUNTIME_CLI_PATH and hashes that image without launching a client. Independently compare all three fields with the approved installation. To select this route, explicitly include `"client_origin":"desktop"` alongside client and client_sha256 in stop.json. The bridge checks the canonical path and bytes before reserving the launch, before claiming the review and before exec resume. A mismatch fails without PATH fallback. Late failure may leave a claim to reconcile. Omitting client_origin preserves the existing explicit client selection.

After a completed turn, native.json binds Desktop selection, checked client digest, attempt and report to the thread and revision. This local observation cannot authenticate environment variables or prevent concurrent file replacement. Independently verify the public turn, first useful action and receipt. Identification does not start a daemon or send a thread message.

### Remise publique après échec du client / Public handoff after client failure

Après une sortie non nulle confirmée du client, le pont conserve le diagnostic expurgé dans `client-exit.json` lié à l’empreinte de `stop.json` et renvoie toujours une erreur. Ne jamais fabriquer ce fichier pour un ancien incident. Le coordinateur vérifie le dernier tour public achevé et inactif, le journal de lancement, les autres exécutants, les reçus et toute remise tardive. Si un effet reste possible, suspendre. Si le mandat permet la remise publique, écrire sous verrou dans le dossier privé D la décision indépendante `recovery.json` au format ci-dessous. Les identifiants sont ceux de la réservation initiale. La clé K couvre aussi la tentative et le fil.

After a confirmed nonzero client exit, the bridge retains a redacted `client-exit.json` bound to the digest of `stop.json` and still returns failure. Never backfill this file for an earlier incident. The coordinator must reconcile the last completed idle public turn, launch ledger, other workers, receipts and late deliveries. Stop on uncertainty. Only when public delivery is authorized, write the independent decision below under the publisher lock in private D, using the original claim identifiers. K also binds attempt and thread.

```json
{"schema":1,"task":"K","revision":1,"thread":"UUID","turn":"STOP_UUID","coordinator":"OWNER","attempt":"1","no_effect":true,"authorized":true}
```

`swarm-lite-handoff public-handoff D L K REVISION` relit le mandat, la source et la réservation Lite. La décision atteste le rapprochement externe, que le pont ne peut pas authentifier. Le pont crée une seule fois `public-reserved.json` avant de rendre l’enveloppe sans jeton. Vérifier de nouveau la destination et le mandat avant l’envoi unique par le coordinateur via le canal public autorisé. Une sortie perdue ou un envoi incertain impose un rapprochement sans rejeu. Ne pas utiliser `prepare` pour contourner cette réserve. Vérifier le premier acte dans le même fil et appliquer inspect, décision indépendante, accept et verify. La commande ne lance aucun client, ne transmet aucun message et ne clôture rien.

The command rereads the mandate, source and Lite claim. The decision attests external checks the bridge cannot authenticate. It exclusively creates `public-reserved.json` before returning the token-free envelope. Recheck destination and authority before one coordinator send over the approved public channel. Reconcile lost output or uncertain delivery without replay. Never use `prepare` to bypass this reservation. Verify the first action in the same thread, then inspect, independently decide, accept and verify. The command starts no client, sends no message and closes nothing.
