# Console Debug de Swarm

Dans **Administration → Console Debug**, activez l’interrupteur puis ouvrez
la console. L’interrupteur est désactivé à chaque chargement de la page.
La console charge ses données et Monaco à l’ouverture. Fermer la fenêtre
libère son éditeur et son journal en mémoire. Désactiver Debug ferme aussi
la fenêtre. Ces commandes ne modifient ni l’enregistrement des logs ni les
paramètres des agents.

Dans l’arborescence **Projet → Tâche → Exécution**, sélectionnez une tentative.
Le groupe **Orchestration et exécutions hors tâche** donne accès aux lancements
des orchestrateurs et aux tentatives non rattachées à une tâche enregistrée.

| Détail maximal | Événements visibles |
| --- | --- |
| Erreur | Erreurs, incidents et refus signalés |
| Avertissement | Erreurs, avertissements et limites |
| Info | Événements d’exécution et niveaux précédents. C’est le niveau initial. |
| Debug | Niveaux précédents, événements détaillés et faits disponibles dans les reçus |

La recherche d’une tentative utilise le filtre littéral du journal conservé,
sur l’ensemble des pages accessibles. Un curseur permet de parcourir les
correspondances. Le filtre de niveau agit sur la page affichée. Ctrl+F dans
Monaco recherche dans cette page. Retirez la recherche pour retrouver les faits
de fin d’exécution au niveau Debug sur la première page. Les journaux antérieurs
à la rétention ne sont pas récupérables dans cette console.

Les compteurs indiquent les niveaux présents sur la page chargée, y compris
ceux masqués par le filtre. **Erreur précédente** et **Erreur suivante** révèlent
chaque erreur dans Monaco et annoncent son rang. La navigation revient à
l’autre extrémité de la page quand elle atteint la première ou la dernière
erreur. Les faits de fin d’exécution portent l’heure du reçu quand elle est
disponible. En mode texte de secours, les compteurs restent visibles.

Les faits de fin d’exécution sont limités à des valeurs autorisées, comme le
code de sortie, le volume de sortie et l’état de la capture. Pour une tentative
d’orchestration, la console montre la phase enregistrée, les codes de refus et
les faits du reçu dont le moteur a enregistré l’empreinte. En l’absence de
cette empreinte, le diagnostic reste provisoire. Les projections de reçus
excluent les prompts, captures brutes, chemins et secrets. Les messages du
journal conservent le contrat de visibilité déjà appliqué à leur production.

```mermaid
flowchart LR
    A["Administration · Debug"] --> B["Projet → Tâche → Exécution"]
    B --> C["Lectures protégées · vue Administration"]
    C --> D["Journaux conservés · pages et recherche"]
    C --> E["Faits de fin d’exécution et reçus d’orchestration"]
    D --> F["Monaco en lecture seule"]
    E --> F
```

Si Monaco ne peut pas être chargé, le journal reste disponible en texte.
Un refus de lecture reste visible dans la console avec son code quand celui-ci
est fourni. Pour reprendre une lecture de projet en échec, refermez et rouvrez
sa branche. Consultez la [version anglaise](../en/ADMIN-DEBUG.md).

### Événements de soumission `task.submit.*`

Le moteur écrit quatre types d’événements dans le journal conservé d’agent
(`main.agent_logs`, lus par Suivi → Journaux et `/api/v1/agent-logs`) au point
d’effet de la soumission d’un rapport de tâche. Producteur : le moteur, jamais
l’agent. Consommateur : la lecture d’historique protégée, restreinte au couple
(mission, agent) propriétaire.

| Kind | Sens | Canal d’écriture |
| --- | --- | --- |
| `task.submit.applied` | Soumission enregistrée : la mutation et son handoff sont durables | Dans la transaction du moteur, visible après commit seulement |
| `task.submit.resumed` | Reprise rapprochée : une intention identique était déjà durable, zéro mutation | Dans la transaction, comme `applied` ; une ligne au plus par décision |
| `task.submit.refused` | Refus déterministe du point d’effet (mandat, termes, rapprochement) ; zéro effet produit | Après le retour arrière du propriétaire, en autocommit |
| `task.submit.failed` | Échec non décisionnel (stockage, commit) ; état à relire | Après le retour arrière, comme `refused` |

