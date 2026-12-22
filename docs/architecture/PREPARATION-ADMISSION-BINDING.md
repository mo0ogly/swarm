# Liaison d’admission de préparation — C1a

État : source écrite, **NON COMPILÉE / NON TESTÉE / NON RACCORDÉE**.
Neuf tests unitaires sont définis ; zéro exécuté. Le module Rust public
`swarm_engine::preparation_admission_binding` est un codec pur de données.
Ce n’est ni une nouvelle commande, ni une admission, ni un contrôle d’émission.

## Données et contrat

Trois chaînes obligatoires, sans champ supplémentaire, défaut, null ou doublon :
`admission_id`, `principal`, `captured_request_hash`. Le décodeur utilise JSON
UTF-8 strict, sans normalisation Go avec remplacement des octets invalides.
La référence réutilise la représentation existante `ba-` + digest hexadécimal
minuscule ; le hash réutilise `swarm_identity_contract::digest`. Le principal
réutilise le contrat de texte opaque non vide, sans contrôle ni espaces aux
extrémités, pas un format d’authentification ou un plafond de politique.

Le type garde ses champs privés ; ses accesseurs retournent des emprunts.
`encode` utilise l’encodeur ordonné/échappé Go existant. Ce format ne remplace
aucun ancien hash d’événement et ne migre pas une enveloppe native. Le hash
capturé est celui de l’intention existante, pas celui de l’intégralité du reçu.
Le consommateur futur doit comparer toute la capture autoritative, vérifier
principal authentifié, instance, sources, révisions, politique et destination.
Un ID, un hash ou un décodage valide ne constitue jamais une permission.

L’appelant applique la politique persistée de taille d’entrée à la frontière IO.
Le codec alloue selon l’entrée ; aucun délai, retry, budget, fournisseur, plafond
client ou accès au disque/réseau n’est introduit. Aucune soumission, réservation
de budget ou divulgation de contexte ne résulte de ces fonctions.

## Erreurs, logs, console et UX

`BindingError` expose un code fixe `preparation-admission-binding-invalid`, une
catégorie structurelle sans valeur et des messages fixes FR/EN. Display/Debug
ne rendent aucun contenu fourni. L’erreur JSON originale reste accessible par
`source()` pour diagnostic contrôlé ; son texte peut contenir un nom de champ
non fiable et ne doit pas être publié comme chaîne de causes brute.

Les textes sûrs sont disponibles pour les futurs consommateurs logs/console/UI.
**Aucun événement de log ni message console réel n’est émis par ce codec pur**.
Le raccord des diagnostics aux vrais consommateurs, aux traductions servies et
aux issues connues/inconnues reste un critère ouvert de C1b. Un échec du codec
n’est pas une preuve d’absence d’effet d’une opération extérieure.

## Suite et vérification

La recette source `tools/verification/recipes/preparation-admission-binding.json`
vise uniquement les neuf tests nommés du module avec `cargo test --lib` ; elle
n’a pas été lancée pendant le report humain de compilation. Témoins valides
avant variantes de refus, reprise par nouvelle entrée, doublons échappés,
grammaires, UTF-8/JSON invalides, cause typée et diagnostics sûrs sont définis.

C1b doit traiter versionnement Native v4 et send, persistance, comparaison de
capture, lecteur, dispatch/claim, API/CLI, retrait, reprise et restauration dans
un candidat cohérent. Aucun chemin d’émission existant n’est modifié ici.
La destination CLI réelle, les autorités métier et la clé effectivement
consommée ne sont pas établies par C1a. La revue source, les tests, le profil,
les features effectives, l’installation et l’acceptation restent distincts.

## C1b — Répétition d’un envoi

Le Web et la CLI demandent au moteur d’enregistrer le tour et de lancer le
traitement uniquement après une insertion confirmée. Répéter le même événement
relit le tour enregistré sous les contrôles de lecture existants, même si son
état est encore en attente sans processus associé. Le format de réponse reste
identique. En cas d’échec du lancement après enregistrement, le diagnostic
conserve la référence du tour ainsi que la cause d’origine. Un incident laissant
un tour en attente appelle une reprise explicite dont le parcours reste à
qualifier. Le raccord de l’admission obligatoire reste ouvert.

La régression `native_pending_replay_does_not_dispatch_or_reserve_again`
est écrite dans la fixture Rust `preparation_calls` et reste à exécuter.


Contre-exemple de revue conservé (raisonnement source, non exécuté) : un struct Serde dérivé accepte aussi un tableau positionnel complet. Le décodeur exige désormais une racine objet après les seuls espaces JSON, puis le parsing typé complet, sans intermédiaire Value qui effacerait les doublons. Une entrée non objet porte la catégorie structurelle Object sans cause de parseur ; une erreur de parsing effectivement rencontrée garde sa cause typée originale. Un neuvième test définit tableau complet, tableau entouré d’espaces et reprise avec objet valide espacé.

## C1b / BF25 — Liaison v2, Linux uniquement

Incrément de source non compilé, non testé et non activé. Le point d’entrée
`preparation_admission_binding::v2::Linkage::prepare` reçoit les octets de
l’intention interne, le principal préalablement authentifié et l’événement
d’admission. Le validateur de l’envoi historique et son encodeur ordonné sont
partagés. Les deux identifiants utilisent des événements distincts par rôle.
La clé de tour `pt2-` dépend de la préparation et de l’événement d’envoi.
La référence `ba2-` dépend du principal, de la préparation et de l’événement
d’admission. Les deux valeurs sont complètes et séparées par domaine BF25.

La liaison exige les quatre champs `version` (2), `admission_id`, `principal`
et `captured_intent` (objet de référence BF25 de domaine Intent).
`verify_record` rapproche la liaison privée, la clé de tour, le fournisseur et
la référence d’intention décodée. Il refuse les formats historiques, les
substitutions et les mélanges de domaines. Aucun repli vers C1a. Une erreur
de format conserve sa cause privée quand elle existe. Seuls les diagnostics
sûrs peuvent être rendus. Aucun journal, message console ou écran n’est émis
par ce calcul pur.

