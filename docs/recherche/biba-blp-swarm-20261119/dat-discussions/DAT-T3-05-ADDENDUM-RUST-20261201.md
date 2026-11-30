# DAT T3.05 — Classement des mémoires Rust

L’addendum porte sur le classement dans le moteur Rust à partir du candidat
de base `1366fbe807a119c10540b95bfa38d17e2721933e`. Le DAT historique
T3.05 et la remise R259 restent les références du lot d’origine.

La lecture réutilise le domaine de décision, ses classifications, l’intégrité
Biba et l’expiration existante. Les références retenues sont résolues dans le
Work fourni avec le vérificateur RETEX, avant tout calcul. Une erreur de politique
ou de provenance est rendue avec sa cause. La limite et le temps de décision
restent des entrées de l’appelant.

Le test `derivation_ranking_refuses_withdrawn_ancestry_before_scoring` couvre
une lecture valide, le retrait d’une source derrière un dérivé, l’absence d’appel
au score en cas de refus et la lecture d’une source indépendante après exclusion
de la référence périmée. Le contrôle CI de dérivation sélectionne ce test.

Le responsable données doit encore attribuer l’index vectoriel réel, qualifier
son instantané et contrôler la revalidation au dernier usage. Aucun parcours
mission ou fournisseur n’est activé par cet addendum.
