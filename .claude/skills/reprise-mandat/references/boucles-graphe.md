## Boucles et graphe · méthode de travail v1

Source de la méthode étudiée — Hanako (@hanakoxbt), *Loops and Graphs: how to stop babysitting agents and only approve the last step*, texte de X communiqué par Fabrice, daté du 23 août, année non fournie. Les contrôles de révision, d’autorité et d’effet incertain ci-dessous précisent son application à la reprise sous mandat. Ils relèvent de notre méthode. Aucun droit ne découle de cet article.

### 1. Deux raisons de devoir surveiller chaque étape

On peut devenir le contrôleur qualité de chaque résultat et, simultanément, la personne qui décide ce qui doit partir ensuite. Retirer le premier rôle laisse le second entier. Une boucle rend une unité vérifiable. Le graphe permet de décider quelles unités créer, éviter, joindre, reprendre ou laisser avancer ensemble. Une boucle parfaite peut optimiser trois tâches dont une est inutile, ordonnées de telle sorte que deux attendent sans raison. Distribuer davantage de travail sans contrôle multiplie à son tour les résultats incertains. Avant de changer de modèle, localiser le défaut dans l’unité, dans les dépendances ou dans l’application d’une décision.

### 2. Écrire la condition de refus en premier

Produire → vérifier → corriger dans la portée accordée → vérifier la version corrigée. Définir avant production une observation qui invaliderait le travail en l’absence du demandeur. Une relance à intervalle fixe sans critère de refus ne fait que programmer une nouvelle production. Une boucle dépourvue de contre-exemple peut consommer tout le budget en laissant un journal sans erreur.

| Contrat | Témoin recevable | Contre-épreuve à effectuer dans un espace isolé |
|---|---|---|
| Suite logicielle | Code de sortie 0, tests nommés sélectionnés, nombre et résultat conformes au profil prévu | Désigner un filtre qui sélectionne zéro test ou une autre cible pourtant verte |
| Texte sourcé | Chaque affirmation renvoie à la ligne et à la version qui l’étayent, sens et portée relus | Remplacer le passage par une ligne vraie qui ne justifie plus cette affirmation |
| Modification bornée | Comparer le diff réel à la liste admise et relire le contenu ainsi que les consommateurs | Introduire une modification hors liste puis un effet partagé dans un fichier autorisé |

Commencer par le témoin valable. Retirer une seule condition, vérifier le motif précis de l’échec, remettre la condition et vérifier la reprise. « Cela semble bon », une forte confiance et l’absence d’exception laissent tous passer une opération oubliée. Un second modèle peut rechercher une contradiction. Deux modèles qui partagent la même prémisse peuvent aussi conforter la même erreur. Exiger une observation indépendante de cette prémisse.

**Le critère qui peut échouer**

```mermaid
%%{init: {"theme":"base","themeVariables":{"fontFamily":"Arial","fontSize":"17px","primaryColor":"#edf4fb","primaryTextColor":"#10334d","primaryBorderColor":"#557c94","lineColor":"#466574","edgeLabelBackground":"#ffffff","clusterBkg":"#f2f7fa","clusterBorder":"#abc1ce"},"flowchart":{"curve":"linear","nodeSpacing":24,"rankSpacing":42,"htmlLabels":true}}}%%
flowchart TD
 A["Écrire le critère de refus"] --> B["Produire une unité"]
 B --> C{"Contrôle indépendant"}
 C -->|Conforme| D["Accepter cette révision"]
 C -->|Écart| E["Identifier la cause"]
 C -->|Effet inconnu| F["Lire le reçu sans rejouer"]
 E --> G{"Correction permise et utile ?"}
 G -->|Oui| H["Corriger dans le périmètre"]
 H --> C
 G -->|Non| I["Revoir le plan ou le mandat"]
 F -->|Preuve retrouvée| C
 classDef trigger fill:#143952,stroke:#143952,color:#ffffff
 classDef gate fill:#fff0d6,stroke:#a26319,color:#402409
 classDef proof fill:#d6f1e8,stroke:#358269,color:#113d32
 class A trigger
 class C,G gate
 class D proof
```

### 3. Dessiner le graphe du travail qui reste

