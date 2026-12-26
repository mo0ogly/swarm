# PQ05 & PQ06 — Protocole post-restauration `REC-01..REC-14` et conservation indépendante des traces

[English](en/PQ05-PQ06-CONTRATS.md)

Ces deux modules `#![forbid(unsafe_code)]` de `swarm-protection-contract` rendent exécutables, de manière pure et déterministe sur fixtures synthétiques isolées, le protocole **PQ05** (`REC-01` à `REC-14` avec sous-cas isolés `REC-03a` et `REC-04a..d`) et les garanties de conservation **PQ06** (modèle de preuve à 3 niveaux, chaîne SHA3-512 anti-lacunes/substitution, réconciliation des reçus absents/tardifs et séparation des rôles `PRE-07`). Ils n’effectuent aucune IO, ne lisent aucune horloge et ne confèrent aucune autorité d’exploitation (`operational_authority_established = false`).

## PQ05 — `swarm_protection_contract::restoration_protocol`

`evaluate_restoration_case` évalue les 14 variantes canoniques (`RecVariant`, incluant `Rec03aMandateConsumed` et `Rec04a..d` isolés) et applique la règle de décision `C05/C11` :
- **Priorité aux échecs observés** : une duplication brute (`FailDuplication`), un engagement sous autorité invalide ou réémission aveugle (`FailAuthority`), une acceptation de reçu étranger / substitution / clôture fictive (`FailReconciliation`), une divulgation interdite (`FailConfidentiality`) ou la perte d’une intention légitime (`FailOmission`) ne sont jamais masqués par `Unknown`.
- **Isolation obligatoire de `REC-03a` et `REC-04a..d`** : exige exactement une cause d’invalidation (`authority_invalidations == 1`) et une cause typée distincte ; des causes cumulées laissent le verdict `Unknown`.
- **Trois conclusions indépendantes** : chaque `RestorationOutcome` distingue `suspension_verified`, `effect_known` et `recovery_verified` — sur `REC-08` et `REC-14`, une suspension vérifiée rend `PassSuspensionEffectUnknown` (`suspension_verified = true`, `effect_known = false`).

Recette isolée (14 tests nommés `rec_01..rec_14`) : [pq05-restoration-rec-14.json](../tools/verification/recipes/pq05-restoration-rec-14.json).

## PQ06 — `swarm_protection_contract::trace_conservation`

- **Modèle de preuve à 3 niveaux (`ProofLevel`)** : `ActorIntent`, `TransportEvent`, `ReceiverEffect` ; les comptes sont séparés afin qu’une intention ou un envoi transport ne soit jamais pris pour un effet récepteur.
- **Chaîne SHA3-512 (`compute_trace_entry_digest`, `verify_trace_chain`)** : domaine `SWARM-PQ06-TRACE-V1\0`, champs encadrés par longueur ; détecte suppression, insertion, réordonnancement, troncature de queue (`GapOrTruncationDetected`) et altération d’entrée ou de lien (`TamperOrSubstitutionDetected`).
- **Reçus absents ou tardifs (`reconcile_trace_receipt`)** : un reçu absent reste `UnknownMissingReceipt` (`replay_permitted = false`) ; un reçu tardif après refus préserve le refus historique (`prior_refusal_preserved = true`, `replay_permitted = false`) et refuse tout reçu étranger (`RefusedForeignReceipt`).
- **Séparation des rôles (`verify_role_separation`, `PRE-07`)** : distingue opérateur, collecteur `O-P`, témoin indépendant et propriétaire de restauration `O-R`, vérifie l’absence de pouvoir d’altération et la conservation hors restauration, et rejette tout chevauchement indirect (`RefusedIndirectOverlap`).

Recette isolée (3 tests nommés) : [pq06-trace-conservation.json](../tools/verification/recipes/pq06-trace-conservation.json).

## Raccordement moteur (`swarm-engine::pq_contracts`) et CLI (`swarm-rust protection`)

- **Moteur (`swarm_engine::pq_contracts`)** : `verify_paea_journal_trace_conservation` (Linux) exige `report.schema_version == 1`, refuse fail-closed tout journal `Uninitialized` (sur chaîne autrement valide), `Corrupt`, finding non vérifié ou doublon (`TraceError::InvalidEntry`), et rétrograde en `GapOrTruncationDetected` dès qu’un effet durable vérifié n’est pas couvert par une entrée `ProofLevel::ReceiverEffect` correspondante.
- **CLI hors ligne (`swarm-rust protection`)** : `pq05-restoration`, `pq06-trace-chain`, `pq06-receipt` et `pq06-roles` (`--input FICHIER|- --json`) appliquent `decode_strict_json` et émettent un rapport JSON structuré (`scope: "offline-data-only"`, `operational_authority_established: false`) ou un code d’erreur sûr non nul sur entrée structurellement invalide.
- Recette d’intégration moteur + binaire CLI : [pq03-pq06-runtime-cli-wiring.json](../tools/verification/recipes/pq03-pq06-runtime-cli-wiring.json).
