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
un échec. La décision d'adoption reste dans le parcours de validation Swarm.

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
values and load, profile, or runtime errors fail. Swarm's validation workflow
retains the adoption decision.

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

La recette Unix vérifie d'abord le contrôle direct avec les entrées 7 et 8,
puis le refus technique d'un FIFO sans écrivain et la réussite après
restauration du module exact. Les codes et les flux exacts sont consignés dans
`result.json` sous `input_files`. Le cas FIFO n'ajoute aucun délai de test
propre. Suivre le processus lors de la qualification, notamment sur la base
antérieure. La partie en dépôt géré vérifie séparément les deux verdicts et
la préservation des tentatives jusqu'à la revue indépendante.

### D11 · Portée des preuves / Evidence scope

- Le `rule.wasm` historique a le SHA-256
  `0fc77d5ac56a91fb336e3a2e3c94ab48d4facd16c8471e6816bf1287a60b7210`.
  Ses octets correspondent à `MODULE` dans la recette Python. Le
  [reçu de politique](/run/media/fpizzi/SWARM/swarm-evidence/root00-biba-wasmtime-rule-5zxpzt9x/result.json)
  conserve les comparaisons des codes et des flux après retrait des espaces en
  bordure, avec les entrées 7 et 8, le même module et le fuel 100.
- The retained executable has SHA-256
  `db2e0326efed6805d5e0346cc66d049430eee0f6aa43c4cd8e38dfffe397485c`.
  Its [build input inventory](/run/media/fpizzi/SWARM/swarm-evidence/root00-wasmtime-control-native-mc1uquc8/inputs.json)
  matches the manifest, lockfile and source at base `e2854b5687150c715331c529d542946a67b08e4c`.
  The [managed result](/run/media/fpizzi/SWARM/d11managed.vk4SymE3/run/result.json)
  records a passing control on an isolated candidate pending review. The
  [manual fixture](/run/media/fpizzi/SWARM/swarm-evidence/biba-wasm-manuel.3XbDgvLA/LIVRAISON.md)
  exercises a separate memory-based ABI and epoch interruption.
- Swarm 00 doit qualifier le changement de chargeur sur un nouvel exécutable
  identifié. Le verdict géré et la revue du candidat actif restent deux
  critères séparés de D11/Q05.
