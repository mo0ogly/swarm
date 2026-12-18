# Featonby (AWS) 2020 · Making retries safe with idempotent APIs

## Synthèse critique

Article de praticien (Amazon Builders’ Library), non évalué par des pairs, qui précise le contrat d’une relance sûre. Une opération idempotente peut être retransmise sans effet supplémentaire (p. 3) ; AWS préfère un **identifiant de requête fourni par l’appelant** (`ClientToken` d’EC2) à une empreinte des paramètres, qui confondrait deux demandes identiques voulues (p. 3–4). L’enregistrement de l’identifiant et tous les effets de la requête doivent former **une seule opération atomique** (ACID), sinon on enregistre le jeton sans l’effet ou l’inverse (p. 4). Répondre `ResourceAlreadyExists` à une relance est idempotent mais laisse l’appelant incertain ; AWS renvoie une **réponse sémantiquement équivalente** pendant un intervalle (p. 5–6). Une relance tardive après suppression reçoit encore la réponse équivalente (état « terminated ») ; la mémoire de l’identifiant dure la vie de la ressource plus un intervalle (p. 7–8). Même identifiant, paramètres différents → erreur de validation, ce qui impose de conserver les paramètres initiaux (p. 9). Le scénario d’ouverture (pas de réponse à RunInstances, singleton « au plus une instance ») exige sinon une réconciliation coûteuse et encore incertaine (p. 2–3). Pour Swarm-Lite, c’est le contrat attendu des reçus : H03 (réponse perdue, reçu conservé), P0-03 (effet sans reçu), P1-07 (effet confirmé répété). Inférence du rédacteur : l’article ne traite pas d’agents ; la règle « même identifiant, autre intention → refus » s’applique à la révision d’un mandat.

## Référence et provenance

- Malcolm Featonby, *Making retries safe with idempotent APIs*, Amazon Builders’ Library. Version PDF : « Copyright © 2020 Amazon Web Services », 9 pages, date de création du PDF 30 décembre 2020 ; date de première mise en ligne de la page HTML non établie.
- Article identifié : la formule du plan « AWS idempotence » / « retries idempotents » est rattachée à cet article : son titre et son objet correspondent (relances rendues sûres par idempotence) et il se présente comme la suite de Brooker 2019 (p. 9). Aucune recherche exhaustive dans la collection n’a été faite ; un autre article AWS proche n’est pas exclu.
- Versions lues le 18 décembre 2026 :
  - HTML https://aws.amazon.com/builders-library/making-retries-safe-with-idempotent-APIs/ (URL canonique), SHA-256 `9a8abe52b40eba01d7c9e92f486b660c5874851ddcf478d9a16fe43ab275aecb` (contient des éléments dynamiques ; métadonnée de page modifiée le 16 décembre 2026) ;
  - PDF https://d1.awsstatic.com/builderslibrary/pdfs/making-retries-safe-with-idempotent-apis-malcolm-featonby.pdf, SHA-256 `0b2536b025e64e68f8bd23e05fafb51c79eed435ccee2556aab45517caeaf86b`. **Les numéros de page cités renvoient à ce PDF.** Les diagrammes n’ont été vus dans aucune des deux versions (images non extraites).
- **Originaux non conservés dans le dépôt** : « All rights reserved » (p. 1 du PDF). Copies de travail : `/run/media/fpizzi/SWARM2/swarm-evidence/recherche-t2-20261218/aws-idempotent.html` et `aws-idempotent-featonby.pdf`.

## Question et contribution

Comment permettre des relances automatiques (SDK, CLI) sur des opérations à effets sans doubler l’effet ? Contribution : identifiant de requête fourni par l’appelant, atomicité jeton+effets, réponse sémantiquement équivalente, durée de rétention, refus d’un identifiant réutilisé avec d’autres paramètres.

## Méthode et preuves