Les messages portent des identifiants (`work=… task=… attempt=…`), le code
stable de la cause (`code=…`) et, pour `applied`/`resumed` seulement, l’empreinte
du rapport (`report_sha256=…`). Ils excluent les chemins, les secrets, les
prompts et le texte d’erreur brut. L’identifiant d’agent d’une ligne
`refused`/`failed` est celui réclamé par la requête : sa présence n’établit ni
l’existence de l’agent ni une permission. L’ordre `seq` est un ordre
d’insertion ; deux refus concurrents peuvent s’intercaler. Un crash entre le
retour arrière et l’écriture perd la trace du refus sans altérer l’état de
mutation. Un échec d’écriture du journal n’annule jamais la mutation :
l’erreur primaire du parcours est retournée inchangée.

**Limite de la clé étrangère** : le schéma racine partagé porte
`agent_logs.agent_id → agents(id)` et le moteur ouvre sa connexion avec
`PRAGMA foreign_keys=ON`. Une ligne sans agent existant est donc impossible —
y compris avec un identifiant vide, que le contrat d’identité refuse
d’office. Un refus dont l’agent réclamé n’existe pas (ou qui ne porte pas
d’identifiant fiable) n’écrit **pas** de ligne : l’écriture échoue et reste
tuée côté moteur, l’erreur primaire du parcours étant retournée inchangée. La
trace de ce cas vit au point d’appel : le code stable (`task-report-agent-invalid`
notamment) figure dans la réponse CLI/API et, pour un appel relayé
authentifié, une ligne `outcome` du registre d’attribution du démon corrèle la
requête.

### Clôture opérateur d’un agent `closure=operator`

La clôture opérateur (`agent close-abandoned`, voir
[reprise des workers natifs](NATIVE-WORKER-RECOVERY.md)) écrit deux lignes dans
le journal conservé d’agent (`main.agent_logs`), dans la transaction qui clôt
l’agent. Producteur : le moteur. Consommateur : Suivi → Journaux,
`/api/v1/agent-logs` et la console Debug sur la tentative concernée.

| Kind | Message | Sens |
| --- | --- | --- |
| `lifecycle` | Texte fixe de clôture opérateur | L’agent est terminé, son échec d’origine est conservé, la tâche n’est pas acceptée |
| `incident` | `closure=operator proof=previous-boot receipt_sha256=… operator=…` | Preuve retenue, empreinte du journal de fin d’origine, opérateur observé par le moteur |

Les deux lignes n’existent qu’après le commit. Un refus de clôture n’écrit
aucune ligne : son code stable est renvoyé par la commande, et l’aperçu
(`agent closure-preview`) ou la liste (`agent closure-candidates`) le
redonnent sans écriture. La répétition (`agent closure-rehearse`) écrit ces
lignes dans sa transaction puis les annule : elles n’apparaissent jamais. Un
rejeu identique n’ajoute aucune ligne. Les
messages excluent le prompt, les captures, le chemin de la copie et le
tuple d’hôte du superviseur.

Limites. Ces lignes ne passent pas par l’émetteur structuré à niveaux : leur
niveau dans la console découle du `kind`. L’affichage dans la console Debug
n’a pas été vérifié sur un serveur ; la présence et le contenu des lignes sont
vérifiés par la [recette](../../tools/verification/recipes/agent-operator-closure.json)
sur une racine de fixture. L’interface web ne lance pas la clôture.

### Échec d’une revue dans Conduite

La fiche d’une tâche soumise peut relire l’incident de sa revue courante avec
les droits des journaux et la révision affichée. Le moteur rapproche le reçu
avec la ligne d’exécution, l’événement et le certificat d’origine. La fiche
affiche la frontière atteinte, le code de sortie quand il est connu et la limite
de reprise sur un dépôt géré. Un échec de lecture garde son propre message.

