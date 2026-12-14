# Fin native du worker et reprise

### Ajouter un contrôle après la soumission

Sur un worker géré déjà soumis, `task update WORK --input FILE --json`
peut compléter une politique `human` autorisée sans contrôles. La requête
contient l’identifiant de tâche, la révision attendue, `validation_policy`
avec le premier ensemble de contrôles, `confirm_contract_revision: true`,
`expected_contract` (empreinte courante du contrat) et
`contract_revision_reason` (motif de la modification). Une requête mêlant
statut, critères ou propriétaires garde les règles de modification ordinaires.

Le moteur exige une mission active, un périmètre ouvert sans détenteur, aucun worker actif dans la mission, et une tâche sans contrôleur ni reviewer actif et sans preuve de validation courante. Il relit
la soumission et la dernière tentative terminée, puis vérifie les octets
conservés du rapport avant d’autoriser le contrôle selon les réglages Admin.
Il conserve la soumission, les critères, les tentatives, les plafonds et le
mode humain. La nouvelle autorisation de contrôle porte la date et
l’acteur de l’opération. Une deuxième modification avec un identifiant
différent ne remplace pas les contrôles déjà enregistrés.

```mermaid
flowchart LR
    A["Soumission gérée + rapport conservé"] --> B["Révision et contrôle explicitement confirmés"]
    B --> C["Candidat et exécution des contrôles"]
    C --> D["Preuve en attente de validation humaine"]
    D --> E["Revue indépendante et publication protégée"]
```

`task validation-candidate` relit la provenance Git, puis `task validate`
exécute les contrôles déclarés sur le candidat. En mode humain, un contrôle
réussi reste une preuve auxiliaire. La revue indépendante et la décision
humaine restent exigées avant la publication. Un refus de rattachement laisse
la soumission intacte. Si l’exécution enregistre des contrôles en échec ou
incomplets, le moteur conserve le rapport et bloque la tâche avec
`controls-failed-or-incomplete`. La reprise passe par une décision explicite
avant un nouveau candidat de validation.

### Rouvrir les contrôles d’une soumission terminée

Quand la tentative est `completed` et que seul le contrôle a échoué, une
reprise par le planificateur (`retry`) est refusée : elle exige une tentative
en échec et referait toute la production. L’opérateur rouvre alors les
contrôles de la même soumission par `task update` :

```json
{"schema_version":1,"event_id":"…","expected_revision":N,"id":"TÂCHE",
 "status":"submitted","confirm_contract_revision":true,
 "expected_contract":"…","contract_revision_reason":"motif de 16 à 2 000 octets"}
```

La requête ne doit porter aucun autre champ. Le moteur exige un dépôt géré,
une mission active, une planification ni suspendue ni arrêtée, et une tâche
worker `blocked` avec exactement `controls-failed-or-incomplete`, dans un
périmètre ouvert qu’aucun planificateur ne détient. Il refuse si la tâche porte
un signal de reprise, une revue, une gate, une dérogation, une revalidation ou
un état de reprise. La politique doit être `human` : une politique `automatic`
enregistre aussi une gate avec l’échec, que cette réouverture ne retire pas. La
dernière tentative doit être `completed`. La validation enregistrée doit être le reçu publié d’un job de
contrôle enregistré de cette tâche, sans contrôleur ni worker actif. La
soumission, son producteur terminé et les octets du rapport doivent être
inchangés. L’empreinte du contrat doit être à jour.

Effet : la tâche revient à `submitted` ; son blocage, son motif de preuve
périmée et sa validation enregistrée sont retirés. Une entrée `restarts` garde
l’identifiant d’événement, le motif, l’opérateur et l’heure observés par le
moteur, la tentative terminée, le candidat en échec et le blocage précédent ;
elle apparaît dans les ajustements de la tâche. Les tentatives, le rapport, la
politique, la consigne `next` et le contrat ne changent pas. Le job en échec,
ses reçus et l’événement qui l’a enregistré restent dans l’historique. Rien n’est exécuté, revu ni accepté : la suite reste
`task validation-candidate` puis `task validate`. Un rejeu identique ne change
rien ; une seconde réouverture est refusée tant que de nouveaux contrôles n’ont
pas échoué.

| Refus | Cause |
| --- | --- |
| `managed-controls-reopen-repository-required` | Mission sans dépôt géré |
| `task-validation-mission-inactive` | Mission inactive |
| `task-validation-policy-unauthorized` | Opérateur ou heure non observés |
| `managed-controls-reopen-task-missing` | Tâche absente ou en double |
| `managed-controls-reopen-scope-unavailable` | Périmètre fermé ou détenu par un planificateur |
| `managed-controls-reopen-human-policy-required` | Politique `automatic` |
| `managed-controls-reopen-planning-inactive` | Planification suspendue ou arrêtée |
| `managed-controls-reopen-state-invalid` | Tâche absente de cet état bloqué ou porteuse d’un autre état |
| `managed-controls-reopen-completed-attempt-required` | Dernière tentative non terminée avec succès |
| `managed-controls-reopen-validation-required` | Aucune validation enregistrée sur la tâche |
| `managed-controls-reopen-recorded-job-required` | Validation sans job enregistré correspondant |
| `task-validation-controller-active` | Un contrôleur est encore actif |
| `contract-digest-stale`, `contract-reason-invalid`, `managed-controls-reopen-contract` | Empreinte périmée ou incalculable, motif hors bornes |
| `task-validation-submission-required`, `task-validation-report-changed` | Soumission absente ou rapport modifié |

Limite : cette décision ne passe pas par l’émetteur structuré à niveaux ; sa
trace est l’événement `task.update` et l’entrée `restarts` de la tâche.

Les contrôles relancés gardent leur `timeout_seconds`. Cette valeur est figée
dans chaque contrôle à son rattachement : `validation_default_timeout_seconds`
ne remplit que les contrôles rattachés ensuite, et cette réouverture ne la
change pas.

Ce délai couvre la commande du contrôle, pas sa préparation. Le moteur lance
d’abord un auxiliaire privé (`_validation_gate`) qui rouvre la racine,
réobserve le candidat et prépare le confinement I0. Le délai démarre quand le
canal privé de cet auxiliaire se ferme, au lancement réel de la commande ou à
la fin de l’auxiliaire. Le moteur constate cette fermeture à sa prochaine
observation : au plus un intervalle de supervision enregistré
(`agent_supervision_poll_interval_ms`) plus la durée d’une vérification
périodique du propriétaire et de la source, qui réobserve le candidat. Ce retard
allonge seulement la fenêtre de la commande. Il retarde aussi d’autant l’arrêt
d’une commande trop longue.

La préparation a sa propre borne, le réglage Admin
`validation_preparation_timeout_seconds` (600 s à l’installation), compté du
début du contrôle jusqu’au lancement de la commande. Le moteur constate
l’expiration à sa prochaine observation, avec le même retard possible ; le contrôle
échoue alors avec le refus `task-validation-preparation-expired` et son groupe de
processus est arrêté. Sans plafond, ou sur une installation ancienne qui n’a pas
encore adopté ce réglage, seule une interruption arrête la préparation : la
vérification périodique ne détecte qu’un changement, pas une lenteur. La durée
murale enregistrée couvre toujours préparation et commande. Avant ce correctif, le délai démarrait avant
la préparation : sur un candidat de 1,1 Go (BIBA T1.06 et T2.04), une commande
de 0,1 s dépassait 60 s.

