# Reviewer natif Rust : contrat actuel

Le statut courant partagé par la CLI et le cockpit couvre la première
tentative en dépôt géré. Il lit l’avis d’une tâche soumise via les mêmes
preuves que l’aperçu de publication. Un avis favorable attend encore la
publication. Une acceptation publiée est vérifiée via les preuves courantes
de la tâche et de ses dépendances. Les refus de preuve gardent leur cause.
La lecture ne relance pas le vérificateur. Les reprises et certains états
intermédiaires de revue restent hors de cette projection.

Les preuves natives décrites ici ciblent Linux ; aucune équivalence entre
plateformes n’est établie.


Le processus privé de revue fixe `TMPDIR` à son espace I0 vérifié. Le dossier
temporaire hôte configuré ne devient pas un espace d’écriture du fournisseur.
Les chemins du compte et la politique réseau gardent leurs contrôles existants.

## Contrôle géré en lecture seule à entrées déclarées

L’opérateur peut employer `schema_version: 2` avec `task validation-preview`
et `task validate` pour un candidat géré qui a déjà un point de contrôle et
un seul contrôle enregistré à entrées explicites. L’aperçu expose
`declared_candidate_inputs`. Le moteur compare ces fichiers réguliers au
point de contrôle Git et vérifie séparément le rapport conservé. Ce parcours
ne recrée pas le candidat et ne parcourt pas la copie complète.

Le processus privé Linux donne accès en lecture aux inodes vérifiés du
candidat. Le listage, les autres fichiers du candidat et les écritures sont
refusés. Les sorties et le runtime hôte en lecture seule restent disponibles
comme auparavant. Une entrée absente, modifiée, redirigée ou non déclarée fait
échouer le contrôle. La version 1 couvre les dépendances implicites et les
copies modifiables. La demande et l’empreinte de source lient le mode au job.
La revue réutilise les entrées du job. La publication conserve sa vérification
d’intégrité du candidat complet et ses contrôles d’approbation.

## Périmètre réellement disponible

Les aperçus, le contrôleur reviewer, le lecteur de contexte, la publication et
la réconciliation sont compilés dans le profil Rust normal depuis le lot162.
`task review` exécute le fournisseur configuré via le helper privé du même
binaire ; les tests utilisent exclusivement des programmes inertes locaux.
Les routes Web de lancement reviewer restent à porter. Le planner natif peut
agir depuis une revue passed courante vérifiée (lot165), clore des périmètres
natifs sous les preuves du lot166, et reprendre la même tâche depuis une demande
de correction native courante (lot168). Le conducteur global, les autres routes
de reprise et les autres protocoles restent partiels. Aucun résultat ne prouve une installation utilisateur, un jugement
indépendant réel, une identité de modèle authentifiée ou une acceptation de travail
utilisateur réel. L’acceptation explicite de tâche native est vérifiée sur fixtures
dans le lot164 décrit ci-dessous ; elle n’est pas une acceptation globale.
La qualification162 porte sur les entrées compilées figées ; elle exclut les
apports télémétrie concurrents conservés dans le checkout et l’interface installée.

| Parcours | Comportement |
| --- | --- |
| `task review-preview` | Lecture seule : contrôles natifs et configuration courante |
| `task review-inputs` | Lecture seule : originaux complets, prompt privé et empreintes |
| `quotas show/preview/apply` | Limites de mission et délai reviewer ; écriture explicite par apply |
| `engine-settings show/describe/preview/apply` | Politiques globales sauvegardées ; preview ne modifie rien |
| `ReviewOutputStream::from_saved_settings` | Décodage sous politique sauvegardée ; aucun processus |
| `planning claim` puis `planning call-preview` | Sélection et préparation du contexte normal vérifié ; pas de modèle |
| `planning decide` avec revue native | Actions existantes sous preuve passed courante ; historique/non-verdict et autres spécialisations restent non autorisants |
| `task review WORK --input FILE` | Claim/réserve puis un appel privé, original et avis/non-verdict ; jamais acceptation |
| `task review-reconcile REVIEW_ID` | Remise de l’original connu ou rejeu historique ; aucun nouvel appel |
| `task review-retire-stale REVIEW_ID` | Sortie explicite non verdict d’un original sain devenu périmé ; aucun nouvel appel |

Les deux aperçus de tâche prennent `schema_version`, `event_id`,
`expected_revision`, `task_id`. Une identité d’acteur ou commande affirmée par
l’appelant n’est pas une autorité. L’aperçu public refuse une revue déjà en cours ;
la relecture interne n’autorise que l’exacte revue liée au job normalisé.

Le parent vérifie le dossier à la réservation. Au démarrage, il réutilise les
données de planification. Il enregistre l’auxiliaire puis lui permet d’entrer
dans son contrôle d’admission privé après vérification de son identité, de la
racine, de la réservation, du financement, du bail, des réglages et de l’échéance
initiale. L’auxiliaire reconstitue et compare le dossier courant, vérifie la
route et l’exécutable et vérifie encore l’échéance avant d’exécuter le fournisseur.
Le ticket reste lié à son échéance d’origine.

```mermaid
sequenceDiagram
    participant P as Moteur parent
    participant A as Auxiliaire enregistré
    participant F as Fournisseur
    P->>P: Vérifier le dossier et réserver
    P->>A: Vérifier l’identité et ouvrir l’admission privée
    A->>A: Revérifier les sources, la route et l’échéance
    alt Tous les contrôles passent
        A->>F: Exécuter dans le périmètre autorisé
    else Refus
        A-->>P: Diagnostic, puis clôture selon le reçu
    end
```
Si un auxiliaire déjà récolté échoue avant tout octroi, son reçu d’origine
peut clore exactement cette réservation comme non-verdict. Le rapport et
le candidat restent attribués, le quota consommé reste enregistré.
La recette `native-reviewer-pregrant-recovery` vérifie la forme acceptée
et les refus, avec une cible Cargo préalablement admise.

## Correspondance des contrôles natifs

Avant conversion publique, lecture de l’original et rejeu, le moteur vérifie
la correspondance complète entre politique enregistrée, créneaux ordonnés du job
et résultats observés : versions de reçu, nombre de contrôles, job original,
ordinal, identifiants uniques, nom du contrôle et arguments exacts. Un résultat
d’une autre commande refuse avec `task-validation-receipt-slot-source-changed` ;
il ne devient pas un succès ni un artefact public bloqué plausible. Les échecs
cohérents et contrôles non tentés restent des observations bloquées conservables.
Un résultat absent ou infructueux sans indicateur d’échec refuse, pour éviter
un état bloqué sans incident attribué au contrôle.
Un succès exige aussi un processus tenté, une permission enregistrée et un
créneau observé à l’état permis, en plus du wait et des résultats existants.

Ce contrôle de données ne remplace pas les empreintes, lignes SQL, permissions,
identités et preuves de fin réelles. Il ne crée aucun avis indépendant ou droit.
Le préflight cumulatif S2 reste distinct : le futur contrôleur devra mapper ses
clés de transport aux tâches/contrôles d’origine et lier le candidat physique et
les politiques normalisées. Ce raccordement reste gardé, non réalisé ici.
Après une incohérence, conserver les originaux et réconcilier par le parcours
existant après réparation de la cause ; aucune réécriture du reçu pour accepter.

## Origine des nouveaux jobs de contrôle

Chaque nouveau job de contrôle enregistre, dans la même transaction que le job
et le Work, une ligne scalaire `native_validation_source_origins` : source
observée, empreinte des contrôles normalisés et liaison éventuelle au candidat.
L’empreinte du job combine ce domaine d’origine puis l’autorité de mission
existante. Les permissions, la publication et les lecteurs de revue réutilisent
ce même calcul. Supprimer ou modifier la ligne ne reconstitue pas l’empreinte
d’un nouveau job. Il ne s’agit ni d’un droit, ni d’une authentification du modèle.

Le reçu privé de job **version 2** conserve `source_origin` et `effective_policy`.
Le lecteur exige leur présence ; la conversion pure vérifie déjà la politique
effective contre son empreinte. Le lecteur Root vérifie aussi la ligne SQL puis
le domaine du job avec l’autorité enregistrée. Les anciens
reçus privés **version 1** omettent ces deux champs ; leur encodage et leur base
historique sont conservés, sans backfill à la lecture. Un reçu v2 incomplet ne
peut pas devenir un reçu historique. Le JSON public conserve son schéma existant.
Erreurs de schéma, type, empreinte, origine manquante ou contenu différent restent
des refus typés ; un échec d’écriture exige le rollback du caller et ne prouve pas
l’absence de lignes déjà stagées. Rejeu et réconciliation ne créent pas de nouveau
contrôle pour remplacer un original incomplet.

La liaison de candidat est **absente pour le parcours ordinaire livré**. Le
contrôleur géré S2 reste gardé : témoins physiques, plan de cohorte, revue complète
et publication du candidat sont encore à raccorder. Les observateurs de source
et les empreintes ne confinent pas un processus hostile du même utilisateur.

### Reçus cumulatifs privés : producteur et lecteur v3

Le lecteur accepte une variante privée v3 conservant le candidat complet, donc
les politiques originales/normalisées de chaque tâche et tous les créneaux.
`controls_sha256` lie le plan complet ; `candidate_binding_sha256` lie la préimage
du checkpoint entier. Le lecteur vérifie ces contenus, la ligne SQL originale et
le domaine du job, puis les créneaux/résultats. Une réécriture cohérente du JSON
avec de nouvelles empreintes ne remplace pas l’origine enregistrée.

| Reçu privé | Origine | Politique effective séparée | Candidat complet |
| --- | --- | --- | --- |
| v1 historique | absente | absente | absent |
| v2 ordinaire | présente, sans liaison candidat | présente | absent |
| v3 cumulatif | présente, avec liaison candidat | absente, plan dans le candidat | présent |

Toute combinaison mixte ou version inconnue refuse, sans downgrade ni backfill.
Les reçus v1/v2 gardent leurs octets et le producteur ordinaire reste v2. Le
lecteur ordinaire utilisé par les permissions/revues exige explicitement une
liaison candidat absente ; le producteur géré utilise un parcours source distinct
qui vérifie la préimage complète, le plan courant et l’instance Root réelle.

Exemple de **fixture de données**, pas d’exécution gérée : tâche A acceptée et B
courante ont chacune un contrôle `check`. Les clés de transport diffèrent, les
noms restent conservés et aucun plafond agrégé de politique n’est ajouté. Si A
échoue et B réussit, les contrôles publics restent ceux de B mais l’état global
est `blocked`, avec tâche/contrôle/transport de A dans les échecs. Le reçu privé
conserve les deux observations. La conversion exige aussi des arguments de
commande non vides et sans NUL ; deux valeurs invalides identiques ne valent
pas une preuve d’exécution.

Le lecteur compare la forme normalisée aux seules transformations du normaliseur
(trim, retrait d’autorité, résolution positive d’un délai initialement nul), sans
recharger des limites actuelles ni les inventer pour l’historique. L’appartenance
à la cohorte réelle et la normalisation sous les réglages enregistrés doivent
encore être établies au claim. Les empreintes et DTO ne prouvent ni permission,
ni propriétaire natif, ni descripteurs ouverts, ni intégrité Git courante.
**Root refuse encore le lancement géré : producteur du job cumulatif, permissions,
revue finale complète et publication restent à raccorder.** Les gardes physiques
et le plan existent en composants privés ; ce lecteur ne les active pas.

## Originaux, politiques et capture

Le prompt comprend la tâche sélectionnée, le rapport soumis canonique,
l’éventuel livrable Markdown différent déclaré sous `docs/`, le reçu des contrôles
natifs et les sorties complètes explicitement partageables. Les liens Markdown
ne sont pas suivis ; les données privées non autorisées ne sont pas ajoutées.
Rapport modifié, document déclaré manquant, image PNG/JPEG requise ou fenêtre
client positive non portée refusent. Une sortie partielle reste attribuée comme
telle, jamais une citation complète. Le compte et la somme des matériaux incluent
les sorties citées séparément du reçu ; le prompt inclut workflow et échappement
JSON. Aucun contenu n’est tronqué pour faire passer un plafond.

| Politique | Source persistée et sémantique |
| --- | --- |
| Contexte/fichiers/sources reviewer | Mission, éditeur des plafonds : zéro retire le plafond supplémentaire ; absence exige configuration |
| `review_delivery_max_bytes` | Réglages globaux : zéro interdit un fichier non vide ; null retire ce plafond |
| `review_response_max_bytes` | Réglages globaux v29, groupe Qualité et revue : zéro interdit le non-vide ; null initial explicitement illimité ; ancienne absence exige adoption |
| `review_timeout_seconds` | Quotas de mission, champ de requête à la racine : zéro retire le délai total ; omission/null préserve la valeur |
| `agent_capture_max_bytes`, `agent_capture_max_lines` | Réglages globaux : budget combiné stdout/stderr ; zéro ne retient aucun contenu, null retire le plafond concerné |
| Poll, grâce, drain, startup et stockage | Politique globale sauvegardée commune ; aucun second plafond local de reviewer |

Ces politiques utilisent leurs validations communes et surfaces Admin/API/CLI
existantes ; leur adoption ne mesure ni coût réel ni capacité effective du modèle.
Le navigateur refuse les entiers non exactement représentables sans imposer ce
plafond métier aux API/CLI. Les durées non représentables par l’horloge refusent.

La capture retient des préfixes sous les budgets combinés, mais compte et hache
tous les octets observés, même après troncature volontaire. Les lignes inachevées
continuent entre chunks, séparément par pipe ; le budget suit l’ordre observé,
sans inventer un ordre temporel global stdout/stderr. Dépassement de représentation,
allocation, IO ou parsing est un échec distinct de cette troncature. Tous les
bytes stdout alimentent le décodeur sous son propre plafond, même si la capture
vaut zéro ; stderr reste hors du JSONL. Flush ne prouve ni EOF ni fsync.

Le filtre retirant l’exact header libtest et les Vec de conservation sont des
dispositifs SDK. Le produit ne filtre aucun header et n’hérite pas de leurs tailles.

## Cycle normal et preuve privée

```mermaid
flowchart LR
  A[Originaux et contrôles natifs] --> B[Prompt complet et politiques sauvegardées]
  B --> C[Claim : appel et réserve financière, registre scalaire]
  C --> D[Enregistrement enfant puis permission, deux commits]
  D --> E[Canal Unix vérifié, exec unique scellé]
  E --> F[BOOTTIME, sources, stdout/stderr en flux]
  F --> G[Attente réelle et reçu privé create-only]
  G --> V[Verdict frais : passed ou changes_requested]
  G --> X[Appel échoué attendu : error non applicable]
  V --> H[Certificat puis transaction Work, inbox, event, registre]
  X --> H
  H --> C2[Certificat2 adressé par contenu ; référence SQL commise]
  C2 --> N[Lecteur normal : original, event, certificat1 ou2, inbox]
  N --> P[Claim et aperçu publics : contexte préparé]
  P -. Non démontré .-> M[Réception modèle, décision et application]
  G --> R[Owner parti : original attendu, hôte et absence confirmés]
  R --> H
  G --> S[Succès attendu : dépendance changée observée]
  S --> H
  G -. À poursuivre .-> U[Original manquant ou attente inconnue]
```

Le claim réserve atomiquement record de revue, appel et estimation financière.
Le registre `native_review_jobs` utilise des colonnes scalaires ; cela ne migre
pas le BLOB Work principal. Le dernier appel déjà réservé reste utilisable
(`0 < calls <= max_calls` avec job/réserve vérifiés), sans autoriser un nouveau
claim épuisé. Une permission enregistrée ne peut être remise en état exécutable.

Les coordonnées Root/dev/inode sont distinctes du workspace et de son scope
host/environnement. Owner et enfant proviennent d’observations OS et de l’identité
réelle du pair Unix, pas d’un PID JSON. Enregistrement et grant sont séparés.
Le canal est CLOEXEC, les copies inutiles du Stdio sont fermées après spawn,
l’exec consomme une fois le transport scellé ; EOF seul ne prouve aucun succès.
La préparation privée vérifie l’accès workspace par un fichier créé, synchronisé
puis supprimé. Ses effets IO et erreurs de nettoyage survivent au rollback SQL.
Les aperçus publics ne font pas ce probe et ne créent aucun confinement OS.

L’horloge totale BOOTTIME démarre après spawn et inclut l’admission du helper.
Le TTL original protège l’admission ; il n’est ni renouvelé, ni réutilisé comme
durée provider ou validité du résultat. L’expiration du TTL au milieu d’une revue
réussie n’est pas un scénario mesuré par les preuves courantes. Après la fin du
leader, les timers admission/total cessent et seul le drain sauvegardé s’applique.
IO et contrôles sont coopératifs, sans garantie temps réel ; les observations
conservent leur latence maximale. Le contrôleur garde causes typées, vraie attente
et éventuel Child non récolté : une projection JSON ne les remplace pas.

Le reçu privé est encadré, synchronisé et **create-only** avant le terminal SQL.
La version2 exige la capture réelle ; la version1 reste lisible avec capture
inconnue et ne suffit pas pour publication/réconciliation2.

| Champ | Interprétation |
| --- | --- |
| `process_attempted` | Primitive appelée ; pas à lui seul une preuve de fork/exec |
| `grant_attempted` | Byte de grant potentiellement exposé ; pas une identité de modèle |
| `waited`, code/signal | Attente connue ; une absence reste inconnue |
| `failed` | Échec de l’appel/transport/domaine, distinct d’un avis défavorable valide |
| `original_reply` | Exact candidat borné, même invalide ; absence ≠ hash d’une réponse vide |
| `raw_capture` | Politique, préfixes, comptes/hash de tous les octets, troncature et échec distincts |
| `provider_facts` | Déclarations non vérifiées ; absence ≠ coût zéro |

Schéma, horodatage, Root, sommes et cohérence des champs sont vérifiés. Le hash
non tronqué et les comptes de lignes doivent correspondre. Une attente sans
tentative refuse ; un échec partiel ne devient jamais succès. Ces contrôles ne
prouvent ni fraîcheur métier ni authenticité cryptographique. Une écriture/fsync
incertaine doit être relue, sans autoriser de nouvel appel.

## Verdicts, erreurs et réconciliation

`publication::record` relit le reçu2, exige propriétaire original courant et enfant
attendu absent, vérifie réserve, génération exacte des paramètres et matériaux
complets, puis redécode strictement la réponse originale. Il ne fabrique ni JSONL,
usage ou coût. La révision Work peut avancer, mais pas reculer avant le claim ;
l’intention et son hash gardent la révision originale. Checkpoint indépendant
compatible, source modifiée refusée : la dépendance réelle gouverne la fraîcheur.
Pause/reprise renouvelle l’événement d’autorité natif inclus dans le hash des
contrôles : ils restent périmés après reprise. La génération de bail du scope est
une observation séparée, absente de ce hash ; un claim/décision ordinaire ne
révoque pas à lui seul des contrôles inchangés.

Un avis `passed` laisse la tâche `submitted`. `changes_requested` la bloque pour
correction et garde `failed=false` : ce n’est pas un appel défaillant. Aucun avis
n’accepte une tâche.

`publication::reconcile_failed` est une opération distincte : reçu2 exact d’appel
échoué, permission déjà enregistrée, propriétaire original courant, attente connue
et enfant absent. Il conserve l’état de production, enregistre la revue `error`
sans critères applicables, puis terminalise le job en `refused`. Un deuxième
processus réel est refusé tant que l’owner original est actif ; un reçu valide
sans attente connue refuse même si le PID paraît absent. Il n’adopte aucun owner,
ne rejoue aucun provider, n’annule aucune dépense et ne devine aucun wait.
L’exclusion native est levée, mais un nouveau claim de la même tentative reste
refusé ; le retry explicite produit reste à porter.
Les causes complètes restent privées ; la raison publique utilise un vocabulaire
sûr. Sources possiblement changées ne deviennent pas un verdict frais.