Un nœud porte un mandat borné, une entrée identifiable, une sortie identifiable, un propriétaire, une révision, une portée et un critère. L’entrée peut regrouper plusieurs pièces. Pour chaque flèche, nommer la donnée du producteur consommée par le destinataire et l’usage qu’il en fait. Retirer les attentes qui ne tiennent qu’à l’ordre des mots. Dans « résumer le fichier puis consulter la météo », deux entrées déjà connues permettent deux branches. Si le fichier contient la ville à découvrir, extraire d’abord la ville. La météo peut alors avancer pendant la rédaction du résumé.

Une absence de dépendance de données autorise à examiner le parallélisme. Vérifier encore les pauses, les propriétaires, les verrous, les fichiers partagés et les réserves. Une exclusivité de ressource doit indiquer sa condition de libération. Une autorisation manquante doit indiquer son titulaire. Ne jamais fabriquer une fausse dépendance entre travaux pour représenter ces deux contraintes. Écarter une branche devenue inutile avec un motif et garder sa trace.

**Quel résultat faut-il attendre ?**

```mermaid
%%{init: {"theme":"base","themeVariables":{"fontFamily":"Arial","fontSize":"17px","primaryColor":"#edf4fb","primaryTextColor":"#10334d","primaryBorderColor":"#557c94","lineColor":"#466574","edgeLabelBackground":"#ffffff","clusterBkg":"#f2f7fa","clusterBorder":"#abc1ce"},"flowchart":{"curve":"linear","nodeSpacing":24,"rankSpacing":42,"htmlLabels":true}}}%%
flowchart TD
 subgraph A["Ville connue dès le départ"]
 direction TB
 F["Fichier"] --> S["Résumé"]
 V["Ville fournie"] --> M["Météo"]
 end
 subgraph B["Ville à extraire"]
 direction TB
 X["Lire le fichier"] --> R["Rédiger le résumé"]
 X --> Y["Extraire la ville"]
 Y -->|Nom de ville| Z["Consulter la météo"]
 end
 classDef trigger fill:#143952,stroke:#143952,color:#ffffff
 classDef gate fill:#fff0d6,stroke:#a26319,color:#402409
 classDef proof fill:#d6f1e8,stroke:#358269,color:#113d32
 class A trigger
 class Z proof
```

### 4. Quatre responsabilités, quatre sorties contrôlables

| Rôle | Ce qu’il produit | Erreur à prévenir |
|---|---|---|
| Découpage, `splitter` | Unités définies par les conséquences possibles, entrées communes versionnées et risques propres à chaque branche | Quatre audits par dossier peuvent relire les mêmes trois fichiers et laisser le même appelant oublié |
| Spécialiste, `worker` | Un résultat borné par angle de revue, son témoin et sa limite | Quatre lecteurs du premier diagnostic risquent d’en produire quatre échos. Isoler la première lecture, puis confronter les divergences |
| Calcul, `code` | Union, classement par clé stable, dédoublonnage par identité et conséquences, comparaison des exports avant/après, conservation des provenances | Un tri calculable confié à un modèle ajoute coût, délai et variabilité. Deux effets distincts sur la même ligne doivent rester visibles |
| Décision, `gate` | Chemin choisi, destinataire de la suite, preuve du choix et événement attendu | Un rapport rouge qui déclenche exactement le même travail qu’un vert laisse l’orientation inchangée |

Si l’opération se décrit sans juger, arbitrer, apprécier ou résumer et qu’un seul résultat est correct, préférer un programme. La définition des clés et la résolution de désaccords restent des décisions explicites. Une boucle vit à l’intérieur de chaque unité. Le découpage, la distribution, la réunion, le contrôle et les retours relient les unités. Une étape de réunion attend seulement les pièces consommées. Conserver les branches valides et les avis contradictoires jusqu’à la décision.

**Les quatre rôles et les deux retours**