Le message Unix est une catégorie issue du texte rapporté par le fournisseur.
Swarm renvoie un code fixe, sans recopier les captures, les chemins, ni les
prompts. Cette lecture ne donne aucun droit de relance ni de validation.

### Phases d’une revue native Rust

Filtrez sur `"phase":"summary"` pour lire une synthèse de fin de tentative.
Elle regroupe la durée totale, le dernier jalon observé, la cause stable,
la révision connue, les tailles du prévol et la version compilée. Les champs
d’issue absents ou nuls correspondent à des faits non établis. Les lignes
d’étape restent disponibles pendant l’exécution et le rejeu exact ne crée pas
de synthèse. La ligne `receipt` confirme la conservation du reçu ou en indique
l’échec. `process` expose aussi les expirations, l’interruption et le nombre
d’erreurs du transport observées.

Dans **Suivi → Journaux**, ouvrez le journal de l’agent producteur de la tâche
soumise. Cherchez `review_attempt`, puis copiez son empreinte complète dans le
filtre de texte pour suivre une tentative. Le filtre de type reconnaît
`review-info`, `review-warn` et `review-error`. La lecture native filtrée
`GET /api/v1/logs` applique la politique de pagination enregistrée. Avec le
relais Authority, cette lecture et `GET /api/v1/agent-logs` exigent les droits
de lecture et de vue Journaux. Le flux Agents en direct omet ces lignes. Le
journal applicatif du relais conserve ses propres droits et sa rotation.

Au-dessus du journal exact, la **lecture guidée** liste les événements de revue
structurés des lignes affichées. Chaque entrée donne le numéro de ligne, le
niveau en toutes lettres (Détail, Info, Attention, Erreur, Critique), l’étape,
l’issue, la cause et la reprise quand le producteur les fournit, puis la durée.
Le numéro de ligne est un bouton : il fait défiler le journal exact jusqu’à
cette ligne, la sélectionne et y place le focus, sans modifier son contenu.
Le code stable du producteur reste affiché à côté de son libellé. Le titre
indique le nombre d’entrées et, s’il y en a, le nombre d’avertissements et
d’erreurs, y compris ceux situés plus bas dans la liste. La liste suit la
recherche et le filtre de type de la page. Elle est absente quand aucune ligne
affichée n’est un événement structuré.

Une ligne est reconnue quand son message est un objet JSON portant une étape
`phase` et un niveau `level` du vocabulaire de journalisation, avec `cause`,
`outcome` et `resume` absents ou textuels. Toute autre ligne reste dans le
journal exact seulement. Une étape, une issue ou une reprise inconnue de
l’interface s’affiche avec son code tel qu’il a été écrit. Les libellés sont
tenus dans `web/cockpit-native-logs.js` ; un nouveau code du moteur y est
ajouté avec sa traduction dans `locales/en.json`. Le journal exact, l’export et
les droits de lecture sont inchangés. Les événements que le conducteur écrit
seulement sur sa sortie n’apparaissent pas dans cette page.

Le moteur produit les événements pour l’exécution de `task review`, y compris
l’entrée de mission qui réutilise ce chemin. Il associe le prévol à une tentative
productrice vérifiée avant l’assemblage. Les inspections `review-preview` et
`review-inputs` et le rejeu d’un résultat conservé ne produisent aucune nouvelle
ligne. Un refus avant l’identification du producteur ne crée aucune entrée dans
un journal de mission. Les écritures utilisent le journal existant avec son
horodatage et son plafond de message. Le moteur écarte un message structuré
entier si le plafond ne permet pas de le conserver. Le résultat expose séparément le code sûr d’un
défaut d’écriture. En cas de refus, il rejoint les causes de la réponse JSON.
L’issue métier reste celle de l’opération d’origine.