Le certificat compact public a six champs : `schema_version`, `review`, `work_id`,
`task_id`, `source_sha256`, `validation_receipt_sha256`. Il exclut PID/host,
capture brute et faits provider. Le format2 exclut aussi `review.receipt` et
`review.receipt_sha256` ; son SHA256 complet détermine le chemin
`.swarm/native-review-public-v2-<sha>.json`, ajouté au record après encodage.
Le lecteur accepte également le format1 historique, lié au hash du job et
contenant son chemin (sans son propre digest). Ce choix de représentation
n’est pas un réglage opérateur. Compatibilité vérifiée sur les entrées immuables15804 : deux tests de format,
publication v1 et rollback v1/commit v2 réels, puis claim/aperçu publics normal08
pour les deux formats. La recette permanente est `native-reviewer-certificate-compat.json`. Producteur et lecteurs partagent le format pour déduire
l’étendue exacte avant lecture publique, sans plafond opérateur arbitraire.
Le reçu privé reste lu selon sa longueur encadrée, mais les tableaux de capture
inutiles sont ignorés au décodage : aucune borne mémoire globale n’est prétendue.

Fichier create-only/sync puis transaction unique Work/inbox/event/registre : un
rollback peut laisser un certificat sans résultat applicable. Reprise uniquement
à octets identiques pour un même nom. Des contenus2 différents peuvent
coexister après rollback ; seule la référence liée au résultat SQL commis fait
autorité. Aucun artefact existant n’est remplacé ou effacé. Une deuxième
vérification suit l’IO, sans lease de filesystem.
La même connexion et la politique de stockage sauvegardée gouvernent la mutation.
Un commit incertain n’est pas un permis de relancer ; les erreurs tardives gardent
la révision Work connue et leurs causes. Le rejeu relit original privé, événement
`review.result`, phase, révision et certificat ; digest de réponse absent et type
invalide sont distincts. Le rejeu ne renouvelle aucune fraîcheur ni autorité.
La réserve monétaire reste `estimated` ; règlement provider toujours ouvert.

## Consommation normale et limites de la preuve

`native_review_context` ouvre un Root/SQL readonly, lie registre terminal, original
privé ancré au Root, résultat immuable, certificat et verdict/erreur. Le payload
résultat est une revue, pas un Work historique. Le routage correspond à l’inbox
courante, au propriétaire de tâche et à sa tentative ; aucun scope historique
n’est inventé. Cette lecture n’exige pas un owner encore vivant et n’effectue
ni acquittement ni mutation.

Le contexte de verdict contient la revue et le rapport complet relu sous le
plafond de rapport sauvegardé. Les références de livraison incluent rapport et
certificat ; la projection de tâche contient sa revue pour la fraîcheur du
contexte. Une erreur contient revue/certificat et déclare explicitement
`unavailable_reports[event_id] = native-review-failed-no-applicable-verdict` dans
le contexte et la livraison. Aucun fichier actuel n’est chargé comme rapport
applicable à cet échec. Les limites d’événements et de contexte s’appliquent sans
omission silencieuse. Les revues gérées/historiques non portées restent refusées.

Claim et aperçu publics normaux vérifient sélection, empreinte de contexte,
préparation réelle et absence de mutation par l’aperçu. Le mode
`--expected-review-state error|stale` exige aussi état et inapplicabilité. Cela ne prouve
ni réception du modèle, décision, application, adoption produit ou acceptation.
Le lot165 vérifie séparément une décision active native depuis une revue passed
courante ; un aperçu seul reste distinct de cet effet et n’autorise aucune opération.

Les empreintes ne protègent pas contre un acteur du même UID réécrivant tout le
Root ou son historique. Identité authentifiée du modèle/humain, confinement OS,
facturation réelle, routes Web, décision active du superviseur, journal absent/incomplet,
enfant vivant/non attendu et autres sources non prises en charge restent ouverts.
La documentation ne les clôt pas.

## Rejouer et vérifier

| Preuve | Portée conservée |
| --- | --- |
| [155 final10](../plans/migration-rust/evidence/20261022-155/final10/result.json) | Checkpoint indépendant, source/refus/restauration, pause/reprise périmée ; pas de reviewer actif pendant ce checkpoint |
| [156 final10](../plans/migration-rust/evidence/20261022-156/final10/result.json) | Quatre appels échoués, rollback/reprise/rejeu, vrai foreign owner refusé, attente inconnue refusée, incident explicite |
| [156 normal17](../plans/migration-rust/evidence/20261022-156/normal17/result.json) | Binaire normal c546,255entrées effectives archivées, sans fixture ; pas installé |
| [156 public18](../plans/migration-rust/evidence/20261022-156/public-context18/result.json) | Claim/aperçu normaux, état error/inapplicabilité, pas de modèle/acquittement |
| [153 capture](../plans/migration-rust/evidence/20261021-153/units04/result.json) | Neuf gardes de capture ; sources de ce module non modifiées par156 |
| [Plan courant](../plans/migration-rust/PLAN.md) | Régressions de publication et contrôles finaux courants, originaux en échec, limites et suites |

Recettes permanentes sous `tools/verification/recipes/` :
`native-reviewer-claim-candidate`, `native-reviewer-controlled-process`,
`native-reviewer-private-journal`, `native-reviewer-streaming-capture`,
`native-reviewer-publication`, `native-reviewer-revision-continuity`,
`native-reviewer-failure-reconciliation`, `native-reviewer-departed-owner`,
`native-reviewer-certificate-compat`, `native-reviewer-stale-original`,
`native-reviewer-budget-result`. Les [rejeux](../plans/migration-rust/REPLAYS.md)
précisent préconditions et commandes. Les fixtures sont inertes et isolées ;
les limites de durée métier restent distinctes d’un watchdog global, absent.

SDK et binaire normal sont qualifiés séparément par features, profil, depfiles et
empreintes des octets effectifs, puis archivés. Une source concurrente modifiée
refuse sa qualification. Utiliser `--sdk-source-root` pour l’instantané retenu
vérifié ; ne pas extraire les preuves sur le checkout, le toolchain ou un Root
actif. Une relocalisation et les dépendances nécessaires restent des préconditions.
Le marqueur de fixture empêche les mélanges accidentels, pas une forge du même UID.
Conserver les refus originaux ; lire un ancien résultat ne réexécute pas son cas.
La recette globale du checkout partagé de Claude n’est pas revendiquée par ces
preuves figées. L’historique détaillé est dans PLAN ; les anciennes pages FR/EN
sont conservées dans `156/native-reviewer-doc-before14.tar.gz` avec leurs empreintes.

## Réconciliation après départ du propriétaire

La voie `publication::reconcile_departed` sépare la preuve d’exécution originale
de l’instance qui reprend. Elle exige l’original2 connu/attendu et la même
identité host:boot:PID-namespace. L’ancien PID doit être absent ou porter un autre
startstamp ; son enfant attendu doit être absent aussi. Un owner vivant, host
changé ou observation incertaine refuse. Aucun signal, reaping supposé, nouveau
grant, exec ou remplacement des scalaires owner/child n’est effectué.

Un original sain suit la même reconstruction complète, réserve, génération des
paramètres, redécodage et publication atomique que la voie owner courant. Un
original échoué suit la finalisation non verdict des appels échoués. La frontière d’owner est
vérifiée avant préparation et après IO ; elle est un fait de cycle, pas une
politique opérateur désactivable. Un owner encore vivant refuse aussi depuis
un autre processus. Le préflight `inspect_departed` est une observation, jamais
une permission réutilisable. Le rejeu terminal est historique et ne réaffirme
aucun départ/fraîcheur actuels.

L’identité OS de l’applicateur est observée par les recettes, mais son identité
et son autorité d’agent ne sont pas authentifiées ou liées au résultat de façon
persistante. I157-ACTOR reste requis avant de revendiquer cette traçabilité.
Journal manquant/legacy, attente inconnue et enfant vivant restent refusés.
Recette : `native-reviewer-departed-owner`, preuves et portée dans le plan.

## Original réussi devenu périmé

`retire_stale_departed` est une opération explicite sous le même garde de départ
confirmé ; elle ne remplace pas la publication de verdict. Un reçu2 sain/attendu,
la permission commise, l’absence réelle de l’enfant, le financement et la revue
running exacte doivent être conservés. La soumission canonique et la tentative
doivent correspondre. Le préparateur exige un changement observé : génération
des paramètres (contrat strict existant), autorité inactive, rapport lu dont le
hash diffère, source native recalculée différente, ou entrées complètes observées
différentes. Une lecture impossible, une politique invalide ou toute autre erreur
reste un refus ; aucun catch-all ne la transforme en résultat. Les scopes fermés
et états de tâche incompatibles peuvent encore refuser avant observation complète.

Après une seconde vérification suivant l’IO, la même transaction publie `stale`,
sans critères ni artefact de rapport applicable, conserve le statut de la tâche,
l’original, ses horodatages et l’estimation financière. Le contexte normal utilise
`native-review-stale-no-applicable-verdict`. Le certificat2 non applicable peut
coexister avec un candidat de verdict laissé par rollback. Le rejeu prouve le
résultat historique enregistré ; restaurer le rapport ne rend pas cet ancien
résultat applicable. Ni nouvelle exécution, retry automatique, acceptation,
règlement ni identité d’agent authentifiée ne sont établis. Les quatre variantes15909 et leurs contextes publics sont vérifiés : rapport,
paramètres, pause et autorité renouvelée. Six reprises12, quatre erreurs11,
huit publications13, trois unités scope15 et Clippy/Rustdoc14 PASS. Les entrées
sont immuables15904 ; normal08 SHA9c20b0 compile255sources identiques dans04
(preuve10), sans fixture et sans installation.

Le résultat stale conserve la famille de cause et les liens à l’original ; il ne
contient pas une copie indépendante signée des nouvelles sources. Le lecteur
vérifie son intégrité enregistrée, pas cette cause historique contre les fichiers
actuels. La preuve persistante de comparaison et de l’identité/autorité réelle
d’application reste à intégrer au suivi I157-ACTOR avant une revendication de
traçabilité complète. Les voies manquantes/legacy/attente inconnue restent refusées.

## Réserve d’un résultat et budget d’un nouveau départ

Un résultat original déjà exécuté ne demande pas une nouvelle réserve au tarif
actuel. Le garde de résultat vérifie dans la transaction l’unique ligne du bon
work/scope/job, son montant fini non négatif et son état estimated sans usage
observé. Le montant persistant est conservé : pas de revalorisation, débit,
remboursement ni facture déduite du texte fournisseur. La réserve doit rester
présente et valide ; une erreur SQL/type/fermeture ne devient pas un succès vide.
Cette confiance dans la ligne autoritaire SQL ne prouve pas un prix historique
signé indépendamment ou un règlement réel. Les lignes déjà réglées/observées
restent non prises en charge par ce garde conservateur.

`result_inputs` et `retirement_frame` utilisent cette remise historique ; les
sources et paramètres d’un avis applicable restent vérifiés. Admission, nouveau
départ et observation du processus conservent le contrôle strict du tarif et du
plafond actuels. Les modifications Admin/CLI de budget restent applicables aux
appels suivants et ne réécrivent aucune réservation existante. Le contrôleur ne
gagne aucun nouveau droit. Le reviewer utilise ce garde dans le profil normal depuis162. Le garde financier de résultat est aussi
utilisé normalement par la remise d’original du superviseur depuis161 ; le
lecteur financier commun et le garde de départ restent compilés normalement. Le raccord Web et la décision active demeurent ouverts. Le contre-exemple16002 est
reproduit ; deux résultats et contextes publics09, cinq gardes de départ normaux07,
quatre stale10, huit publications11 et Clippy/Rustdoc12 PASS sur05. Normal06
SHA cc2e88 compile255sources effectives, inchangées dans05 (08), sans fixture
et sans installation.


## Archiver un échec du reviewer sur candidat géré

`swarm task review-archive-failure REVIEW_ID --root ROOT --json` archive l’erreur
courante d’une tâche soumise si le reçu prouve une fin de processus après octroi.
Sont admissibles une sortie non nulle sans réponse ou un échec de protocole connu
à la sortie zéro avec réponse conservée. Pour la garde privée, seul le
diagnostic exact d’expiration du prévol original avant exécution du fournisseur
est admissible, avec preuve de fin du processus, capture réussie et sortie
standard vide. Les autres refus d’admission, un avis existant, une réponse
conservée décodée favorablement, une fin incertaine ou une capture en erreur
entraînent un refus. L’archivage préserve l’échéance originale et la politique
configurée.
L’événement d’archive lie l’original au même travail et conserve le reçu,
l’exécution productrice, les contrôles, le rapport et le débit. Le rejeu vérifie
l’événement sans muter. Le prochain appel reste une commande distincte, soumise
au quota, au prévol et aux preuves courantes. L’archivage n’accepte aucune tâche.

Un refus du protocole après une sortie zéro, avec le texte original conservé,
reste exclu de cet archivage. Le répartiteur des décisions gérées transmet
`review-retry` au contrôle existant de reprise du reviewer. Ce contrôle exige
notamment l’original vérifié, une entrée remise au superviseur et une capacité
de revue disponible. La décision met à jour l’instruction corrective et
acquitte l’entrée. `task review-inputs` peut rouvrir le candidat en lecture
seule lorsque le moteur retrouve cette décision et le reçu vérifié. Il
compare les pièces reconstituées et les contrôles à l’inventaire de la revue
refusée. L’instruction corrective reste attribuée à sa décision dans la trame
et n’est pas une pièce de critère. Le mode lecture seule ne consomme pas
d’appel. Le rattachement de pièces supplémentaires et la nouvelle invocation
restent à qualifier.

`task review-supplement WORK --input FILE --root ROOT --json` enregistre un
lot de pièces pour le refus vérifié. Le document contient `request` avec les
quatre champs de `review-inputs` et `sources`. Chaque pièce a un `name`, un
`content` UTF-8 et un `sha256`. Une projection peut porter `original` avec
`name`, `sha256`, `base64` et `comparison_sha256`. Ce dernier champ référence
la preuve de comparaison fournie par l’opérateur. Le moteur vérifie le hash
du binaire original et du texte reçu. La conversion Word est vérifiée
séparément. La commande ajoute une révision de preuve. Un lot déjà enregistré,
un hash incorrect, une révision périmée ou un dépassement de limite est refusé.
`review-inputs` relit l’événement et le cadre durable puis expose les textes
dans le catalogue `supplement/`. Le binaire original reste dans le cadre
privé. Ce parcours d’inspection ne démarre pas la prochaine revue.

## Exécuter et reprendre depuis le CLI normal

`task review WORK --input FILE --root ROOT --json` prend les quatre champs des
aperçus. Son `event_id` doit être distinct de celui d’une validation ou d’une autre
mutation ; le rejeu exact conserve cet identifiant et ne réexécute pas le modèle.
Le moteur choisit son image `_reviewer_gate` : l’appelant ne fournit pas de commande.
La socket Unix, les identités OS observées, les sources et la permission scellée
sont vérifiées avant exec ; un stdin régulier refuse sans écriture dans le fichier.
Aucun header libtest n’est filtré du stdout fournisseur dans ce parcours.

Un avis `passed` conserve la tâche soumise ; `changes_requested` la bloque pour
correction. Un appel échoué reste une sortie CLI en erreur même si son original
permet l’enregistrement d’un non-verdict `error`. La reprise explicite
`task review-reconcile REVIEW_ID --root ROOT --json` peut acquitter ce résultat
historique avec `verdict_applicable=false` ; cela ne transforme pas l’appel
initial en succès. Le rejeu ne renouvelle ni fraîcheur ni autorité.

Avant application non terminale, le propriétaire doit être exactement le processus
original ou son départ doit être confirmé sur le même hôte ; aucun owner tiers
vivant n’est adopté. `task review-retire-stale REVIEW_ID` exige un original sain
attendu et une différence de dépendance constatée ; un IO inconnu ne vaut pas
péremption. Sans grant/attente/journal suffisant, la récupération reste refusée,
la réserve conservée et aucun nouvel exec n’est autorisé implicitement.

Le rejeu permanent `native-reviewer-normal-cli.json` vérifie sept cas normaux,
conserve les cadres originaux, certificats, programmes et canaux avant PASS et
vérifie les refus d’altération puis la restauration. Un programme inerte et une
identité Linux observée n’authentifient pas un agent ou un humain. Le suivi
I157-ACTOR, l’intégration Web, l’acceptation et le règlement restent ouverts.

## Acceptation explicite d’une tâche native : périmètre vérifié164

Le raccord CLI normal peut préparer `task update WORK --input FILE --root ROOT
--json` avec `schema_version`, un `event_id` propre à la décision,
`expected_revision` courant, `id` de la tâche, `status: "accepted"` et un éventuel
`next`. Ce parcours distinct ne donne pas l’acceptation à l’API du worker limitée
à running/blocked. Il exige une tâche worker soumise dans un périmètre ouvert,
sans changement de contrat, propriétaire, blocage ou résultat de tentative.
Un avis changes_requested/error/stale ne suffit jamais.

La vérification Root relit la tâche et sa révision SQL, le job/événement de revue,
son original privé et son certificat exact. Elle utilise aussi le hash de contrôle
lié dans cet original pour relire les cadres privés job/step, les lignes et
l’événement/certificat du contrôle déterministe. Ce hash vient du lecteur Root
vérifié, jamais du JSON d’acceptation. Le sélecteur de namespace du certificat
ne fait que choisir ce protocole ; un nom déclaré/malformé ne donne aucun fallback
vers une revue ordinaire. L’API sans paramètres courants refuse ces données natives.

Rapport, artefacts, contrat, contexte de projet, politiques de qualité, gate et
prérequis restent vérifiés ; la revue est réexaminée après les IO de préparation.
Le lecteur courant partagé applique la même vérification native aux dépendances.
L’original historique de contrôle est revalidé comme preuve déjà enregistrée :
il ne constitue pas une nouvelle permission d’exécuter sous les paramètres actuels.
Les chemins ordinary/managed de lecture ne deviennent pas une autorité ; leur
acceptation hiérarchique reste hors de ce raccord natif.

```mermaid
flowchart TD
  L[Tache et revision SQL courantes] --> V[Verification avant acceptation explicite]
  R[Job et evenement de revue] --> O[Original prive et certificat reviewer]
  O --> H[Hash du controle lie dans le job original]
  H --> C[Relire job et steps controles prives]
  C --> E[Lignes et evenement et certificat controles]
  E --> V
  O --> V
  P[Rapport et contrat et contexte et gate et prerequis actuels] --> V
  V --> A[Transition de cette tache si tous les controles passent]
  V --> F[Refus sans mutation si preuve absente ou alteree]
```

Aucun appel, remboursement, facture, acceptation de mission ou identité humaine
n’est créé par cette transition. L’accès local courant ne prouve pas une personne
ou une autorité d’agent authentifiée : I157-ACTOR reste ouvert. Les tests portent
sur des programmes inertes et des fixtures locales, sans installation utilisateur.
La recette `native-reviewer-task-acceptance.json` doit exiger le témoin, les refus
sur originaux privés/publics des deux étages et rapport, leur restauration, les
non-verdicts et la conservation des réserves/compteurs/originaux avant PASS.