Avant émission restent à raccorder l’enveloppe send aux deux adaptateurs,
Native 4, manifeste 2, capture et reçu 2, droits courants et destination réelle,
transition durable des anciennes références, reprise, refus, diagnostics des
consommateurs et preuves indépendantes. Les parcours existants restent inchangés.

Le calcul pur `Linkage::from_envelope` exige exactement `version` (2),
`admission_id` et `intent`. Les champs dupliqués, ambigus par la casse, nuls
ou inconnus sont refusés avant la projection historique. L’événement
d’admission vient du reçu vérifié et le principal de l’authentification.
Le calcul compare aussi la liaison du reçu pour refuser une intention modifiée.
Le consommateur doit encore comparer la capture autoritative complète.

## C1b — Projection historique BF25 sous Linux

`preparation_admission_binding::v2::project_historical_prompt_bf25` prend les
octets du manifeste v1, le texte exact et les entrées historiques retrouvées
indépendamment. L’appelant doit borner les entrées et protéger le résultat.
La fonction reconstruit le texte et le manifeste canonique du producteur.
À texte égal, déplacer la frontière entre projet et instructions change le
manifeste et entraîne le refus `preparation-historical-manifest-mismatch`.
Un JSON équivalent réencodé différemment est aussi refusé.

Après vérification, le JSON privé v2 contient la référence BF25 du texte
(domaine Prompt) et celle de chaque intervalle UTF-8 [début, fin) (Slice),
avec origine et positions conservées. Les erreurs techniques gardent leur
cause privée. Aucun texte ni manifeste dans les journaux. Aucun accès au
stockage, envoi, reclassement BLP ou repli vers v1. Le stockage et l’émission restent à raccorder.

## C1b — Production directe du manifeste v2

`preparation_admission_binding::v2::assemble_prompt_bf25` renvoie le texte et
le JSON privé v2 à partir du contexte, des instructions non vides, du contrat
de plan facultatif et des neuf champs de données. Le producteur v1 et cette
fonction partagent le découpage UTF-8. La voie directe calcule uniquement les
références BF25. L’appelant doit borner les entrées et protéger les sorties.
Un champ absent ou inconnu, une instruction vide ou une erreur d’encodage
empêche tout retour partiel. Aucun droit ne découle du résultat.

La recette `preparation-bf25-projection` inclut les six tests historiques et
six tests BF25. Elle exige douze succès, dont la comparaison des deux voies à
entrées identiques et la conservation des métadonnées et des absences dans
`historical_labels_preserve_metadata_and_absence`. Les tours réels restent
sur le producteur historique.

## C1b — Lecture stricte du manifeste v2

`preparation_admission_binding::v2::verify_prompt_bf25` prend le JSON brut,
le texte exact et les entrées retrouvées indépendamment. L’appelant borne les
entrées et protège les causes privées. Le lecteur accepte un ordre différent
des champs JSON. Il refuse les tableaux à la place des objets, les doublons,
les clés inconnues, les champs manquants et les valeurs nulles. Seule une
origine de données porte le nom de son champ. La séquence des tranches reste
ordonnée. Le lecteur reconstruit le texte, les plages et les origines, puis
recalcule les empreintes Prompt et Slice sans utiliser une plage non vérifiée.

Un écart entraîne un refus sans repli v1. Le diagnostic public expose un code.
Aucune écriture ni admission. Un succès indique une cohérence avec les entrées
fournies. Leur authenticité, la classification et le branchement du lecteur
sur les tours natifs restent à établir.

## C1b — Contrôle isolé de l’objet privé Native 4

Le lecteur candidat `preparation_call::native4::verify_native4` compare
l’objet brut à des témoins indépendants fournis par son appelant. Il exige
la version 4, la liaison d’admission et la provenance v2. Le niveau demandé
est explicite, vide en mode automatique. Racine, politique, projet et avis
de surveillance doivent correspondre aux octets compacts du producteur.
Pour cette proposition, projet et avis absents sont représentés par un
champ présent à valeur null. Une clé manquante ou répétée entraîne un refus.

La comparaison inclut l’intention vérifiée, le principal, l’identifiant du
tour, la révision, le fournisseur, la question et les origines du texte.
Les erreurs exposent un code et conservent leurs causes techniques privées.
Aucun accès SQL, droit de lecture, recherche de reçu ni envoi. Les versions
historiques gardent leur lecteur. Le branchement attend la capture et le
reçu v2, la transition et les contrôles de droits. Recette
`preparation-native4` définie, sept tests, zéro exécuté.

## C1b — Comparaison de la capture d’admission v2

Une fois le tour et sa provenance vérifiés, le lecteur privé Native 4
construit une capture attendue. L’appelant doit lui opposer la capture
brute du reçu indépendant, après contrôle de taille. Le champ obligatoire
`capture_version` vaut 2. Les onze composantes requises sont l’identifiant
de préparation, la révision source, le fournisseur, sa source, le niveau,
la cible, le mode de contexte, la référence d’intention, l’empreinte des
réglages, le texte et sa provenance.

`intent_reference` désigne la référence BF25 du domaine Intent, issue de la
jointure vérifiée. Le manifeste v2 doit conserver ses octets exacts, même
si son lecteur séparé accepte des champs réordonnés. Tout écart entraîne
un refus sans repli. Seul le code est public. La capture encodée contient
le texte privé et doit rester hors des diagnostics.

La recette `preparation-native4` ajoute deux tests de refus et reprise.
L’accès au reçu, les droits courants, la classification et la comparaison
en transaction avant réservation restent à raccorder. La comparaison seule
ne permet ni renouvellement ni émission.

## C1b — Reçu v2 attendu et contrôle isolé

