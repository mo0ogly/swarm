# Paquet de définition signé (v1)

[English](../en/DEFINITION-PACKAGE.md)

## Portée et statut

Un paquet de définition transporte **un plan de mission validé** d'un Root de
définition vers un Root d'exécution. Cette page décrit le contrat de données et
de signature livré dans `swarm-engine` (`definition_package.rs`).

**Livré dans la bibliothèque du moteur, testé :** l'enveloppe, sa signature et
ses refus ; la construction du corps depuis une préparation dont le plan est
prêt ; l'import dans un autre Root.
le réglage Admin de la clé publique épinglée et l'import qui le lit.
**Non livré :** garde de la clé privée, commande CLI, routes HTTP, écran de dépôt, refus
d'un paquet retiré, conversion et libération automatiques.
Aucun parcours public n'appelle encore ces fonctions : elles ne sont
utilisables que depuis du code Rust.

**Signature hybride obligatoire.** Tout paquet porte deux signatures des mêmes
octets, Ed25519 et ML-DSA-65 (FIPS 204), et les deux doivent être valides. Il
n'existe aucun moyen de signer ou d'ouvrir un paquet avec un seul algorithme.

Un paquet ouvert avec succès établit seulement que ces octets exacts ont été
signés par la clé de publication épinglée et que l'enveloppe est comprise par
ce moteur. Il ne transporte aucun droit : il n'authentifie aucun opérateur,
n'adopte aucun plan, ne crée aucun Work, ne libère aucune tâche et ne lance
aucun fournisseur.

## Vue d'ensemble

```mermaid
flowchart LR
  subgraph DEF[Root de définition]
    P[Préparation : besoin, brief, plan] --> V[Plan validé]
    V --> B[Corps du paquet]
    K[Clé privée de publication, hors Root] --> S[Signature]
    B --> S
  end
  S --> F[(Paquet signé)]
  subgraph EXE[Root d'exécution]
    A[Réglage Admin : clé publique épinglée] --> O[Ouverture et vérifications]
    F --> O
    O --> M[Méthode identique]
    M --> R[Rejeu des commandes publiques]
    R --> PR[Plan prêt]
    PR -. commandes explicites existantes .-> C[Conversion puis libération]
  end
```

## Contenu

| Champ | Sens |
| --- | --- |
| `body.brief`, `body.brief_sha256` | Texte exact du brief adopté et son empreinte |
| `body.format_version` | Format du paquet ; seule la valeur 1 est lue ou écrite |
| `body.method` | Méthode de préparation sous laquelle le plan a été validé |
| `body.method_sha256` | Empreinte des sources de la méthode vue par le Root de définition |
| `body.min_settings_schema` | Schéma de réglages minimal du moteur d'exécution |
| `body.need` | Texte exact du besoin, vide s'il n'y en a pas |
| `body.origin` | Root de définition, préparation, révision, instant d'approbation ; information d'audit, jamais une autorisation |
| `body.plan` | Texte exact du plan validé, jamais normalisé |
| `body.plan_sha256` | SHA-256 hexadécimal du plan ; même empreinte que celle enregistrée à la conversion et vérifiée à la libération |
| `body.title` | Titre de la préparation |
| `algorithm` | `ed25519+ml-dsa-65` ; toute autre valeur refuse |
| `key_id` | SHA-256 de la clé publique hybride, base64 URL sans remplissage |
| `signature_ed25519` | Signature Ed25519 (64 octets) du corps précédé d'un séparateur de domaine |
| `signature_ml_dsa` | Signature ML-DSA-65 (3309 octets) des mêmes octets, variante déterministe, contexte vide |

La forme d'échange est l'encodage JSON compact à clés triées. Toute autre
représentation des mêmes valeurs est refusée.

## Vérifications à l'ouverture

Dans cet ordre, avec arrêt au premier échec et sans résultat partiel :

| Contrôle | Code de refus |
| --- | --- |
| Taille au-delà de la borne fournie par l'appelant | `definition-package-size` |
| JSON invalide, champ inconnu, doublon, manquant (dont une signature absente), contenu en trop, forme non canonique | `definition-package-encoding` |
| Algorithme autre que `ed25519+ml-dsa-65` | `definition-package-algorithm-unsupported` |
| Format différent de 1 | `definition-package-format-unsupported` |
| Clé déclarée différente de la clé épinglée | `definition-package-key-not-pinned` |
| L'une des deux signatures mal formée ou fausse | `definition-package-signature-invalid` |
| Champ vide, révision ou schéma non positif | `definition-package-field-invalid` |
| Empreinte différente du plan ou du brief | `definition-package-plan-hash-mismatch` |
| Schéma du moteur inférieur au minimum du paquet | `definition-package-engine-too-old` |

La signature refuse les mêmes défauts de forme, de champ et d'empreinte avant
de signer. La borne de taille et le schéma du moteur sont fournis par
l'appelant : le module ne contient aucune valeur par défaut.

## Publication depuis une préparation

