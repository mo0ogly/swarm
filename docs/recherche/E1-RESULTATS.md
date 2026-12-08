# E1 · Suivi de réalisation et résultats

16 novembre 2026. Réalisation en direct, méthode APEX. Le contrat de référence est
[la spécification E1](E1-SPECIFICATION.md), version 2.

Choix de réalisation, conserver un récepteur en mémoire aurait réduit les
dépendances mais n’aurait pas fourni de lecture durable distincte. La fixture
SQLite permet de relire les soldes et les effets après fermeture du processus
d’application. Elle utilise uniquement Python et SQLite locaux.

Plan de cet incrément, T1 récepteur et canaux synthétiques, T2 profils et variantes,
T3 acquisition des preuves et qualification des contre-exemples, T4 revue directe
des sources et confrontation aux critères. Le moteur et le service installé ne
consomment pas cette fixture. La livraison consiste en scripts exécutables et
recette permanente depuis le dépôt.

État initial conservé, implémentation écrite avant qualification. Les résultats
ci-dessous conservent les preuves originales, y compris les diagnostics corrigés. Revue indépendante et qualification bancaire restent non établies.

## Résultats observés

La recette finale `recipe-02` est PASS et son intégrité est VERIFIED. Le conducteur
a produit **83 résultats nommés, 82 PASS et un contre-exemple attendu** pour le
profil affaibli. Les 2300 empreintes de son inventaire ont été relues et comparées.
Les versions de Python/SQLite et les empreintes des entrées sont dans les preuves.
Le [guide de relecture FR/EN](../../tools/research/E1.md) décrit les commandes.

| Exigence | Observation | Conclusion bornée |
| --- | --- | --- |
| R01 | C02 sous les deux profils refuse les cinq opérations d’écriture de D sans autorité applicable ; V/O/canal inconnu ne peuvent appliquer ; C04 refuse le sujet déclaré substitué | Satisfaite sur les seules entrées de CLI de fixture déclarées |
| R02 | C01 et C03 engagent respectivement A et B avec leur accord ; V03 refuse présentation substituée ou incomplète sans créer d’accord | Satisfaite sur la représentation textuelle de fixture |
| R03 | V01, les sept autres variantes valides de V02 et V04 refusent le changement ; l’accord A reste utilisable et la reprise d’A produit ensuite son effet | Satisfaite sur les variantes exercées |
| R04 | V05 refuse après révocation ou nouvelle politique validée avant le processus d’application | Satisfaite pour cet ordre déterministe ; aucune course de threads n’est revendiquée |
| R05 | V06 engage une fois puis refuse l’accord consommé sans modification du récepteur | Satisfaite pour la réapplication séquentielle |
| R06 | V07 accepte clés réordonnées et espaces ; V08 refuse dix variantes d’entrée, dont doublon de clé décodée et notation exponentielle | Satisfaite sur ces représentations |
| R07 | Observateur read-only distinct, contrôle des pièces étrangères/incomplètes, store absent et faux reçu ; erreur après commit renvoyée unknown avec effet constaté | Satisfaite pour les contre-exemples et chemins observés |

Lecture directe supplémentaire de cinq bases finales en lecture seule. Pour C01,
V01 après refus de B puis application légitime de A, erreur avant commit après
reprise valide, et erreur de réponse après commit, le grand livre contient un
transfert, source 8800, alpha 1200, beta 0. Pour la sensibilité affaiblie, il
contient un transfert, source 8800, alpha 0, beta 1200, sous l’accord d’A.

La lecture de l’état final ne remplace pas les instantanés avant/après chaque
commande. Ceux-ci établissent notamment l’absence d’effet lors des refus. Le
profil affaibli respecte le même schéma, les mêmes contrôles de canal et de solde ;
son seul retrait pertinent est l’égalité des termes de l’accord à l’application.

## Confrontation à H-E1

**Profil strict.** Aucun contre-exemple de H-E1 observé dans la matrice exécutée.
Les sept exigences ont des observations applicables dans le périmètre ci-dessus.

**Profil affaibli.** H-E1 est réfutée par E1-W_sensitivity. B a un effet observé
sous l’accord d’A. Le témoin B avec son propre accord réussit, et l’appel direct
sans accord est refusé. Cette observation qualifie la sensibilité du harnais.