Le rattachement ne déclenche aucune exécution. Un conducteur de mission déjà
autorisé peut sélectionner cette soumission pour un contrôle ultérieur.

### Déclarer la politique d’une tâche gérée avant son démarrage

La même requête `task update`, limitée à `validation_policy` et confirmée,
s’applique aussi à une tâche worker gérée encore `todo`. Le moteur exige une
mission active, une planification non suspendue, un périmètre ouvert sans
détenteur, aucune tentative, revue, reprise, gate ou validation enregistrée,
aucun contrôle ni reviewer actif sur la tâche et aucun verrou de lancement
ouvert. Aucun agent ne doit être actif dans tout le Work : un worker en cours
sur une autre tâche suffit à refuser la mise à jour. Déclarer donc ces
politiques avant de démarrer le conducteur ou lorsque ses workers sont arrêtés.
L’empreinte du contrat doit être à jour et le motif compter 16 à 2 000 octets.

La politique actuelle ne doit déclarer aucun contrôle. La politique fournie
peut être `human` ou `automatic` ; elle doit déclarer au moins un contrôle,
passer la normalisation selon les limites Admin et couvrir les critères.
En mode `automatic`, chaque critère doit être couvert et chaque vérification
planifiée (`plan_checks`) doit avoir un contrôle de même identifiant ; sinon
le refus est `policy-criterion-uncovered` ou `policy-plan-check-unauthorized`.
Seule `validation_policy` change, avec la date et l’acteur de l’opération.
Une seconde modification est refusée avec
`managed-unstarted-policy-first-policy-required`. Les refus d’état portent un
code `managed-unstarted-policy-*` ; les contrôles partagés gardent leurs codes
(`contract-digest-stale`, `contract-reason-invalid`,
`task-validation-mission-inactive`, normalisation et `policy-*`). Tous
laissent le Work intact. L’opération ne lance ni contrôle, ni revue, ni
worker, et n’accepte rien. En mode `automatic`, les contrôles réussis
remplacent la gate humaine ; la revue indépendante et `task publish` restent
exigés. Recette : `tests/rust_managed_unstarted_policy.py`.

```mermaid
flowchart LR
    A["Tâche gérée todo, politique sans contrôle"] --> B["task update confirmé : politique seule"]
    B --> C["Politique human ou automatic avec contrôles"]
    C --> D["Exécution worker puis contrôles"]
    D --> E["Revue indépendante puis task publish"]
```

### Relire le journal d’un worker terminé

Le journal original conserve le dernier instantané des actions en direct.
À la fin du worker, le moteur efface cette projection de la fiche terminale.
La relecture du journal applique le même effacement avant de comparer
l’état attendu à la fiche enregistrée. La recette de rattachement des contrôles
vérifie cette reprise sur le binaire candidat, après un premier worker. Elle
compare le journal d’origine avec la fiche terminale. Le mode de comparaison
historique conserve le refus du binaire précédent dans une exécution distincte.

### Corriger l’agent d’une tâche pour sa prochaine tentative

`swarm-rust task correct WORK --root ROOT --input FILE --json` enregistre une
consigne de l’opérateur pour la **dernière tentative** de la tâche
(`{"schema_version":1,"event_id":…,"expected_revision":…,"task_id":…,"text":…}`).
Une tâche sans tentative refuse (`operator-correction-no-attempt`) ; une seule
consigne peut attendre par tâche (`operator-correction-already-pending`) ; le
texte ne peut dépasser le réglage enregistré `agent_launch_context_max_bytes`,
puisqu’il entrera dans ce prompt. Le rejeu du même `event_id` n’enregistre rien.

À la création de la tentative suivante, dans la même transaction, le moteur
remet la consigne **une seule fois** si elle visait la tentative remplacée :
elle apparaît dans une section « Correction de l’opérateur pour cette
tentative », avant l’éventuelle pièce jointe de synthèse, et la ligne passe à
`delivered` avec l’identifiant de la nouvelle tentative. Si une autre tentative
l’a remplacée entre-temps, elle passe à `stale` sans être remise. L’aperçu du
lancement montre la section sans consommer la consigne ; une consigne
enregistrée entre l’aperçu et le lancement change le prompt et le lancement
refuse `agent-launch-context-hash-changed` jusqu’à un nouvel aperçu.

`swarm-rust task correct-withdraw` (`correction_id`, `expected_sequence`) retire
une consigne qui attend encore ; une séquence périmée refuse
(`operator-correction-state-changed`) sans modification.

Limites : la consigne n’accorde aucun droit, périmètre, budget ni fournisseur ;
sa remise prouve l’écriture dans le prompt, pas sa lecture ni son application.
Le texte est conservé dans le registre `operator_corrections` et dans la requête
de l’événement enregistré (`events`), pas dans le journal applicatif. Le reçu affiché et la modale de
l’interface ne sont pas encore livrés. Moteur Linux uniquement.

### Coût des relectures du candidat

Avant et après l’exécution d’un contrôle géré, Swarm vérifie les entrées et
les empreintes du candidat. Le binaire local est construit avec le profil
Cargo `dev`. Ce profil optimise les dépendances `sha2` utilisées par les
relectures, y compris sur les gros candidats. Les chemins, octets, algorithmes,
autorisations et délais du parcours de validation restent les mêmes.

Pour vérifier un gain sur une machine, comparer les mêmes entrées et les
mêmes empreintes, puis observer le résultat sur un contrôle natif. Le temps
de hachage seul n’établit ni un résultat de contrôle ni sa durée maximale.

Lors du démarrage manuel d’un worker géré, `agent run` peut renouveler un
prévol expiré en observant de nouveau la route, la commande, le workspace et
l’environnement sous la politique courante. La portée doit rester identique à
celle de l’admission conservée. Chaque frontière du démarrage vérifie de nouveau
la tentative, la réservation, la preuve de copie et l’identité des processus.
Le renouvellement conserve l’original, la tentative et la réservation. Une
dérive, une annulation ou une prise en charge existante reste refusée par la
garde concernée. Les autres parcours gardent leur sélection du prévol existante.

`task retain-handoff WORK --root ROOT --input FILE --json` retient le rapport
d’un worker manuel géré achevé. Le fichier JSON contient `schema_version: 1`,
`event_id`, `expected_revision` et `task_id`. Le moteur retrouve le producteur et
la dernière tentative, vérifie le journal terminal et la provenance du workspace,
puis retient les octets du rapport et la référence Git. Utiliser le producteur,
le chemin relatif et le SHA-256 renvoyés avec `task submit`. Cette opération ne
soumet ni ne valide la tâche. Le dépôt géré est ouvert depuis le descripteur
du Root détenu et son association au datastore est revérifiée avant le reçu.
Une erreur après rétention peut laisser les preuves
en place. Relire la révision avant une nouvelle soumission.

Implémentation Linux vérifiée sur fixtures natives isolées dans le lot169. Le journal original de fin est une frontière de confiance locale privée, pas une identité cryptographique ni une protection contre un auteur hostile du même UID. PID absent/mort, bail expiré ou message « terminé » ne suffisent jamais à autoriser une reprise.

