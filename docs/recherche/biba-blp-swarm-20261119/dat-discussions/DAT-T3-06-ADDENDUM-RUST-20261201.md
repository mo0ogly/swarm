# DAT T3.06 — Clé éphémère d’une mémoire dans le moteur Rust

Ce lot utilise le coffre en mémoire du moteur. Le corps d’une version exacte
est chiffré avec une clé propre et sa référence canonique est authentifiée.
La politique de lecture et les dépendances transitives sont contrôlées avant
l’accès à la clé. Le retrait détruit la clé locale attribuée au chiffré.

Le test de dérivation `derivation_sealed_memory_refuses_stale_source_and_isolates_key_withdrawal`
couvre deux corps distincts, le refus d’une référence substituée, le retrait
d’un ancêtre, l’ouverture du témoin indépendant et le retrait de sa clé.

Le responsable données doit qualifier l’origine des labels, le coffre réel,
l’index, les copies et la remise au destinataire. Ce lot ne modifie pas le
format de stockage de Work. La preuve R262 reste historique.
