# PQ01 · Rapprochement des témoins de recette / Fixture evidence readback

## Français

Le [contrôle en lecture seule](pq01_readback.py) complète la vérification
du [lanceur](recipe.py) pour [pq01-desktop-readers](recipes/pq01-desktop-readers.json).
Le lanceur vérifie les artefacts internes et les fragments demandés dans les
sorties. Les dossiers de témoins restent à côté de la recette sur SWARM2.
Le contrôle rapproche leurs originaux des lignes produites par
[fixture et seal](../../.claude/skills/reprise-mandat/scripts/test_desktop_reader.py#L153).
Il est préparé en source et reste à qualifier.

### Conditions et appel

Swarm 00 conserve la décision de lancement, le manifeste et la revue.
Lancer uniquement après une recette autorisée terminée, sans autre écrivain.
Conserver le même checkout, les entrées locales du lanceur et la version du
vérificateur. Comparer les empreintes des sources à la remise revue. Le contrôleur
fournit le chemin canonique du dossier privé de sortie sous
`/run/media/fpizzi/SWARM2/swarm-evidence/` et le SHA-256 de `result.json`
conservé séparément à la réception. Recalculer ce dernier depuis la seule
copie à vérifier ne prouve pas sa provenance.

Réutiliser la politique opérateur du lanceur, le volume ext4 rw
`569185ea-9043-4407-a987-83c4bb83ac22` et la réserve la plus stricte,
au moins 10 Gio après sorties sur l’hôte, le dépôt et le volume. La valeur
opérateur doit être un entier strictement positif. Une valeur de 2 000 000 000
octets donne donc 10 Gio effectifs sans changer la configuration. Le contrôle
mesure les blocs disponibles pour l’utilisateur avant et après lecture et
avant et après écriture du résumé ou du diagnostic, avec arrondi au bloc
supérieur avant écriture. Ces mesures ne réservent pas physiquement l’espace.
Garder les descripteurs
ouverts. Le lanceur place TMPDIR, TMP et TEMP dans le même dossier privé neuf
sous SWARM2/tmp et conserve les sorties sous swarm-evidence sans repli.
Pour la CLI de rapprochement, le responsable prépare deux fichiers ordinaires
vides distincts privés (0600), seuls dans un nouveau dossier privé directement
sous swarm-evidence, hors recette et hors préfixe réservé `pq01-`. Il fournit
ces fichiers déjà ouverts sur les descripteurs 1 et 2. Aucune redirection
improvisée en shell. Les deux lignes donnent les arguments depuis la racine
du dépôt sous lanceur admis uniquement. Le lanceur doit également protéger
les sorties des tests. Aucune intégration automatique au lanceur partagé.

```sh
python3 -IB -m unittest discover -s tools/verification -p test_pq01_readback.py -v
python3 -IB tools/verification/pq01_readback.py "$PQ01_OUTPUT" "$PQ01_RESULT_SHA256"
```

Le second appel n’exécute aucun fichier archivé. Il attend un PASS de la
recette officielle et compare le manifeste, les entrées courantes et les
trois sorties dans leur ordre. Chaque paire d’ouverture et de clôture doit
désigner une tentative unique. Le contrôle rouvre les dossiers sans suivre
de lien, compare les SHA-256 aux octets canoniques, vérifie la tentative et
les identités de fixture, puis relit les originaux. Les totaux ci-dessous
sont des attentes déduites des boucles de la version courante. Une évolution
des scénarios impose de revoir aussi leur ordre et leurs attentes.

| Étape / Step | Tentatives / Attempts | Témoins / Witnesses | Vides / Empty |
| --- | ---: | ---: | ---: |
| desktop-reader | 16 | 16 | 0 |
| desktop-bridge | 9 | 0 | 9 |
| desktop-pipeline | 40 | 26 | 14 |
| Total | 65 | 42 | 23 |

Le pont seul ne publie rien. Un refus après publication doit conserver
l’original, y compris si le retour a été perdu. Un dossier vide est attendu
uniquement dans les cas prévus par [les scénarios](test_pq01_readback.py).
Exiger le code 0 et le résumé JSON relu. Le code 1 signale un refus par phase
sur la sortie d’erreur admise. Le code 2 signale un contrôle incertain, sans
diagnostic garanti, même si un résumé a déjà été écrit.
Toute erreur ou absence de sortie laisse le contrôle ouvert. Préserver les
originaux, y compris les résultats FAIL, et examiner la première divergence
sans rejouer la tentative. La vérification repose sur des dossiers protégés
contre les modifications concurrentes. Elle ne démontre ni l’indépendance
des observateurs, ni la reprise Desktop, ni PRE-02.

## English

The read-only checker supplements the official launcher by matching the three
captured stdout streams against separate, retained fixture directories. Source
preparation only. Swarm 00 owns launch admission, the manifest and review.
Use the commands above from the same reviewed checkout after an authorized
run has ended. Supply the canonical private output path under SWARM2/swarm-evidence
and a separately retained SHA-256 of result.json. Protect inputs and evidence
from other writers. Use the approved ext4 rw volume and UUID above, keep
descriptors open and apply the stricter operator reserve with at least 10 GiB
remaining on the host, checkout and held volume. Validate a positive integer
policy before taking the maximum, so 2,000,000,000 bytes yields 10 GiB without
changing configuration. Check available blocks before and after readback and
output, rounding pending bytes up to whole blocks. This cannot reserve space
against concurrent writers. Pin all three temp variables to one fresh private
directory under SWARM2/tmp. Retain outputs under swarm-evidence without fallback.

The commands above are argument lists for an admitted launcher only. Protect
test output separately. For the readback CLI supply descriptors 1 and 2 as
distinct empty private regular files (0600), alone in a fresh private direct
child of swarm-evidence outside the recipe and reserved `pq01-` prefix.
There is no automatic integration with the shared runner. Require exit 0 and
the reread JSON summary. Exit 1 indicates a phase-only refusal on stderr.
Exit 2 leaves the outcome uncertain even if output exists.

The six in-memory checks cover reserve policy and capacity boundaries,
case totals, locator and seal pairing, empty
directories as declared in the stream, and payload attribution. The second
command requires an official PASS, matching current inputs and the exact schedule
above. It checks unique attempt names, reopens originals without following links,
verifies canonical contents and digests, and checks them again before returning
aggregate counts. Bridge cases publish nothing. Refusals after publication must
retain the original. A changed schedule requires review. On any failure or lost
output preserve all originals and reconcile without replay. No archived code is
executed. Integrity does not establish trusted provenance, observer independence,
Desktop recovery or PRE-02.