La route protégée existante `POST /api/v1/action` avec kind=task applique le même
contrôle Root. Deux fixtures HTTP réelles vérifient acceptation, refus400 sur
original reviewer altéré sans mutation, restauration et rejeu historique sans
appel ; seuls leurs serveurs ont été démarrés puis arrêtés. Le rejeu acquitte
l’événement historique, sans nouvelle validation ni nouvelle autorité. Aucun
parcours navigateur n’est revendiqué : aucune mise en page/UI n’a changé ici.

## De la revue à une suite de travail : périmètre vérifié165

Un événement independent_review n’est pas une autorisation. Pour des opérations
actives déjà prises en charge, le moteur relit l’événement exact dans son inbox,
le résultat natif, ses deux étages d’originaux/certificats et la preuve courante
passed de la même tâche/tentative. Il relit aussi le rapport explicitement
référencé sous le plafond sauvegardé, sans le déguiser en événement handoff.
Les guards de tâche, exigences, délégation, budget, artefact, bail et commit
restent ceux des opérations task/delegate existantes. La recette exerce une
création de tâche ; elle ne constitue pas une campagne exhaustive de délégation.

La préparation du contexte vérifie déjà cette preuve lorsqu’elle sélectionne la
revue passed actuelle, avant un nouveau claim et un appel. Une revue archivée ou
un incident error/stale reste une observation attribuée disponible au diagnostic,
sans devenir un droit d’action ; changes_requested n’est pas un avis favorable.
Les explorations, run-observations et autres protocoles non portés refusent.

```mermaid
sequenceDiagram
  participant C as Commandes de recette
  participant E as Moteur Rust
  participant P as Programme planner inerte
  participant W as Programme worker inerte
  C->>E: planning step apres acceptation native
  E->>E: Revue courante et originaux verifies avant claim
  E->>P: Prompt scelle et permission privee
  P-->>E: Proposition de tache dependante
  E->>E: Attente reelle, original conserve et fences avant decision
  C->>E: agent prepare sur la suite
  E-->>C: Refus si controle amont altere, sans reservation
  C->>E: Restauration exacte puis prepare et run
  E->>W: Depart sous preuves et budget courants
  W-->>E: Rapport distinct puis handoff public
```

Le départ du worker dépendant refait la preuve de la tâche acceptée, dont les
originaux reviewer et contrôles : un ancien état accepted ne suffit pas à lancer.
La suite produite reste soumise ; aucune acceptation implicite ou identité humaine
n’est créée. Ce parcours est conduit par les commandes de recette et des programmes
inertes ; il ne prouve ni autonomie du conducteur global ni intelligence de modèle.
La clôture de périmètre reste à porter avec une frontière de vraie terminaison
physique, distincte d’un bail expiré ou d’un flag fourni par le demandeur.

Recette : `native-reviewer-active-decision.json`. Les originaux du planner et du
nouveau worker, leurs programmes, prompts et rapports sont conservés avant PASS.
Le rendu work show peut lui-même refuser si une preuve acceptée est illisible ;
la recette compare la révision/réserve readonly pendant le refus et tout Work
après restauration. L’amélioration d’observation partielle I165-OBSERVE reste au
plan ; aucun succès vide ou affichage de fraîcheur fictive n’est introduit.

Deux variantes actives négatives ont aussi un vrai programme planner inerte et
un original conservé : changes_requested et erreur de protocole refusent toute
création de suite. Leur lecture n’est pas une autorisation ; le refus conserve
les réserves existantes et ne réexécute ni reviewer ni worker.

### Clôture native des périmètres

L’implémentation `close` est vérifiée sur le graphe normal figé du lot166 (trois parcours publics, onze tests nommés, Clippy et Rustdoc) ; ce n’est pas une livraison installée. C’est une opération seule : aucune création/délégation mêlée. Tous les retours pending sont traités, les enfants clos, les tâches descendantes acceptées avec leurs originaux courants revue/contrôles/rapport/gates/dépendances et les exigences propres couvertes. `closure_unavailable` dans le prompt indique seulement l’éligibilité structurelle, jamais une permission de fin physique.

WorkEngine vérifie les propriétaires natifs planner, reviewer, validation et worker dans la transaction de décision. Une garde interne refuse par défaut et admet seulement le planner en remise dont l’original durable sain, la source/propriétaire exacts, l’empreinte et l’absence physique de l’enfant sont vérifiés. Attente inconnue, appel étranger actif ou original altéré refusent. Aucun flag de requête, bail expiré ou PID déclaré n’autorise la clôture. Run/usage et périmètre clos partagent le commit ; le parent reçoit `scope_closed`. Cela ne prouve ni confinement des descendants échappés, identité humaine/agent authentifiée, acceptation globale de migration ni conduite autonome.

```mermaid
sequenceDiagram
    participant P as Planner natif
    participant R as Journal original Root
    participant E as Transaction WorkEngine
    P->>R: Résultat attendu et original durable
    R->>E: Garde privée du run et proposition
    E->>E: Retours, descendants et preuves courantes
    E->>E: Propriété physique et original exact en remise
    E->>E: Commit clôture, événement parent, run et usage
```

Une garde physique non confirmée reste un incident typé, jamais un refus métier terminal. Elle conserve original et propriété pour réconciliation ; une observation de grant absente ne libère pas le run. Le lot166 conserve séparément le contre-exemple avant correction.

### Garde de reprise du worker scoped

Un worker scoped bloqué ne démarre pas une nouvelle tentative sans le signal persistant de reprise du moteur. Le lifecycle commun et l’admission publique partagent cette garde, en conservant le maximum de tentatives de la tâche ; une revue error/running/queued exige une reprise de revue. Ce signal n’est pas une preuve de superviseur authentifié et n’est pas un override fourni dans la requête de lancement. La reprise native depuis changes_requested utilise uniquement le chemin de correction vérifié décrit ci-dessous ; les autres routes de revue/protocole/managed restent non portées. Les tâches manuelles gardent leur comportement. Le lot167 distingue le refus public général (aucun bypass démontré) de la précondition manquante reproduite dans le lifecycle commun.

### Reprise native de production (lot168, vérification sur fixtures)

Le lecteur commun distingue l’acceptation passed d’un verdict natif changes_requested courant, utilisable seulement par des opérations `retry` sur la même tâche. Cadres privés reviewer/contrôles, événements canoniques, certificats publics, rapport/contrat/projet et tentative actuelle restent obligatoires. Retry modifie seulement correction/signal persistants ; tentatives, revue et consommation sont conservées. Un départ signalé exige aussi une décision planning.decide retry concordant avec tâche/périmètre/correction/input de revue original. Une preuve manquante ou remplacée refuse. La fixture CLI normale vérifie un vrai deuxième worker sur la même tâche après cette décision ; erreur de protocole/managed ne donne aucun droit de production.

Le chemin de reprise worker du lot168 inclut à chaque préflight natif la relecture historique : avis archivé exact et tentative précédente completed, décision/correction canonique, rapport/contrat/projet actuels, ainsi que ledger contrôles/slots privés/public/événement originaux. Le contrôle est sélectionné par SHA du corps lié au reviewer vérifié, work et task, avec vérification ancien producer/attempt ; aucune validation actuelle/preview n’est fabriquée. Les lecteurs d’acceptation gardent leur exigence de validation actuelle exacte. Un témoin complet sain et un cas d’altération/reprise vérifient l’exécution réelle, le refus avant préparation et au préflight queued après archivage ; restaurer le même original permet de lancer le même agent queued.

La correction canonique reste dans task.next pendant admission et préflight ; le prompt worker la contient. Le lifecycle normal archive l’ancien avis et retire sa validation/gate lorsqu’il enregistre la nouvelle tentative ; il ne crée aucune nouvelle revue favorable. La fixture préserve handoff.md et soumet séparément retry-report.md. Le deuxième rapport reste soumis, non accepté, sans nouveau reviewer/contrôle revendiqué. La reprise après échec worker sans revue est vérifiée séparément au lot169 ; la reprise de protocole de revue reste à terminer.

```mermaid
sequenceDiagram
    participant P as Planner natif
    participant W as WorkEngine
    participant R as Originaux et décision
    participant A as Admission agent
    participant G as Préflight natif
    participant X as Worker réel
    P->>W: retry même tâche et correction nouvelle
    W->>R: changes_requested courant et contrôles originaux
    W->>W: Commit signal, correction, décision et usage du run
    A->>R: Relire originaux courants et décision canonique
    A->>A: Archiver avis, nouvelle tentative et réservation
    G->>R: Vérifier avis archivé et cadres du contrôle antérieur
    G->>R: Contrat, rapport, projet et correction canoniques actuels
    G->>X: Grant au processus détenu après préflight réel
    X->>A: Attente/completion réelles et rapport distinct
    Note over A,X: Rapport soumis exige nouvelle validation et revue
```

Rejeu : `native-production-retry.json` exécute un témoin réel sain avant les cas négatifs. Refus d’édition scoped publique non portée, puis corruption négative d’un événement canonique dans la seule fixture, contrôle altéré avant admission et contrôle antérieur altéré au préflight queued. Restauration exacte avant reprise, registres planning_calls et reservations des workers vérifiés séparément. La même fonction préflight est câblée à tous les stades natifs ; cette recette injecte avant le claim du propriétaire, pas entre enregistrement et grant. Les contrôles SHA/reçus/SQL n’authentifient toujours aucun agent sémantique/humain et ne prouvent ni protection contre un auteur hostile de même UID ni confinement des descendants échappés.

La fin worker sans revue et le contrat exact de lecture seule de sa completion sont décrits dans [Reprise worker native](NATIVE-WORKER-RECOVERY.md) ; lot169 vérifié sur fixtures isolées.

Une tentative de lancer la production pendant une revue error/running/queued refuse avec `scoped-worker-review-recovery-required`, même sans signal de reprise de production. Le diagnostic n’autorise pas une nouvelle revue ou production : réconciliation/reprise explicite et originaux restent requis. Une erreur native peut conserver le rapport submitted ; aucun blocage artificiel ni nouvelle tentative du producteur n’est créé par ce diagnostic.

## Reprise de protocole native — décision vérifiée sur fixture (lot172)

La route distingue un échec original classé `review_fragment_protocol` (code typé enregistré), avec attente/grant/channel connus, sortie0, capture saine et sans durée/drain/source interrompus, d’un verdict applicable. Ce dernier reste faux. Le lecteur partagé contrôle aussi rapport/contrat/projet et contrôles originaux courants ; les autres erreurs/stale/inconnus restent indisponibles pour les opérations actives. Le contexte remet seulement IDs de tâche/revue/tentative, propriétaire reviewer_protocol, type de correction et SHA du corps original privé (cadre SR1 vérifié séparément), plus le vrai rapport vérifié sous les limites sauvegardées. Le champ candidate_commit reste vide pour cette route sans dépôt Git. Aucun message libre d’erreur ne donne d’autorité.

`review-retry` est une proposition de correction nouvelle du reviewer sur la même tâche et son événement courant reçu. La décision conserve rapport, tentative, avis error, contrôles et dépenses, et met seulement next/décision/acquittement à jour. Capacités persistées, champs applicables, périmètre, preuve et absence d’owner concurrent sont vérifiés. Aucun worker, nouvelle revue, remboursement, acceptation ou succès futur n’en résulte. La deuxième exécution de revue et la reprise d’un incident déjà acquitté restent à porter/vérifier ; ne pas assimiler ce stade à une reprise complète. La décision seule est vérifiée172 ; la reprise complète reste ouverte.

```mermaid
sequenceDiagram
    participant O as Original natif vérifié
    participant P as Superviseur de périmètre
    participant E as Décision déterministe
    participant R as Revue suivante à porter
    O->>P: Incident de protocole attribué et SHA
    P->>E: review-retry avec correction nouvelle
    E->>O: Vérifier original, contrôle, rapport et contrat
    E->>E: Acquitter, conserver historique, changer next
    Note over E,R: Ce stade ne lance pas encore de nouvelle revue
```

## Nouvelle revue après correction — vérifiée sur fixtures (lot173)

La reprise native observe soit l’erreur courante avant nouveau claim, soit la dernière erreur archivée de la même tentative derrière un job running vérifié. Elle relie originale privée/publique/événement, correction canonique/acquittement, rapport/contrat/projet et contrôles originaux. Aucun Task copié ou faux preview ne supprime l’erreur pour passer les gardes. L’avis ancien est archivé seulement après vérifications, avec une nouvelle réserve et un appel compté normalement.

`TaskReviewInputs.admission_source_sha256` est une observation additive : l’empreinte actuelle de source/autorité d’admission. Elle reste distincte de `preview.validation.source_sha256`, empreinte de l’exécution des contrôles d’origine. Une nouvelle génération du superviseur ne réécrit pas ces contrôles ; la nouvelle admission ne réutilise jamais leur ancien grant comme autorité fraîche. Le job et les gardes lient l’admission actuelle et le reçu original séparément. La directive `review_recovery` entre dans le vrai JSON/prompt et son SHA ; elle compte dans la limite de prompt sauvegardée, ne constitue aucune preuve de critère et n’est pas une permission. Source/projet/registre/funding/host/preflight restent recontrôlés ; l’instruction doit aussi satisfaire la politique actuelle.

173 vérifié : deuxième reviewer réellement exécuté, quatre fautes avant admission refusées/restaurées, nouveau retour d’abord soumis puis acceptation opérateur séparée de fixture. Incident déjà acquitté dans une nouvelle activation, erreurs de transport/source et source modifiée restent des contrats séparés. Les preuves d’identité sémantique, de résistance même UID et de confinement OS ne résultent pas de cette liaison.

Une décision/claim ordinaire ne révoque pas l’autorité des contrôles : source_authority suit les événements enable/pause/resume, pas toute génération d’affichage. Sur les nouveaux jobs avec origine, le SHA de contrôle lie aussi le job et sa politique effective ; il se distingue de la base d’admission. L’égalité des deux SHA reste possible pour les anciens originaux sans origine. Le contrôle173 avec pause/resume public prouve le cas distinct : nouvelle empreinte d’admission, ancienne empreinte/receipt de contrôle préservés, vrai deuxième avis puis acceptation opérateur séparée de fixture. Cette distinction ne crée aucune authentification humaine. La guidance fixe décrit la correction comme méthode/format de réponse attribué, hors preuves de critères, sans outil ou permission supplémentaire.

```mermaid
sequenceDiagram
    participant P as Superviseur
    participant E as Moteur et admission
    participant O as Original error et contrôles
    participant R as Nouveau reviewer
    participant H as Opérateur de fixture
    P->>E: review-retry canonique et correction
    E->>O: Original, contrôle, rapport, contrat, acquittement
    E->>E: Source d’admission fraîche, budget et nouveau claim
    E->>E: Archiver ancien avis, conserver tentative et contrôles
    E->>O: Relire origine archivée aux préflights
    E->>R: Prompt lié avec directive sans preuve de critère
    R->>E: Attente réelle et nouveau verdict
    E->>E: Soumis, non accepté automatiquement
    H->>E: Acceptation explicite avec preuve actuelle
```

## Reprise après acquittement — vérifiée sur fixtures174

Un acquittement atteste la réception et ne résout pas une erreur. Sur une activation fraîche, le candidat transmet séparément les événements de revue acquittés encore courants, avec leur SHA original et le rapport vérifié. Ils ne deviennent pas des input_events. Les limites persistées de contexte, événements et rapports restent applicables ; un dépassement refuse explicitement. La nouvelle décision consomme seulement les entrées fraîches. Pour admettre une nouvelle revue, Root relit le contexte immuable native_planning_claims, son événement claim canonique, ses liens scope/holder/generation/revision et les acquittements effectifs. L’ancienne décision reste intacte. Vérifié sur le binaire normal12 (47a701,274 sources sans fixture) : témoin complet22, sept refus/restaurations et limite de contexte publique23, même tentative/rapport/contrôles/dépenses. Le prompt réel reçoit la nouvelle décision et son SHA, distincts de l’ancien acquittement conservé ; rejeu sans appel. Acceptation opérateur de fixture séparée, aucune identité humaine démontrée. Tests33/Clippy/Rustdoc10, documentation finale14, régressions16/18/19/20. Les échecs originaux sont conservés ; pas d’installation ni de migration globale achevée.

```mermaid
flowchart TD
    A["Incident acquitté, erreur courante"] --> C["Contexte figé : incident et acquittement originaux"]
    B["Nouvelle entrée opérateur"] --> C
    C --> D["Décision sur entrées fraîches seulement"]
    D --> E["Root relit claim et contexte immuables"]
    E --> F["Nouvelle revue, anciennes preuves conservées"]
```

175 vérifié sur fixtures : une fin par signal avec attente confirmée, stream incomplet sans réponse, capture saine et cause typée de stream arrêté peut être classée review_fragment_interrupted/reviewer_runtime. Durée/drain/source expirés ou inconnus, capture en défaut et EOF seul restent non qualifiés. Cette classification ne donne aucun droit ; mêmes preuves actuelles, correction explicite, capacité, budget et admission fraîche restent exigés. Signal15 est une entrée de fixture, pas un choix opérateur ni seuil de produit. Normal07 d6f5d6/274 sources sans fixture,34 tests/Clippy/Rustdoc05. Parcours complets08/10, quatre refus/restaurations09 et sept11 avec limite publique de contexte rétablie PASS : incident pending puis déjà acquitté, vrai nouveau reviewer et correction/digest reçus, mêmes tentative/rapport/contrôles/dépenses et ancien acquittement ; nouvelle réserve/appel comptés, résultat d’abord non accepté puis acceptation opérateur de fixture séparée, rejeu sans nouvel appel. Régression protocole12 PASS. La vraie erreur initiale01 et le refus02 restent conservés ; aucun service installé, identité authentifiée, récupération d’attente inconnue ou migration globale établis.

```mermaid
flowchart TD
    A["Original natif + résultat non applicable"] --> B["Attente, grant, canal et capture vérifiés"]
    B --> C["Protocole de réponse invalide"]
    B --> D["Signal terminal + stream incomplet sans réponse"]
    B --> E["Inconnu, expiration ou source changée : refus"]
    C --> F["Routage typé, sans permission nouvelle"]
    D --> F
    F --> G["Correction canonique explicite"]
    G --> H["Candidat et contrôles actuels, budget de nouvelle revue"]
    H -->|"failure_code / failure_owner (176)"| I["Nouvelle revue, pas de nouveau producteur"]
```

176 vérifié sur fixtures : la directive review_recovery ajoute failure_code et failure_owner, construits depuis la même classification de l’original privé vérifié. Ces observations expliquent la cause au nouveau reviewer ; elles ne sont ni entrées de requête, ni texte d’erreur arbitraire, ni identité authentifiée, ni permission. Les classes admises et les vérifications d’admission de175 restent identiques. Normal04 c8810c/274 sources sans fixture et34 tests/Clippy/Rustdoc02. Prompts réels05/07/pending09 vérifient exactement les deux couples code/owner ; neuf fautes06/08, dont mauvaise classe et mauvais rôle avec hash recalculé, refusent avant claim, restauration puis même revue réussie. Même historique/canonique/contrôles/rapport/dépenses, cap public préservé et rejeu sans exec. Les deux champs sont inclus dans la taille du prompt contrôlée par la limite persistée existante. Pas de nouveau profil d’autorisation, identité ou installation.

