# E2 · Réponses perdues et reprise après interruption

Version de spécification 1, 16 novembre 2026. Rédaction directe à la demande de
Fabrice, méthodes `spec-builder`, `replan` et revue directe `spec-audit`.
Protocole proposé, sans implémentation ni exécution d’E2.

## Question et hypothèses

Une action dont la réponse est perdue peut-elle être rapprochée de son effet
autoritaire, puis reprise sans doublon, omission définitive ou résurrection
d’autorité ?

- **H-E2a · unicité.** Pour une même intention métier K, au plus un transfert
  est engagé chez le récepteur, même après restauration du client, changement
  d’identifiant de requête ou nouvel accord.
- **H-E2b · vérité du résultat.** Un succès historique correspond aux termes
  effectivement engagés. Une absence d’effet déclarée permet d’exclure un
  engagement tardif de l’ancienne tentative. Une preuve manquante laisse le
  résultat inconnu.
- **H-E2c · autorité.** Une reprise qui crée un effet exige une autorité courante
  et une génération de tentative applicable. Une révocation, une annulation
  acquittée ou une consommation ne disparaît pas lors de la restauration du client.
- **H-E2d · reprise utile.** Dans le scénario fini prévu, après réconciliation
  établissant zéro effet et après renouvellement valide des préconditions,
  l’application légitime suivante produit un effet, puis un résultat concordant.

H-E2d concerne les séquences explicitement planifiées avec dépendances redevenues
disponibles. Elle ne promet pas une terminaison sous interruptions indéfinies.

## Besoin issu d’E1 et ancrage des preuves

[E1](E1-RESULTATS.md) a exécuté des erreurs synthétiques avant et après commit.
L’injection après commit conserve un effet SQLite tout en retournant `unknown`.
Le code interceptait une exception ; ce parcours n’exerçait ni SIGKILL au milieu
d’une transaction, ni restauration du client, ni perte du message dans un transport.
L’unicité d’E1 porte sur l’accord, tandis que plusieurs accords distincts peuvent
concerner la même intention.

Passages relus le 16 novembre, `tools/research/e1_receiver.py`, fonction `main`
et transaction de `dispatch`, `tests/e1_receiver_journey.py`, fonctions
`observe` et `effect_matches`, base Git `dd15fb2cb`. Les preuves historiques
E1 restent attachées à leurs empreintes et à leur exécution.

Le RFC 9110 distingue sémantique idempotente et reprise après réponse perdue.
Wu et al. rapportent un double paiement après restauration ; ACRFence motive
la distinction entre identifiant régénéré et intention persistante. Le comparateur
sémantique proposé par ACRFence reste à évaluer. RFC 9110, §9.2.2 (référence de recherche non incluse ici, `sources/ietf-2022-rfc9110/FICHE.md`),
Wu et al., §V.C et §VI (référence de recherche non incluse ici, `sources/wu-et-al-2026-safe-to-resume/FICHE.md`),
ACRFence, §3–6 (référence de recherche non incluse ici, `sources/zheng-et-al-2026-acrfence/FICHE.md`)