```mermaid
%%{init: {"theme":"base","themeVariables":{"fontFamily":"Arial","fontSize":"17px","primaryColor":"#edf4fb","primaryTextColor":"#10334d","primaryBorderColor":"#557c94","lineColor":"#466574","edgeLabelBackground":"#ffffff","clusterBkg":"#f2f7fa","clusterBorder":"#abc1ce"},"flowchart":{"curve":"linear","nodeSpacing":24,"rankSpacing":42,"htmlLabels":true}}}%%
flowchart TD
 A["Découper par risque"] --> B["Revue A · interfaces"]
 A --> C["Revue B · données"]
 A --> D["Revue C · reprise"]
 B --> E["Fusion par code · garder les sources"]
 C --> E
 D --> E
 E --> F{"Décider sur preuves"}
 F -->|B échoue| J["Retour court · corriger B seule"]
 J --> E
 F -->|Acceptation| G["Conserver les résultats"]
 G --> H["Éprouver la contrainte"]
 H -.->|Retour long| I["Préparer le lot suivant"]
 classDef trigger fill:#143952,stroke:#143952,color:#ffffff
 classDef gate fill:#fff0d6,stroke:#a26319,color:#402409
 classDef proof fill:#d6f1e8,stroke:#358269,color:#113d32
 class A trigger
 class F gate
 class G proof
```

### 5. Retour court au producteur

Sur quatre parties portées, trois passent et une échoue. Renvoyer les quatre expose trois versions correctes à des changements gratuits et à de nouvelles défaillances. Refaire le lot deux fois peut suffire à perdre la convergence. Conserver les résultats, leurs entrées et leurs critères. Rouvrir les consommateurs directs et indirects seulement si la correction invalide leurs hypothèses.

| Champ du retour de Hanako | Exemple pédagogique |
|---|---|
| Unité | Gestionnaires de requêtes |
| Verdict | Refus |
| Cause | Échec de `test_auth_redirect` |
| Preuve | HTTP 302 attendu, 200 obtenu, `handlers/auth.py:88` |
| Portée | Corriger uniquement ce fichier, préserver les autres parties |

Le billet regroupe le retour en quatre éléments dans le récit et en affiche cinq. Conserver les cinq champs. Rattacher le retour au responsable et à la révision. Si une anomalie voisine apparaît, la conserver séparément. Élargir la portée exige une justification et les droits correspondants. Diagnostic dès le premier échec. Modifier une précondition ou obtenir une preuve nouvelle avant une nouvelle tentative. Un effet incertain demande une lecture du récepteur et du reçu avant toute décision de reprise.

Hanako recommande trois corrections au maximum, puis un retour à celui qui a conçu le plan. Exemple de mandat à trois corrections autorisées, après le premier échec examiner le critère, la portée et l’entrée. Si l’échec persiste à la troisième correction, revoir le découpage et le test avant toute autre tentative. Ce nombre illustre une politique de travail. Aucun plafond universel, droit à trois essais ou relèvement automatique du budget ne s’en déduit.

**Une seule partie à reprendre**

```mermaid
%%{init: {"theme":"base","themeVariables":{"fontFamily":"Arial","fontSize":"17px","primaryColor":"#edf4fb","primaryTextColor":"#10334d","primaryBorderColor":"#557c94","lineColor":"#466574","edgeLabelBackground":"#ffffff","clusterBkg":"#f2f7fa","clusterBorder":"#abc1ce"},"flowchart":{"curve":"linear","nodeSpacing":24,"rankSpacing":42,"htmlLabels":true}}}%%
flowchart TD
 A["Quatre parties contrôlées"] --> B["Trois conformes"]
 A --> C["Gestionnaire refusé"]
 C --> D["Redirection · 302 attendu, 200 reçu"]
 D --> E["handlers/auth.py · ligne 88"]
 E --> F{"Budget et portée valides ?"}
 F -->|Oui| G["Corriger ce fichier et vérifier"]
 F -->|Budget épuisé| H["Revoir le découpage"]
 B --> I["Garder les preuves valides"]
 G --> J{"Entrée commune modifiée ?"}
 J -->|Oui| K["Réexaminer les consommateurs"]
 J -->|Non| I
 classDef trigger fill:#143952,stroke:#143952,color:#ffffff
 classDef gate fill:#fff0d6,stroke:#a26319,color:#402409
 classDef proof fill:#d6f1e8,stroke:#358269,color:#113d32
 class A trigger
 class F,J gate
 class I proof
```