177 vérifié sur fixtures : les opérations judge/continue et renew racine se séparent des avis indépendants de candidats. Une décision par cycle, renouvellement seulement après continue sous quota de cycles sauvegardé (0 sans plafond), aucun reset d’activations/décisions/dépenses. Le contexte racine porte son JudgeState/historique complet sous le cap de contexte existant et la fraîcheur vérifie aussi ce contrat ; les enfants ne reçoivent pas cet historique. Les motifs nouveaux utilisent planning_decision_max_reason_bytes ; la cohérence durable ne doit pas réappliquer un ancien plafond4000. Judge end reste refusé sans contrat de candidat managed natif. Contrat, schéma, politiques et preuves : [juge global natif](NATIVE-GLOBAL-JUDGE.md). Normal06/47tests/control11/faults12/child13/legacy14 ; pas de port complet du conducteur ni de livraison revendiqué.

## Préparation native explicite du candidat géré

`swarm-rust task validation-candidate WORK --root ROOT --input request.json --json` utilise la même requête stricte que `validation-preview` (`schema_version`, `event_id`, `expected_revision`, `task_id`). Cette opération est une préparation Git explicite ; `event_id` est une corrélation et un éventuel futur identifiant de lancement, sans événement Root créé. Un job déjà associé à cet identifiant ou un contrôleur actif refuse avant Git : cette opération ne remplace pas la réconciliation d’un job.

Root relit le Work, la soumission canonique, le vrai producteur natif terminé, son dernier attempt, les politiques autorisées et les octets du rapport. Le plan courant et celui des tâches déjà acceptées sont normalisés séparément avec les réglages persistés. Après fermeture vérifiée de la transaction et de la réservation des réglages, le moteur vérifie le résultat conservé, prépare le candidat mono-parent et épingle ses répertoires. Une seconde observation Root doit correspondre à la première, y compris identité connectée de la base, Work et document complet des réglages. Toute modification concurrente de ces réglages refuse cette préparation, même si elle serait sans effet sur un futur contrôle ; ce contrôle conservateur concerne cet intervalle, pas une politique d’arrêt métier. Les descripteurs sont explicitement fermés sur toute issue après épinglage.

Le résultat public contient commit, empreinte du candidat complet, producteur/attempt et compteurs du cohort, sans chemins privés ni commandes. `job_created`, `controls_started` et `task_accepted` valent `false`. Répéter une préparation inchangée retrouve le checkpoint et la même copie ; une erreur peut avoir conservé des objets, ref ou fichiers, sans rollback implicite. Aucun job, permis, contrôle, revue, acceptation ni changement du pointeur candidat du Work n’est créé. `validation-preview` inspecte désormais le candidat existant sans nouvelle préparation ; `validate` utilise le lancement géré décrit ci-dessous. La revue finale gérée reste refusée (`review-managed-candidate-unported`). Cette étape CLI n’est pas encore un démarrage automatique par le conducteur ni une action UX.

```mermaid
sequenceDiagram
    participant CLI as CLI validation-candidate
    participant Root as Root SQL et réglages
    participant Git as Candidat Git privé
    CLI->>Root: Soumission, producteur et plan réels
    Root-->>CLI: Observation liée et verrous fermés
    CLI->>Git: Vérifier résultat, préparer et épingler
    Git-->>CLI: Checkpoint complet et témoins détenus
    CLI->>Root: Relecture identité, Work et réglages
    Root-->>CLI: Correspondance ou refus périmé
    CLI->>CLI: Fermer les témoins, conserver les causes
    CLI-->>CLI: Empreintes et compteurs, aucun contrôle lancé
```

La recette maintenue `native-managed-candidate` exerce de vrais workers locaux inertes, leur handoff public, la préparation et sa répétition, les refus/récupérations et une mutation publique des réglages depuis Git. Ce dernier cas vérifie que Git ne retient pas les verrous Root/réglages et que l’observation finale refuse l’état périmé. Cela ne prouve ni confinement OS, ni commandes cumulatives exécutées, ni acceptation indépendante.

## Exécution native des contrôles gérés

`task validate WORK` prépare ou retrouve le candidat hors des transactions Root et exécute le plan de la tâche courante et de toutes les tâches déjà acceptées. Les politiques sont normalisées séparément avec les réglages persistés ; aucun plafond agrégé n’est créé. Une requête exacte déjà enregistrée est examinée avant toute préparation. Un job actif exige sa réconciliation ; un job enregistré se rejoue sans commande, sans réouvrir le candidat ni relire le cadre d’admission.

Le cadre privé `native-validation-candidate-…receipt` (schéma1) conserve la préimage complète avant le claim SQL. Le claim revalide producteur, soumission, politiques, dépôt, instance connectée du répertoire et de la base Root ; il enregistre atomiquement tous les créneaux, l’origine liée au candidat/plan, l’éventuel bail réel et l’événement du Work. Une erreur avant claim peut conserver des fichiers ou une référence Git, sans créer de permis. Les clés de transport restent distinctes des noms originaux des contrôles/résultats.

Le contrôleur conserve ses témoins de répertoires pendant l’appel d’exécution. Il réinspecte Git et les octets suivis avant chaque contrôle ; les sondes de supervision contrôlent les entrées déclarées, les identités détenues et l’autorité Root sans lancer Git sous verrou ou à chaque sonde. Le helper vérifie le vrai canal Unix, parent/enfant/groupe/permission, relit la préimage liée à l’origine SQL, épingle ses propres répertoires hors des verrous Root et revalide les sources avant exec. Son répertoire courant reste ancré sur ses descripteurs jusqu’à exec. Les délais, sortie, sondes et arrêt utilisent les réglages existants ; aucun watchdog global ou plafond de tentatives n’est ajouté. Une attente inconnue reste un échec de récupération, jamais un succès vide.

Le rapport soumis reste un artefact Root. Les entrées sont d’abord résolues et hachées dans le projet candidat, puis référencées par leur chemin réel relatif à Root pour les lecteurs de gate/preuves existants. Ces références peuvent exposer les coordonnées relatives du stage, jamais le préfixe hôte absolu ; aucune entrée Root homonyme ne remplace un fichier candidat. Les cadres privés restent privés. Une dernière inspection complète précède la publication du reçu v3, du résultat public et de la transaction job/créneaux/Work. Les résultats publics concernent la tâche courante ; tout échec dans la cohorte bloque le résultat global. Les contrôles ordinaires échoués n’empêchent pas les contrôles suivants ; une erreur de source/transport les laisse explicitement non tentés.

Après un refus de publication avec observations complètes, `task validation-reconcile` applique les originaux après départ réel du propriétaire, sans nouvelle commande ni nouvelle copie. `task validation-retire` abandonne explicitement les observations connues sans adopter leur résultat ni exiger une source encore fraîche. Les erreurs primaires, de fermeture, d’attente et les métadonnées Work déjà enregistrées traversent les couches de sortie. La détention des descripteurs et les lectures séquentielles ne constituent pas un confinement OS contre un écrivain malveillant de même UID.

La revue indépendante complète du candidat, son contexte de cohorte et la publication protégée du pointeur candidat restent à porter. Le sous-superviseur/superviseur garde la décision métier ; les contrôles ne valent pas acceptation. La recette `native-managed-validation` utilise de vrais workers locaux inertes, un projet `app`, des commandes réelles, un refus de fichier public puis la récupération publique, et le rejeu sans candidat. La cohorte publique de cette recette est la tâche courante ; elle ne fabrique pas de tâche antérieure acceptée. Les cas multi-tâches de plan/reçu restent des preuves de composants distinctes.

```mermaid
sequenceDiagram
    participant O as CLI / conducteur
    participant R as Root SQL et fichiers
    participant C as Candidat retenu
    participant H as Helper prive
    participant P as Controle reel
    O->>R: Requete exacte deja enregistree
    alt Job enregistre
        R-->>O: Original et Work courant, aucune commande
    else Nouveau job
        O->>C: Preparer et epingler hors verrous Root
        O->>R: Preimage privee puis claim de toute la cohorte
        loop Chaque creneau
            O->>C: Inspection complete avant controle
            O->>R: Identites observees puis permission et bail reel
            O->>H: Octet de grant sur canal prive
            H->>C: Epingler ses propres repertoires
            H->>R: Revalider instance, source, politique et permission
            H->>P: Exec depuis le repertoire detenu
            P-->>O: Attente et sortie observees
            O->>R: Cadre de creneau immuable
        end
        O->>C: Inspection finale hors verrous Root
        O->>R: Recu v3 et publication atomique du resultat
        R-->>O: En attente de revue ou bloque, jamais accepte
    end
    Note over R: Validateur final complet encore garde
```


## Reconstruction du reçu global à partir des créneaux

`task validation-reconcile` et `task validation-retire` peuvent reconstruire un
reçu global absent lorsque **tous les reçus privés de créneau existent déjà**.
La reprise ne lance aucune commande. Le propriétaire initial doit être confirmé
absent ; l’instance Root, les lignes SQL, la politique et la source courantes
doivent correspondre à l’origine enregistrée. Le candidat géré est réinspecté
hors des verrous Root et ses témoins sont fermés explicitement. Chaque créneau
conserve son corps canonique, sa commande, son identité et son wait réellement
observé ; aucun reçu manquant, résultat, exit ou non-lancement n’est inventé.

La reprise refuse un original global présent mais illisible, incomplet ou de
forme invalide. Seule son absence confirmée ouvre la reconstruction. Une origine
historique absente, une source modifiée, un créneau manquant ou une issue de
processus inconnue refusent sans publication de résultat. Cette récupération
conservatrice ne règle donc pas les lots partiels dont les observations manquent.
L’absence d’un PID ne suffit jamais à les libérer.

Un original privé `native-validation-reconstruction-…receipt` conserve le corps
assemblé avant le reçu global, sans remplacer de fichier. Son événement et son
horodatage sont réutilisés après une interruption seulement si son contenu reste
exactement lié aux sources/créneaux vérifiés. `finished_at` décrit alors l’observation
d’assemblage, pas une heure de sortie de processus reconstruite. Les résultats
des commandes restent ceux des originaux. La publication ou l’abandon recontrôle
ensuite les originaux et ses propres conditions transactionnelles. Une erreur
peut laisser l’un de ces fichiers visibles sans changement SQL ; elle ne prouve
pas un rollback. Un rejeu terminal conserve son chemin historique sans reconstruction.
Aucune acceptation de tâche ni reprise automatique de commande n’est ajoutée.

```mermaid
flowchart TD
    R[Reconciliation ou abandon explicite] --> G{Recu global lisible}
    G -->|Oui| H[Parcours original inchange]
    G -->|Erreur autre que absence| X[Refus et cause conservee]
    G -->|Absence confirmee| O[Proprietaire absent et origine SQL]
    O --> C[Source courante et candidat verifies]
    C --> S[Tous les creneaux originaux et lignes exactes]
    S --> Q{Wait connu ou non-invocation originale}
    Q -->|Non ou observation manquante| X
    Q -->|Oui| A[Original de reconstruction puis recu global]
    A --> P[Publication ou abandon revalide]
    P --> N[Aucune commande relancee ni acceptation]
```


## Inspection native du candidat complet avant revue finale

Après de vrais contrôles natifs gérés réussis, `task review-preview` vérifie en
lecture seule la provenance et la configuration ; `task review-inputs` matérialise
une projection d'inspection du candidat Git retenu. Ce chemin utilise uniquement
un candidat existant : aucun nouveau stage, job, permis, appel reviewer, débit ni
acceptation. Le contexte final de verdict, ses baselines acceptées et sa
publication restent à porter. `task review` conserve donc explicitement le refus
`review-managed-candidate-unported`, même après un aperçu réussi.

L'inspecteur vérifie le reçu privé v3, ses créneaux natifs enregistrés et la source
courante. Il épingle le candidat hors des transactions/verrous de réglages, puis
conserve ses descripteurs jusqu'à la matérialisation, à la réinspection finale
hors verrous et à leur fermeture vérifiée. Le chemin procfd appartient à ce
propriétaire ; il n'est jamais une référence publique ou un chemin réutilisable.
Aucune protection contre un écrivain malveillant du même UID n'est revendiquée.

La projection contient tous les chemins suivis du dépôt candidat conservé, y
compris le préfixe du sous-projet ; elle ne scanne ni la racine de travail Swarm,
ni les fichiers non suivis, ni l'origine Git vivante. Les fichiers texte sont lus
entièrement et comparés à leurs empreintes brutes enregistrées. Un lien symbolique
est représenté par sa cible littérale UTF-8, sans lecture de cette cible, même si
elle sort du dépôt. Contenu binaire/non UTF-8, mode non pris en charge, original
absent ou source modifiée refusent sans omission silencieuse ni troncature.

Les rapports canoniques et critères de la cohorte courante/acceptée sont joints,
avec politiques et résultats des contrôles fraîchement exécutés par ce job
cumulatif, identifiants d'origine et clés de transport distinctes. Le reçu de la
tâche cible reste présent aussi. La projection déclare `inspection_only=true`,
`native_invocation_supported=false`, `native_verdict_supported=false` et
`accepted_baseline_verdicts_verified=false` ; elle ne prétend pas vérifier les
avis historiques acceptés. Un résultat de contrôle dont la sortie est tronquée
reste une observation déclarée comme telle, pas une sortie complète inventée.

`task review-preview` présente un inventaire compact (`managed_inventory`).
Il distingue le nombre d’entrées du candidat et les chemins modifiés depuis
son parent enregistré. La liste indique les ajouts, suppressions, modifications
et changements de type. Un renommage apparaît comme un ajout et une suppression.
Le plafond de fichiers en vigueur et son dépassement éventuel portent sur
l’inventaire complet du candidat. Lorsque celui-ci dépasse le plafond, le
dossier de revue utilise les fichiers ajoutés ou modifiés et les entrées
déclarées des contrôles, sans doublons. Les suppressions figurent dans le delta.
Une entrée de contrôle inchangée et non textuelle conserve son chemin, son
empreinte vérifiée et son attribution au contrôle. Son contenu n’est pas
fourni et ne peut pas être cité. Une entrée déclarée absente du candidat
refuse. Le plafond et les bornes d’octets s’appliquent aux pièces sélectionnées.
Le contexte précise sa portée et le réviseur doit déclarer `unknown` si une
pièce requise par un critère lui manque. Le moteur continue de vérifier
l’intégralité du candidat et les reçus d’origine. Les dossiers qui tiennent
dans le plafond gardent leur représentation historique. Le dossier ciblé
contient le reçu attribué de la cohorte et les résultats des contrôles dans
le protocole de revue. Il ne répète pas la table intégrale des empreintes
d’artefacts du reçu de validation. La préparation ne
démarre aucun appel et ne valide aucune tâche.

Une acquisition de dossier ciblé confirme les identités Git et la liaison
au reçu des contrôles. Elle relit seulement les chemins du dossier, les
entrées déclarées et les artefacts de preuve utiles. Les empreintes des
autres fichiers décrivent les originaux au moment des contrôles. La
publication du résultat exige une vérification complète en lecture réelle.
Dans un dossier complet, les empreintes vérifiées dans le même passage
sont réutilisées entre les contrôles d’artefacts.

Chaque lecture du contrôle publié ouvre son reçu privé une fois. Le moteur
compare l’empreinte réelle au registre et contrôle chaque reçu d’étape. Un
nouveau passage relit ses originaux pour vérifier leur état courant.

Lorsque Codex est le réviseur, le préflight lie l’annonce locale du modèle et du
niveau d’effort sélectionnés. Une réécriture du cache portant sur son horodatage
ou d’autres modèles laisse cette preuve inchangée. Le retrait de l’annonce, un
cache illisible et une dérive de l’exécutable restent détectés. La première
admission d’une réservation portant l’ancienne empreinte du cache entier peut
refuser après une mise à jour. Utiliser la reprise correspondant à l’état du
processus réellement observé.
Les réservations des agents conservent leur empreinte historique du cache entier.

La réconciliation conserve la lecture des originaux historiques v3 sans autorisation.
La clôture explicite d’une revendication expirée sans enfant ni original utilise
`task review-retire-unstarted REVIEW_ID --root ROOT --input REQUEST.json --json`.
Le moteur lie cette décision à la révision courante du Work et la distingue
d’un original historique du fournisseur. La section sur la clôture explicite
décrit les entrées et les refus.

Dans Conduite, « Valider » utilise la publication native pour un candidat
géré dont la politique exige une validation humaine. Le précontrôle reste
en lecture seule. Le clic est soumis aux contrôles d’identité et de révision
de la route protégée. La publication enregistre ensemble le candidat et
l’état accepté. La fiche relit ensuite l’état du travail.
Elle n’autorise aucun appel au réviseur.

Dans `managed_inventory.control_inputs`, chaque pièce déclarée par un contrôle
est associée à sa tâche, au contrôle et à son chemin depuis le dépôt. Quand
la pièce est suivie par Git, son mode et l’empreinte du candidat retenu sont
fournis, même si le chemin est inchangé. Une pièce hors de l’inventaire Git
reste listée avec une empreinte Git absente. Cette liste n’ouvre pas les pièces.

Les réglages existants sont conservés : `review_delivery_files` borne l'inventaire
Git complet présenté, `review_context_files` compte tous les matériaux, doublons
attribués compris ; `review_source_bytes` compte leurs octets UTF-8 et
`review_context_bytes` le prompt final, framing et échappement compris. Le plafond
global de lecture de livraison s'applique aussi aux sources. Zéro signifie
explicitement aucune borne additionnelle ; valeur absente/négative ou dépassement
refuse. Les quotas publics persistés/réouverts et leurs validations existantes
sont utilisés ; aucune constante ou deuxième plafond n'est ajouté. Un refus ou
une erreur de fermeture conserve ses causes et ne vaut jamais permission.



## Protocole de citations du candidat en lecture seule

Pour un candidat géré, `task review-inputs` inclut `managed_protocol` dans sa
réponse et dans le prompt complet. Les entrées ordinaires conservent leur JSON
sans ce champ. Le protocole contient le contexte typé de la cohorte, son empreinte,
le catalogue complet de citations, l’empreinte du catalogue et `reply_schema`.
La version de citations2 et la portée d’inspection1 sont des formats de protocole,
non des réglages opérateur. Rapports canoniques, dernier essai enregistré,
producteur de soumission, contrats/politiques et observations du vrai job sont
attribués à chaque tâche. Leur présence n’authentifie pas un verdict antérieur.

Le catalogue utilise le même producteur d’originaux que le parseur de réponse.
Chaque source reste reconstituable octet pour octet, y compris les cibles
littérales des liens. Les métadonnées de cohorte/contrôles restent dans les matériaux attribués et le reçu ; elles ne deviennent pas des preuves sources d’implémentation. Les références proposées au modèle sont filtrées par les
limites de texte persistées dans Admin/API/CLI ; les originaux ne sont jamais
tronqués ou retirés du catalogue. Sans référence admissible, le schéma permet
encore `fail` ou `unknown`, mais pas un `pass` sans preuve. Les limites restent
exprimées en octets UTF-8, pas en caractères JSON Schema. Le parseur contrôle
également unicité des tâches/indices, couverture et appartenance des citations ;
un schéma seul ne prouve ni ces propriétés ni la vérité d’un critère. Pour une tâche sans critère, le schéma demande explicitement une liste vide, tandis que le parseur accepte aussi son absence : une représentation plus stricte, sans autorité supplémentaire. Le minimum de citation normalisée concerne seulement le repli Markdown ; les références du catalogue résolvent d’abord les extraits exacts des originaux.

Le plafond enregistré du prompt comprend le contexte, le catalogue et le schéma,
avec leur échappement JSON. `source_bytes` conserve son sens : somme des matériaux
originaux ; les duplications de représentation sont comptées dans le prompt.
Le contexte indique `inspection_only=true`, sans baseline acceptée fabriquée,
sans diff Git inventé et sans identifiant de blob déduit d’une empreinte SHA-256.
Le lancement natif géré, la vérification des verdicts des antécédents acceptés,
la publication et l’acceptation restent protégés. Une réponse syntaxiquement valide
reste une donnée, pas une permission ni une acceptation.

