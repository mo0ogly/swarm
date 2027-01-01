# Observateur : « Pourquoi ça bloque ? »

[English](en/OBSERVER.md) · [Plan APEX](plans/actions-confiance/OBSERVATEUR-APEX.md) · [Reprendre un lancement](ENGINE-RECOVERY.md)

L'observateur explique un blocage. Il lit les enregistrements de Swarm et ne débloque rien lui-même. Il s'ouvre à la demande, dans le cockpit ou en ligne de commande.

## Lire une fiche

Chaque fiche porte sur la mission, une tâche ou la dernière tentative d'un agent. Elle répond à quatre questions : quel mécanisme agit, est-ce normal, qui doit agir, comment avancer.

| Verdict | Sens |
|---|---|
| Rien ne bloque | Terminé, ou travail en cours |
| Attente normale | Un prérequis, une file ou un départ est attendu |
| Décision humaine attendue | Une validation, une reprise ou un budget dépend de vous |
| Protection voulue | Un contrôle a refusé, comme prévu |
| Environnement ou réglage | Machine, accès, fournisseur ou configuration |
| Anomalie probable | Les enregistrements se contredisent, ou une fonction n'est pas encore portée en Rust |
| Non établi | Les enregistrements ne suffisent pas ; aucune cause n'est supposée |

**« Anomalie probable » n'est pas un défaut confirmé.** Seule la lecture du code le confirme. **Copier le dossier d'analyse** prépare un texte à relire puis à transmettre à un développeur, à Claude ou à Codex. Il contient les faits, les codes de refus et les fichiers qui les émettent.

La fiche indique la base de son verdict : état enregistré, nom du code de refus, ou sens habituel du mécanisme. Le premier est le plus solide.

Quand le moteur ne sait pas calculer le statut d'une mission, la fiche utilise ce qui est enregistré :

| Enregistrement | Verdict |
|---|---|
| Aucun prérequis ne retient la tâche, mais la mission est en pause ou la suite automatique n'est pas autorisée | Décision humaine attendue |
| Résultat remis, aucun agent n'y travaille | Décision humaine attendue |
| Limite atteinte, arrêt demandé, preuves à examiner | Décision humaine attendue |
| Revue non favorable, arrêt par la garde | Protection voulue |
| Redémarrage de la machine, dépôt Git illisible, quota du fournisseur | Environnement ou réglage |

Si le calcul du statut échoue et que le moteur ne peut pas valider les décisions enregistrées, la fiche indique que l’autorisation de la suite automatique est inconnue. Elle conserve les codes de refus, les faits lisibles et toute pause établie par le plan. Une tâche prête sans autre explication reste « non établi ». Si la lecture réussit et qu’aucune autorisation n’est enregistrée, la tâche attend une décision humaine. Une erreur d’accès ou de stockage reste bloquante.

Seul le début d'une phrase écrite par le moteur compte. Une phrase inconnue, ou citée plus loin dans un texte, laisse la fiche « non établi ».

## Agents et journaux

La fiche d'un agent reprend son état, ses erreurs classées par le moteur, ses outils et ses limites. **Analyser le journal de cet agent** y ajoute les codes de refus cités, les messages répétés et les derniers événements. Cette analyse demande le droit « Journaux ». Elle porte sur la page récente du journal ; la fiche le signale quand des événements plus anciens n'ont pas été lus.

Une attente longue n'est jamais présentée comme un blocage prouvé. Le texte d'un journal vient d'un agent : il est affiché, jamais suivi.

## Ligne de commande

```sh
swarm-rust observer explain agent-execution-context-stale
swarm-rust observer diagnose TRAVAIL --root /chemin/projet
swarm-rust observer diagnose TRAVAIL SUJET --root /chemin/projet --json
swarm-rust observer dossier TRAVAIL SUJET --root /chemin/projet
```

`explain` n'ouvre aucun projet. `diagnose` et `dossier` appliquent le contrôle de lecture du travail.

## Connaissances

- **Mécanismes.** Les codes de refus sont extraits du code Rust à chaque compilation, avec leur fichier et leur ligne. Un code assemblé à l'exécution n'est pas extrait ; il s'affiche « non répertorié ».
- **Scénarios Swarm-Lite.** Ils viennent d'un fichier importé. Leur nombre suit ce fichier, sans recompiler Swarm.

```sh
python3 -B registre-scenarios.py --json > scenarios.json
swarm-rust observer scenarios import --input scenarios.json --root /chemin/projet
swarm-rust observer scenarios show --root /chemin/projet
```