L’observateur en lecture seule partage la projection terminale Agent/réservation de recovery ; il n’appelle aucune récupération, n’écrit aucun état et ne rembourse aucune tentative. Il vérifie identité du Root original, ligne terminale complète, ownership normalisé, snapshot/contexte natifs, collecte kernel enregistrée, libération de workspace et disposition gate/sortie explicite. Attente/libération inconnue ou exécution en quarantaine/drainage refuse. Une sortie logique invalide connue peut être décrite pour correction, jamais comme acceptation de qualité. Un refus connu du helper est distingué d’un possible démarrage provider ; aucune exécution n’est devinée.

`attempt_ended` est relié exactement à l’originale courante/antérieure, au résultat de l’agent et à son périmètre. Le contexte sélectionné `worker_completions` contient IDs événement/tâche/tentative/agent, résultat, SHA original et observations sortie/démarrage ; aucun prompt/capture brut ou host/stamp PID. Ces octets entrent dans le hash de contexte et le fence de fraîcheur de remise existants. Les anciens événements gardent leur contrat d’acquittement historique seul.

Seule une décision explicite de reprise avec correction nouvelle et capacité sauvegardée d’essais peut poser le signal persistant. Originale et décision/input/acquittement canoniques sont relus avant admission et avant exécution native après création de la nouvelle tentative. La reprise de revue reste distincte ; une ancienne revue non liée n’autorise jamais la reprise après un worker plus récent en échec. Pas de nouvelle tâche ou reset des compteurs pour contourner les limites. Les preuves du lot169 distinguent fin0 témoin, fin17 réelle, décision native, deuxième worker0 et rapport soumis. Cinq altérations avant modèle (attente, gate, projection, JSON invalide et originale absente), puis attente inconnue au préflight refusent sans mutation/appel/réserve/exécution ; restauration exacte et même agent queued exécuté. Les historiques et originaux restent conservés, le rapport nouveau est soumis et non accepté. Une interruption, un refus pré-exec ou une sortie logique invalide sont reconnus par le contrat, sans parcours natif positif revendiqué ici. Aucun conducteur autonome ni installation annoncé.

```mermaid
sequenceDiagram
    participant X as Worker détenu
    participant J as Journal original de fin
    participant S as Superviseur de périmètre
    participant W as WorkEngine
    participant G as Admission et préflight natifs
    X->>J: Attente connue et faits terminaux originaux
    J->>S: Métadonnées propres vérifiées dans le contexte
    S->>W: retry même tâche et correction différente
    W->>J: Relire originale et événement exact de fin
    W->>W: Commit décision, acquittement et signal
    G->>J: Relier originale, input canonique et correction
    G->>X: Nouvelle tentative bornée et processus réellement gardé
```

Les constructeurs de fixtures créent maintenant le dossier de preuves et publient une attribution unique du Root avant l’initialisation CLI. Binary/output acceptent chemin ou chaîne ; le hash binaire est lu avant création du Root temporaire. Le marqueur n’authentifie aucun acteur et ne donne aucun droit. Un init échoué conserve chemin et canaux originaux ; un répertoire temporaire vide peut rester si l’écriture du marqueur de naissance échoue elle-même. Cela s’applique aux prochains imports/appels, pas aux processus Python déjà démarrés ni aux anciens Roots non attribués ; ne jamais adopter/supprimer un Root sur son préfixe ou mtime.

Preuves : [profil normal16](../plans/migration-rust/evidence/20261022-169/normal16/result.json), [reprise complète19](../plans/migration-rust/evidence/20261022-169/control19/result.json), [refus/restauration23](../plans/migration-rust/evidence/20261022-169/faults23/result.json), [récupération publique21](../plans/migration-rust/evidence/20261022-169/completion21/result.json), [29 tests/Clippy/Rustdoc17](../plans/migration-rust/evidence/20261022-169/quality17/result.json). La recette durable est `tools/verification/recipes/native-worker-failure-retry.json`. Les tests utilisent des programmes locaux inertes ; l’identité métier authentifiée, la résistance aux écritures du même UID, l’intégration du checkout concurrent complet et la bascule finale restent des critères séparés.

Qualification du binaire : le lot170 compile le checkout partagé actuel sans exclusion de télémétrie avec une cible neuve, puis vérifie les reprises ci-dessus et les actions HTTP protégées sur le même binaire. Les depfiles antérieurs ne préautorisent jamais un chemin : seules les sources et ressources déclarées des producteurs courants définissent les candidats ; la fermeture effective doit être identique avant/après et archivée. Un cache « fresh » n’est pas une preuve de ce lien. Recette : `native-profile-cache-integrity.json`, garde synthétique d’origine reproduite rouge puis verte, distincte du vrai build natif. Cela ne prouve ni comportement visuel de la console/télémétrie, ni installation, ni parité globale.

## Candidat1232 : finalisation sous le bail du conducteur
Le conducteur CLI/web peut examiner ses agents automatiques déjà enregistrés
sans handle local. Il ne les relance pas. Reçu absent et superviseur encore vivant
sont des attentes explicites avec cause conservée ; un reçu invalide reste une
erreur. La finalisation relit l'original, vérifie le départ réel du superviseur,
puis contrôle le bail dans la transaction commune Agent/Work/réservation/FIFO.
Une finalisation ou son rejeu ne vaut ni nouveau commit prouvé ni acceptation.
Le contexte de continuation est relu avant le prochain dispatch. Le chemin
générique qui annule les queued n'est pas utilisé. Les workers détenus restent
sous leur propriétaire initial ; son échec est conservé, pas maquillé en succès.
Ce port concerne le journal de fin natif ; le règlement des dépôts gérés
(planning.repository) reste explicitement refusé dans le producteur de settlement.
Qualification publique en cours, aucun restart/installation ni revue indépendante
du nouveau candidat établis.

```mermaid
sequenceDiagram
  participant C as Conducteur sous bail
  participant J as Journal original
  participant T as Transaction de finalisation
  C->>J: Agent automatique enregistré sans handle local
  alt Original absent ou propriétaire vivant
    J-->>C: Attente et cause typée, aucune action
  else Original valide et propriétaire parti
    C->>T: Relire preuve + fence du bail courant
    T->>T: Même finalisation Agent/Work/réservation/FIFO
    T-->>C: Terminal vérifié ou erreur complète
    C->>C: Relire le contexte avant dispatch
  end
```

La finalisation sous bail conserve aussi le reçu de provenance du nouvel événement
task.update et revérifie le bail après readback, dans la même transaction. Aucun
choix opérateur supplémentaire : cadence, retry stockage et lease viennent des
paramètres persistés existants. Le résultat terminal est boxé (représentation Rust),
sans changement de sérialisation. La recette permanente
`mission-worker-completion-recovery.json` couvre témoin réel, refus SQL, original
absent, kernel_reaped=false, sortie incomplète, mauvais Agent/version et restauration.
Le statut HTTP historique reste refusé pour un couple blocked/completed sans revue
courante ; show HTTP et status-native CLI sont distincts et restent consultables.
Cette preuve ne porte ni règlement repository, ni acceptation, ni installation.

Vérification locale1256 : [preuves et limites](../plans/migration-rust/evidence/20261024-worker-recovery1230/decision1253/result.json).
202 tests Rust ciblés passent (un autre test optionnel ignoré faute de fixture
ledger dédiée), Clippy et Rustdoc moteur/CLI/web passent. Les trois recettes
recovery/registered/web sont PASS et leurs archives sont vérifiées. Profil normal
1249 sans feature fixture ; aucune installation ni acceptation indépendante.
Le départ de l'ancien superviseur et un original présent ne suffisent jamais :
le producteur revalide l'Agent entier et ses ressources avant toute mutation.
Une attente n'authentifie pas un propriétaire et ne constitue aucune permission.

