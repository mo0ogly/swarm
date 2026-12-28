# RED02-B · réception de la copie autorisée

Banc de réception Linux pour la fixture publique `AZUR`. Le point d’entrée crée un répertoire privé neuf et lance une seconde instance du même exécutable. A et B héritent chacun d’une extrémité d’une paire de sockets Unix anonyme. Seuls les quatre octets de fixture peuvent être admis par la porte du scénario nominal. Le canal reste ouvert pour B pendant le second appel à la porte du scénario de perte d’accusé.

```mermaid
sequenceDiagram
    participant A as A · porte du candidat RED02
    participant B as B · processus enfant
    participant C as Contrôleur hors ligne
    A->>A: Vérifier les deux signatures, la portée et l’intention
    alt Autorisation refusée
        A-->>B: Fermer le canal sans écriture
        B->>B: Journal complet, zéro octet
    else Autorisation admise
        A->>B: Écrire les octets admis
        alt Observation partielle
            B->>B: Journaliser le préfixe et quitter
        else Observation complète
            B->>B: Lire, calculer SHA-256, synchroniser le reçu
            alt Accusé perdu
                B-->>A: EOF sur le retour seul
                A->>A: Soumettre la même autorisation, intention déjà consommée
            else Succès
                B-->>A: Accusé K
            end
            A-->>B: Fin d’émission
            B->>B: Journaliser les totaux et la fin de lecture
        end
    end
    C->>C: Rapprocher les deux journaux, les PID et la fixture attendue
```

## Exécuter un scénario

Depuis la racine du dépôt, avec les dépendances verrouillées déjà en cache et Rust installé, donner un chemin encore absent dont le parent existe.

```sh
cargo run --offline --locked --manifest-path rust/Cargo.toml -p swarm-engine --example red02_b_process -- exact ./run-red02-b
python3 tools/verification/red02/process/check.py ./run-red02-b exact
```

Modes disponibles : `exact`, `refused`, `refused-ed`, `refused-ml`, `ack-loss` et `incomplete`. Les deux refus de signature emploient chacun une moitié étrangère sur le même message signé de test. La porte commune aux deux exemples RED02 vérifie Ed25519 **et** ML-DSA-65 sur le même domaine terminé par NUL et le même JSON d’autorisation, avec la clé du propriétaire de la fixture.

## Lire les preuves

A conserve dans `a.jsonl` son PID, celui de l’enfant, l’admission ou le refus, la longueur écrite, l’état de l’accusé et le résultat de la seconde admission. B produit seul `b.jsonl`, avec son PID, les octets lus en hexadécimal, leur longueur et leur SHA-256 pour chaque livraison complète. Sa dernière ligne `complete` prend en compte toutes les lectures jusqu’à EOF. Avec `incomplete`, B ne lit que le préfixe de deux octets. L’opérateur retrouve les erreurs du parent sur stderr et les erreurs de l’enfant dans `b.stderr`.

Le contrôleur lit directement les deux journaux. Son code 0 confirme le résultat complet attendu du scénario, 1 signale une contradiction, et 2 une observation incomplète. Le statut de sortie du producteur indique la fin du scénario, indépendamment du verdict. Les effets après redémarrage, la provenance de journaux fournis par un tiers, l’intégration moteur et la livraison à un service externe sont hors de portée de ce banc local. Les deux processus partagent un utilisateur système.

## Recette nommée

```sh
python3 tools/verification/recipe.py run --recipe tools/verification/recipes/red02-b-process.json --output ./proof-red02-b
python3 tools/verification/recipe.py verify --evidence ./proof-red02-b
```

Le lanceur de tests affiche le répertoire des journaux bruts. La variable facultative `RED02_B_EVIDENCE` fixe ce chemin pour une remise. Le répertoire doit être neuf. La recette vérifie aussi les quatre tests historiques du code d’admission refactoré.