`definition_body_from_preparation` construit le corps à partir d'une
préparation lue. Elle exige un plan prêt, un verdict dont les trois empreintes
égalent la méthode, le brief adopté et le plan courants, et des empreintes de
documents cohérentes ; sinon `definition-package-preparation-not-ready`.

Cette fonction n'applique aucun contrôle de confidentialité : l'appelant doit
avoir obtenu la préparation par une lecture autorisée (`preparation_show` sous
son verdict de lecteur). Le paquet sort les textes du besoin, du brief et du
plan hors du Root ; un fichier de paquet n'est plus sous le contrôle
Bell-LaPadula du moteur. Aucune commande publique ne l'expose tant que ce point
n'est pas arbitré.

## Import dans un Root d'exécution

`RootStore::import_definition_package` :

1. ouvre le paquet (tous les refus ci-dessus, avant toute lecture du Root) ;
2. exige que la méthode soit disponible dans ce Root avec la même empreinte,
   sinon `definition-package-method-mismatch`, sans rien écrire ;
3. rejoue cinq commandes publiques existantes : `create`, `save` du brief,
   `adopt-brief`, `save` du plan, `validate-plan`. Les politiques d'édition et
   de plan, les contrôles de révision et les reçus de ce Root s'appliquent.

Les identifiants d'événement dérivent de l'empreinte du paquet : réimporter les
mêmes octets rejoue les reçus et rend la même préparation, sans nouvelle ligne.
Ce n'est pas un refus : un second import est sans effet.

La séquence n'est pas une transaction unique. Si une commande échoue, par
exemple parce que la politique de plan de ce Root refuse le plan, les commandes
précédentes restent enregistrées comme une préparation en brouillon sans
verdict ; l'erreur nomme l'étape et conserve la cause d'origine.

Le résultat est un plan prêt, rien de plus : aucun Work lié, aucune mission
créée ni libérée, aucune équipe configurée, aucun fournisseur appelé. La
conversion et la libération restent les commandes explicites existantes.

## Clé épinglée dans les réglages

Le réglage `definition_publication_public_key` (schéma de réglages 54, libellé
« Déploiement — clé publique de publication des définitions ») nomme la seule
clé publique hybride dont ce Root accepte les paquets : la clé Ed25519 de
32 octets suivie de la clé ML-DSA-65 de 1952 octets, en base64url sans
remplissage. Une clé Ed25519 seule est refusée. Il s'enregistre par le journal des
réglages et apparaît dans l'Admin par le catalogue. Sa valeur d'installation est
vide : aucune clé n'est épinglée et tout import est refusé.

`RootStore::import_pinned_definition_package` lit ce réglage au début de
l'appel. Absent ou vide : `definition-package-key-not-configured`, avant tout
décodage du paquet. Valeur enregistrée invalide :
`settings-definition-publication-key-invalid`. Il n'existe ni clé de repli ni
clé en argument. Retirer la clé refuse à nouveau tous les paquets, y compris
ceux déjà importés.

Une clé épinglée ne donne aucun droit : sans les deux clés privées
correspondantes aucun paquet ne peut être signé.

## Signature hybride post-quantique

Décision du 8 décembre 2026 : Swarm ne signe pas ses paquets avec un algorithme
classique seul. La clé de publication (`DefinitionSigningKey`) est une paire
hybride dérivée de deux graines de 32 octets indépendantes ; sa partie publique
(`DefinitionVerifyingKey`) fait 1984 octets.

La partie ML-DSA utilise la bibliothèque `ml-dsa` 0.1.2 du projet RustCrypto,
en Rust pur. **Sa documentation indique qu'elle n'a jamais été auditée de façon
indépendante.** L'exigence simultanée de la signature Ed25519 borne ce risque :
un défaut de la bibliothèque post-quantique seule ne permet pas de forger un
paquet. Inversement, une rupture d'Ed25519 seule ne le permet pas non plus.

Limites : cette règle hybride ne couvre que les paquets de définition. Les
autres signatures du moteur (assertions de l'autorité, journal d'enrôlement,
preuves publiques de confiance) et les connexions TLS restent sur des
algorithmes classiques à cette date.

## Compatibilité avec l'évolution du moteur

Le format du paquet est distinct des schémas internes. Un moteur d'exécution
n'ouvre pas un paquet qui exige un schéma de réglages plus récent que le sien :
mettre à jour l'exécution avant la définition.

## Limites

La garde des clés privées n'est pas réalisée : l'appelant de la signature
fournit les deux graines. Rien ne refuse un paquet retiré après
publication. L'origine déclarée n'est pas vérifiée au-delà de la signature.
Les essais portent sur deux Roots de fixture d'un même poste ; aucun essai sur
deux machines, sous charge, ou avec des documents classifiés.

## Rejouer les tests

```bash
cargo test --manifest-path rust/Cargo.toml --offline --locked -p swarm-engine --lib definition_package
cargo test --manifest-path rust/Cargo.toml --offline --locked -p swarm-engine --test definition_package
```
