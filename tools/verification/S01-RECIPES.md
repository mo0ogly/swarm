# Générer les recettes du banc S01

[English](S01-RECIPES.en.md)

`make_s01_recipes.py` écrit le manifeste d'une recette du banc deux lots S01
à partir d'un profil qualifié. Il remplace la copie à la main d'une recette
précédente quand un nouveau binaire est qualifié. Il n'exécute rien : la
recette se lance ensuite avec `recipe.py run` et se relit avec
`recipe.py verify`. Un manifeste généré ne prouve aucun résultat.

## Utilisation

```bash
python3 -B tools/verification/make_s01_recipes.py \
  --id s01a-candidate-v7-rest \
  --profile /run/media/fpizzi/SWARM2/swarm-evidence/s01-e1-profile-07 \
  --bench /run/media/fpizzi/SWARM2/swarm-evidence/s01-e1-bench-v7 \
  --step bench:live-owner --step bench:awaiting-original \
  --output tools/verification/recipes/s01a-candidate-v7-rest.json
```

Chaque `--step` ajoute deux étapes, `prepare-<nom>` puis `case-<nom>`, dans
l'ordre donné.

| Forme | Outil lancé | Nom des étapes |
| --- | --- | --- |
| `bench:CAS` | `s01a_candidate_bench.py --case CAS` | `CAS` |
| `planner-wait` | `p08_planner_wait.py` | `planner-wait` |
| `stale:ATTENDU:NOM` | `p09_controls_stale.py --expect ATTENDU` | `NOM` |
| `waits:ATTENDU:NOM` | `t5_review_waits_for_publication.py --expect ATTENDU` | `NOM` |

Ajoutez `@DOSSIER` pour écrire dans un autre sous-dossier du banc sans changer
le nom des étapes, par exemple `bench:controls-altered@controls-altered-02`
pour un second essai. La préparation écrit dans `prep-<DOSSIER>`.

`--declare-tool NOM` (répétable : `planner-wait`, `stale`, `waits`) déclare un outil
optionnel même si aucune étape ne le lance ; `--declare-all-tools` déclare les trois,
comme le font les recettes écrites à partir du septième binaire.

`--check FICHIER` compare sans rien écrire : code 0 si le fichier contient
exactement les octets générés, code 1 avec la première étape qui diffère.

## Refus

Le générateur s'arrête avec le code 2 et n'écrit rien dans ces cas :

- cas ou attendu inconnu, étape mal formée, nom d'étape ou dossier répété ;
- dossier de profil sans exactement un fichier `swarm-rust-<sha256>`, ou dont
  les octets ne correspondent pas à l'empreinte du nom ;
- `result.json`, `after.json` ou `restored-sources` absent du profil ;
- intrant déclaré absent du dépôt ;
- fichier de sortie existant avec un autre contenu. Il n'est jamais écrasé :
  choisissez un nouvel identifiant ou retirez vous-même l'ancien fichier.

## Intrants déclarés

`s01-recipe-inputs.json` contient la liste commune des intrants déclarés.
`p08_planner_wait.py` et `p09_controls_stale.py` s'y ajoutent seulement quand
une étape les lance. Quand le banc importe un nouveau fichier, ajoutez-le à
cette liste : le générateur vérifie que chaque chemin existe, pas que la
liste couvre tous les imports du banc.

## Vérification et limites

```bash
python3 -B tools/verification/test_make_s01_recipes.py -v
```

Quatorze tests. Ils couvrent la forme générée, les refus, l'absence d'écrasement
et la correspondance des noms de cas, des attendus et des lignes `PASS` avec les
sources des quatre outils. Un test relit chaque recette du dépôt qui a la forme
« préparation puis cas », en déduit les étapes et exige les mêmes octets ; il
n'a pas besoin du volume de preuves, car il reprend le chemin du binaire écrit
dans la recette. Il couvre 21 recettes au 11 décembre 2026 et échoue s'il en
trouve moins de 13. Trois recettes écrites avant la convention de nommage des
dossiers de préparation (`s01a-candidate-awaiting-original`,
`s01a-candidate-negatives`, `s01a-candidate-v2-recheck`) sont exclues
nommément. Un dernier test vérifie en plus l'empreinte des binaires des profils
04 à 06 ; il est sauté, avec un message, si ces dossiers ne sont pas montés.

La recette `p09-controls-stale-red.json` porte l'identifiant
`p09-controls-stale-red-05`, différent du nom du fichier. Cet écart est
conservé tel quel.

Le pilote `gdb` commun prévu avec cet outil n'est pas extrait : modifier
`s01a_candidate_bench.py` et `p09_controls_stale.py` changerait les intrants
déclarés des recettes. Le candidat S01 est fusionné dans `main` (11 décembre
2026), mais son rejeu qualifié reste à faire ; l'extraction attend ce rejeu.
