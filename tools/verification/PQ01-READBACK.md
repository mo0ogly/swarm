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
Le [lanceur dédié](launch_pq01_readback.py) réutilise la garde du lecteur
avant toute création. Son propre environnement doit déjà désigner un même
dossier privé existant sous SWARM2/tmp par les trois variables. Le responsable
fournit aussi un identifiant neuf de 32 chiffres hexadécimaux minuscules,
conservé avant appel pour retrouver les sorties même si le retour est perdu.
Il protège les sources, la politique, les dossiers et les originaux contre
les autres écrivains. Une demande explicite porte sur une seule lecture.

Depuis la racine du dépôt, après admission uniquement, sans redirection locale,
utiliser la première ligne pour une relecture. La seconde est une commande
distincte de tests sous contrôle des sorties par le responsable de recette.

```sh
python3 -IB tools/verification/launch_pq01_readback.py "$PQ01_OUTPUT" "$PQ01_RESULT_SHA256" "$PQ01_TAG"
python3 -IB -m unittest discover -s tools/verification -p 'test_*pq01_readback.py' -v
```

Le lanceur refuse les noms occupés et vérifie le résultat épinglé avant
création. Il crée sous `tmp/` et `swarm-evidence/` deux dossiers privés
`readback-$PQ01_TAG`. Le premier sert de répertoire courant et de temporaire
unique à l’enfant. Le second contient uniquement `stdout` et `stderr` (0600).
Il prévoit initialement six blocs disponibles au-delà de la réserve pour les
deux répertoires, la croissance des parents et les deux flux. Ce calcul ne
garantit pas le coût des métadonnées. Le lanceur contrôle de nouveau la place,
conserve les descripteurs, synchronise et relit les sorties. Il ne modifie
pas le lanceur partagé. Il n’exécute aucun fichier archivé. Il attend un PASS de la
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
Le lanceur reste silencieux. Son code 0 exige le code enfant 0, un seul résumé
JSON conforme aux comptes ci-dessus et au SHA fourni, et stderr vide. Son code
2 laisse la tentative non confirmée. Pour l’enfant, le code 1 signale un refus par phase
sur la sortie d’erreur admise. Le code 2 signale un contrôle incertain, sans
diagnostic garanti, même si un résumé a déjà été écrit.
Toute erreur ou absence de sortie laisse le contrôle ouvert. Préserver les
originaux, y compris les résultats FAIL, et examiner la première divergence
sans rejouer la tentative. La vérification repose sur des dossiers protégés
contre les modifications concurrentes. Elle ne démontre ni l’indépendance
des observateurs, ni la reprise Desktop, ni PRE-02.

Les [trois cas du lanceur](test_launch_pq01_readback.py) couvrent en mémoire
le refus sans création ni lancement, le résultat épinglé et le retour incertain.
La qualification sur le support réel reste ouverte.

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

Use the first command for one explicitly requested readback. The parent
requires an existing private temporary directory under SWARM2/tmp in all
three variables. Record a fresh 32-character lowercase hexadecimal tag before
invocation. The dedicated launcher checks admission and the pinned result
before creation, rejects collisions and keeps both `readback-$PQ01_TAG`
directories. The child uses the new directory under tmp as cwd and for all
three temporary variables. The sibling under swarm-evidence contains only
distinct stdout and stderr files (0600). Initial headroom covers six blocks
for two directories, parent growth and two streams. Metadata costs can vary.
The parent rechecks capacity, holds descriptors through sync and reread and
never invokes a shell. There is no automatic integration with the shared runner.
The silent parent returns 0 only for child exit 0, empty stderr and one matching
JSON summary including counts and pinned digest. Parent exit 2 is unconfirmed.
Child exit 1 indicates a phase-only refusal on stderr. Child exit 2 leaves the
outcome uncertain even if output exists. Preserve partial directories, inspect
both streams and never retry automatically. Protect test output separately
when using the second command.

Three launcher checks cover refusal before creation or launch, result pinning
and uncertain returns in memory. Qualification on the actual volume is open.
The six reader checks cover reserve policy and capacity boundaries,
case totals, locator and seal pairing, empty
directories as declared in the stream, and payload attribution. The first
command requires an official PASS, matching current inputs and the exact schedule
above. It checks unique attempt names, reopens originals without following links,
verifies canonical contents and digests, and checks them again before returning
aggregate counts. Bridge cases publish nothing. Refusals after publication must
retain the original. A changed schedule requires review. On any failure or lost
output preserve all originals and reconcile without replay. No archived code is
executed. Integrity does not establish trusted provenance, observer independence,
Desktop recovery or PRE-02.
