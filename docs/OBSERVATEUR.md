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

1. **Voir ce qui sera envoyé** affiche le texte exact, le modèle et le montant réservé. Rien ne part.
2. **Envoyer à l'IA** envoie ce texte une seule fois. Si les faits ont changé, l'envoi est refusé et il faut refaire l'aperçu.

La question contient la fiche, le mécanisme, les scénarios importés et, si vous l'avez analysé, des extraits du journal. Elle ne contient ni la consigne, ni la commande, ni l'espace de travail de l'agent. Relisez les extraits : un agent a pu y écrire une donnée sensible.

La réponse est refusée en entier si elle change le verdict, cite une source absente ou contient des balises. Elle n'est pas conservée. Le montant réservé reste compté même en cas d'échec, car le fournisseur a pu travailler. Un travail soumis à une politique de confidentialité, ou une préparation IA mise en quarantaine, interdit l'envoi.