```mermaid
sequenceDiagram
    participant U as CLI inspection
    participant R as Root SQL et reglages
    participant C as Candidat retenu
    U->>R: Verifier job v3 et originaux publies
    R-->>U: Observations puis fermeture des verrous
    U->>C: Epingle existante et sources brutes
    U->>R: Source courante et cohorte sous snapshot
    U->>C: Textes complets et cibles de liens litterales
    U->>U: Catalogue commun au parseur et limites persistees
    R-->>U: Snapshot et reglages fermes
    U->>C: Reinspection finale puis fermeture des temoins
    U-->>U: Protocole inspection_only et SHA
    Note over U,R: Aucun appel reviewer ni acceptation
    U->>R: Demande native task review distincte
    R-->>U: Refus tant que protocole final non raccorde
```


## Ajouter des observations opérateur à la revue gérée

L’opérateur du projet peut déposer un JSON UTF-8 dans
`docs/swarm-review-evidence/{work_id}/{task_id}.json` sous la racine du projet,
hors de la copie du candidat. La version 1 porte `schema_version`, `work_id`,
`task_id`, `attempt_id`, `candidate_commit`, `report_sha256` et `observations`.
Chaque observation donne un `criterion` unique compté à partir de 1, une `source`
et un `detail`. La pièce est attribuée à l’opérateur. Le vérificateur décide
si elle démontre le critère. Un fichier absent préserve le comportement existant.
Une liaison invalide, un type de fichier dangereux, un indice répété ou une limite
dépassée refuse. Les octets d’origine entrent dans le catalogue et le contrôle
de fraîcheur des artefacts. Le prompt ciblé donne l’index des pièces et réutilise
le texte porté par le protocole. Les observations opérateur se lisent dans les
segments du catalogue du prompt. Le protocole conservé et les entrées publiques
gardent les originaux exacts. `review-inputs` les restitue même lorsque le quota
est exactement consommé. L’exécution reste soumise à son admission et à son quota.

Dans une revue cumulative, le supplément d’une tâche déjà acceptée hors cible
reste lié à sa publication native vérifiée, avec son commit, sa tentative et
l’empreinte de son rapport d’origine. La tâche soumise reste liée au candidat
courant. Une liaison historique incohérente refuse avant tout appel au réviseur.
Les contrôles et l’avis de la cohorte restent requis sur le candidat courant.

En mode ciblé, un rapport Git au chemin canonique et aux mode et empreinte
attendus référence le rapport de soumission complet déjà présent dans le
dossier. L’inventaire garde le chemin et l’empreinte vérifiés. Une pièce
de contrôle inchangée peut être identifiée comme binaire si un octet NUL
est observé dans la borne de lecture. Les limites et le refus des textes
trop longs restent appliqués.

Le message ciblé au réviseur réutilise le texte fourni dans
le catalogue de citations et conserve les identifiants et digests canoniques.
Les citations utilisent les tuples `[id, texte]`. Les segments ordonnés
portent la référence `n` pour du texte littéral et `-n-1` pour le contenu
échappé d’une chaîne JSON. Les décalages et tailles se déduisent des octets
reconstruits. Un renvoi de contrôle donne l’empreinte de son original complet.
Le schéma du message partage les formes de réponse quand leurs contraintes
coïncident. Les originaux complets et le protocole du validateur gardent
leur format canonique.

Après un échec de protocole géré attesté à exit zéro, `review-archive-failure`
peut conserver la réponse en historique sans la transformer en avis. Un avis
enregistré ou une réponse que le décodeur courant reconnaît comme favorable
reste exclu de cet archivage.

## Vérifier une sortie de cohorte fournie

`task review-check ID --root ROOT --input FILE --json` reprend les quatre champs
de `review-inputs` (`schema_version`, `event_id`, `expected_revision`, `task_id`)
et exige `prompt_sha256`, empreinte du prompt original, ainsi que `output`, chaîne
UTF-8 contenant les événements JSONL fournis. Les champs inconnus ou répétés
sont refusés. La limite technique d’entrée de commande reste celle du lecteur
commun ; aucun plafond métier supplémentaire n’est introduit.

Le moteur reconstruit les entrées complètes avec les réglages persistés courants,
garde les témoins du candidat pendant le décodage puis réinspecte et ferme
explicitement ces témoins avant de retourner. Une empreinte de prompt périmée,
un candidat ordinaire, une cohorte incomplète, des indices répétés, des citations
invalides, un outil déclaré ou un flux sans fin explicite refusent. Les limites
Admin de réponse, d’événement et de texte sont réellement consommées ; un refus
conserve sa cause et ne produit aucun résultat partiel sur la sortie CLI.

Le décodeur géré accepte le JSON brut ou un bloc Markdown complet étiqueté
`json`, avec chaque délimiteur sur sa propre ligne et sans texte autour. Les
limites persistées couvrent la réponse complète, dont les octets et l’empreinte
d’origine sont conservés. L’objet interne est soumis aux mêmes contrôles de
champs, cohorte, citations et verdict que le JSON brut. Un critère `unknown`
empêche toujours un avis favorable.

Le résultat contient l’opinion parsée et les empreintes du contexte, du catalogue
et de la réponse. `supplied_output_checked=true` décrit seulement les octets
fournis. `provider_started`, `review_recorded`, `native_execution_proven`,
`reviewer_authenticated`, `verdict_applicable` et `task_accepted` restent faux.
Même un avis `pass` ne prouve ni l’exécution du fournisseur, ni son identité,
ni la vérité des critères. Aucun débit, réservation, verdict enregistré ou
changement du Work n’a lieu. Aucun endpoint HTTP ou écran supplémentaire n’est
ajouté. Le lancement natif géré et sa publication restent à raccorder ;
`task review` conserve son refus de protection.

La recette permanente `native-managed-review-check.json` distingue les cas
positifs, les refus et l’absence de mutation. Les tests unitaires du décodeur
contrôlent séparément la conservation des octets et causes après échec.

```mermaid
sequenceDiagram
    participant U as CLI review-check
    participant R as Root et reglages persistants
    participant C as Candidat retenu
    participant D as Decodeur sans outils
    U->>R: Revision, tache, SHA du prompt et JSONL fourni
    R->>C: Retenir et lire les originaux
    R->>R: Reconstruire protocole et verifier SHA
    R->>D: Limites Admin et cohorte complete
    D-->>R: Opinion ou refus avec cause
    R->>C: Reinspecter puis fermer les temoins
    R-->>U: Donnees seulement, sans verdict applicable
    Note over U,D: Aucun appel fournisseur ni acceptation
```


## Lancement natif du reviewer géré et reprise des originaux

Le parcours CLI `task review ID` raccorde le candidat géré aux étapes existantes
de réservation, enregistrement de l’enfant, permission, transport sans outils
et publication de l’avis. Le candidat est acquis hors des verrous Root/réglages/SQL
et conservé par le contrôleur jusqu’au résultat. Les étapes ultérieures et
l’enfant reprennent un témoin sur le même job de contrôles, avec égalité complète
de la revue courante « running » ; aucune entrée JSON ne peut fournir cette
permission interne. Git ne s’exécute pas sous les snapshots SQL. Les fermetures
explicites préservent les causes primaires et secondaires.

La préparation interne conserve les mêmes réglages Admin, réservations, droits
de mission, fournisseur/modèle, empreinte exécutable et durée de validité initiale.
Son contrôle d’environnement crée puis retire un fichier de sonde : ce parcours
n’est pas une simple lecture. Le mode d’entrée natif annonce son support du
transport et de l’enregistrement ; l’inspection `review-inputs` reste sans grant.
Ces faits de protocole ne sont pas des politiques opérateur. Aucun délai, essai,
plafond ou repli vers le parseur d’une tâche isolée n’est ajouté.

Chaque tâche du plan canonique (tâche sélectionnée et antécédents acceptés) doit
figurer dans la réponse. Le parseur vérifie candidat, catalogue, critères et
citations de toute la cohorte. Le journal privé conserve le protocole original,
les limites de réponse/texte réellement enregistrées, le SHA du prompt, les octets
de réponse et les observations du processus. La publication compare aussi les
entrées et réglages courants ; un ancien plafond ne vaut pas permission courante.
Le contexte canonique public est adressé par son contenu ; certificat et événement
conservent les attributs existants `managed_tasks`, `candidate_commit`,
`previous_candidate`, `context` et `context_sha256`. La raison agrégée suit le
contrat Go ; seul le résultat de la tâche sélectionnée est enregistré sur elle.

Une cohorte partielle ou un transport invalide produit une erreur explicite avec
original conservé. Une publication refusée après un appel terminé garde le job
et sa réservation : après réparation de la cause, `task review-reconcile REVIEW`
applique l’original, sans nouvel appel. Un rejeu exact de `task review` ne réexécute
pas le fournisseur. Les corruptions du contexte/certificat/journal refusent ; une
restauration exacte permet la reprise. Aucune consommation n’est effacée et aucune
usage fournisseur déclarée n’est assimilée à une facture ou à un coût nul.

**Limite d’autorité conservée :** il s’agit d’un avis natif sur le candidat courant,
jamais d’une acceptation de tâche. Les verdicts historiques de baseline ne sont
pas vérifiés par ce contexte `inspection_only`. Le consommateur d’autorité
`verify_current_native_review` refuse encore les usages gérés d’acceptation/reprise
de production tant que ce contrat n’est pas porté ; la lecture du résultat pour
le contexte superviseur ne lève pas ce refus. Un avis `passed`, un certificat ou
`verdict_applicable` ne clôt donc ni tâche ni mission. Le superviseur conserve la
décision métier, sous les preuves requises par le moteur.

```mermaid
sequenceDiagram
    participant U as CLI task review
    participant C as Candidat retenu
    participant R as Root et reglages
    participant H as Enfant prive
    participant P as Fournisseur sans outils
    U->>C: Retenir le candidat hors verrous
    U->>R: Claim, debit et reservation atomiques
    U->>R: Enfant observe puis permission distincte
    R-->>H: Canal prive, identite noyau et grant
    H->>C: Reprendre le meme candidat avant snapshot
    H->>R: Verifier revue running et entrees completes
    H->>P: Executer avec le prompt scelle
    P-->>U: JSONL de toute la cohorte
    U->>U: Attendre, decoder, conserver journal et politique
    U->>C: Reinspecter les sources avant publication
    U->>R: Contexte adresse par contenu et avis atomique
    R-->>U: Avis enregistre, aucune acceptation
    U->>R: Reconcile ou rejeu exact
    R-->>U: Original verifie sans appel fournisseur
```

## Prépublication native gérée — observation courante

`swarm task publication-preview WORK --input REQUEST --root ROOT --json`
consomme la même enveloppe stricte que les contrôles natifs :
`schema_version: 1`, `event_id`, `expected_revision`, `task_id`. L’événement est
une coordonnée syntaxique de lecture ; aucune ligne d’événement n’est créée.
L’API Root correspondante est `preview_managed_publication`.

La lecture vérifie l’original privé encadré, le job/événement/certificat de revue,
le contexte public et les originaux des contrôles. Elle retient ensuite le vrai
candidat hors des réservations Root/SQL, recontrôle sa cohorte, ses politiques,
les tentatives/producteurs, contrats et rapports canoniques, puis rafraîchit les
sources et revalide l’état et les réglages. Les descripteurs sont fermés
explicitement, même après erreur. La tâche soumise, ou bloquée par ce même avis défavorable, est observée sans
droit de relance. Un avis `changes_requested` peut être observé
mais porte aussi `managed-passed-opinion-required` ; un échec de protocole sans
verdict, une source altérée, une révision périmée ou une preuve incomplète refuse.
Aucune erreur inconnue ne devient un résultat vide.

Un succès de lecture expose `native_original_verified` et
`current_candidate_verified`, les identifiants/empreintes et les tâches de la
cohorte. `publication_supported` indique le protocole initial sans baseline
acceptée ; `publication_ready`, `provider_started` et `task_accepted` restent faux.
`blockers` distingue l’admission finale réservée au writer de la baseline
cumulative non portée. Ce sont des capacités du produit, pas des politiques
opérateur ni des plafonds de cohorte. Les valeurs effectives restent celles d’Admin.
La CLI referme Root avant sa sortie/flush ; une sortie refusée n’autorise aucun
nouvel appel. Ni identité de reviewer, ni vérité des critères, ni permission ou
bail de fraîcheur ultérieur ne sont établis. L’acceptation existante reste refusée.

L’acceptation gérée doit aussi publier atomiquement le pointeur candidat et les
preuves cohérentes de la cohorte ; modifier seulement le statut reproduirait une
acceptation que la prochaine copie worker ne contient pas. Le protocole initial est porté ci-dessous ; le contrat Go
`managed_integration.go` reste la référence de la baseline cumulative à porter.

```mermaid
sequenceDiagram
    participant U as Opérateur / superviseur
    participant R as Root / CLI
    participant O as Originaux natifs
    participant C as Candidat retenu
    U->>R: publication-preview (tâche, révision)
    R->>O: Vérifier avis, contrôles, contexte et certificat
    R->>C: Retenir et rafraîchir hors verrous SQL
    R->>R: Comparer cohorte et état courant
    R->>C: Rafraîchir puis fermer explicitement
    R-->>U: Observations vérifiées et blocages explicites
    Note over R,U: La prévisualisation seule ne publie ni accepte
```

## Première publication native gérée — transaction protégée

`swarm task publish WORK --input REQUEST --root ROOT --json` utilise la même
 enveloppe native stricte (`schema_version`, `event_id`, `expected_revision`,
`task_id`). `RootStore::publish_managed_candidate` publie le premier candidat
vérifié et accepte la tâche soumise dans **une même transaction SQL** : pointeur
`repository.candidate_commit`, tâche, ligne worker `integrated` et événement
`managed.publication`. L’événement conserve une requête canonique contenant le
travail accepté ; `request` et `payload` portent les mêmes octets conformément au
contrat de stockage existant. Aucun branchement Git consultatif n’est modifié.

Le moteur retient et rafraîchit le candidat hors des verrous SQL, puis exige les
originaux natifs passés, la cohorte complète, les producteurs/tentatives terminés,
les politiques courantes, les rapports Git réellement committés, les artefacts,
le contexte projet, la gate et les prérequis. Il exclut les workers, contrôles et
revues encore actifs. Une preuve opaque interne lie la transition commune aux
entrées vérifiées ; aucun booléen de requête ne contourne les contrôles.
Les noms `candidate/`, `candidate-link/` et `cohort/` désignent des sources typées :
blobs Git, cible littérale de lien Git et rapports de cohorte attribués. Ils ne
sont pas interprétés comme des fichiers ordinaires sous la racine.

Le premier protocole exige une baseline initiale sans tâche déjà acceptée et un
pointeur candidat égal au commit de base. Une baseline cumulative refuse avec
`managed-publication-accepted-baseline-unported` : c’est une frontière de portage,
pas un plafond opérateur ni une acceptation implicite d’une seule tâche par job.
La lecture `publication-preview` annonce désormais `publication_supported` pour
cette frontière initiale ; `publication_ready` reste faux et le blocage
`managed-publication-write-admission-required` rappelle que seule la transaction
protégée réalise l’admission finale. La prévisualisation seule ne constitue jamais une permission de publication.

Un rejeu exact vérifie le reçu canonique, la ligne normalisée, les originaux et
l’état accepté courant, sans appel fournisseur, contrôle ou débit. Une collision,
une preuve absente ou une dérive refuse. La lecture d’une preuve de revue native
gérée exige maintenant la publication réelle et les blobs Git ; `task update`
ne peut pas accepter directement un candidat seulement prévisualisé. Les
lecteurs historiques de workers peuvent observer une ligne intégrée uniquement
avec son reçu ; une nouvelle exécution exige toujours la ligne `ready` originale.
Les erreurs de commit ou de fermeture conservent leur cause et, lorsqu’il est
connu, le travail enregistré ; une erreur ne signifie pas toujours rollback.

La recette `native-managed-first-publication` utilise uniquement des fixtures
inertes isolées. Les injections SQL temporaires résident dans le test Rust nommé
`first_publication_sql_rollback_preserves_all_state`, lancé explicitement avec
une fixture réelle ; un trigger permanent étranger serait refusé dès l’ouverture
et ne prouverait pas le rollback visé. Tests locaux, revue statique GLM,
qualification du profil et livraison installée restent des preuves distinctes.
L’acceptation de mission, le juge global et les baselines cumulatives restent ouverts.

```mermaid
sequenceDiagram
    participant S as Superviseur / opérateur
    participant R as Root natif
    participant C as Candidat retenu
    participant D as SQL canonique
    S->>R: task publish (tâche, révision, événement)
    R->>C: Retenir et rafraîchir hors transaction
    R->>D: BEGIN IMMEDIATE, état et réglages courants
    R->>R: Originaux, cohorte, Git, gate, prérequis, propriétaires inactifs
    alt Preuve manquante ou écriture incohérente
        R->>D: ROLLBACK explicite, causes conservées
        R-->>S: Refus, aucun succès vide
    else Admission et écritures vérifiées
        R->>D: Candidat + tâche acceptée + worker intégré + reçu
        R->>D: COMMIT
        R-->>S: Publication enregistrée, aucune mission acceptée
    end
    S->>R: Rejeu du même événement
    R->>D: Vérifier reçu et état courant
    R-->>S: Rejeu sans fournisseur ni débit
```

Le lecteur rapproche aussi empreinte complète, contrat de cohorte, commit résultat,
producteur et tentative avec le candidat relu dans l’original privé des contrôles.
Un reçu SQL canonique et une ligne worker cohérents entre eux ne suffisent pas :
modifier leurs coordonnées ensemble reste refusé. Le contre-exemple conservé
montrait une empreinte déclarée non rapprochée ; la recette
`native-managed-publication-current` couvre les altérations et leur restauration.

### Copie après publication native

Le candidat publié peut exister uniquement sous `refs/swarm/native-candidates`.
Avant checkout, la préparation du worker récupère explicitement son OID depuis
le descripteur tenu du dépôt géré ; les branches ordinaires du clone ne suffisent
pas. La politique Git persistée reste celle des autres opérations. Un échec de
clone/fetch/checkout conserve sa cause et le staging ; aucun retour silencieux
à la base initiale, publication de branche ou nouvelle acceptation ne suit.
La recette `native-post-publication-worker` couvre un worker dépendant réel, le
contenu du prédécesseur, le rejeu de préparation et le refus/restauration d’une
copie absente. La publication cumulative et ses projections restent distinctes.

```mermaid
flowchart LR
    A[Candidat publié canonique] --> B[Fetch exact depuis le bare tenu]
    B --> C[Checkout dans une copie attribuée]
    C --> D[Gardes et admission du worker dépendant]
    D --> E[Exécution et règlement ; aucune acceptation implicite]
```

La préparation contrôle aussi les prérequis communs avant tout effet de copie.
Un refus de dépendance ne doit pas laisser une copie finale bloquant la prochaine
admission ; le writer conserve son recontrôle complet, sans permis mémorisé.

### Baseline native acceptée avant le candidat suivant

`task baseline-preview WORK --input FILE` utilise l’enveloppe native stricte
`schema_version`, `event_id`, `expected_revision`, `task_id`. L’événement est une
syntaxe de requête, sans écriture. Le résultat rapproche chaque tâche acceptée
de sa publication canonique, de ses originaux privés/publics, du rapport Git et
de la fraîcheur des contrôles/revues/prérequis selon les paramètres persistés.
Il expose seulement identifiants et empreintes, le candidat courant et les
révisions. Une baseline initiale vide a `baseline_present=false` et
`baseline_verified=false` ; une preuve manquante ou altérée est une erreur,
jamais une baseline vide réussie. Work et paramètres sont recontrôlés après lecture.

