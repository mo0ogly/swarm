# Témoins synthétiques Biba/BLP

D05 compare la même facture avec et sans mandat, avec une règle métier de fixture
de 10 000 centimes maximum en EUR. Le producteur simulé ne crée un objet I1
qu’après validation de la forme, de la règle et des termes du mandat. Le journal
est en mémoire. Les tests relisent la provenance, le digest et l’étiquette.

D05 compares the same invoice with and without a mandate. The fixture business
rule permits at most 10,000 EUR cents. The simulated producer creates an I1
object only after checking shape, the rule and the mandate terms. Tests read back
provenance, the original digest and the classification from an in-memory journal.

Exécuter la recette `tools/verification/recipes/biba-d05-fixture.json` avec
`python3 tools/verification/recipe.py run --recipe … --output …`. Utiliser ensuite
`verify --evidence …`. Les identités, règles et effets de ces fixtures sont
synthétiques. Elles ne qualifient aucun producteur ou parcours déployé.

Run the named recipe with the verification runner and use its verify command to
check the retained evidence. Fixture identities, rules and effects are synthetic.
They do not qualify a deployed producer or runtime path.
