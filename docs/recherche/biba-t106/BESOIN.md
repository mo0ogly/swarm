# T1.06 Sandbox Wasmtime par exécution

## Expression du besoin initial

Le texte 1, lignes 47 à 66, demande de confiner les validateurs et outils exécutés en Wasm. Swarm doit pouvoir faire produire une sortie candidate à une tentative dans un Store Wasmtime qui lui est propre. L’hôte attribue l’identité et l’étiquette et détient le tampon borné. La sortie est une donnée à examiner avant toute adoption. Le profil invité exclut les capacités d’accès au réseau, aux fichiers et aux horloges. La frontière inclut les droits de l’hôte et les ressources qu’il expose. Source de la reformulation : dossier de recherche T1.06 du 19 novembre 2026 et DAT T1.06.

## Incrément et preuves attendues

| Critère | Résultat attendu | Vérification |
| --- | --- | --- |
| T1.06-1 | Store distinct, étiquette et identité hôte, tampon propre à la tentative | Deux exécutions concurrentes du même module avec métadonnées et résultats distincts. La modification d’un tampon ne change pas l’autre. |
| T1.06-2 | Aucun import et aucun lien WASI. L’ABI autorise une mémoire linéaire et une fonction de restitution. | Un module témoin nominal puis un module qui demande un import inerte, une table ou une fonction de démarrage. Refus du profil avant instanciation. |
| T1.06-3 | Mémoire et restitution bornées, fuel par tentative. | Témoin valide, taille de mémoire excessive, fuel insuffisant, longueur négative et longueur au-delà du tampon ou de la mémoire. Le refus ne restitue aucun candidat. |
| T1.06-4 | Utilisable depuis le contrôle de validation Rust déjà reconnu par Swarm. Les octets sont vérifiés côté hôte et la sortie du contrôle contient seulement le verdict. | Exécuter la commande réelle avec une empreinte attendue correcte puis différente. Vérifier le verdict, l’absence d’octets candidats dans les logs et la compatibilité du contrôle scalaire existant. |

Le point d’entrée est le contrôle de validation Wasmtime déjà utilisable par le moteur via la politique de validation. Cette option réutilise son cycle de processus et son délai global. Un branchement Wasmtime dans le processus principal chargerait la compilation des modules dans le moteur et élargirait le périmètre de confiance. Le nouveau profil s’ajoute au contrôle scalaire. L’entrée est un i32 et les limites sont fournies par l’opérateur. La compilation JIT et la mémoire totale de l’hôte demandent des mesures séparées. Le contrôle existant garde l’autorité d’adoption. Le graphe, les statuts, les tentatives, les budgets et les copies gérées du projet restent hors périmètre de l’incrément.

Sources : [contrôle Wasmtime](../../../tools/wasm-validation/README.md), directives D11 et D12 du dossier du 19 novembre 2026, preuve historique T1.06 du 22 novembre sur le volume SWARM. La preuve historique couvre une fixture indépendante.