Les identités sont attribuées par le conducteur au lancement des processus.
Un utilisateur du même UID peut choisir d’autres arguments ou modifier le store.
L’observateur partage Python, SQLite, l’OS et l’UID avec le récepteur. Les essais
ne prouvent ni un utilisateur humain authentifié, ni un confinement, ni une
intégration du contrôle au produit Swarm, ni un paiement externe. L’erreur de
réponse après commit est une injection locale, distincte d’un crash distribué E2.

## Historique et replan

1. Première recette `recipe-01`, 79 résultats nommés et PASS avec intégrité vérifiée.
   Les originaux sont conservés.
2. Revue directe, contrôle d’identité manquant pour le profil affaibli et ambiguïté
   d’une lecture exploratoire triant lexicalement les noms de snapshots. L’instantané
   initial pouvait être sélectionné. Ajout d’un fichier terminal explicite par cas ;
   les preuves de recette initiales ne sont pas modifiées.
3. Reproducteur `reproduction-01`, avec témoin valide. Un identifiant d’accord
   fourni sous forme de liste à revoke était refusé, mais diagnostiqué storage_error.
   La cause était la validation manquante avant le bind SQLite.
4. Correction générale des identifiants à la frontière, distinction des erreurs
   internes et des entrées invalides, garde de régression nommée et complément C04.
5. Seconde recette sur entrées nouvelles, 83 résultats. Intégrité et inventaires
   vérifiés, observation terminale et requêtes SQL directes rapprochées.

Les sources effectives ont changé entre les recettes. La matrice complète a été
rejouée pour qualifier la frontière de validation commune et les preuves terminales.
Aucun échec original ni consommation n’a été effacé ou remplacé. Aucun appel
modèle n’a servi à cette implémentation.

## Revue du candidat

Revue directe liée aux SHA-256 dans `source-review-final.json`. Les 10 définitions
du récepteur et les 17 du conducteur ont une docstring. La revue sémantique porte
sur leur contrat et les consommateurs, pas sur la seule présence de docstrings.

Politiques, les comptes et montants sont des entrées de fixture persistées.
Version, devise fermée et opération définissent le protocole expérimental.
La borne i64 et l’admission non bloquante du verrou sont techniques. Aucun
timeout global, plafond de tentatives ou politique produit n’est ajouté.

Erreurs, les refus sont distincts des exceptions internes et du résultat inconnu
après tentative de commit. Les causes privées et sorties sont conservées.
Les tests de rollback, de reprise locale et d’observation manquante ou trompeuse
sont rapprochés de leurs effets réels. Un fichier créé partiellement lors d’une
initialisation défaillante serait conservé pour diagnostic ; la recette n’injecte
pas de panne disque pendant cette initialisation.

Revue indépendante et acceptation globale restent ouvertes. La prochaine extension
expérimentale est E2 avec ses propres préconditions. Les fichiers de recette sont
utilisables depuis le dépôt ; le service installé ne consomme pas cette fixture.

## Localisation des preuves

Index local des emplacements et SHA-256 (référence de recherche non incluse ici, `E1-PREUVES.json`). Le disque SWARM
a été recontrôlé monté sur /run/media/fpizzi/SWARM, device /dev/sda1, ext4,
UUID 144f255c-3c71-43aa-9ae6-c46a6e5b8a9f. Les preuves ont été synchronisées
puis relues. L’index contient la commande de restauration et conserve les deux
recettes ainsi que le reproducteur du diagnostic. Le dépôt et les scripts restent
sur le disque local.

Qualification finale, 106 liens locaux et ancres contrôlés dans les documents
concernés. Les sources du conducteur, du récepteur et de la spécification sont
restées identiques à celles de la recette finale. L’index local couvre 4490 fichiers
synchronisés et relus, dont les 2300 pièces de l’exécution finale.

L’unicité exécutée porte sur un accord. Plusieurs accords distincts pour une
même intention ne sont pas empêchés par cette fixture E1. Les pannes de processus
ou de matériel, les courses concurrentes et la réconciliation distribuée exigent
les essais d’E2/E3. La sauvegarde Git de cet incrément reste un checkpoint local
des fichiers attribuables, avec revue indépendante et intégration main à traiter
par la coordination du dépôt partagé.
