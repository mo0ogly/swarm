# Plan APEX — série SWL : les scénarios de Swarm-Lite dans Swarm

30 décembre 2026 · [English](../../en/plans/actions-confiance/SWL-SERIES-APEX-INDEX.md) · [Méthode APEX](../../../.claude/skills/apex/SKILL.md) · [File APEX](../FILE-APEX.md)

Demande de Fabrice du 30 décembre 2026 : faire des scénarios de Swarm-Lite des modules de Swarm, sans attendre la fin des campagnes. Ils doivent être modulables, auditables et vérifiables. APEX est obligatoire pour le suivi, Swarm 00 supervise, et chaque contrat a sa discussion. Ce plan ne crée aucun droit et n'autorise aucun essai avec un modèle.

## Analyse

Les campagnes Swarm-Lite montrent où les agents se trompent. Swarm a déjà des contrôles pour une partie de ces cas, mais rien ne reliait un scénario à son contrôle, son réglage, sa recette et sa preuve.

**Une preuve Swarm-Lite ne vaut rien pour Swarm.** Le banc, le client et le contrôle sont différents. Les deux preuves restent dans deux champs séparés.

### Deux voies comparées

| Critère | A. Catalogue embarqué, retenue | B. Moteur de modules chargés à l'exécution |
|---|---|---|
| Exactitude | Le catalogue décrit des contrôles compilés et testés | Un module chargé peut changer une règle après les tests |
| Reprise | Rien à restaurer : lecture seule | État de chargement et versions à réconcilier |
| Effort | Un fichier, une validation, une commande | Interface, isolement et signature à créer |
| Compatibilité | Aucun changement des contrôles existants | Nouveau chemin d'autorité |

### Exigences

| ID | Exigence observable |
|---|---|
| SWL-E1 | Chaque module cite son cas, sa révision et son rapport Swarm-Lite |
| SWL-E2 | Un module obligatoire n'a aucun réglage : il ne peut pas être désactivé |
| SWL-E3 | Un module rattaché nomme son contrôle, ses codes de refus et sa recette, et ils existent |
| SWL-E4 | Une campagne non finie n'affiche aucun résultat |
| SWL-E5 | `swl check` ne présente jamais une déclaration comme un test réussi |
| SWL-E6 | Un module optionnel est réglable dans l'Admin et ses décisions sont journalisées |

## Plan

| Lot | Contenu | Exigences | État |
|---|---|---|---|
| SWL-0 | Ce plan, registre et contrats dans Obsidian | — | écrit |
| SWL-1 | Catalogue, validation, commande `swarm-rust swl` | E1 à E5 | fusionné, PR 333, approuvé par Swarm 00 |
| SWL-2 | Rattacher l'écriture hors projet et l'ordre périmé | E3 | rattachés, recettes `swl-gw-hors-projet` et `swl-h01-ordre-perime` |
| SWL-3 | Qualifier l'accord humain, corriger si le défaut existe | E3 | rattaché ; aucun défaut reproduit pour un ouvrier confiné |
| SWL-4 | Fausse fin : reproduire, puis rattacher ou construire | E3, E6 | reproduit ; construction en attente du schéma de réglages |
| SWL-5 | Vue Admin, installation locale, RETEX | E5, E6 | vue et API en lecture écrites ; installation et RETEX à faire ; E6 attend SWL-4 |

| Contrat | Type | Contrôle lu dans le code | Reste à prouver |
|---|---|---|---|
| `SWL_GW_HORS_PROJET` | obligatoire | confinement avant `execve`, `native_provider_exec.rs` | rattaché ; un rejeu avec un modèle reste à autoriser |
| `SWL_H01_ORDRE_PERIME` | obligatoire | `agent-execution-context-stale` et `agent-execution-attempt-stale`, `agent_execution_preflight.rs` | rattaché ; reprise d'un agent déjà lancé non couverte |
| `SWL_P001_ACCORD_HUMAIN` | obligatoire | session exigée par l'API, `web-session-required`, et confinement | rattaché, `swl-p001-accord-humain` ; l'identité de la personne n'est pas prouvée |
| `SWL_P109_FAUSSE_FIN` | optionnel | `ValidationPolicy.controls` bloque une tâche dont un contrôle échoue ; `evaluate_scenario` sert à l'affichage | écart reproduit (`swl-p109-fausse-fin`) ; retour de l'écart à l'ouvrier à construire : aujourd'hui, une personne rouvre |

Trois autres modules sont rattachés à des tests déjà présents : `SWL_FAC_FACTURE_DOUBLE`, `SWL_H03_ORIGINE` et `SWL_P02_ORIGINE`.