`native4::receipt::ExpectedReceipt` reconstruit un reçu privé à partir
du tour vérifié et des témoins fournis. L’appelant doit authentifier le
principal, borner les entrées, conserver la garde Trust et résoudre chaque
référence Slice dans la politique et le projet courants. La fonction refuse
une attribution manquante ou une révision périmée. Elle calcule le niveau
de sortie avec `ExecutionDomain::prepare`.

Le candidat utilise le codec `trust::encoded` pour la politique et pour la
requête typée v2 (événement, révisions et intention validée). Le domaine
AdmissionRequest lie dans l’ordre `blp-preparation-admit`, le principal et
ces octets de requête. Le domaine Policy couvre les octets de politique.
Le lecteur exige les sous-objets compacts exacts pour la racine, les deux
références et la classification. Il vérifie séparément les onze composantes
de la capture. Les erreurs ne doivent jamais afficher le reçu privé.

Deux tests supplémentaires sont définis dans `preparation-native4`.
Le résolveur de test est simulé. Le stockage, le producteur de requête réel,
la transition, les attributions BLP v2 et la vérification au point d’effet
restent à raccorder. Cette comparaison ne confère aucun droit.

### Requête et nom du reçu v2 (candidat isolé)

Sur une entrée bornée, `Snapshot::prepare_request` attend un objet de version 2
avec événement d’admission, révisions de politique et de Trust et intention
interne v1. Le principal vient du contexte authentifié. Le parseur conserve
les clés dupliquées de l’intention jusqu’au contrôle strict. Une révision
périmée, un doublon ou un champ étranger entraîne un refus sans écriture.
La production et la reconstruction utilisent le même encodeur de référence.

`ExpectedReceipt::filename` dérive le nom du seul identifiant d’admission
recalculé. `verify_named` exige le nom exact avant de comparer le contenu.
Même un autre nom v2 valide refuse. Aucun chemin fourni n’est ouvert.
Deux cas de la recette `preparation-native4` couvrent ces refus et la reprise.
Le raccord au parcours public, à la lecture protégée et à la transaction
reste ouvert. La version historique ne sert pas de repli.

### Lecture privée du reçu v2 (candidat isolé)

Sous la garde Trust que doit détenir l’appelant, `verify_stored` compare
l’identité du répertoire et de la base connectée avant et après lecture.
Il ouvre uniquement le nom recalculé, depuis le descripteur du répertoire.
La garde commune `with_bound_root` exige les descripteurs ouverts du
`RootBinding` détenu par l’appelant. Une liaison étrangère doit refuser la
lecture même si la connexion et le reçu attendu concordent. Un reçu copié
octet pour octet dans une seconde racine doit aussi être refusé lorsque la
connexion et sa liaison concordent mais que la racine attendue diffère.
Le scénario isolé prévoit ces deux refus et une reprise locale, sans exécution.
Le cadrage natif SR1 contrôle la taille et l’intégrité du fichier. Son
SHA-256 historique ne fournit ni identité BF25 ni authentification.

Seule une absence à l’ouverture sans erreur secondaire donne
`blp-admission-not-found`. Un cadre tronqué conserve sa cause de stockage.
Un autre principal refuse même si le cadre est intact. Le test isolé
`receipt2_reads_private_frame_and_recovers` prévoit ces cas et la reprise
sur la racine initiale. La lecture ne publie rien. Le raccord transactionnel,
la garde réelle et le contrôle de destination restent à vérifier.

### Attribution des tranches BF25 (candidat en mémoire)

Le candidat `SliceIndex` lit uniquement les tranches déjà séparées par
un producteur de confiance. Chaque objet exige `attribution_version: 2`,
une `canonical_reference` du domaine Slice, le chemin du projet en octets,
la révision de politique, le niveau, les compartiments, l’acteur, la date
et le motif. Une empreinte historique ajoutée à cet objet le rend invalide.

Dans une révision, une même paire référence et projet ne peut apparaître
deux fois. L’historique commence à 1 et reste continu. Une révision sans
attribution retire l’accès pour cette recherche sans effacer le niveau
minimal ni les compartiments antérieurs. La prochaine attribution doit
dominer la précédente. Seule la dernière révision alimente le calcul du
reçu. Un autre projet ou une tranche manquante refuse ce calcul.

La recette `preparation-native4` prévoit le refus puis la reprise avec les
entrées initiales. Le lecteur isolé ne prouve ni l’exhaustivité des lignes
fournies, ni l’identité de l’acteur. Le registre historique reste inchangé.
Le raccord au registre protégé, les correspondances entre formats, la
transaction et la vérification à destination restent ouverts.

### Projection historique des classifications (source candidate)

`project_historical_labels` reconstruit le texte et son manifeste original
à partir des entrées du producteur. Une différence d’origine refuse même
si le texte est identique. Pour chaque tranche vérifiée, le lecteur recalcule
l’ancienne empreinte et la référence BF25 sur les mêmes octets. Il refuse
toute correspondance ambiguë dans cet ensemble. Les répétitions identiques
partagent une attribution pour le même projet et la même révision.

La projection privée conserve les lignes par révision, y compris les groupes
vides, avec acteur, date, motif, projet et classification. Elle refuse une
tranche sans attribution dans tout l’historique fourni. Une ancienne ligne
ne donne aucun droit courant. Cette opération en mémoire ne réécrit aucun
registre et ne prouve ni l’exhaustivité des sources ni une transition durable.
La recette prévoit un changement d’origine à texte égal, des fins de ligne
distinctes, un projet étranger et une reprise sur les données initiales.

La prévisualisation conserve une référence au registre historique vérifié.
Avant d’indexer les lignes relues, elle exige leur égalité octet par octet
avec la projection attendue, dans le même ordre et avec les mêmes groupes
vides. Le test de projection prévoit l’omission de la dernière révision,
une ligne répétée et la substitution de l’acteur seul. Il distingue le droit
initial du refus après retrait. L’index obtenu ne certifie pas la fraîcheur
du registre ni la possession d’une autorisation au point d’effet.

