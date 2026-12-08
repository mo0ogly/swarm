# Contrôle de validation Wasmtime / Wasmtime validation control

## Français

Cet exécutable autonome se raccorde à un **contrôle de validation existant**
dans Swarm. L'opérateur attribue la commande et les entrées à la tâche avec
la politique de validation. Après qualification du binaire, autoriser son nom
dans les réglages de validation et le rendre résolvable par le `PATH` du
processus Swarm. Placer le module dans le candidat géré, puis enregistrer
`["swarm-wasm-validation", "rule.wasm", "7", "100"]`.
Inscrire les intrants concernés dans le contrôle. Les nombres de l'exemple
appartiennent à sa règle et à son budget de calcul.

Le module Wasm core exporte la seule fonction `check(i32) -> i32`. Le module ne
peut déclarer ni import, ni mémoire ou table, ni fonction de démarrage. Le fichier
est limité à 65 536 octets par le protocole de ce contrôle. Le troisième argument
fixe le fuel, en unités Wasmtime, pour cette invocation et doit être positif.
La limite de temps du contrôle Swarm continue de régir le processus complet,
notamment le chargement et la compilation.

La valeur 1 rend le contrôle positif. La valeur 0 rend un refus métier. Les
autres valeurs et les erreurs de chargement, de profil ou d'exécution rendent
un échec. Si l'invocation scalaire épuise son fuel, le CLI rend le code de sortie
2, laisse stdout vide et écrit `wasm-control-fuel-exhausted` sur stderr. Les autres
traps gardent le diagnostic générique `wasm-control-execution`. L'opérateur peut
conserver stderr dans le journal du contrôle. La décision d'adoption reste dans
le parcours de validation Swarm.

Sur Unix, l'ouverture demande `O_NONBLOCK`, puis le chargeur vérifie le type
du descripteur ouvert avant la lecture. Un FIFO sans écrivain produit l'erreur
technique `wasm-control-input-file` (code 2, sortie standard vide). Le verdict
métier négatif garde `wasm-control-refused` (code 1). Le contrôle du type et la
taille maximale s'appliquent au même descripteur. L'échéance Swarm reste
nécessaire pour borner la durée du processus dans son ensemble.

## English

This standalone executable plugs into an **existing Swarm validation control**.
An operator assigns the command and its inputs through the task's validation
policy. After qualifying the executable, authorize its basename in the
validation settings and make it resolvable through the Swarm process `PATH`.
Store the module in the managed candidate and record an argument array such as
`["swarm-wasm-validation", "rule.wasm", "7", "100"]`. Declare the relevant
inputs in the control. The example numbers belong to its rule and fuel budget.

A core Wasm module exports one function, `check(i32) -> i32`. The module can
declare zero imports, memories, tables, or start functions. This control protocol
caps the file at 65,536 bytes. The third argument sets positive Wasmtime fuel
units for this invocation. The Swarm control deadline still applies to the
whole process, including loading and compilation.

A return value of 1 passes the control and 0 gives a policy refusal. Other
values and load, profile, or runtime errors fail. If the scalar invocation
runs out of fuel, the CLI exits with status 2, leaves stdout empty, and writes
`wasm-control-fuel-exhausted` to stderr. Other traps keep the generic
`wasm-control-execution` diagnostic. The operator can capture stderr in the
control journal. Swarm's validation workflow retains the adoption decision.

## Candidat isolé par tentative / Candidate isolated per attempt

```text
swarm-wasm-validation candidate-v1 MODULE ATTEMPT LABEL INPUT FUEL MEMORY_BYTES OUTPUT_BYTES EXPECTED_SHA256 [GUEST_DEADLINE_MS]
```

**Français.** Dans un contrôle de validation Swarm autorisé, fournir l’identité
et l’étiquette depuis la configuration de l’hôte, l’entrée i32, le fuel positif,
la limite de mémoire en octets et la limite de restitution en octets. Fournir
l’empreinte SHA-256 attendue depuis une source de confiance. Déclarer le fichier
du module parmi les intrants du contrôle. Le module core exporte une mémoire
`memory` et `candidate_len(i32) -> i32`. La fonction rend la longueur du
candidat en mémoire à l’adresse zéro. Le profil refuse imports, WASI, tables
et fonction de démarrage. Le Store et le tampon hôte sont propres à l’invocation.
Le test de mémoire enchaîne deux appels du même module. Le second retrouve
les données initiales après l’écriture effectuée par le premier.
Le contrôle compare l’empreinte du tampon et publie seulement le verdict.
Une empreinte différente donne le refus métier (1). Un profil invalide, une
longueur hors contrat ou un échec d’exécution donne une erreur (2). Le chemin
scalaire garde son ABI. Le délai du contrôle couvre le processus entier. Le
fuel et la limite Wasm couvrent le calcul et la mémoire de l’invité. La
compilation et la consommation totale de l’hôte exigent des mesures séparées.

