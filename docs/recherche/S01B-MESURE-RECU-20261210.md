# S01-B — frontière B0 et mesure du reçu de contrôles (T4, porte G-M)

Date : 10 décembre 2026. Branche `claude/s01-e1-progress`. Binaire qualifié
`db5f453ac3dede27585277ea4114821fa8ea190ddd45a94ea8968fa3be2e35d5` (profil
normal, commit `1cb0627d2c`). Étude et mesure ; aucun code moteur S01-B écrit.

## Question

B0 (voir la fiche « Indépendance et original S01-B ») propose de lire et décoder
hors verrou écrivain le reçu privé d'un job de contrôles déjà enregistré
(B-ORIG-01), puis de réutiliser ce calcul sous verrou après une relecture finale
complète. Le plan impose de mesurer avant de développer : B0 a-t-il une valeur
mesurable ?

## Ce que B0 pourrait retirer du verrou, d'après le code

`task_validation/review_evidence.rs::recorded_receipt` fait, dans l'ordre :

| Phase mesurée | Contenu | Sort avec B0 |
| --- | --- | --- |
| `receipt_decode` | Lecture encadrée du reçu de job et décodage | Le décodage peut être pré-calculé ; la lecture finale reste |
| `receipt_originals` | Ligne SQL du job et relecture de chaque reçu d'étape | Reste sous verrou (liaison SQL/Root finale) |
| `receipt_publication` | Comparaison des données publiques de contrôle à la tâche | Seule la part de conversion pure peut être pré-calculée ; sa proportion n'est pas mesurée séparément |
| `receipt_recheck` | Seconde lecture encadrée du même reçu | Reste : c'est la relecture finale |

B0 ne supprime donc aucune lecture finale. Il ajoute une prélecture hors verrou.

## Mesure

Instrument existant, sans modification du moteur : la route protégée
`/api/v1/agent-logs/task-review-files` avec `timing=1` renvoie les durées de
phase d'une lecture nommée. Outil `tools/verification/s01b_receipt_timing.py`,
recette `tools/verification/recipes/s01b-receipt-phases.json`, preuves
`swarm-evidence/s01-b-measure/recipe-06` (PASS, intégrité vérifiée),
`lot-a-05` et `lot-b-05`.

Work préparé par `runtime510_two_lots --stop-after-controls` : deux lots managed
réellement contrôlés, reçus de job de 26 264 et 26 279 octets. Trente lectures
par lot, planification en pause, révision constante (29), aucune collision.
Millisecondes ; la première lecture est donnée à part, les statistiques portent
sur les 29 suivantes.

| Phase | Lot A médiane (min–max) | Lot B médiane (min–max) |
| --- | --- | --- |
| Moteur, total | 17,1 (10,0–24,3) | 18,3 (10,2–24,8) |
| Git | 10,8 (6,3–14,5) | 12,0 (6,7–14,1) |
| Reçu, total | 5,8 (2,2–8,2) | 5,6 (2,2–7,6) |
| — décodage | 0,36 (0,15–0,48) | 0,35 (0,15–0,50) |
| — originaux | 2,4 (0,9–3,2) | 2,5 (0,9–3,3) |
| — publication | 2,1 (0,7–3,3) | 2,1 (0,8–2,6) |
| — relecture | 0,34 (0,12–0,41) | 0,30 (0,13–0,43) |
| Instantané du Work | 0,28 | 0,28 |
| Soumission | 0,18 | 0,22 |

Première lecture : moteur 12,9 et 12,1 ; reçu 2,2 et 2,2.

## Conclusion

À cette taille de reçu, la part que B0 pourrait déplacer hors verrou est bornée
par le décodage (≈ 0,35 ms) plus une fraction non mesurée de la phase
publication (≤ ≈ 2,1 ms), soit moins de ≈ 2,5 ms par lecture, contre une
prélecture ajoutée et un contrat de garde nouveau (copie possédée, liaison au
Root, matrice mutation/substitution/fermeture). Aucune valeur mesurable ne
justifie ce contrat ici. **T5 (réalisation de B0) n'est pas engagé.**

Condition de reprise : un reçu d'un ordre de grandeur plus gros (sorties de
contrôle volumineuses, borne `validation_output_limit`), ou une attente de
voisin mesurée sous verrou écrivain. B1 (supprimer la lecture finale) reste non
résolu et hors périmètre.

## Limites

- Chemin lecteur, hors transaction d'écriture : ce sont les coûts de phase du
  code partagé, pas la durée de tenue du verrou ni l'attente d'un voisin.
- Une machine, une taille de reçu, cache disque chaud après la première lecture.
- La dispersion (min–max) est large ; aucun seuil ni gain n'est annoncé.
- Même session que le développement ; pas de revue indépendante.

## Échecs conservés et constats

Cinq lancements de la recette ont échoué avant le sixième, tous conservés sous
`swarm-evidence/s01-b-measure/` :

1. `recipe-01`, `recipe-02` : lecture refusée `review-revision-conflict`. Cause
   réelle : le serveur web embarque un conducteur qui fait avancer le Work
   préparé (`planning.claim` puis `planning.rejected`). Un premier diagnostic
   (« mauvaise source de révision ») était faux.
2. `recipe-03` : recette vidée par une réécriture fautive de l'outilleur ; rien
   n'a tourné.
3. `recipe-04` : la fixture partagée de préparation a échoué sur une lecture SQL
   en lecture seule croisant une écriture du moteur (`database is locked`).
   Observé une fois sur douze préparations ce jour-là. À traiter par le
   propriétaire de `tests/rust_mission_report_relay.py`.
4. `recipe-05` : le serveur web s'est arrêté pendant la mesure
   (`web-conductor-after-http`) : son rôle « contrôles » a croisé une nouvelle
   révision écrite par son rôle planificateur
   (`task-validation-revision-conflict`) et tout refus de rôle est fatal.
   **Constat ouvert P-09**, préexistant au correctif P-07 (même contrôle de
   révision avant). Contournement de mesure : mettre la planification en pause
   par l'opération publique.
