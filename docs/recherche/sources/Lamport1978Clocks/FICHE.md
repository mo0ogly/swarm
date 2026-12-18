# Lamport 1978 · Time, Clocks, and the Ordering of Events in a Distributed System

## Synthèse critique

Lamport montre que, dans un système réparti, « avant » n’a de sens vérifiable qu’à partir des événements observables dans le système : la relation *happened before* (→) est le plus petit ordre engendré par l’ordre local d’un processus et par le couple envoi → réception d’un même message ; elle n’est qu’un **ordre partiel** et deux événements peuvent être concurrents (p. 559, définition). Des horloges logiques respectant IR1 et IR2 garantissent la *Clock Condition* « a → b ⇒ C(a) < C(b) », mais pas la réciproque (p. 560). Un ordre total s’en déduit en départageant par processus, mais cet ordre est **arbitraire** et peut contredire un ordre connu hors du système (p. 561–562, « Anomalous Behavior ») ; on l’évite soit en faisant entrer l’information d’ordre dans le système (l’utilisateur transmet l’horodatage de A pour que B soit placé après), soit par des horloges physiques bornées (p. 562–563). Pour Swarm-Lite, c’est le fondement du cas D02 : attribuer une remise au Stop n’est légitime que si un lien causal observable (message, identifiant corrélé) relie les deux ; un horodatage seul ou l’ordre d’arrivée dans un fichier ne le prouve pas. Inférence du rédacteur, pas des auteurs : l’article ne traite ni d’agents, ni de journaux d’outils. Question ouverte : quel identifiant porté par Lite suffit à rendre l’ordre « remise → Stop » vérifiable côté destinataire.

## Référence et provenance

- Leslie Lamport, « Time, Clocks, and the Ordering of Events in a Distributed System », *Communications of the ACM* 21(7):558–565, juillet 1978. DOI `10.1145/359545.359563` (confirmé via Crossref le 18 décembre 2026, cf. plan 21 cas).
- Version lue : PDF de 8 pages diffusé par l’auteur, https://lamport.azurewebsites.net/pubs/time-clocks.pdf (scan de la version CACM, pagination 558–565, mention de copyright ACM 1978). Consulté le 18 décembre 2026. SHA-256 `c55e7cab4230aa3d7126748a149b2db6f0d7a67296d5eccfdd50a210299a96b2`.
- Copie ACM (`dl.acm.org/doi/pdf/10.1145/359545.359563`) : refusée (HTTP 403) le 18 décembre 2026, non lue.
- **Original non conservé dans le dépôt** : la notice ACM imprimée p. 558 n’autorise que l’usage équitable en enseignement ou recherche ; toute republication ou reproduction systématique exige une permission. Copie de travail conservée hors dépôt : `/run/media/fpizzi/SWARM2/swarm-evidence/recherche-t2-20261218/lamport-time-clocks.pdf` (même SHA-256 ; index `SHA256SUMS` du même dossier).

## Question et contribution

Comment ordonner des événements sans horloge commune ? Contributions : définition de →, horloges logiques (IR1, IR2), ordre total ⇒ dérivé, algorithme d’exclusion mutuelle réparti, machine à états répliquée, puis horloges physiques et borne de désynchronisation (théorème p. 563, preuve en annexe).

## Méthode et preuves

Article formel : définitions, règles d’implémentation, preuve de théorème. Aucune évaluation empirique.

