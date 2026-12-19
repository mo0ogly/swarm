# Biba Rust — architecture et contrat technique

[Bell-LaPadula : capacités disponibles et limites](BELL-LAPADULA.md).

Biba est la règle d’intégrité de référence de Swarm, confirmée par l’utilisateur
le 26 octobre 2026. Cette exigence concerne la cible ; le raccordement actuel
couvre le noyau `trust` local, pas toutes les missions Rust. Cette page décrit
les producteurs et consommateurs inspectés, sans transformer une cible en
fonction livrée. [Guide opérateur](../actions-confiance-rust.md) ·
[English](../en/BIBA-RUST.md) ·
[audit daté](../plans/migration-rust/evidence/20261026-biba-integration-audit/PLAN.md).

## Modèle et frontière de confiance

Pour l’introduction, la distinction avec Bell–LaPadula et les exemples de
remboursement client et de facture fournisseur, voir
[Biba et agents IA](BIBA-AGENTS.md). Leurs diagrammes décrivent une architecture
de référence, distincte des connecteurs simulés implémentés ci-dessous.

La [séparation des rôles et la chaîne d’audit](BIBA-GOUVERNANCE-AUDIT.md)
complètent cette cible, avec les limites des chaînes de hachés, signatures et
témoins indépendants ; elles n’étendent pas les mécanismes livrés par cette page.

