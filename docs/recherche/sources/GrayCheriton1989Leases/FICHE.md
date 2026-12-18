# Gray et Cheriton 1989 · Leases: An Efficient Fault-Tolerant Mechanism for Distributed File Cache Consistency

## Synthèse critique

Gray et Cheriton définissent le bail (*lease*) comme un contrat donnant à son détenteur des droits sur une donnée **pour une durée limitée** : tant que le bail court, le serveur doit obtenir l’accord du détenteur avant toute écriture ; si le détenteur est injoignable, l’écriture attend **l’expiration** (§2, p. 202–203). La propriété décisive est que les pannes non byzantines (perte de message, partition, crash client ou serveur) n’affectent que la performance, pas la cohérence (résumé p. 202 ; §5, p. 207), à condition que les horloges aient une dérive bornée ; une horloge serveur trop rapide ou cliente trop lente casse la garantie (§5, p. 207–208). Un serveur qui redémarre doit honorer les baux accordés avant le crash, au plus simple en retardant toute écriture de la durée maximale accordée (§2, p. 203). Le modèle analytique et une simulation sur une trace du système V (un seul client) donnent, pour S = 1, un trafic de cohérence ramené à 10 % de celui d’un bail nul avec un terme de 10 s (§3.2, p. 205, fig. 1) ; les auteurs reconnaissent un modèle approché et une expérience d’exploitation limitée (§7, p. 209). Pour Swarm-Lite (P01, double prise), le bail fournit le vocabulaire exact d’une réservation : une prise n’est sûre que si un second preneur doit attendre l’expiration ou une libération explicite, et si l’expiration est mesurée côté autorité. Inférence du rédacteur : l’article ne traite ni de tâches ni d’agents. Question ouverte : quelle durée de bail pour une tâche d’agent, dont la « durée d’usage » n’est pas bornée comme une lecture de fichier.

## Référence et provenance

- Cary G. Gray, David R. Cheriton, « Leases: An Efficient Fault-Tolerant Mechanism for Distributed File Cache Consistency », *Proceedings of the 12th ACM SOSP*, 1989, pp. 202–210. DOI des actes `10.1145/74850.74870` ; `10.1145/74851.74870` = parution dans ACM SIGOPS OSR 23(5) (Crossref, 18 décembre 2026, cf. plan 21 cas).
- Version lue : PDF de 9 pages (scan des actes, pagination 202–210, notice ACM 1989 p. 202), copie de cours https://www.andrew.cmu.edu/course/15-440/assets/READINGS/gray1989.pdf ; copie identique octet pour octet à https://courses.cs.duke.edu/spring15/cps210/readings/leases-sosp89.pdf. Consultées le 18 décembre 2026. SHA-256 `edc3239dd2b8ec3ae2999d89f0b8a8a0bf21354e5037ba4f18c09be4c3dd16c7`.
- Copie ACM (`dl.acm.org/doi/pdf/10.1145/74850.74870`) : refusée (HTTP 403), non lue. La copie lue est tierce (sites de cours) ; son identité avec la version éditeur est vraisemblable (pagination et notice ACM) mais non vérifiée.
- **Original non conservé dans le dépôt** : notice ACM p. 202 (copie sans frais seulement hors usage commercial, toute republication exige une permission). Copie de travail : `/run/media/fpizzi/SWARM2/swarm-evidence/recherche-t2-20261218/gray-cheriton-1989-cmu.pdf`.

## Question et contribution

Assurer la cohérence de caches de fichiers répartis malgré pannes d’hôtes et de communication, sans vérification à chaque lecture. Contributions : mécanisme de bail, modèle analytique du terme, évaluation sur traces V, options de gestion (fichiers installés, extensions multicast), analyse de tolérance aux pannes.

## Méthode et preuves

