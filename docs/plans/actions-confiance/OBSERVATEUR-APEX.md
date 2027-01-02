# Plan APEX — observateur : « Pourquoi ça bloque ? »

30 décembre 2026 · [English](../../en/plans/actions-confiance/OBSERVER-APEX.md) · [Méthode APEX](../../../.claude/skills/apex/SKILL.md) · [Série SWL](SWL-SERIE-APEX-INDEX.md)

Demande de Fabrice du 30 décembre 2026 : un observateur facultatif, ouvert à la demande, qui explique un blocage, dit s'il est normal ou s'il s'agit d'une anomalie, et aide l'analyste. Il doit connaître les mécanismes Rust et tous les scénarios Swarm-Lite, de façon dynamique, et traiter aussi les blocages et les journaux des agents. Plan approuvé le même jour. Le 31 décembre, Fabrice a demandé un modèle propre au kiosque, une interface soignée, un apprentissage avec validation par l'administrateur, et des améliorations par vagues. Il valide lui-même la fusion et l'installation. Aucun essai avec un modèle réel n'est autorisé par ce document.

## Analyse

| Constat (`80a667a6`) | Conséquence |
|---|---|
| 5 834 mots stables dans les sources, dont les codes de refus | Extraits à la compilation, jamais recopiés |
| `mission_status_insights.rs` donne situation, acteur et suite | Réutilisé ; il ne nomme pas le mécanisme |
| `AttemptDiagnostic` classe les erreurs d'un agent | Réutilisé pour les agents |
| Les routes `/api/v1/assist/*` de l'ancien moteur Go manquent | Seul leur contrat de réponse sourcée est repris |

### Voies comparées

| Critère | A. Fiche calculée, puis IA facultative — retenue | B. Kiosque IA libre |
|---|---|---|
| Exactitude | Verdict issu d'états enregistrés | Cause possible inventée |
| Panne de l'IA | La fiche reste complète | Plus rien |
| Effort | Règles et familles à écrire | Faible |
| Compatibilité | Lecture seule, bibliothèque séparée | Lecture seule |

### Exigences

| ID | Exigence observable |
|---|---|
| OBS-E1 | Chaque code extrait a un mécanisme ; un code inconnu est dit « non répertorié » |
| OBS-E2 | Un nouveau code apparaît sans inscription manuelle |
| OBS-E3 | Le nombre de scénarios est lu, jamais écrit ; un import n'exige aucune compilation |
| OBS-E4 | Un diagnostic ne modifie ni la mission ni la base |
| OBS-E5 | « Anomalie probable » n'est jamais présentée comme un défaut confirmé |
| OBS-E6 | Un agent bloqué est expliqué par son état, ses erreurs et ses journaux |
| OBS-E7 | L'IA est désactivée par défaut, sans outil, et ne peut pas changer le verdict |
| OBS-E9 | L'analyse d'un journal demande le même droit que sa lecture |
| OBS-E10 | Le texte envoyé à l'IA est celui qui a été préparé, montré avant l'envoi sauf si le lecteur y renonce, et toujours consultable ; un geste donne un appel au plus |
| OBS-E11 | Le modèle du kiosque se choisit sans toucher aux IA des missions ; indisponible, il n'est pas remplacé |
| OBS-E12 | Une leçon ne sert qu'après l'accord d'un administrateur, et cesse de servir une fois retirée ou périmée |
| OBS-E13 | Un avis ne modifie ni la mission ni un verdict ; ses faits sont relus par le moteur |
| OBS-E14 | Le kiosque est utilisable en français et en anglais, dans les deux thèmes, au clavier et sur mobile |
| OBS-E8 | Un résultat Swarm-Lite n'est jamais présenté comme une preuve pour Swarm |

## Plan