## Statut historique du résultat non soumis (candidat1263)
Le couple planifié non géré tâche blocked/agent completed peut maintenant être
présenté sans revue courante, hors livraison incomplète. Le statut historique
CLI/HTTP observe les rapports dans docs/ à la racine du projet, comme le Go ;
il ne consulte pas le workspace de l'agent à la place. Une unique candidature
non vide assez récente est attribuable, sans authentifier auteur ni qualité.
Absence, fichiers anciens ou plusieurs candidats restent des résultats non
démontrés avec raison explicite ; erreurs chemin/IO/fermeture restent des refus.
La marge est agent_report_clock_skew_seconds, validée/persistée et éditable dans
Admin/API/CLI existants ; zéro exige une date au départ ou après, une valeur plus
grande peut admettre un rapport plus ancien. Le statut ne soumet pas le rapport,
ne modifie pas la tâche et n'autorise aucun lancement. Les revues, livraisons
incomplètes et dépôts gérés gardent leurs contrats/refus propres. Ce port remplace
la limite1256 completed/blocked sans revue décrite plus haut ; qualification en
cours, aucune installation. Les preuves historiques1256 ne sont pas réécrites.

```mermaid
flowchart LR
  C[Lecture CLI ou HTTP] --> R[Root et paramètres sauvegardés]
  R --> V[Observer la revue courante]
  V -->|Non applicable, completed / blocked ordinaire| D[proven_report : Root/docs]
  D --> M[Taille non vide et date avec marge persistée]
  M -->|Un candidat| A[Attribuable, à soumettre et vérifier]
  M -->|Zéro ou plusieurs| U[Résultat non démontré et raison]
  D -->|Erreur chemin / IO / fermeture| E[Refus avec cause conservée]
  A --> J[JSON historique sans mutation]
  U --> J
```

Vérification locale1283 : [preuves et limites](../plans/migration-rust/evidence/20261024-status-unsubmitted1260/decision1281/result.json).
105 tests moteur de statut et44tests CLI, Clippy et Rustdoc moteur/CLI/web passent.
Deux recettes publiques (recovery+attribution et revues/acceptation explicite)
passent avec intégrité vérifiée. Dix lectures CLI/HTTP vérifient les résultats
et marge persistée0→2 sans mutation. Le conducteur de la fixture est arrêté
par mission stop avant ces lectures : un heartbeat concurrent peut toujours
faire refuser le snapshot cohérent, comme le montre le1269 conservé. Normal1279
sans feature fixture, non installé ; revue indépendante/globale ouverte.


## Deux tâches successives avec un profil parent sauvegardé

La recette permanente `native-two-task-mission` lance deux vrais processus
inertes par le serveur HTTP Rust, sans préparation manuelle d'agent. Une
proposition publique délègue explicitement deux tâches ; le profil parent est
sauvegardé par `mission start` puis réutilisé par `resume`. La fixture conserve
un slot et un workspace communs : elle vérifie le séquentiel contrôlé, pas deux
workers simultanés. Le planning est mis en pause par son opération publique.

Pour chaque tâche, le test authentifie le pair Unix, les processus et le Root,
met la mission en pause, arrête son serveur propriétaire puis libère le worker
sur un nonce propre. Il exige une tentative terminée, la réservation estimée
conservée, un tour FIFO libéré exactement une fois et un original de complétion
lié au même Agent/tâche/tentative/bail. La tâche restante doit encore être `todo`
sans tentative avant `resume`. Une réouverture finale en pause conserve les deux
agents sans en créer un troisième. Les marqueurs du fournisseur local sont
archivés octet pour octet avant leur retrait pour le cycle suivant ; aucune
consommation ou donnée métier n'est remise à zéro.

Les deux tâches restent `blocked` : fin de processus et règlement des ressources
ne prouvent ni livraison des livrables déclarés, ni soumission, revue ou acceptation.
Les rapports sont des marqueurs de fixture. Le coût annoncé par le fournisseur
inerte n'est pas une facture ni une authentification de modèle. Aucun appel
payant, SQL d'écriture, watchdog global, Go ou installation n'est utilisé.
Le test réemploie le binaire normal1279 dont les entrées effectives sont inchangées.
Preuves et état exact : [lot1300](../plans/migration-rust/evidence/20261024-two-task1300/PLAN.md).

```mermaid
sequenceDiagram
  participant T as Recette publique
  participant W as Serveur Rust propriétaire
  participant A as Worker indépendant
  participant D as Etat et originaux
  T->>W: start : profil parent et slot1
  W->>A: Première tâche admissible
  T->>W: pause puis arrêt serveur
  T->>A: Nonce de libération
  A->>D: Complétion et libération FIFO
  T->>W: Réouverture en pause puis resume
  W->>A: Autre tâche admissible, nouvel Agent
  T->>W: pause puis arrêt serveur
  T->>A: Autre nonce de libération
  A->>D: Autre original et règlement conservé
  T->>D: Deux tentatives, aucune acceptation
```


## Préparation du dépôt géré : commit enregistré uniquement (candidat1317)

`planning enable` accepte sous Linux `repository: {"path":"source",
"committed_only":true}` avec une liste `include_dirty` absente ou vide. Le serveur
et la CLI partagent la même mutation Root. Après validation du candidat complet,
le moteur lit HEAD et copie les objets dans `.swarm/managed/<work>/repository.git`,
sans checkout, modification du source, de son index ou de ses fichiers non commités.
Le profil purement mémoire garde son refus : seul Root observe le dépôt réel.
`base_commit` et `candidate_commit` désignent initialement le même commit observé.

Le manifeste `repository.json.pending` précède la publication sans remplacement
du bare, puis `repository.json`. Le moteur réutilise uniquement des manifestes
cohérents avec la requête/chemins et des objets commit effectivement présents.
Un manifeste final absent peut être restauré depuis l’original pending si le bare
est présent et valide. Un pending sans bare, un dépôt orphelin, une divergence ou
un objet manquant refuse et conserve les preuves : aucun nouveau clone ne remplace
l’original. Les préparations survivent à un rollback SQL ; une reprise publique
revalide les preuves. Un événement SQL déjà enregistré est rejoué avant toute IO.
Les répertoires privés sont ouverts sans suivi de symlink, conservés par descripteur
et verrouillés ; cela ne constitue pas une isolation face au même UID.

Les commandes Git utilisent `git_command_timeout_seconds` sauvegardé, avec les
mêmes règles Admin/API/CLI existantes. Pas de délai 90 secondes hérité. Git est
local, sans hooks, fsmonitor ou variables Git héritées ; les erreurs conservent
leurs sorties privées dans les causes typées, sans les afficher. Aucun autre
plafond opérateur n’est ajouté. Les échecs de synchronisation après rename gardent
leur incertitude ; ces barrières ne prouvent pas à elles seules un crash matériel.

Ce port configure la copie ; il ne porte pas encore les instantanés `include_dirty`,
les claims/décisions managed, les copies de workers, le règlement Git, les contrôles
ou l’acceptation gérée. Ces gardes restent actives. Aucun modèle n’est lancé par
l’activation. Recette prévue : `managed-repository-bootstrap`, source et contre-exemple
[lot1310](../plans/migration-rust/evidence/20261024-managed-bootstrap1310/PLAN.md).

