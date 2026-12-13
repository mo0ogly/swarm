# Propositions de champs dans Swarm

État du code source. Le graphe utilise N0 pour un import manuel. Compilation et vérification navigateur en attente.
API nouvelle : web/field-proposals.js. Aucun raccord navigateur/HTTP dans N0.

Le consommateur fournit une liste explicite de champs descriptifs autorisés :
description libre ou choix descriptif parmi des valeurs attestées. N0 refuse
les autres types. Une déclaration de schéma n'établit aucun droit : le
consommateur doit exclure secrets, identifiants, preuves, permissions, budgets,
endpoints, consentements et décisions d'autorité. Ne pas découvrir cette liste
dans le DOM et ne pas envoyer automatiquement le snapshot à un fournisseur.

Chaque champ possède name, kind, labels.fr/en, choices et maxLength explicite.
maxLength=null signifie absence de cette contrainte locale ; sinon l'unité
est le code UTF-16 JavaScript. Cette contrainte ne remplace ni les limites en
octets ni la validation du moteur. La valeur vide est exactement '' :
un espace déjà saisi reste protégé contre l'écrasement.

Le snapshot comprend entity, revision opaque, generation entière sûre,
request unique et values pour tous les champs déclarés. Le consommateur
incrémente generation à chaque édition, même annulée, et à chaque changement
de schéma, sélection ou autorité. Il conserve les champs exclus hors du module,
mais leurs changements doivent également invalider cette génération.

createFieldProposalSession copie le schéma et le snapshot.
preview valide toute la réponse et la fraîcheur avant de retourner les valeurs
initiales/proposées et les informations manquantes. Les lignes occupées ne
sont pas applicables. Une réponse limitée aux informations manquantes est
affichable ; elle n'autorise aucun remplissage.

apply exige une sélection explicite, unique, de champs proposés et vides.
Il vérifie à nouveau l'intégralité du snapshot avant de retourner un nouveau
brouillon. Une erreur ne produit aucune application partielle. Le consommateur
doit appliquer ce résultat sans attente asynchrone intermédiaire, dans sa
transaction locale de formulaire, puis invalider la session. N0 ne manipule
aucun formulaire réel et ne soumet ni ne sauvegarde rien.

cancelFieldProposals retourne un état avec request=null. Le consommateur doit
adopter immédiatement cet état. Cette fonction pure ne révoque pas une ancienne
copie conservée par l'appelant et n'arrête pas le fournisseur. La reprise utilise
une nouvelle requête/session et la génération courante.

Les entrées sont des données JSON déjà décodées : schémas stricts, prototypes
ordinaires, sans accesseurs ni propriétés supplémentaires. Les doublons de
champs entre listes sont refusés ; des clés JSON dupliquées déjà effacées par
le parseur ne peuvent pas être détectées. Les Proxy hostiles et l'altération
des intrinsèques JavaScript sont hors contrat ; ce module n'est pas un sandbox.

Les exceptions portent seulement des codes fixes. fieldProposalMessage fournit
leurs textes FR/EN. Aucun contexte, secret, diagnostic fournisseur ou cause
native n'est journalisé. Les valeurs d'aperçu restent des données privées
locales : les afficher seulement dans une surface autorisée, comme texte.

Restent ouverts : schémas propres aux formulaires, génération réellement
raccordée, validation Rust, classification et autorité de divulgation,
routage/budgets, erreurs fournisseur, arrêt réel, rendu accessible FR/EN,
assets embarqués/servis, recettes exécutées et revue indépendante.
Une URL, un hash, un statut admin, destination_actor ou un credential HTTP
n'établit pas l'identité cryptographique du destinataire ni le droit d'émettre.

## Préparation native — aide contextuelle

Les boutons Besoin, Méthode, Documents et Conversation ouvrent l’aide locale
en français ou en anglais. Dans Documents et Conversation, si le formulaire
de dialogue est disponible, une action prépare une demande de brief dans un
message vide. Une saisie existante, même un espace, est conservée. Le texte
est fixe et modifiable. Aucun document n’est lu pour composer la question.
L’envoi reste explicite et suit les contrôles du dialogue existant. L’aide
ne soumet rien, ne sauvegarde rien et n’applique aucune réponse du modèle.
Le module N0 reste distinct. La recette de préparation prévoit le contrôle
du focus, du brouillon occupé et de l’absence de POST avant envoi.

### Moteur IA dans l’aide de préparation

Dans Documents ou Conversation IA, sur une préparation enregistrée, choisissez
un fournisseur, un modèle et un niveau dans la liste « Moteur IA ». Chaque
ligne représente un choix autorisé par les capacités chargées. Le modèle
dépend du niveau configuré. Le choix courant est repris quand il est disponible.
Fermer sans préparer conserve les réglages. Préparer la question met à jour
les réglages de la conversation et son brouillon vide, sans modifier Admin.
Seul l’envoi explicite utilise la voie habituelle et ses contrôles serveur.

Pendant une actualisation, après une erreur ou sans moteur admissible, vérifiez
la connexion et rouvrez l’aide. Une liste remplacée invalide le choix ouvert.
Le refus préserve le texte et les réglages. La recette rust_preparation_calls_ui
prévoit annulation, absence de choix, restitution du moteur depuis l’aide,
conservation du brouillon et absence d’envoi implicite.

Le scénario fr-etat retient une lecture de capacités avant d’ouvrir l’aide.
Le sélecteur et le bouton de préparation doivent rester désactivés à la
réception de la réponse. Rouvrir l’aide doit permettre un nouveau choix.
Ce cas ne simule pas un retrait de droit côté serveur.

## Graphe — ajouter ou modifier une tâche

Dans « Aide et suggestions pour la tâche », lisez les conseils puis, au besoin,
copiez la consigne générique. Le lien ouvre Préparation dans un onglet séparé,
sans recopier la mission. Choisissez une préparation dédiée, vérifiez les
documents et le moteur avant tout envoi. Le graphe ne lance pas d’appel IA
et ne peut pas attester l’origine du texte collé.

Collez par exemple `{"title":"Vérifier la facture","deliverable":"Rapport de vérification"}`.
Un seul de ces deux champs suffit. Refuser les clés répétées ou étrangères,
les valeurs vides et les sauts de ligne. L’aperçu affiche le texte littéral.
Cochez chaque valeur à insérer. Même un espace existant protège la saisie.
Seuls les champs vides choisis changent. Identifiant, critères et liens restent
manuels. Enregistrer ou ajouter au brouillon reste une action séparée.

Une édition, une fermeture de l’aide ou un envoi du formulaire invalide
l’aperçu. Vérifiez le contenu puis relancez l’aperçu. Si le graphe a été
remplacé, rouvrez la tâche après avoir préservé vos saisies. La révision
locale ne prouve aucun droit actuel. Le serveur contrôle toujours l’écriture.
Si le module ne charge pas, la saisie manuelle et les conseils restent disponibles.
La recette rust-graph-business couvre les refus, la reprise et la non-soumission
en création, ainsi que la protection du titre en édition. L’option de
prévisualisation du workspace ne qualifie pas les ressources embarquées.