| Lot | Contenu | Exigences | État |
|---|---|---|---|
| 0 | Ce plan et le suivi Obsidian | — | fait |
| 1 | Bibliothèque `swarm-observer`, catalogue des mécanismes, commande `explain` | E1, E2 | vérifié |
| 2 | Export et import des scénarios | E3, E8 | vérifié |
| 3a | Fiche de blocage d'une mission et d'une tâche | E4, E5 | vérifié sur projet d'essai |
| 3b | Fiche de blocage d'un agent et analyse de ses journaux | E4, E6, E9 | vérifié sur projet d'essai |
| 4 | Kiosque du cockpit : deux volets, schéma du mécanisme, recherche, clavier, mobile | E4 à E6, E14 | vérifié dans le navigateur ; installé le 1er janvier 2027 (dev.529) |
| 5 | IA à la demande et modèle réservé | E7, E10, E11 | vérifié avec une IA factice locale |
| 5b | Avis, leçons et écran administrateur | E12, E13 | vérifié |
| 6 | Installation, essai réel sur accord, RETEX | toutes | installé et sept missions réelles expliquées sans IA ; essai avec une vraie IA non fait |
| 7 | Défauts vus sur les vraies missions : lenteur et causes enregistrées laissées « non établi » | E4 à E6 | voir « Lot 7 » |

## Lot 7

Deux défauts sont apparus sur les missions réelles, pas sur les projets d'essai.

- **Lenteur.** Pour savoir si un journal était complet, l'analyse relisait la mission entière, une fois par agent. Elle lit maintenant une seule ligne. Le calcul du statut par le moteur reste long sur une mission très lourde ; il n'est pas modifié ici.
- **Causes enregistrées ignorées.** `causes.rs` liste les phrases et les origines d'arrêt écrites par le moteur, avec leur verdict. Un test refuse une phrase que le code Rust n'écrit plus. Les phrases de l'ancien moteur Go sont marquées comme telles.
- **Limite atteinte.** Elle passe avant les autres erreurs de l'agent, car c'est elle qui a mis fin à la tentative.
- **Limites de la règle.** Seul le début du texte compte. Une phrase reconnue complète un verdict « non établi » ; elle ne remplace pas un verdict posé. Un échec sans cause enregistrée reste « non établi ».
- **Mesure du 1er janvier 2027**, sur les sept missions réelles lues sans les modifier : 76 fiches « non établi » sur 156 avant, 3 après. La mission la plus lourde répond en 27 s au lieu de 95 s, dont environ 23 s pour le statut du moteur. La charge de la machine n'était pas identique.

## Règles

- **Bibliothèque séparée.** L'extracteur est dans `swarm-observer` : dans `swarm-engine`, chaque retouche de la CLI recompilerait le moteur.
- **Aucun fichier généré.** La fabrication officielle n'admet que des fichiers sources connus avant la compilation. L'extracteur transmet donc sa table par des variables du compilateur et déclare chaque fichier lu. La CI a refusé la première version, qui déclarait des dossiers et un fichier généré.
- **Famille d'un code.** Le plus long préfixe l'emporte ; sinon, le fichier source décide. Le test `every_extracted_code_has_a_family` refuse un code sans famille.
- **Verdict.** D'abord l'état enregistré, puis les mots du code, puis le sens habituel du mécanisme. La fiche indique toujours sur quoi il repose.
- **Journaux.** Leur texte vient d'un agent : c'est une donnée à citer, jamais une consigne à suivre.
- **Droit sur les journaux.** `/api/v1/observer` ne lit aucun journal. L'analyse passe par `/api/v1/logs/observer`, placée sous le droit `view.logs`.
- **Activation de l'IA.** Elle dépend du budget « conseil » déjà présent dans l'Admin. Aucun champ ni numéro de schéma `EngineSettings` n'est ajouté, car le 57 est disputé (avis de Swarm 00 du 30 décembre 2026).
- **Appel à l'IA.** Il reprend le client réseau du test de connexion (`call_text`), sans relance ni outil. La réponse n'est pas conservée.
- **Travail sous politique de confidentialité.** L'envoi est refusé : l'observateur n'a pas de transport classifié.
- **Apprentissage.** Un lecteur propose et un administrateur tranche. Le document `.swarm/observer-knowledge.json` est remplacé en entier, sous verrou et sous révision attendue ; le moteur ne l'interprète pas.
- **Droits.** Donner un avis relève de `missions.write` ; décider d'une leçon ou réserver un modèle relève de `settings.write`.
- **Catalogue SWL.** Il est lu, jamais modifié ici. La série SWL en reste propriétaire.

## Limites

- Un code assemblé à l'exécution n'est pas extrait.
- Une famille explique un rôle ; elle ne prouve pas qu'un refus est juste.
- Le crochet Git de création des copies ne reconnaît pas la version actuelle de `swarm.sh` (défaut déjà noté par la série SWL). À traiter avant l'installation du lot 4.