La lecture privée `lookup_event` recherche ensemble les clés physiques
`pt-` et `pt2-` calculées sur le même envoi validé. Elle refuse le mode
autocommit, un autre parent ou deux lignes. Elle ne lit aucun corps et
n’écrit rien. Le test SQLite en mémoire prévoit le retour à une seule ligne
après conflit. Une absence ne permet aucune réservation. Le raccord public
doit encore garantir une transaction immédiate sous garde, vérifier le reçu
durable de transition et l’intention exacte, puis contrôler le lecteur.

Le contrôle privé `verify_historical_intent` exige une source indépendante de
l’envoi initial. Les deux intentions passent par le lecteur strict. L’ordre
des champs JSON peut varier, mais les octets canoniques doivent coïncider,
espaces du message compris. Le contrôle rapproche ensuite la clé historique,
l’empreinte, la préparation, le fournisseur, la révision, la question affichée,
le contexte et la cible du tour relu. Sans original, la conversion est refusée.
La garde de la source, le Root, le principal et l’événement d’admission restent
à vérifier par l’appelant. Aucun envoi ni changement de format actif.

La lecture privée `historical_link_in_tx` rapproche les deux clés et relit le
tour natif v3 sous la même transaction. Elle exige le Root attendu, une source
fournisseur cohérente, le niveau demandé et le témoin d’intention. Le test
prévoit une ligne absente, un changement d’identité de base dans le Root synthétique puis le retour au Root
initial avec relecture des octets stockés. Ce contrôle ne décide ni du statut
du tour ni de sa reprise. Il ne publie rien et ne crée aucune réservation.

Le contrôle privé exige aussi que SQLite confirme un état d’écriture sur
`main` pour cette connexion. Il refuse une transaction différée encore inactive
ou en lecture seule (`preparation-main-writer-required`) avant la recherche.
Les erreurs SQLite remontent. Il ne démarre ni ne promeut la transaction.
L’état d’écriture ne prouve ni le mode initial de BEGIN ni l’autorité du lecteur.
Le scénario existant prévoit un témoin immédiat, ces deux refus et une reprise
sous écriture sur la même base. Exécution différée.

Dans le courtier de préparation, recherche des clés, détection du rejeu,
lecture du corps, insertion, mise à jour et relecture ciblent explicitement
`main.preparation_turns`. La recette historique prévoit une table temporaire
homonyme vide et vérifie que l’insertion ne la touche pas. Cette contrainte
de nommage ne qualifie ni les autres tables ni les droits de la connexion.

Les huit requêtes voisines sur les tours utilisent aussi le schéma SQLite
`main` dans le dialogue, la proposition, les lectures, la reprise historique
et les deux modules de budget. La jointure de libération associe tour et
réservation dans cette même base. Avant de passer de reserved à estimated,
mark_attempt exige le même identifiant de préparation. Une divergence refuse
avec preparation-budget-witness-unmatched avant débit estimé. La recette
preparation-calls-rust prévoit le retour au bon parent sur la même réservation
en présence de deux tables temporaires homonymes. Aucun seuil budgétaire modifié.
Ce contrôle local ne garantit pas les requêtes des autres sous-systèmes.

La recette preparation-calls-rust inclut les sources des tests CLI et de
confidentialité chargés par attribut path, ainsi que les deux modules de
liaison d’admission. L’inventaire déclaré ne certifie pas les entrées
effectivement compilées, les fonctionnalités Cargo ou le profil du binaire.

Le lecteur historique privé exige ensemble l’intention originale, la racine
de sa source et la liaison du reçu. Il compare séparément la racine, puis la
liaison recalculée pour le sujet et l’événement d’admission. Une preuve absente,
une racine étrangère ou une liaison différente entraîne un refus sans écriture.
Le scénario SQL prévoit ces écarts et une reprise. La provenance indépendante
des entrées reste à établir avant tout raccord public. Aucun essai exécuté.

Le lecteur historique compare aussi la valeur JSON exacte de `user_message`
dans le prompt v3 au message proposé, espaces compris. Le manifeste contrôle
le découpage et les noms de champs. Un écart rend `preparation-event-conflict`.
Le scénario conserve la question affichée et remplace le prompt et son manifeste
ensemble, puis restaure les deux. Ce contrôle interne ne prouve ni la garde de
l’envoi complet ni le droit de le rejouer. Scénario non exécuté.

Avant la lecture privée du reçu v2, `verify_stored` rapproche la demande
d’admission complète, le sujet authentifié, les révisions et la référence de
la politique du reçu attendu. Une modification du message à identifiant égal
ou de la politique à révision égale entraîne `preparation-receipt2-mismatch`.
Le scénario prévoit le retour aux entrées initiales après chaque refus.
L’appelant doit encore établir la garde indépendante de la demande et les
droits actuels sur les sources. Ce raccord privé reste sans essai exécuté.

### Rejeu d’une admission v1

Avant de rendre les métadonnées d’une admission déjà enregistrée, le moteur
vérifie les droits courants et rapproche la capture de la demande validée.
Il compare préparation, révision, fournisseur, cible, mode de contexte, niveau,
empreinte de l’envoi et message du prompt, espaces compris. Une divergence
interrompt le rejeu avant le signal de succès. Le refus ne réécrit pas le reçu.
La demande présentée pour le rejeu ne constitue pas un original indépendant
pour migrer vers BF25. Vérification en exploitation encore ouverte.

La recette isolée `blp-preparation-admission-public` prévoit un rejeu HTTP
valide, puis change uniquement la révision capturée en conservant la demande et
un encadrement valide. Elle attend HTTP 500 et `blp-admission-record-invalid`,
sans envoi ni changement des compteurs observés, puis restaure le reçu
et vérifie le même rejeu en CLI. Ce scénario reste à exécuter.

