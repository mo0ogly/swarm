# DAT Q01 — Raccordement du classement au coffre local Rust

Le lot relie les mécanismes de classement et de clés éphémères. Le moteur
contrôle le domaine, les labels, l’intégrité et l’expiration, puis résout la
provenance et consulte le coffre avant tout calcul. Un refus structurel
interrompt le lot avec sa cause. Le nombre de résultats et l’heure de décision
restent fournis par l’appelant.

Le test `derivation_sealed_ranking_admits_only_current_readable_content`
passe par trois états. Deux documents valides à score égal gardent leur
ordre. Une clé retirée arrête le lot avant tout score. Après expiration du
document retiré, le témoin indépendant redevient le seul candidat évalué.

Le moteur retourne les références. Le responsable données doit qualifier
l’inventaire externe, le volume d’entrée et le dernier point de remise.

### Doublons dans le lot de classement

Le moteur refuse deux candidats admissibles pour la même mémoire avant le
calcul du premier score, y compris deux copies sous des clés distinctes.
Le refus reprend `project-memory-selected-twice`. Une entrée expirée est
écartée et la même référence peut rester admissible via une entrée courante.
La recette `project-memory-derivation` vérifie le témoin, le refus et la reprise.