La préparation de candidat et les observations de contrôles natifs consomment
le même lecteur avant création/claim. Une preuve ancienne invalide empêche donc
le prochain candidat ou job. Après restauration exacte, les mêmes originaux
restent réutilisables ; aucune tentative, réservation ou consommation n’est remise
à zéro. Les lectures peuvent exécuter Git sous sa politique de délai persistée.
Cette CLI/Root n’ajoute ni réglage opérateur, ni bouton web/API HTTP.

`publication_authorized`, `provider_started`, `task_accepted` restent faux :
la baseline concerne le candidat publié antérieur. Une nouvelle cohorte doit
contrôler/revoir tous ses critères sur le candidat suivant. Projections et
publication cumulative restent explicitement non portées par cette tranche.

```mermaid
flowchart TD
    A[Tâches acceptées au candidat publié] --> B[Publication canonique et originaux]
    B --> C[Rapports Git, politiques et fraîcheur actuelles]
    C --> D[baseline-preview : données vérifiées, aucun droit]
    C --> E[Préparation du candidat et du job suivants]
    E --> F[Nouveaux contrôles et avis de toute la cohorte]
    F -. À porter séparément .-> G[Projections et publication cumulative]
    B -->|Preuve invalide| H[Refus avant candidat ou job ; restauration requise]
```


### Publication cumulative native — contrat du portage suivant

Cette section actualise la frontière initiale décrite ci-dessus ; sa recette et
sa livraison sont suivies dans le plan S2 cumulatif. Le reçu SQL natif v1 reste
strictement initial, octets inchangés. Un reçu v2 cumulatif lie la publication
précédente par événement et empreinte, la base originale du worker et le parent
du nouveau candidat séparément. Par exemple, le worker B né de C0 peut produire
un résultat intégré sur C1 pour former C2. La mise à jour conditionnelle du worker
utilise C0 ; le candidat utilise C1. Aucun ancien avis n'est réaffecté à C2.

Le lecteur itératif rapproche chaque ligne intégrée de son événement canonique,
vérifie la chaîne de candidats/révisions, conserve exactement les anciennes tâches
acceptées et exige une nouvelle tâche par publication. Le pointeur terminal et
l'ensemble accepté doivent correspondre au Work actuel. Les lecteurs Root ajoutent
les originaux natifs et la provenance réelle du worker, les rapports Git et la
revue/les contrôles de toute la cohorte sur le dernier candidat. Un historique
intact seul ne remplace pas cette dernière preuve ; aucun seuil caché de chaîne
ni nouvelle politique d'arrêt n'est ajouté. Causes et échecs de fermeture restent
conservés. Publication et règlement worker restent une seule transaction SQL ;
rejeu n'entraîne aucun appel/débit, et ne signifie pas fin du travail métier.

```mermaid
flowchart TD
    A[Worker A et B partis de C0] --> B[Publication initiale C1 : reçu v1]
    B --> C[Candidat C2 : parent C1, résultat worker B de C0]
    C --> D[Contrôles et revue fraîche de toutes les tâches]
    D --> E[Publication v2 atomique : précédent lié et worker base C0]
    E --> F[Anciennes tâches et originaux préservés]
    F --> G[Lecture actuelle : chaîne plus dernière preuve de cohorte]
    G -. S3 à porter .-> H[Fin métier explicite du superviseur]
```


### Publication cumulative vérifiée et installée — dev128

Le contrat ci-dessus est maintenant exécuté en local : deux publications natives
C1 puis C2, base originale du deuxième worker C0 préservée, six contrôles et revue
courante des deux tâches. La première tâche/son avis ne sont pas réécrits. Les
rejeux des deux reçus restent lisibles après C2 ; un troisième worker reçoit une
vraie copie à C2 avec les deux rapports. La hausse nécessaire du quota de revue
est explicite via preview/apply/reopen, consommation2 préservée pour capacité3,
pas une hausse automatique du moteur. Les règles de fin du superviseur S3 restent
ouvertes ; la publication n'achève pas le besoin métier.

La recette de naissance est `native-cumulative-publication` ; son parcours de
reprise maintenu `native-cumulative-publication-readback` vérifie les étapes
retenues9 publication/2 réglages/4 worker et cinq observations publiques actuelles.
Deux recettes initiales échouées restent FAIL (schéma de fixture puis quota),
leurs étapes réussies sont explicitement réutilisées. Les quatre pannes SQL sont
testées par le SDK TEMP distinct du profil public sans fixture. Le binaire
installé128 passe le readback et14 contrôles Version FR/EN, sans changer les Works
réels. Les originaux créés en125 sont vérifiés par128 ; pas d'équivalence globale
de deux builds déduite. Voir le rapport S2 cumulatif dans le plan de migration.

Les lectures historiques ne réaffectent pas l'ancien avis au dernier candidat :
chaque ancien Task garde sa custody, et la dernière revue/les contrôles complets
portent sur le pointeur terminal. Les plans sont renormalisés sous les réglages
courants ; un défaut non utilisé ne suffit pas à invalider un contrôle explicite,
une limite réellement dépassée refuse. Pas de cache de preuve survivant à l'appel,
confinement même UID ou photographie atomique du filesystem établis par ces tests.

### Intégrité des publications historiques cumulatives

Le lecteur commun `managed_publication::writer::current` vérifie les originaux
natifs de **chaque** publication antérieure, même si l'appelant demande la tâche
la plus récente. Le chaînage SQL et la dernière revue de cohorte ne remplacent
pas ces preuves. Un ancien certificat, contrôle, résultat worker ou rapport
altéré refuse donc aussi le rejeu exact de la dernière publication. Le refus
conserve les causes et n'ouvre ni nouvel appel, ni événement, ni réacceptation.
La charge suit la chaîne conservée sous les politiques Git persistées existantes ;
aucune limite de taille ou échéance globale nouvelle n'est ajoutée.
Voir `tools/verification/recipes/paea-current-managed-git-publication.json` et
`tests/paea_historical_publication_test.py` pour le témoin cumulatif inerte,
les corruptions/refus et les restaurations. Cela n'atteste pas un acteur humain,
une autorisation PAEA courante ou un effet Git protégé.

## Fraîcheur des entrées locales et renouvellement explicite (Gi.eth)

Le cadre privé de candidat natif v2 conserve la sélection des fichiers réguliers
présents dans le workspace avant le lancement des contrôles, y compris ceux que
la politique n'a pas déclarés. Leurs empreintes rejoignent les artefacts et la
source native ; les lecteurs de revue/publication relisent cette sélection et
rapprochent la source de l'original. Une modification, absence ou lecture refusée
bloque la réutilisation ; une erreur IO ne devient pas un succès vide.

Les fichiers générés ensuite par les contrôles sont des sorties, pas des entrées
initiales. Les liens suivis gardent leur contrat de cible littérale ; un lien non
suivi présent à l'admission refuse. Métadonnées Git et IPC ne sont pas un contenu
régulier inventorié. Ce garde ne constitue ni confinement OS, ni inventaire des
programmes, bibliothèques, environnement ou autres dépendances externes. Il ne
fournit pas automatiquement le contenu privé au reviewer : une empreinte seule
ne suffit pas à juger un critère dont l'original manque.

`swarm-rust task review-refresh WORK --root ROOT --input FILE --json` utilise
l'enveloppe native `schema_version:1`, `event_id`, `expected_revision`, `task_id`.
Sur tâche gérée soumise et inactive, il vérifie les vrais originaux d'un avis
favorable puis un changement d'entrée réellement observé (ou l'absence du lien
sur un ancien cadre v1). Un avis toujours applicable, une mauvaise révision, un
job actif ou une lecture incertaine refuse. Il archive l'avis dans
`previous_reviews`, retire les contrôles/gate courants et enregistre un événement
`task.review-refresh` atomiquement ; les reçus privés/publics, tentatives, appels
et dépenses antérieurs demeurent. Rejeu exact sans nouvel appel ni remise de
compteur. La suite explicite est `task validate` → `task review` → `task publish`,
avec nouveaux contrôles et nouvel avis applicables ; le renouvellement n'accepte
rien et ne transforme pas un contrôle échoué en succès. Les cadres historiques
ne sont pas réécrits pour leur attribuer un inventaire qu'ils n'avaient pas.
Cette commande CLI n'ajoute pas de bouton UX ou de parcours HTTP de mutation.

Recette maintenue : `tools/verification/recipes/gieth-review-refresh.json` ; suivi,
preuves et limites : [cadrage et résultats Gi.eth](../plans/actions-confiance/GIETH-REVUE-V1-V2-CADRAGE.md).

La commande `task review-refresh` figure dans l’aide CLI française et anglaise. Ce renvoi décrit le renouvellement explicite des preuves ; l’aide n’accorde aucun droit de revue, publication ou acceptation.

## Clôture explicite d'une revendication non démarrée

`task review-retire-unstarted REVIEW_ID --root ROOT --input REQUEST.json --json`
exige l'enveloppe `schema_version:1, event_id, expected_revision, task_id`.
Sur Linux, le moteur exige une revendication expirée, le départ confirmé du
propriétaire d'origine sur le même hôte, le Root physique associé au job et
une connexion à sa base courante vérifiée. Permission, enfant ou reçu existant
font refuser la clôture. L'expiration seule ne prouve pas le départ.

La transaction archive l'avis courant comme périmé, vide son emplacement
courant et termine le job sans verdict. L'événement `review.claim-retired`
est distinct d'un original fournisseur. Le registre conserve son empreinte
dans `receipt_sha256` pour ce terminal sans permission uniquement. Aucun
fichier de reçu fournisseur n'est produit. Les appels, réserves financières,
tentatives et contrôles sont conservés. Une revue ultérieure doit satisfaire
à nouveau les gardes de source, budget et lancement. Le rejeu exact de la
clôture, de l'ancienne demande ou de la réconciliation lit la décision passée
et restitue le Work courant sans modifier une nouvelle revendication.

Le SDK de qualification conserve avant assertion l'argv, les empreintes du
binaire et du profil, les canaux bruts même partiels, le code/signal et une
relecture du Work. Les erreurs de capture/publication sont conservées avec
l'issue primaire. Une sortie non nulle ou une attente incertaine demande cette
relecture sans présumer l'absence d'effet. Le SDK nécessite une fixture neuve
dont la revendication provient du producteur réel, avant tout helper. Son
exécution et le générateur d'une telle interruption restent à qualifier.

La création des lecteurs du SDK utilise une opération faillible. Le contrôleur
conserve chaque pipe indépendamment de la closure et garde les handles des
lecteurs créés jusqu'à leur jonction. Un refus de lecteur déclenche la
récupération explicite du seul enfant de fixture possédé, puis la collecte
des canaux conservés. L'intention de commande ne décrit pas un état courant :
le démarrage observé et le PID sont enregistrés séparément. Les erreurs de
wait/kill/reap et les paniques de lecteur restent des issues à qualifier ;
un payload opaque ou un préfixe mémoire perdu ne devient pas une preuve
complète. Le protocole de refus avec enfant inerte possédé reste à exécuter.

La garde de processus inerte est un second test ignoré, distinct du SDK métier.
Elle utilise un interpréteur explicitement identifié et haché, un protocole fini
sur stdin/stdout/stderr et quatre enfants neufs : témoin, refus lecteur 1,
nouveau témoin, refus lecteur 2. Les préfixes réels doivent être reçus avant
injection. Le refus de factory simule EAGAIN ; il ne constitue pas une
reproduction d'épuisement système. Chaque cas conserve l'intention, le
démarrage, les canaux, le wait et les jonctions avant assertion. Cette garde
et le SDK métier attendent leur exécution réservée.

Le programme Python de la garde est conservé dans une chaîne Rust brute.
La vérification syntaxique doit porter sur les octets effectivement rendus :
l'ancienne chaîne ordinaire décodait les quatre séquences antislash-n et
produisait un Python invalide. La preuve privée conserve ce refus puis la
charge corrigée et ses constantes AST de 10/10/9/9/1 octets. Cette vérification
compile seulement la syntaxe Python ; le témoin réel et les refus restent
à exécuter dans le créneau de qualification.

Préparation06 propose un producteur cfg(test) distinct. Une nouvelle fixture
de sources/contrôles publics précède sa revendication par claim::record.
Le producteur vérifie la fraîcheur avant et après le commit réel, conserve
l'échéance originale, le propriétaire, le débit et la réserve, puis attend
uniquement cette échéance sans entrer dans le helper. Il quitte ensuite le
processus de test. Son parent doit attendre la fin effective et la reprise
doit vérifier le départ sur l'hôte d'origine. Le fichier du producteur ne
prouve pas ce départ à lui seul. Le code est préparé, non exécuté ni qualifié.

Préparation07 corrige uniquement la proposition06 : avant toute projection ou
fermeture, le producteur conserve l'identité/révision portée par recorded_work(),
y compris si claim::record échoue après commit et libération. Sans Job retourné,
aucun Job n'est inventé. Les états « appel non tenté », « Work enregistré connu »,
« Job existant observé » et « issue inconnue » sont séparés ; une erreur sans
métadonnées ne prouve jamais un rollback. Les causes typées de l'opération,
publication et fermeture restent dans les enveloppes Cleanup/WorkRecorded.
producer-observation.json précède la fermeture contrôlée ; producer-finalization.json
en conserve ensuite le diagnostic sûr. L'échec de publication de ce dernier reste
une erreur, même si un fichier est visible. Le parent doit exiger la sortie réussie
et les preuves applicables, jamais la seule présence d'un fichier. Une garde
synthétique des enveloppes est proposée ; aucune injection SQL réelle, compilation
ou exécution n'a qualifié07. Les versions05/06 et leurs refus restent conservés.

Préparation08 corrige le dernier consommateur de la proposition07. Un propriétaire
d'erreur local au producteur garde l'objet typé d'origine et fournit à Debug/Display
la projection sûre complète des branches et les métadonnées Work connues. Ainsi le
retour Result consommé par libtest peut les représenter même si la dernière preuve
fichier manque ; les messages privés ne sont pas rendus. Tous les retours du
producteur, y compris les erreurs d'entrée avant claim, passent par cette enveloppe.
RootStoreError global reste inchangé. Une garde de la représentation Box<dyn Error>
et du trait Termination est proposée, sans exécution. Le parent doit toujours
conserver stderr et attendre le processus ; une sortie perdue ou non flushée n'est
pas rendue durable par cette enveloppe. La qualification du compilateur/profil réel
et la capture du parent restent ouvertes. Les versions05/06/07 sont préservées.

### Diagnostic d’une revue en erreur

Le détail de la tâche affiche le contexte du budget et le reçu de la dernière
revue en erreur pour la même révision. Si la tâche ou la révision change pendant
la lecture, la réponse ne remplace pas le détail courant. Le diagnostic peut
montrer le code de sortie et un refus signalé par le fournisseur. Il conserve
l’identifiant du reçu et l’état du bouton de validation. Le contrôle navigateur
vérifie ce refus en anglais et conserve les contrôles de lecture, de comptage
et de filtrage des fichiers du détail de tâche.

Le contrôle ciblé sur dépôt géré utilise la version 2 de la requête pour
la prévisualisation, l’exécution et la réconciliation. La revue, le retrait
des réservations et les autres consommateurs de cette enveloppe gardent la
version 1. Les deux formats refusent les champs d’acteur, d’origine, de
commande et de producteur fournis par l’appelant.

## Registre de progression de publication et sélecteur de revue (E1, S01-A)

Candidat de la branche `claude/s01-e1-progress`. Non fusionné, non installé, sans
revue indépendante. Décision de Fabrice du 9 décembre 2026 : E1 avant le
sélecteur, sur le chemin managed.

### Ce que le registre ajoute

Le registre des jobs ne distingue pas un job `permitted` dont la publication n'a
jamais commencé d'un job dont la publication a commencé puis échoué. Le registre
`native_review_progress` (module `reviewer_native/progress.rs`) enregistre cette
progression, une ligne par job, avec une séquence qui sert de clé de
comparaison-échange.

```mermaid
stateDiagram-v2
    [*] --> awaiting_original: claim (même transaction)
    awaiting_original --> ready: original écrit et synchronisé
    awaiting_original --> publication_committed: retrait sans original (non démarré)
    ready --> publication_committed: intention inscrite avant tout effet
    publication_committed --> final: phase terminale du job (même transaction)
    publication_committed --> publication_committed: échec ou reprise dans le même mode
```

Comportement implémenté et exercé par les bancs du 10 décembre 2026 ; la
transition « retrait sans original » est exercée par le cas `claim-retired`
(retrait de claim) ; le mode non démarré du publieur n'est couvert que par les
tests unitaires.

| Transition | Producteur | Garantie | Limite |
| --- | --- | --- | --- |
| Inscription | `claim.rs`, dans la transaction de la claim | Le job et sa ligne existent ou n'existent pas ensemble | Un job créé par un binaire antérieur après la création du registre n'a pas de ligne : il est refusé `review-progress-enrollment-missing`, sans repli vers le chemin historique |
| Prêt | `runtime.rs::original_ready`, après écriture de l'original | L'empreinte de l'original est liée à la ligne | Ne dit pas que le propriétaire s'est arrêté |
| Intention | `publication.rs::engage`, transaction propre, avant la garde du candidat et tout fichier | Un job engagé ne redevient jamais prêt ; reprise seulement dans le même mode | Le retrait de claim de `unstarted.rs` ne passe pas par ce chemin : voir la ligne suivante |
| Retrait de claim | `unstarted.rs::retire_unstarted_task_review`, dans la transaction du retrait (commit `190a427b75`) | La ligne passe de `awaiting_original` à `final`, intention = événement de retrait, mode `claim-retired` ; tout autre état refuse `review-unstarted-progress-conflict` | Exercé par le cas `claim-retired` : ligne `final`, séquence 3, rejeu exact sans changement |
| Final | `publication.rs::record_mode`, avec la phase terminale | Même intention, même transaction | — |

Une époque sépare les jobs antérieurs au registre (historiques : chemin de
réconciliation inchangé, aucune preuve de non-publication) des jobs inscrits.

### Sélecteur automatique

`run_next_mission_review` ne dépasse une revue `running` que si
`ready_departed_review` établit, pour ce job exact : phase `permitted` avec sa
permission ; ligne inscrite, `ready`, sans intention ; original relu, égal à
l'empreinte enregistrée, complet, attendu, non échoué, avec réponse ; propriétaire
confirmé parti et enfant absent par les gardes existantes. Sinon le refus
`review-running-state-requires-reconciliation` est conservé. La revue dépassée
n'est ni modifiée, ni réconciliée, ni remboursée. La claim de la tâche suivante
recontrôle, dans sa transaction et sur le chemin automatique seulement, que
toute autre revue `running` du Work est encore prête et non engagée. La demande
directe `task review` par identifiant garde son comportement.

Journal (commit `190a427b75`, `diagnostics.rs::selector`) : chaque décision du
sélecteur sur une revue `running` est écrite une fois dans le journal de mission
de son producteur, par l'émetteur restreint des phases de revue, corrélée à
cette revue. `selector-pass` (Info) quand elle est dépassée ; `selector-hold`
(Warn, reprise `reconcile-current-review`) quand le sélecteur s'arrête dessus.
L'émetteur dédoublonne : un événement par décision, pas par cycle du watch. Un
échec d'écriture ne change jamais la décision ; son code rejoint les
`review_diagnostic_failures` de la revue suivante ou enveloppe l'erreur
renvoyée, et l'écriture est retentée à la sélection suivante. Sans ligne de job
(aucun producteur vérifié), aucun événement n'est attribué. Exercé par les six cas du banc v2 (lecture
SQL du journal). Consultation dans l'écran Admin non vérifiée.