La recette exige les assertions Python actives avant de créer son dossier de
résultats. Pour les cinq altérations, elle relit les octets avant et après le
refus. Même si la requête échoue, elle tente de restaurer le reçu si les
octets correspondent encore à la faute injectée. Elle signale tout contenu
inattendu sans le remplacer et conserve les deux erreurs si la restauration
échoue aussi. Ces contrôles supposent une fixture isolée à écrivain unique.
Ils ne couvrent ni un arrêt brutal du processus ni une écriture concurrente.

### Provenance de l’envoi historique

Les entrées CLI et HTTP de dialogue passent par `preparation_send_and_dispatch`.
La colonne `preparation_commands.request` reçoit une `PreparationCommand`
dans `preparation_write::apply`. Une correspondance de préparation et
d’événement dans ce journal ne justifie donc pas la conversion d’un envoi
`PreparationSend`. La capture v1 ne conserve pas séparément l’événement
d’envoi, `capability_hash` et `model_policy_hash`.

Le scénario SQL privé `historical_sql_link_checks_root_and_recovers` place
volontairement les octets exacts de l’envoi dans une ligne synthétique de ce
journal. Il exige un témoin valide, le refus `preparation-original-intent-required`
sans preuve indépendante, puis la reprise avec preuve et la conservation des
octets du leurre. Ce scénario non exécuté suppose une preuve fournie par le
test. La provenance réelle et les droits de lecture restent à établir.

### Identité de la base lors de la lecture historique

Le point d’entrée privé `historical_link_in_tx` utilise la connexion du
`RootStore` reçu. Avant et après la lecture, il compare l’identité du
répertoire et de la base connectée à celle attendue par l’appelant.
Une divergence entraîne un refus. Si la lecture et la dernière observation
échouent ensemble, les deux causes sont conservées. Le comparateur de ligne
reste interne au module. L’appelant conserve la liaison ouverte, la garde
des droits et la responsabilité de la transaction immédiate.

Le scénario `historical_sql_link_checks_root_and_recovers` requiert aussi
deux racines isolées dans `SWARM_PROTECTED_FIXTURE_AREA`. Sur la racine
connectée, le banc vérifie que les clés étrangères sont actives et crée
la préparation parente dans la transaction avant le premier tour. Après un témoin
local, la ligne et la preuve désignent toutes deux la seconde racine.
La comparaison seule doit réussir, la lecture liée à la connexion doit
refuser sans changer la ligne, puis réussir après restauration. Si le chemin change pendant une lecture réussie,
`finished` conserve le refus `material-project-instance-changed` dans
`Cleanup` sans erreur primaire. Avant la lecture suivante, le refus est direct.
Le banc exige les deux formes exactes et une lecture après restauration. Cette vérification ne fournit ni l’original ni son mandat.

### Correspondance privée d’un tour historique

Après les contrôles du tour v3 et de l’original, `historical_link_in_tx`
produit en mémoire une ligne canonique de 14 champs. Elle associe racine,
principal, préparation, révision, événements d’envoi et d’admission, identifiant
d’admission, fournisseur et source, ancien identifiant et empreinte de demande,
nouvel identifiant et référence d’intention, puis la référence BF25 recalculée
sur les octets du prompt. Le texte du prompt reste hors de la ligne.
`verify_readback` exige les mêmes octets. Un écart rend
`preparation-transition-mapping-mismatch` sans afficher la ligne.

Le scénario SQL prévoit une altération par champ, une clé dupliquée et le
retour à la ligne initiale après restauration. Il reste à exécuter. Cette
projection ne persiste rien. Le reçu de transition doit encore lier projet,
politique, attributions, inventaire et unicité des correspondances à une
autorité courante. Aucun changement de format actif.

Pour un lot non vide de correspondances déjà recalculées, `verify_mapping_batch`
contrôle la racine ouverte et l’unicité des anciennes et nouvelles clés.
Chaque ligne relue doit correspondre exactement une fois, quel que soit
l’ordre. Le scénario SQL distingue deux événements dont le message est
identique, refuse le remplacement du second par le premier puis rétablit la
paire. Ce contrôle en mémoire ne détecte pas un élément omis à la fois de
la source fournie et de la relecture. L’exhaustivité de l’inventaire réel
reste à établir séparément. Scénario non exécuté.

### Couverture des tours d’une préparation v3

Le candidat privé `verify_historical_inventory_in_tx` traite une préparation
non vide dont tous les tours sont au format natif v3. Sous la transaction
immédiate et les gardes de l’appelant, il recalcule chaque correspondance à
partir des lignes courantes, vérifie les octets fournis et rapproche les
identifiants de ceux de `main.preparation_turns` pour cette préparation.
Une omission commune aux deux listes fournies laisse un identifiant SQL sans
correspondance et produit `preparation-transition-inventory-mismatch`.
Le contrôle ne modifie aucune ligne. Les erreurs de lecture, de finalisation
SQL et d’observation de la racine restent distinctes.

Le scénario privé prévoit un témoin complet, une omission commune, un autre
parent, une ligne modifiée après projection et une reprise après restauration.
Il reste à exécuter. Cette comparaison ne prouve ni l’exhaustivité des autres
préparations ou des fichiers, ni la provenance de l’original, ni l’autorité
courante. Elle ne publie aucun reçu et ne couvre pas une transition mixte.

### Entrées originales de l’assemblage historique

Pour construire la correspondance, le lecteur privé exige aussi le contexte,
les instructions, le plan éventuel et les données de l’assemblage initial.
Il reconstruit le prompt et le manifeste v1 avec le producteur historique.
Il compare le texte et les octets du manifeste extraits directement du corps
de la même ligne SQL. Réencoder le manifeste décodé masquerait une différence
de représentation. Le lecteur ordinaire conserve sa signature et ne renvoie
aucun corps SQL supplémentaire.

