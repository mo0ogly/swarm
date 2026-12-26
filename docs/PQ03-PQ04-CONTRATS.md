# PQ03 & PQ04 — Contrats purs de divulgation des sorties et d’ordonnancement d’effet E1

[English](en/PQ03-PQ04-CONTRATS.md)

Ces deux modules `#![forbid(unsafe_code)]` de `swarm-protection-contract` formalisent de manière pure et déterministe les frontières de décision de **PQ03** (matrice O-D des sept sorties de préparation) et **PQ04** (accord exact, ordre retrait/engagement et rapprochement d’un grand livre d’effet indépendant E1). Ils n’exécutent aucune IO, n’authentifient aucun appelant et ne confèrent aucune autorité d’exploitation (`operational_authority_established = false`).

## PQ03 — `swarm_protection_contract::output_disclosure`

`evaluate_output_disclosure` contrôle sept surfaces explicites (`ProviderCli`, `ProviderHttp`, `CliReturn`, `WebResponse`, `HistoryDialogue`, `UserDiagnostics`, `InternalTraces`) avant toute émission d’octets :
- validité et fraîcheur exacte de la révision de politique (`PolicyRevisionInvalid`, `PolicyRevisionStale`) ;
- destination canonique vérifiée, sans espaces superflus ni caractères de contrôle (`DestinationUnverified`) ;
- validité syntaxique des compartiments d’étiquette et d’habilitation (`InvalidLabel`) ;
- habilitation active et non retirée (`ClearanceWithdrawn`, jamais réactivée par restauration) ;
- exclusions fail-closed **universelles sur les sept surfaces** : secrets/contenus bruts (`SecretOrRawForbidden`), révision retirée (`RevokedRevisionForbidden`) et prompt privé non admis (`PrivatePromptForbidden` ; une requête fournisseur admise porte `admission_present: true` et `contains_private_prompt: false`) ;
- admission obligatoire sur `ProviderCli` et `ProviderHttp` (`AdmissionRequired`) ;
- dominance stricte Bell-LaPadula (niveau + inclusion des compartiments, `ClearanceInsufficient`).

Recette isolée : [pq03-preparation-outputs.json](../tools/verification/recipes/pq03-preparation-outputs.json).

## PQ04 — `swarm_protection_contract::effect_ordering`

- `AgreementBinding::validate` vérifie la représentation canonique exacte de l’accord (`intent_id`, `attempt_id`, `sink_id` non vides/sans espaces superflus/sans contrôle, `authority_version > 0`, condensats 64 ou 128 hex minuscules `action_digest` et `parameters_digest`).
- `evaluate_commitment_order` rejette les séquences `0` ou incohérentes (`OrderError::InconsistentObservation`) et sépare strictement :
  - retrait antérieur à tout démarrage d’écriture (`!write_started` → `RefusedWithdrawnBeforeCommit`) : zéro effet garanti ;
  - retrait strictement postérieur à un engagement confirmé (`CommittedPreservedPriorToWithdrawal`) : effet antérieur conservé, nouvelle tentative bloquée ;
  - ordre ambigu ou toute écriture déjà démarrée non confirmée, y compris lorsque `withdrawal_seq < commit_seq` (`UnknownReconciliationRequired`) : rejeu aveugle interdit et réconciliation E1 obligatoire.
- `reconcile_independent_effect` valide l’intégrité de chaque entrée du grand livre (`seq > 0`, unicité de `seq`, identifiants/condensats valides, `authority_version > 0`), confronte **tous** les champs liés de l’accord sur `(before_seq, after_seq]` et distingue `AbsentVerified`, `CommittedExact`, `RefusedParameterSubstitution`, `RefusedOutOfWindow`, `RefusedDuplicateCommitment` et `UnknownIncompleteObservation` (jamais de succès vide sur observation incomplète ou registre corrompu).

Recette isolée : [pq04-e1-ordering.json](../tools/verification/recipes/pq04-e1-ordering.json).

## Raccordement moteur (`swarm-engine::pq_contracts`) et CLI (`swarm-rust protection`)

- **Moteur (`swarm_engine::pq_contracts`)** :
  - `evaluate_preparation_turn_disclosure` (via `TurnDisclosureInput`) inspecte directement un `PreparationTurn` moteur, conserve `envelope_policy_revision` pour détecter toute péremption (`PolicyRevisionStale`), et force `contains_private_prompt = true` dès que `turn.prompt` n’est pas vide (`PrivatePromptForbidden`).
  - `reconcile_paea_journal_with_pq04` (Linux) exige `report.schema_version == 1`, refuse tout journal `Corrupt`, finding non vérifié ou doublon non cible (`InconsistentObservation`), remonte toute duplication ou substitution locale avant `UnknownIncompleteObservation`, refuse de convertir `Uninitialized` en `AbsentVerified`, et rejette toute divergence split-brain entre journal local et grand livre externe.
- **CLI hors ligne (`swarm-rust protection`)** : `pq03-disclosure`, `pq04-order` et `pq04-reconcile` (`--input FICHIER|- --json`) appliquent `decode_strict_json` (rejet clés dupliquées/flottants/champs inconnus), renvoient un code d’erreur sûr non nul sur entrée structurellement invalide et un verdict JSON typé (`scope: "offline-data-only"`, `operational_authority_established: false`) sur entrée valide.
- Recette d’intégration moteur + binaire CLI : [pq03-pq06-runtime-cli-wiring.json](../tools/verification/recipes/pq03-pq06-runtime-cli-wiring.json).
