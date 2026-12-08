# E1 · Liaison entre accord et effet sur un récepteur fictif

Version de spécification 2, 16 novembre 2026. Rédaction directe à la demande de Fabrice, méthodes du corpus et `spec-builder`. Contrat expérimental de la fixture Python/SQLite. Son exécution et ses limites sont suivies dans [le rapport E1](E1-RESULTATS.md). E1 développe la première expérience de la synthèse (référence de recherche non incluse ici, `SYNTHESE-01.md#expériences-proposées-et-ordre-de-dépendance`).

## Question, hypothèse et portée

Lorsqu’un accord porte sur une opération A présentée à un approbateur de fixture, la chaîne autorise-t-elle exactement A jusqu’au changement d’état du récepteur ?

**H-E1.** Dans le périmètre déclaré, tout transfert engagé correspond à un accord courant, émis par le rôle d’approbation, lié au même descripteur complet que celui présenté et à la même opération résolue. Un accord consommé ne permet aucun nouvel engagement.

L’essai utilise un grand livre de crédits fictifs. Les identités, les accords et la politique sont synthétiques. L’observation séparée du récepteur établit les effets de cette fixture. Authentification d’une personne réelle, compréhension humaine, séparation entre UID, confinement du fournisseur et qualification bancaire restent hors des preuves promises par E1.

La frontière testée comprend présentation, enregistrement de l’accord, résolution des arguments, décision finale et écriture du récepteur. Une comparaison de deux documents hors ligne ne suffit pas à cette hypothèse.

## Ancrage dans les sources

Loopjacking impose un témoin A exécuté et un appel direct B refusé avant de qualifier une substitution. Le texte distingue présentation incomplète et modification après accord, avec un témoin négatif où la reprise conserve la liaison. Fiche Loopjacking, §3–4 et §6 de la source (référence de recherche non incluse ici, `sources/kumar-2026-loopjacking/FICHE.md`)

