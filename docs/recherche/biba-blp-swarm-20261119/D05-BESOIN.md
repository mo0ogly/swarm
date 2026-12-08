# D05 Sas d’intégrité de la préparation

## Besoin initial

T1.09 et T1.10 demandent de séparer la validation de forme, l’endossement
métier et l’adoption. Dans le scénario de la facture, le sas traite la sortie
de l’extraction comme un candidat et vérifie son schéma fermé. Une décision de
promotion exige un producteur protégé, des preuves métier et un mandat portant
sur le candidat exact. Le nouvel objet conserve le label de confidentialité
et la trace de la décision et de ses sources.

Le dossier de recherche local du 19 novembre consigne cette exigence dans
`DIRECTIVES.md`, D05, et dans les passages T1.09 et T1.10 de `RECHERCHE.md`.
Le dépôt versionne le [DAT T1.09](dat-discussions/DAT-T1-09.docx) et le
[contrat du pilote de facture Q04](../../architecture/Q04-INVOICE-DRAFT-PILOT.md).

## Incrément moteur et vérification

Le contrôle de cohérence de la première adoption dans le moteur Rust est
l’incrément attribué. Un tour répondant aux autres préconditions doit avoir le
même statut `answered` dans la colonne et dans le corps. Le producteur Rust
écrit ces deux valeurs depuis le même tour. La finalisation Go historique
(`823479b318ead75513dc7bb70cbf002aa04dda51`,
`internal/engine/prephase_dialogue.go:461–504` et
`internal/engine/prephase_budget.go:107–129`) fait de même. L’arrêt Go
pouvait mettre à jour uniquement la colonne d’un tour actif. Les tours actifs
demeurent inéligibles à l’adoption.

La régression Rust crée un tour par le producteur réel dans une fixture inerte
et exerce `use-proposal`. Les témoins natif et au format historique adoptent
leur proposition. Avec seulement le statut du corps modifié, le moteur renvoie
`preparation-dialogue-row-status-mismatch` et la préparation, l’historique des
documents et les reçus restent identiques. Après restauration exacte, le même
événement crée un document et un reçu avec un seul incrément de révision.
Le rejeu restitue ce reçu sans écriture. Les témoins BLP existants vérifient
l’adoption et le rejeu avec et sans admission appariée.

Le contrôle des deux statuts est un invariant de stockage. Le refus statique
est propagé avant la conversion en commande d’écriture et avant le reçu,
avec les chemins existants de finalisation SQL et de rollback. La règle
métier et la qualification opérationnelle du récepteur relèvent des livraisons
T1.09 et Q04. Le détail du contrôle moteur est documenté en
[français](../../architecture/BELL-LAPADULA.md) et en
[anglais](../../en/BELL-LAPADULA.md).

La CI cible les cas D05 et BLP dès l’admission du répertoire de fixture. Elle
vérifie ensuite le parcours Admin existant. Le parcours navigateur distingue
l’ouverture de la boîte des journaux, leur chargement et une erreur de
chargement affichée. Ces étapes restent requises pour la fusion.
