# Pilote Rust Q04 de brouillon de facture

[English](../en/Q04-INVOICE-DRAFT-PILOT.md)

Q04 part de la question Gemini sur le cas d’usage. La remise du 22 novembre
retient un brouillon de facture chez un destinataire de test. Le côté récepteur
est implémenté par `swarm_engine::invoice_draft_pilot::InvoiceDraftReceiver`.

L’hôte fournit le destinataire, sa classification, le mandat authentifié, le
domaine fixe attribué aux octets effectivement soumis et la politique courante.
Le récepteur lit un JSON aux champs fermés, applique le contrôle BLP du domaine
et compare ensuite l’identité de facture, le montant en unité mineure, la devise
et le destinataire au mandat avant d’ajouter un brouillon en mémoire. Les refus
sont typés et ne contiennent aucun détail de facture. Les essais relisent l’état
du récepteur avant et après l’appel, dont un refus de montant au même schéma et
un refus de label aux mêmes octets.

Le pilote reste en mémoire. L’hôte assure l’attribution, l’authentification,
la fraîcheur sous réservation et la protection des lectures du récepteur.
Le module n’effectue aucun paiement et ne fournit ni transport ni API opérateur.
La préparation PDF, la durabilité et la déduplication des nouvelles tentatives
sont hors périmètre. Aucun état de mission ni budget n’est consommé.

Vérification ciblée depuis la racine du dépôt, sous la politique d’admission
Cargo du checkout et sur un espace de preuves admis.

```sh
cargo test --locked --manifest-path rust/Cargo.toml -p swarm-engine --lib invoice_draft_pilot::tests -- --test-threads=1
```

## T1.10 · Transcription synthétique et restitution Wasmtime

`record_transcription` accepte les champs `Invoice`, `Currency` et
`Amount-cents`. Le pilote refuse une clé inconnue, répétée ou absente.
Il sérialise les termes en JSON et confie la validation du tampon d’octets
à l’hôte. Après ce contrôle, le même tampon arrive à `record`, qui applique
le mandat et la politique de confidentialité existants. Un refus préserve
les brouillons enregistrés.

Le format Rust `Debug` des termes n’affiche ni l’identifiant, ni le montant,
ni la devise. Le JSON utilisé pour valider et remettre le brouillon contient
toujours ces champs et doit rester dans le parcours protégé. Le pilote
n’émet aucun message console ou journal applicatif depuis ce type.

`record_with_diagnostics` consigne uniquement la catégorie du résultat. Le
témoin Rust vérifie qu’un brouillon admis est ajouté une fois si le journal
ou stderr échoue. Il vérifie qu’une politique périmée conserve le refus
typé et les brouillons déjà présents si les deux sorties échouent.

`record_transcription_with_diagnostics` applique ce même contrat au parcours
de transcription, y compris les refus du parseur et du validateur. Le journal
et la console autorisés reçoivent uniquement un code de résultat. Leurs erreurs
d’écriture et de vidage sont renvoyées séparément, sans rejouer la tentative.

La recette `tools/verification/recipes/biba-t110-invoice-wasmtime.json`
exige les chemins absolus de `pdftotext` et du validateur `candidate-submit-v1`
via `T110_PDFTOTEXT` et `T110_WASM_VALIDATOR`. Le lot met en œuvre une recette
de facture synthétique et un récepteur en mémoire. La provision du validateur,
l’extraction de documents réels et l’admission en exploitation restent à qualifier.

## T2.01 · États typés du candidat

Le chemin `record_transcription` porte la confidentialité et la validation
dans deux paramètres Rust distincts. Le domaine reste emprunté avec le tampon.
La transition de validation exige le succès du rappel de l’hôte sur ces
octets immuables. Le récepteur consomme les deux états puis revérifie le
mandat, le destinataire, la politique et sa révision. La recette vérifie
trois refus de compilation et rejoue le parcours de facture.

Le marqueur `RestitutionChecked` désigne la vérification des octets dans ce
pilote. Le niveau d’intégrité Biba, la classification et l’autorité continuent
de relever de leurs contrôles d’exécution. Le chemin brut `record` conserve
son contrat d’appelant de confiance. La couverture des autres entrées,
la désérialisation aux frontières et la qualification en exploitation restent
à établir.

## T2.02 · Autorité de projection en fixture

Le pilote isolé `projection_fixture` est compilé avec les tests ou la feature
`test-fixtures`. Pour attribuer une projection, l’autorité associe un domaine
source, un destinataire et une révision. Elle refuse un mandat créé par une
instance distincte, y compris si ses paramètres sont identiques. Elle revérifie
le domaine et la politique courante avant de produire `ReviewRequired`.
La sortie garde le marqueur d’intégrité de l’entrée. Le seul champ lisible
est la décision fermée.

La recette `tools/verification/recipes/biba-t202-projection-authority.json`
exerce ces conditions avec un témoin positif et les variantes de refus.
L’admission d’une autorité réelle, la projection métier et la liaison à
un destinataire d’exploitation restent à qualifier.

## T2.03 · Projection de la décision à seuils explicites

L’autorité de décision du pilote reçoit deux seuils ordonnés lors de sa
construction. La configuration doit définir trois intervalles de score.
Les seuils sont associés à la même instance que ses mandats. Le dossier
synthétique porte son score et son candidat typé. La projection consomme
le dossier et vérifie l’instance, le domaine, la révision, le destinataire
et la politique. Le résultat porte exactement une décision fermée.