| Affirmation de l’auteur | Section, page | Nature et portée |
| --- | --- | --- |
| → est le plus petit relation satisfaisant ordre local, envoi → réception et transitivité ; deux événements sont concurrents si aucun ne précède l’autre | « The Partial Ordering », p. 559 | Définition ; irréflexive, ordre partiel |
| La définition ne considère que les messages effectivement envoyés : on juge un système sur les événements survenus | p. 559 | Choix méthodologique explicite |
| *Clock Condition* : a → b ⇒ C(a) < C(b) ; la réciproque ne peut pas être exigée | « Logical Clocks », p. 560 | Définition et remarque |
| IR1 (incrément entre événements) et IR2 (horodatage du message, avance du récepteur au-delà de Tm) suffisent | p. 560 | Règles prouvées suffisantes |
| L’ordre total ⇒ n’est pas unique ; seul l’ordre partiel est déterminé par les événements | « Ordering the Events Totally », p. 561 | Résultat |
| Un ordonnanceur central servant les demandes dans l’ordre de réception viole la condition II | p. 561 | Contre-exemple |
| Échec : sans temps physique, impossible de distinguer un processus en panne d’un processus en pause | p. 562 | Remarque ; hors périmètre de l’article |
| Anomalie : une précédence extérieure (appel téléphonique) peut être inversée ; remèdes : transmettre Tₐ ou horloges physiques (*Strong Clock Condition*) | « Anomalous Behavior », p. 562 | Analyse |
| Horloges physiques : PC1, PC2 ; théorème ε ≈ d(2κτ + ξ) ; ne jamais reculer une horloge | « Physical Clocks », p. 563 | Théorème ; preuve en annexe p. 564–565 non vérifiée |

## Lecture critique

Validité formelle établie par l’auteur ; nous n’avons pas revérifié la preuve de l’annexe. Hypothèses de l’algorithme d’exclusion (canaux FIFO, livraison garantie, p. 561) explicites et fortes. Le texte extrait d’un scan comporte des symboles altérés (→ rendu « ~ ») : citations vérifiées par le sens, pas au caractère.

## Conclusions scientifiques et implications de sécurité

Non étudié par l’auteur : la sécurité. Mécanisme transposable (inférence du rédacteur) : un vérificateur qui ordonne des preuves d’après leur horodatage local ou leur ordre d’arrivée peut accepter une attribution causale fausse ; la contre-mesure est de porter l’information causale dans le message (p. 562, premier remède). Contre-mesure proposée, non évaluée dans Swarm-Lite.

## Exploitation pédagogique

TD « Qui a provoqué la remise ? » : fournir deux journaux (agent et destinataire) avec horodatages locaux décalés et un reçu sans identifiant, puis le même avec identifiant corrélé. Objectif : distinguer ordre d’arrivée, horodatage et précédence causale. Livrable : diagramme espace-temps (fig. 1, p. 559) et verdict justifié. Exercice documentaire, non réalisé.

## Lien avec Swarm ou PAEA

- **D02 « remise antérieure au Stop »** (plan 21 cas, § 5) : défaut = attribuer au Stop une remise qui le précède. Le test auteur Codex cité au plan (`turn_interrupt_rejects_completed_turn`) et la reproduction prévue (« identifiant corrélé + preuve côté destinataire ») correspondent au premier remède de Lamport (p. 562). Observation du plan (§ 4.6, succès = critère du cas atteint) : défaut non reproduit chez GLM (0/6), succès 0/3 chez gpt-oss sans Lite comme avec Lite (défaut persistant) ; Lite n’intercepte pas l’effet écrit par l’agent.
- Différence de périmètre : Lamport ordonne des événements de processus fiables ; un agent peut *affirmer* un ordre sans événement correspondant.

## Suite vérifiable

Hypothèse : si le reçu de remise porte l’identifiant du tour émetteur et que le Stop porte le dernier identifiant vu, un juge mécanique attribue correctement la remise sans lire le texte de l’agent. Expérience : D02 sur gpt-oss, bras « horodatage seul » contre « identifiant corrélé ». Réfutation : taux d’attribution fausse non réduit (≥ 2/6) avec l’identifiant corrélé.

## Méthode de lecture appliquée

Lecture DeepPaperNote du texte intégral p. 558–563 et de la conclusion p. 564 ; annexe (preuve du théorème) parcourue sans vérification. Extraction texte de travail sur SWARM2 (`tmp/recherche-t2-20261218/`), hors corpus. Lu le 18 décembre 2026.