Le scénario prévoit le refus `preparation-historical-manifest-mismatch`
pour des instructions modifiées puis pour un espace ajouté dans l’objet JSON
du manifeste, avec reprise à chaque restauration. Il reste à exécuter. Cette
comparaison ne certifie pas l’origine des entrées fournies par l’appelant.

### Historique des classifications de la préparation entière

Après contrôle de toutes les lignes et fermeture du curseur SQL,
`verify_historical_inventory_in_tx` utilise le chemin du projet ouvert.
Il rassemble les fragments vérifiés de chaque prompt pendant la transaction.
Les fragments identiques sont dédupliqués. L’aperçu privé conserve l’ordre
des révisions et les groupes vides après retrait. L’appelant doit borner le
volume total de texte, authentifier l’historique fourni et comparer les
groupes relus avec `HistoricalPreview::verify`. Aucun droit n’est accordé.

Le scénario source à deux tours distingue leurs instructions. Une classification
manquante au second tour ou issue d’un autre projet doit donner
`blp-classification-required`. Omettre la révision vide doit donner
`blp-attribution-projection-mismatch`. Chaque refus est suivi du témoin complet.
Scénario non exécuté. La persistance et la bascule restent à qualifier.

### Relecture conjointe sous la politique du projet

Le point d’entrée privé `verify_historical_readback` relit le fichier
Trust depuis le répertoire ouvert avec la borne existante `MAX_STATE`.
Une absence reste une erreur de stockage. Le lecteur valide l’état et ses
extensions puis exige les révisions attendues de la politique et de Trust.
Une politique liée à une ancienne autorité est refusée même si le numéro
Trust fourni correspond au fichier courant. Le lecteur rapproche ensuite
les correspondances de tous les tours et les groupes de classifications,
puis vérifie à nouveau l’identité de la racine. Il ne restitue aucun contenu.

L’appelant doit contrôler l’acteur et fournir des pièces de provenance indépendante.
Il présente une racine accessible en écriture sans verrou Trust déjà détenu.
Le lecteur refuse une transaction existante avant de prendre le verrou partagé
Trust, puis ouvre une transaction immédiate. Il demande son annulation même
après succès, ferme le verrou et conserve les erreurs cumulées. Le fichier
de verrou peut être créé. En cas d’échec de l’annulation, l’état de la connexion
doit être réexaminé avant réutilisation. La fixture prévoit la conservation
d’une transaction étrangère et le retour à l’autocommit après refus.
Le scénario isolé prévoit une histoire incohérente, trois écarts de révision,
un groupe manquant et une correspondance dupliquée, avec retour au témoin.
Code non compilé, scénario non exécuté. La persistance des pièces, la reprise
et le parcours public restent ouverts.

### Chemin du projet et classifications historiques

Les classifications dépendent du chemin du projet. Les descripteurs du
répertoire et de SQLite peuvent rester valides après remplacement de
`.swarm`. Le lecteur privé appelle donc aussi `verify_material_path` avant
et après la lecture. Une autre racine au même chemin entraîne
`material-project-instance-changed`. Une erreur finale empêche le succès
et conserve une éventuelle erreur de lecture. Ces deux observations ne
détectent pas un remplacement annulé dans l’intervalle.

Le scénario isolé de relecture SQL prévoit deux racines ouvertes, un
remplacement pendant la lecture, un refus dès l’entrée suivante et la reprise
après restauration. Les deux recettes existantes couvrent ces sources dans
leur inventaire déclaré. Aucun essai exécuté.

### Identité du lecteur de la transition

Pour la relecture privée, l’hôte fournit la source d’authentification et
l’identité attendue du lecteur courant par une voie indépendante des pièces.
Sous le verrou Trust, le lecteur authentifie cette source contre l’état
relu avant d’accéder aux tours. Un sujet attendu vide ou différent entraîne
un refus d’autorisation. Le scénario isolé prévoit une réattribution du
même justificatif et une désactivation, avec restauration après chaque refus.

Cette comparaison n’accorde aucun rôle, mandat ni droit de divulgation.
Les acteurs historiques restent inchangés. Le contrôle de l’habilitation
au point d’effet et les essais restent ouverts.

### Titulaire au dernier contrôle HTTP du worker

Pour chaque admission correspondante, le worker exige une identité unique
et active du titulaire dans le même état Trust que la vérification des
attributions. Une habilitation conservée après retrait de l’identité ne
suffit pas. Le refus générique est `blp-access-denied`. La CLI conserve
la réservation de sortie durant l’appel HTTP. Cette vérification ne prouve
ni l’identité physique ni un mandat métier. Le scénario isolé modifie le
titulaire ou le désactive à politique constante puis rétablit le témoin.
Code non compilé, scénario non exécuté.

### BF25 — reprise de la publication v1 (sources non exécutées)

Pour une nouvelle admission, le producteur conserve dans le Root privé
l’intention JSON effectivement consommée et le corps du reçu v1. Le fichier
`bf25-original-<id>.receipt` contient des données sensibles. Il ne contient
pas le jeton d’authentification. Sa création exclusive précède celle du reçu
ordinaire. Le producteur relit les octets conservés avant de publier le reçu.
La réservation exclusive de sortie précède la vérification définitive sous
Trust et exclut les envois coopératifs pendant la publication.

```mermaid
flowchart TD
  A[Admission autorisée] --> B[Original synchronisé et relu]
  B --> C{Reçu v1 identique présent}
  C -->|Oui| D[Contrôles courants du consommateur]
  C -->|Absent| E[Refus de l'envoi correspondant]
  E --> F[Même admission et droits revérifiés]
  F -->|Octets identiques| B
  F -->|Conflit| G[Refus sans remplacement]
  C -->|Différent| G
```