### Preuves

Binaire qualifié `7ddc295f0be71696f69cbbe48ad11b1a09ca7e1b80c0e64fe4ff09edf49edcae`
(profil normal, sans feature de fixture), banc `tools/verification/s01a_candidate_bench.py`.
La revue du lot A est lancée sous `gdb` et arrêtée à un point choisi ; le binaire
n'est pas modifié.

| Cas | État du lot A | Observé |
| --- | --- | --- |
| `ready-departed` | `ready`, sans intention, propriétaire tué | Le watch revoit le lot B ; A inchangé ; A réconcilié ensuite → `final` |
| `engaged` | `publication_committed`, propriétaire tué | Refus du sélecteur, B non revu ; après réconciliation de A, le watch revoit B |
| `live-owner` | `ready`, propriétaire retenu vivant | Refus du sélecteur, B non revu ; après la mort du propriétaire, le watch revoit B |
| `awaiting-original` | `awaiting_original`, propriétaire tué avant le reviewer | Refus du sélecteur, B non revu |

Second binaire qualifié `e4c9338dd52d7d22ae18e69f8f1a1cd961b8b65e87100047b01b57c8dcdb0055`
(commit `190a427b75`), recettes `s01a-candidate-v2.json` et
`s01a-candidate-v2-recheck.json`, preuves `swarm-evidence/s01-e1-bench-v2/`.
Les quatre cas ci-dessus sont rejoués PASS, avec en plus le journal du
sélecteur : un `selector-pass` quand A est dépassé, un `selector-hold` quand le
sélecteur s'arrête, jamais deux fois pour la même décision. Deux cas ajoutés :

| Cas | État du lot A | Observé |
| --- | --- | --- |
| `claim-retired` | `claimed`, permission 0, propriétaire tué juste après la claim | Refus du sélecteur ; après l'échéance enregistrée de la claim, `task review-retire-unstarted` réussit, ligne `final` séquence 3 mode `claim-retired` ; rejeu exact sans changement ; le watch revoit ensuite le lot A |
| `claim-recheck` | `ready` à la sélection, engagé pendant que le thread reviewer du watch est retenu avant la claim de B | Le sélecteur a dépassé A (`selector-pass`), la claim de B refuse `review-running-state-requires-reconciliation`, B non revu, un seul appel ; après réconciliation de A, le watch revoit B |

Troisième binaire qualifié `db5f453ac3dede27585277ea4114821fa8ea190ddd45a94ea8968fa3be2e35d5`
(commit `1cb0627d2c`), preuves `swarm-evidence/s01-e1-bench-v3/`. Les six cas
sont rejoués PASS et un septième est ajouté. Changement observé dans tous les
cas : le watch ne sort plus avec `native-validation-source-changed` (voir
« Revérification des contrôles enregistrés » ci-dessous). Dans `ready-departed`
et `live-owner`, le watch s'arrête proprement (code 0, `mission-watch-stopped`)
après la revue du lot B ; il sortait auparavant en code 2.

| Cas | Préparation | Observé |
| --- | --- | --- |
| `controls-altered` | Comme `awaiting-original`, puis une entrée retenue de la copie candidate du lot B est réellement modifiée sur disque | Avant modification : contrôles enregistrés de B acceptés par le rôle « contrôles ». Après : refus `managed-candidate-raw-source-changed`, aucun contrôle relancé (lignes `native_validation_jobs` inchangées), validation publique de B inchangée, B non revu |

### Revérification des contrôles enregistrés par le watch

Le rôle « contrôles » du watch (`run_next_mission_validation`) ne relance jamais
un contrôle déjà enregistré : il vérifie que son reçu correspond encore à la
source courante. Pour une tâche managed, la source enregistrée par le job couvre
les fichiers du candidat observés **avant** l'exécution des contrôles ; les
fichiers que les contrôles écrivent ensuite dans le même espace sont des
sorties. La source courante est donc recalculée sur la sélection initiale
retenue par le job (`recorded_validation_source`, même réobservation que la
publication et la revue), pas sur un nouvel inventaire de l'espace.

Jusqu'au commit `1cb0627d2c`, ce rôle utilisait l'aperçu public « frais », qui
réinventorie tout l'espace : la sortie d'un contrôle comptait comme source et un
candidat inchangé était refusé `native-validation-source-changed`, ce qui
terminait le watch à chaque cycle (constat P-07, présent aussi sur l'image
510). Preuve directe de la cause : sur une racine de banc, l'aperçu frais du
lot B contient un fichier de plus que le reçu du job, la sortie du contrôle
lui-même, et son empreinte source diffère de celle enregistrée.

Un Work ordinaire, une tâche sans job enregistré ou un job sans candidat managed
gardent l'aperçu public inchangé. Les refus conservent leurs causes : original
absent ou altéré, entrée retenue absente ou modifiée, candidat, dépôt,
producteur ou instance de racine changés, mission en pause. Aucun événement de
journal n'est ajouté : un succès se répéterait à chaque cycle, et un refus
remonte déjà avec son code stable par l'erreur du watch.

### Revérification des contrôles sur un Work déplacé par un autre rôle

Le rôle « contrôles » lit le Work, puis épingle le candidat (Git, hors verrous)
avant de recalculer la source. Si un autre rôle enregistre une révision entre
les deux, la demande construite sur l'ancien instantané était refusée
`task-validation-revision-conflict`, et tout refus d'un rôle termine le watch
(constat P-09, vu aussi dans le conducteur embarqué du serveur web).

Depuis le commit `83b3af2a7e`, la revérification managed
(`recorded_validation_source`) relit le Work dans sa propre transaction courte,
lie la source à cette révision et vérifie la preuve contre ce Work. Si la tâche
n'y attend plus cette revérification (plus `submitted`, revue apparue, contrôles
enregistrés différents), rien n'est vérifié et le cycle suivant décide. Aucun
refus n'est transformé en succès : la source et la preuve sont toujours
recalculées et comparées, seulement sur la révision réellement courante.

Preuve : `tools/verification/p09_controls_stale.py` retient le fil « contrôles »
du watch sous `gdb` (mode non-stop, image inchangée) à l'entrée de
`acquire_job`, lit la révision, le relâche jusqu'à son contrôle de révision,
exige que le Work ait réellement bougé, puis regarde s'il entame le lot suivant.

| Image | Révision à la retenue → au contrôle | Fil « contrôles » | Watch |
| --- | --- | --- | --- |
| `9039154e…` (avant) | 28 → 29 | N'atteint pas le lot B | Sort, `task-validation-revision-conflict` |
| `913596a9…` (après) | 28 → 29 | Entame le lot B | Tué par le banc à ce point |

Recettes `p09-controls-stale-red.json` (PASS vérifiée,
`swarm-evidence/s01-e1-bench-v4/recipe-p09-red-05`) et
`p09-controls-recheck.json` (PASS vérifiée, huit étapes,
`swarm-evidence/s01-e1-bench-v5/recipe-02` : ce reproducteur, le parcours
d'attente de publication, `ready-departed` et `controls-altered`).
115 tests du moteur passants (filtres `task_validation`, `reviewer_candidate`,
`planning`), 17 ignorés.

**Rôle reviewer, même défaut, corrigé ensuite** (décision de Fabrice du
10 décembre 2026). Sa demande de revue porte la révision lue par le sélecteur ;
si un autre rôle écrit avant la claim, le moteur refuse cette demande périmée.
Depuis le commit `3de8d5cfe6`, le watch (`role_job::deferred_review_request`)
émet `mission-role-observation-stale` pour la phase `reviewer` et passe au cycle
suivant, au lieu de sortir. Conditions, toutes requises : rôle reviewer ; aucun
Work enregistré par ce passage et aucune sortie déjà écrite ; aucune révision
enregistrée dans toute la chaîne d'erreur (toute erreur après une claim est
`WorkRecorded`) ; erreur exactement égale au refus de révision du moteur,
`task-validation-revision-conflict` (observation de la source) ou
`review-revision-conflict` (épinglage du candidat). Toute autre erreur, tout
enrobage de nettoyage ou de diagnostic, tout autre rôle arrête encore le watch.
Rien n'est relancé ni remboursé : le cycle suivant relit le Work et repasse
toutes les gardes, budgets et décisions du sélecteur. L'événement porte les
causes et les faits `claim_recorded: false`, `provider_attempted: false`,
`provider_retry_authorized: false`.

Le test existant `preclaim_revision_observation_defers_without_provider_retry`
est inchangé : il garde non différée, pour contrôles et reviewer, l'erreur de
garde de mutation du planificateur, qui est une autre forme d'erreur.

Preuve : binaire qualifié `76e306bb86e889d5c5d5b7cc56151194bd494e3faba5bcf47ef3a938a10f2843`, recette `p09-reviewer-deferred.json` PASS
vérifiée, huit étapes (`swarm-evidence/s01-e1-bench-v6/recipe-01`). Mode
`reviewer-deferred` du reproducteur : le watch ne sort pas, émet deux
événements `mission-role-observation-stale` de phase `reviewer` (le second sans
retenue du banc, pendant un pas du planificateur), puis mène une vraie revue
jusqu'à l'entrée de sa publication. Sur l'image précédente `913596a9…`, le même
parcours sortait avec le refus (`swarm-evidence/s01-e1-bench-v5/recipe-01` et
`diag-01`, conservés). Le mode `recheck`, `ready-departed` et `engaged` sont
rejoués PASS sur ce binaire ; les sept cas du banc passent sur `913596a9…`
(`s01a-candidate-v5-rest`) et sur ce binaire `76e306bb…` : deux dans la
recette ci-dessus, quatre dans `s01a-candidate-v6-rest` (FAIL global, sa
neuvième étape étant une préparation de fixture échouée sur `database is
locked`, conservée), le septième dans `s01a-candidate-v6-altered` (PASS
vérifiée). Neuf tests unitaires `role_job` passants.

Restent hors correctif : un premier lancement de contrôles sur révision périmée
et l'aperçu public des Works ordinaires ; le rendu de cet événement dans
l'écran Administration n'est pas vérifié.

### Avis favorable en attente de publication : le planificateur attend

Dans un Work managed, une revue native `passed` laisse la tâche `submitted`
jusqu'à `task publish`, qui publie le candidat et accepte la tâche dans une même
transaction. Entre les deux, l'entrée `independent_review` de cette tâche n'est
pas une entrée exploitable par le planificateur : sa preuve courante est
l'enregistrement de publication, qui n'existe pas encore, et aucune opération du
planificateur ne publie ni n'accepte.

Depuis le commit `34f813e617`, le choix du périmètre (`planning_step::choose`) et
la sélection du contexte (`planning_scope_context::observe`) ignorent cette
entrée et la laissent non décidée (`awaiting_managed_publication`). `planning
step` répond alors `idle` sans erreur et sans modifier le Work ; le statut de
mission présente le même état `review_awaiting_publication`. Après
`task publish`, l'entrée est remise au planificateur et vérifiée par le
contrôle strict inchangé. Une clôture de périmètre reste refusée tant que cette
entrée est en attente.

Le classement lit seulement le Work enregistré : managed, tâche `submitted`,
revue courante de l'événement à l'état `passed`, dernière tentative. Il ne
s'applique ni à un Work ordinaire, ni à une tâche acceptée, ni aux états
`changes_requested`, `error` ou `running`, ni à une revue archivée. Il n'accorde
ni acceptation, ni publication, ni appel au planificateur. Aucun événement de
journal n'est ajouté : la lecture se répète à chaque cycle et l'état est déjà
présenté par le statut de mission.

Preuve : binaire qualifié `9039154ee62f00234eae70d1a3be54790c03e1ce89ded13c1a7496a7a4a0dad8`, recette `p08-planner-wait.json` PASS vérifiée
(`swarm-evidence/s01-e1-bench-v4/recipe-01`). Outil
`tools/verification/p08_planner_wait.py` : revue réelle du lot A, `planning
step` → `idle` à révision inchangée (auparavant refus
`managed-publication-record-required`, conservé sous `p08-probe*`), `task
publish`, puis `planning step` → `applied` sur l'entrée de revue du lot A. Les
cas `ready-departed` et `engaged` sont rejoués PASS ; dans `engaged`, le second
watch s'arrête en code 0 au lieu de sortir en code 2. Test unitaire du
classement et 50 tests `planning` du moteur passants.