### 6. Retour long au prochain découpage

Un portage des utilitaires accepté au premier passage est un événement. En extraire une contrainte réutilisable exige d’en comprendre et d’en vérifier la cause. Exemple de Hanako, les adaptateurs doivent préserver exactement les arguments nommés. Comparer les noms et les valeurs effectivement reçus pour un appel dont les mots-clés sont réordonnés. Sur une copie isolée, renommer un argument et exiger le refus correspondant. Conserver version, portée et contre-exemple.

Donner cette contrainte au prochain responsable du **découpage** avant répartition. Il peut regrouper les appelants concernés, créer un contrôle d’interface et séparer les autres modules. Laisser une phrase dans la consigne d’un seul exécutant arriverait trop tard. Pour établir un apprentissage, comparer le nouveau plan au précédent et retrouver le contrôle qui détecte la régression. Un résultat simplement accepté, un billet rangé ou une règle écrite ne prouvent aucun de ces effets.

**Une contrainte pour le prochain plan**

```mermaid
%%{init: {"theme":"base","themeVariables":{"fontFamily":"Arial","fontSize":"17px","primaryColor":"#edf4fb","primaryTextColor":"#10334d","primaryBorderColor":"#557c94","lineColor":"#466574","edgeLabelBackground":"#ffffff","clusterBkg":"#f2f7fa","clusterBorder":"#abc1ce"},"flowchart":{"curve":"linear","nodeSpacing":24,"rankSpacing":42,"htmlLabels":true}}}%%
flowchart TD
 A["Portage des utilitaires accepté"] --> B["Hypothèse · préserver les arguments nommés"]
 B --> C["Vérifier les noms et les valeurs"]
 C --> D{"Un renommage fautif est-il détecté ?"}
 D -->|Non| E["Revoir le contrôle"]
 E --> C
 D -->|Oui| F["Conserver la contrainte et sa portée"]
 F --> G["Découpage suivant · identifier les appelants"]
 G --> H["Vérifier la régression sur le nouveau lot"]
 classDef trigger fill:#143952,stroke:#143952,color:#ffffff
 classDef gate fill:#fff0d6,stroke:#a26319,color:#402409
 classDef proof fill:#d6f1e8,stroke:#358269,color:#113d32
 class A trigger
 class D gate
 class H proof
```

### 7. Décider selon les conséquences

| Impact | Exemples | Décision recevable |
|---|---|---|
| Limité et réversible, `contained` | Texte, test, fonction isolée couverte | Contrôle déterministe et retour arrière identifié, dans les droits existants |
| Étendu et réversible, `shared` | Utilitaire partagé, ajout de champ de schéma, douze appelants | Contrôles sur consommateurs, déroulement relu, incidents et annulations examinés |
| Difficile à annuler, `irreversible` | Migration, suppression, écriture sur données de production, mouvement d’argent | Décision humaine explicite et compétente. Aucune ouverture automatique par score |

Lire dans cet ordre les preuves déterministes, la trajectoire de l’exécution, la fréquence et les causes des retours arrière sur ce type de nœud, puis l’appréciation du modèle. Une information absente reste inconnue. Un score influençable par le modèle ne rachète aucun critère obligatoire. Laisser la personne habilitée décider au point de conséquence maximale et de réversibilité minimale, par exemple choisir les correctifs à livrer ou approuver la fusion. Chaque visa intermédiaire inutile limite le débit à la vitesse de lecture humaine. Les validations de tiers et les pauses subsistent.

**Où intervient la personne habilitée ?**

