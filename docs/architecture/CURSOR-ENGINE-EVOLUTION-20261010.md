# Évolution du moteur Cursor — lancement APEX du 10 octobre 2026

## Statut et périmètre

Le 12 octobre, l'utilisateur demande de poursuivre le développement directement
dans le dépôt avec Codex seul, sans Claude ni orchestration de la mission par
Swarm. La mission est conservée en pause. Le
[plan de reprise directe](../plans/engine-cursor-contract/developpement-direct-20261012.md)
conserve T1 à T8, les critères et la distinction entre vérification locale,
recette réelle et acceptation historique. Les contrôles restent nécessaires au
développement ; les phases natives ne conditionnent plus ses modifications.

Ce document accompagne le [plan d’évolution](../plans/engine-cursor-contract/evolution-20261010.json).
Il distingue la décision consolidée, les composants vérifiés localement et la recette réelle encore requise ; la conformité n’est pas acquise.
Le [contrat JAN/FEB](CURSOR-ENGINE-CONTRACT.md) conserve les deux publications
Cursor de janvier et février. Le corpus récent, Cursor prioritaire, se trouve
dans les [fiches de recherche](../publications/20261005-cursor-moteur/article-scientifique/fiches-lecture.md).

La préparation initiale `prep-a9d06c4844e9da0563731f85` est conservée. Son
rattachement à `w-fff7368010d114f6e2578985` était incompatible : cette mission
vise une finalisation ciblée depuis un ancien candidat, sans nouvelle exploration
globale. Elle reste intacte, avec ses tâches acceptées et ses compteurs. La présente
évolution constitue un objectif distinct ; elle ne remplace aucune tentative en échec.

## Décision T1 consolidée le 13 octobre : hiérarchie continue et cycles explicites

Le choix de développement est une hiérarchie continue de responsables de
périmètre, avec jugement global explicite et renouvellement du contexte racine.
Cette décision formalise la composition déjà présente dans les sources ; elle
reste soumise à la recette et à la revue indépendante T7. Elle n'est pas une
acceptation de livraison ni une nouvelle autorisation d'exécution.

### Alternatives examinées

| Axe | Cycles globaux avec barrière de fin | Hiérarchie continue avec points de jugement — retenue |
| --- | --- | --- |
| Correction | Un bilan global clair ; une découverte peut attendre le prochain cycle | Remises attribuées et adaptation dans le périmètre ; jugement global reste distinct |
| Reprise | Contexte renouvelé à chaque cycle ; risque de refaire les étapes sans identité durable | Révisions, événements et générations conservés ; renouvellement explicite sans remboursement |
| Débit | La barrière peut attendre la tâche la plus lente | Production indépendante et remise anticipée ; publication exclusive conservée |
| Coût | Redémarrages globaux et retransmission du contexte à mesurer | Réactivation du propriétaire et contexte reconstruit à mesurer ; aucun gain financier supposé |
| Effort | Deux niveaux d'ordonnancement à articuler avec les scopes existants | Réutilise scopes, baux et opérations existantes, avec `judge`/`renew` à la racine |
| Compatibilité | Imposer des cycles à toute mission ancienne serait une migration métier | Missions et compteurs conservés ; parcours legacy garde ses contrôles, sans équivalence automatique au nouveau protocole |

Le choix privilégie la reprise attribuée et la réactivité aux découvertes.
Le coût et l'efficacité des modèles restent inconnus sans recette réelle.
Les mesures de concurrence en fixtures établissent le chevauchement et les
attentes observées, sans démontrer une accélération ni un débit accepté réel.

### Sources primaires et adaptation à Swarm