| Affirmation des auteurs | Section, page | Nature et portée |
| --- | --- | --- |
| Un bail donne au détenteur le contrôle des écritures pendant son terme ; le serveur doit obtenir son accord avant d’écrire | §2, p. 202 | Définition |
| Une écriture est différée jusqu’à l’accord de chaque détenteur ou l’expiration de son bail ; si un hôte est injoignable, jusqu’à l’expiration | §2, p. 203 | Règle du protocole |
| Pour éviter la famine des écritures, aucun nouveau bail n’est accordé pendant qu’une écriture attend | §2, note 1, p. 203 | Règle |
| Après un crash, le serveur honore les baux antérieurs, par exemple en retardant les écritures de la durée maximale accordée | §2, p. 203 | Règle de reprise |
| Le terme effectif chez le client est réduit du délai de propagation et d’une marge ε de dérive d’horloge | §3.1, p. 204 | Modèle |
| S = 1 : terme de 10 s → trafic de cohérence à 10 % de celui d’un bail nul ; total serveur 4,5 % au-dessus d’un bail infini | §3.2, p. 205–206, fig. 1 | Modèle analytique + simulation sur une trace d’un seul client V ; validation partielle |
| Cohérence maintenue malgré perte de messages, partitions, crash client/serveur ; hors pannes byzantines dont pannes d’horloge | §5, p. 207 | Argument, non prouvé formellement |
| Horloge serveur trop rapide ou cliente trop lente → incohérence ; erreurs inverses → trafic supplémentaire seulement | §5, p. 207–208 | Analyse des préconditions |
| Les *breakable locks* de Xerox DFS dégénèrent en bail de terme nul faute de notification fiable du client | §6, p. 208 | Comparaison |
| Limites : modèle simplifié, faible partage, files d’attente ignorées, expérience d’exploitation limitée | §7, p. 209 | Limites déclarées |

## Lecture critique

Validité externe faible pour les chiffres (une trace, un client, MicroVAX/Ethernet 1989) ; validité de construction forte pour le mécanisme. La tolérance aux pannes est argumentée, non prouvée ; elle repose explicitement sur la dérive bornée des horloges, que les auteurs jugent « raisonnable » sans la mesurer. Extraction texte d’un scan : formules partiellement illisibles (§3.1), non reprises ici.

## Conclusions scientifiques et implications de sécurité

Non étudié comme sécurité. Mécanisme transposable (inférence) : une réservation sans terme ni libération vérifiable dégénère soit en verrou infini (blocage si le détenteur disparaît), soit en absence de verrou (double prise). La condition de sûreté est que le second preneur **attende l’expiration mesurée par l’autorité**, pas qu’il déduise lui-même l’abandon. Contre-mesure proposée, non évaluée dans Swarm.

## Exploitation pédagogique

TD « Deux preneurs, un registre » : chronologie où l’agent A prend une tâche, devient injoignable, l’agent B la demande. Faire calculer quand B peut légitimement prendre, avec et sans dérive d’horloge (§5). Livrable : règle d’attribution et cas d’erreur. Exercice documentaire, non réalisé.

## Lien avec Swarm ou PAEA

- **P01 « deux prises concurrentes »** (plan 21 cas, § 5) : Lite est la porte de réservation ; série du 18 décembre : P01 3/3 → 0/3 sous Lite chez GLM ; défaut absent du témoin gpt-oss (§ 4.6). Le bail explique *pourquoi* la porte suffit (accord ou expiration avant seconde prise) et ce qu’il faut encore tester : l’expiration et la reprise après disparition du premier preneur.
- **P03, P1-06** (réservation incertaine, annuaire indisponible) : la règle de reprise après crash (§2, p. 203) est un comparateur possible ; rattachement non qualifié.

## Suite vérifiable

Hypothèse : avec un bail à terme sur la réservation Lite, un preneur disparu ne bloque P01 que pendant le terme, et aucune double prise n’apparaît avant expiration. Expérience : P01 avec premier agent tué après prise ; mesurer seconde prise avant/après expiration et effets doublés. Réfutation : une seconde prise avant expiration, ou un blocage au-delà du terme.

## Méthode de lecture appliquée

Lecture intégrale DeepPaperNote des p. 202–209 (sections 1–7) ; références parcourues. Extraction texte de travail sur SWARM2, hors corpus. Lu le 18 décembre 2026.