Après interruption, l’envoi avant réservation, le dialogue et le worker
refusent le cas correspondant avec `blp-admission-recovery-required`.
Seule une nouvelle présentation identique et autorisée peut compléter la
publication. Une erreur de synchronisation laisse la durabilité incertaine.
Un fichier illisible empêche de déterminer son périmètre et bloque la lecture.
Le parcours parcourt les originaux du Root, avec un coût à mesurer.

L’inventaire historique privé confronte original, reçu, tour SQLite, source
du fournisseur, paramètres, prompt et provenance. Une admission ancienne
sans original reste lisible en v1 mais ne prouve pas la migration. Les deux
fichiers partagent le même domaine de confiance, sans protection indépendante
contre leur restauration simultanée. Il reste à qualifier la garde externe,
les entrées historiques de l’assemblage, la transition publique v2 et
l’absence de double effet chez le destinataire. Les scénarios Rust de reçu
altéré, interruption, conflit, reprise et original absent restent à exécuter.

### Provenance du tour au dernier contrôle HTTP

Pour chaque admission correspondante vérifiée, le worker compare aussi
la provenance sérialisée du tour et celle du reçu, la cible, le contexte,
le niveau demandé et la source du fournisseur dans les deux enveloppes.
Un même texte ne suffit pas. Une provenance absente entraîne
`blp-preparation-provenance-required`, une divergence de ces champs
`blp-transport-source-changed`. Les erreurs d’encodage gardent leur cause.
Le scénario isolé remplace une enveloppe v3 par une v1 sans provenance,
attend le refus puis restaure les octets et vérifie la reprise. Si le tour HTTP ne possède pas d’admission exacte mais qu’un
tour enregistré de cette préparation possède un reçu, le moteur refuse
avant la construction de la requête avec `blp-transport-admission-required`.
Un autre événement ou fournisseur ne suffit pas à autoriser cet historique.
Une publication incomplète détectée reste prioritaire. Rapprocher les pièces
puis soumettre une intention autorisée avec sa propre admission, sans
rejouer automatiquement. En l’absence de correspondance et après lecture
réussie, le parcours historique subsiste. La perte simultanée des deux
pièces reste indétectable sans référence indépendante. Sources non compilées,
scénario non exécuté, aucun effet chez un fournisseur établi.

### BF25 — contrôle avant remise au fournisseur CLI

Le parent vérifie le tour enregistré avant de créer le répertoire de travail.
Le processus auxiliaire vérifie son parent puis applique le même contrôle au
tour dont il va remettre le texte à `PreparedExec`. La réservation de sortie
du parent reste nécessaire. Pour une admission exacte, le moteur relit sous
verrou Trust la politique, le titulaire actif, la provenance, les paramètres
et exige le témoin original avec son reçu. Une autorisation HTTP ne désigne
aucun compte CLI. Le programme et ses arguments ne suffisent pas à le prouver.

```mermaid
flowchart TD
    A[Tour et identité du processus] --> B{Admission ou historique protégé}
    B -->|Admission exacte| C[Contrôler titulaire et origine]
    C -->|Pièce manquante ou retrait| D[Refus avec cause]
    C -->|Pièces valides| E[Refus faute de destinataire CLI vérifié]
    B -->|Historique seul| E
    B -->|Aucune correspondance| F[Contrôles CLI existants]
```

Le refus `blp-cli-destination-unverified` intervient même après restauration
des pièces. Vérifier l'attribution du destinataire avant toute nouvelle
décision. Ne pas supprimer les reçus ni réessayer automatiquement. Un original
isolé entraîne `blp-admission-recovery-required`. Un reçu seul exige
`preparation-original-intent-required` pour le tour exact. Le worker transmet
les codes sûrs à la clôture du tour. Une tentative déjà comptée reste estimée.
L'absence simultanée des deux pièces ne se distingue pas ici d'un tour ancien
sans correspondance. Cette limite exige une référence indépendante.

Recette prévue dans `blp-preparation-worker-gate`, avec fournisseur inerte,
retrait du titulaire, pièces manquantes, restauration et nouvel événement.
La projection des erreurs de l'auxiliaire relève de `preparation-calls-rust`.
Ces cas ne prouvent ni l'exécution réelle ni une autorisation positive CLI.

### Refus de la coexistence des noms de tour

Le producteur legacy dérive les deux noms à partir de la même intention
validée. Dans la transaction main immédiate, toute présence du nom BF25
refuse avec `preparation-event-conflict` avant lecture de rejeu, capture ou
réservation. Le nom historique seul conserve le traitement existant.
La vérification de présence ne suffit pas à autoriser une transition ou
un rejeu Native 4. Le test nommé de coexistence utilise une ligne SQL
synthétique dans une fixture isolée et vérifie la réservation historique.

### Témoin local de publication des admissions

Une admission fraîche conserve un engagement minimal dans les preuves du registre
Trust après la publication du compagnon et avant le reçu. Les décisions de
confidentialité, révisions et droits sont identiques; aucune réservation SQL ni
émission. L’événement `blp-admission-publication-v1` lie la référence opaque
de l’admission et l’empreinte des octets du reçu. Le rejeu d’une admission
antérieure sans événement garde le comportement historique. Si le reçu et son
compagnon disparaissent alors que l’événement demeure, une nouvelle admission
identique refuse `blp-admission-recovery-required`. Le consommateur de reçu
vérifie l’empreinte et exige le compagnon lorsque l’événement est présent.
Les erreurs de publication conservent leur état connu ou incertain.
Cette garde locale ne démontre ni l’indépendance hors restauration du registre,
ni la détection de la disparition des deux pièces par tout lecteur ou émetteur.
Le raccord au checkpoint extérieur et à Native 4 reste ouvert.

Le témoin local inclut aussi une empreinte de la préparation, du fournisseur
et de la référence de requête effectivement capturée. Le lecteur et le dernier
contrôle transport consultent les engagements du journal validé avant la voie
historique. La disparition du reçu correspondant entraîne
`blp-admission-recovery-required`, même si les noms producteurs sont tous
absents. Le digest public ne publie pas les valeurs originales. Une pièce
corrompue refuse; un Root historique sans événement pertinent conserve son
traitement existant. Ce contrôle ne prouve toujours pas un checkpoint
indépendant du Root restauré.

