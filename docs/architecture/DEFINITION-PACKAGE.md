# Paquet de définition signé (v1)

[English](../en/DEFINITION-PACKAGE.md)

## Portée et statut

Un paquet de définition transporte **un plan de mission validé** d'un Root de
définition vers un Root d'exécution. Cette page décrit le contrat de données et
de signature livré dans `swarm-engine` (`definition_package.rs`).

**Livré : l'enveloppe, sa signature et ses refus, testés unitairement.**
**Non livré :** publication depuis une préparation, import dans un Root,
vérification des exigences, refus de rejeu, section Admin, CLI et routes HTTP.
Aucun parcours public n'utilise encore ce module.

Un paquet ouvert avec succès établit seulement que ces octets exacts ont été
signés par la clé de publication épinglée et que l'enveloppe est comprise par
ce moteur. Il ne transporte aucun droit : il n'authentifie aucun opérateur,
n'adopte aucun plan, ne crée aucun Work, ne libère aucune tâche et ne lance
aucun fournisseur.

## Contenu

| Champ | Sens |
| --- | --- |
| `body.format_version` | Format du paquet ; seule la valeur 1 est lue ou écrite |
| `body.method` | Méthode de préparation sous laquelle le plan a été validé |
| `body.min_settings_schema` | Schéma de réglages minimal du moteur d'exécution |
| `body.origin` | Root de définition, préparation, révision, instant d'approbation ; information d'audit, jamais une autorisation |
| `body.plan` | Texte exact du plan validé, jamais normalisé |
| `body.plan_sha256` | SHA-256 hexadécimal du plan ; même empreinte que celle enregistrée à la conversion et vérifiée à la libération |
| `key_id` | SHA-256 de la clé publique, base64 URL sans remplissage |
| `signature` | Signature Ed25519 du corps, précédé d'un séparateur de domaine |

La forme d'échange est l'encodage JSON compact à clés triées. Toute autre
représentation des mêmes valeurs est refusée.

## Vérifications à l'ouverture

Dans cet ordre, avec arrêt au premier échec et sans résultat partiel :

| Contrôle | Code de refus |
| --- | --- |
| Taille au-delà de la borne fournie par l'appelant | `definition-package-size` |
| JSON invalide, champ inconnu, doublon, manquant, contenu en trop, forme non canonique | `definition-package-encoding` |
| Format différent de 1 | `definition-package-format-unsupported` |
| Clé déclarée différente de la clé épinglée | `definition-package-key-not-pinned` |
| Signature absente, mal formée ou fausse ; clé faible | `definition-package-signature-invalid` |
| Champ vide, révision ou schéma non positif | `definition-package-field-invalid` |
| Empreinte différente du plan | `definition-package-plan-hash-mismatch` |
| Schéma du moteur inférieur au minimum du paquet | `definition-package-engine-too-old` |

La signature refuse les mêmes défauts de forme, de champ et d'empreinte avant
de signer. La borne de taille et le schéma du moteur sont fournis par
l'appelant : le module ne contient aucune valeur par défaut.

## Compatibilité avec l'évolution du moteur

Le format du paquet est distinct des schémas internes. Un moteur d'exécution
n'ouvre pas un paquet qui exige un schéma de réglages plus récent que le sien :
mettre à jour l'exécution avant la définition.

## Limites

Le module ne lit ni Root, ni horloge, ni politique. La garde de la clé privée,
l'épinglage de la clé publique, la validation du plan sous la politique du Root
d'exécution, le refus d'un paquet déjà importé ou retiré et la conversion
restent à réaliser dans l'étape d'import.

## Rejouer les tests

```bash
cargo test --manifest-path rust/Cargo.toml --offline --locked -p swarm-engine --lib definition_package
```