Un fichier refusé laisse le précédent en place. « Même contrôle » signifie que le catalogue SWL relie ce scénario au code observé. « Même thème » aide seulement à la lecture. Un résultat Swarm-Lite ne prouve rien pour Swarm.

## IA à la demande

L'IA est **désactivée par défaut**. Un administrateur l'active en réglant le budget « conseil » dans l'Administration ; il faut aussi une connexion API active.

1. Choisissez une question proposée ou écrivez la vôtre. Le texte exact, le modèle et le montant réservé s'affichent. Rien ne part.
2. **Envoyer à l'IA** envoie ce texte une seule fois. Si les faits ou le modèle ont changé, l'envoi est refusé et il faut reposer la question.

**Envoyer directement** saute l'étape 1 jusqu'à la fermeture de la fenêtre. Le texte envoyé reste consultable. Chaque question part seule, sans les précédentes.

La question contient la fiche, le mécanisme, les leçons acceptées, les scénarios importés et, si vous l'avez analysé, des extraits du journal. Elle ne contient ni la consigne, ni la commande, ni l'espace de travail de l'agent. Relisez les extraits : un agent a pu y écrire une donnée sensible.

La réponse est refusée en entier si elle change le verdict, cite une source absente ou contient des balises. Une pastille sous chaque phrase mène au fait cité. Le montant réservé reste compté même en cas d'échec, car le fournisseur a pu travailler. Un travail soumis à une politique de confidentialité, ou une préparation IA mise en quarantaine, interdit l'envoi.

### Modèle réservé au kiosque

L'onglet **Apprentissage** permet à un administrateur de réserver une connexion, et au besoin un autre modèle sur cette connexion. Ce choix est indépendant des IA des missions. Le modèle réservé répond seul : s'il n'est plus disponible, le kiosque le dit et n'en prend pas un autre. Sans modèle réservé, le lecteur choisit la connexion à chaque question.

## Apprentissage

```mermaid
flowchart LR
  L["Lecteur<br/>Utile, ou Inexact"] -->|"leçon proposée"| A["Administrateur<br/>accepte, corrige, refuse"]
  A -->|"acceptée"| F["Fiches semblables"]
  A -->|"acceptée"| I["Question à l'IA"]
  A -->|"retirée"| H["Historique"]
```

- **Lecteur.** Chaque fiche et chaque réponse de l'IA se note. « Inexact » demande ce qui ne va pas et, si possible, la bonne explication. Une bonne réponse peut devenir une leçon. Il faut le droit de piloter les missions.
- **Administrateur.** Il accepte, corrige, refuse ou retire, avec un motif. Il faut le droit de modifier les réglages. Rien n'est accepté automatiquement.
- **Emploi.** Une leçon s'affiche quand le même code de refus revient. Sans code, il faut le même mécanisme et le même verdict. Elle ne change jamais un verdict.
- **Vieillissement.** Si les codes d'une leçon disparaissent de Swarm, elle passe « à revoir » et n'est plus utilisée.
- **Bilan.** Les avis utiles et inexacts sont comptés par mécanisme et par modèle.

L'avis garde le mécanisme, les codes et le verdict relus par le moteur, ainsi que la réponse notée telle que le navigateur l'a transmise. Une leçon sert à toutes les missions du projet : n'y écrivez ni secret ni donnée personnelle. Un travail à lecteur autorisé refuse les avis.

```sh
swarm-rust observer feedback --input avis.json --root /chemin/projet
swarm-rust observer knowledge show --root /chemin/projet
swarm-rust observer knowledge apply --input decision.json --root /chemin/projet
```

Décision sur une leçon, puis choix du modèle (`null` le retire) :

```json
{"action":"decide","schema_version":1,"expected_revision":4,"id":"L2","status":"accepted","lesson":"Relire la tâche, puis relancer.","reason":"Vérifié"}
{"action":"set_model","schema_version":1,"expected_revision":5,"model":{"connection":"api-kiosque","model":null}}
```

`expected_revision` vient de `knowledge show`. Une révision dépassée est refusée et ne change rien. Tout est enregistré dans `.swarm/observer-knowledge.json`.

## Journaux de l'observateur

Un refus, une panne ou une réponse d'IA écartée est publié dans le [journal applicatif](architecture/ADMIN-DEBUG.md) avec son code, sans question, réponse ni identifiant. Un succès figure dans les événements `web-outcome` du serveur ; une dépense figure dans le budget « conseil ».