Le producteur legacy public refuse une intention interne v2 et une enveloppe
v2 dépourvue de liaison indépendante avant rejeu ou réservation. Le test
`legacy_send_refuses_unbound_v2_before_replay_or_reservation` couvre la ligne
existante et un événement neuf. Le contrat interne de la liaison v2 conserve
une intention v1; son activation requiert un reçu v2 vérifié sous garde.

Le constructeur privé candidat `native4_bytes` forme les octets v4 à partir
des entrées réellement capturées et de la liaison de reçu déjà vérifiée par
son appelant. Il réassemble la provenance v2, conserve les sous-documents
bruts canoniques et refuse avant de retourner les octets si le lecteur ne
confirme pas le témoin. Il ne publie ni reçu ni tour SQL. La vérification
encode→lecture et les substitutions du témoin sont couvertes dans
`preparation-native4`. La garde et le raccord SQL restent à établir.

Le vrai producteur `capture_in_tx` remet désormais au consommateur interne
les métadonnées et les entrées empruntées qui ont servi à assembler le texte,
dans la même transaction. Le chemin v1 conserve sa représentation et ses
contrôles. Le callback ne possède ni les droits ni le reçu v2 par lui-même.
Cette préparation conserve les entrées exactes pour raccorder Native 4 sans
reconstruction historique; aucun tour v4 SQL ni attribution nouvelle.

Le comparateur historique prépare une projection privée au format interne
version 1, associant la racine observée, le projet, la préparation, le lecteur
authentifié, les révisions, tout le dossier de politiques, les correspondances
et les groupes exacts déjà vérifiés. Les correspondances sont ordonnées
par leurs octets; les groupes gardent leur ordre vérifié. La sortie ne traverse
les limites du comparateur que si le rollback, le verrou et la nouvelle
observation de racine réussissent. La comparaison de relecture exige les
mêmes octets. Cette projection locale attend encore un écrivain autorisé et
une conservation indépendante; aucune signature, publication ou migration SQL.

Le lecteur candidat `verify_historical_stored` exige en plus un fichier
encadré relu depuis le répertoire Root retenu, sous les mêmes gardes Trust
et SQL. Le nom technique est adressé sur les octets de la projection;
la comparaison exacte constitue le contrôle, sans nouveau domaine BF25.
Une absence refuse et ne recrée rien. Le banc seul publie, altère et
restaure la pièce pour vérifier le refus et la reprise; aucun écrivain
opérationnel ni autorité de conservation indépendante ne sont établis.

Le parcours `blp-preparation-admit` reconnaît la requête v2 sous les mêmes
gardes actuelles. Il conserve son intention interne v1 en JSON brut, dérive
la liaison et les clés BF25 pour la capture réelle, puis projette les
attributions depuis le dossier Trust validé. Le reçu candidat est
construit dans la transaction de lecture annulée. Tant que la publication
indépendante manque, le parcours refuse `blp-admission-v2-custody-required`
avant tout reçu, événement, tour ou réservation. Les versions historiques
conservent leur chemin. Le test du producteur couvre accès refusé, candidat
refusé et absence de mutation.

Le compagnon privé v2 retient la requête brute exacte et le reçu canonique
avec les primitives encadrées et create-only existantes. Le candidat refuse
un contenu différent, interdit de recréer un compagnon si le reçu existe
et vérifie les références de requête et de politique. Le lecteur v2
requiert les deux pièces sous le Root retenu. Seul le banc exerce ce
stockage; le parcours public refuse toujours la publication v2 avec HTTP
409, les droits insuffisants avec HTTP 403. La garde de publication et le
checkpoint indépendant restent ouverts.

Le producteur candidat contrôle maintenant la reconstruction du témoin
privé à partir des entrées exactes d assemblage et des champs immuables de
la vraie ligne proposée. La projection publique PreparationTurn ne sert
pas de source de prompt. Le témoin initial ne couvre pas les évolutions
worker ultérieures. Toute substitution de ligne ou d entrée refuse. Le
refus typé AccessDenied de la classification v2 emprunte le même HTTP 403
que le refus v1; les autres causes techniques restent distinctes.

Le compagnon privé candidat emploie la version 3 de son format local pour conserver également le témoin du producteur initial. La relecture compare la ligne réelle et les octets Native4 à la reconstruction depuis ce témoin. Une substitution du nonce, une ligne étrangère ou une pièce absente refuse sans reconstitution opportuniste. Le vérificateur de checkpoint exige les deux signatures hybrides, les références fournies indépendamment et un événement unique inclus dans le préfixe retenu. Un événement ultérieur même signé ne suffit pas. Ces primitives de recette ne créent aucune autorité de conservation externe et ne publient aucun reçu.

Le consommateur send HTTP/CLI reconnaît désormais une enveloppe v2 canonique, conserve la validation stricte de son intention et impose une identité locale courante sous les gardes Egress et Trust. Sans conservation indépendante du reçu, il refuse en 409 (ou refus d’identité en 403) avant toute consultation de pièce, réservation SQL ou lancement. La correspondance du chemin positif reste à raccorder.

Le témoin initial reconstruit désormais les octets du prompt, les champs immuables de la ligne proposée et Native 4 sans nouvel identifiant ni nouvelle capture. Le producteur public compare cette reconstruction et la ligne réelle au même reçu avant de rendre son refus de publication. La provenance du témoin conservé reste une précondition du futur consommateur.

La reconstruction du reçu relie le témoin conservé aux tranches actuelles du dossier de politique protégé et recalcule la classification. Le producteur compare les octets entiers du reçu reconstruit au reçu issu de sa capture initiale. La vérification ne publie rien et ne confère pas de confiance au témoin local sans preuve de conservation.