Sources réexaminées le 13 octobre. [Janvier](https://cursor.com/blog/scaling-agents)
sépare planification et réalisation avec jugement et fraîcheur de cycle.
[Février](https://cursor.com/blog/self-driving-codebases) privilégie la hiérarchie
continue et les remises, après simplification des rôles centraux.
[Juillet](https://cursor.com/blog/agent-swarm-model-economics) insiste sur les
décisions partagées, la résolution tierce des conflits et les angles de revue.
Ces versions ne constituent pas un cahier des charges cumulatif inchangé.

Notre adaptation garde JAN-4/JAN-5 selon le besoin utilisateur : le superviseur
racine exerce le jugement métier global, le reviewer indépendant examine le
candidat, et Go valide/applique leurs décisions autorisées. Le mécanisme de
publication exclusive est un choix Swarm pour garantir la fraîcheur du candidat ;
il n'est pas attribué au système final de février. Aucun VCS personnalisé ni
résolveur IA de conflits nouveau n'est présenté comme implémenté.

Les sources complémentaires confirment des axes de comparaison, pas nos résultats :
[Google ADK](https://developers.googleblog.com/why-we-built-adk-20/) distingue
raisonnement et flux déterministe ; [OpenAI](https://openai.com/index/harness-engineering/)
relie accès à l'environnement, preuves et documentation ;
[Anthropic](https://www.anthropic.com/engineering/harness-design-long-running-apps)
évalue la séparation planification, génération et contrôle selon la tâche.
Ces résultats externes ne mesurent ni notre autonomie ni nos coûts.

### Composants, limites et migration

| Contrat | Composants existants et preuve |
| --- | --- |
| Décision racine et contexte renouvelé | `planning_judge.go`, `planning_context.go`, `planning_schema.go` ; tests du contexte réellement reçu et de `judge`/`renew` |
| Exploration et adaptation | `planning_exploration.go`, `planning.go` ; lectures Git attribuées, découverte persistée et scopes concurrents en fixtures |
| Remise avant publication | `managed_result_staging.go`, `managed_publication_lane.go`, `managed_integration.go` ; résultat immuable, refus/reprise et candidat vérifié |
| Politiques et modèle effectif | `quotas.go`, configurations Admin et route reçue par rôle ; aperçu, historique, révisions et consommateurs communs |
| Sources déplacées | Contrat [PROJECT-RELOCATION](PROJECT-RELOCATION.md) ; alias de racine autorisé, redirections internes refusées |

Le schéma 32 et la migration sont vérifiés sur base isolée. L'activation sur le
service historique est une étape distincte : contrôler les autres travaux du
processus partagé, sauvegarde et reprise compatible, puis vérifier l'effet public.
Aucune réécriture des tentatives, consommations ou preuves antérieures ne fait
partie de cette décision. Le défaut source corrigé n'est pas réputé installé.

L'observabilité eBPF reste une extension étudiée : commencer par les événements
et mesures Go existants, puis comparer un collecteur optionnel si une attente
noyau non expliquée le justifie. Il n'a pas été intégré ni activé. Il peut aider
à attribuer une attente à un PID/cgroup ; il ne remplace ni les réservations,
les droits, le contrôle de candidat ou la décision du superviseur. L'étude
ci-dessous conserve ses contraintes et sa proposition de réglages Admin.

```mermaid
flowchart TD
    O[Objectif et exigences persistés] --> P[Responsable racine]
    P --> S[Sous-planificateurs de périmètres]
    S --> W[Workers en copies Git isolées]
    W --> H[Remises au propriétaire : changements, découvertes, limites]
    H --> S
    S -->|retours transversaux| P
    W --> C[Contrôles sur candidat figé]
    C --> R[Revue indépendante du même candidat]
    R --> A[Acceptation par le moteur]
    A --> J[Jugement global explicite du superviseur]
    J -->|poursuivre| N[Contexte renouvelé, historique conservé]
    N --> P
    J -->|finir avec preuves fraîches| F[Clôture]
```

Ce schéma décrit la composition retenue. Les composants et preuves ci-dessus
identifient ce qui est vérifié localement ; son exécution cumulative avec vrai
fournisseur et revue indépendante reste à démontrer.

Dans les sources actuelles, les opérations racine `judge` et `renew` sont
raccordées au contexte et au schéma réellement reçus, puis vérifiées en fixtures.
Voir [les cycles](JUDGMENT-CYCLES.md), [le parallélisme](AGENT-PARALLELISM.md),
[le déplacement et l'appartenance](PROJECT-RELOCATION.md) et
[l'audit de clôture](../plans/engine-cursor-contract/completion-audit-20261012.md).
La composition réelle avec fournisseur et revue indépendante demeure à démontrer.

## Livrables d’architecture par lot

| Lot | Documentation obligatoire dans le même candidat |
| --- | --- |
| T1 | Matrice JAN/FEB, comparaison, décision, composants, risques et migration |
| T2 | États du juge, identités de cycle, renouvellement, persistance et rejeu |
| T3 | Exploration en lecture, périmètres, concurrence, réservations et budgets partagés |
| T4 | Remises, découvertes, publication, conflits et reprise après interruption |
| T5 | Réglages persistés, API/CLI/Admin FR/EN, provenance et routes de modèles |
| T6 | Scénarios, commandes et mesures, candidat exact, échecs et limites |
| T7 | Recette fournisseur réel, revue indépendante, couverture cumulative |

Chaque lot met à jour ce document et les contrats FR/EN pertinents. Décrire les
valeurs de politique dans la configuration persistée et l’Admin ; ne pas les
introduire en constantes Go. Distinguer limites techniques et choix réglables.

### Concurrence et dépendances

Le [contrat de traçabilité](TRACEABILITY.md) complète cette architecture : preuves
locales et reçus moteur, rôle de chaque superviseur, intégrité et événements
concurrents, avec schémas Mermaid FR/EN.
Le [diagnostic autorécursif](AUTORECURSIVE-RECOVERY.md) précise la boucle de reprise
obligatoire et les contrôles de la méthode elle-même. Les lots T3 à T7 doivent
démontrer son usage et ses effets, pas seulement ajouter des consignes.

Le [contrat de parallélisme des agents](AGENT-PARALLELISM.md) documente les besoins,
les contraintes, l’admission, la supervision et les preuves avec six schémas
Mermaid ; une [version anglaise](../en/AGENT-PARALLELISM.md) l’accompagne.

La mission adoptée reste une chaîne T1 → T7. La
[précision sur le parallélisme](../publications/20261005-cursor-moteur/dossier-recherche/revisions/20261010-parallelisme-plan.md)
demande à T3 de justifier les dépendances et de démontrer une adaptation persistée
du graphe, à T6 de mesurer le chevauchement et le débit, et à T7 de l’observer
avec fournisseur réel. Ces attentes complètent les remises des lots existants ;
elles ne démontrent pas un parallélisme déjà disponible dans cette mission.

## Précondition de lancement corrigée

La reprise après les expirations du vérificateur et du responsable est décrite
dans [le contrat de surveillance d’activité](PROVIDER-LIVENESS.md). Les appels
actifs héritent d’une politique réglable dans Admin ; la durée totale est facultative,
le silence est surveillé et la réservation du responsable est renouvelable.

La conversion publique d’une préparation peut recevoir `organization.repository`
avec `path` et soit `committed_only`, soit `include_dirty` explicite. Elle utilise
le mécanisme Git géré existant : instantané figé et copie distincte par tentative.
Elle exige une validation automatique explicitement autorisée et conserve la
revue indépendante obligatoire. Elle ne committe ni ne modifie le HEAD du dépôt
source. Le plan, l’organisation et le démarrage restent des opérations distinctes.

Les contrôles automatisés assurent les vérifications mécaniques annoncées ;
la revue indépendante doit examiner la couverture sémantique des critères et
refuser les preuves insuffisantes. Un test de régression n’est pas une preuve
d’autonomie ni une recette fournisseur réel. Les échecs historiques de la suite
globale restent visibles ; leurs manifestes ne doivent pas être falsifiés.

## Frontière de preuve entre producteur et vérificateur

Le vérificateur reçoit le contexte composé par le moteur, sans accès aux outils
ni à la copie du producteur. Le [correctif global de transmission des preuves](REVIEW-EVIDENCE.md) joint les
fichiers déclarés dans `delivery.criteria[].evidence`, même inchangés. Le manifeste
`docs/TASK-ID.review-context.json` permet de déclarer ces sources :
`managedReviewSourcesByTask` charge les blobs complets depuis le candidat testé,
avec chemin, objet Git et SHA256 ; `managedReviewContext` les joint dans `sources`.
Les entrées invalides ou trop grandes sont refusées sans troncature. Le
[guide de reprise](../ATTEMPT-RECOVERY.md#donner-au-vérificateur-les-sources-du-candidat)
donne le format et les limites applicables.

Le cas T1 du 10 octobre montre deux refus `unknown` avant une réparation externe
explicite du dossier. La [note de recherche](../publications/20261005-cursor-moteur/dossier-recherche/revisions/20261010-refus-contexte-revue.md)
conserve la chronologie et distingue une source citée d'une source reçue.
`planning revise-recovered-result` enregistre l'acteur, l'arbre examiné, le résultat
remplacé et le refus précédent ; la nouvelle preuve exige de nouveaux contrôles
et une revue fraîche. Les tentatives et plafonds restent inchangés. Cette
réparation manuelle ne prouve pas une récupération autonome par le responsable.

La correction commune du moteur et des consignes est distincte du candidat figé
de la mission. T5 doit intégrer cette correction et vérifier son diagnostic
dans le résultat géré, avec documentation FR/EN. Une transmission complète ne garantit ni
un verdict favorable ni la conformité JAN/FEB.

## Publication et fraîcheur des phases du plan

La [publication des phases du plan](MANAGED-PLAN-GATES.md) corrige également
une acceptation T1 inutilisable par T2 : le moteur doit reprendre les phases
persistées plutôt qu’affecter la livraison à tous les contrôles. La
requalification publique conserve le résultat et les preuves précédentes,
puis exige de nouveaux contrôles et une revue indépendante.

## Extension demandée : observabilité eBPF

L’utilisateur demande d’étudier eBPF pendant le lancement. T1 compare son apport
à l’instrumentation Go existante : attentes d’ordonnancement, activité disque et
réseau, cycle de vie des processus agents. Relier les mesures noyau aux identités
mission/tâche/tentative via les PID, leurs descendants et, si disponibles, les
cgroups. Les décisions du planner, tokens et verdicts restent des événements du
moteur ; les métriques noyau ne permettent pas d’en déduire la réussite.

Option étudiée, non implémentée : collecteur Linux optionnel utilisant
[`cilium/ebpf`](https://ebpf-go.dev/), séparé du moteur et relié par un transport
local. Le moteur fonctionne sans collecteur. Documenter capabilities nécessaires,
détection des fonctionnalités, disponibilité BTF selon les sondes, pertes de
mesures, nettoyage des sondes et coût comparé avec/sans collecte. Activation,
sélection des sondes, échantillonnage et rétention sont des politiques persistées
exposées dans Admin FR/EN. Aucune activation privilégiée n’a été effectuée.

Observation locale au lancement : noyau `6.17.0-41-generic`, BTF lisible dans
`/sys/kernel/btf/vmlinux`, session utilisateur UID 1001. Cela ne prouve ni les
permissions de chargement ni la disponibilité de toutes les sondes.
Sources primaires consultées : [présentation eBPF](https://ebpf.io/what-is-ebpf/)
et [guide eBPF en Go](https://ebpf-go.dev/guides/getting-started/).

### T3 : exploration et adaptation des tâches futures

Le planificateur demande une lecture par l’opération `explore`, dans sa décision
réservée : `id` identifie la requête et `deliverable` contient le JSON du mode
`list` ou `read`, le commit accepté exact et le répertoire ou les fichiers.
Le moteur lit l’arbre Git immuable, puis conserve dans un événement les sources
entières, leurs empreintes, le périmètre, la génération et la révision observée.
Il ne lance aucune commande proposée par l’IA et ne modifie pas le dépôt.
Le planificateur reçoit ces originaux lors d’une activation suivante.

La capacité provient du transport existant du rôle, après ses méthodes et ses
instructions effectivement transmises. Il n’existe pas de nouveau plafond de
lecture arbitraire : une pièce entière hors capacité est refusée avec sa cause.
La lecture complète doit être transmissible avant la décision persistée ; une
source attachée n’est ni comprise ni validée par ce seul fait. Une nouvelle base
acceptée rend les anciennes découvertes historiques, sans effacer leurs octets.

`revise-dependencies` permet au superviseur de modifier uniquement les dépendances
d’une tâche future `todo`, sans tentative et dans son périmètre. Le tableau est
explicite, y compris vide. Le moteur vérifie le graphe sans cycle, les identités,
le bail, l’absence de processus et de préparation déjà réservés pour cette tâche.
Les critères, exigences, budgets et résultats des autres tâches restent intacts ;
l’ancien et le nouveau graphe sont attribués dans un événement. Modifier l’ordre
ne vaut jamais acceptation du résultat dont la dépendance a été retirée.

Le raccord Rust transmet cette décision dans la transaction du superviseur en
conservant les dépendances existantes d’autres périmètres et en refusant tout
nouvel ajout hors du périmètre propriétaire. La mission réelle a révélé un cas
couvert depuis la fusion : un prérequis inter-périmètres attaché avant le
premier claim du périmètre propriétaire rend ce claim impossible (le contrat
de contenance refuse le graphe observé), et la décision qui retirerait ce
prérequis exige le bail de ce même périmètre. Le superviseur racine peut donc
réviser les dépendances d’une tâche future d’un périmètre enfant direct ;
toute nouvelle dépendance reste confinée au périmètre de la tâche, jamais à
celui de l’appelant. La décision laisse inchangés les
critères et la politique de validation, puis inscrit les listes précédente et
nouvelle dans l’événement. Les réservations de préparation, de production et
de revue restent opposables. La qualification de ce raccord est suivie dans le
DAT BIBA avant son emploi sur la mission réelle.

Le contrôle `planning.budget-extend` complète ce parcours : quand le budget de
décisions ou d’activations d’une mission vivante est épuisé, aucune opération
supportée ne l’étendait, ce qui bloquait toute décision structurelle du
superviseur. L’opérateur racine peut désormais relever les compteurs globaux
`max_activations` et `max_decisions` (zéro laisse une dimension inchangée) ;
toute valeur inférieure ou égale au plafond enregistré est refusée, sans baisse,
réinitialisation ni remboursement. L’opération révoque tous les baux comme la
pause, attribue l’ancien et le nouveau budget dans un événement
`operator_budget_extension`, et n’admets par elle-même aucune activation ou
décision : les contrôles d’admission habituels restent applicables. Aucun
plafond caché n’est ajouté ; les invariants de cohérence du planning (usage ≤
plafond) restent la seule borne. Le refus d’une déclaration de périmètre autre
que `root` précède toute mutation.

Le contrôle `planning.model-reannounce` traite le cas d’une politique modèle
sauvegardée qui ne désigne plus un modèle annoncé par le catalogue local
(par exemple un modèle retiré chez le fournisseur entre l’attachement et un
claim). La politique sauvegardée reste la seule source : l’opérateur la révise
d’abord par le parcours Admin existant (`providers policies preview|apply`,
`POST /api/v1/provider-policies`), qui valide chaque niveau contre le
catalogue courant. Le contrôle re-observe ensuite la configuration
sauvegardée (lecture seule, même réservation que les claims), met
`PlanningState.provider_digest` et `model_route` au niveau de l’observation,
révoque tous les baux comme la pause et inscrit un événement
`provider_model_reannounce` avec les modèles précédent et annoncé. Il refuse
en pure (le moteur fournit la racine), en cas de mission sans fournisseur
sauvegardé et si la requête nomme un fournisseur différent de celui
sauvegardé. Aucun appel fournisseur, lancement d’agent ou admission de
catalogue ne démarre par lui-même ; les refus de re-observation typés
(`agent-model-choice-not-announced` quand la politique sauvegardée désigne
encore un modèle masqué, par exemple) remontent tels quels. Un claim
postérieur re-observe la même configuration et ne voit plus de divergence
`planning-claim-model-changed` tant que la politique reste identique.

```mermaid
flowchart TD
    P[Superviseur reserve et demande une lecture] --> G[Moteur lit le commit accepte]
    G --> E[Evenement avec originaux et attribution]
    E --> R[Activation suivante recoit la decouverte]
    R --> D[Superviseur decide les dependances futures]
    D --> V[Moteur verifie droits et graphe sans cycle]
    V --> T[Tache future admissible sous ses controles]
    T --> A[Revue et acceptation restent requises]
```

Deux sous-superviseurs peuvent détenir des baux différents simultanément.
Chaque décision conserve son périmètre et sa génération ; la transaction atomique
conserve les compteurs propres, ceux des ancêtres et le budget partagé. Les
régressions font chevaucher deux vrais sous-processus de fournisseurs déterministes,
vérifient les réservations, le refus d’un troisième créneau hors budget, la pause,
le rejeu et la conservation après réouverture. Elles ne prouvent pas l’autonomie
de deux fournisseurs IA réels ; cette recette reste à T7.

Cette évolution T3 a été développée et qualifiée en copie isolée, puis composée
dans le dépôt courant avec le juge développé en T2. Les contrôles du candidat
T3 ont réussi, mais sa revue indépendante n'a pas abouti : sa présence dans le
code ne vaut pas acceptation de T2 ou T3. Le dernier état public observe T3
dépendante de T1, T4 dépendante de T2 et T3, et la mission en pause à la révision
839. La reprise directe conserve ces preuves historiques.

### Revue et identité d'une nouvelle tentative

Une nouvelle production archive l'avis précédent, conserve les dépenses et
réinitialise la coordination de revue propre à l'ancien candidat. Une revue
encore active ou en file interdit cette nouvelle production. Pour les anciens
états qui ont conservé un avis courant par erreur, le précontrôle reconnaît
uniquement un avis terminé lié à une tentative antérieure de la même tâche.
Une lecture d'inventaire reste sans écriture ni appel ; l'archivage accompagne
ensuite une décision ou une réservation validée dans sa transaction.

Une tentative inconnue, un avis inachevé ou celui de la tentative actuelle reste
bloquant. L'avis historique ne devient jamais une preuve favorable du nouveau
candidat. Le journal d'une réparation retrouve son avis par producteur et
tentative, même après archivage, sans le rétablir comme revue courante.

```mermaid
flowchart TD
    N[Nouvelle production demandée] --> A{Revue active ou en file}
    A -->|Oui| B[Refus sans nouvelle tentative]
    A -->|Non| H[Ancien avis conservé en historique]
    H --> P[Nouvelle tentative et coordination distinctes]
    P --> C[Contrôles sur le nouveau candidat]
    C --> R[Revue fraîche du même candidat]
```

### T4 : reprendre une préparation automatique conservée

Le [contrat de parallélisme](AGENT-PARALLELISM.md) décrit également la conservation
anticipée d'un résultat terminé pendant la revue d'un autre candidat : les
gardes sont partagées, le résultat est immuable et la publication reste exclusive.
Ce gain de remise est vérifié en fixture concurrente avec détection de courses ;
il ne constitue pas une mesure de débit avec fournisseurs réels.

Le conducteur peut reprendre une copie préparée dont la réservation d'agent n'a
pas abouti, uniquement lorsque la demande sauvegardée porte une origine
automatique et un conducteur identifié. Il conserve l'identifiant de lancement,
les fichiers de la copie, les paramètres gelés et la référence Git. Le conducteur
courant doit posséder un bail frais ; une reprise après redémarrage peut donc
changer son identité sans transformer l'origine en demande de l'opérateur.

La reprise passe par les mêmes vérifications transactionnelles que le lancement :
mission autorisée, mode autonome, pause, droits, fournisseur, créneaux, budget,
dépendances et contrat de la copie. Une préparation de l'opérateur reste soumise
à `resume-launch`. Une intention ancienne sans conducteur attribuable exige
aussi une reprise explicite. Un refus conserve la copie et ne crée ni agent,
tentative ni dépense. Le journal de lancement distingue le conducteur de
l'opérateur local.

```mermaid
flowchart TD
    P[Copie préparée conservée sans agent] --> O{Origine automatique attribuée}
    O -->|Non| U[Reprise explicite par utilisateur]
    O -->|Oui| L{Conducteur courant et droits frais}
    L -->|Refus| C[Copie et historique conservés]
    L -->|Valide| R[Réservation de la même identité]
    R --> A[Agent lancé dans la copie conservée]
    A --> V[Contrôles et revue du résultat]
```

Les régressions emploient une base isolée et un fournisseur déterministe. Elles
prouvent la reprise de réservation et son attribution, pas l'autonomie d'une IA
réelle. La mission historique reste en pause pendant le développement direct.

### T5 : politique de cycles réglable

Le [contrat de jugement global](JUDGMENT-CYCLES.md), disponible en FR/EN,
documente la liaison entre contexte reçu, opérations structurées `judge`/`renew`,
décision sous bail et nouvelle activation. La racine décide ; le moteur conserve
et applique sous ses contrôles, sans jugement implicite ni remise à zéro.

Le plafond de cycles du juge global est enregistré dans `JudgeState.MaxCycles`.
Il est visible et modifiable depuis **Admin → Réglages du moteur** et la vue
des budgets. `GET /api/v1/quotas` et `quotas show` exposent les mêmes valeurs,
consommations, bornes techniques et dernière autorisation ; aperçu et application
utilisent la révision commune de la mission. `limits.judge_cycles` omis conserve
la valeur existante, une valeur positive fixe un plafond, `0` signifie aucun
plafond de cycle. Les plafonds d'appels et de dépenses restent distincts.

Une nouvelle mission n'hérite plus d'un plafond implicite de vingt cycles. Les
missions existantes conservent exactement leur configuration. Une modification
ne rembourse ni cycle ni appel, ne supprime aucun verdict et ne relance aucun
agent. Elle est refusée si un responsable ou une revue détient encore sa
réservation, si la révision est périmée ou si un plafond positif est inférieur
au nombre de cycles déjà ouverts. La restauration utilise le même aperçu et
les valeurs historiques, sous ces vérifications courantes.

Le schéma de stockage 32 protège cette sémantique et les valeurs avant/après
de l'autorisation contre un ancien décodeur. La migration sauvegarde la base et
ne réécrit aucun corps de mission. Elle a été vérifiée sur une base isolée ;
aucune migration de la mission historique n'est déduite du développement.

```mermaid
flowchart LR
    U[Admin ou CLI : politique choisie] --> P[Aperçu sans écriture]
    P --> V[Révision, droits, consommations et réservations]
    V --> A[Valeurs et autorisation persistées]
    A --> J[Renouvellement utilise cette politique]
    J --> H[Cycles et verdicts historiques conservés]
```

### Réservation et fournisseur effectif du superviseur

Après une sélection explicite de modèle sur un périmètre, le contrôle de quota
de la réservation utilise ce fournisseur effectif, comme le lancement. Un délai
du fournisseur par défaut ne bloque pas un autre fournisseur choisi ; le délai
du fournisseur réellement choisi interdit la réservation sans consommer de budget.
La sélection d’un sous-superviseur reste propre à son périmètre. Le fournisseur
par défaut, les autres délais, les compteurs et les réponses historiques demeurent
intacts. Un replay de réservation déjà appliquée ne crée aucun nouvel appel.

Le défaut est reproduit sur une base isolée avant correction : réservation
refusée sur le mauvais fournisseur et réservation autorisée malgré le délai du
fournisseur choisi, pour racine et enfant. Les six variantes de sélection/héritage
et les régressions de quotas/modèles passent. Ce constat local ne certifie ni
la disponibilité du compte alternatif ni la reprise native de T3.

```mermaid
flowchart TD
    S[Perimetre demande] --> R[Selection explicite ou fournisseur par defaut]
    R --> Q{Quota du fournisseur effectif}
    Q -->|Bloque| W[Attente conservee sans reservation]
    Q -->|Disponible| A[Reservation atomique du perimetre]
    A --> L[Appel sur la meme route gelee]
```