**English.** In an authorized Swarm validation control, supply the attempt and
label from host configuration, the i32 input, positive fuel, the guest memory
limit in bytes, and the candidate output limit in bytes. Supply the expected
SHA-256 from a trusted source and declare the module file as a control input.
A core module exports `memory` and `candidate_len(i32) -> i32`. The function
returns the length of the candidate at address zero. Imports, WASI, tables,
and start functions are excluded. Each invocation owns its Store and host
buffer. The memory test invokes the same module twice and checks that the
second invocation sees the initial data after the first invocation writes. The control checks the buffer digest and emits only the verdict.
Digest mismatch gives a policy refusal (1). Invalid profile, length or execution
gives an error (2). The scalar ABI remains available. The control deadline spans
the process. Fuel and the Wasm memory limit cover guest execution. Compilation
and total host consumption require separate measurements.

The Rust tests in `src/candidate.rs` cover concurrent attribution and buffer
ownership, profile refusals and bounds. `tests/candidate_command.rs` exercises the
shipped command shape and its output. The existing managed journey below
exercises the scalar profile.

La CI lie les deux verdicts du graphe au binaire Swarm, à son profil,
au validateur et au module via leurs empreintes. Le reçu est lu au
chemin émis par la compilation courante. La fixture utilise l’image figée
nommée dans ce reçu. Une empreinte incohérente interrompt le contrôle avant
l’exécution du graphe. Le checkout jetable de CI fournit au dépôt inerte
l’identité des commits de test.

CI binds both graph decisions to the engine binary, native profile,
validator and module by their digests. The profile receipt comes from the
path reported by the current build. The fixture uses the frozen image
named by that receipt. A digest mismatch aborts before the graph runs. The
ephemeral CI checkout provides the identity for commits in the inert repository.

On Unix, the loader opens with `O_NONBLOCK` and checks the type of the opened
descriptor before reading. A FIFO with no writer produces the technical error
`wasm-control-input-file` (exit 2, empty stdout). A business refusal still
produces `wasm-control-refused` (exit 1). The type and size checks use the same
descriptor. The Swarm deadline still bounds the overall process duration.

## Build and verification / Construction et vérification

Build with `cargo build --locked --manifest-path tools/wasm-validation/Cargo.toml`.
The public journey is `tests/rust_wasm_validation_control.py` with an identified
Swarm binary (`--binary`), its native profile receipt (`--profile`), the
compiled control (`--control`), and a fresh evidence directory (`--output`).
The Unix fixture first checks the executable directly. It expects success for
input 7 and a business refusal for 8, a technical error when the module path
is a FIFO without a writer, and success after restoring the exact module.
`result.json` records the exact exit code and streams for each case under
`input_files`. The FIFO check has no separate test timeout. Monitor the
child process during qualification, especially if running against a baseline.
The managed portion dispatches two case inputs to the same executable
based on the candidate marker. It records the real receipts, checks for
preserved attempts and leaves the independent review pending.

## Endossement d’un artefact de revue sous Linux

Le sous-programme `endorse-review-v1` traite un fichier réel pour un opérateur de confiance. Le récepteur privé conserve dans une même ligne SQLite les octets d’origine, le nouvel objet étiqueté et son attestation Ed25519. L’autorité de mandat est Fabrice, identifié lors du provisionnement par sa clé publique approuvée. La configuration du récepteur attribue les labels d’entrée et contient l’empreinte de référence approuvée. Le prédicat `approved-artifact-sha256-v1` exige l’égalité exacte des octets par leur SHA-256. Cette décision couvre ce contenu précis. Elle ne certifie pas sa qualité éditoriale. Le contrôle scalaire historique garde son ABI.

```text
swarm-wasm-validation endorse-review-v1 RECEIVER GRANT ARTIFACT OPERATION ATTEMPT
```

