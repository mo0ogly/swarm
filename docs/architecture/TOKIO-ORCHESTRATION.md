# Orchestration Tokio dans Swarm

[English](../en/TOKIO-ORCHESTRATION.md) · [Plan Biba](../plans/actions-confiance/BIBA-TRANSVERSE-APEX.md) · [Qualification ciblée](#rejouer-la-qualification-ciblée) · [Preuves D11 sur dev.380](#repères-des-preuves-dev-380)

## Ordre d’admission dans le conducteur de mission

Le conducteur tente d’abord d’admettre un worker prêt. Après un départ, il
relit l’état. Il attend que le démarrage précédent franchisse son contrôle
lié à la révision avant de tenter l’admission suivante sous la même autorité.
Le moteur garde l’ordre de la file, les dépendances, l’exclusion des espaces
occupés et la capacité configurée. Une nouvelle activation du planificateur
attend une passe sans admission, la permission de mission et la fin des
contextes workers retenus. La reprise d’un worker déjà admis conserve son
identité. Les contrôles et la revue restent des opérations distinctes sur les
preuves du résultat soumis.

Un refus d’autorité de périmètre d’une proposition native enfant conserve son
original dans le périmètre d’origine. Le même enregistrement ajoute un avis
à l’orchestrateur racine. L’avis contient l’identifiant du périmètre et le code
de refus. Le verbe d’origine, la proposition et les pièces restent dans le
diagnostic de l’enfant. Toute nouvelle prise en charge de cet enfant attend
une décision racine qui acquitte l’avis. La reprise passe ensuite par les
gardes habituelles de révision, de consentement, de droits et de budget.

## Choisir la frontière

Utiliser Tokio pour la coordination asynchrone entre composants Rust coopératifs qui peuvent partager les privilèges d’un processus. Un canal typé convient lorsqu’une tâche doit confier une opération à un propriétaire unique ou recevoir un résultat ponctuel. Réutiliser le transport existant si l’opération a déjà un propriétaire et une règle d’admission.

Un fournisseur CLI ou une commande native nécessitant une frontière de privilèges reste dans un processus séparé, avec les contrôles d’exécution appropriés. Le moteur conserve l’autorité sur le tour et l’éventuelle adoption. Les messages transportent des données et des références. Le consommateur autorisé vérifie l’instance Root, l’identité, la révision, les labels applicables et la décision au point d’effet.

## Appliquer le modèle

1. Donner la ressource et le point d’écriture à un propriétaire identifié. Modéliser les messages et résultats avec des variantes explicites et corréler chaque demande à sa tentative.
2. Pour une nouvelle file interne, définir sa capacité ou identifier la borne qui existe en amont. Choisir explicitement l’attente, le refus ou la reprise selon le contrat de l’appelant. Relier tout choix opérateur au réglage persistant, à la validation commune et au consommateur effectif.
3. Utiliser `oneshot` pour un retour ponctuel. Préserver un état durable consultable quand une opération peut survivre au demandeur. Un accusé, un effet enregistré et l’adoption correspondent à des événements distincts.
4. Définir les événements de fin par propriétaire. Spécifier les effets d’une fermeture de canal, d’un arrêt métier et d’un arrêt de service, puis vérifier la libération des ressources et le sort des opérations déjà prises en charge.
5. Associer les assertions à la révision, au profil et au binaire exercés. Favoriser des barrières observables et relire l’état public du récepteur. Conserver résultats bruts sûrs, ordre d’événements, identités, empreintes, erreurs et limites.

## Application à la préparation Web native

Le transport utilise une file `mpsc` non bornée, des permis Root et Admin et une réponse HTTP `oneshot`. Le serveur acquiert le permis avant la collecte du corps. Le retour de `/api/v1/preparations/send` décrit le tour pris en charge. Le fournisseur CLI s’exécute séparément. Le moteur enregistre la réponse candidate et le dialogue permet de la relire. L’adoption est une opération distincte. [Transport](../../rust/crates/swarm-web/src/service/transport.rs#L235) · [Route](../../rust/crates/swarm-web/src/service/preparations.rs#L206).

```mermaid
flowchart LR
  Client["Demandeur HTTP"] --> Transport["Tokio et permis Root"]
  Transport --> Moteur["Moteur et tour persistant"]
  Moteur --> Fournisseur["Fournisseur CLI séparé"]
  Fournisseur -->|Sortie| Moteur
  Moteur --> Candidat["Candidat lisible dans le dialogue"]
  Client -->|Commande distincte| Adoption["Adoption sous contrôle du moteur"]
  Moteur -->|Accusé oneshot| Transport
  Transport --> Client
```

Dans la source moteur, l’ordre des écritures sur le tour règle la concurrence entre l’arrêt et la finalisation. Si l’arrêt a enregistré `stopping` en premier, la finalisation enregistre `interrupted` et écarte la réponse. Si la finalisation a déjà enregistré un état terminal, l’arrêt sert cet état sous le contrôle de lecture applicable. [Finalisation](../../rust/crates/swarm-engine/src/root_store/preparation_call.rs#L1192-L1225) · [Arrêt](../../rust/crates/swarm-engine/src/root_store/preparation_call.rs#L1336-L1412).

Lorsqu’un worker termine sans réponse, le dialogue conserve le diagnostic
d’échec. Un diagnostic vide reçoit le code stable `preparation-call-failed`.
Un rejeu conserve l’issue terminale et son diagnostic d’origine.

La commande `swarm-rust prepare dialogue-diagnostics ID --root RACINE`
affiche les totaux de tours en échec et interrompus, après le même contrôle
d’accès que `prepare dialogue`. Ajouter `--json` pour enregistrer le résumé
structuré dans un journal. La commande ne publie aucun détail des tours.
Un refus n’écrit aucun résumé. Une erreur de sortie ne change pas le dialogue.
Le témoin CLI vérifie aussi la séparation entre une panne de vidage du résumé
sur stdout et une panne d’écriture du diagnostic sur stderr. Les deux causes
restent disponibles au lanceur et le contenu du résumé reste limité aux compteurs.
Un test CLI distinct (`preparation_dialogue_diagnostics`) lance le binaire
construit par Cargo sur un dialogue classifié : une session sans jeton, un jeton
inconnu et un lecteur authentifié sans habilitation sont chacun refusés avec une
sortie standard vide, si bien que les compteurs eux-mêmes ne sont pas révélés ;
le lecteur habilité reçoit les seuls compteurs et les octets de la base ne
changent pas. C’est une preuve de fixture, pas une qualification d’une instance
installée.

Sur dev.380, les fixtures avec fournisseur inerte ont vérifié le nominal, l’arrêt avec sortie retenue, le refus de saturation avec reprise explicite et la persistance après déconnexion. La qualification ciblée a aussi observé un arrêt qui conserve un candidat déjà enregistré, puis un arrêt qui interrompt un tour après drainage des octets du fournisseur mais avant publication. Le drainage ne situe pas la fin du parsing ni le dernier contrôle avant le commit. Le périmètre général D11 dépend de preuves propres à chaque frontière. [Preuves D11 sur dev.380](#repères-des-preuves-dev-380).

## Rejouer la qualification ciblée

La [recette preparation-web-stop-order](../../tools/verification/recipes/preparation-web-stop-order.json) sélectionne uniquement ces deux ordres. Préparer un binaire natif qualifié, un checkout ou une copie de sources isolée avec une zone de fixtures valide et un répertoire de sortie privé admis. Le lanceur utilise Linux, Python 3 et `ss` d’iproute2. Définir `SWARM_PREPARATION_UI_BINARY`, `SWARM_PREPARATION_STOP_ORDER_SHA256`, `SWARM_PREPARATION_STOP_ORDER_PARENT` et `SWARM_PREPARATION_STOP_ORDER_RESERVE_BYTES` avant d’appeler [le lanceur de recettes](../../tools/verification/README.md). Conserver l’identification du build, le reçu de recette et le dossier du parcours HTTP et CLI.

## Qualification P1.1 du 22 novembre 2026

Binaire normal `v0.1.1-dev.390`, SHA-256
`99433f0f8274cf2bd45b4db43cbb7b11f1bd7b1acad4a51d318a0b5d3a042ec2`,
commit déclaré `71e84be8b49dad2e6868aec9cdfb5293ece36c58`, `modified:true`.
Les lignes ci-dessous concernent cette image et des programmes locaux inertes.
Le commit déclaré porte sur l'image Swarm. Le commit du candidat produit par
les workers est indiqué séparément dans ORCH-06.

| Critère | Résultat et portée |
| --- | --- |
| ORCH-01 | PASS. Deux permissions de démarrage en espaces disjoints alors que l’entrée concurrente de planification racine reste en attente. |
| ORCH-02 | PASS sur la fixture. Le conducteur planifie sans worker admissible. À état inchangé, la commande de planification retourne `idle`, sans nouveau lancement ni exécution du contrôle configuré. Le témoin positif du contrôle crée le marqueur attendu. |
| ORCH-03 | PASS sur la fixture. Pause, reprise consentie et retrait confirmés. La demande de reprise après retrait refuse avec `mission-consent-required` et le Work relu est identique. |
| ORCH-04 | PASS sur la fixture. À deux créneaux les deux workers indépendants sont actifs ensemble. À un créneau le second attend sur `mission-agent-slots-occupied`, puis démarre après achèvement du premier. C déclare A comme prédécesseur. Les sources effectives rattachent le refus de revue de C au contrôle de cette dépendance. Une variante à deux créneaux retourne un blocage FIFO sur espaces recouvrants jusqu’à la sortie du premier worker. |
| ORCH-05 | PASS sur la fixture. Deux périmètres arbitrent. Le refus d’autorité du second remonte à la racine, puis le sous-orchestrateur reprend sous son mandat d’origine. |
| ORCH-06 | PASS sur les fixtures. Sur le candidat `955bc170be7bcd6b141d49e0071448de57c1ed5a`, le refus sur dérive et le rejeu n’ajoutent ni revue ni réservation. Sur le candidat `c2af453b3dc15d18e85e8cc4e530806db4dd115b`, un changement d’entrée effective invalide la première revue. Les nouveaux contrôles portent sur l’entrée changée et une nouvelle revue permet la publication. Le rejeu restitue la publication enregistrée. |

Les reçus se trouvent sous `/run/media/fpizzi/SWARM/swarm-evidence/` dans
`p11-multitask-20261122.9xRb0b/orchestration-external`,
`p11-slot-comparison-20261122.6avhlZ` et
`p11-orch06-20261122.iiLg7L`. Dans la dernière archive,
`publication-i0/valid-current-original.stdout` lie le commit, le reçu de
validation, l’identifiant de revue et l’empreinte du contexte.
La fixture de prépublication relit le marqueur dans la feuille I0 de la
revendication de revue par le lecteur commun. Le premier échec sur le
marqueur racine historique reste dans `publication/failure.json`.
Les témoins ciblés sont `p11-idle-controls-20261122.kUx4T0/run/result.json`
et `p11-overlap-20261122.FPARps/run/capacity-refusal.json`.

Le parcours de revalidation est dans
`p11-requalification-20261122.DViR0e/requalification-only`.
`profile-reuse.json` confirme les 787 entrées effectives du profil.
`new-controls-work.stdout`, `publish-r2.stdout` et
`publish-r2-replay.stdout` lient le résultat à la revue renouvelée.
Le témoin de revalidation utilise l’option de préparation ciblée sur la
revue. Le premier échec sur la file de préparation reste conservé.

## Frontière Rust entre arrêt et enregistrement

Le test d’intégration moteur `preparation_stop_and_finish_preserve_the_first_terminal_outcome`
exerce les deux ordres sur une fixture inerte, sans fournisseur ni réseau. L’arrêt
enregistré avant la finalisation interrompt le tour et écarte le candidat. Une
finalisation enregistrée avant l’arrêt conserve la proposition et sa date de fin.
La relecture du dialogue et de la préparation vérifie qu’aucun document n’est
adopté dans les deux cas. Cette preuve situe la transaction du moteur. Elle ne
mesure ni l’ordonnancement Tokio, ni le drainage ou la réception de la réponse HTTP.

## Repères des preuves dev 380

Le binaire natif exercé porte le SHA-256 `f0e92ce3749855bee14f2b6ea68037c0e5532ac58308e36988f76ad6b46678a1`. Dans la fixture de saturation, le harnais atteste les lancements du fournisseur avec un marqueur corroboré par le PID, ses ticks de démarrage et un pidfd. Les lectures publiques par la CLI établissent l’état visible du dialogue, des tours, du budget et du brief adopté. Au refus HTTP 503, le harnais n’a observé aucun lancement et les instantanés publics avant et après le refus concordent. Les SHA-256 ci-dessous identifient les manifestes des dossiers conservés dans le registre local de recherche.

| Périmètre observé | SHA-256 du manifeste |
| --- | --- |
| Nominal et arrêt avec sortie retenue | `22dde8eb9423105e3f319982a3f2b62c2cf23c388478998d8fba806ac3954fec` |
| Saturation et reprise explicite | `b434df4a8cd6fe90289bd1c508d6b46e1805f7a41b1334214862bd03b1c763c3` |
| Déconnexion après admission | `bdab361351aa8af8660bdfc4cefba9b9c9f1d717d133980164ca0448ab46597e` |
| Qualification du pilote et de la recette sur la base de la PR | `4998f37a68257d6b4f576a4cc4364e1efad28160a19cee251a3a039452db6c1d` |

[Canaux Tokio](https://tokio.rs/tokio/tutorial/channels) · [Arrêt asynchrone](https://tokio.rs/tokio/topics/shutdown)

## Diagnostic de démarrage automatique dans Conduite

En lecture actuelle, **Conduite** affiche les refus observés par le moteur Rust
pour les workers automatiques. La lecture protégée
`GET /api/v1/mission?work=…&action=launch-diagnostics` renvoie la révision de
la mission, les tâches concernées et les codes moteur. Une absence de consentement
s’affiche pour la mission entière. Un prérequis, un fournisseur indisponible,
un créneau occupé ou un conflit d’espace s’affiche pour la tâche concernée.

Le moteur réutilise les règles du conducteur et projette l’ordre FIFO sans
inscrire de tour. Il observe les métadonnées et droits locaux. L’admission réelle
vérifie aussi l’écriture dans l’espace de travail et les octets de l’exécutable.
Cette lecture ne réserve aucune ressource, ne crée aucune tentative et n’appelle
aucun fournisseur. L’admission réelle applique ses propres contrôles à la
révision courante. La réponse ne contient ni chemins ni données d’autres missions.
En mode historique, la pause enregistrée reste visible sans évaluer ces contrôles.
En lecture actuelle, le cockpit indique aussi si le statut moteur n’observe
aucun conducteur actif.
Après correction de la cause, **Actualiser** relit le diagnostic.

La [recette cockpit-launch-diagnostics](../../tools/verification/recipes/cockpit-launch-diagnostics.json)
utilise un binaire natif qualifié (`SWARM_LAUNCH_DIAGNOSTICS_BINARY`) et un agent
inerte dans un Root isolé. Elle vérifie l’API et le rendu dans Chromium avec le
serveur HTTP natif seul, sans conducteur (exemple Cargo
`cockpit_launch_http_fixture`, fourni via `SWARM_LAUNCH_DIAGNOSTICS_HTTP_FIXTURE`).

### Lecture concurrente du statut après une fin de tentative

La lecture courante compare ses entrées avant publication. Pendant la fin d’une
tentative, le Work, la liste des agents ou les espaces occupés peuvent changer
entre les deux observations. Si les contrôles signalent uniquement des entrées
modifiées, le moteur écarte la projection et la route protégée `mission?…&action=status`
renvoie HTTP 409 avec `mission-status-observation-changed`. Le cockpit demande
d’actualiser. La lecture suivante recalcule depuis l’état enregistré.
Les causes de changement et les diagnostics annexes restent disponibles au
moteur. Une erreur indépendante de stockage, d’identité ou de fermeture
conserve son diagnostic d’erreur. Aucune relance d’agent ni nouvelle politique
de répétition n’est introduite.

La [recette cockpit-status-completion](../../tools/verification/recipes/cockpit-status-completion.json)
exerce le conducteur Web avec des agents inertes. Elle conserve les réponses
HTTP et, quand une lecture recouvre la fin d’un agent, les causes CLI observées.
Le test Rust couvre aussi le classement des causes indépendamment du calendrier.