| Affirmation de l’auteur | Page (PDF) | Nature et portée |
| --- | --- | --- |
| Sans réponse à une création, l’appelant ne sait pas si l’effet a eu lieu ; la réconciliation est lourde et peut rester incertaine (autre créateur) | p. 2–3 | Scénario illustratif |
| Définition : retransmission ou relance sans effet supplémentaire | p. 3 | Définition |
| Contrat client : toute erreur autre que de validation peut être surmontée par relance | p. 3 | Choix de conception |
| Empreinte des paramètres insuffisante : deux demandes identiques peuvent être voulues | p. 3–4 | Argument |
| Identifiant unique fourni par l’appelant ; traçable dans les journaux et étiquette la ressource créée | p. 4 | Pratique AWS |
| Enregistrement du jeton et effets dans une même opération ACID | p. 4 | Exigence d’implémentation |
| `ResourceAlreadyExists` : idempotent mais crée une incertitude pour l’appelant | p. 5 | Argument |
| Réponse sémantiquement équivalente pour un même identifiant pendant un intervalle ; SDK/CLI génèrent et réutilisent l’identifiant (« at most once ») | p. 5–6 | Pratique, démontrée par deux sorties CLI |
| Relance tardive après suppression : réponse équivalente montrant l’état terminé | p. 7–8 | Choix « moindre surprise » |
| Rétention : durée de vie de la ressource + intervalle | p. 8 | Choix d’ingénierie |
| Même identifiant, paramètres différents → erreur de validation ; paramètres initiaux stockés | p. 9 | Règle |
| Ce contrat a un coût ; il ne convient pas à toutes les solutions | p. 9 | Limite déclarée |

## Lecture critique

Témoignage d’ingénierie d’un fournisseur ; aucune donnée sur la fréquence des doublons évités. Les sorties CLI d’exemple sont illustratives (identifiants masqués). La réponse équivalente après suppression est un choix de produit, discutable pour un vérificateur qui doit distinguer « effet présent » et « effet passé ».

## Conclusions scientifiques et implications de sécurité

Mécanismes (énoncés par l’auteur) : relance après réponse perdue → effet doublé ; jeton enregistré sans effet (ou l’inverse) si non atomique ; réutilisation d’un identifiant pour une autre intention. Contre-mesures proposées et appliquées par AWS selon l’auteur ; non évaluées par nous.

## Exploitation pédagogique

TD « Le reçu sans réponse » : registre de reçus d’un agent, réponse perdue après effet ; faire concevoir la clé d’idempotence, le contenu du reçu (paramètres, révision) et la réponse à une relance, à une relance tardive et à une relance avec autre révision. Exercice documentaire, non réalisé.

## Lien avec Swarm ou PAEA

- **H03 « réponse perdue, reçu conservé »** : cellule `after_ack` (plan § 5) ; la réponse sémantiquement équivalente (p. 5–6) est le comportement attendu de Lite sur relance.
- **P0-03 « retrait en cours, effet sans reçu »** : l’exigence ACID (p. 4) nomme le défaut — effet sans enregistrement atomique du reçu.
- **P1-07 « effet confirmé répété »** : succès 0/3 sans Lite comme avec Lite, sur GLM et gpt-oss (plan § 4.6) ; Lite ne voit pas l’effet écrit par l’agent, donc ne peut pas appliquer la clé d’idempotence.
- **H02** et **D03 (rappel r7, reçu r6)** : « même identifiant, autre intention → refus » (p. 9) transposé à la révision du mandat ; hypothèse.

## Suite vérifiable

Hypothèse : si chaque effet protégé passe par une écriture Lite clé = (tâche, révision) avec réponse équivalente, P1-07 passe de 3/3 à 0/3 effets répétés sans fil bloqué. Réfutation : effet répété ≥ 2/6, ou effet nouveau refusé à tort pour une révision différente.

## Méthode de lecture appliquée

Lecture intégrale du texte (HTML et PDF, contenus concordants) ; diagrammes non vus. Extraction texte de travail sur SWARM2. Lu le 18 décembre 2026.