L’opérateur choisit le récepteur et les coordonnées de travail. Ce parcours de commande local doit être exécuté sous le compte propriétaire du récepteur, à l’écart du producteur non fiable. Garder tous les fichiers du récepteur sur un volume local privé. Le chemin du récepteur, son magasin, ses fichiers et leurs ancêtres doivent être maîtrisés par l’opérateur. Les processus de même identité Unix ont ses droits. N’attribuer aucune clé privée ou permission du récepteur au validateur. Pour toute rotation de politique, de clé, de module ou de stockage, prendre un verrou exclusif `flock` sur le répertoire du récepteur et conserver son identité. Les appels d’endossement gardent le verrou partagé et SQLite sérialise les décisions.

Le récepteur attend un répertoire de mode 0700, un fichier privé `endorser.seed` de 32 octets bruts pour l’endosseur, le module `validator.wasm` et `policy.json`. L’autorité garde sa propre clé privée hors du récepteur. Les valeurs de la politique sont attribuées au provisionnement. Voir le schéma et la vérification de signature ci-dessous. Le budget de lecture du mandat et celui de l’artefact s’expriment en octets, le budget Wasmtime en fuel. Le résultat 2 du module indique l’absence normale de candidat pour ce sous-programme. Un trap interrompt la validation. Le résultat 0 refuse, le résultat 1 remet les octets lus à l’examen d’endossement. L’entrée i32 du module est leur longueur en octets.

Un rejeu demande un mandat toujours valide et le même contenu. Après perte d’accusé, une lecture indépendante du récepteur et la vérification des deux signatures permettent d’établir ce qui a été enregistré. Une erreur du magasin laisse l’état à rapprocher. Une sortie standard en échec après commit indique que la publication a déjà eu lieu. La qualification T1.09 sur un récepteur provisionné par Fabrice reste ouverte.

## Linux review receiver protocol

Use the command above from a trusted operator process. Keep the receiver directory and all its files under the receiver account's exclusive control. Policy writers must exclusively flock that same directory. Provision Fabrice's verified Ed25519 public key independently of the request, protect the receiver seed and use one unique key per receiver. There is no built-in authority key or production grant.