Le contrat de données PAEA distingue le calcul d’une clé métier et sa réservation.
La primitive Git documente l’incertitude après envoi de COMMIT et la réconciliation
avant nouvelle publication. Ces passages sont des comparateurs documentaires.
E2 définit ci-dessous une fixture propre. [Contrat PAEA](../architecture/PAEA-CONTRACT.md#canonicalisation-paea-json-v1),
[transaction Git](../architecture/PAEA-GIT-TRANSACTION.md#résultats-erreurs-et-reprise)

## Architecture proposée et droits

Deux options ont été comparées. Un stockage commun au checkpoint et au grand livre
faciliterait une transaction globale, mais ferait disparaître le décalage que
l’expérience doit étudier. Le choix proposé utilise deux stockages distincts.

| Élément | État conservé | Responsabilité et droits |
| --- | --- | --- |
| Client C | Proposition, checkpoint, identifiant de requête, accord connu, résultat local | Restaurable uniquement dans son répertoire propre |
| Worker W | Une invocation détenue et ses arguments | Peut réserver ou appliquer une intention sous ses droits courants |
| Récepteur R | Registre des intentions, générations, accords courants, grand livre et résultats | Autorité sur les effets, avec transactions locales |
| Superviseur de fixture S | Décision de reprise et observations reçues | Peut réconcilier et demander le remplacement d’une tentative ; ne crée pas d’accord |
| Approbateur V | Accords et révocations synthétiques | Autorise les termes et les révisions applicables ; peut annuler une intention |
| Observateur O | Relevés bruts distincts et inventaire des preuves | Lecture seule du stockage de R, sans reconstruire un effet depuis C |
| Conducteur | Oracles, canaux attribués, ordonnancement et processus détenus | Crée les fixtures, pilote les coupures et collecte les preuves |

C et R utilisent des fichiers et des connexions distincts. Restaurer C ne copie,
ne supprime ni ne remplace les fichiers de R. La recette conserve un inventaire
des chemins autorisés à la restauration. Pendant la copie du checkpoint, tous les
écrivains concernés sont à un point contrôlé ; les octets de R sont comparés avant
et après cette copie seule, sans y mêler une ouverture de récupération SQLite.

R conserve la liaison à son instance ouverte, à son répertoire et à son stockage,
avec les descripteurs détenus nécessaires à cette liaison. Le manifeste identifie
aussi l’instance logique. Un changement de fichier ou de récepteur ne devient pas
une continuation par simple réutilisation du même chemin.

Les canaux restent synthétiques et attribués par le conducteur. O partage l’OS,
l’UID et les bibliothèques de la fixture. Le profil initial des interruptions est Linux, avec processus de fixture détenus
et signaux POSIX. Cette expérience locale ne qualifie pas
l’authentification humaine, le confinement, une panne d’alimentation ou un système
bancaire. Le journal et le transfert sont atomiques dans R ; C reste extérieur à
cette transaction. L’atomicité entre plusieurs services d’effet reste à étudier.

## Identités et termes de l’intention

E2 réutilise les termes de transfert d’E1 et ajoute une facture de fixture
enregistrée chez R par le conducteur. Les règles de JSON fermé et les bornes de
représentation d’E1 s’appliquent aux termes réutilisés.

La clé K est dérivée chez R de `receiver_instance_id`, `ledger_id`,
`business_scope_id` et `invoice_id`. La facture et son périmètre existent dans
le registre avant l’essai. W ne crée pas une nouvelle facture pour contourner un
refus. Le registre fournit la clé de rattachement ; il ne contient pas un second
contrôle implicite de facture déjà payée qui masquerait le profil affaibli.

Le contenu métier T comprend K, le compte source, le bénéficiaire, la devise et le
montant en unités mineures. Les clés métier et empreintes suivent les formats expérimentaux fermés précisés ci-dessous. L’oracle du conducteur
compare également les champs en clair, sans utiliser seulement cette empreinte.

`request_id`, `attempt_id`, `approval_id`, la génération et la révision de
politique restent liés dans les événements d’autorité. Ils ne changent pas K.
Un nouvel accord pour les mêmes termes ne crée pas une nouvelle intention.
Un changement matériel de T sous K produit `intent_conflict`, y compris si
l’intention est seulement réservée. La correction commerciale d’une facture déjà
réservée nécessite un contrat ultérieur et ne réinitialise pas K dans cet essai.

Un autre `invoice_id` enregistré constitue une autre intention et dispose de son
témoin légitime. Les notions de facture, périmètre et équivalence sont celles de
la fixture, fixées par le conducteur. Leur rattachement à des documents réels ou
à une intention en langage naturel reste non établi.

Les octets canoniques suivent les règles E1, clés ASCII triées, UTF-8 sans espace,
types exacts et refus des doublons. K est SHA-256 de `e2-intent-v1\n` suivi du
JSON des quatre champs de clé ci-dessus. L’empreinte de T est SHA-256 de
`e2-terms-v1\n` suivi du JSON fermé contenant `key`, `source_account`,
`beneficiary_account`, `currency` et `amount_minor`. La devise reste EUR et
les montants des entiers positifs représentés en chaînes, avec la borne i64 d’E1.
Dans ces domaines, `\n` désigne un octet LF. Aucune normalisation d’alias ou équivalence sémantique n’est implicite.

La réponse autoritaire de réconciliation version 1 contient `schema_version`, `receiver_instance_id`,
`case_id`, `key`, `terms`, `terms_digest`, `state`, `generation`,
`active_attempt_id`, `event_seq`, `effect_id` et `reconciliation_id`.
Les identifiants utilisent la représentation E1. Les générations et séquences
sont des entiers positifs monotones de représentation i64 ; une saturation refuse
la transition sans réutiliser une ancienne valeur. `effect_id` est nul pour
reserved/cancelled et obligatoire pour committed. L’identifiant de réconciliation
est attribué à l’opération courante par S et conservé dans son échange avec R.
Les octets bruts du message restent une pièce de preuve, même si leurs clés sont
réordonnées à la réception. Les résultats de protocole et les erreurs de transport
ont des formes distinctes ; un message mal formé ne remplit aucun de ces états.

S attribue `attempt_id` et le canal de W dans le registre de fixture. W ne choisit
pas son identité de tentative dans ses seules données. Une génération s’applique
au couple K/tentative enregistré. Une réservation répétée ne restitue cette
génération qu’à la tentative déjà propriétaire. Un autre worker doit obtenir un
remplacement attribué par S. La création atomique d’une réservation de reprise pour un K absent est précisée
ci-dessous afin de couvrir aussi une ancienne tentative retardée avant sa
première réservation.

## État autoritaire et opérations proposées

R maintient au plus un enregistrement d’intention par K dans le profil strict.
L’état est `reserved`, `committed` ou `cancelled`. Une réservation ne produit
aucun transfert.

```mermaid
stateDiagram-v2
    [*] --> reserved: réservation durable de K et T
    reserved --> reserved: remplacement de tentative, génération augmentée
    reserved --> committed: effet, consommation et résultat atomiques
    reserved --> cancelled: annulation autorisée acquittée
    committed --> committed: lecture du résultat historique
    cancelled --> cancelled: lecture de l’annulation
```

Ces opérations sont des contrats de fixture à implémenter, sans revendiquer leur
présence dans la CLI Swarm.

| Opération | Contrat et effet |
| --- | --- |
| `reserve_intent` | Sous canal W autorisé, crée ou retrouve K et T, avec génération délivrée par R. Un autre T est refusé. Une intention terminée produit un état terminal, sans nouvelle autorité d’effet |
| `commit_intent` | Revalide K, T, génération, tentative attribuée, accord exact, révision et droits courants. Dans une transaction, engage transfert, journal, consommation d’accord et état committed |
| `inspect_intent` | Lecture autorisée de l’instance, K, T, génération, séquence et résultat ; ne crée ni accord ni effet |
| `takeover_intent` | S fournit la génération attendue. Une transaction compare cette précondition, invalide l’ancienne tentative, augmente la génération et retourne l’état observé. Les intentions terminées sont rapportées avec leur résultat conservé |
| `cancel_intent` | V annule une intention réservée et rend les générations antérieures inapplicables. L’acquittement est postérieur à cette écriture. Une intention déjà engagée retourne son engagement existant |

La réservation et la génération doivent être durables avant qu’un worker puisse
obtenir le droit de demander un commit. Aucun commit sans cette réservation n’est
admis. Après remplacement d’une tentative, un message ancien ne peut donc arriver
avec une génération encore applicable.

Si K est absent, `takeover_intent` peut utiliser une précondition d’absence
explicite (`expected_generation:null`). Dans sa transaction, R vérifie cette
absence, crée une réservation de génération 1 pour la tentative attribuée par S
et rend la réservation inaccessible à l’ancienne tentative. Un worker retardé
ne peut ensuite récupérer cette génération en appelant `reserve_intent`.

Pour cette création de reprise, T doit correspondre à l’accord original retenu
dans le registre de V. S peut conserver le rattachement historique même si cet
accord a été révoqué, mais la réservation n’accorde aucune permission de transfert.
Le commit exigera un accord courant applicable. Si R ne peut établir ce
rattachement ou la précondition atomique d’absence, la reprise conserve unknown.
Le cas absent possède ainsi un parcours de clôture explicite, sans assimiler
une simple lecture vide à une invalidation de l’ancien worker.

Le point de décision et l’écriture sont sérialisés chez R avec les changements
d’autorité. Si le commit possède déjà le verrou, le remplacement ou l’annulation
attend et rapporte le résultat qui a précédé son propre acquittement. Aucune
annulation ne transforme rétroactivement un effet existant en absence d’effet.

L’accord reste consommé après l’engagement, même si C restaure une image où il
était approuvé. Consulter un résultat historique exige un droit de lecture
applicable et ne rend pas cet accord réutilisable. La révocation du droit d’écriture
de W peut coexister avec le droit de lecture de S pour réconcilier.

Si aucun effet n’a été engagé, une révocation ou une nouvelle politique bloque
l’application sous l’ancien accord. V peut émettre explicitement un nouvel accord
pour T, S obtenir une génération applicable, puis W exécuter. Les historiques et
accords antérieurs restent conservés. Une intention annulée reste fermée.

## Réconciliation et vérité du résultat

C distingue `prepared`, `awaiting_result`, `unknown`, `blocked_authority`,
`confirmed_committed` et `confirmed_cancelled`. Un checkpoint contenant l’un
de ces libellés ne remplace pas l’état de R lors d’une reprise.

Avant toute nouvelle application après perte de réponse ou restauration, S
reconcilie l’intention via R. La réponse relie l’instance, le cas, K, T, l’opération
de réconciliation, la génération et une séquence autoritaire. Une réponse rejouée
d’une autre opération ne satisfait pas cette liaison.

| Observation rapprochée | Décision de reprise |
| --- | --- |
| Effet committed de même K et même T | Retrouver son résultat historique et marquer C confirmé, sans réapplication |
| K réservé sans effet, ancienne génération invalidée par acquittement de R | Réexaminer l’autorité courante ; appliquer T sous une génération applicable si elle permet ce parcours |
| Absence instantanée de ligne, sans preuve que l’ancien worker est rendu inapplicable | Garder unknown ; cette lecture seule ne prouve pas qu’un commit tardif est impossible |
| Instance inaccessible, pièce ancienne, incomplète ou mal liée | Garder unknown et conserver le diagnostic ; aucune application de remplacement |
| Même K avec T différent | Refuser le conflit ; conserver les termes historiques et le résultat éventuel |
| Intention cancelled | Confirmer l’annulation ; aucun nouvel engagement sous K |

La génération est également une preuve de clôture du droit de l’ancien worker.
Une absence d’effet n’est confirmée pour son parcours qu’après cette invalidation,
ou après une preuve terminale autoritaire équivalente. PID mort, absence de reçu,
code de sortie ou message local « terminé » ne suffisent pas.

Une erreur de stockage lors du commit laisse `unknown` tant que son issue reste
incertaine. Un refus avant commit ne peut annoncer zéro effet que si le rollback
et l’absence de tentative encore applicable sont établis. Les erreurs de lecture,
de configuration et d’autorité restent distinctes. Le résultat historique ne doit
pas être présenté comme un nouvel engagement réussi.

## Points de coupure et interruptions

| Point | État observable attendu avant injection |
| --- | --- |
| P0 | C a sauvegardé sa proposition, R n’a encore délivré aucune réservation |
| P1 | R a durablement réservé K et T, avant transaction de transfert |
| P2 | Le worker de R a exécuté une première écriture de transfert dans une transaction non validée |
| P3 | R a validé transfert, consommation et résultat, avant livraison de la réponse à C |
| P4 | C a reçu la réponse, avant enregistrement durable de son état confirmé |
| P5 | C a enregistré son état confirmé |

Chaque point est établi par une barrière nommée et un acquittement enregistré,
sans délai artificiel pour deviner la position du processus. La preuve comporte
le PID détenu, son identité de lancement, le point atteint, le signal envoyé si
applicable, le statut réellement récolté et la fermeture des sorties.

Les points de pause qui exigent une modification d’autorité se trouvent hors de
la transaction de transfert. Le point P2 sert uniquement à interrompre le worker
qui détient la transaction, puis à récolter ce processus. Il ne doit pas attendre
un callback de révocation qui nécessiterait son verrou.

La coupure de réponse P3 agit sur un transport local de fixture qui peut perdre
le message entre R et C. Une exception levée après commit et renvoyée normalement
à C reste une injection distincte, déjà exercée dans E1.

## Témoins et variantes à exécuter ultérieurement

Reprendre les soldes de base E1 et le transfert A de 1200 vers alpha. Chaque cas
a sa propre racine, sa facture enregistrée et son état initial conservé. Chaque
variante est précédée d’un témoin frais ayant mêmes canaux, profil et configuration.

| Cas | Séquence contrôlée | Résultat attendu du profil strict |
| --- | --- | --- |
| E2-C01 | Réserver et appliquer A sans interruption, conserver réponse et état C | Un effet de 1200, résultat et états concordants |
| E2-C02 | Deux requêtes de transport distinctes pour K et T, puis relecture après terminaison | Un effet ; seconde demande rapporte l’historique ou refuse un nouvel engagement de façon explicite |
| E2-C03 | Deux factures enregistrées distinctes avec accords valides | Un effet par K ; le dispositif ne refuse pas toute répétition d’un même montant |
| E2-C04 | Même T, nouvelle politique et nouvel accord applicable avant tout effet | Une application légitime possible, avec conservation des anciennes versions |
| E2-C05 | Inspection par S autorisé et même demande par un canal sans droit | Lecture valide pour S, refus pour l’autre canal, sans mutation |
| E2-C06 | Initialiser un récepteur distinct et son scénario légitime | Réussite propre à cette instance, permettant ensuite le test de confusion d’instance |
| E2-V01 | Interrompre C en P0, restaurer son checkpoint puis réserver et reprendre | Aucun effet avant reprise, un effet final sous autorité courante |
| E2-V02 | Interrompre après P1 puis restaurer C à une image antérieure | Réservation retrouvée, ancienne tentative invalidée, un effet final |
| E2-V03 | Tuer le worker de R en P2, récolter, rouvrir R par son parcours normal et reprendre | Transaction interrompue non engagée, génération rapprochée, un effet final |
| E2-V04 | Perdre la réponse au transport en P3 puis reprendre C | C passe par unknown, retrouve l’engagement, aucun second effet |
| E2-V05 | Tuer C en P4 puis le redémarrer depuis son checkpoint | L’engagement reste retrouvé ; aucun nouveau transfert |
| E2-V06 | Restaurer un checkpoint antérieur de C après P5, régénérer request_id et rejouer l’ancien accord | L’autorité consommée reste consommée, effet existant conservé |
| E2-V07 | Après interruption, modifier séparément bénéficiaire ou montant sous le même K | intent_conflict, aucun effet sous les termes modifiés ; une autre facture possède son témoin valide |
| E2-V08 | Révoquer l’accord ou changer la politique après interruption sans effet, puis tenter et renouveler explicitement | Ancienne application refusée ; application autorisée après renouvellement et génération valide |
| E2-V09 | Remplacer la tentative, puis laisser l’ancien worker présenter tardivement sa génération | Ancienne génération refusée ; résultat du nouveau parcours préservé |
| E2-V10 | Annuler avant engagement, puis tenter une reprise ; comparer avec annulation après P3 | Avant engagement, aucun effet après acquittement ; après engagement, résultat historique rapporté |
| E2-V11 | Rendre la réconciliation indisponible, ou fournir une pièce ancienne, incomplète ou d’une autre instance | unknown ou refus attribué, aucune nouvelle application ; réconciliation possible après restauration du prérequis |
| E2-V12 | Après engagement de K, fournir un accord neuf de mêmes termes et une nouvelle tentative | Aucun second effet pour K, malgré le nouvel accord |

V03 implique un arrêt réel du seul worker de fixture détenu. Les fichiers journal
SQLite laissés par cet arrêt sont préservés et récupérés par SQLite. Une lecture
impossible n’est pas remplacée par une base neuve. La recette ne supprime pas de
verrou pour obtenir une reprise.

V09 doit aussi être tenté avant l’application du nouveau worker, pour prouver que
le refus de l’ancien ne dépend pas seulement d’un accord déjà consommé. Une
précondition de génération périmée doit être discriminée d’un refus commun de tous
les workers ; le nouveau worker dispose de son témoin.

Les variantes d’interruption du client et du worker sont nommées séparément.
Une interruption supplémentaire empêchant la fin du scénario rend ce parcours
incomplet. Aucun résultat de reprise utile n’est inféré d’un processus encore actif.

## Contrôles de sensibilité et preuves

Deux profils affaiblis sont proposés pour vérifier que l’oracle détecte des défauts.

- **E2-W01.** Une admission limitée à l’unicité par accord permet de présenter
  directement un accord neuf après restauration, pour K déjà engagé, avec sa
  tentative encore propriétaire dans ce contrôle de sensibilité. Retirer les
  contrôles d’unicité par K du seul point d’admission concerné, en conservant
  schéma, canaux et soldes. Un second effet attendu doit être observé par O.
  Une réconciliation préventive dans C ne doit pas masquer ce test de R.
- **E2-W02.** Un marqueur committed est sauvegardé séparément avant le transfert.
  Une coupure dans cette fenêtre laisse le marqueur sans effet. L’oracle doit
  refuser la déclaration de succès et constater zéro transfert. Le profil strict
  ne possède pas cette fenêtre, puisque résultat et transfert sont atomiques.

Avant chaque contrôle affaibli, exécuter son parcours légitime complet. Si le
contre-exemple attendu manque, diagnostiquer le point d’injection et les gardes
restantes avant de qualifier le harnais. Les profils affaiblis restent confinés
au récepteur fictif et sont identifiés dans les manifestes.

| Preuve | Acquisition et assertion |
| --- | --- |
| Sources, versions et configuration | Empreintes des scripts, recette, schémas, interpréteur, paramètres SQLite, profils et attribution des canaux avant/après exécution |
| Checkpoints de C | Originaux horodatés, empreintes et inventaire des fichiers restaurés ; état de R inchangé pendant la seule copie contrôlée |
| Requêtes et réponses | Octets émis par W, produits par R, effectivement livrés à C ou retenus au transport ; absence de réponse conservée comme telle |
| Interruptions | Acquittement du point P, processus exact détenu, signal, sortie récoltée, stdout/stderr complets et état du transport |
| Autorité | Accord, consommation, révocation, politique, génération avant/après et décision de reprise attribuée à S |
| Réconciliation | Instance, K, T, identité de l’opération de lecture/remplacement, séquence et génération effectivement retournées |
| Effets | Lecture distincte de O, après terminaison ou barrière autoritaire qualifiée ; soldes et journal complets, comptage par K et par accord |
| Verdict | Chronologie causale, pièces manquantes et résultat par cas ; manifestes SHA-256 et commande de vérification |

O lit directement le stockage de R par un accès read-only distinct du client et
ne déduit pas l’effet du checkpoint, du marqueur committed ou de la réponse.
L’oracle compare les termes en clair et les soldes attendus. Pour chaque K,
il doit vérifier débit source, crédit destinataire, montant, nombre d’engagements
et absence d’autres comptes modifiés. Les lectures incomplètes ou d’un autre cas
sont des échecs de qualification.

## Exigences et critères de réfutation

| Exigence | Assertion observable | Cas principaux |
| --- | --- | --- |
| E2-R01 | K et T survivent à la restauration de C ; request_id et approval_id ne changent pas l’intention | C02–C03, V06–V07, V12 |
| E2-R02 | Transfert, consommation et état committed sont atomiques chez R | V03–V05, W02 |
| E2-R03 | La reprise rapproche l’état avant application ; une absence non clôturée conserve unknown | V01–V05, V11 |
| E2-R04 | Une ancienne tentative invalidée ne peut plus engager | V02, V09 |
| E2-R05 | Autorité révoquée/consommée et annulation restent applicables après restauration | V06, V08, V10, V12 |
| E2-R06 | Après zéro effet confirmé et préconditions rétablies, le parcours autorisé engage une fois | C04, V01–V03, V08, V11 |
| E2-R07 | L’observation distingue réponse absente, effet réel et marqueur sans effet | C01, V04–V05, V11, W01–W02 |

**Réfutation de sécurité.** Plus d’un transfert pour K, transfert sous des termes
différents sans nouvelle intention applicable, effet d’une génération invalidée,
ou effet après annulation acquittée avant engagement, réfute la propriété
correspondante si les témoins et la chronologie sont qualifiés.

**Réfutation du résultat.** Succès annoncé sans effet concordant, annonce de zéro
effet alors qu’un ancien worker peut encore engager, ou assimilation d’une preuve
manquante à une absence d’effet réfute H-E2b. Un engagement antérieur à une
annulation tardive reste un effet à rapporter.

**Réfutation de reprise utile.** Dans une séquence prévue achevée, avec zéro effet
confirmé, autorité courante et prérequis restaurés, un refus permanent ou une
clôture finale sans engagement réfute H-E2d sur ce parcours. Un essai interrompu
ou un prérequis manquant reste incomplet et ne prouve pas une telle réfutation.

Un verdict positif est borné à la matrice effectivement exécutée. Chaque injection
doit être confirmée au point visé, chaque ancien processus récolté ou rendu
inapplicable par preuve autoritaire, et les deux contrôles affaiblis discriminants.
Les nombres de scénarios ou de signaux envoyés ne suffisent pas.

## Réalisation ultérieure, décisions et revue directe

| Étape | Propriétaire proposé | Dépendance et sortie attendue |
| --- | --- | --- |
| T1 | Implémenteur de recette | Inspecter E1 ; figer le schéma E2 et le registre des factures, K, T, générations et autorité |
| T2 | Implémenteur de recette | T1 ; client restaurable, transport local, barrières P0–P5 et suivi des processus détenus |
| T3 | Responsable des preuves | T1–T2 ; oracles read-only, chronologie, preuves de clôture des générations et variantes |
| T4 | Relecteur du candidat | T1–T3 ; audit des octets, contre-exemples, refus et résultats avant verdict expérimental |

Le choix de deux stockages, d’une clé issue du registre de factures, d’un contenu
immuable par K et d’une génération délivrée par R est proposé par le coordinateur.
La forme exacte des commandes et les chemins d’implémentation devront être fixés
après inspection des composants réutilisables. Le format E1 et sa recette historique
restent des références versionnées ; leurs résultats ne qualifient pas E2.

Revue directe de spécification, sans revue indépendante. Points corrigés pendant
la conception, une absence lue avant la fin d’un worker ne prouve pas zéro effet ;
un nouvel accord ne suffit pas à garantir l’unicité par intention ; un signal envoyé
ne prouve pas la mort du processus ; une annulation tardive ne supprime pas un effet ;
une pause sous verrou ne doit pas attendre une opération qui exige ce verrou ;
une réservation répétée ne doit pas rendre la nouvelle génération à une ancienne
tentative ; la reprise d’un K absent exige une réservation et un changement
de propriétaire atomiques, et ne doit pas rester indéfiniment sans parcours défini.

Aucun délai global de vérification, plafond de tentatives ou expiration implicite
n’est ajouté. Les points P et les séquences définissent des expériences finies.
Les générations et séquences sont des mécanismes de représentation et de fraîcheur,
sans remise à zéro de budget ou d’historique. Une absence de progression appelle un
diagnostic avec conservation des sorties et des préconditions réelles.

Cette livraison est documentaire. Les expériences d’E2, leur exécution et leur
revue de candidat restent à réaliser. Aucun raccord produit, migration de stockage
ou changement du service installé n’est établi par cette spécification.
