# Relire un résultat Rust après interruption

Le coordinateur choisit une recette du dépôt cible et un dossier externe privé, fiable, stabilisé et déjà conservé. La commande ne lance ni Cargo ni agent. Utiliser Python du même environnement que la recette. Le vérificateur de confiance est le module `recipe.py` voisin de la commande. Aucun code du dossier de preuves n’est chargé.

```sh
python3 -B tools/verification/rust_recipe_readback.py --root "$ROOT" \
  --recipe "$ROOT/tools/verification/recipes/$RECIPE.json" --evidence "$EVIDENCE"
```

Le parcours ciblé est une seule étape `build_storage.py external-run -- test` avec `--lib`, environnement de recette vide et sortie attendue déclarant le compte de tests, le bilan et chaque nom. La commande compare les artefacts vérifiés, les entrées déclarées, le lanceur Python, les arguments et les lignes libtest. Un nom doit correspondre à un nom complet ou à un suffixe de module délimité par `::`. Seul `DECLARED_MATCH` renvoie zéro. Même alors, `execution_authorized` reste faux.

| État | Action du coordinateur |
|---|---|
| ABSENT, INCOMPLETE | Rechercher le producteur et l’état de son exécution. Ne pas dupliquer. |
| OTHER_RECIPE, RUNNER_CHANGED, INPUTS_CHANGED | Retrouver la révision exacte et examiner les écarts. |
| RECORDED_FAILURE, INVALID | Conserver le dossier et diagnostiquer la cause. |
| DECLARED_MATCH | Soumettre la concordance à la revue avec le contexte du build. |

L’absence de JSON valide, une erreur de sortie ou un statut inconnu doivent aussi bloquer la réutilisation. Ne jamais traiter ces observations comme une preuve d’origine, de profil Cargo, d’équivalence des dépendances, de propriété du processus, d’acceptation ou de livraison. Les fichiers doivent rester stables pendant la lecture. Ne pas ouvrir des archives non fiables.

[English](RUST-RECIPE-READBACK.en.md)
