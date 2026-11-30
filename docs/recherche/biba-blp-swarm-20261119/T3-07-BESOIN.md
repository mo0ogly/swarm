# T3.07 Graphe de dérivation et révocation

## Expression du besoin initial

La pièce 3, lignes 105 à 109, propose de relier les données aux mémoires qui
en dérivent, de marquer une source comme révoquée et de propager ce marquage.
La reprise T3.07 de la note de recherche du 19 novembre 2026,
le DAT et la directive D10 précisent le résultat attendu. À chaque réutilisation,
une autorité vérifie les références de provenance et empêche qu’un descendant
d’une source révoquée redevienne utilisable. Le contrôle couvre aussi le délai
jusqu’au refus, le sort des réponses en vol et la reprise après erreur.
La demande est restituée par le dossier de recherche et le DAT de référence.

## Premier incrément

Réutiliser l’admission, le retrait et la sélection des mémoires de projet
versionnées dans un même Work. Chaque arête est attribuée par l’opérateur qui
admet ou remplace une version et lie une version source exacte à la version
produite. Le moteur vérifie les sources et la fermeture transitive à la
sélection. Le catalogue applique le même contrôle au contenu dérivé. Le retrait
durable est celui du mécanisme existant. Son effet est observable à la prochaine
lecture du Work validé, sans attendre une propagation asynchrone.

Une table de propagation et des accusés de réception par index seraient utiles
avec des récepteurs distribués. Pour ce périmètre, une vérification synchrone sur
le snapshot faisant autorité évite une deuxième écriture et un état intermédiaire.
Les index vectoriels externes, les copies déjà transmises et l’annulation d’une
réponse fournisseur en vol restent à qualifier séparément. Le lancement natif
d’une tâche avec mémoire versionnée est encore refusé sur la base relue.
Les graphes de tâches, statuts, tentatives, budgets et copies gérées de la mission
restent sous la responsabilité de Swarm 00.

## Critères de vérification

- **T307-1** — Admettre un dérivé avec des sources courantes dans le même Work.
  Vérifier la liaison de la liste à l’empreinte, le refus des doublons, des
  références étrangères et des cycles. Les versions historiques sans liste
  conservent leur empreinte.
- **T307-2** — Établir un témoin admissible sur une chaîne à deux arêtes et sur
  une branche indépendante. Retirer la source, relire le Work et vérifier le
  refus direct et transitif, y compris au catalogue, et le maintien du témoin
  indépendant. Conserver les corps originaux dans l’historique.
- **T307-3** — Vérifier qu’un remplacement refusé ne publie pas de version, puis
  reprendre avec des sources courantes. Conserver les résultats Rust bruts sur
  le Toshiba avec le commit et le verdict. La qualification de la version
  livrée, la revue indépendante et l’acceptation native restent distinctes.


## Recette ciblée

La recette `tools/verification/recipes/project-memory-derivation.json` utilise
le profil de test Cargo et les dépendances verrouillées. Les deux contrôles
nommés emploient un vérificateur de fraîcheur déterministe. Ils exercent les
fonctions de construction, de lecture et de catalogue effectivement appelées
par le moteur. La persistance est vérifiée par un aller-retour du format Work.
Une installation et une recette de bout en bout avec les autorités réelles
restent des preuves distinctes.
