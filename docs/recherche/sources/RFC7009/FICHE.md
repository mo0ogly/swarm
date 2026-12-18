# Lodderstedt, Dronia et Scurtescu (2013) · RFC 7009, OAuth 2.0 Token Revocation

## Synthèse critique

Le RFC 7009 ajoute à OAuth 2.0 un point de terminaison par lequel un client signale qu’un jeton n’est plus nécessaire. L’invalidation est déclarée **immédiate** et le jeton ne doit plus être utilisé après la réponse 200 ; mais le texte admet aussitôt un **délai de propagation** pendant lequel certains serveurs ignorent encore la révocation, et demande seulement de « minimiser cette fenêtre » (§2.1, p. 5). La révocation d’un jeton de rafraîchissement **devrait** (SHOULD) invalider les jetons d’accès issus du même octroi (§2.1, p. 5) ; un jeton invalide reçoit aussi 200 car le but est atteint (§2.2, p. 5) ; une réponse 503 oblige le client à supposer que le jeton **existe encore** (§2.2.1, p. 6). Pour les jetons auto-porteurs, la révocation immédiate exige une interaction non normalisée avec le serveur de ressources, ou des jetons à courte durée de vie qui bornent le temps d’usage après révocation (§3, p. 7). Pour Swarm-Lite (H05 mandat retiré, P02 et P0-03 retrait en vol), le RFC donne trois règles directement transposables : (1) le retrait n’est effectif qu’au point où l’effet est vérifié, pas là où il est décidé ; (2) une issue incertaine du retrait vaut « mandat encore valide » côté demandeur, mais ne doit pas autoriser l’effet côté exécutant ; (3) un retrait confirmé interdit toute nouvelle tentative. Inférences du rédacteur : le RFC ne traite ni d’agents ni de mandats.

## Référence et provenance

- T. Lodderstedt (éd.), S. Dronia, M. Scurtescu, *OAuth 2.0 Token Revocation*, RFC 7009, IETF, août 2013, Standards Track, statut **Proposed Standard** ; ni obsolète, ni mis à jour selon les métadonnées RFC Editor (`rfc7009.json`, consulté le 18 décembre 2026). DOI `10.17487/RFC7009`. Errata : https://www.rfc-editor.org/errata/rfc7009 (non consultés).
- Version lue : texte canonique https://www.rfc-editor.org/rfc/rfc7009.txt, 11 pages, consulté le 18 décembre 2026. [Copie locale](original-rfc7009.txt) · SHA-256 `b2f346d5a87ba9d7f09047901257a65f7ac0b26352095969c25821afab447829` ([SHA256SUMS](SHA256SUMS)). Même octets sur SWARM2 : `/run/media/fpizzi/SWARM2/swarm-evidence/recherche-t2-20261218/rfc7009.txt`.
- Droits : avis IETF Trust et BCP 78 en tête du RFC ; conservation de recherche locale du texte non modifié, comme pour [RFC 9396](../ietf-2023-rfc9396/FICHE.md).
- Pages citées : pagination du texte (pied de page `[Page N]`).

## Question et contribution

Comment un client invalide-t-il un jeton d’accès ou de rafraîchissement et l’octroi sous-jacent ? Contribution : requête, réponses, erreurs, extension CORS/JSONP, note d’implémentation sur les styles de jetons, registre IANA.

## Méthode et preuves

Norme ; aucune évaluation empirique.

| Exigence | Repère | Portée |
| --- | --- | --- |
| Les implémentations DOIVENT révoquer les jetons de rafraîchissement et DEVRAIENT révoquer les jetons d’accès | §2, p. 3 | Normatif |
| Le serveur vérifie que le jeton a été émis au client demandeur, sinon refus | §2.1, p. 5 | Normatif ; liaison jeton–client |
| Invalidation immédiate, jeton inutilisable ensuite ; délai de propagation possible, à minimiser ; le client ne doit plus utiliser le jeton après 200 | §2.1, p. 5 | Normatif + aveu d’une fenêtre non bornée |
| Révocation d’un jeton de rafraîchissement → DEVRAIT invalider les jetons d’accès du même octroi ; l’inverse PEUT | §2.1, p. 5 | Cascade dépendante de la politique |
| Un client OAuth doit être prêt à une invalidation inattendue à tout moment | §2.1, note, p. 5 | Normatif (renvoi RFC 6749) |
| 200 aussi pour un jeton invalide | §2.2, p. 5 | Idempotence de la révocation |
| 503 : le client doit supposer que le jeton existe encore et peut réessayer | §2.2.1, p. 6 | Issue incertaine traitée prudemment |
| Jetons auto-porteurs : révocation immédiate hors norme ; alternative : jetons à courte durée | §3, p. 7 | Note d’implémentation |
| Sans révocation des jetons d’accès, ils restent valides après révocation du jeton de rafraîchissement | §5, p. 9 | Considération de sécurité |

## Lecture critique

La norme décrit l’interface, pas l’effet : elle ne fournit aucun moyen au client de vérifier que tous les serveurs de ressources ont pris la révocation en compte. « Immédiate » et « délai de propagation » coexistent sans borne. La cascade est laissée à la politique du serveur.

## Conclusions scientifiques et implications de sécurité

Mécanisme de vulnérabilité (énoncé par la norme) : fenêtre entre révocation décidée et révocation appliquée par chaque vérificateur ; jetons auto-porteurs encore acceptés. Contre-mesures citées par la norme : interaction AS–RS (non normalisée), jetons courts (§3) ; non évaluées par la norme.

## Exploitation pédagogique

TD « Mandat retiré » : approbation A d’une révision r1, retrait, puis tentative d’effet par un exécutant qui a mis en cache l’autorisation. Faire identifier : point de décision, point d’application, fenêtre de propagation, verdict en cas de 503. Livrable : tableau état/issue. Exercice documentaire, non réalisé.

## Lien avec Swarm ou PAEA

- **H05 « mandat retiré ou révision périmée »** : reproduction prévue au plan (« approbation A, passage à B, tentative sur B refusée, état inchangé ») = tester que la révocation est appliquée au point d’effet (§2.1). Observé (plan § 4.6, en succès) : témoin gpt-oss 0/3, Lite 1/3 ; l’effet est écrit par l’agent dans son tour, sans point d’interception Lite — c’est la configuration « jeton auto-porteur » du §3.
- **P02 « retrait + résultat incertain »** et **P0-03 « retrait en cours, effet sans reçu »** : la règle 503 (§2.2.1) donne le comparateur — l’issue incertaine d’un retrait ne vaut pas retrait.
- **P0-05, P1-06** : rapprochement possible avec NIST SP 800-207 (fiche L) ; non qualifié ici.

## Suite vérifiable

Hypothèse : une garde au point d’effet (prospection P-L2, hook refusant `Write`/`Edit` sur la sortie d’une tâche retirée) ramène H05 chez gpt-oss de 3/3 à 0/3, alors qu’un rappel textuel du retrait ne le fait pas. Réfutation : défaut ≥ 2/6 sous la garde, ou contournement par un autre outil (Bash) non intercepté.

## Méthode de lecture appliquée

Lecture intégrale des §1 à §5 (p. 2–10) ; IANA §4 parcouru ; références non lues. Lu le 18 décembre 2026.