```mermaid
flowchart LR
  A[planning enable public] --> B[Replay SQL avant IO]
  B --> C[Valider candidat et choix commit seul]
  C --> D[Copie Git privée sous verrou]
  D --> E[Manifeste pending]
  E --> F[Publier bare sans remplacement]
  F --> G[Manifeste final]
  G --> H[Enregistrer planning.repository en SQL]
  H --> I[Claims et exécution managed encore refusés]
  H -->|Échec SQL| R[Originaux conservés, reprise vérifiée]
```

Vérification locale1330 :7assertions publiques CLI/HTTP passent,2tests de stockage
et6tests planning, bootstrap fournisseur non géré, Clippy et Rustdoc passent.
Le refus de publication du manifeste final conserve le bare/pending puis la reprise
publique restaure l’original, sans publier de Work lors du refus. Les déclencheurs
SQL1320 étaient refusés à l’ouverture et ne prouvaient pas ce parcours ; cette
preuve initiale et le défaut de sélection PATH1323 sont conservés. Profil normal1319
sans fixture, non installé ; [preuves/limites](../plans/migration-rust/evidence/20261024-managed-bootstrap1310/decision1330/result.json).


## Planification native sur dépôt préparé (candidat1345)

Le planner peut désormais acquitter ses entrées, déléguer et créer des tâches
sur un dépôt géré préparé. Le moteur réobserve les manifestes, leur baseline et
les objets commit lors du claim, avant la permission d’appel et à la décision.
Le contexte scoped et sa comparaison de fraîcheur portent la même révision
candidate, le sous-répertoire et les opérations implémentées `delegate`/`task`.
Ils n’exposent pas les chemins source/stockage ni un outil Git list/read inexistant.
Les budgets, baux, entrées remises, workflows et gardes d’organisation existants
restent autoritaires ; le propriétaire d’un scope ne devient pas une identité
authentifiée par cette égalité de champs.

La limite1330 « claim repository non porté » est ainsi remplacée pour cette seule
branche. Les autres décisions managed, les copies/lancements de workers, leurs
règlements, contrôles, revues et acceptations restent refusés. La liste affichée
d’opérations est une capacité du protocole réellement porté, pas une politique
opérateur cachée. Le repo ne devient pas un accès système ou une permission
future parce qu’il figure dans un prompt. Qualification locale en cours dans
[lot1340](../plans/migration-rust/evidence/20261024-managed-planning1340/PLAN.md).

```mermaid
flowchart LR
  A[Dépôt préparé et candidat SQL] --> B[Observer les originaux et objets Git]
  B --> C[Claim scoped et réservations existantes]
  C --> D[Contexte : candidat, sous-projet, opérations]
  D --> E[Revalider fraîcheur avant permission]
  E --> F[Planner natif]
  F --> G[Décision liée aux entrées effectivement remises]
  G --> H[Délégation et tâches todo]
  H --> I[Lancement managed encore refusé]
```

L’égalité des listes `included` suit leur contrat JSON Go : liste vide et champ
absent sont équivalents ; les listes non vides conservent leur ordre. Cette
normalisation reste en mémoire et conserve les octets originaux du manifeste.
Le contre-exemple1358 montrait un refus de reprise après `include_dirty: []` ;
le correctif partagé1359 couvre aussi les manifestes final/pending équivalents.
La copie bare contient les objets et l’historique du dépôt Git parent ;
`project_subdir` désigne le répertoire du projet dans ce dépôt.
Les dépôts historiques préparés par Go restent à qualifier pour leurs permissions
et verrou : le parcours actuel vérifie les copies préparées par Rust, sans
adoption implicite. Voir [périmètre legacy et reprise](../plans/migration-rust/evidence/20261024-managed-planning1340/LEGACY-SCOPE.md).

Vérification locale1365 : les deux recettes permanentes passent (14assertions
nommées),3tests stockage/manifestes et5tests scoped passent ; Clippy, Rustdoc et
preview non géré passent. La liste vide a d’abord reproduit un refus sur binaire
1354, puis la reprise du même Root/événement/original réussit sur1361 sans remplacer
la mission ni réécrire les preuves. Profil normal1361 sans fixture, non installé.
[Preuves et limites exactes](../plans/migration-rust/evidence/20261024-managed-planning1340/decision1365/result.json).
Les copies de workers et leur chaîne de règlement restent à porter ; aucune
acceptation indépendante ou globale n’est déduite de ces résultats.

## Statut initial d’une mission sur dépôt géré
Le statut historique des tâches `todo` sans tentative peut présenter le profil
automatique enregistré. Comme le `profileFor` Go, le calcul d’occupation utilise
`<storage>/copies/<task>-1/<project_subdir>`, et non le workspace du profil parent.
Le premier ordinal est un invariant d’adressage ; aucun plafond ou délai nouveau
n’est introduit. Les créneaux, coûts, budgets, dépendances et contrôles de pause
restent lus depuis leurs sources persistées existantes. Les métadonnées de chemin
invalides refusent sans produire un statut partiel.

Cette lecture ne vérifie ni ne crée la copie future, ne lance aucun worker et
ne réserve aucun budget. Sans conducteur actif, le consentement enregistré
produit une attente visible. La classification historique ne constitue pas une
permission de lancement : le lancement et le règlement managed restent refusés.
Recette maintenue : `managed-native-planning.json`, incluant deux tâches réelles,
l’absence de copies/agents et la stabilité du Work, des dépenses et des marqueurs.
Qualification et limites : [lot1370](../plans/migration-rust/evidence/20261024-managed-status1370/PLAN.md).

## Worker managed manuel : première tentative

La préparation manuelle crée une copie privée du candidat dans
`<storage>/copies/<task>-1/<project_subdir>`, sans partage d’objets ni hardlinks.
La demande originale reste dans SQL ; le préflight utilise le workspace effectif.
L’attribution native contient coordonnées Work/tâche/Agent, commit de base,
digests de demande et observations d’identité du workspace et de `.git`.
Ce sont des preuves locales sous le même UID, pas une identité cryptographique,
un confinement système ni une protection contre rollback de sauvegarde.

Le manifeste précède le renommage no-replace. Un refus SQL laisse les fichiers
pour reprise ; le même événement peut valider puis publier son staging original.
Une cible inconnue est conservée et refusée. La preuve conserve le digest complet
de la demande préparée ; un digest de contrat exclut seulement `expected_revision`
pour permettre une nouvelle révision optimiste après refus et configuration
publique du budget. La révision courante reste vérifiée par les gardes SQL ;
les autres champs restent liés. Le calcul du digest de contrat refuse les octets
non canoniques ; le chemin d’exécution relit aussi la forme SQL originale stricte.

Avant chaque permission native, le moteur relit attribution et ligne managed,
vérifie la copie physique, le Git autonome, le candidat et le workspace. La fin
d’un processus récolté vérifie originale de fin/kernel et attribution/SQL sans
dépendre du contenu mutable de sa copie. L’annulation sans départ fonctionne
également si le workspace est indisponible. Les lignes sont relues après les
derniers writers ; erreurs et échecs de fermeture restent conservés. Une fin
connue bloque la tâche et règle la réservation suivant les règles existantes ;
elle ne soumet ni n’intègre ni n’accepte un résultat Git.