- `policy.json` contains `revision`, `authority_public_key` (32-byte hex), `reference_sha256`, `module_sha256`, positive `fuel`, `max_artifact_bytes` (fits i32), `max_grant_bytes`, `input_integrity` and `classification` with a numeric `level` and a sorted, duplicate-free array of `compartments`.
- The grant is a JSON object with fields `mandate` and `signature`. Sign the compact UTF-8 JSON serialization of the typed mandate. Fields appear in this order: `domain` (swarm-review-artifact-mandate-v1), `predicate` (approved-artifact-sha256-v1), `policy_revision`, `operation`, `attempt`, `receiver_key` (receiver's public key), `candidate_sha256`, `module_sha256`, `input_integrity`, `endorsed_integrity`, `classification` (level then compartments), `valid_from`, `valid_until`. Times are Unix seconds in a half-open interval. Use serde_json's compact string escaping, no BOM or trailing newline, and hex-encode the 64-byte signature. Unknown fields are rejected.
- The Wasm validator receives the artifact byte length. Only its positive verdict allows further examination. The receiver independently checks the signed terms, actual artifact digest, provisioned reference, current time, input and output integrity and full classification. The signed output attests to identity of content and policy under the granted terms.
- Read the committed row in `objects.sqlite3`, table `reviewed_artifacts`, by `operation`. Check artifact bytes against the object's `content_sha256`, hash the exact object bytes and compare with `attestation.object_sha256`. Verify the grant signature with the independently trusted authority key and the receipt signature with the independently trusted receiver key over compact UTF-8 JSON of `attestation`, recursively sorted by field name. Compare operation, attempt, labels and validity to the intended context. Protect access to receipts at the receiver classification.

Linux ouvre les entrées en mode non bloquant puis contrôle le type du descripteur avant lecture. Un tube nommé sans écrivain est refusé avant publication. Le test de commande `tests/review_command.rs` rouvre le magasin, vérifie les signatures avec les clés du test et compare la paire après rejeu et conflit.

On Linux, inputs are opened nonblocking and checked on the opened descriptor before reading. The command test reopens SQLite independently and verifies both signatures, exact replay, refusal before publication and conflict preservation.

La commande réserve `stdout` au reçu JSON et écrit sur `stderr` un code stable
préfixé par `review-artifact: `. Un refus ou défaut renvoie 2. Les erreurs de
décodage distinguent la politique (`invalid-receiver-policy`) du mandat
(`invalid-review-grant`). Les causes internes restent dans l’erreur typée. Le
code `receiver-commit-outcome-unconfirmed` demande de vérifier le magasin avant
rejeu. `receipt-committed-output-failed` indique que le commit est passé et que
la remise du reçu a échoué. Le test Linux redirige uniquement le stdout du
processus de test vers `/dev/full`. Il vérifie le code sur stderr, relit la
ligne commise et rejoue le mandat exact pour obtenir le même reçu.

The command reserves `stdout` for the JSON receipt and writes one stable code
to `stderr` with the `review-artifact: ` prefix. A refusal or failure exits 2.
Decoding failures distinguish the policy (`invalid-receiver-policy`) from the
grant (`invalid-review-grant`). Internal causes remain in the typed error.
`receiver-commit-outcome-unconfirmed` requires checking storage before replay.
`receipt-committed-output-failed` means the commit succeeded and delivery of the
receipt failed. The Linux test redirects only the test process's stdout to
`/dev/full`. It checks the stderr diagnostic, reopens the committed row, and
replays the exact grant for the same receipt.


## T1.07 — Fuel et échéance invitée / Fuel and guest deadline

Le profil autonome `candidate-v1` accepte un dernier argument facultatif
`GUEST_DEADLINE_MS`, entier strictement positif fourni par l’opérateur. En son
absence le profil garde le fuel et les bornes mémoire et sortie existantes.
La durée commence juste avant l’appel invité. Chaque invocation possède son
Engine et son Store. Le minuteur hôte avance l’epoch une fois à l’échéance
et est joint avant la restitution. Un retour tardif ne produit aucun candidat.
Les motifs `wasm-control-fuel-exhausted` et `wasm-control-epoch-deadline`
sortent sur stderr avec le code 2 et une sortie standard vide. Le profil
scalaire historique et la commande d’endossement gardent leur interface.
Si stderr est indisponible, le CLI conserve le code de sortie et ne publie
aucun résultat sur stdout. Le diagnostic peut alors être perdu.

The standalone `candidate-v1` profile accepts an optional final positive
integer `GUEST_DEADLINE_MS`. The operator supplies its value. Fuel bounds guest
work. The host deadline covers the guest call, excluding module compilation,
instantiation and output handling. This profile links zero host imports.
Interruption of blocking host functions is outside this profile.
If stderr cannot accept the diagnostic, the CLI preserves the exit status
and keeps stdout empty for a refusal or a guest failure. The diagnostic may be lost.


## T1.08 — Restitution unique / One-shot submission

```text
swarm-wasm-validation candidate-submit-v1 MODULE ATTEMPT LABEL INPUT_FILE FUEL MEMORY_BYTES OUTPUT_BYTES EXPECTED_SHA256 [GUEST_DEADLINE_MS]
```

Le profil admet une mémoire wasm32 privée, exportée sous `memory`, et
`run(i32) -> ()`. Le seul import est `swarm.submit(i32, i32) -> ()`.
L’hôte ouvre le chemin natif du fichier régulier, le lit en mémoire à l’offset zéro et transmet
sa longueur à `run`. L’hôte lit au plus la capacité de cette mémoire et de
l’ABI i32, avec un octet supplémentaire pour distinguer une entrée exacte d’un
dépassement. Un dépassement refuse l’appel avant l’exécution. L’import copie les octets une seule fois après contrôle
de l’intervalle et de la borne explicite. Une restitution vide compte comme
un appel. Après fin normale, l’hôte compare le SHA-256 à la référence fournie.
Un import invalide, une restitution absente ou répétée et un trap empêchent
le verdict positif. Le profil n’engage aucun effet métier.

The only admitted import copies a bounded range to host-owned storage. Later
guest writes cannot alter that copy. The input file uses an OS-native path.
The host reads up to the smaller of guest memory and the i32 ABI limit, plus
one byte to distinguish an exact fit from overflow. Overflow prevents guest
execution. No WASI, extra exports, start section,
shared memory, or table is admitted. Explicit fuel, linear memory, output
length and optional guest deadline remain separate. The host checks a normal
return and the expected digest before emitting its verdict. Other CLI
profiles keep their existing capabilities. This command has no business
effect or authority to promote the candidate.

## T2.09 — Compteur de fuel / Fuel counter

```text
swarm-wasm-validation candidate-metered-v1 MODULE ATTEMPT LABEL INPUT_FILE FUEL MEMORY_BYTES OUTPUT_BYTES EXPECTED_SHA256 [GUEST_DEADLINE_MS]
```

Le profil conserve la restitution unique et exige exactement deux imports
`swarm.submit(i32, i32) -> ()` et `swarm.fuel_used() -> i64`.
Le compteur représente le fuel initial moins celui qui reste au moment
de l’appel. Le résultat i64 porte un entier non signé de 64 bits. Chaque
Store démarre avec la limite de la commande. L’échéance hôte optionnelle
continue de borner l’exécution invitée, sans importer d’horloge.

This profile adds only the exact `swarm.fuel_used` import. It exposes
instrumented fuel units in unsigned bits, scoped to the fresh Store,
and supplies no WASI clock or time conversion. Results depend on the
Wasmtime build, options, guest code, and initial conditions. This is
no guarantee about wall time, host call latency, or external timing
observability. The existing submission profile retains its one-import ABI.

## T3.04 — Module signé / Signed module

```text
swarm-wasm-validation candidate-signed-metered-v1 MODULE SIGNER_KEY_HEX SIGNATURE_HEX ATTEMPT LABEL INPUT_FILE FUEL MEMORY_BYTES OUTPUT_BYTES EXPECTED_SHA256 [GUEST_DEADLINE_MS]
```

Le profil vérifie une signature Ed25519 avant de compiler le tampon du
module. La clé publique de 32 octets doit provenir d’un canal de confiance
indépendant du module. La signature de 64 octets couvre le domaine ASCII
`swarm-wasm-module-signed-metered-v1` suivi d’un octet nul puis des 32
octets du SHA-256 du module. Les deux valeurs sont encodées en hexadécimal.
Le contrôle des imports, du fuel et de la restitution continue de s’appliquer.

The signed profile checks the module bytes loaded by the same invocation
before passing that buffer to Wasmtime. Its trust pin must come from the
caller. This CLI does not implement a signing registry, revocation,
provisioning or a production attestation policy. The fixture uses generated
test signatures only and the other profiles keep their current contracts.

Pour journaliser ce contrôle, appeler `candidate-signed-metered-v1-diagnostics`
avec les mêmes arguments. Les lignes JSON sur `stderr` indiquent le démarrage,
la décision sur la signature si elle a été atteinte, puis l’issue de la
commande. Un succès conserve `WASM_CONTROL_PASS` seul sur `stdout` et le
code 0. Un refus de signature donne `wasm-control-module-signature` dans le
journal, une sortie standard vide et le code 2.

Use `candidate-signed-metered-v1-diagnostics` with the same arguments to
record JSON lines on `stderr`. They report startup, the signature decision
when reached, and the final outcome. The exit code and stdout contract are
the same as for the original profile. The original command continues to
use a single plain-text line for a refusal and a quiet stderr on success.

Un profil signé qui passe la vérification de signature puis échoue au contrôle
de l’ABI de soumission émet, lorsque la cause est connue, une ligne
`capabilities` avant l’issue finale. Les codes fixes sont
`wasm-control-profile-imports` pour le contrat des imports et
`wasm-control-profile-memory` pour le contrat de mémoire. L’issue conserve
`wasm-control-unsupported-profile`, le code de sortie 2 et `stdout` vide.

When the signed module passes signature verification but fails a classified
submission ABI check, the diagnostic writes a `capabilities` line before the
final outcome. The fixed codes are `wasm-control-profile-imports` and
`wasm-control-profile-memory`. The outcome retains
`wasm-control-unsupported-profile`, exit status 2 and empty `stdout`.

Les lignes concernent un seul processus. Le parent peut les rattacher à
son reçu de commande. Elles excluent les chemins, labels, identifiants
d’appel, module, clé et signature. L’horodatage est celui de l’hôte en
millisecondes Unix, ou `null` lorsqu’il est indisponible. Le diagnostic reste
sans effet sur le verdict si `stderr` ne peut pas être écrit.

The lines describe one process. Its caller may correlate them with the
command receipt. They omit paths, labels, caller-provided identifiers, module
bytes, key and signature. The host clock supplies Unix milliseconds, or
`null` when unavailable. A failed diagnostic write leaves the verdict intact.
This standalone command writes to the caller's stderr. It does not publish
to the Authority Admin log.