| Phase | Faits observables |
| --- | --- |
| `preflight` | Limites effectives de sources, de fichiers et du prompt, avec les tailles déjà observées. Le refus de taille peut précéder la réservation. |
| `reservation` | Identifiant de revue créé, révision, consommation et plafond d’appels après l’engagement, ou code du refus. |
| `execution` | Début de la préparation du processus après réservation, avec identifiant de revue et révision des réglages. |
| `grant` et `process` | Enregistrement du helper, autorisation de porte, envoi du grant, état du canal et refus sûrs, dont les codes d’identité et Biba connus. L’envoi du grant laisse l’exécution du fournisseur indéterminée. |
| `reply` et `receipt` | Issue du décodage, avis agrégé, code de sortie, compteurs et troncature observés. Un échec de conservation du reçu a sa propre phase. |
| `publication` | Avis enregistré, applicabilité et état de la tâche lorsque le moteur les connaît. |
| `selector-pass` | Le sélecteur automatique du conducteur a dépassé une revue en cours dont le propriétaire est parti et dont la publication n’est pas engagée ; le lot suivant est revu. Info. |
| `selector-hold` | Le sélecteur s’arrête sur une revue en cours qui demande une réconciliation : attente du conducteur, pas un échec. Warn, code `review-running-state-requires-reconciliation`, reprise `reconcile-current-review`. |
| `selector-reconcile` | En mode de réconciliation automatique, le conducteur commence lui-même la réconciliation d’une revue dont le propriétaire est parti. Info ; l’issue est portée par `publication`. |
| `selector-await` | Aucune nouvelle revue n’est ouverte tant qu’un avis favorable encore publiable attend sa publication. Warn, code `review-awaits-managed-publication`, reprise `publish-reviewed-task`. |
| `intent-completed-stale` | Un retrait de revue périmée a achevé une intention de publication inscrite pour un verdict. Warn, issue `observed`, code `review-verdict-intention-retired-stale`, identifiants de revue, de tâche et d’intention. |

Les quatre phases `selector-*` sont écrites par la sélection automatique du
rôle de revue de `mission watch`, dans le périmètre de l’agent producteur de
la revue concernée, une seule fois par décision et non à chaque cycle. Leurs
faits nomment seulement la revue et la tâche. Un échec d’écriture ne change pas
la décision ; il rejoint les causes de la réponse. `intent-completed-stale` est
écrit après la transaction du retrait : c’est un diagnostic, la trace durable
est le registre de progression de la revue. Le rendu de ces phases dans
l’écran Administration n’est pas vérifié dans ce lot : un code sans libellé
s’affiche tel quel.

La corrélation est l’empreinte de l’intention structurée, visible dans le
périmètre du producteur. Une tentative peut avoir plusieurs issues distinctes
pour une même phase. L’écriture garde une seule ligne par phase et code d’issue
pour cette empreinte. La durée est mesurée avec l’horloge monotone, les compteurs
absents restent indéterminés, et seuls les motifs canoniques connus ont une
condition de reprise. La projection exclut le texte des sources, prompts,
réponses, erreurs privées, chemins, jetons et identifiants fournisseur. Aucun
contrôle Bell–LaPadula supplémentaire n’est exécuté dans ces frontières de
revue. Les refus du relais restent soumis à son diagnostic existant.

La [recette de revue native gérée](../../tools/verification/recipes/native-managed-reviewer.json)
inclut le succès, le refus de taille, le rejeu et le filtrage CLI/HTTP dans une
racine isolée. Le test de politique Authority
`exclusive_route_requires_view_permission` couvre le refus de vue et sa
contrepartie autorisée.

## Erreurs du moteur Rust dans le journal système

Sous Linux avec journald, la CLI `swarm-rust` publie un événement structuré
lorsqu’une commande échoue, y compris avant l’ouverture d’une mission.
L’observateur HTTP natif publie les échecs et les lectures dégradées qu’il reçoit.
Le journal contient des codes stables, la famille de commande, le niveau, le
statut ou le code de sortie et, pour une commande, sa durée. Un indicateur
signale qu’un effet Work est connu. Les identifiants, arguments, requêtes,
réponses et messages privés restent hors de cette projection.

Le relais reçoit uniquement l’événement filtré sur son entrée standard. Sa ligne de commande fixe protège la commande d’origine lorsque journald capture les arguments. Filtrez par SWARM_PROCESS_ID pour retrouver le processus Rust d’origine pendant le même démarrage.