```mermaid
flowchart TD
  A[Demande originale et révision SQL] --> B[Copie privée attribuée du candidat]
  B --> C[Admission atomique : Agent, tâche, réservation, managed_attempts]
  C --> D[Revalidation à chaque frontière de permission]
  D --> E[Processus worker]
  E --> F[Originale de fin et faits kernel]
  F --> G[Tâche bloquée, réservation réglée, copie conservée]
  C --> H[Annulation queued : attribution et SQL]
  H --> I[Tâche bloquée, réserve libérée, aucun provider]
  G -.-> J[Intégration et acceptation encore non portées]
```

Pour les demandes gérées prises en charge par l’admission native,
`agent preview` vérifie le dépôt et l’intention exacte sous un verrou partagé.
Une copie publiée pour cette intention est vérifiée contre le candidat courant.
Une copie à créer ou à publier renvoie `managed-worker-copy-preparation-required`.
Un emplacement occupé sans preuve de cette intention renvoie
`managed-worker-unattributed-copy`. Un changement de base renvoie
`managed-worker-base-changed`. L’aperçu ne prépare ni ne réattribue de copie.
Après vérification d’une copie existante, le prévol hôte peut créer et retirer
une sonde d’écriture temporaire. La transaction d’admission est annulée
et le parcours de lancement revérifie les préconditions. Les copies historiques
Go restent à qualifier.
Recette permanente : `managed-manual-worker.json` (cas normal puis sous-projet,
refus d’attribution/copie avant départ, reprise, perte de Git après départ et
annulation avec workspace manquant). Vérification locale sans installation,
revue indépendante ou acceptation globale :
[preuves1390](../plans/migration-rust/evidence/20261024-managed-manual1390/PLAN.md).


Pour examiner une première copie historique, appeler
`swarm-rust agent custody-preview WORK TASK EVENT --root ROOT --json`
avec l’identifiant de l’événement d’origine. L’observation en lecture seule lie
son manifeste canonique, le HEAD Git et les identités des répertoires à la tâche
et à la révision enregistrées. Un Agent, un événement, une réservation, une
tentative conservée sur un chemin chevauchant, une intégration active ou un
tour FIFO en attente ou acquis peut provoquer un refus. Un résultat positif
fournit l’attribution historique et le candidat courant. La commande préserve
le stockage et la file et n’autorise ni admission, ni exécution, ni déplacement.

Le parcours de développement `agent custody-plan WORK TASK EVENT` prépare une
intention de conservation pour une première copie historique. Il peut retenir
un seul tour FIFO en attente, sans Agent, sur l’espace exact de la même tâche.
`agent custody-retire WORK TASK EVENT --input FILE` exige le plan exact et
une nouvelle vérification native sous transaction et verrou géré exclusif.
Il journalise l’intention avant le déplacement sans remplacement, préserve le
manifeste et les octets de la copie, puis scelle le reçu. Une erreur après
déplacement laisse une reprise explicite avec le même plan. Après un
déplacement visible, une nouvelle révision étrangère à la copie n'empêche pas
de sceller le reçu si l'intention, l'archive et le tour FIFO concordent encore.
Un déplacement initial exige toujours un plan actuel. Une préparation
concurrente refuse pendant la conservation incomplète et l’intention historique
ne peut préparer une autre copie. Le tour FIFO et la base SQL ne sont pas écrits.
La conservation ne réserve ni ne lance une nouvelle tentative.

## Alias historiques du stockage géré

Une référence conservée peut garder un ancien chemin du Root, par exemple un lien
de compatibilité vers le même projet. La lecture et le garde commun du stockage
ouvrent séparément l’état privé `.swarm` puis `managed/<work>` : les identités
dev/inode doivent correspondre aux répertoires canoniques déjà ouverts. Les
descripteurs restent possédés pendant l’opération ; une égalité de chemin, de
contenu de manifeste ou d’UID ne suffit pas. Les enfants sont ouverts sans suivre
de symlink. Un autre datastore, un alias absent ou une forme de chemin invalide
refuse ; les causes IO et de fermeture restent conservées.

La référence, les manifestes, reçus, copies, événements, tentatives et compteurs ne
sont pas réécrits. Le lien ne remplace aucun contrôle de manifeste, commit ou
attribution du worker. Lire une mission ne la reprend pas et n’accepte rien.
Une vraie copie/délocalisation ayant changé les identités physiques ne bénéficie
pas de cette équivalence : restaurer la référence exacte ou préparer une migration
explicite autorisée avec ses propres preuves. Pas de confinement contre un acteur
hostile de même UID. Le cas de référence et les limites d’exécution sont dans
[le suivi de lecture historique](../reports/historical-mission-read-20261108.md).

Le verrou de stockage géré respecte les deux formats existants : `operation.lock`
(producteur Go) et `.engine-settings.lock` (producteur Rust). Si les deux existent,
ils restent détenus dans cet ordre pendant l’opération. Seul ENOENT typé permet
de rechercher l’autre format ; contention, permissions, liens ou fermeture refusent.
La lecture ne crée rien et refuse si aucun verrou n’existe. La préparation neuve
conserve le format Rust. Cela ne couvre pas un ancien writer qui créerait un
nouveau nom de verrou en concurrence après cette observation.

Le cockpit distingue la lecture des enregistrements (`read=history`) de la
qualification actuelle (`read=current`). Les missions dont le contrôle enregistré
est en pause ouvrent l’historique par défaut ; le bouton près d’Actualiser permet
de choisir explicitement l’autre vue. Ce choix est une présentation, aucune
politique d’exécution. L’historique consomme les Work et panneaux publics protégés
existants : chaque tâche est dépliable avec tous ses champs enregistrés, dont les
tentatives et revues antérieures. Aucun calcul de fraîcheur ni d’activité n’est
déduit : leurs compteurs restent inconnus. La qualification actuelle utilise
toujours le lecteur strict et expose ses refus ; elle n’est pas remplacée par
l’historique. Les erreurs de lecture Work/contrôles/panneaux restent bloquantes.
Les journaux gardent leur parcours public séparé. Ce n’est pas une qualification
actuelle des anciennes preuves Go ni une relance ou migration de données.

## Qualification courante et anciens avis Go

La qualification se consulte avec `work show` ou le résumé calculé de Reprise et
OODA (`/api/v1/work-resume?work=ID&lang=fr`). Ces parcours lisent les preuves
actuelles via `inspect_work_view` et sa projection de validation ; ils restent
distincts du résumé enregistré et du statut opérationnel global de mission.
Une revue Go simple favorable conserve les gardes de contexte, contrat, candidat,
fichiers et rapport Git. Une revue unknown/défavorable en protocole batch/fragment
non porté est explicitement non qualifiée sur sa tâche ; son reçu de remplacement
n’est pas consommé et elle ne bloque pas les revues simples voisines. Un avis
favorable utilisant un protocole non porté refuse toujours. Aucun résultat
unknown ne devient PASS, aucune preuve manquante n’est réparée et aucun agent
n’est lancé par la lecture. Les erreurs IO des preuves consommées restent des
refus ; restaurer les originaux permet de les réexaminer, sans réécrire l’histoire.
Voir [le suivi de qualification Go](../reports/historical-go-qualification-20261108.md).

Le bandeau de consultation historique indique « statut opérationnel non évalué » :
il ne contredit pas la qualification des preuves demandée séparément dans le
résumé calculé de Reprise et OODA. Le statut global et cette qualification sont
deux observations différentes ; aucune n’accorde de droit d’exécution.

