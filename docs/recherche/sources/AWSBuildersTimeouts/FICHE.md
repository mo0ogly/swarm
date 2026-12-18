# Brooker (AWS) 2019 · Timeouts, retries, and backoff with jitter

## Synthèse critique

Article de praticien (Amazon Builders’ Library), non évalué par des pairs. Il pose qu’un **délai d’attente expiré ne prouve pas l’absence d’effet** : « A timeout or failure doesn't necessarily mean that side effects haven't happened » (section « Failures Happen ») ; d’où la règle : une API à effets n’est pas sûre à rejouer sans idempotence (section « Retries and backoff », « Deciding when to retry »). Il décrit les relances comme « égoïstes », capables de prolonger une surcharge ; un empilement de cinq couches à trois tentatives multiplie la charge par 243, d’où la pratique de relancer en un seul point de la pile (même section) ; il préfère limiter localement les relances par seau à jetons plutôt que par disjoncteur, jugé modal et difficile à tester ; il ajoute de la gigue aux relances et aux minuteries, en la rendant **déterministe par hôte** pour garder les incidents reproductibles (« Jitter »). Preuves : expérience d’exploitation AWS rapportée par l’auteur (exemple du délai de 20 ms incluant l’établissement TLS), sans données publiées. Pour Swarm-Lite, il fonde H04 (doublon après délai d’attente) et H02 (demandes multiples) : la relance n’est admissible que si l’effet est idempotent ou si le registre sait déjà qu’il a eu lieu ; et la relance doit avoir **un seul propriétaire** dans la pile (déclencheur ou agent, pas les deux). Inférence du rédacteur : l’article ne traite pas d’agents.

## Référence et provenance

- Marc Brooker (auteur affiché « Marc », alias `mbrooker` dans les métadonnées de la page ; identité complète confirmée par l’article Featonby, qui cite « Marc Brooker explains in the article Timeouts, retries, and backoff with jitter »), *Timeouts, retries, and backoff with jitter*, Amazon Builders’ Library, publié le 5 décembre 2019, dernière modification affichée le 5 décembre 2019.
- URL citée au plan : https://aws.amazon.com/builders-library/timeouts-retries-and-backoff-with-jitter/ — **redirigée** le 18 décembre 2026 vers https://builder.aws.com/content/3EumjoZascWd1oZiEgL8ORlv3qE/timeouts-retries-and-backoff-with-jitter (URL canonique de la page lue). Page HTML lue, sans sections numérotées ni pages : les repères ci-dessous sont les intertitres.
- SHA-256 du HTML lu `b96b889f37e50bbff1206b7efd4e37099be29313c67d2fae4c9b46954ad9b252`. Le HTML contient des éléments dynamiques (compteurs, menus) : une nouvelle capture n’aura pas forcément la même empreinte même si le texte est inchangé.
- **Original non conservé dans le dépôt** : contenu © Amazon, aucune licence de redistribution identifiée. Copie de travail : `/run/media/fpizzi/SWARM2/swarm-evidence/recherche-t2-20261218/aws-timeouts.html`.

## Question et contribution

Comment survivre aux pannes partielles et transitoires sans amplifier une surcharge ? Recommandations : délai sur tout appel distant, choix par percentile de latence, relances bornées avec recul exponentiel plafonné, relance en un seul point, seau à jetons, gigue.

## Méthode et preuves

| Affirmation de l’auteur | Intertitre | Nature et portée |
| --- | --- | --- |
| Un délai expiré ou un échec ne prouve pas que les effets n’ont pas eu lieu ; si les doubler est indésirable, concevoir des API idempotentes | « Failures Happen » | Principe ; pas de donnée |
| Choisir le délai depuis un taux acceptable de faux délais (ex. 0,1 % → p99.9 du service aval) ; ajustements pour latence Internet et services à latence serrée | « Timeouts » | Pratique AWS rapportée |
| Exemple vécu : délai de 20 ms incluant l’établissement d’une connexion sécurisée → délais expirés après déploiement | « Timeouts » | Anecdote d’exploitation |
| Relances « égoïstes » ; cinq couches × trois tentatives → charge × 243 ; relancer en un seul point de la pile | « Retries and backoff » | Calcul illustratif + pratique |
| Disjoncteurs : comportement modal difficile à tester ; seau à jetons local préféré (SDK AWS depuis 2016) | « Retries and backoff » | Choix d’ingénierie, non évalué publiquement |
| Les API à effets ne sont pas sûres à relancer sans idempotence (ex. jeton de RunInstances) | « Retries and backoff », « Deciding when to retry » | Principe |
| Cohérence à terme : une erreur client peut devenir succès ensuite | idem | Limite de la distinction 4xx/5xx |
| Gigue déterministe par hôte pour garder les incidents reproductibles | « Jitter » | Pratique |
| Relancer seulement quand la dépendance est saine ; arrêter si les relances n’améliorent pas la disponibilité | « Conclusion » | Principe |

## Lecture critique

Source industrielle d’autorité pratique mais sans protocole ni données : chaque affirmation est une expérience rapportée. Le lien « Exponential Backoff and Jitter » (simulations de gigue) n’a pas été lu. Opinions déclarées comme celles de l’auteur, non d’AWS (mention de bas de page).

## Conclusions scientifiques et implications de sécurité

Mécanisme (énoncé par l’auteur) : relance après délai expiré → effet doublé si l’opération n’est pas idempotente ; relances multicouches → amplification de charge et retard de reprise. Contre-mesures proposées par l’auteur (non évaluées ici) : idempotence, point unique de relance, plafond, seau à jetons, gigue.

## Exploitation pédagogique

TD « Le délai a expiré : que s’est-il passé ? » : trois traces (effet absent, effet présent sans réponse, effet présent deux fois) ; faire décider relance, reconciliation ou abandon, puis calculer l’amplification d’une pile à trois couches. Exercice documentaire, non réalisé.

## Lien avec Swarm ou PAEA

- **H04 « doublon après délai d’attente »** : comparatif LIMBO clos (plan § 5) ; l’article fonde la règle que le doublon ne vient pas du délai mais de la relance d’un effet non idempotent.
- **H02 « quatre Stop, demandes multiples »** : multiplication des relances par couches (déclencheur, hook Stop, agent) ; règle « un seul point de relance » transposable comme hypothèse.
- Prospection P-L1/P-C2 : la distinction « jamais lancé / lancé sans outil / erreur d’outil » des juges (T15) correspond à « délai expiré ≠ absence d’effet ».

## Suite vérifiable

Hypothèse : dans H02, limiter la relance à un seul composant (déclencheur seul, sans rappel Stop) supprime les demandes multiples sans augmenter les fils non repris. Réfutation : demandes multiples > 1 par épisode, ou reprises manquées > témoin.

## Méthode de lecture appliquée

Lecture intégrale du texte de la page HTML (introduction à conclusion) après extraction locale du texte (sur SWARM2, hors corpus). Figures et liens externes non lus. Lu le 18 décembre 2026.