```sh
journalctl SYSLOG_IDENTIFIER=swarm-rust SWARM_COMPONENT=swarm-cli
journalctl SYSLOG_IDENTIFIER=swarm-rust SWARM_COMPONENT=swarm-web
```

L’accès et la conservation suivent la configuration du journal système.
Si le datagramme est refusé, la réponse JSON garde son erreur d’origine
et indique `application_log.code = application-journal-unavailable` quand
ce canal de réponse est disponible. L’observateur web ajoute le même champ
à l’événement de sortie. Ces événements couvrent les frontières observées,
pas tous les `Result` intermédiaires, les arrêts forcés ou les paniques.
Le journal applicatif du relais et les journaux de mission restent distincts.

Un refus avant admission HTTP est publié sous SWARM_OPERATION=http-admission avec le statut envoyé et la cause stable. Le premier échec de journalisation de ces refus figure sous refusal_application_log dans le résumé de sortie normale. Les erreurs de connexion HTTP avant réception des en-têtes restent dans le résumé du serveur.

Quand le moteur ne répond pas, le relais affiche une page de reprise pour
une navigation authentifiée dans le cockpit. Elle garde le statut HTTP 502
et le code de diagnostic. La panne apparaît dans les logs applicatifs sous
la famille de requêtes cockpit. Recharger revient à la même vue. Les appels API
gardent leur réponse texte. En cas de panne d’écriture du journal du relais,
stderr indique la catégorie IO et le numéro errno éventuel.

## Journal d’accès

**Connexions**, les exports et le **Tableau de bord** partagent les filtres
de période et de session. Le tableau de bord compte aussi les connexions
refusées sans session quand elles satisfont les critères applicables. Les
dernières connexions listent les ouvertures réussies. **Actions d’administration**
présente le résultat corrélé aux intentions de l’administration Authority. Un
résultat historique sans corrélation reste inconnu. Pour purger, il faut le
droit d’audit et celui de gestion des comptes. La lecture seule ne permet pas
la purge.

Les groupes proviennent du compte authentifié au moment de l’événement.
L’adresse est celle du pair TCP immédiat, qui peut être un proxy. Le démon
n’interprète pas les en-têtes transmis comme preuve de provenance. Les réseaux
utilisent /24 en IPv4 et /64 en IPv6. Le filtre réseau s’applique aux sessions
comme aux agrégats. L’activité horaire est en UTC. Le ratio donne les intentions
d’action et les consultations comptées sur le même périmètre. Les anciennes
lignes sans ces informations les laissent absentes.

Dans le détail d’une session, l’identifiant de suivi d’une requête relayée
permet de rechercher ses diagnostics dans **Logs applicatifs** si le compte
peut ouvrir cette console. Les diagnostics à **Debug** montrent les étapes
d’identité, d’habilitation et de relais, puis l’issue observable. Un échec
de transport après une intention donne un résultat 502 dans l’audit. Les
entrées peuvent manquer si le niveau ou la rétention les a écartées. Les
diagnostics n’ajoutent ni IP, ni en-tête, ni contenu de requête. Les réponses réussies aux lectures du moteur sont au niveau Debug. Les succès des mutations sont au niveau Info. Les refus restent au niveau Warn et les erreurs serveur au niveau Critical.

Le filtre hors ressources d’administration exclut les événements dans la vue ou l’API d’administration. Le filtre sans administration porte sur les droits actuels du compte. Un refus de préparation après une intention, comme HTTP 413 pour un corps trop volumineux, conserve son résultat et son identifiant.

## Logs applicatifs du relais

Dans **Administration → Comptes et accès → Logs applicatifs**, ouvrez la
console dédiée. Le démon vérifie l’habilitation de gestion des comptes sur
chaque lecture et écriture. Les appels HTTP aux missions, tâches, actions
Trust et revues de préparation enregistrent les étapes du relais. Les codes
Biba ou Bell–LaPadula issus de la projection autorisée restent visibles. Les
journaux de mission ont leurs propres frontières de lecture.