Le contrat retient Biba strict, avec quatre niveaux ordonnés I0–I3.
Pour les accès ordinaires, `check_biba` applique : lecture si sujet ≤ objet ;
écriture et invocation si sujet ≥ cible. C’est un contrôle d’intégrité, distinct
de la confidentialité, de l’authentification et du confinement Linux.
Référence historique : K. J. Biba,
[MTR-3153, 1975](https://seclab.cs.ucdavis.edu/projects/history/papers/biba75.pdf) ;
la [notice CERIAS de la révision 1977](https://www.cerias.purdue.edu/apps/reports_and_papers/view/2834/)
identifie ESD-TR-76-372. Les niveaux et procédures ci-dessous sont le contrat
Swarm ; ils ne constituent pas une certification externe.

| Frontière | Autorité réelle | Limite |
| --- | --- | --- |
| CLI locale / configuration | opérateur possédant la racine ouverte | pas une identité métier déduite de `actor` |
| HTTP / configuration | session native, Host/Origin, CSRF et racine liée | le cookie opérateur est distinct du jeton métier |
| Commande métier | identité courante retrouvée par empreinte du jeton | `actor` et `integrity` envoyés ne confèrent aucun droit |
| Objet officiel I2 | mandat admis, action, accord et effet simulé | labels fixes du protocole, pas une classification client |
| Lectures métier | `read-object` I2, `read-original` I1 | passent par le moniteur de lecture |
| Audit opérateur | `show`, `export`, `anchor` | hors contrôle de lecture du principal métier |

Les admissions sont des procédures de confiance nommées : I3 crée un nouveau
mandat I2 ; une demande authentifiée conforme au mandat crée une nouvelle action
I2 en attente. L’original et son empreinte restent conservés. Ce passage ne
hausse jamais le niveau du demandeur et ne constitue pas une invocation directe
autorisée d’un effet I2 par I1. La configuration et l’audit opérateur font partie
de la base de confiance ; une session opérateur ne doit pas être donnée à un
agent dont on attend l’isolation par le seul jeton métier.

Après bootstrap de la racine, preview/apply HTTP exigent maintenant une identité I3/admin courante sous verrou, avant même un replay. La CLI opérateur reste une voie de reprise distincte. Le cookie demeure une autorité opérateur pour les autres routes : cette tranche ne qualifie pas une isolation native globale.

## Raccordement implémenté

**Tranche du 27 octobre** : les retours métier et les anciens replays passent par `trust/response.rs`. I1/I2 peuvent lire l’objet I2 ; I3 reçoit uniquement l’accusé nommé `trust-status-ack-v1` (identifiant et état fermé, sans paramètres ni original). L’objet n’est pas relabellé, aucun droit n’est donné. Le statut n’est ni une approbation ni une preuve d’acceptation. La publication et les erreurs tardives restent attribuées. Voir le plan et les preuves de la tranche pour distinguer source, candidat vérifié et version installée.

```mermaid
flowchart TD
  UI[Page trust-actions et Admin] --> HTTP[Session native et CSRF]
  HTTP --> API[service/trust.rs]
  CLI[CLI trust et jeton en environnement] --> CLIR[swarm-cli/trust.rs]
  API --> PRINCIPAL[RootStore::trust_as_principal]
  PRINCIPAL --> LOCK
  CLIR --> STORE[RootStore::trust]
  STORE --> LOCK[Racine ouverte et flock historique]
  LOCK --> CFG[Configuration opérateur]
  LOCK --> AUDIT[Audit opérateur]
  LOCK --> EXEC[trust/operations.rs]
  EXEC --> AUTH[Politique prise en charge et identité courante]
  AUTH --> REPLAY[Rejeu lié au contenu et à l'autorité]
  REPLAY --> RETURN[trust/response : objet lisible ou accusé]
  RETURN --> PUB
  AUDIT --> PUB
  AUTH --> TRANS[Admission et transitions exactes]
  TRANS --> MON[check_biba pour lecture écriture invocation]
  MON --> SPI[Deux connecteurs simulés fixes]
  TRANS --> STATE
  SPI --> STATE[État et preuves sous le même verrou]
  CFG --> ADMIN[HTTP : I3 courant après bootstrap]
  ADMIN --> CONFIG[Preview ou état de configuration opérateur]
  CONFIG --> PUB[Sortie typée ; publication si mutation]
  STATE --> RETURN
```

Producteurs : `swarm-engine/src/biba.rs`, `trust_types.rs`, `trust/command.rs`,
`trust/config.rs`, `trust/operations.rs`, `trust/proof.rs`,
`root_store/trust_store.rs`. Entrées : `swarm-cli/src/trust.rs` et
`swarm-web/src/service/trust.rs`, sous `rust/crates/`. L’UI servie est
`web/trust-native.html`, `.js`, `.css`, avec les ressources i18n embarquées.
Le moniteur pur n’est pas, à lui seul, un moniteur de tous les accès du moteur.

## Admission, accord et effet

```mermaid
sequenceDiagram
  participant A as Admin I3
  participant R as Demandeur I1
  participant M as Service trust propriétaire
  participant V as Approbateur I2
  participant E as Service effet I2
  participant S as État local et registre simulé
  A->>M: mandate-create avec termes exacts
  M->>S: Nouveau mandat I2 et preuve attribuée
  R->>M: request avec jeton, mandat et clé idempotente
  M->>S: Original conservé et nouvelle action I2 en attente
  V->>M: approve avec digest et paramètres exacts
  M->>S: Accord séparé sous politique courante
  E->>M: commit avec identifiant de l'action
  Note over M,S: Verrou exclusif : identité, mandat, révision, accord et contenu revalidés
  M->>S: Intention, entrée native unique et reçu
  alt Réponse simulée perdue
    M-->>E: unknown
    E->>M: reconcile
    M->>S: Lecture du reçu natif exact, sans second effet
    M-->>E: reconciled
  else Réponse connue
    M-->>E: committed
  end
```

Le rôle seul ne suffit pas : `approve` exige une écriture I2 autorisée et, si
la politique le demande, un sujet distinct du demandeur ; `commit` exige une
invocation I2 autorisée. I3 est également autorisé par la comparaison de niveaux,
sous les rôles requis. Une révision de configuration périme les anciens mandats.
La révocation empêche un nouvel effet ; la réconciliation d’un effet déjà observé
reste possible et ne l’annule pas. Un rejeu restitue un résultat historique à la
même autorité courante ; il ne prouve pas une nouvelle admission du mandat.

Les connecteurs fermés version 1 sont `local-ledger-simulation` et
`local-access-simulation`. Ils partagent le domaine d’idempotence. Le second
écrit un registre d’accès simulé, pas des droits système. Aucun fournisseur
arbitraire, programme, URL ou paiement réel n’est exécuté.

## Persistance, politiques et erreurs

L’état schéma 1 réside dans `.swarm/trust-actions.json`, les originaux en base64
dans cet état ; le verrou est `trust-actions.lock` et la clé HMAC séparée
`trust-actions-proof.key`. La racine est liée à son instance ouverte. Les
écritures passent par les primitives de stockage atomique ; une fermeture ou
une erreur de sortie tardive conserve `trust_publication`. Une erreur ne prouve
donc pas l’absence d’effet : relire la même action et réconcilier si nécessaire.
La clé perdue n’est pas régénérée pour une histoire configurée. Une initialisation
Go en attente ferme les mutations, sans reprise automatique portée ici.

Les quatre politiques, bornes, unités et sens de zéro sont décrits dans le
[guide](../actions-confiance-rust.md#parcours-public). Elles suivent
configuration → validation → aperçu/application révisionnés → Admin/CLI/API →
transitions. La rétention est enregistrée, sans purge dans ce noyau. Les limites
de représentation (état 8 Mio, commande 16 Mio, clé 32 octets) sont exposées
séparément des choix opérateur. L’activation reconnue d’une politique avancée
non portée ferme les opérations. `trust/extensions.rs` refuse les noms inconnus,
types erronés et doublons de clés de politique. La configuration n’accepte plus
de modification d’un bloc non porté : omission/null conservent ; seuls les
mêmes octets compacts d’un bloc existant peuvent être retransmis. Les anciens
blocs inactifs restent relus sans réécriture, sous contrôle structurel. Ce
contrôle ferme les cas de l’audit sans prétendre porter toute la validation
métier des sous-schémas ni leurs consommateurs. L’audit du 26 octobre reste intact.

Un refus métier produit `state:denied`, une preuve attribuée et aucun changement
de mandat/action/effet. Format, authentification et conflit restent des erreurs
distinctes (CLI 2/4/3, HTTP 400/403/409 selon la cause). `verify` est pur : export
v2, ancre HMAC schéma 1 et clé acquise séparément. La vérification n’atteste ni
heure tierce, ni protection contre le même UID, ni acceptation indépendante.

Le [coffre P02](P02-TOKEN-VAULT.md) expose une substitution en mémoire par lot
et une résolution sous mandat dans l’API Rust locale. La préparation de facture
Q04 utilise ce coffre pour produire une projection et un brouillon minimal.
L’envoi du brouillon relève du pilote.

Le récepteur mémoire `record_with_diagnostics` consigne le refus ou l’ajout
d’un brouillon dans le journal et la console autorisés. Les sorties excluent
les termes et le destinataire. Une panne de sortie laisse le résultat métier
intact et fournit une erreur d’écriture ou de vidage pour le canal concerné.
La trace d’ajout concerne ce seul récepteur mémoire.

## Confidentialité Bell-LaPadula — administration livrée, contrôle partiel

Confidentialité distincte de l’intégrité Biba, indépendante et combinable :
une classification est un niveau ordonné plus des compartiments ; la lecture
exige que l’habilitation domine la source, la sortie une destination dominant
le domaine d’exécution fixe. La crate `swarm-confidentiality` porte ces
contrats de données purs, sans contenu privé dans les diagnostics. Ce qui est
vérifié (tests unitaires et d’intégration datés du 31 octobre 2026) :
validation et dominance/combinaison, domaine fixe lié à la révision de
politique, historique persisté révisionné avec replays contrôlés, refus des
sujets inconnus et des catalogues qui relabellisent l’historique. Ce qui ne
l’est pas : attribution des contenus réels, médiation fichiers/réseau/
fournisseurs, déclassification humaine — d’où `runtime_enforced:false` et
`runtime_authorized:false`, maintenus dans chaque réponse.

```mermaid
flowchart TD
  ADMIN[Admin I3 authentifié] --> CLI[CLI trust et HTTP trust-actions]
  CLI --> OPS[trust/confidentiality.rs]
  OPS --> POL[Historique révisionné trust-actions.json]
  POL --> CHECK[blp-check : diagnostic sur étiquettes fournies]
  CHECK --> OUT[Classification de sortie calculée]
  OUT -. Attribution des contenus réels à construire .-> PROD[Producteurs protégés]
  PROD -. Domaine fixe par exécution à construire .-> MON[Moniteur fichiers réseau fournisseurs]
  MON -. Déclassification humaine exacte à construire .-> HUM[Validation humaine des octets et destinataires]
```

Arêtes pleines : administration et diagnostic vérifiés, non autorisants.
Arêtes pointillées : cible étiquetée, aucun contrôle actif. Les réponses
portent `runtime_enforced:false` ; le raccord des producteurs et consommateurs
réels reste le critère d’activation, jamais le passage des drapeaux à true.
Suivi et critères : [BLP-APEX](../plans/actions-confiance/BLP-APEX.md) ;
preuves : `docs/plans/actions-confiance/verification-blp/`.

## Cible Biba transversale — raccordements non livrés

```mermaid
flowchart TD
  AG[Agents et fournisseurs] --> LA[Lancement et politiques propres]
  LA --> MISS[Missions, tâches, mémoire et fichiers]
  MISS -. Raccordement Biba à construire .-> REF[Identité et provenance des objets]
  REF -. Médiation de chaque accès .-> MON[Moniteur Biba commun]
  MON -. Admission nommée si nécessaire .-> OBJ[Objets officiels protégés]
  OBJ -. Autorisation exacte à chaque effet .-> CON[Connecteur autorisé]
  TRUST[Parcours trust livré] --> MON
```

Les traits pointillés sont une cible, pas des contrôles actifs. La lecture de
`agent_launch::prepare`, `agent_launch_preflight` et `mission_start` montre des
contrôles propres de politique/révision/fournisseur, sans raccord Biba aux
identités et objets `trust`. Sur la baseline auditée, un agent accédait aux fichiers selon ses droits
OS. Le candidat ci-dessous ajoute une barrière aux helpers locaux ; cela ne
raccorde pas encore toutes les voies au moniteur applicatif. Avant de qualifier Biba
pour tout Swarm, il faut inventorier et raccorder lectures, écritures, commandes,
mémoire, imports/restaurations et effets, ainsi que leurs chemins directs.

Critère observable de raccordement : une identité de fixture basse ne peut ni
écrire un objet officiel, ni invoquer un effet supérieur, ni faire passer une
sortie non endossée pour une décision protégée ; une identité haute ne lit pas
un original inférieur par une lecture métier. Chaque refus est attribué, sans
effet protégé, y compris après rejeu, retrait ou redémarrage. Une admission doit
créer un nouvel objet relié à son original, sous autorité nommée. Les parcours
hors moniteur restent des écarts, même si les tests du module pur sont verts.

## Vérification reproductible et limites

`tests/rust_trust_biba_unit.py`, `tests/rust_trust_biba.py` et
`tests/rust_trust_biba_ui.cjs` portent les gardes existantes ; le manifeste est
`tools/verification/recipes/trust-biba-rust.json`. Séparer résultats sur les
sources du jour, profil de test, binaire de production réellement exécuté et
octets embarqués servis. Une modification concurrente du workspace interdit
d’assimiler automatiquement ces quatre ensembles. Le catalogue anglais du
binaire installé peut différer du catalogue du workspace : conserver le refus
de comparaison et vérifier les libellés réellement rendus séparément.

L’audit et ses résultats datés se trouvent dans
`docs/plans/migration-rust/evidence/20261026-biba-integration-audit/`.
Les résultats de l’ancien portage restent historiques ; ni leur réemploi borné,
ni ce document, ni les schémas n’établissent une conformité globale.

## Frontière Linux transversale — candidat en cours

Le [plan BT01–BT05](../plans/actions-confiance/BIBA-TRANSVERSE-APEX.md) conserve
les preuves, refus et critères ouverts. Les sources raccordent agent, planning,
reviewer et préparation CLI au transport `native_provider_exec`. Une erreur
refuse avant exec sans repli non confiné ; aucun privilège n’est augmenté.

Une attribution d’espace de travail absente arrête le helper avant l’exécution
du fournisseur. La trame de diagnostic destinée au superviseur porte le code
`agent-execution-workspace-witness-required`. La CLI conserve ce code et demande
de vérifier l’attribution autorisée avant de reprendre, en français et en
anglais. Ce message n’inclut ni chemin ni contenu d’entrée.

Si l’instance ouverte diffère de l’attribution retenue, le helper refuse
avec le code `biba-workspace-instance-changed`. La CLI conserve le code et
indique de vérifier l’attribution courante avant de refaire la préparation.
Le motif est distinct de l’attribution absente et du changement d’exécutable.
Un test Rust de la frontière (`workspace_instance`) prépare d’abord la même
instance, remplace ensuite le répertoire au même chemin et présente l’ancienne
attribution : la préparation refuse avec ce code, sans rien laisser dans les
deux répertoires, et la répétition de l’ancienne attribution reste refusée. Une
attribution fraîche de l’instance désormais présente est acceptée. Ce test
exige Landlock ABI 6 ; sans lui, il constate seulement le refus
d’indisponibilité et l’écrit. Il ne lance aucun fournisseur et ne couvre ni le
parcours public du refus ni le journal d’exploitation.

Le gate fournit l’inode attendu du workspace. `Sandbox::prepare_bound` ouvre et
épingle cet inode avant inspection ; règles Landlock et `fchdir` utilisent ce
même descripteur. Un remplacement refuse. Tout descripteur détenu par la crate
vit au-dessus de 2 (`biba-path-repin` sinon) : l’appelant possède 0–2 et peut les
réaffecter (dup2 stdin) pendant la vie du profil, ce qui refermerait sinon un
descripteur épinglé bas. Le descripteur de ruleset Landlock est épinglé à la
création (`landlock_restrict_self` le refuse `EBADFD` sinon, étape `biba-restrict`). Le parent de la préparation CLI conserve un descripteur du répertoire de
travail privé créé sous `<Root>/preparation-cli/`. Le canal interne transmet
l’observation versionnée de son identité. Le helper vérifie le parent, le jeton
et l’identité du répertoire avant de remettre cette dernière au sandbox. Un canal fermé avant le premier octet
du témoin remonte `agent-execution-workspace-witness-required`. Un
format invalide, y compris une trame non vide tronquée, remonte `preparation-cli-workspace-witness-invalid` et une
identité différente remonte `preparation-cli-workspace-identity-changed` dans
les diagnostics de préparation. Une erreur de lecture du canal, avant le premier
octet, au milieu de la trame ou après une trame complète, n’est jamais rapportée
comme une attribution absente : le décodeur remonte
`preparation-cli-workspace-witness-read` avec l’erreur système d’origine, et la
trame de diagnostic du helper comme sa projection par le parent en conservent
l’errno. Le parent projette ce cas sous le code générique
`preparation-cli-helper`. Ce comportement est vérifié sur le décodeur et la
projection avec un lecteur en mémoire, pas sur le canal réel du helper. Un test
au niveau processus (`preparation_cli_gate`) lance le helper réel avec une
socket en entrée : une attribution bien formée franchit le contrôle de format et
atteint le contrôle suivant, alors que dix-huit formes invalides (trame
tronquée, version inconnue, octet excédentaire) sont refusées avec le code de
format, y compris quand le chemin de la racine n’existe pas. Le refus précède
donc l’ouverture de la racine, et avec elle la préparation et l’exécution du
fournisseur. Base et répertoire de travail restent inchangés. Ce test n’exerce
pas le parcours nominal enregistré jusqu’au fournisseur. La CLI accompagne le
code de format invalide d’une consigne propre, en français et en anglais, en
texte et en JSON : faire émettre une nouvelle attribution par le moteur avant de
refaire la préparation. Elle est distincte de la consigne de l’attribution
absente. Un test au niveau processus (`preparation_cli_attribution_classes`)
compare sur une même base un témoin valide, l’attribution absente et
l’attribution invalide : codes distincts sur le canal du parent, consignes
distinctes pour l’opérateur, même code de sortie. L’instance changée et l’erreur
de lecture du canal ne sont pas atteignables sur cette entrée avec un tour non
enregistré et n’y sont pas comparées. Le descripteur reste détenu pendant
l’exécution contrôlée et le nettoyage connu. Le nettoyage refuse une instance
différente. Le répertoire est hors de `/tmp` et de `.swarm`. Le descripteur
original du parent ne traverse pas le canal interne.

Les sorties tool-free se trouvent sous `.swarm/biba-i0/planning/<claim_id>` ou
`.swarm/biba-i0/reviewer/<event_id>`. Le moteur les ouvre relativement au
répertoire privé possédé ; les relectures ne les créent pas. Le périmètre hôte
persisté lie chemin et inode. Une sortie reste I0, jamais une autorisation.

```mermaid
flowchart TD
  G[Gate privé : identité, politique, sources] --> W[Témoin du workspace]
  W --> F[Ouverture et inode attendu]
  F -->|différent ou erreur| R[Refus, causes et nettoyages conservés]
  F --> P[FD épinglé, inspection des alias]
  P --> S[Prompt scellé, memfd hors stdio]
  S --> K[fchdir par FD, Landlock et seccomp]
  K --> I[Fournisseur I0 et descendants]
  I --> O[Sortie candidate dans le workspace]
  I -->|écriture officielle directe| R
  O -. Promotions restantes à qualifier .-> V[Objets officiels]
```

Le profil exige Linux/Landlock ABI6, un helper à un thread sans capacités
privilégiées et aucune solution de repli. `FIOCLEX` pose seulement CLOEXEC ;
le memfd est relogé hors 0/1/2 avant rattachement à stdin. Les descripteurs non
stdio deviennent CLOEXEC. Les appels keyring sont refusés. Ces invariants ne
sont pas de nouveaux réglages opérateur.

La recette `tools/verification/recipes/biba-linux-boundary.json` vérifie le
profil natif, ses refus et une substitution d’inode réellement injectée.
`tests/rust_biba_stdin_transport.py` compare les sources réelles dans un adapter
minimal ; elle ne qualifie pas le profil du moteur. Le plan conserve séparément
les parcours publics sur leurs images exactes. Compiler n’installe rien.

Limites : lectures hors racine privée et réseau Internet ne sont pas confinés
par ce profil ; ce n’est pas un coffre général. Il ne fige pas un écrivain
extérieur non confiné du même UID ni des montages privilégiés. Les autres
lanceurs de contrôle, HTTP/SSE, mémoire, imports et promotions restent à traiter.
Les parcours planning/reviewer modifiés, la vue Admin transversale, la revue du
candidat final et l’installation restent ouverts. Aucun Biba global n’est qualifié.

## Attribution BLP : une nouvelle politique ne déclassifie pas

`blp-object-attribute` lie une classification explicite au digest canonique et
au chemin projet, sous la révision BLP et la révision Trust courantes. L’acteur
I3/admin doit aussi être habilité à lire cette classification. Une seconde
attribution du même objet dans une même révision reste refusée ; le même événement
exact peut être rejoué tant que son autorité reste courante.

Entre révisions, la nouvelle classification doit dominer toutes les attributions
antérieures du même digest/projet : niveau égal ou supérieur, tous les anciens
compartiments conservés. Une baisse, un retrait ou un remplacement de compartiment
refuse `blp-declassification-required` avant publication, sans modifier le journal.
Une habilitation admin ou une nouvelle révision ne vaut pas accord humain BLP-06.
Le renouvellement égal ou plus restrictif reste disponible.

La relecture valide également l’historique : une baisse déjà enregistrée provoque
`trust-proof-integrity`, cause sûre `blp-attribution-history-downgrade`, avant toute
projection protégée. Elle n’est ni réparée automatiquement ni transformée en
étiquette plus haute silencieuse. Conserver l’original, ne pas éditer un journal
vivant ; un historique déjà incohérent exige une reprise autorisée préservant ses
preuves (aucune commande de réparation n’est livrée ici). Le propriétaire reste
l’opérateur de contrôle ; une déclassification exige le futur contrat BLP-06.

Portée : attributions PAEA persistées et lecteurs raccordés. Le digest/chemin ne
prouve pas à lui seul l’identité physique d’un fichier ni la filiation des copies.
La classification complète des sources de préparation et le contrôle transversal
des fichiers, réseaux et fournisseurs restent ouverts. Voir le [plan BLP](../plans/actions-confiance/BLP-APEX.md).

### Attribution explicite par les interfaces publiques

`swarm-rust trust blp-object-attribute --root RACINE --input INTENTION.json --json`
(identité dans `SWARM_TRUST_TOKEN`) et
`POST /api/v1/trust-actions?action=blp-object-attribute` (session, Host, Origin,
CSRF puis `Authorization: Bearer …`) utilisent le même producteur moteur.
Un Admin I3 courant et habilité fournit `schema_version:1`, `event_id`,
`expected_revision` BLP, `expected_trust_revision`, `canonical_digest`
(64 caractères hexadécimaux minuscules), `project_path` absolu UTF-8,
`classification:{level,compartments}` et `reason` non vide. Les deux révisions
sont celles de `blp-show`, jamais une valeur présumée.

Le producteur vérifie l'autorité et la dominance avant publication ; même événement
exact rejoué sans réécriture, autre événement pour le même objet/révision refusé,
révisions périmées et déclassement refusés. Le lecteur recalcule le digest de son
objet réel et consulte la politique courante : fournir un digest n'établit ni
les octets source, ni la filiation physique, ni un droit de déclassification.
Le formulaire Admin configure la politique et attribue désormais un objet
existant (BLP-03) : empreinte 64 hexadécimales, chemin absolu, niveau et
compartiments choisis dans la politique relue — jamais inventés par la page —
et motif non vide, en deux gestes (prévisualisation puis enregistrement qui
rejoue les mêmes octets d'événement). Un geste couvre exactement un objet ;
aucun balayage automatique des objets non classés n'existe. Aucun classement
implicite des sources de préparation ou contrôle transversal n'est introduit.
Les erreurs de publication/conclusion conservent leur état connu ; après
résultat incertain, relire avant reprise.

### Diagnostic des sources de préparation

`swarm-rust trust blp-preparation-check --root RACINE --input CONTROLE.json --json`
utilise `SWARM_TRUST_TOKEN`. L’API équivalente est
`POST /api/v1/trust-actions?action=blp-preparation-check` : protections session,
Host, Origin et CSRF habituelles, puis authentification Trust indépendante.
Le corps strict contient `schema_version:1`, `expected_revision` (révision BLP),
`preparation_id` et `turn_id`. Aucune classification, identité ou destination
n’est acceptée dans ce corps. Le contrôle est en lecture seule, sur racine
physiquement liée ; le journal Trust reste réservé durant l’observation SQL.

Le consommateur relit le prompt privé natif et vérifie sa provenance complète.
Chaque tranche transmise doit avoir une attribution de contrôle courante, pour
son SHA-256 exact et le chemin absolu exact de ce projet. Cela inclut instructions,
contexte projet, contrat éventuel, neuf valeurs JSON et tout le cadrage JSON.
Le producteur d’attribution reste `blp-object-attribute` sous Admin I3 ; aucune
étiquette n’est déduite du nom de source ou de l’habilitation. Les valeurs
structurées sont attribuées ensemble à ce stade (pas encore leurs fichiers ou
éléments individuels). Une attribution de document brut ne couvre pas sa
représentation JSON échappée. Les opérateurs doivent établir leurs digests sur
les tranches réellement enregistrées ; aucun écran d’inventaire n’est livré.

Un succès retourne uniquement acteur authentifié, révision BLP, digest du prompt,
nombre de parties et classification combinée (niveau maximal, union des
compartiments), avec `diagnostic_only:true` et `runtime_authorized:false`.
L’habilitation doit dominer cette combinaison. Aucun texte du prompt n’est rendu.
Identité inconnue/désactivée refuse l’autorisation avant lecture de la ligne ;
politique absente/périmée, provenance historique absente, mauvais parent/racine,
source non attribuée ou habilitation insuffisante refusent explicitement.
Un prompt altéré refuse `preparation-prompt-provenance-invalid`. Les erreurs de
stockage, SQL, rollback et fermeture conservent leurs causes ; aucun résultat
vide ne remplace un refus. La réservation ne donne aucune autorité ultérieure.

Reprise : corriger l’intention/révision ou produire explicitement les attributions
manquantes sous la politique courante, puis relancer une nouvelle observation.
Ne pas modifier une ligne historique pour fabriquer la provenance. Un changement
de politique impose de nouvelles attributions à la révision courante. Ce
diagnostic ne protège pas l’envoi, ne lie pas son principal ou destinataire et
ne change pas `runtime_enforced:false` ; médiation et héritage restent à réaliser.

```mermaid
flowchart LR
  I[API / CLI] --> T[Réservation Trust partagée]
  T --> A[Identité et politique courantes]
  A --> N[Tour natif lié à la racine physique]
  N --> V[Provenance vérifiée de tous les octets]
  V --> C[Attributions courantes des parties exactes]
  C --> J[Combinaison et habilitation]
  J --> D[Diagnostic sans autorisation de dispatch]
```

Tout refus interrompt ce parcours ; aucune flèche ne mène à un fournisseur.
La réservation protège cette observation, pas une utilisation ultérieure.

La réponse HTTP distingue 400 (intention invalide), 403 (identité/habilitation),
404 (tour absent) et 409 (politique absente/périmée, source non attribuée,
provenance historique absente ou mauvais parent). Un principal sans habilitation
BLP refuse avant lecture du tour. La provenance incohérente, une racine privée
incompatible et les échecs de stockage/rollback/fermeture restent des erreurs
serveur ; leur cause n’est pas masquée par un statut client. L’opération refuse
explicitement hors Linux (501), sans preuve d’exécution sur ces plateformes.

## Quarantaine explicite des envois de préparation

Livré localement en version 299 et vérifié sur récepteurs inertes : le champ booléen
`preparation_quarantine` de la politique BLP est persisté par les opérations
`blp-policy-preview`/`blp-policy-apply` et éditable dans le JSON de l’Admin.
Absent ou false conserve le fonctionnement historique et l’encodage antérieur ;
ce n’est pas un mode d’envoi classifié autorisé. Null, chaînes et nombres refusent.
True interdit les nouveaux sends (rejeux compris), la prise en charge de tours
en attente et les transports API/CLI contrôlés : `blp-preparation-quarantined`
(HTTP403 pour le send). La capacité BLP expose `preparation_quarantined` ;
`runtime_enforced:false` reste la vérité de la couverture transversale.

Une réservation partagée dédiée preparation-egress couvre admission/prise en
charge et transport. Le verrou Trust de lecture est libéré avant l’IO ; les
écritures métier sans rapport restent possibles. Une application de politique exclusive
attend la fin de l’émission engagée ; elle ne l’annule pas. En cas d’attente,
l’opérateur utilise l’arrêt du tour ou les délais fournisseur déjà configurés.
Aucun nouveau délai global, tentative ou plafond n’est introduit. Un journal
illisible/invalide refuse, sans transformer l’erreur en « quarantaine désactivée ».
Une autorité devenue périmée ne lève pas une quarantaine déjà enregistrée.
Une levée explicite exige la politique et les révisions courantes.

La finalisation d’un tour refusé avant tentative libère sa réservation non
engagée ; elle ne rembourse aucune tentative estimée. Si l’opération a réussi
mais que la libération du verrou échoue, le diagnostic conserve
`preparation-egress-operation-completed` et la cause de nettoyage. Une admission
déjà enregistrée conserve aussi son reçu. Une erreur tardive ne prouve jamais
l’absence de contact ou d’effet distant. Ce verrou ne classe pas les sources,
n’hérite pas de labels sur les résultats et ne confine pas les accès directs ou
les descendants échappant aux transports contrôlés.

```mermaid
flowchart LR
  SEND[Admission et claim] --> SH[Verrou egress partagé]
  API[Transport API ou CLI] --> SH
  SH --> SNAP[Snapshot Trust court]
  SNAP --> DENY[Quarantaine true : refus sans callback]
  SNAP --> LEGACY[Absente ou false : opération historique]
  LEGACY --> RELEASE[Libération après opération contrôlée]
  ADMIN[Admin : config ou politique apply] --> EX[Verrou egress exclusif]
  EX --> CHECK[Authentification courante répétée]
  CHECK --> SAVE[Publication Trust]
```

Le schéma décrit ce verrou seulement ; la branche historique ne vérifie pas de
domaine classifié. Un ancien binaire ou un accès direct ne participe pas à ce protocole.

## Attribution depuis une source de préparation capturée

`blp-preparation-attribute` sélectionne une tranche du prompt enregistré, par
`preparation_id`, `turn_id`, `expected_turn_revision` (le `source_revision` du DTO)
et `source_index` (index à partir de zéro). Le corps exige aussi `schema_version:1`,
`event_id`, `expected_revision` BLP, `expected_trust_revision`, `classification`
explicite et `reason` non vide. Aucun digest, chemin ni acteur déclarés ne sont
acceptés. Exemple de corps (remplacer les identifiants/révisions et la classification
par les valeurs observées et décidées ; ces noms ne sont pas un catalogue livré) :

```json
{"schema_version":1,"event_id":"classement-source-1","expected_revision":1,"expected_trust_revision":1,"preparation_id":"PREPARATION","turn_id":"TOUR","expected_turn_revision":2,"source_index":0,"classification":{"level":"confidentiel","compartments":[]},"reason":"Décision explicite de classement"}
```

L’API/CLI utilisent la même opération Trust mutante, sous I3/admin authentifié et
habilité à la classification choisie. Cette autorité est vérifiée avant recherche
de ligne. Le moteur vérifie parent, révision, instance Root native et provenance
complète, puis calcule le digest de la tranche et le chemin du Root ouvert. Le
contrat d’attribution existant conserve unicité, monotonie, journal et rejeu.
Le contexte de sélection entre dans l’identité de l’événement ; le rejouer avec
un autre index, tour ou motif refuse. Deux tranches aux octets identiques sont un
seul objet : un second événement d’attribution refuse, même avec la même étiquette.

Le résultat ajoute `producer_captured:true`, les identifiants du tour,
`turn_revision` (chaîne du source_revision), `source_index` et `source_count` à
l’attribution habituelle. Aucun texte du prompt n’est rendu. Aucun inventaire
visuel de tranches n’est livré. Le classement est explicite, tranche par tranche,
y compris les instructions, valeurs nulles et éléments de cadrage ; aucun indice
absent n’est interprété comme public. Après attribution de chaque digest distinct,
`blp-preparation-check` peut vérifier leur jointure. Un tour historique sans
provenance refuse sans migration silencieuse.

Refus HTTP : format/intention ou classification invalide400, identité/rôle/
habilitation403, tour/index absent404, parent/révisions/politique ou conflit409.
Provenance corrompue, instance incompatible et échecs de stockage/libération
restent des erreurs serveur. Le Root ne publie aucune attribution après échec
de lecture ou de validation ; les erreurs tardives de publication restent
observables selon le contrat Trust existant. Le classement est postérieur à la
capture : il ne prouve ni classification à l’admission, ni filiation physique
durable, ni autorisation d’envoi, ni héritage ou protection de tous les résultats.
La quarantaine et `runtime_enforced:false` gardent leur sens actuel.

Classer après capture ne suspend pas un fournisseur et ne retire pas des octets
déjà émis. Cette opération ne modifie pas preparation_quarantine ; la politique
explicite de quarantaine reste le seul blocage livré pour ces émissions. Aucun
contrôle de destinataire ne doit être déduit d’une attribution réussie.

```mermaid
flowchart LR
  A[Intention I3/admin habilité] --> B[Politique et révisions courantes]
  B --> C[Lecture du tour natif lié au Root]
  C --> D[Provenance complète puis index de tranche]
  D --> E[Digest et chemin calculés par le moteur]
  E --> F[Attribution canonique et journal Trust]
  F --> G[Publication ou rejeu sans nouveau droit d’envoi]
```

## Admission immuable avant transport

Trois opérations Linux API/CLI réutilisent l’authentification Trust actuelle :

| Opération | Contrat |
| --- | --- |
| `blp-preparation-input-attribute` | I3/admin habilité choisit explicitement une classification et l’index d’une tranche du prompt assemblé sans tour ; digest/chemin résolus par le moteur, unicité/monotonie canoniques |
| `blp-preparation-admit` | Le principal authentifié, même non administrateur, doit être habilité à la jointure de toutes les tranches actuellement attribuées ; aucun label/principal déclaré n’est accepté |
| `blp-preparation-admission-show` | Métadonnées seulement pour le propriétaire authentifié actuel, sous la politique/racine enregistrées encore courantes ; l’Admin ne remplace pas le propriétaire |

Le corps d’admission contient `schema_version:1`, `event_id`, `expected_revision`
BLP, `expected_trust_revision` et `intent`, l’intention `prepare send` existante
(version, préparation/révision, provider, capability_hash, message, contexte/cible,
éventuellement niveau/policy_hash selon son protocole). Exemple schématique :

```json
{"schema_version":1,"event_id":"domaine-1","expected_revision":1,"expected_trust_revision":1,"intent":{"version":1,"event_id":"intention-non-envoyee","preparation_id":"ID_OBSERVE","expected_revision":2,"provider":"FOURNISSEUR_CONFIGURE","capability_hash":"EMPREINTE_OBSERVEE","message":"Texte à classer","context_mode":"full"}}
```

L’attribution pré-admission ajoute `source_index` à partir de zéro,
`classification` explicite et `reason` non vide. Chaque index est capturé par le
même assembleur que le send historique, sous snapshot SQL/settings et vérification
du Root. La capture ne crée pas de tour, ne réserve aucun budget et ne contacte
pas le fournisseur. Les paramètres de préparation existants (activation, limites,
fraîcheur des sources/capacités, activité, contention) s’appliquent ; aucun nouveau
plafond ou délai n’est introduit. Une classification n’est pas déduite du rôle,
de l’origine, d’un champ vide ou d’une habilitation maximale. Les instructions,
valeurs nulles, cadrage JSON et historique exigent aussi une attribution. Des
tranches identiques sont le même objet : le second événement refuse409 plutôt
que remplacer sa classification. Un index hors contexte refuse404.

L’admission fixe le principal réel et la classification combinée avant toute
émission possible par ce parcours. Source inconnue, habilitation insuffisante,
révision périmée ou intention différente sous le même événement refusent sans
capsule. La capture complète, sa provenance, les métadonnées de routage sans clé,
le Root physique observé et les révisions/digest de politique sont conservés dans
une capsule privée create-only `.swarm/blp-admission-HASH.receipt`. Le framing
natif vérifie longueur réelle/SHA avant allocation ; son format n’est ni une
limite opérateur ni une preuve cryptographique d’autorité.

Le résultat contient `admission_id`, `principal`, préparation/révision source,
révisions Trust/BLP, `prompt_sha256`, `source_count`, `output_classification`,
`state:admitted-no-transport`, `runtime_authorized:false`, `runtime_enforced:false`.
Il ne rend jamais le prompt ni une clé/gate. La lecture utilise seulement
`schema_version`, `admission_id`, `expected_revision`, `expected_trust_revision`.
Un rejeu retrouve les octets et le domaine fixes, sans recapturer l’historique ni
réserver un coût. Changement de contexte : nouvelle attribution puis nouvel
événement d’admission. Changement de politique : aucune remise à jour implicite
de l’ancienne capsule ; réadmission explicite depuis des attributions courantes.

La publication `admission-recorded`/`admission-replayed` est distincte d’un événement
métier Trust et n’écrit pas le journal de politique. Une erreur après renommage
retient `admission-durability-unknown` ; erreurs tardives de Root/libération et
sortie conservent l’effet connu. Erreur ne signifie donc pas absence de capsule.
Avant publication, les refus ne créent ni capsule ni tour/réservation. Les
capsules n’ont ni exécution ni purge automatique dans ce lot ; leur retrait et
migration restent à définir sans supprimer l’historique.

Aucun worker/lecteur legacy n’énumère ces capsules ; elles ne deviennent pas un
`PreparationTurn` par leur ID. Ce domaine concerne les octets du prompt, pas les
clés du fournisseur ou toute la mémoire du moteur de confiance. Il n’autorise
ni destinataire, transport, descendants ou lecture des futurs résultats. Les
producteurs amont n’héritent pas encore automatiquement leurs labels vers chaque
transformation. Les envois legacy restent ceux de leur politique actuelle ; la
quarantaine peut rester activée pendant le classement et l’admission locaux.
Les refus HTTP distinguent intention400, autorité403, objet/index absent404,
conflit409 ; corruption de capsule/provenance/Root et IO restent500. Même UID,
restauration de sauvegarde, confinement OS et acceptation indépendante ne sont
pas établis. Aucune donnée réelle n’est reclassée automatiquement.

```mermaid
flowchart LR
  A[Capture locale du producteur commun] --> B[Attributions explicites I3 admin]
  B --> C[Admission sous principal authentifié]
  C --> D[Jointure de toutes les sources et habilitation]
  D --> E[Capsule privée immuable sans tour]
  E --> F[Lecture de métadonnées revalidée]
  E -. Transport encore non autorisé .-> G[Compte et destinataire à protéger]
```

La lecture/relecture d’une capsule ne recapture pas le parent et ne garantit
pas la fraîcheur actuelle du fournisseur ou des paramètres d’exécution. Elle
prouve uniquement l’observation immuable et son droit de lecture courant ; le
futur transport devra vérifier ces préconditions et les droits/budgets effectifs.

## Liaison du destinataire et transport au dernier usage

Deux opérations Linux API/CLI prolongent l’admission immuable jusqu’au contrôle
du compte/endpoint, sans émission :

| Opération | Contrat |
| --- | --- |
| `blp-preparation-destination-attribute` | Administrateur habilité enregistre un label de destination pour le compte/endpoint exact d’une connexion `api-` : nom `api-`+identifiant du catalogue, écho obligatoire de `base_url` et `model` extraits de la connexion courante, digest de configuration recalculé par le Root (jamais fourni par l’appelant), clé jamais en entrée |
| `blp-preparation-transport` | Le principal propriétaire d’une capsule admise observe une décision go/no-go au dernier usage, sous le verrou egress partagé, sans émettre |

La liaison enregistre `{policy_revision, provider_name, digest, label,
base_url, model}` dans l’Entry de politique courante. Elle est ré-enregistrable
(dernière écriture gagnante, comme une attribution de tranche) et disparaît avec
l’Entry : tout `blp-policy-apply` efface les liaisons comme les attributions.
Le digest canonique est `hash(hash(ai-connections.json) ‖ 0 ‖ hash(providers.json))
‖ 0 ‖ settings_digest` — le même que celui exigé à l’admission de l’intention
pour un provider `api-` : la liaison porte donc exactement sur le couple
compte/endpoint/capabilité que la capsule référence.

La décision de transport re-vérifie intégralement la capsule sous le verrou
egress (principal courant, instance, révisions Trust/BLP, digest de politique,
rejointe de chaque source avec ses octets, label de sortie reconstruit), puis
contrôle la fraîcheur depuis l’admission : connexion existante/active avec
`base_url`/`model` inchangés, `provider_source` inchangé, digest de paramètres
inchangé (`blp-transport-connection-changed`,
`blp-transport-provider-source-changed`, `blp-transport-settings-changed`
sinon). La liaison courante doit correspondre au digest exact
(`blp-destination-not-attributed` sinon) et son label doit dominer le label de
sortie au dernier usage (`blp-access-denied`, no-write-down). L’observation
lecture seule des enveloppes de budget conserve les codes existants
(`preparation-budget-exhausted`, `work-budget-exhausted`).

La réponse fixe contient `decision:granted|refused`, `state:
transport-authorized-not-sent`, `runtime_authorized:false`,
`runtime_enforced:false`, le principal, la destination (`connection` =
identifiant catalogue, `provider` = nom `api-`, label, `base_url`, `model`,
digest) et `source_count`. Elle ne rend jamais la clé, ni une autorité
d’émission. Le corps de transport contient `schema_version:1`, `admission_id`,
`expected_revision` BLP, `expected_trust_revision` et l’écho
`connection`/`expected_base_url`/`expected_model` ; il ne contient pas
d’`event_id` — la capsule est la clé d’idempotence de l’observation, un rejeu
retourne la décision identique sans nouvel effet. L’écho de destination est
vérifié contre la connexion réellement chargée sous verrou
(`blp-destination-echo-mismatch`, `blp-transport-invalid` sinon).

Les refus HTTP distinguent grammaire400, objet absent404
(`blp-destination-not-attributed`, admission introuvable), fraîcheur409,
autorité403, corruption/IO500. La liaison passe par le producteur
`blp-object-attribute` existant : publication `recorded`/`replayed`, entrée de
journal `blp-attribution`, unicité exact-once par (digest, projet, révision) et
garde anti-déclassification hérités tels quels. La décision de transport, elle,
n’a aucune publication : observation pure, sans écriture d’état ni journal. Aucun
chemin d’envoi legacy n’est modifié : les travailleurs existants ignorent ces
capsules et ces liaisons. La décision n’engage pas le transport réel, n’hérite
pas des résultats, ne confine pas les descendants et n’autorise aucune émission ;
le compte/endpoint réel ne peut toujours pas être lu, et l’acceptation
indépendante n’est pas établie. Aucune donnée réelle n’est classée.

```mermaid
flowchart LR
  A[Capsule admise immuable] --> B{Verrou egress partagé}
  B --> C[Re-vérification capsule et fraîcheur compte]
  C --> D[Liaison courante pour ce digest exact]
  D --> E{Dominance no-write-down au dernier usage}
  E -->|refus| F[Décision fixe refusée sans émission]
  E -->|accord| G[Observation budget lecture seule]
  G --> H[Réponse fixe non émissive transport-authorized-not-sent]
```

Le ré-enregistrement d’une liaison ou le renouvellement de politique invalide
les observations précédentes ; la relecture d’une capsule admise ne recapture
pas la liaison. La cohabitation avec la quarantaine explicite reste celle de
l’admission : activer la quarantaine locale pendant le classement ne change pas
ce contrat.

## Gate travailleur d’émission au dernier usage

La branche Api du travailleur Rust (`_prepare_turn` dans
`swarm-cli/src/preparation_worker.rs`) applique désormais la décision avant
toute émission classifiée, par
`RootStore::preparation_worker_transport_gate(id, token, base_url, model, prompt)`,
exécutée dans la réservation egress partagée déjà tenue par le travailleur
(`with_preparation_egress`) et appelée avant la construction de la requête :
aucun socket ne s’ouvre sans décision.

**Possession du tour.** Un accesseur privé `gated_turn(root, id, token)`
relit la ligne sous `with_material_read` et exige exactement l’état
`running` laissé par le claim, token égal à SHA256 du nonce natif, et
PID/stamp/host égaux à `SupervisorIdentity::current()`
(`preparation-worker-registration-mismatch` sinon), puis racine inchangée
(`preparation-root-instance-changed`). Il expose `TurnCustody{turn,
request_level, settings_digest}` sans jamais exposer prompt, provenance ni
nonce. Le travailleur ne détient aucun principal : l’identité vient du
receipt d’admission re-vérifié.

**Candidat BF25, contrôle avant filtrage.** Le dialogue et le transport
ignorent uniquement les noms hors du préfixe réservé `blp-admission-`.
Le lecteur historique refuse un nom réservé invalide, y compris non UTF-8,
ou une version non prise en charge, y compris v2 avant son raccordement.
Il vérifie le nom, le schéma et l’identité du reçu avant le filtrage.
Un tel défaut bloque le balayage de cette racine, même pour une autre
préparation. Le diagnostic ne donne ni nom de fichier ni identité.
Le chemin sans correspondance ne s’applique qu’après un balayage réussi.
La recette `preparation-native4` utilise le lanceur externe pour les deux
parcours et exige une zone protégée existante. Hors de cette recette,
si la variable est absente, les tests utilisent la zone configurée.

**Chemin historique après contrôle.** Le balayage cherche dans `names()` les noms de
grammaire exacte `blp-admission-{64 hex minuscules}.receipt`. Zéro
correspondance au triplet (preparation_id, provider, request_hash) →
`Ok(())` avant toute lecture d’état Trust : les tours sans admission ne
paient rien. Un candidat de format valide mais illisible ou indécodable
refuse typé (`blp-admission-not-found`, `blp-admission-record-invalid`) :
jamais de passage silencieux.

**request_hash couvre event_id.** Le hash canonique du send couvre
l’`event_id` : deux événements distincts donnent des hash distincts. Un
receipt d’admission ne correspond donc qu’au tour émis pour le MÊME
event_id (même preparation_id, même provider) — la liaison admission→tour
est par événement, pas seulement par préparation.

**Décision au dernier usage.** Avec ≥1 correspondance : réservation Trust
courte (après le balayage, jamais avant), relecture de l’Entry courante,
puis pour chaque receipt `preparation_admission::verify` complet (principal
du receipt, schéma, digest d’identité, instance, révisions, digest de
politique, rejointe des sources, label de sortie) ; fraîcheur
`settings_digest` de la capture (`blp-transport-settings-changed`),
résolution de la destination depuis le `provider` du tour avec écho
obligatoire du `base_url`/`model` effectifs du travailleur
(`blp-destination-echo-mismatch`) — fermeture du TOCTOU claim→envoi —,
attribution pour le digest de destination courant
(`blp-destination-not-attributed`), no-write-down re-dérivé par
`ExecutionDomain::prepare` sous politique COURANTE vers le label de
destination (`blp-access-denied`), observation budget lecture seule. La
gate ne contacte rien, ne réserve rien en SQL et n’écrit rien ; l’ordre de
verrous est egress (déjà tenue) → lecture matérielle → balayage →
réservation Trust courte → clôture.

Vérification : test d’intégration `preparation_worker_transport.rs`
(bootstrap admission→tour legacy claimé puis terminé→tour lié claimé ;
refus token, destination non attribuée, écho base_url faux, écho model
faux ; passage exact sans réservation de gate ; comptage SQL des
réservations avant/après) et recette permanente
`tools/verification/recipes/blp-preparation-worker-gate.json` (gate,
suites voisines `preparation_calls`/`preparation_transport`, compilation
`cargo check -p swarm-cli`). Contraintes d’ordre vérifiées :
l’attribution doit précéder tout send (refus `preparation-turn-active`
sinon), la gate exige le claim, un seul tour actif par préparation. Portée
: branche Api du travailleur ; le chemin CLI conserve son propre contrôle
egress. BF-16 (héritage des résultats) et le confinement OS/descendants
restent ouverts ; non activé en production, non accepté, Bell-LaPadula non
déclaré terminé.

## Pilote Rust de chiffrement par document — T4.01 et T4.03

Un appelant de confiance crée un `DocumentCipher` avec une capacité explicite.
Chaque appel de scellement génère une DEK de 256 bits auprès du coffre
éphémère et utilise cette clé pour un seul chiffrement AES-256-GCM. Le nonce
fixe est réservé à cet usage unique de la clé. Les données associées lient
le domaine du protocole, l’identifiant complet du document et la génération.
L’ouverture redemande ces identifiants et vérifie le tag avant de retourner
un tampon dont la mémoire possédée est effacée à la destruction.

Une clé retirée ou étrangère rend les ouvertures suivantes impossibles dans
ce coffre. Le détenteur doit retirer les clés des documents abandonnés pour
libérer leur capacité. L’appelant reste responsable des identifiants, de la
génération courante, des habilitations et de ses copies. Ce composant local
ne persiste ni les clés ni les documents. Le parcours RAG, les copies déjà
servies, les index externes et l’effacement physique global restent hors de
la vérification. La recette `biba-t401-document-cipher` vérifie les refus et
la reprise de la capacité en fixture. Le coffre expose des codes distincts
pour la capacité, l’épuisement de la séquence, l’échec d’entropie et une clé
indisponible. `Debug` affiche uniquement le code et `Display` garde un
message générique. L’appelant Rust peut examiner la cause d’entropie typée.
Ce coffre interne ne publie pas de journal lui-même. Si le scellement et le
retrait de sa clé échouent tous deux, le code `document-cipher-seal-cleanup`
désigne l’échec combiné. L’appelant peut examiner séparément la cause du
scellement et celle du retrait. Le retrait reste non confirmé.

Le scellement vérifie d’abord la capacité et la séquence du coffre. Un refus
à ce stade intervient avant la réservation du tampon de chiffrement. Le coffre
n’émet une clé qu’après la réservation réussie de ce tampon.

Le témoin T4.01 exerce l’écriture explicite du code agrégé dans le journal opérateur et sur stderr. Il vérifie que la console reçoit le même code malgré une erreur d’écriture du journal. Les deux causes typées sont toujours disponibles dans la même erreur après les écritures. La garde des clés en exploitation reste à qualifier.

Le témoin T4.02 vérifie aussi le journal opérateur et stderr après retrait de la clé. Pour une ouverture refusée sur un autre objet, ces deux sorties protégées reçoivent uniquement document-cipher-access-denied. Une erreur d’écriture du journal laisse la console disponible. La qualification de la copie et de son récepteur en exploitation reste ouverte.

Le coffre T4.03 réserve l’entrée et le tampon avant de demander l’entropie.
Un échec de réservation renvoie le code `ephemeral-key-allocation` et
conserve sa cause. Le coffre garde les clés déjà émises et la même séquence.

Après un refus du coffre T4.03, l’hôte habilité peut écrire uniquement le code stable dans son journal et sur sa console protégée. Les erreurs des deux sorties sont retournées séparément. Le diagnostic ne lit ni la clé, ni le handle, ni le détail d’entropie. Le raccordement au récepteur d’exploitation reste à qualifier.

## Séquences bornées des gardes — T4.04

Le harnais Rust combine les gardes actuelles Biba et BLP sur sept actions
de fixture et exerce les 343 séquences de trois actions. Sa table d’attentes
est séparée des gardes réelles. Elle inclut les refus de lecture sous
l’intégrité du sujet et hors domaine, d’écriture vers une classification
inférieure ou sous une révision périmée, et d’invocation vers une intégrité
supérieure. La classification de sortie du domaine initial demeure stable
à chaque étape. La recette `biba-t404-bounded-sequences` ajoute un contrôle
de reprise après changement de révision. L’ancien domaine garde le refus
`blp-policy-changed` même si ses étiquettes sont inchangées. Un domaine
reconstruit permet la sortie à la classification autorisée et refuse toujours
la sortie vers une classification inférieure.
La borne et les labels sont propres à la fixture. La couverture ne porte
ni sur un processus agent, ni sur des effets externes, ni sur des longueurs
de séquence arbitraires.

## Sélection de passages avant classement — T3.08

Le moteur vérifie une politique courante fournie indépendamment et rejette
un domaine périmé avant d’utiliser un passage. Il écarte les sources sans
attribution, arrivées à expiration, extérieures au domaine ou d’intégrité
insuffisante. Une classification invalide parmi les passages encore valides
en temps arrête la requête avant tout classement. Le scoreur reçoit les
seules données admissibles et le classement conserve l’ordre d’entrée
en cas d’égalité. L’appelant fournit la limite et l’instant de décision.
Le moteur calcule chaque score admissible une fois. Lorsque la limite
est inférieure au nombre de passages admissibles, il sélectionne les
meilleurs passages puis trie uniquement ceux qu’il renvoie.
Les sources doivent être attribuées par un producteur de confiance. La
transaction d’un index externe et la revalidation avant remise au contexte
restent à qualifier.

Pour le classement des mémoires, le diagnostic Rust reprend le code du
producteur, par exemple `blp-policy-changed` pour une politique périmée ou
`project-memory-refused` pour une source refusée. `Display` et `Debug`
affichent uniquement ce code. La cause typée reste accessible à l’appelant.
Ce composant interne ne publie pas directement dans la console Admin.

## Classement des mémoires versionnées — T3.05

Le moteur Rust applique la politique de lecture des passages, puis résout
chaque référence admissible dans le Work courant fourni, avec le vérificateur
RETEX et les dépendances transitives. Le scoreur emprunte chaque version
résolue dans le Work fourni. Une ascendance périmée ou une erreur du
vérificateur interrompt le lot avant le calcul et conserve la cause.
L'appelant fournit les labels attribués
et l'instantané courant. Les index vectoriels externes, la remise en cours
et les copies déjà divulguées restent hors de ce contrôle.

Le témoin T3.05 vérifie qu’un domaine périmé arrête la requête avant la
vérification RETEX et le calcul des scores. Un nouveau domaine préparé à la
révision courante permet de reprendre sur la même mémoire admissible.

Après un refus du classement, un hôte habilité peut écrire uniquement le code stable dans son journal opérateur et sur sa console protégée. Les erreurs des deux sorties sont retournées séparément. La cause typée reste accessible aux appelants internes habilités. Le diagnostic ne produit ni score, ni extrait de passage, ni identifiant de mémoire. Le raccordement à l’index externe et au récepteur en exploitation reste à qualifier.

## Clés locales des mémoires versionnées — T3.06

Le moteur peut chiffrer le corps d’une mémoire vérifiée sous une DEK par
document. La référence canonique de la mémoire entre dans la liaison authentifiée.
L’ouverture exige l’autorité courante de lecture et les sources transitives
courantes avant la recherche de la clé. Le retrait de la DEK d’un chiffré
préserve les autres clés. L’appelant fournit la politique et les sources
courantes. Le stockage de Work, le coffre persistant, les répliques et les
copies de clair déjà retournées restent hors de ce périmètre.

Le témoin T3.06 retire la clé d’un chiffré, puis rescelle la même version
encore admissible dans le coffre local. Le nouveau chiffré s’ouvre avec sa
propre clé. Le premier chiffré reste illisible.

Pour ses diagnostics, l’appelant Rust utilise le code stable de
`DocumentCipherError`. `document-cipher-memory-provenance` signale un refus
de provenance avant l’accès à la clé. `document-cipher-key` signale un
échec au niveau du coffre. Le rendu `Debug` affiche le code seul, sans
identifiant, chemin, détail SQL ou contenu de clé. Le rendu `Display`
conserve le message par étape et la cause typée reste accessible dans le
processus. Le composant ne publie pas directement vers Admin ou le terminal.

Le diagnostic de mémoire scellée s’écrit sur demande de l’hôte habilité après le refus. Le journal opérateur et la console ne reçoivent que le code d’étape. Chaque erreur d’écriture ou de vidage est retournée séparément. Ces sorties restent hors du parcours demandeur. Aucun octet du document, identifiant ni détail de la cause n’est émis par cette méthode. Le raccordement au récepteur d’exploitation reste à qualifier.

## Classement des mémoires chiffrées — Q01

Le classement local filtre les candidats selon l’autorité courante de lecture
et l’expiration. Il revalide les sources et ouvre les chiffrés retenus avant de
calculer le premier score. Une erreur de provenance ou un refus du coffre
arrête le lot avant calcul. Le scoreur emprunte chaque tampon de clair.
Le moteur efface ce tampon à la fin de l’appel au scoreur. Le tri reçoit les
scores et les références. L’appelant reste responsable de l’inventaire, de
sa taille et de la revalidation avant remise.

Une mémoire admissible apparaît une seule fois par travail et identifiant.
Un doublon refuse le lot avant calcul, y compris si les deux copies ont été
chiffrées séparément. Les entrées expirées ou refusées sont exclues de ce contrôle.

Le témoin Rust vérifie que les deux parcours écrivent le code `project-memory-selected-twice` dans un journal de fixture et sur stderr. Il exerce chaque erreur d’écriture séparément. Le raccordement au récepteur en exploitation reste à qualifier.

## Ouverture d’un document attribué — T4.02

Le producteur de confiance peut lier l’identifiant, la génération, la
classification, l’intégrité et l’expiration au chiffré détenu en mémoire.
L’ouverture attribuée vérifie la politique courante et la demande de la
version exacte, puis exerce la même décision de lecture que le classement
des passages. Un refus intervient avant la lecture de la clé. Un tag invalide
ou le retrait de la clé refuse ensuite toute restitution. L’emprunt exclusif
de l’instance protège l’ordre entre ouverture et retrait dans ce composant.
La qualification ne couvre pas une clé persistante, une réplique ou une
copie déjà restituée. La recette `biba-t402-guarded-document` compare les
diagnostics après retrait d’une clé. Une demande encore admissible reçoit
l’erreur de clé indisponible. Une autre version, un document expiré ou une
politique périmée conserve le refus correspondant sans exposer l’état de la clé.

Le témoin T4.04 écrit uniquement le code blp-policy-changed dans son journal et sur stderr. Il vérifie aussi que la console reçoit le code malgré un échec du journal. Les contrôles de reprise avec un domaine reconstruit et de refus de flux descendant demeurent exercés.

## Révocation dans la variante dynamique de fixture — T4.05

Le témoin T4.05 écrit le code fixe du refus après retrait dans le journal et sur stderr. Il exerce l’échec du journal séparément et vérifie que la console reçoit le code malgré cet échec. La sortie ne contient ni valeur, ni identité, ni label. Ce diagnostic est exercé dans la fixture. La qualification du moniteur en exploitation reste ouverte.

La variante de recherche de T1.04 revalide maintenant sa révision et sa
politique avant une lecture ou un engagement au puits mémoire. Les mêmes
opérations détiennent le verrou des influences et du puits pendant cette
vérification. Une habilitation retirée refuse aussi la nouvelle admission.
Une habilitation restaurée à une autre révision impose une réadmission.
Le test de reprise conserve en attente une valeur lue sous l’ancienne
révision. Son émission est refusée après le retrait et après la restauration
de l’habilitation. Les refus préservent les étiquettes et les effets acquis.
Une nouvelle session émet une valeur relue sous l’habilitation courante.
Ce code de fixture conserve les invariants de la variante de recherche.
L’adoption dans le moniteur réel reste une décision distincte.

## Registre isolé du budget de sortie — P01

La fixture Rust lit les trois valeurs validées du réglage P01. Elle
enregistre une fenêtre explicite par portée sous la révision fournie.
Plafonds et bornes correspondent au registre avant chaque réservation.
Une transaction SQLite d’écriture préalable compte les appels et les octets
UTF-8, réserve ces unités et conserve l’identifiant d’émission et l’empreinte.
Le rejeu exact retrouve l’imputation après réouverture et ne la répète pas.
Un rejeu divergent, une fenêtre superposée, une nouvelle demande hors
fenêtre ou à épuisement échoue. Une erreur de commit impose une relecture. Le diagnostic Rust `Debug`
garde cette action de reprise et masque les détails des causes. Les appelants
de confiance peuvent consulter la cause typée via `Error::source`.
La fixture travaille sur sa propre base. Elle n’émet aucun appel et
n’authentifie ni portée, ni récepteur. Ces preuves relèvent du point d’émission.

## Enveloppe d’action attestée en fixture — T1.01 et T1.03

L’émetteur Linux du pilote conserve une clé HMAC-SHA-256 propre à son
instance. Il lie l’identité du message et de la tentative, la requête et
l’empreinte canonique PAEA. Celle-ci couvre l’action et l’attribution
ordonnée, y compris les révisions, l’instance et le manifeste.
Le moniteur reconstruit ces entrées avec le contexte courant puis contrôle
le tag avant de retourner la seule action typée. Le code de fixture
n’émet aucun effet, ne consomme aucun mandat et ne produit aucun accord.
La provenance effective et le point d’engagement d’un parcours en
exploitation restent à qualifier.

Un appelant autorisé à observer un refus de l’enveloppe peut écrire le code
fixe `action-envelope-refused` dans le journal et sur la console. L’émission
ne distingue pas les causes et ne reproduit aucune donnée de l’enveloppe.
Les erreurs d’écriture ou de vidage des deux sorties restent distinctes.

## Contrôle du destinataire au dernier usage — T1.05

La fixture ouvre l’action attestée et compare l’identifiant du destinataire
et l’empreinte du registre. Elle vérifie la politique courante et exige
simultanément la dominance de confidentialité et l’intégrité d’écriture.
Le rappel d’effet est ensuite invoqué sur le même destinataire attribué.
Un refus antérieur préserve le puits. Une erreur de l’outil impose une
observation de son effet avant reprise. La réussite est limitée au puits
mémoire du pilote. L’attribution et la copie gérée réelles restent ouvertes.

Le point d’appel de la fixture écrit le message opérateur dans le journal et
la console via les sorties autorisées. Le détail de l’outil reste dans la cause
typée. Les deux sorties sont tentées et leurs erreurs d’écriture ou de vidage
sont remontées séparément. Le diagnostic n’exécute aucun rejeu.

### Diagnostics de reprise P01

Un identifiant d’émission vide est une erreur d’entrée. Un rejeu divergent
désigne une identité conservée avec une fenêtre ou des octets différents.
Lors d’un commit incertain, l’erreur nomme l’installation du schéma,
l’inscription de la fenêtre ou la réservation concernée. Le responsable
relit cette étape et conserve la cause SQLite avant la reprise.

Sur un verrou avant commit, le témoin vérifie le journal et stderr avec le
message fixe `P01 ledger operation failed`. La cause `DatabaseBusy` reste
accessible au code. Le registre de fixture passe de zéro à une réservation
après libération du verrou.

Un témoin de concurrence présente deux demandes en même temps sur deux
connexions sans attente. Sous un plafond d’un appel, deux identifiants
distincts donnent une seule réservation et un refus d’épuisement ; le même
identifiant présenté deux fois donne une réservation et un rejeu, sans second
débit. Le consommateur du test n’émet qu’après une réservation nouvelle : un
rejeu n’émet pas, car le registre ne dit pas quel demandeur a été débité. Un
plafond non configuré ou un registre sans tables refuse avant toute émission.
Pendant la mise au point, le commit d’une réservation a parfois été refusé
pour verrou par le demandeur concurrent : le registre annonce alors une issue
de commit inconnue alors que rien n’est débité, et la même demande
représentée règle le cas. Ce témoin porte sur le consommateur du test ; aucun
émetteur du produit n’appelle ce registre.


## Contrôles d’intégrité MCP — Q02

Le point d’appel `apply_with_diagnostics` consigne le résultat du garde dans
le journal et la console fournis par un opérateur autorisé. Il distingue le
refus, l’effet observé, son absence confirmée et l’issue incertaine. Dans ce
dernier cas, le message demande de rapprocher le récepteur et l’intention avant
rejeu. Le résultat d’origine et les pannes de sortie sont conservés séparément.
Le témoin Rust vérifie le journal et stderr pour un effet observé. Il exerce
les échecs de vidage après écriture des octets et vérifie que le résultat
du récepteur reste intact et que chaque sortie garde son diagnostic.


Le module Rust `mcp_biba` fournit trois contrôles à un adaptateur de confiance.
Avant envoi, il vérifie le projet, l’acteur, l’outil autorisé en lecture seule,
l’instance authentifiée du serveur, l’identifiant d’appel et l’empreinte des
arguments. Le retour attribué doit correspondre à l’appel et à ses octets,
puis satisfaire le contrôle Biba de lecture. Au point d’écriture, le contrôleur
revérifie le mandat courant, sa validité temporelle, l’approbation du contenu
exact et le contrôle Biba d’écriture.

Le récepteur porte la comparaison atomique de l’instance, de l’objet, de la
révision et de l’identifiant d’effet. Un succès observé doit rapporter une
révision plus récente et l’empreinte approuvée. Si une réponse se perd après l’envoi,
observer l’intention et la ressource avant toute répétition. L’adaptateur
reste responsable de l’identité transport, de la stabilité de l’autorité,
des volumes d’entrée et de la déduplication persistante. La fixture moteur
vérifie ces contrôles. Le raccordement à un serveur MCP et son récepteur réel
reste ouvert.


## Transmission entre les rôles pour une promotion Git — Q03

Le point d’appel `execute_with_diagnostics` écrit dans le journal et la console
autorisés. Il rend le code d’un refus du garde ou signale que le récepteur a
rendu la main. Le message demande de vérifier le résultat du récepteur avant
d’affirmer un effet Git. Le résultat typé et les deux pannes de sortie
éventuelles sont rendus séparément.
Le témoin Rust vérifie que le résultat du récepteur reste accessible
si une sortie échoue. Il vérifie aussi qu’une approbation expirée ne
déclenche aucun appel, même si les deux sorties échouent.


La fixture Rust décode une proposition Git avec le décodeur PAEA du moteur.
Elle exige des sources attribuées et lie le verdict positif au collecteur,
à l’empreinte des octets reçus, à l’action canonique et à la preuve de revue.
Collecteur, validateur et exécuteur doivent être distincts. L’approbateur
est distinct du collecteur et de l’exécuteur.

Au dernier usage, le contrôle compare la revue courante, l’expiration de
l’accord et l’action recalculée sous le contexte courant. Un refus intervient
avant l’appel au récepteur. L’attribution des rôles et des preuves, le
verrouillage d’autorité, la transaction Git réelle et le rapprochement de
l’effet restent à la charge de l’hôte et du récepteur protégés. La fixture
est compilée dans les tests ou avec la fonctionnalité test-fixtures explicite.

## Diagnostic d’une session fermée — T2.07

Le récepteur mémoire de test permet de journaliser un résultat après fermeture
avec `write_operator_diagnostics`. Le même mandat courant que pour la relecture
de la cause est requis. Une session sans reçu ou une lecture non autorisée
n’écrit aucun octet. Le journal et la console ne contiennent que l’issue du
récepteur mémoire. Les erreurs d’écriture sont retournées séparément.
La lecture ne rappelle pas le récepteur et préserve le reçu public à un octet.

Dans la fixture mémoire T2.08, l’hôte habilité peut appeler explicitement la méthode opérateur de CadenceRefusal après un refus. Le journal et la console reçoivent uniquement un code prédéfini correspondant à une période nulle, un temps décroissant ou un créneau occupé. Les deux sorties sont réservées aux opérateurs habilités à distinguer les motifs. Les erreurs d’écriture ou de vidage des tampons sont retournées par sortie. La cadence, les décisions et le reçu public suivent le même parcours. Le raccordement à un hôte d’exploitation reste à qualifier.

## Traçabilité du DAT de référence — intégrité au point de règlement

Exigence retenue du DAT de référence « Biba et Bell–LaPadula dans Swarm »
(position 57 de R233 ; document de recherche non versionné dans ce dépôt) : seul un sujet d’intégrité suffisante engage l’effet.

| Élément | Référence |
| --- | --- |
| Règle | Biba, accès `Invoke` : intégrité du sujet ≥ intégrité de la cible, ici I2. `check_biba` dans `rust/crates/swarm-engine/src/biba.rs`. |
| Autorité | Trust : identité enrôlée non désactivée portant le rôle `effect`, avec son niveau d’intégrité enregistré. |
| Garde | `rust/crates/swarm-engine/src/root_store/paea_settlement/policy.rs`, refus `paea-settlement-effect-integrity`, cause Biba conservée en source. |
| Opération publique | Règlement PAEA (`call_paea_settlement`, `paea settlement-call commit`). |
| Consommateur | Écriture SQLite du registre `paea_settlement_effects`, après la garde. |
| Témoin nominal | À I2, la demande écrit exactement une ligne. |
| Témoin négatif | À I1, premier règlement refusé, issue connue « non tentée », zéro ligne, refus stable à la répétition. |
| Test | `settlement_effect_integrity_below_i2_refuses_before_first_effect_then_i2_writes_once`, `rust/crates/swarm-engine/tests/paea_settlement.rs`. |

Le test garde le même principal, le même rôle, le même plan, la même
proposition et le même registre ; seule l’intégrité enregistrée du sujet varie.
Limites : effets SQLite fictifs, binaire livré non exercé, rendu CLI de ce refus
non vérifié. La confidentialité relève d’un contrat BLP distinct et reste
ouverte : classification du registre et du reçu, habilitation du lecteur et
destination lors de la réconciliation n’ont ni consommateur attribué ni témoin.
Aucun autre lot Rust n’est déduit de ce document.

## Puits stdio fixe du worker Linux — candidat en revue

Statut : contrat du candidat privé, revu en source ; qualification produit ouverte.
La preuve unitaire datée ci-dessous établit seulement son périmètre à doubles,
sans installation ni qualification du worker.
À collationner avec les pages BIBA-RUST FR/EN sur leurs préfixes réels ; ne pas
remplacer leurs autres sections ou y importer le profil de méthodes déclarées.

Le gate natif existant vérifie les droits et prépare l’output I0. Son adaptateur
appelle Sandbox::prepare_bound avec l’identité device/inode attendue. Le candidat
prépare aussi un descripteur O_PATH|O_NOFOLLOW du node final /dev/null, détenu
au-dessus de stdio, vérifie un périphérique caractère Linux major1/minor3 puis
ajoute seulement READ_FILE|WRITE_FILE sur cet inode. Préparer n’applique pas le
confinement ; l’appel d’enforcement ultérieur reste nécessaire avant exec.
Le proxy et le backend descendants héritent ensuite de la frontière existante.
Aucun rôle, mandat, niveau Biba, clairance, accès Root privé ou permission sur un
autre output n’est ajouté. Le puits non persistant n’est pas un stockage I1.

Une erreur d’ouverture, de pin, de métadonnées, de règle ou de fermeture refuse
avec sa cause. Le correctif open/repin ferme explicitement l’original bas et,
si nécessaire, le duplicata ; les causes primaire et indépendantes sont conservées
via finish/into_parts et l’adaptateur existant. Une fermeture en erreur ne prouve
pas une libération réussie ; aucun retry ou repli sans confinement. Le masque,
le node et la borne FD sont des invariants techniques, pas une politique opérateur.
Aucun timeout, budget, plafond ou paramètre Admin nouveau.

Le candidat ajoute le témoin réel et les refus de type/node/symlink du test
null_sink_requires_pinned_exact_character_device, conservé depuis la source380.
Ce test n’a pas été exécuté ici et ne prouve pas l’application des règles à un
worker. La future preuve doit distinguer ce contrôle, le Git I0 valide → refus
sur sortie protégée sans mutation → nouvelle écriture de reprise de la recette
existante, et le profil produit exact. Root/CI attribuent le créneau et les seuls
contrôles justifiés. Les preuves64/13 restent sur380 ;381 n’est pas qualifiée.
ReadOnly, prepare_declared et les17 deltas méthodes/avis sont exclus du candidat.


Complément candidat de gestion des descripteurs, revu en source et vérifié
unitairement dans le périmètre daté ci-dessous :
le constructeur ABI `kernel::ruleset` rend un `OwnedFd` brut, éventuellement bas.
Le wrapper privé de bibliothèque le passe au repin partagé avec `open` avant
rétention dans `Sandbox`. Une création refusée garde `biba-ruleset` ; un dup
refusé garde `biba-ruleset-repin` et chaque erreur indépendante de close. Si le
close de l’original échoue après dup, le duplicata est fermé explicitement une
fois et sa cause éventuelle reste distincte. Aucun retry de close ni succès bas
n’est ajouté au chemin de production ; une erreur ne prouve pas une libération.

La feuille de lecture englobe aussi métadonnées et ajout de règle dans une seule
opération possédée, suivie de `finish` avec close explicite même si metadata
refuse. `Error::into_parts` et l’adaptateur moteur inchangés conservent les
branches primaire/cleanup ; aucun IO custom ne masque les causes. Les masques,
permissions, droits, budgets et politiques sont inchangés.

Les six gardes de `repin_tests.rs` ont été compilées et exécutées dans le
périmètre unitaire daté ci-dessous.
Elles utilisent des handles et errno simulés sans syscall ni vrai stdio ; elles
ciblent témoins, refus, close exact-once, absence de Drop implicite et reprise.
Un vrai chemin bas dans un enfant isolé, les refus/injections après témoin et la
traversée publique moteur/diagnostics sous le profil livré restent à qualifier
par root/CI. Aucun échec réel de close, enforcement, installation ou conformité
globale n’est établi ici ; les limites et preuves historiques restent conservées.

### Preuve unitaire conservée — 16 novembre 2026

Root a exécuté une seule commande Cargo `--lib --no-run` avec succès
(3,022 s observées), puis une seule sélection `repin_tests::` : six tests nommés
réussis, zéro échec, zéro ignoré, un test filtré. Le garde null-sink ancien est
filtré et ne compte pas comme PASS. Profil libtest `test=true`, `features=[]` ;
28 entrées effectives archivées, image
`2573511df9b7244df91018b7511ed4df33019799ed7da1f9a7d04d0bbbe1aac7`.
Les trois sources Rust restent identiques aux postimages revues.

Preuve : `/run/media/fpizzi/SWARM/swarm-evidence/biba-descriptor-unit-root-20261116-u6detosi`,
`six-guards-01/result.json`, SHA256
`10d4f0bb32b84dbcdb963a4fa29002487834a5e1953a4cc6e87515c3431c950e`.
Revue indépendante 09 :
`/run/media/fpizzi/SWARM/swarm-evidence/review09-version-cd01-20261116/biba-descriptor-unit/REPORT.json`,
SHA256 `e72319e39d6332906924fc075f9df97238fb42ee5f3b4d316315147e76317e83`,
approbation de cette preuve unitaire bornée. Le refus initial de qualification
des chemins relatifs de depfile reste conservé ; la résolution a été corrigée
sur la même image, sans seconde commande Cargo. Le paquet source et son état
antérieur non exécuté demeurent des preuves historiques inchangées.

Ces doubles ne prouvent ni un RED comportemental sur la base avant correction,
ni un vrai FD bas possédé dans un enfant isolé, ni une erreur réelle de close,
ni la projection publique des causes par le moteur. Ces critères, le profil
produit normal, le binaire livré, Version/notes FR/EN et l’installation restent
ouverts sous l’attribution root. Aucun enforcement ou succès global n’en découle.


## Provenance des appendices stdio conservés — 16 novembre 2026

Les sections suivantes reprennent les déclarations historiques des paquets
privés 04. Leurs mentions « non exécuté » décrivent ces incréments ; voir la note
WIP POC06-STDIO-20261116 pour les preuves ultérieures et leur portée de fixture.
La mention historique « producteur absent de main230d » est erronée : le module
`native_build_outcome.py` existe déjà aux bases 230d, 8d et df1f, SHA27b2bf5e… ;
il est conservé inchangé dans cette sauvegarde. Les octets Biba5 ci-dessus sont
intégralement préservés ; aucun résultat stdio ne qualifie les closes réels.


### Contrôle Git/stdio — définition de recette à qualifier

Le delta de qualification utilise le véritable `/dev/null` du processus confiné,
puis `/usr/bin/git diff --no-index` sur deux fichiers synthétiques de l’output I0.
Un patch contenant le contenu attendu précède la tentative de sortie vers le
fichier privé synthétique ; le refus attendu et ses canaux sont conservés.
L’observateur hors confinement vérifie ensuite les octets privés inchangés.
Avant la reprise, le patch I0 est remplacé par une sentinelle distincte : retrouver
les octets attendus après un nouvel appel exige une nouvelle écriture, pas un
succès vide. La sortie JSON corrèle les trois appels. Ce texte décrit les
assertions du candidat, aucune nouvelle exécution ou acceptation produit.

Le build-driver existant compile la bibliothèque via Cargo offline/locked et
sélectionne son véritable artefact, puis compile les drivers de fixture. Sa cible
résolue doit rester sous le root de source et le lanceur choisit `.cache` : cette
version ne prend pas directement une cible DD externe. La garde Cargo lit la
politique persistée d’espace sur root et output, sans réservation, et ne couvre
pas tous les `rustc -o` directs/compilateurs C. L’admission/placement réel reste
à vérifier dans le créneau alloué ; aucune garde baissée ou chemin contourné.

La recette conserve son entrée composant existante, sans ajouter une campagne
native/agentique : le build-driver lance aussi les anciens contrôles Internet et
workspace-swap, ce dernier rappelant le contrôle principal. Il n’existe pas de
mode Git-seul à annoncer. Les sources/imports/défaut et configurations consommées
sont déclarés ; des assertions Python actives (`sys.flags.optimize == 0`) sur les
interpréteurs concernés sont une précondition de qualification à faire observer,
non une garantie actuellement imposée par ces drivers. Les états IPv6 particuliers
du contrôle Internet hérité restent distincts du témoin Git. Ni ce composant ni
un résultat de génération ne qualifie le profil produit,381 ou tous les closes ;
la limite `kernel::ruleset` conserve sa suite séparée.


### Entrée Git/stdio ciblée — candidat permanent

Le candidat ajoute `--scenario git-stdio` au seul script de frontière existant.
L’absence du sélecteur conserve le parcours complet historique. Le témoin réel
null/Git est extrait dans une fonction partagée : l’entrée ciblée crée un Root
synthétique, exige une empreinte de driver avant/après et appelle seulement ce
témoin, pas Internet/workspace-swap ni leur témoin répété. Le programme enfant et
le parent refusent explicitement Python optimisé ; le scénario de contrôle reste
le même, hors ce guard et l’observation du flag effectif.

La recette dédiée `biba-git-stdio.json` ne compile rien. Elle consomme un driver
déjà construit et qualifié par le rôle de build, via SWARM_BIBA_STDIO_DRIVER,
SWARM_BIBA_STDIO_DRIVER_SHA256 et SWARM_BIBA_STDIO_EVIDENCE_PARENT. Une empreinte
fournie ne prouve pas la provenance : avant exécution, root doit relier driver,
rlib, sources, features/profil, configuration et outils au record de build choisi.
Un build inchangé réellement qualifié se réutilise ; un changement pertinent
justifie au plus un build du package et un lien du même driver, pas le rebuild
de l’engine ni les anciens contrôles. Le build-driver agrégateur actuel n’est
pas une voie ciblée/externe ; la production d’un nouveau driver externe exige
le chemin d’admission qualifié `build_storage.admitted`, tenu durant build et
recontrôlé après, plus les réserves hôte/sorties. Cette intégration de build n’est
pas implémentée par la recette de test ; aucun DD, symlink ou baisse de garde
n’est prétendu. Aucune exécution nouvelle ni qualification381 dans cet incrément.


### Révision privée des preuves négatives — non exécutée

Le candidat écrit directement stdout/stderr dans deux fichiers via le collecteur
`native_build_outcome.py`. Il conserve statut/signal et empreintes avant de tenter
le contrôle des octets du driver après tout départ du processus, y compris après
un échec du processus ou de publication. Les erreurs secondaires sont regroupées ;
une publication refusée ne prouve aucun retour arrière. Les erreurs ultérieures
produisent `failure.json` si le stockage le permet, sans effacer les reçus.
Les trois appels Git conservent aussi leurs argv, canaux bruts et statuts dans le
workspace synthétique avant les assertions. Le producteur y est copié depuis
la source déclarée ; l’observation imbriquée n’accorde aucun droit ni admission.
Les deux recettes déclarent ce module, déjà présent dans main230d, SHA256
`27b2bf5ebc57647876c00a338685cde71eaacea89d4bf1b55894fa33da5722ba`.
La cohorte doit lier ces octets exacts au source pin ; aucun prérequis d’absence
du module n’est établi.
Cette révision n’a pas été exécutée, compilée, installée ou qualifiée.

### Conservation indépendante de l'erreur JSON — candidat non exécuté

Une vérification inerte du candidat précédent a observé deux méthodes en échec
(JSON malformé + drift du driver ; JSON malformé + lecture posthash refusée),
soit quatre sous-assertions en échec sur huit méthodes. Elle n'a appelé ni Biba
ni Git. Les canaux et l'échec du postcontrôle étaient conservés, mais le parsing
JSON n'était pas atteint après l'erreur du collecteur.

Dans cette correction privée, `stdio_probe` tente séparément la validation de
stdout après un refus du collecteur, seulement si les métadonnées établissent
une tentative d'exécution, un code de retour entier connu et une empreinte
SHA256 de stdout. Il relit les octets conservés, vérifie leur empreinte puis
parse le JSON. Une erreur de lecture, d'empreinte ou JSON est regroupée avec
l'erreur initiale, avec le même `native_outcome` transmis au consommateur final
et à `failure.json`. Aucun canal ni reçu initial n'est réécrit. Si le JSON est
valide, l'erreur initiale est tout de même propagée ; si l'issue ou stdout est
inconnue, aucun parsing ni résultat vide n'est inventé. Les assertions métier
ne sont pas évaluées pour accepter une sortie après un refus du collecteur.

Le producteur, le harnais à huit méthodes, les doubles, recettes et sources
figées antérieures restent inchangés. Cette correction requiert encore revue
et exécution inerte des deux cas puis non-régression nonzero/publication/témoin,
car le point d'appel est partagé. Elle ne prouve aucune exécution Biba réelle,
aucun confinement, installation ou qualification globale.


## Banc lowFD R3a — état source sauvegardé, qualification bornée

Ce banc séparé consomme deux drivers Biba et un shim close précompilés via un
descripteur explicite. Il ne compile rien et n'appelle ni enforce, moteur,
provider, réseau ou service. Les chemins artifacts/output sont obligatoires ;
la recette `biba-low-fd-close.json` emploie les entrées explicites du collecteur.
Les mappings/reçus producteurs et hashes lient Biba/libc aux octets réellement
retenus, sans authentifier toute la toolchain ni un profil produit complet.
Le code Biba de bibliothèque est celui du parent ; aucun Rust moteur/config
ou bootstrap étranger n'est ajouté avec les six fichiers de banc.

L'état R3a conserve le collecteur9956 et ses gardes6132. Les réceptions séparées
ont vérifié sept méthodes inertes de rétention, dix-neuf de producteurs, puis
six de liaisons. Ce sont des doubles et contrôles de reçus, sans enfant lowFD.
Ces réussites ne couvrent pas un refus tardif après completion réussie :
fsync/validation/publication/nettoyage peuvent perdre le lien structuré dans
9956 alors que process.json existe encore. Les quatre gardes post-completion
R4 ne sont pas dans cet état source ; son défaut reste explicite, sans clôture.
Aucune de ces étapes n'est rejouée pour la sauvegarde Git.

Un futur usage exige son allocation et la cohorte exacte. Le parent WIP contient
fixture_area4ece ; PR40/f5d contient1699 ; le bootstrap des dix enfants natifs
observés contient25cabd. Ces hashes sont des sources différentes, pas une preuve
d'équivalence. Le corpus25cabd demeure dans la preuve DD : il n'est pas ajouté
au dépôt par ce lot. Ni recette/launcher sauvegardé entier, ni profil livré,
conversion moteur ou installation ne sont qualifiés par les seuls résultats.


### R4 — completion retenue après refus tardif, preuves séparées

Le collecteur0ad rend le même CompletedProcess porteur de l'outcome final. invoke
lie cette completion connue à la cause primaire ultérieure, ou au groupe de
nettoyage seul ; aucun payload n'est dupliqué si une cause le porte déjà. Une
completion0 ne devient pas un succès de toute la fixture ; aucun refus avant
completion ne reçoit un résultat inventé. Les publications et leurs erreurs
restent distinctes des octets observés, sans retry ni cause supprimée.
Les quatre gardes ajoutées dans3faef utilisent des completions simulées et des
FD privés : fsync+cleanup, cleanup seul, publication et diagnostic stdout.
La réception02 conserve quatre assertions RED attendues sur9956 et quatre
méthodes PASS sur0ad. Les anciennes étapes7/19/6 n'ont pas été rejouées.

La réception native02 distincte relit146 fichiers et dix enfants prepare/close :
six témoins sains (quatre avant variante, deux reprises fraîches), deux RED
comportementaux attendus baseline et deux GREEN candidat. Les vingt closes
réels observés ont rc0/errno0 ; EIO/EBADF sont injectés après un close réussi.
Aucun échec OS réel de close, fuite ou libération complète n'en est établi.
L'égalité stdio parent est une assertion exécutée du collecteur, pas un état
après sérialisé indépendamment. Le bootstrap25cabd et ses données de configuration
restent liés à cette exécution précise ; ils ne qualifient pas le launcher/recette
entier sur le bootstrap4ece de ce WIP. Pas d'authentification complète du loader,
de la toolchain ou des namespaces, ni de projection publique moteur démontrée.

Preuves bornées, conservées sans nouveau run :
- R3a7/19 : `bec52c7f31ac458ebd5c8e6ed8a245c4b25efd0eba14a61d633dbafa671b34a5`.
- Bindings6 : `091b25c8219e6cbfc9241acbb3c416031aa2817ba49f3039876cc4487a1ac781`.
- R4 RED/GREEN : `5e24c260553c4492e3232475308a5aed4349cea6cbdacb66c7387c69b03f2191`.
- Dix natifs : `b7d94ffa6da7787af6380562bed19fbdad879d0f734deaf1d1f2f51fc5d513f0`.
Le manifeste WIP fournit leurs chemins et sources exacts. Root reste propriétaire
de l'admission de cohorte, du profil livré, des parcours moteur et de la livraison ;
ces critères et l'acceptation globale ne sont pas clos par cette sauvegarde.


## Codec d’empreinte sémantique BF25 — raccord en cours

Le candidat `swarm-protection-contract::DigestReference` ajoute un codec pur de
références SHA3-512 avec sept domaines fermés et leurs arités, trame versionnée
à longueurs U64 big-endian, hexadécimal minuscule complet et identifiants
base64url canoniques. `from_json_for_domain` exige le domaine attendu ; le
décodage refuse doublons, champs inconnus, types, versions et suites incompatibles.
Les vérifications de longueur précèdent le hachage ; aucun contenu n’est normalisé.

Ce module n’effectue aucune IO, admission, attribution ou dérivation de clé.
Il ne migre pas les formats persistés et ne remplace pas le SHA-256 historique
PAEA/Trust. Une référence fournie n’est pas une preuve d’origine ou de droit.
Le `Debug` masque le digest ; la sérialisation explicite reste à réserver au
destinataire autorisé. Les erreurs exposent un code sûr et préservent leurs
causes pour les consommateurs internes ; leur raccord moteur/API/CLI, journaux,
console et UX FR/EN reste à qualifier avant clôture de la migration.

```mermaid
flowchart LR
  B[Octets exacts et domaine attendu] --> C[Codec pur BF25]
  C --> R[Référence typée ou erreur avec cause]
  R -. raccord futur .-> E[Transition et consommateurs moteur]
  E -. contrôles à qualifier .-> U[Logs, console et UX autorisés]
```

[Construction et transition adoptées](../plans/actions-confiance/SHA256-IDENTITE-CADRAGE-R1-20261209.md).
Le codec local et ses vecteurs de source ne prouvent ni compilation, ni migration
installée, ni qualification post-quantique globale.


### BF25 — Qualification du codec isolé, 12 décembre 2026

Le codec additif de `swarm-protection-contract::semantic_digest` est compilé avec le verrou Cargo résolu : sha3=0.12.0, checksum `bc9bad02c26382724b2d2692c6f179285e4b54eeecd7968f52a50059c3c11759`. Les 21 tests ciblés et 22 tests de bibliothèque passent ; Rustdoc sans dépendances passe avec avertissements refusés. Profil test sans features de fixture ajoutées, graphe effectif conservé. Preuve : `/run/media/fpizzi/SWARM2/swarm-evidence/root00-bf25-test-hkqisrcz/locked-result.json` et `extended-result.json`. Cache et sorties externes admis, fd de volume maintenu ; réserve de 10 Gio. Échecs initiaux de résolution et réseau conservés. Le codec pur conserve les causes et codes sûrs ; il n’émet pas de logs/console lui-même : le raccord consommateur doit les porter avec l’UX. Aucun producteur/lecteur runtime migré, aucune clé/pin modifiée, aucune installation ou acceptation globale établie.