```mermaid
%%{init: {"theme":"base","themeVariables":{"fontFamily":"Arial","fontSize":"17px","primaryColor":"#edf4fb","primaryTextColor":"#10334d","primaryBorderColor":"#557c94","lineColor":"#466574","edgeLabelBackground":"#ffffff","clusterBkg":"#f2f7fa","clusterBorder":"#abc1ce"},"flowchart":{"curve":"linear","nodeSpacing":24,"rankSpacing":42,"htmlLabels":true}}}%%
flowchart TD
 A{"Conséquence d’une erreur"} -->|Limitée| B["Vérifier le retour arrière"]
 A -->|Étendue| C["Contrôler aussi les appelants"]
 A -->|Difficile à annuler| D["Décision humaine obligatoire"]
 B --> E["Contrôles déterministes"]
 C --> E
 E --> F["Trajectoire puis annulations passées"]
 F --> G["Avis du modèle en dernier"]
 G --> H{"Preuves et mandat suffisants ?"}
 H -->|Oui| I["Suite déjà autorisée"]
 H -->|Non| J["Isoler le point bloquant"]
 classDef trigger fill:#143952,stroke:#143952,color:#ffffff
 classDef gate fill:#fff0d6,stroke:#a26319,color:#402409
 classDef proof fill:#d6f1e8,stroke:#358269,color:#113d32
 class B trigger
 class A,H gate
 class I proof
```

### 8. Commencer petit et mesurer le chemin

Choisir un parcours récurrent. Dessiner un découpage, des branches, leur réunion, une décision et un retour. Construire d’abord le contrôle qui échoue pour la bonne raison, ensuite les branches, enfin le retour d’apprentissage fondé sur les premières acceptations. Mesurer par révision les délais entre attribution, accusé, première action utile, remise et rapprochement chez le demandeur. Relever les relances humaines et leur cause, les branches rouvertes, les corrections, les effets incertains ou dupliqués et les retours arrière. Une durée non observée reste inconnue.

Trois questions de clôture. Quelle trajectoire a produit le résultat ? Qu’a changé le verdict dans le travail effectivement engagé ? Où retrouver la contrainte issue de la cause établie dans le prochain plan et sa contre-épreuve ?

**Construire dans le bon ordre**

```mermaid
%%{init: {"theme":"base","themeVariables":{"fontFamily":"Arial","fontSize":"17px","primaryColor":"#edf4fb","primaryTextColor":"#10334d","primaryBorderColor":"#557c94","lineColor":"#466574","edgeLabelBackground":"#ffffff","clusterBkg":"#f2f7fa","clusterBorder":"#abc1ce"},"flowchart":{"curve":"linear","nodeSpacing":24,"rankSpacing":42,"htmlLabels":true}}}%%
flowchart TD
 A["Choisir un travail récurrent"] --> B["Dessiner branches, réunion et retour"]
 B --> C["Écrire le contrôle"]
 C --> D{"Détecte-t-il le défaut visé ?"}
 D -->|Non| E["Revoir le contrôle"]
 E --> C
 D -->|Oui| F["Brancher les unités"]
 F --> G["Obtenir un premier résultat accepté"]
 G --> H["En tirer une contrainte vérifiée"]
 H --> I["Modifier le prochain découpage"]
 classDef trigger fill:#143952,stroke:#143952,color:#ffffff
 classDef gate fill:#fff0d6,stroke:#a26319,color:#402409
 classDef proof fill:#d6f1e8,stroke:#358269,color:#113d32
 class A trigger
 class D gate
 class G proof
```

**Mesurer le chemin parcouru**

```mermaid
%%{init: {"theme":"base","themeVariables":{"fontFamily":"Arial","fontSize":"17px","primaryColor":"#edf4fb","primaryTextColor":"#10334d","primaryBorderColor":"#557c94","lineColor":"#466574","edgeLabelBackground":"#ffffff","clusterBkg":"#f2f7fa","clusterBorder":"#abc1ce"},"flowchart":{"curve":"linear","nodeSpacing":24,"rankSpacing":42,"htmlLabels":true}}}%%
flowchart TD
 A["Attribution datée"] --> B["Accusé de réception"]
 B --> C["Première action utile"]
 C --> D["Résultat vérifié"]
 D --> E["Remise au destinataire"]
 E --> F{"Reçu unique et concordant ?"}
 F -->|Oui| G["Examiner la suite autorisée"]
 F -->|Inconnu| H["Rapprocher sans renvoyer"]
 I["Relance humaine éventuelle"] -.->|Quand et pourquoi ?| C
 I -.->|Quel effet ?| E
 classDef trigger fill:#143952,stroke:#143952,color:#ffffff
 classDef gate fill:#fff0d6,stroke:#a26319,color:#402409
 classDef proof fill:#d6f1e8,stroke:#358269,color:#113d32
 class A trigger
 class F gate
 class G proof
```

