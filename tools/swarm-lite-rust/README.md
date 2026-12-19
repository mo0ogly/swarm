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
