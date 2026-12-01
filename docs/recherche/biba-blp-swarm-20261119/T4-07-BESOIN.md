# T4.07 Validation des formats du sas

## Expression du besoin initial

La pièce 4, lignes 205 à 207, propose le fuzzing des formats JSON, Protobuf et des messages authentifiés. Le dossier de recherche reprend la demande dans RECHERCHE.md, entrée T4.07, et cite R12 et S6. L’objectif est de qualifier les parseurs effectivement exposés par le moteur Rust sur des données isolées. La vérification doit associer chaque entrée à un verdict attendu et, sur un parcours capable d’agir, observer l’état métier après refus.

## Résultat attendu pour le premier incrément

Fournir un exécutable Rust de contrôle hors ligne pour l’interface JSON PAEA existante. Il appelle le même décodeur de document que la CLI de promotion Git et utilise les vecteurs versionnés de PAEA. Le contrôle vérifie les octets et l’empreinte attendus d’une entrée admissible, le refus d’entrées incompatibles avec le schéma, et la réussite du témoin après chaque refus. Un écart donne un verdict d’échec et un code de sortie non nul. Les journaux affichent le début du contrôle et le verdict, ainsi que la première occurrence, le nombre de répétitions et le dernier contexte pour chaque motif d’écart.

Le contrôle porte sur les données JSON en mémoire. La vérification de la préservation d’un état métier après refus relève d’un parcours d’intégration distinct. La couverture Protobuf, celle des messages authentifiés et le résultat d’une campagne de fuzzing restent non établis.

## Vérification et responsabilité

- **T407-1**. Exécuter le contrôle Rust sur les vecteurs conservés et vérifier les verdicts et leurs dénominateurs.
- **T407-2**. Injecter des résultats synthétiques dans le rapporteur et vérifier le premier contexte, le décompte et le dernier contexte. La commande doit échouer si une assertion échoue.
- **T407-3**. Conserver les sorties brutes sur le Toshiba SWARM, qualifier le candidat sur son commit, puis présenter le résultat à Swarm 00. L’intégration exige les contrôles de la branche cible et une revue. Swarm 00 conserve la responsabilité de l’acceptation de la mission.

Les sources de référence sont le contrat PAEA, les fonctions `decode_document` et `canonicalize`, la CLI `paea_promote` et les vecteurs `tests/fixtures/paea/contract-v1.json`.

## Commandes du contrôle

```sh
cargo test --locked --offline --manifest-path rust/Cargo.toml -p swarm-protection-contract --example paea_json_conformance -- --nocapture
cargo run --locked --offline --manifest-path rust/Cargo.toml -p swarm-protection-contract --example paea_json_conformance
```

Les commandes utilisent les profils Cargo test puis dev, avec les dépendances verrouillées. Préparer les temporaires sur le Toshiba vérifié et conserver les sorties complètes et codes de retour. La commande nominale doit rendre `verdict=PASS checked=70 failed=0` pour les quatorze vecteurs actuels et cinq assertions par vecteur. Toute variation du corpus exige de revoir le dénominateur. Le test du rapporteur utilise un motif d’erreur synthétique trois fois et exige deux répétitions, la première et la dernière occurrences.

Les nombres de vecteurs et d’assertions sont des données de test. Le code du rapporteur regroupe les écarts par code public et utilise des contextes générés localement. Le premier échec bloque les contrôles dérivés du même témoin. Le contrôle produit un code de sortie non nul pour un écart ou une erreur d’écriture, y compris à la vidange. Il n’introduit aucun paramètre opérateur ni règle de décision dans le runtime.

Le test `flush_failure_overrides_a_nominal_verdict` vérifie le contrat de
sortie de la commande. Si la vidange échoue après l’écriture du verdict
nominal, le code de sortie reste en échec et `stderr` reçoit le code fixe
`report-output`. Une automatisation doit vérifier le code de sortie en plus
du verdict écrit sur `stdout`.

The `flush_failure_overrides_a_nominal_verdict` test covers the command's
output contract. A flush failure after writing the nominal verdict still
returns a failing exit status and reports the fixed `report-output` code on
`stderr`. Automation must check the exit status as well as the verdict on
`stdout`.

## État du candidat au 30 novembre 2026

Les cinq vérifications de l’oracle Python et le contrôle de formatage Rust réussissent. Le schéma accepte 14 témoins et refuse les 28 variantes attendues. Le garde de stockage rend 73 avant le compilateur. Le disque hôte dispose d’environ 3,3 Go pour une réserve de 21,47 Go. T407-1 et T407-2 attendent une compilation admise. T407-3 reste ouvert pour la qualification, la revue et l’intégration. Les preuves locales figurent dans `/run/media/fpizzi/SWARM/swarm-evidence/t407-rust-20261130.O4fUQx64`.

La CI ciblée `paea-json-conformance.yml` réutilise le parcours de PR du dépôt et Rust 1.96.0. Elle vérifie les mêmes tests et le verdict exact de l’exécutable, avec résolution verrouillée des dépendances sur le runner. Le contrôle local reste soumis à la réserve hôte.

## Refus JSON sur le parcours de règlement fictif

Le cas `delivered_settlement_refuses_invalid_json_without_business_mutation` exerce
la CLI publique `paea settlement-call` sur deux racines neuves et séparées.
Une réconciliation valide établit une dette et l’absence d’effet. Le document
JSON tronqué reçoit le code de sortie 2 et `protection-document-invalid`, avec
une sortie standard vide. Une connexion SQLite distincte en lecture seule
compare toutes les lignes et colonnes des tables métier des dettes et des
effets, dans l’ordre de leurs clés. Le fichier Trust est comparé octet pour
octet. Avec les mêmes racines et le document valide, le règlement fictif
produit exactement un effet durable et conserve les termes de la dette.

La recette `paea-settlement-invalid-json.json` exécute le cas nommé. Le job CI
`checks` vérifie en plus l’empreinte de l’exécutable construit, la présence du
témoin d’emplacement des racines et les verdicts. La fixture utilise une
identité simulée. La preuve porte sur le registre fictif et le fichier Trust
de cette fixture.