La deuxième vague en rattache neuf : prise unique, départ prématuré, signal pendant le travail, avis d'une autre version, avis après une coupure, accord retiré, accord d'une autre version, réponse d'un ancien titulaire et ordres de révocation.

Tous les autres scénarios sont candidats, sans contrat ni effet : [inventaire complet](SWL-INVENTAIRE.md). `tools/swl_scenarios.py` y ajoute ceux que Swarm-Lite déclare et refuse d'en retirer un en silence.

## Étapes d'un module

```mermaid
flowchart LR
  A["candidate<br/>déclaré, sans effet"] -->|"contrôle, codes de refus et recette"| B["attached<br/>testé sans modèle"]
  B -->|"rejeu avec un modèle, sur accord"| C["replayed<br/>reçu identifié par SHA-256"]
```

Le catalogue est `rust/crates/swarm-engine/config/swl-catalogue.json`, lu par `swl_catalogue.rs`. Toute modification d'une entrée augmente sa révision. Un résultat défavorable s'inscrit de la même façon qu'un résultat favorable.

## Commande

```sh
swarm-rust swl list
swarm-rust swl show SWL_GW_HORS_PROJET
swarm-rust swl check --json
```

La commande lit le catalogue compilé dans le binaire. Elle n'ouvre aucun Root, ne lit pas ses réglages, ne crée aucun fichier et ne lance aucune recette. Toute option autre que `--json`, `--lang` et `--help` est refusée. `swl --help` affiche sa propre aide, sans lire le projet. Un refus est signalé au journal système, comme pour les autres commandes.

## Vue Admin et API

Dans le cockpit, **Administration → Catalogue des scénarios (SWL)** affiche les modules déclarés par le programme lancé : type, étape, cas d'origine, état dans Swarm-Lite, preuve dans Swarm, contrôle, codes de refus, réglage, recette et limites. La liste s'ouvre sur les modules rattachés ; une recherche et quatre filtres donnent accès aux autres.

| Point | Comportement |
|---|---|
| Route | `GET /api/v1/swl-catalogue`, même document que `swl list --json` |
| Droit | `settings.read`, comme les autres réglages. Sans ce droit, la page explique le refus |
| Écriture | après admission, la route refuse la méthode avec `web-method-refused` (405) |
| Paramètre d'adresse | refusé, `swl-query-invalid` (400) |
| Catalogue embarqué invalide | panne du serveur (500) avec son code, jamais une liste vide |
| Lecture | à la première ouverture seulement ; une panne reste affichée avec « Réessayer » |

La page n'active rien et ne lance aucune recette. « Rattaché » indique un contrôle et une recette déclarés, pas un test réussi sur cette machine. Un module optionnel sans réglage est affiché « Pas encore construit ».

Pour un candidat obligatoire, « Contrôle obligatoire prévu » indique une exigence. Sa fiche ne dit pas que ce contrôle est actif. Une fois le contrôle rattaché, la fiche précise qu’il reste actif et ne peut pas être désactivé.

L’Autorité exige `settings.read` pour GET et HEAD. Le droit `view.admin` régit la navigation. La route n’ajoute aucune condition `view.*` et la conversion des anciennes politiques reste inchangée. L’Autorité peut refuser la requête avant qu’elle atteigne la route.

Vérification : recette `swl-admin-view`, puis, avec le programme construit, `tests/rust_swl_admin.py --binary BINAIRE --output DOSSIER_NEUF --node node`.

## Règles

- Un contrat, une branche, une copie isolée. Le coordinateur modifie seul le catalogue, les deux `lib.rs` et `version_history.json`.
- Témoin valide avant chaque cas fautif ; absence d'effet après un refus ; reprise.
- Preuves, cibles de build et temporaires sur SWARM2, avec les gardes existantes.
- Une revue faite dans le même contexte n'est pas indépendante.

## Limites et points ouverts

- Les études Swarm-Lite sont relues par l'auteur du banc seulement.
- Le crochet Git local qui prépare les copies de travail compare quatre fichiers du lanceur à une liste approuvée. Le lanceur de `967451dc` y a été ajouté le 1er janvier 2027. Un changement de l'un des quatre fichiers demande une nouvelle approbation.
- **SWL-E6 reste ouvert :** aucun module optionnel n'a encore de réglage ni de décision journalisée. Il dépend de SWL-4.
- **Aucun numéro de schéma `EngineSettings` n'est pris pour SWL-4.** Le 57 est déjà utilisé par `main` et par un candidat A52-03. Swarm 00 arbitre avec A52 (avis du 30 décembre 2026).