La recette illustre des seuils de 30 et 70 sur des valeurs de 0 à 100.
Le contrôle refuse un score hors représentation, un ordre invalide et
un mandat provenant d’une autre instance. Les valeurs illustratives
demeurent des données du test. La politique de décision métier, l’attribution
du score et la transmission à un destinataire réel restent ouvertes.

## T2.04 · Destinataire typé du pilote

L’autorité émet une valeur qui porte la décision et emprunte l’instance
du destinataire et celle de l’autorité. Seul un dossier marqué vérifié
peut emprunter cette voie. Le récepteur à usage unique consomme la valeur et contrôle
l’identité des instances, la destination, la révision et la politique
au dernier usage avant d’ajouter la décision au registre en mémoire.

La recette distingue le routage de l’effet dans le registre. Elle montre
un ajout unique pour l’envoi nominal et l’absence d’ajout pour les
instances divergentes, la révision périmée ou la politique modifiée.
L’authentification réseau et l’effet d’un webhook restent à qualifier.

Le refus conserve sa cause de confidentialité typée pour les appelants Rust
de confiance. Le formatage générique, le journal et la console autorisés
affichent le même code `delivery-refused-in-fixture` pour tous les refus.
La consultation explicite de la cause reste réservée à l’appelant habilité.
Après un refus du récepteur direct, cet appelant peut appeler
`DeliveryRefusal::write_operator_diagnostics` pour écrire le code fixe dans
le journal et la console. Chaque erreur de sortie est restituée séparément.
Cette opération ne modifie ni le refus ni l’état du récepteur.

## T2.05 · Accusé public et relevé du pilote

Le récepteur distingue l’accusé public du diagnostic de l’hôte de
fixture. L’accusé est fermé et représente l’effet enregistré ou une
indisponibilité. Les deux valeurs occupent un octet. Les motifs de
refus détaillés restent dans le rapport de l’hôte.

Le lecteur du reçu accepte exactement un octet ASCII `0` ou `1`. Une forme
invalide produit `delivery-receipt-invalid`, sans reprendre les octets reçus
ni créer un relevé complet. Ce contrôle de format ne prouve pas l’identité
de l’émetteur.

Le relevé synthétique distingue une observation complète, une absence
durant une fenêtre déclarée et un relevé incomplet. La durée est fournie
par le témoin. Aucune attente supplémentaire ni garantie de délai ne
découle de cette représentation. Les distributions d’une interface
réelle restent à établir.

Après un décodage refusé, l’appelant habilité peut écrire le code fixe
`delivery-receipt-invalid` dans le journal et sur la console. L’écriture
n’inclut aucun octet reçu et ne produit aucun relevé de livraison. Les
erreurs des deux sorties restent distinctes.

## T2.06 · Rejeu et historique du pilote

Le pilote conserve le rapport d’une seule tentative en mémoire avant de
rendre l’accusé public. Le destinataire exact peut relire le même accusé
sous la politique courante sans réexécuter la réception. Le rapport
détaillé exige un mandat de l’instance d’autorité associée et la politique
courante. L’absence d’entrée et le refus de lecture donnent le même
résultat vide à l’appelant de fixture.

La persistance et la protection des diagnostics dans Trust, les
identifiants de tentative durables et les observables de l’interface
réelle restent à qualifier.

L’historique peut écrire le résultat déjà enregistré dans le journal et
sur la console autorisés. La même garde de mandat et de politique s’applique.
Une lecture refusée ou un historique vide ne produit aucune sortie. Les
erreurs des deux sorties restent distinctes. Les libellés de la session
fermée restent applicables à son journal.

## T2.07 · Clôture de la session en mémoire

La session active possède une seule sortie en attente. L’abandon consomme
la session et écarte cette sortie. L’exécution consomme aussi la session,
en conservant le reçu ou le refus dans l’historique. La session fermée
expose uniquement l’historique en lecture. Un récepteur ayant déjà
enregistré un effet est refusé pour ouvrir une nouvelle session.

La recette vérifie l’abandon avant effet, la relecture d’un effet enregistré
et le refus de réutiliser le récepteur. Les processus, files réseau et
sorties en vol d’un service restent à qualifier.

Un appelant autorisé à connaître le refus d’ouverture peut envoyer le code
`delivery-session-receiver-already-used` au journal et à la console. Le code
n’identifie pas le récepteur. Les erreurs des deux sorties restent distinctes
et l’émission n’ouvre pas de session.

## T2.08 · Cadence logique du pilote

La file du témoin attend au plus un accusé. L’hôte fournit l’origine,
la période et ses observations monotones. L’accusé devient éligible au
créneau strictement suivant. Un relevé tardif observe le dernier créneau
et compte les créneaux sautés. Un relevé répété ou régressif n’émet pas
de nouvel accusé. L’annulation retire exclusivement l’accusé en attente.

Le formatage générique du refus affiche uniquement `delivery-cadence-refused`.
Le journal et la console d’un opérateur habilité conservent le code propre à
la cause. Le formatage ne produit aucun accusé et ne change aucun créneau.

Les 500 ms sont une entrée de recette. Une cadence Tokio réelle, la gigue
et la distribution au récepteur restent des qualifications distinctes.
