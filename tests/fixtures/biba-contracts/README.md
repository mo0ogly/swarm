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

D06 vérifie le champ projeté et sa destination. Un champ interdit produit le
même diagnostic pour deux secrets différents. D07–D08 vérifie l’accord simulé
au point d’engagement et relit un registre inerte. La recette couvre l’expiration,
la révocation et la modification de destination. Elle exerce la répétition
séquentielle, avec un seul enregistrement.

D06 checks the projected field and its destination. A request for a forbidden
field returns the same error for two different secret values. D07–D08 checks
simulated approval at the engagement boundary and reads an inert ledger. The
recipe covers expiration, revocation and changed destination. Sequential replay
retains one record.

Recette / Recipe: `tools/verification/recipes/biba-d06-d08-fixture.json`.

D09 compare la chaîne observée à une référence d'événements fixée par la
fixture. D10 observe exactement les identifiants transmis au classeur et
refuse les dérivés orphelins. D12 lie un reçu aux octets du descripteur, au
prédicat et aux vecteurs exacts. Le descripteur n'est pas un exécutable.

D09 checks the observed event chain against the fixture reference. D10 observes
the exact identifiers sent to the ranker and rejects orphaned derivatives.
D12 binds a receipt to descriptor bytes, the predicate and the exact test
vectors. The descriptor is not an executable.

Recette / Recipe: `tools/verification/recipes/biba-d09-d12-fixture.json`.