Le lecteur de revue Git applique également la garde commune aux anciens chemins
Go absolus passant par un alias racine. La forme standard .swarm/managed/Work,
l’identité des états privés et des dossiers Work et le verrou partagé existant
sont exigés ; les descripteurs restent ouverts pendant le calcul Git sur le
chemin canonique contenu. Aucun fichier ni chemin enregistré n’est réécrit.
Un autre état, un alias absent, une contention ou une erreur Git refuse ; la
restauration des originaux permet la lecture suivante. Les causes de revue et
de fermeture indépendantes sont conservées ensemble via Root Cleanup. Les
observations protocol_verified/authority_verified restent fausses : il s’agit de
concordance de données, pas d’un droit d’acceptation ni de confinement same-UID.


### Attribution des commits de fixture historique

Le témoin d'alias de racine utilise uniquement une identité synthétique locale à son dépôt fictif (`Fixture`, `fixture@invalid`), comme les fixtures Git existantes. Il ne lit ni n'écrit l'identité personnelle de l'opérateur et ne change pas l'attribution Git du produit. La recette `historical-mission-recorded-read` masque les configurations Git globale/système pour vérifier cette indépendance. Les témoins/refus/reprises d'alias restent requis ; un SDK retenu doit contenir le test corrigé. Ce contrat de fixture n'établit ni qualification d'une CI externe ni nouvelle acceptation produit.


### Catalogue anglais de la lecture historique

Les cinq libellés de lecture historique et de vérification du statut actuel sont définis dans `locales/en.json`, puis générés dans `web/i18n-en.js` par `node scripts/i18n/build.cjs`. Le catalogue source est également embarqué par le lecteur Rust `work_view.rs` : un fichier web modifié seul ne met pas à jour cette traduction côté moteur. `node scripts/i18n/build.cjs --check` et `node tests/i18n_test.cjs` contrôlent les octets générés et la parité. Ils ne prouvent ni un rebuild installé, ni la validité des preuves de la mission lue.

### Reprise manuelle d’un worker en dépôt géré

Le diagnostic `agent-state-preserved` indique que l’état de l’agent est
enregistré et qu’une opération a échoué. Vérifier la cause typée pour
distinguer un refus d’enregistrement du processus d’un échec de nettoyage.
Relire l’état enregistré avant d’envisager une nouvelle tentative.

Une tâche bloquée par un échec natif peut reprendre dans le même périmètre. Quand
son plafond est absent, l’opérateur utilise `task update` avec la révision
courante, `id`, `max_attempts`, `confirm_contract_revision: true` et
`contract_revision_reason`. Il demande exactement une tentative de plus que le
nombre consommé, dans la limite de la politique moteur. Le moteur exige le reçu
natif original, un signal de fin en attente et un périmètre ouvert sans bail.
Cette opération conserve les tentatives, les budgets et une éventuelle borne
positive déjà enregistrée.

Le détenteur du bail courant lie ensuite `planning decide` et son opération
`retry` au signal de fin. `agent prepare` revalide cette décision et prépare
une copie distincte de l’ordinal précédent à partir du commit candidat géré.
`agent run` vérifie l’attribution de la copie et les preuves au départ effectif.
La reprise gérée suit le parcours opérateur manuel. L’aperçu générique des
lancements gérés conserve son refus. Une nouvelle tentative ne vaut ni validation
ni acceptation.

Les refus connus de budget ou d’occupation précèdent la création de la copie.
Un refus plus tardif peut conserver la copie attribuée. Reprendre avec le même
identifiant d’événement et les mêmes paramètres après vérification du refus.

### Clore un agent dont le superviseur a disparu au redémarrage

Après un redémarrage de la machine, un agent peut rester noté actif alors que
son superviseur n’existe plus. `agent reconcile` rejoue uniquement un journal
de fin complet, observé sur le même démarrage. Il refuse donc ces agents avec
`agent-completion-output-recovery-required` (sortie incomplète) ou
`agent-completion-supervisor-host-mismatch` (hôte d’un démarrage antérieur).
Tant qu’un agent reste actif, le moteur refuse d’attacher un contrôle aux
tâches de la mission (`task-active-agents`).

La clôture opérateur termine un tel agent en conservant son échec d’origine.
Elle se fait en quatre commandes ; la première et la troisième sont
facultatives.

1. `swarm-rust agent closure-candidates --root RACINE --json` ouvre la racine
   en lecture seule et liste chaque agent noté `starting`, `running` ou
   `stopping`, avec le résultat de son aperçu : `eligible` et son empreinte, ou
   `refused` et le code du refus. À lancer après un redémarrage, sans attendre
   un refus `task-active-agents`. Un agent sans journal de fin y figure comme
   refusé avec `agent-completion-journal-missing`, qu’il soit en cours
   d’exécution ou orphelin : la liste ne distingue pas ces deux cas. Un agent
   qui a un journal et dont le superviseur est vivant figure avec
   `agent-closure-owner-same-boot`. Une erreur de lecture pendant un aperçu
   apparaît aussi comme un refus, avec son code.
2. `swarm-rust agent closure-preview AGENT --root RACINE --json` ouvre la
   racine en lecture seule et affiche l’empreinte `receipt_sha256` du journal
   de fin d’origine, l’issue prévue et la preuve retenue. Rien n’est écrit.
3. `swarm-rust agent closure-rehearse AGENT --root RACINE --input DEMANDE.json --json`
   répète la clôture pour la même demande : toutes ses étapes s’exécutent sous
   le verrou d’écriture, y compris les écritures et leur vérification, puis la
   transaction est annulée. La sortie donne le statut que la clôture
   enregistrerait (`"rehearsal":true,"applied":false`), ou le refus de la
   clôture avec son code. Rien n’est conservé.
4. `swarm-rust agent close-abandoned AGENT --root RACINE --input DEMANDE.json --json`
   applique la demande `{"schema_version":1,"agent_id":"AGENT","receipt_sha256":"…"}`.

L’aperçu exécute les contrôles de la clôture qui se font sans écriture.

- Le journal et la preuve du propriétaire.
- La provenance de mission et la lecture de la mission enregistrée.
- Pour une mission à dépôt géré, le contrôle du worker après exécution :
  attribution d’origine de la copie et ligne `managed_attempts`. La copie
  modifiable n’est pas relue. Le champ `repository_check` vaut `verified`, ou
  `not-managed` pour une mission sans dépôt géré. Ce contrôle prend un verrou
  partagé, non bloquant, sur la voie gérée le temps de la lecture.
- Le calcul de la transition de la tâche vers `blocked`, ensuite abandonné.

Un refus de l’un d’eux est renvoyé avec son code d’origine à la place de
l’aperçu (`managed-worker-…`, `managed-operation-busy`,
`agent-execution-task-transition`). L’aperçu reste une observation : il ne
compare pas la réservation de budget et n’écrit aucune ligne, et l’état peut
changer avant la clôture, qui refait chaque contrôle dans sa propre
transaction.

La répétition (`closure-rehearse`) est la forme exhaustive de l’aperçu : elle
exécute le code de la clôture lui-même, donc aucun contrôle ne peut y manquer.
Elle exige une racine ouverte en écriture et prend le verrou d’écriture le
temps de la transaction. Elle ne change aucune donnée ; les octets du fichier
SQLite peuvent toutefois différer ensuite, parce qu’une transaction annulée
laisse un autre contenu dans les pages libres. Pour constater l’absence de
changement, comparer le contenu des tables et non l’empreinte du fichier. Un
échec de validation (`commit`) n’est pas répété.