La vue de rotation affiche la taille du journal actif par rapport au seuil,
le nombre d’archives comparé à la rétention enregistrée, le volume archivé et
la dernière rotation observée. Si la rétention a baissé, elle indique le nombre
d’archives à retirer au prochain déclenchement. La colonne **Source** distingue
le journal actif des événements archivés et indique la date de l’archive. Dans **Options de lecture**, le
filtre de source applique recherche, fenêtre d’octets et pagination au seul
ensemble sélectionné. Une écriture dans le journal actif ne rend pas une
lecture des archives obsolète tant que les archives n’ont pas changé.

La recherche littérale et le seuil de gravité s’appliquent à la fenêtre
d’octets choisie sur les archives conservées suivies du journal actif.
**Début** et **Fin** retiennent seulement les lignes entières comprises dans
la fenêtre, bornée par la taille de rotation enregistrée. **Tout l’historique**
parcourt l’ensemble conservé par pages. Le nombre de lignes par page peut
être réduit pour la consultation. L’ordre, les boutons de page et de
correspondance, le retour à la ligne et le compteur guident la lecture.
Les téléchargements TXT et HTML contiennent les colonnes de la page affichée.
Échap ferme la console et replace le focus sur son raccourci.

**Actualiser** rejoue les critères appliqués et ouvre une nouvelle lecture.
Entre deux pages, une rotation ou de nouvelles écritures peuvent rendre la
lecture précédente obsolète. Un refus ou une erreur de lecture s’affiche et
efface les anciennes lignes.

Les filtres appliqués de recherche, de niveau, de source et de position
s’affichent au-dessus du tableau. Retirer une pastille relance la première page
avec les autres critères appliqués. Si l’instantané expire entre deux pages,
**Reprendre la lecture** recharge la première page avec ces mêmes critères.
La source Archives signale explicitement l’absence d’archives conservées.

L’onglet **Journal** s’ouvre par défaut et regroupe la recherche, les résultats
et les exports. L’onglet **Rotation et rétention** affiche les mesures et les
réglages. Les flèches gauche et droite, Début et Fin changent d’onglet au clavier.
La recherche surligne le texte exact dans les cellules affichées, avec la casse
saisie. Un rapprochement dans un champ du journal non affiché peut produire une
ligne sans surlignage. Les réglages commencés et les filtres restent disponibles
quand on change d’onglet. Les exports conservent le texte des cellules.

Le démon Rust inscrit le démarrage de son écoute au niveau Info dans le
journal applicatif. Une lecture invalide ou un instantané expiré émet un
événement Warn sur la sortie d’erreur du démon. Un échec interne de lecture
y émet un événement Error. Le diagnostic contient le statut HTTP et le code
stable. Cette destination préserve les instantanés de `authority.log`.
Le texte des filtres et la valeur de l’instantané restent hors de ces événements.

Pour une consultation d’audit Trust relayée par Authority, filtrez le Journal
sur `trust-audit-transaction`. L’issue HTTP du moteur apparaît à l’étape
`engine-reply` avec le statut, le niveau et l’identifiant de requête du relais.
Une consultation réussie apparaît en Info, un refus d’habilitation en Warn
avec le code moteur `authorization_required`. Le journal ne contient ni le
jeton, ni l’identifiant de transaction, ni le rapport d’audit. Le reçu
`audit-access` reste la preuve métier de la consultation enregistrée.

Filtrez sur `trust-public-verify-checkpoint` pour retrouver une vérification
stricte de checkpoint relayée. La réussite apparaît en Info (HTTP 200). En
l’absence du checkpoint requis, le moteur renvoie HTTP 409 et Authority
conserve le code stable `trust-proof-integrity` en Warn. Le motif détaillé
reste dans la réponse existante. Le journal conserve l’identifiant de
requête, hors contenu de preuve, ancre, clé et signature.