### 9. Mode d’emploi du contrôle intégré

Le point d’entrée est la commande habituelle `reprise.py pending --next --require-wait` avec le projet attendu et la session réelle. Le hook utilise la même comparaison des critères liés. Le rappel BOUCLES-GRAPHE v1 s’applique aussi aux dossiers anciens. La vérification structurée porte sur les lignes munies de `unit` dans le bloc privé `reprise-criteria`. Les autres restent soumises aux contrôles antérieurs. Aucun plan historique n’acquiert des dépendances inventées. Conserver les protections PARENT-SUITE v1 à la prochaine attribution utile.

Exemple de valeur de `unit` pour une revue qui consomme le sélecteur d’une recette. Le producteur `selection` doit avoir sa propre unité, une sortie `nom_exact` et la révision 2 dans ce même bloc. Cette illustration ne constitue aucune attribution.

```json
{
  "role": "worker",
  "input": "nom exact et filtre du lanceur",
  "output": "comparaison",
  "scope": "recette isolée, lecture seule",
  "check": "égalité du nom complet et de la cible attendue",
  "impact": "contained",
  "requires": [{"task": "selection", "revision": 2, "output": "nom_exact"}],
  "verdict": "fail",
  "reason": "autre cible sélectionnée",
  "evidence": "comparaison des deux commandes",
  "attempts": 1,
  "limit": 3
}
```