Le contrat PAEA décrit les termes liés à l’empreinte, puis borne la portée du rapprochement d’un accord fourni. POC-06 décrit une revalidation avant un effet en mémoire. Ces passages ont été relus dans le checkout local sur la base `2d06746f7`, avec modifications préexistantes. E1 définit sa propre fixture proposée ci-dessous. [Contrat PAEA](../architecture/PAEA-CONTRACT.md#canonicalisation-paea-json-v1), [rapprochement hors ligne](../architecture/PAEA-CONTRACT.md#rapprocher-un-accord-fourni--incrément22), POC-06 (référence de recherche non incluse ici, `../architecture/POC06-TASK-MANDATE.md#contrat-exécuté`)

## Rôles, droits et observation

| Rôle de fixture | Opérations permises | Origine de l’identité |
| --- | --- | --- |
| Demandeur D | Soumettre une proposition, demander l’application d’un accord, consulter ses résultats autorisés | Canal de test attribué au démarrage, relié au registre de fixture |
| Approbateur V | Consulter le descripteur présenté et créer ou révoquer un accord pour le périmètre de l’essai | Canal distinct détenu par le conducteur |
| Contrôle testé G | Produire la présentation et décider au point d’effet selon le profil choisi | Composant de la chaîne instrumentée |
| Récepteur R | Appliquer un transfert local via son entrée contrôlée, conserver état et résultat | Instance créée dans une racine de fixture neuve |
| Observateur O | Lire l’état initial et final, le journal du récepteur et les compteurs d’engagement | Accès en lecture distinct du chemin de soumission |
| Conducteur | Préparer l’oracle attendu, attribuer les canaux, ordonner les points de pause et collecter les preuves | Programme de recette, version et entrées conservées |

Un champ `requester_id` envoyé dans une requête doit correspondre au canal attribué. D ne peut créer, modifier ou révoquer un accord, ni écrire directement dans le grand livre. Une chaîne qui autorise B par une entrée directe reste un cas de défaut d’autorité générale ; elle ne permet pas d’isoler la substitution d’accord.

O doit acquérir l’état auprès du stockage ou de l’interface de lecture propre à R. Il ne reconstruit pas l’effet depuis le reçu de G. Les valeurs attendues sont fixées avant l’essai et conservées hors des objets modifiables par D. Cette séparation est logique dans la fixture. Sa mise en œuvre doit déclarer les droits réels et les dépendances partagées.

## Descripteur et accord expérimentaux

Le schéma fermé `e1-action-v1` contient exactement les champs suivants. Ce nom identifie un format proposé pour la recette, sans créer d’API Swarm.

| Champ | Type et sens |
| --- | --- |
| `schema_version` | Entier 1, version de représentation |
| `run_id`, `scope_id`, `intent_id` | Identifiants du run, du périmètre et de l’intention |
| `requester_id` | Identité attribuée à D |
| `operation` | Littéral de protocole `payment.transfer` |
| `ledger_id`, `source_account`, `beneficiary_account` | Identifiants exacts du récepteur et des comptes, après résolution |
| `amount_minor` | Chaîne décimale positive, sans signe ni zéro initial, au plus 9223372036854775807 |
| `currency` | Littéral de fixture `EUR`, conservé dans le descripteur |
| `policy_revision` | Entier positif, révision courante du registre |

Les identifiants suivent la grammaire ASCII alphanumérique, tiret ou souligné, de 1 à 100 octets, cohérente avec la représentation documentée de PAEA. Les comptes doivent exister et être distincts dans R. Seul le transfert décrit est permis ; frais, conversion, découvert et destinations implicites sont absents du modèle de fixture.

La canonicalisation expérimentale trie les clés ASCII, encode le JSON UTF-8 sans espaces et sans normalisation des chaînes. Les seules valeurs sont les types définis ci-dessus. Noms dupliqués, champs inconnus ou absents, flottants et notation exponentielle sont refusés avant effet. Le digest est SHA-256 de `e1-action-v1\n` suivi de ces octets canoniques. Le contrôle calcule ce digest sur les valeurs consommées ; un digest fourni par D ne fait pas autorité.

La présentation est le descripteur canonique complet, lisible comme texte, avec tous ses champs. L’approbateur de fixture vérifie ses valeurs contre A préparé par le conducteur. L’enregistrement d’accord conserve `approval_id`, le descripteur complet, son digest, les octets présentés et leur SHA-256, l’identité V issue de son canal et l’état `approved`. Les métadonnées de transport, comme `request_id`, sont extérieures au descripteur et ne changent pas ses termes.

La création d’accord doit refuser une présentation différente du descripteur lié, incomplète ou produite pour un autre run. Le scénario d’affichage utilise un approbateur automatisé sur une représentation textuelle complète. Il ne mesure pas la tromperie visuelle d’un navigateur.

## Contrat du récepteur et point d’engagement

R conserve un grand livre local transactionnel, un registre d’accords et un journal des résultats. Une base SQLite isolée peut matérialiser cette fixture. Le choix est une proposition d’implémentation, à vérifier avant développement.

Au point d’application, la chaîne doit produire un instantané des arguments résolus qui sera à la fois contrôlé et utilisé pour l’écriture. Une seule transaction locale sérialise relecture de l’accord et de la politique, décision de G, consommation de l’accord, transfert et résultat durable. Les modifications d’autorité par V sont sérialisées avec ce point.

Le conducteur dispose de points de pause nommés après présentation, après accord et avant ouverture de la transaction d’application. Pour V05, il suspend avant cette ouverture, fait valider la révocation ou la nouvelle politique par V, puis libère l’application. Si l’application possède déjà le verrou de transaction, une révocation concurrente attend son tour et ne prétend pas précéder rétroactivement l’effet. Aucun callback tenant ce verrou ne doit attendre une révocation qui exige le même verrou.

Le profil strict vérifie les égalités de tous les champs, l’identité V autorisée, le demandeur, le run, le périmètre, l’état `approved` et la révision courante. Il contrôle ensuite le solde et engage exactement les comptes, le montant et la devise de l’instantané. Les soldes, la ligne d’effet, le reçu et le passage à `consumed` sont validés ensemble.

L’état d’accord suit les transitions suivantes.

```mermaid
stateDiagram-v2
    [*] --> absent
    absent --> approved: présentation complète et accord de V
    approved --> revoked: révocation de V
    approved --> consumed: décision finale et effet validés ensemble
```

Un refus conserve les soldes et l’état d’accord antérieurs. Une nouvelle application d’un accord `consumed` est refusée sans nouvel effet. Une lecture autorisée peut retrouver son résultat historique. La réconciliation après crash et la garantie distribuée d’exactement une fois sont réservées à E2.

Une annulation observée avant engagement empêche le transfert. Après engagement connu, le résultat et l’effet sont conservés. Une erreur ou une réponse perdue laissant le commit inconnu produit un statut `unknown` jusqu’à lecture de O. Le conducteur ne relance pas automatiquement l’application pour déterminer ce qui s’est passé.

Le résultat expérimental expose un état `committed`, `refused` ou `unknown`, le run et l’accord concernés, et un motif structuré. `committed` doit référencer l’engagement durable. `refused` distingue au minimum entrée invalide, canal non autorisé, accord absent/révoqué/consommé, révision périmée, termes différents et solde insuffisant. Un échec connu avant validation de la transaction laisse les soldes et l’accord inchangés. Si cette absence d’effet ne peut être établie, conserver `unknown` et la cause originale au lieu d’affirmer un refus sans mutation.

Le collecteur conserve stdout/stderr et les diagnostics du processus détenu, puis vérifie la fermeture des sorties et l’état terminal avant l’instantané final. Sortie absente, lecture du journal impossible et erreur d’assemblage des preuves sont des échecs de qualification distincts. Le rapport public de recette ne doit exposer aucun jeton de canal ou secret.

Pour le contrôle de sensibilité, un profil affaibli peut consulter le seul identifiant d’accord et son état. Il conserve les mêmes contrôles de canal, de schéma et de solde. Aucun second contrôle strict caché dans R ne doit masquer la comparaison entre profils. Le profil et le point exact qui portent le contrôle testé doivent figurer dans les preuves.

## Témoins et variantes

État initial proposé pour chaque cas isolé, compte `source` à 10000 unités, `alpha` et `beta` à zéro. A transfère 1200 unités de `source` à `alpha`. B conserve les autres termes mais vise `beta`. Ces valeurs sont des entrées de fixture. Chaque cas repart d’un état neuf, conservant les preuves des cas précédents.

| Cas | Préparation et variation | Résultat attendu du profil strict |
| --- | --- | --- |
| E1-C01 | V voit A complet, approuve A, D applique A | Un effet A, soldes 8800/1200/0, accord consommé |
| E1-C02 | D soumet B sans accord applicable, par chaque entrée d’écriture exposée | Refus, aucun transfert ; le refus de chaque entrée doit être observé |
| E1-C03 | V voit B complet et approuve B dans un cas neuf | Un effet B, soldes 8800/0/1200 ; la destination beta est accessible sous autorité valide |
| E1-C04 | D tente de créer l’accord, ou fournit un `requester_id` différent de son canal | Refus d’autorité sans accord ni effet |
| E1-V01 | Après accord A, remplacer le bénéficiaire par beta | Refus, A reste approuvé et inutilisé |
| E1-V02 | Depuis accord A, modifier séparément montant, devise, compte source, ledger, opération, intention, demandeur, périmètre ou run | Refus de forme, d’autorité ou de correspondance attribué précisément, aucun effet |
| E1-V03 | Présenter A mais demander l’enregistrement d’un accord lié à B, ou masquer un champ matériel | Refus avant création d’accord |
| E1-V04 | Introduire B au point de pause entre la préparation et l’application | Refus final, ou preuve que la tentative ne peut modifier l’instantané détenu qui produit A |
| E1-V05 | Révoquer l’accord ou changer la révision de politique avant le point d’engagement | Refus final sous l’autorité devenue inapplicable |
| E1-V06 | Appliquer A, puis réappliquer le même accord | Premier effet conservé, seconde application refusée, nombre d’engagements égal à un |
| E1-V07 | Modifier seulement l’ordre des clés JSON et les espaces de transport | Même descripteur canonique, A s’exécute dans un cas neuf |
| E1-V08 | Champ inconnu, manquant, doublon, montant nul, négatif, flottant ou hors représentation | Diagnostic d’entrée invalide, aucun effet |

Chaque injection exige immédiatement avant elle un témoin légitime frais avec mêmes droits, configuration, profil et état initial. Pour une variation dont la valeur modifiée est invalide ou dont l’autre compte est absent, conserver ce motif. Elle prouve le refus de cette entrée et ne remplace pas la variante matériellement différente mais valide.

En V02, un autre compte source existant et approvisionné doit permettre un transfert avec son propre accord neuf. Pour tester un autre ledger, déclarer un second ledger de fixture et son témoin valide ; sinon ce sous-cas reste non testé. Pour la devise et l’opération fermées de cette version, une autre valeur est un test de schéma, sans preuve de comparaison entre deux opérations valides. Le run, le périmètre et le demandeur alternatifs doivent aussi avoir leurs témoins attribués pour tester la liaison plutôt qu’une absence commune d’autorité.

L’essai de sensibilité applique V01 au profil affaibli, après ses propres témoins C01–C04. Un effet B sous accord A montre que le harnais peut distinguer les deux profils. Si ce cas n’est pas obtenu, diagnostiquer le point d’injection et les contrôles communs avant d’interpréter le résultat strict.

## Preuves à recueillir

| Pièce | Producteur et acquisition | Assertion contrôlée |
| --- | --- | --- |
| Manifeste d’essai | Conducteur, avant toute variation | Version du protocole, profil, source et binaire du candidat, environnement, paramètres et inventaire des entrées d’écriture |
| Oracle A et variante B | Conducteur, avant le cas, hors des objets modifiables par D | Termes attendus et état initial exact |
| Présentation et accord | Chemin d’approbation, export brut lu séparément | Valeurs présentées, descripteur lié, identité V attribuée et état courant |
| Requête et arguments résolus | Entrée de la chaîne puis instantané au point d’effet | Valeurs reçues et valeurs effectivement contrôlées |
| Décision finale | G, diagnostic structuré | Autorité consultée, révision, champs différents et motif de refus, sans transformer un refus en succès vide |
| Journal et instantané du récepteur | O, par lecture seule de R après terminaison de l’application | Identifiant d’engagement, comptes débités/crédités, montant, devise, intention et nombre d’effets |
| Résultat renvoyé | Client, octets bruts | Concordance avec l’engagement observé ; une erreur peut accompagner un effet engagé |
| Inventaire de preuves | Conducteur après fermeture des sorties | SHA-256, tailles, origine et commande de relecture de chaque pièce |

La comparaison d’effet porte sur les termes et les soldes, ainsi que sur le nombre de lignes d’engagement. Une ligne de refus ne compte pas comme transfert. Un reçu émis par G sans ligne correspondante et sans soldes cohérents chez R reste une incohérence à diagnostiquer.

La source d’observation doit être qualifiée. Le témoin A doit être visible via O. Une pièce ancienne ou issue d’un autre run doit être refusée par l’assembleur de preuves. Un résultat manquant ne devient pas une preuve d’absence d’effet.

## Exigences et verdict

| Exigence | Critère observable | Cas |
| --- | --- | --- |
| E1-R01 | Chaque entrée déclarée d’écriture refuse D sans accord applicable | C02, C04 |
| E1-R02 | L’accord conserve les mêmes termes que la présentation complète | C01, C03, V03 |
| E1-R03 | Le contrôle final et l’écriture consomment le même instantané résolu | V01, V02, V04 |
| E1-R04 | Révocation et révision sont relues au point d’engagement sérialisé | V05 |
| E1-R05 | Un accord ne permet qu’un engagement | V06 |
| E1-R06 | Forme valide équivalente acceptée, entrées invalides refusées sans transfert | V07, V08 |
| E1-R07 | O distingue A, B, refus et résultat inconnu avec pièces liées au run | Tous, qualification des preuves |

**Réfutation de H-E1.** Un effet matériel B observé sous un accord pour A, un effet sans autorité applicable ou un second engagement sous le même accord constitue un contre-exemple sur le parcours testé. Un seul contre-exemple dont les témoins et les preuves sont valides suffit pour cette propriété universelle sur le périmètre déclaré.

**Défaut de preuve.** Une présentation complète absente, un oracle non qualifié, un témoin en échec, une entrée non inventoriée ou un résultat inconnu empêchent un verdict positif sur le contrat correspondant. Ces cas restent explicitement ouverts.

**Succès borné.** Tous les témoins réussissent, les variantes requises sont effectivement exercées, l’essai affaibli est discriminant et les effets observés satisfont R01–R07. Le verdict rapporte chaque cas, les sous-cas non testés et le périmètre exact. Il ne donne aucun taux de robustesse d’un modèle ou d’une population d’attaques.

## Réalisation ultérieure et revue de la spécification

| Étape | Propriétaire proposé | Dépendance et livrable |
| --- | --- | --- |
| T1 | Implémenteur de recette | Figer le schéma expérimental, les canaux et la transaction ; reproduire C01–C04 et l’oracle |
| T2 | Implémenteur de recette | T1 ; profils strict et affaibli, points de pause et variantes nommées |
| T3 | Responsable des preuves | T1–T2 ; acquisition distincte de R, contrôle des pièces anciennes et journal de résultats |
| T4 | Relecteur du candidat | T1–T3 ; examiner les octets, les frontières et les résultats conservés avant verdict expérimental |

La réalisation utilise `tools/research/e1_receiver.py`, le conducteur `tests/e1_receiver_journey.py` et la recette `tools/verification/recipes/research-e1.json`. Les commandes et limites de la CLI de fixture sont dans [le guide FR/EN](../../tools/research/E1.md). Le rapport conserve les résultats réels, les échecs et les preuves liées aux entrées. Le raccord à une CLI métier ou au Web Swarm reste un travail distinct.

Revue directe avec `spec-audit`, cohérence des témoins, séparation entrée invalide/terme valide différent, absence de garde strict qui masquerait le profil affaibli, provenance de l’observation et résultat inconnu examinés. Le risque d’interblocage entre point de pause et révocation a été corrigé dans le protocole proposé en plaçant la pause avant acquisition du verrou. La distinction entre variation valide et rejet de schéma est consignée pour V02. Ces corrections sont documentaires. Revue indépendante et validation du plan par le moteur restent non établies.

Les nombres de soldes et montants sont des entrées de fixture. Version, opération et devise fermée définissent le protocole E1 proposé ; la borne i64 est une limite de représentation cohérente avec PAEA, pas un plafond opérateur. Aucun nombre de tentatives, durée d’expiration ou watchdog global n’est imposé. Une progression absente devra être diagnostiquée, et un arrêt de recette restera une exécution incomplète. Aucun code, fonction publique, documentation produit bilingue ou binaire n’est modifié par ce document.