Filtrez sur `trust-public-anchor` pour retrouver l’émission d’une ancre signée.
Une émission réussie apparaît en Info (HTTP 200). Une clé absente, inactive ou
indisponible dans le processus signataire produit un diagnostic Critical
(HTTP 500), avec le code stable du moteur. Le journal garde la corrélation
de la requête et exclut le paquet d’export et le matériel cryptographique.
Au terminal, `trust public-verify` rend son verdict sur `stdout`. Un
`trust public-anchor` sans capacité privée dans son processus retourne le
code 2 et le motif sur `stderr`.

Filtrez sur `project-memory-withdraw` pour retrouver une demande de retrait
de mémoire depuis l’interface. Le relais journalise l’issue du moteur et son
identifiant de requête sans le motif saisi, l’identifiant de la leçon ou son
contenu. Une leçon inconnue donne HTTP 400, niveau Warn et code
`project-memory-refused`. Le terminal rend ce refus sur `stderr`, code 2,
avec `stdout` vide. Les formats Rust `Display` et `Debug` des erreurs de
mémoire exposent des codes stables. La cause SQL est accessible via le type
d’erreur pour le diagnostic interne.

Le journal actif reste dans le répertoire déclaré du démon, sous
`authority.log`. Lorsque l’événement suivant dépasserait la taille configurée,
le fichier actif devient une archive entière. La rétention réduite s’applique
à la rotation suivante. Les valeurs livrées sont 8 Mio, 3 archives et 200
lignes. Les réglages conservent leur contrôle de révision. Le contrat historique
de `GET /log?q&level` reste disponible. La console reconnaît l’extension par
`history_version` et reconnaît les compteurs et sources par `rotation_version`. Une ancienne version du démon conserve la consultation
du lot récent avec les commandes compatibles.

La [recette de consultation](../../tools/verification/recipes/authority-application-logs-ui.json)
exerce la fenêtre dans Chromium avec des réponses simulées. Elle vérifie les
commandes, le clavier, les refus, la reprise, les réponses obsolètes et les
deux langues et thèmes sur mobile. Les vérifications HTTP des fichiers
conservés s’exécutent avec un moteur et un démon de fixture via
`tests/authority_app_logs_http_ui.cjs MOTEUR DÉMON SORTIE_NEUVE`.
La recette attend les capacités natives protégées avant d’ouvrir l’interface Admin. Les « Réglages du moteur » se trouvent au-dessus du raccourci des journaux et s’agrandissent à la fin de leur lecture, ce qui déplace le raccourci de plusieurs centaines de pixels. Après navigation dans l’audit, le contrôle attend donc la fin de cette lecture, signalée par les boutons **Recharger** du panneau, puis centre le raccourci et attend la même position sur deux images consécutives. Il vérifie ensuite la cible réelle du pointeur et exige un clic navigateur authentique ainsi que l’ouverture synchrone du dialogue. Le clic n’est jamais retenté. Un raccourci masqué ou couvert et un clic sans ouverture sont des refus explicites ; ce dernier indique le déplacement observé. La lecture des réglages et la stabilisation du raccourci disposent chacune de 10 secondes, même si la recette HTTP désactive le délai de la page. Si l’une de ces attentes expire, le contrôle échoue avant le clic. La fixture Chromium couvre l’obstruction, le raccourci masqué, le clic non reçu et la lecture tardive avec le vrai panneau de réglages.

Le contrôle GitHub Actions **Check authority log rotation and history through Admin**
exécute les tests ciblés, la fixture Chromium, puis le parcours authentifié avec le moteur de distribution
et le démon de production compilé en release. Il conserve les empreintes des deux
binaires et le rapport des assertions.

Si la compilation du moteur échoue avant la recette, l’artefact CI
`native-compiler-failure` conserve les sorties du collecteur et les
diagnostics Cargo disponibles.

La recette navigateur conserve le code public reconnu d’un éventuel HTTP
503 sur la liste des travaux, sans retenir le corps de la réponse. Ce
diagnostic ne transforme pas le refus en test réussi.

[Règle de codage des journaux](../../.claude/rules/structured-logging.md).

Le nom d’affichage et le droit d’administration observé sont enregistrés avec le compte authentifié.