Non couvert : deux avis favorables simultanés (publier l'un périme le candidat
de l'autre, qui doit repasser contrôles et revue), le chemin
`changes_requested` managed (`native-managed-current-review-unported`), un
superviseur réel.

### Attentes du rôle de revue et réconciliation automatique

Trois situations normales ne terminent plus le watch. Dans chacune, le rôle de
revue finit sa passe sur une attente, le conducteur l'annonce **une fois** par
l'événement `mission-review-waiting` (raison, reprise, `watch_continues`), puis
reste muet aux passes suivantes, qui reposent chacune la question au moteur.

| Situation | Refus du moteur | Journal de mission | Reprise |
| --- | --- | --- | --- |
| Revue retenue à réconcilier | `review-running-state-requires-reconciliation` | `selector-hold` (Warn) | `reconcile-current-review` |
| Même refus rendu par la claim d'une autre tâche | idem | `selector-pass` déjà écrit | `reconcile-current-review` |
| Avis favorable managed en attente de publication | `review-awaits-managed-publication` | `selector-await` (Warn) | `publish-reviewed-task` |

Le watch n'attend que pour ces refus exacts, sans Work enregistré dans la chaîne
d'erreur et sans sortie déjà écrite (`role_job::review_hold`). Une revue
`running` sans ligne au registre est refusée dans une enveloppe nommant
`review-running-job-ledger-missing` : c'est une anomalie, elle arrête le watch.

**Pas de revue vouée à être refaite.** Les candidats managed sont cumulatifs :
publier un avis favorable périme les autres candidats. Le sélecteur n'ouvre donc
aucune revue tant qu'une tâche porte un avis favorable **encore publiable** :
tâche `submitted`, revue `passed` de sa dernière tentative, et
`previous_candidate` égal au candidat courant du dépôt
(`planning_scope_context::task_awaits_publishable_managed_review`). Un avis
devenu périmé après la publication d'une autre tâche ne bloque rien ; il lui
faut un renouvellement de revue, pas une publication.

**Réconciliation automatique (réglage v55).** Le réglage
`review_departed_owner_reconciliation`, visible dans les réglages du moteur,
vaut `0` (manuelle, défaut) ou `1` (automatique). En mode automatique, quand une
revue retenue est enrôlée au registre en `ready` ou `publication_committed` et
que la garde existante confirme le départ de son propriétaire, le sélecteur
écrit un événement `selector-reconcile` (Info, « réconciliation commencée »)
puis applique la réconciliation existante (`reconcile_task_review`) : l'original
enregistré est publié, sans aucun appel au vérificateur, acceptation,
remboursement ni changement de budget. Ce mode remplace alors le dépassement de
S01-A pour une revue prête : elle est réconciliée au lieu d'être dépassée. Une
installation antérieure à v55 reste en mode manuel jusqu'à adoption explicite.

Limites : une revue sans original (`awaiting_original`) dont le propriétaire est
mort fait attendre le rôle sans fin dans les deux modes ; un propriétaire encore
vivant n'est jamais réconcilié ; si la réconciliation automatique échoue,
l'erreur arrête le watch avec sa cause et l'événement `selector-reconcile` reste
seul au journal (il dit « commencée », pas « faite »). Le banc n'a que deux
lots : le cas à trois lots avec avis périmé est couvert par test unitaire
seulement.

**Une revue reste liée aux réglages de son départ.** Chaque revue enregistre la
révision des réglages sous laquelle elle a été prise en charge, et sa
publication est refusée sous toute autre révision
(`review-guard-generation-changed`, `reviewer_native/guard.rs`). Activer le
mode automatique est un changement de réglages : une revue déjà commencée à ce
moment n'est donc **jamais** réconciliée automatiquement ; le sélecteur ne le
tente pas et applique le comportement manuel. Sa reprise est le retrait
explicite de la revue périmée. Le mode automatique ne vaut que pour les revues
commencées après son activation.

Ce garde-fou vient d'un échec observé : sur le binaire `74b1f5bf…`, le cas de
banc activait le réglage après le départ de la revue ; le sélecteur a tenté la
réconciliation, la publication a été engagée puis refusée, le watch est sorti
et la revue est restée `publication_committed` alors qu'elle était `ready`
(`s01-e1-bench-v8/auto-ready`, conservé). Le cas `auto-changed-settings` du
banc reproduit cet ordre et exige maintenant le comportement manuel. L'attente
de publication (T5) est prouvée rouge/vert (`s01-e1-bench-v7/recipe-t5-red-01`,
`s01-e1-bench-v8/t5-waits`).

**Les gardes du verdict passent une fois avant l'intention de publication.**
Constat C5 du 10 décembre 2026, observé sur la racine conservée de cet échec
(`s01-e1-bench-v8/c5-probe`, binaire `74b1f5bf…`) : une fois l'intention
« verdict » inscrite puis le verdict refusé, le retrait explicite de la revue
périmée refusait `review-progress-mode-changed` et la réconciliation refusait
de nouveau `review-guard-generation-changed` ; aucune opération publique ne
sortait la revue de cet état. La réconciliation manuelle passait par le même
chemin. Correction (`publication.rs`, `mode_guards`) : pour un verdict dont
le registre n'est pas encore engagé, toutes les gardes de la publication
(original, propriétaire, politique de capture, cadre, révision des réglages,
entrées retenues) sont lues une première fois, sous la garde empruntée du
candidat (réinspection ; ses écritures éventuelles ne sont pas établies ici),
sans mutation SQL et sans écrire le contexte public managed, qui n'est créé
que dans la transaction de publication, après l'intention (constat C6 : la
première version de cette lecture écrivait ce fichier avant l'intention) ; un refus connu d'avance laisse le registre tel quel
(`ready`) et le retrait de revue périmée reste possible. La transaction de
publication rejoue ensuite les mêmes gardes. Cas de banc :
`settings-changed-ready`, `guards-no-effect`.

La même lecture préalable vaut pour le retrait de revue périmée et pour
l'archivage d'un original en échec (`mode_guards`). Constat C7 : un retrait
périmé lancé sur une revue saine était refusé
(`review-stale-original-still-applicable`) mais inscrivait d'abord son
intention, et le verdict légitime était ensuite refusé
`review-progress-mode-changed`. Un retrait refusé ne laisse plus rien. Cas de
banc : `retire-refused-ready`. Le retrait d'une revue jamais démarrée garde
l'ancien ordre : sa préparation écrit son journal de retrait.

Limite observée en Work managed (binaire `52c862a8…`,
`s01-e1-bench-v10/red-retire-refused-ready`) : quand aucun réglage n'a changé,
le retrait périmé ne conclut pas « encore applicable » ; il refuse
`task-validation-managed-repository-unported`, car sa comparaison des sources
n'est pas portée pour un dépôt managed. Ce refus est sans effet. Le retrait
périmé d'une revue managed n'est donc établi que pour les causes constatées
avant cette comparaison (révision des réglages changée, planification en
pause ou en échec, rapport modifié).

**Une intention « verdict » engagée peut être achevée par le retrait périmé**
(règle ET-07 amendée, décision du 10 décembre 2026). Sans cela, une intention
engagée dont une dépendance change ensuite restait sans sortie publique. Sens
unique : verdict → périmé seulement ; périmé → verdict et toute autre paire
refusent toujours `review-progress-mode-changed`. Conditions : le propriétaire
est confirmé parti (un publieur encore vivant ne perd jamais son intention) ;
le retrait prouve lui-même, dans sa transaction, un changement réel de
dépendance, sinon il refuse `review-stale-original-still-applicable` sans
effet et le verdict reste reprenable. Rien n'est réécrit : la même intention
est finalisée. Trace : le registre final garde le mode `verdict` à côté d'un
job `refused`, écrits par la même transaction. Cette paire n'a pas d'autre
origine : un verdict publié finit `recorded`, et seuls le mode verdict et ce
retrait peuvent poursuivre une intention verdict (règle testée sur toutes les
paires). Le journal n'est pas la trace : un événement de journal
`intent-completed-stale` (Warn, cause
`review-verdict-intention-retired-stale`, identifiants de revue, tâche et
intention) est écrit après cette transaction, sans en changer l'issue. Effet
partiel possible du verdict non publié : son certificat public et, pour une
revue managed, son contexte public, créés en création seule, nommés par leur
contenu ou leur original et non référencés par le Work ; ils restent sur
disque. Au format de certificat hérité (nom dérivé de l'identifiant de revue),
le retrait refuse `review-publication-public-artifact-changed` si ce fichier
existe déjà : cas non traité. La reprise annoncée par `selector-hold` reste
`reconcile-current-review` ; si elle refuse pour dépendance changée, la
reprise est `task review-retire-stale`. Cas de banc :
`settings-changed-engaged`, et dans `engaged` le refus du retrait tant que
l'original reste applicable.

Risques résiduels relevés en relecture (lecture seule, autre session) :

- Si l'écriture du journal échoue (politique de journal illisible, plafond de
  taille du message atteint), le refus d'attente sort dans une enveloppe de
  diagnostics et le watch s'arrête à chaque passe, au lieu d'attendre. C'était
  vrai pour `selector-hold` ; cela vaut maintenant aussi pour l'attente de
  publication, état bien plus fréquent. Le plafond de message est un réglage
  opérateur : une valeur trop basse arrêterait le watch dès qu'un avis
  favorable attend.
- En mode automatique, les réglages sont relus à chaque revue retenue ; une
  erreur de lecture arrête le watch, là où le mode manuel attendait.

Les preuves sur binaire qualifié de cette section sont données dans
l'index `docs/recherche/S01A-E1-CANDIDAT-20261210.json`.

### Limites connues

- **Portée pratique étroite.** L'état « prêt, non engagé, propriétaire parti »
  n'existe qu'entre l'écriture de l'original et le début de la publication. Tout
  échec ordinaire de publication laisse le job engagé, donc non dépassable. Le
  banc atteint cet état avec un débogueur ; sa fréquence réelle n'est pas mesurée.
- Le cas `claim-recheck` arrête un seul thread du watch sous `gdb` (mode
  non-stop). Deux essais antérieurs, conservés, ont échoué par défaut du banc :
  arrêt de tous les threads (un verrou SQLite gelé a fait refuser l'engagement
  du lot A, `sqlite-code:5`), puis reprise d'un seul thread.
- La recette v2 a été interrompue pendant la préparation du sixième cas ; ses
  dix premières étapes sont PASS mais elle n'a pas de `result.json` global. Le
  sixième cas a sa propre recette, vérifiée.
- P-07 (sortie du watch avec `native-validation-source-changed`) : corrigé, voir
  « Revérification des contrôles enregistrés ». L'hypothèse notée ici
  auparavant (revérification avec la source ordinaire) était fausse : le chemin
  managed était bien utilisé, mais avec un inventaire frais.
- La recette `s01a-candidate-v3.json` est en FAIL global : ses neuf premières
  étapes sont PASS, la dixième (`claim-retired`) a échoué sur une assertion du
  banc qui supposait exactement deux appels reviewer. Le watch restant en
  service, il entame le lot B avant l'arrêt du banc ; cet appel finit en appel
  interrompu enregistré (`mission-review-interrupted`, revue `error`). Les trois
  cas restants passent dans `s01a-candidate-v3-rest.json` (deux PASS, FAIL
  global sur un code de refus mal supposé par le banc) puis
  `s01a-candidate-v3-altered.json` (PASS). Les échecs sont conservés.
- Un refus de rôle termine le watch, sauf les attentes nommées dans « Attentes
  du rôle de revue » et les observations périmées décrites plus haut. Les cas « contrôles » et « reviewer » sur Work déplacé sont corrigés
  (voir ci-dessus).
- Constat P-08, corrigé (voir « Avis favorable en attente de publication ») ; description d'origine : quand les deux lots managed ont une revue `passed` sans
  acceptation, le rôle planificateur refuse
  `planning-native-review-current-evidence` → `review-evidence-invalid` →
  `managed-publication-record-required` (cas `engaged` et `claim-recheck`,
  second watch). Instruit le 10 décembre sur une racine de banc
  (`swarm-evidence/s01-e1-bench-v3/p08-probe`) : `planning step` seul refuse de
  même ; la preuve « courante » d'une revue managed `passed` exige
  l'enregistrement de publication, que seul `task publish` crée et qu'aucun
  rôle du watch n'appelle. `task publish` du lot A réussit (tâche acceptée) ;
  le planificateur refuse encore à cause du lot B ; `task publish` du lot B est
  alors refusé `managed-candidate-directory` (son candidat est périmé par la
  publication de A, comportement cumulatif déjà connu). Un seul lot
  suffit : sur une racine où un lot est `passed` et l'autre `error`,
  `planning step` refuse de même (`p08-probe-single`). Le constat ne dépend
  donc pas du sélecteur S01-A ; le watch de base entame d'ailleurs le lot
  suivant après une revue `passed` (cas `claim-retired`). Toute revue managed
  `passed` non publiée bloque le planificateur ; décision de conception
  ouverte, rien n'est modifié. Diagnostic : le constructeur de contexte du
  planificateur (`planning_scope_context.rs`) exige, pour tout verdict `passed`
  courant, la preuve d'acceptation (`check_current_review_evidence`), qui en
  managed passe par `managed_publication::verify_published_current`. Les
  opérations du planificateur (`delegate`, `task`, `revise-*`, `retry`,
  `review-retry`) ne publient ni n'acceptent. Le lecteur de statut de mission
  nomme pourtant ce même état `review_awaiting_publication` (« Publication non
  confirmée ») : deux lecteurs du moteur divergent sur un état prévu. Vérifié :
  après `task publish` du seul lot `passed`, `planning step` s'applique
  (`status: applied`).
- Journal du sélecteur : les deux événements sont rendus par la route protégée
  `/api/v1/agent-logs` (lecture anonyme refusée 403), preuve
  `swarm-evidence/s01-e1-bench-v3/selector-api-probe-01`. Le rendu dans l'écran
  Administration n'est pas vérifié.
- Régression, recette `native-managed-reviewer.json` contre le candidat : étapes
  `managed-pass`, `managed-partial`, `managed-publish-refusal` et
  `managed-output-check` PASS. Les étapes `ordinary-reviewer` et `managed-source`
  échouent, et échouent à l'identique sur un binaire témoin de `main` sans ce
  code (`16db9e53…`) : elles étaient déjà cassées, ce ne sont pas des
  régressions du candidat. Pour `ordinary-reviewer`, la première cause est
  une migration de fixture incomplète (seconde étape de planning), corrigée sur
  cette branche dans `tests/rust_planning_worker_public_flow.py` ; l'étape bute
  alors, sur les deux binaires, sur `task-validation-private-gate-refused` au
  contrôle de la tâche ordinaire : un contrôle commande ordinaire n'est pas
  exécutable sans contexte managed. Conséquence : la publication d'une revue
  ordinaire (non managed) n'est pas atteignable par cette fixture et n'est pas
  exercée avec le registre. Les 16 tests SDK ignorés du
  module et les autres recettes natives de revue ne sont pas rejoués.
- Reviewer inerte local : fournisseurs distants, descendants échappés et
  plusieurs reviewers actifs ne sont pas couverts.
- Pas d'entrée dans l'historique des versions ; rien d'installé.

### Lire ce que le rôle de revue attend (lot S01-X)

`RootStore::review_waits(work)` (`reviewer_native/wait_status.rs`) décrit, en
lecture seule, chaque attente du rôle de revue d'un Work : revue en cours
retenue (`kind: reconciliation`) ou avis favorable managed en attente de
publication (`kind: publication`). Pour une revue retenue : état du registre
(`historical`, `awaiting_original`, `ready`, `publication_committed`), mode
d'intention, propriétaire (`departed`, `present`, `unknown`), réglages
inchangés depuis la claim ou non, réconciliation automatique applicable ou
non. La reprise est calculée par une seule table, testée sur toutes les
combinaisons :

| Situation | Reprise |
| --- | --- |
| avis favorable publiable non publié | `publish-reviewed-task` |
| propriétaire présent ou non confirmé parti | `wait-for-review-owner` |
| aucun original, job jamais autorisé (`unstarted`) | `retire-unstarted-review` |
| aucun original, job déjà autorisé | `no-public-recovery` |
| original en échec archivable, ou échec avant toute autorisation | `reconcile-current-review` |
| original applicable, réglages inchangés | `reconcile-current-review` |
| original applicable, réglages changés, retrait périmé applicable | `retire-stale-review` |
| original applicable, réglages changés, retrait périmé inapplicable | `no-public-recovery` |
| original illisible ou inapplicable à ce job | `no-public-recovery` |
| intention engagée dans un autre mode | continuer dans ce mode |

« Applicable » et « archivable » sont les tests mêmes des préparations
concernées, partagés par fonction et non recopiés :
`publication::original_applicable` (verdict),
`failure::failed_original_applicable` (original en échec),
`stale::stale_original_applicable` (retrait périmé). Aucune opération n'est
conseillée pour un original que sa préparation refuserait. Limite : la reprise est calculée sur le
registre, le propriétaire, l'original et la révision des réglages seulement ;
une autre dépendance changée (entrées retenues, rapport, planification) n'est
pas observée et l'opération conseillée peut encore refuser — en Work managed,
le retrait périmé refuse alors aussi `task-validation-managed-repository-unported`.
Un propriétaire `unknown` et un original `unavailable` couvrent aussi une
lecture en échec dont la cause n'est pas conservée.

Consommateurs, tous sur cette même lecture : l'événement `selector-hold` du
journal (sa reprise n'est plus toujours `reconcile-current-review`),
l'annonce `mission-review-waiting` du watch, la commande
`swarm-rust task review-status WORK --root ROOT [--json]` et le champ `wait`
de la route protégée `/api/v1/agent-logs/task-actions?review_revision=…`,
affiché dans la fiche de tâche de Conduite (bloc « Revue en attente », sans
bouton d'action). La reprise est un conseil : l'opération qu'elle nomme
rejoue toutes ses gardes et peut encore refuser. Une lecture en échec n'est
jamais présentée comme « aucune attente » : la route de la fiche de tâche rend
`wait: null` avec `wait_error` (code stable) sans refuser la fiche, et l'annonce
du watch porte `wait_read_error` sans reprise.

L'annonce `mission-review-waiting` nomme chaque revue de la cause dans
`reviews` (tâche, revue, reprise) : le conducteur ne sait pas laquelle son
refus visait, il les nomme toutes au lieu de deviner. `recovery` n'est rempli
que si toutes ont la même reprise ; sinon, ou si la liste est vide (état
changé depuis le refus), il vaut `null`. Constats G1 à G3 du relecteur
indépendant, 11 décembre 2026.

Une revue antérieure au registre de publication (`historical`) est l'attente
normale « réconciliation requise », dans le sélecteur comme dans la claim ;
elle n'arrête plus le watch (constat RV-1 de la revue indépendante).

**Statut au 11 décembre 2026 : écrit, non compilé, non testé** (disque de
compilation externe hors ligne).

## Lecture locale des vues Work sous BLP

`work show WORK`, `resume WORK` et `task review-status WORK` partagent le même périmètre de
lecture, en JSON et en texte FR/EN. Dans une racine avec politique BLP, fournir
le jeton local par `SWARM_TRUST_TOKEN` dans le seul processus lecteur. Ne pas
le mettre en argument ni le transmettre au fournisseur. La session seule ne
suffit pas. Les racines sans politique conservent la lecture historique sans
jeton. Une erreur de lecture ou un journal invalide reste un échec.

L’administrateur I3 utilise `trust blp-object-attribute` avec la classification
explicite de **toutes les révisions des deux vues du Work**. Ne pas attribuer
cette classe si les données futures ne peuvent pas respecter ce périmètre.
`project_path` est le chemin canonique du Root. Le champ `canonical_digest`
est le SHA-256 hexadécimal minuscule des octets UTF-8 suivants, sans saut de ligne.

```text
swarm.work-views.v1:DEV_DIR:INO_DIR:DEV_DB:INO_DB:WORK
```

Utiliser le périphérique et l’inode en décimal de `.swarm` puis de
`.swarm/state.db`, et l’identifiant exact du Work. Le moteur vérifie les
descripteurs ouverts sous Linux. Sur changement de politique, vérifier les
droits et réattribuer explicitement le périmètre dans la nouvelle révision.
Une migration de stockage exige une nouvelle vérification. Ni le rôle admin,
ni l’intégrité, ni un diagnostic sur des étiquettes fournies ne confèrent le
droit de lire. Les données déjà remises ne sont pas révocables.

Le contrôle précède la projection puis se répète sous réservation Trust partagée
jusqu’au flush. Un retrait validé avant la vérification de sortie interdit la
sortie. Une sortie déjà engagée peut retarder un changement Trust si le lecteur
est lent. Aucun verrou Work n’est conservé pendant l’émission. En cas d’erreur
de sortie ou de libération, des octets ont pu partir. Le refus de lecture ne
retire aucun droit au service et ne vaut aucune acceptation. Ce contrôle ne
couvre pas les autres commandes, HTTP ou l’accès direct de l’utilisateur système
aux fichiers. La racine et son journal doivent être protégés contre l’effacement
et la restauration hors protocole.

La recette `make_s01_recipes.py --step bench:withdraw-reader` vérifie la
révocation et la progression de B sur deux lots fictifs. L’agent reste dans
sa feuille I0, les attributions sont réalisées par le contrôle I3.

Pour tester le retrait entre projection et sortie sur Linux, utiliser GDB
avec les symboles du profil natif vérifié. Depuis le dépôt, avec TMPDIR
sur le volume admis, exécuter
`python3 -B tools/verification/s01_work_reader_race.py SORTIE_NEUVE PROFIL/result.json`.
La sortie doit être sous le répertoire de preuves admis. Le test vérifie
l’empreinte, arrête ses deux lecteurs avant la réservation, applique le
retrait, réattribue la classe inchangée et exige deux refus JSON sans sortie
standard. Les identités sont fictives. Conserver les traces en privé.

### Publication du résumé par resume WORK

Raccord proposé, en attente de qualification. `resume WORK` utilise la même
vue que `work show WORK` et publie aussi `.swarm/views/WORK.md`. Après
contrôle initial du lecteur, la projection prend la réservation exclusive
Work. Le moteur revalide les droits sous Trust partagé avant de remplacer
le fichier. Un refus à ce stade laisse le fichier antérieur intact.
Le moteur libère Trust puis Work et la CLI vérifie à nouveau les droits
avant la sortie. Un refus à ce dernier contrôle laisse le résumé publié
et stdout vide. Une erreur après renommage ne garantit aucun retour arrière.
La liste `resume` sans identifiant et les rendus après mutation sont hors
de ce raccord. Les droits système sur les fichiers restent nécessaires.

```mermaid
flowchart TD
    A["Contrôle du lecteur avant projection"] -->|Autorisé| B["Work exclusif, calcul du résumé"]
    A -->|Refus| F["Ancien fichier préservé, stdout vide"]
    B --> C{"Trust partagé, publication autorisée ?"}
    C -->|Non| F
    C -->|Oui| D["Remplacement atomique du Markdown"]
    D --> E["Libérer Trust puis Work"]
    E --> G{"Nouveau contrôle Trust avant sortie"}
    G -->|Refus| H["Résumé déjà publié, stdout vide"]
    G -->|Autorisé| I["Fermer la base, écrire et vider la sortie sous Trust"]
```

Pour le banc GDB ci-dessus, ajouter séparément `resume-file` puis
`resume-output` après le chemin du profil, chaque fois dans un nouveau
dossier. Ces variantes visent respectivement le retrait avant remplacement
et après remplacement avant stdout. Elles comparent identité du fichier
et contenu, puis demandent une nouvelle publication à un opérateur habilité.

Avant de lancer GDB, le banc conserve les arguments puis vérifie la séquence
exacte des paires `-ex` et commande. Le mode par défaut et `resume-file`
utilisent cinq paires par processus. Seul `resume-output` en utilise six,
avec `-ex "ignore 1 1"` entre le point d’arrêt et la paire de `run`.
Une séquence incorrecte arrête le banc avant le lancement du débogueur.
Ce contrôle ne prouve pas que le point d’arrêt visé a été atteint.

### Lecteur de reçus natifs SR2 (étape lecteur)

Le lecteur proposé reconnaît SR1 et SR2 par leur magie exacte. SR1 conserve ses octets et son empreinte historique. SR2 : `SR2\n`, longueur u64 sur 20 chiffres ASCII décimaux, LF, 128 hex minuscules, LF et corps exact. SHA3-512 porte sur `SWARM-NATIVE-RECEIPT-SR2` suivi d’un NUL, des vingt chiffres, LF et du corps. Le lecteur ancré vérifie étendue avant allocation, EOF, stabilité et empreinte, sans repli de version ; les erreurs de lecture et fermeture restent sous le contrat existant de `LocalDirectory::read_native_receipt`. Le corps est ensuite validé par le lecteur métier. Les écrivains restent SR1 dans cette étape, et les archives ne sont pas réécrites. L’intégrité de trame ne crée aucune autorité. La recette `native-receipt-sr2-reader` cible les vecteurs indépendants et la lecture réelle CLI/HTTP ; aucune activation d’écrivain ni qualification installée n’est revendiquée par cette proposition.

La recette SR2 exige la filiation au profil natif vérifié : empreinte du codec attendu par le coordinateur, inventaire effectif, archive source vérifiée et concordance des sources codec/lecteur/admission et manifestes avec le candidat. Le refus du digest doit être visible en CLI et HTTP avec le code `local-storage`, avant reprise des deux parcours. Le lanceur et les fixtures doivent être admis avant création sur SWARM2, sans repli local ; le runner historique ne suffit pas.

### Écrivain de reçus natifs SR2 (étape écrivain compagnon)

`native_receipt::encode_sr2` (et `LocalDirectory::publish_native_receipt_sr2` / `read_native_receipt_with_format`) produit la trame SR2 exacte (`SR2\n`, 20 chiffres ASCII, LF, 128 hex minuscules SHA3-512 sur `SWARM-NATIVE-RECEIPT-SR2\0` + longueur + LF + corps, LF, corps) sans repli ni troncature silencieuse. L’écrivain compagnon d’admission BF25 (`bf25-original-*.receipt` dans `preparation_admission::custody::stage`) émet désormais SR2, tandis que les compagnons historiques SR1 restent intégralement lisibles par le lecteur dual. Les écrivains primaires (`blp-admission-*.receipt`, planification, revue, validation) conservent SR1 tant que leurs vérificateurs externes dédiés ne sont pas migrés. Recette associée : `tools/verification/recipes/native-receipt-sr2-writers.json`.