- Les sept champs de base plus `verdict` sont obligatoires. Employer `requires: []` pour une racine. Déclarer une seule arête par producteur, en nommant sa sortie et sa révision. Réviser l’arête quand la remise change de révision. Le tri topologique refuse les cycles. Les deux retours se font par reprise de l’unité ou par un nouveau découpage versionné, sans cycle de données instantané.
- `pending` désigne un travail encore ouvert. `pass` exige une remise `delivered`, le reçu exact dans le registre, `evidence` et une référence `first_action` distincte du reçu. Pour `shared` et `irreversible`, ajouter `trajectory` et `rollback`. Pour un effet irréversible, `decision` renvoie à la décision humaine à relire. Une attente humaine déjà enregistrée peut rester ouverte. Le script ne signe aucune décision.
- `fail` exige `reason` et `evidence`. Renseigner ensemble `attempts` (corrections consommées) et `limit` (budget explicitement accordé) ou les omettre ensemble. Sans budget explicite, le diagnostic demande sa vérification. À épuisement, retour au plan. Aucun compteur n’est incrémenté par la lecture. `uncertain` exige la réconciliation sans réémission.
- `lesson` consigne sur le résultat accepté la contrainte étayée. Une nouvelle unité `splitter` la réclame par `reuse` égal à l’identifiant d’un de ses producteurs. Un reçu manquant bloque les consommateurs transitifs. Une leçon absente bloque le découpage qui la réclame. Relire le contenu en privé, le confronter au plan modifié et éprouver le contrôle. Un lien vérifié ne démontre ni ce travail ni sa généralisation.
- Conserver les procédures de [liaison, révision et remise](controle.md#lier-les-résultats-attendus). Relire `plan_check.graph`, `plan_check.checks` et `next_checks`. Le code 3 refuse l’attente stricte en présence d’écarts. Une réservation conserve sa priorité contre le double envoi. Un contrôle de graphe ne retire aucune pause. Une branche dont l’entrée n’est pas encore vérifiée appelle une revue de dépendance, sans réveil automatique.

Le code contrôle la structure, les révisions, les reçus et l’orientation proposée. Il ne lance jamais le contenu de `check`, ne lit aucun chemin fourni dans une preuve textuelle, ne juge ni sa véracité ni la qualité du découpage, ne crée aucun appel payant et ne remplace ni l’autorité réelle ni la surveillance d’une interruption. Le hook ne diffuse que des comptes et des consignes fixes. Il faut relire les preuves dans le contexte habilité.

### 10. Cas d’application PQ01 et portée des neuf schémas

**PQ01 · séparer les dépendances**

```mermaid
%%{init: {"theme":"base","themeVariables":{"fontFamily":"Arial","fontSize":"17px","primaryColor":"#edf4fb","primaryTextColor":"#10334d","primaryBorderColor":"#557c94","lineColor":"#466574","edgeLabelBackground":"#ffffff","clusterBkg":"#f2f7fa","clusterBorder":"#abc1ce"},"flowchart":{"curve":"linear","nodeSpacing":24,"rankSpacing":42,"htmlLabels":true}}}%%
flowchart TD
 A["Même révision Rust"] --> B["Nom du test"]
 A --> C["Cible et filtre"]
 B --> D{"Sélection exacte ?"}
 C --> D
 D -->|Non| E["Renvoyer la recette"]
 D -->|Oui| F["Préparation vérifiée"]
 G["Pause levée et ressources admises"] -.-> H["Exécution à qualifier"]
 F -.-> H
 H -.-> I["Preuve métier attendue"]
 J["Inventaire de la skill"] --> K["Comparer les fichiers installés"]
 L["Fichiers du poste"] --> K
 K --> M["Reçu d’installation"]
 classDef trigger fill:#143952,stroke:#143952,color:#ffffff
 classDef gate fill:#fff0d6,stroke:#a26319,color:#402409
 classDef proof fill:#d6f1e8,stroke:#358269,color:#113d32
 class A trigger
 class D gate
 class F,M proof
```

Lire séparément les deux branches. La première compare le nom complet du test à la cible et au filtre de la même révision. La seconde compare les fichiers installés à leur inventaire. Le reçu d’installation ne fournit aucune entrée au sélecteur. Les pointillés indiquent des étapes conditionnelles. Un report de compilation laisse la revue de sélection possible si elle est autorisée. Avant exécution, vérifier la décision en vigueur et les ressources. Garder la preuve du parcours appelé séparée de la préparation.

**Contrôle à la reprise.** Pour une recette déclarée bloquée dans la revue APEX, vérifier la préparation indépendante. Si elle manque ou reprend la même preuve que le blocage, `apex_preparation_missing` empêche de conclure à l’attente. Examiner l’appelant et les pièces de la sélection. Un texte distinct peut rester insuffisant. Pour de nouvelles unités, déclarer deux productions indépendantes et ne rattacher l’exécution qu’à ce qu’elle consomme. Conserver séparément les contraintes de droits et de ressources. Ne pas réécrire les anciennes remises groupées.

| Schéma du cours | Ce que le contrôle peut vérifier | Ce que le responsable doit établir |
|---|---|---|
| Boucle de correction | Critère renseigné, verdict admissible, référence de preuve et reçu pour un succès | Exécuter le contrôle métier, observer le défaut et vérifier la correction |
| Dépendances | Producteur, nom de sortie, révision, doublons, cycles et entrées non reçues | Prouver la consommation réelle et repérer une branche omise |
| Quatre rôles | Rôle reconnu et réunion des dépendances déclarées | Découper par risque, isoler les lectures et définir les règles de fusion |
| Retour court | Cause et preuve du refus, périmètre déclaré, budget explicite et diagnostic de reprise | Vérifier le diff, le mandat et la réalité du budget avant tout retour |
| Retour long | Pour un découpage avec `reuse`, existence d’une leçon chez le producteur accepté | Vérifier la contrainte par contre-exemple et son effet sur le plan suivant |
| Cas PQ01 | Préparation distincte dans la revue APEX d’une recette bloquée | Vérifier le filtre, l’admission, l’installation et l’usage sur leurs chemins respectifs |
| Ordre de construction | Présence du critère et validité des arêtes au moment de la lecture | Écrire le contrôle en premier et conserver la chronologie de son épreuve |
| Impact | Exiger les références de décision, de trajectoire et de retour arrière selon le risque | Relire l’autorité, les décisions récentes et les effets encore possibles |
| Trajectoire | Référence de première action distincte du reçu pour `pass`, rapprochement de la révision | Dater les événements et établir la cause de la reprise chez le destinataire |

Le hook indique la méthode et les écarts. Seules les lignes `unit` entrent dans le compteur du graphe. Les autres critères conservent leurs contrôles de plan, de remise et d’APEX. Un total exact de reçus ne mesure aucune autonomie. Aucun contrôle ne doit rejouer une action incertaine.

### English reading of the PQ01 example

Compare the test name and selector on the same revision independently of the installed file inventory. Dashed edges require a cleared hold and admitted resources. A blocked recipe needs a distinct preparation review. The hook guides the review and the script checks declared relationships and receipt references. The owner still verifies actual execution, approval, chronology and the effect on the next plan.

### English operational contract

Define a falsifiable check before production. Split by impact, isolate initial reviews, merge deterministically, and let the gate change the next review. Pin each consumed output to its producer and revision. Return only the failed unit, with verdict, reason, evidence and scope. Review the budget before correction, replan at exhaustion and reconcile uncertain effects without replay. Hard-to-reverse actions require human authority. Carry a verified constraint into the next split. Record the first useful action separately from the receipt. Optional structured units extend scoped criteria. The hook reports aggregate guidance only. Neither this audit nor a confidence score can dispatch work or authorize an effect.

## Reprise et compte rendu

Dans un projet lié, lire `pending --next` avec le projet et la session attribués. La supervision existante et la prochaine saisie sont deux occasions de rapprochement. Une interruption sans événement ne peut pas appeler Stop. Sans observateur extérieur, rien ne garantit une reprise hors tour.

1. Lire `continuity.unresolved` et les contrôles par tâche. Pour `reconcile_turn_before_resume`, vérifier dans le fil original l’état du tour identifié, l’attribution et la révision courante, puis chez le récepteur la commande et son éventuel reçu. Le tour peut encore être actif. Si le résultat est incertain, retrouver les effets sans relancer. Ni un rappel consommé ni un nouveau tour ne lèvent cette précaution. Une révision retirée ou livrée sort du rapprochement. Sans identifiant ou sans saisie observée, conserver le rapprochement manuel de toutes les tâches ouvertes.
2. Relire pauses, réservations, dépendances, capacité et décision. Poursuivre chaque unité indépendante autorisée une seule fois. Relier le fait déclencheur, la première action utile, le résultat et le reçu visible de même révision. Qualifier toute intervention humaine. Ne jamais présenter le contrôle du tour comme une preuve de reprise.
3. Pour un bilan, donner une ligne par rubrique, avec un tiret long. Résultat et Effet disent ce qui a changé pour le demandeur. Préparation, Vérification et Exécution distinguent ce qui a été préparé, relu et fait. Blocage explique le manque et sa cause. Décision commence par Oui ou Non avec sa raison. Suite, Responsable et Déclencheur indiquent qui fait quoi et quand. Garder aussi le statut et le calcul du projet. Respecter les consignes de silence.
4. Si le client transmet le texte, le premier Stop admissible vérifie la forme du brouillon dans le contrôle existant. Un tour identifié conserve son empreinte et les noms manquants. Le registre ne conserve ni le texte ni une session copiée. Pour relire le message visible, ajouter `--expect-turn TOUR --expect-message MESSAGE` à la commande privée et fournir en entrée standard le seul objet public réduit à `{"thread_id":"FIL","turn_id":"TOUR","item":{"id":"MESSAGE","type":"agentMessage","text":"…"}}`. Utiliser le texte entier lu dans le fil, sans le faire transiter par les arguments ou un fichier. Avec `--from-handoff`, exiger le même identifiant de reçu. Le code 3 signale un objet non conforme ou un bilan incomplet. Une différence de texte peut résulter d’une correction. Vérifier la lisibilité et les faits dans le message final et la réception chez le demandeur. Les rubriques et les empreintes ne prouvent ni le contenu ni son origine.

**EN** · For a bound plan, the existing observer checks `pending --next` for each ready revision without an observed Stop. Check the original live turn, authority and receiver before resuming. Never replay an uncertain effect. Continue independent work. Stop checks report structure once. With the assigned project, session, turn and message, feed the exact public item above to the private CLI. Exit 3 flags an invalid item or incomplete report. Read the actual result, effect, preparation, checks, execution, blocker, human decision, next step, owner and trigger. Verify the initiating event, first useful action and matching receiver receipt separately. Neither an unobserved Stop nor a matching digest proves recovery.
