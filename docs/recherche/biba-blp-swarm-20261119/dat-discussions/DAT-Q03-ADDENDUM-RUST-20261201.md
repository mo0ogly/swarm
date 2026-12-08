# DAT Q03 — Transmission Rust collecteur, validateur et exécuteur

Le module de fixture `q03_git_handoff` réemploie le décodeur strict et la
canonicalisation PAEA. Il conserve l’identité du collecteur, les sources et
les empreintes de l’entrée Git et de l’action. La revue positive possède sa
propre identité, sa révision, sa date d’expiration et son empreinte de preuve.
L’exécuteur doit présenter au dernier usage le contexte et l’accord courants.
La comparaison et la séparation des rôles précèdent l’appel au récepteur.

Les tests vérifient l’entrée valide, le refus d’un champ inconnu, la provenance
absente, les octets remaniés, la permutation des rôles, une revue supplantée et
l’expiration de l’accord et la source modifiée. Le témoin observe un seul changement de
référence dans la fixture. La recette est `biba-q03-git-role-handoff`.

Le responsable du récepteur reste propriétaire des mandats réels, du verrou
d’autorité, de l’observation indépendante et du rapprochement après un effet
incertain. Le chemin Git natif garde sa protection existante.