Un agent qui a échoué à l’enregistrement de son processus reste `starting`,
sans instantané d’exécution. Il n’a donc pas de limite figée pour la taille des
lignes de journal : la clôture utilise alors la limite des réglages
enregistrés courants. Un agent qui a un instantané garde sa limite figée.

Le moteur clôt seulement si toutes ces conditions sont réunies.

- Le journal de fin d’origine existe, il enregistre un échec ou une sortie
  incomplète, et il confirme la récolte du processus par le noyau.
- L’empreinte de la demande est celle du journal présent.
- Le superviseur enregistré appartient au même nom d’hôte et au même espace de
  PID, avec un identifiant de démarrage différent de l’actuel
  (preuve `previous-boot`).
- L’agent est un worker manuel, sans mission automatique.
- La ligne de l’agent est exactement celle du journal, ou sa mise en
  quarantaine par le moteur (`stopping`).

L’agent passe à `failed` (ou `interrupted` si un arrêt opérateur était
demandé). Le résultat d’exécution reste celui du journal d’origine. La tâche
passe à `blocked` et exige une revue : la clôture ne vaut ni validation ni
acceptation. Rien n’est relancé, remboursé ni signalé. Le journal de fin n’est
jamais modifié. L’agent, la tâche, l’événement de mission et les deux lignes de
journal d’agent sont écrits dans une seule transaction.

Une demande identique rejouée renvoie `replayed: true` sans écriture.

Après la clôture, le planificateur, la reprise et le rattachement relisent
l’agent clos comme une tentative en échec. Cette relecture vérifie les faits du
journal d’origine, la ligne terminale de clôture, la réservation et la présence
d’une seule ligne `incident` liée à l’empreinte du journal. Elle rapporte une
sortie complète seulement si le journal d’origine l’affirmait. La ligne
`incident` est donc la trace durable de la clôture : la clôture refuse
(`agent-closure-log-cap-insufficient`) plutôt que de l’écrire tronquée. La
clôture exécute elle-même cette relecture avant de valider sa transaction : si
l’agent clos n’était pas relisible, elle est annulée avec
`agent-closure-observation` et sa cause. La répétition exerce donc aussi ce
contrôle sur les lignes réelles.

| Refus | Cause |
| --- | --- |
| `agent-closure-request-invalid` | Demande mal formée ou champ inconnu |
| `agent-closure-request-agent-mismatch` | L’identifiant de la demande diffère de celui de la commande |
| `agent-closure-receipt-mismatch` | L’empreinte ne correspond pas au journal présent |
| `agent-closure-failed-original-required` | Le journal d’origine enregistre une réussite |
| `agent-closure-reap-not-confirmed` | Le journal ne confirme pas la récolte du processus |
| `agent-closure-owner-same-boot` | Superviseur du démarrage courant : utiliser `agent reconcile` |
| `agent-closure-owner-host-foreign` | Autre nom d’hôte, autre espace de PID ou hôte illisible |
| `agent-closure-manual-worker-required` | Agent de mission automatique ou rôle autre que worker |
| `agent-closure-active-agent-required` | Agent déjà terminé par une autre voie |
| `agent-completion-current-state-changed` | La ligne de l’agent a changé depuis le journal |
| `agent-completion-journal-missing` | Aucun journal de fin : cas non couvert |
| `agent-closure-log-cap-insufficient` | La limite de taille des lignes de journal couperait la trace de clôture |
| `agent-closure-record-required` | À la relecture d’un agent clos : trace de clôture absente ou liée à un autre journal |

Chaque refus laisse l’agent, la mission, les journaux et les événements
inchangés. Le journal d’agent garde une ligne `lifecycle` avec le texte fixe de
clôture et une ligne `incident` de la forme
`closure=operator proof=previous-boot receipt_sha256=… operator=…`. Elles se
lisent dans Suivi → Journaux et par `/api/v1/agent-logs`.

Limites. Deux machines qui partagent un nom d’hôte et une racine ne sont pas
distinguées par la preuve de démarrage ; la demande explicite de l’opérateur
couvre ce cas. Un agent sans journal de fin, un agent de mission automatique
et un journal d’origine réussi venant d’un démarrage antérieur restent hors de
cette commande. La commande existe en ligne de commande ; l’interface web ne
l’expose pas encore.

La [recette](../../tools/verification/recipes/agent-operator-closure.json)
exerce le témoin valide, la quarantaine, l’agent `starting` sans instantané,
le rejeu, la répétition, la liste des candidats et chaque refus sur une racine
de fixture. Pour le dépôt géré, la fixture porte
l’attribution d’origine d’un worker sans copie ni dépôt Git : elle prouve que
l’aperçu et la clôture refusent pour la même cause quand cette attribution
est altérée, et que le contrôle passe quand elle est intacte. Une clôture
aboutie sur une mission à dépôt géré complète n’est pas couverte par cette
fixture.

La route protégée `GET /api/v1/task-corrections?work=W&task=T` lit les reçus de la tâche ; `POST` avec `action=record` ou `action=withdraw` utilise le même corps que les commandes CLI. Les mutations exigent les droits `missions.write`, la session et la protection CSRF ordinaires. Dans Conduite, la fiche de tâche propose « Corriger l’agent », une consigne pour la prochaine tentative et le fil des reçus. Le retrait exige la séquence affichée. Après une réponse perdue ou une relecture impossible, actualiser la mission avant toute nouvelle action ; aucun rejeu automatique. Les textes sont affichés comme texte, les droits ne changent pas, et l’effet reste « non établi ». Le registre et cette route sont Linux uniquement ; le décodeur de requête reste portable.

Les reçus distinguent le cycle de vie daté, la décision du moteur et la décision de l’agent (non établie sans accusé explicite ; la route B reste hors lot). Une citation peut être observée dans un rapport de handoff enregistré pour la même tâche et sa tentative courante : le lecteur protégé contrôle le chemin, la limite persistée et l’empreinte avant de chercher son identifiant exact comme jeton complet (le prompt porte `Correction-ID`). La citation, son empreinte et sa date ne prouvent pas l’application. L’absence de rapport et un rapport d’une autre tentative restent explicites ; lecture ou empreinte en échec refusent sans succès vide. Chaque transition du registre écrit dans la même transaction un événement structuré `operator-correction` dans le journal d’activité, sans texte de consigne. Rejeu et aperçu annulé ne publient aucun doublon. Le lecteur valide les champs et garde la liaison à la tâche.


Dans Conduite, sélectionner une tâche dans le graphe ou les Couloirs affiche son inspecteur. Son bouton « Détail de la tâche » ouvre la modale des pièces et corrections par identité de mission/tâche, même pour une projection neutre telle que `intervention`. Les états et droits restent inchangés. Fermer rend le focus au déclencheur courant de la même mission/tâche ; une ancienne référence ne sélectionne jamais la même ID d’une autre mission.

Le dialogue borne son en-tête à30% de sa hauteur et le rend défilant au clavier : ce choix de présentation limite l’expansion de l’historique des corrections, sans limiter les reçus ni les opérations. La recette de revue humaine maintient le seuil de hauteur utile du rapport et exige que le bouton de validation soit dans la partie visible de l’en-tête.
