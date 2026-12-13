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
