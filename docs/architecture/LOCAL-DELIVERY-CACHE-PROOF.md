# Preuves de livraison locale

Le lanceur contrôle les preuves avant de réutiliser une image inchangée. `_read_prepared` partage les critères de la sélection `--prepared-build` : schéma, empreinte, profil normal sans fixture, métadonnées et archive exacte des entrées. Sans observation du serveur, une preuve de cache manquante peut imposer une nouvelle construction. Avec observation et historique présent, une preuve manquante ou incohérente refuse avant arrêt du serveur ; un fichier d’historique absent reste une source nouvelle légitime. Aucun succès du compilateur ni fichier binaire isolé ne remplace cette qualification.

Pour une préparation fraîche gérée avec serveur actif, `main` capture la version et l’empreinte de l’image possédée avant le producteur et lui transmet exactement le DTO `installed`. Après préparation, `build`, `start` et `restart` recapturent les mêmes faits ; une dérive de version ou d’empreinte refuse avant le comparateur de versions, le garde de paire et tout arrêt. La présélection garde une seule capture post-préparation. Sans serveur possédé, le producteur garde son appel historique sans observation. Une version illisible, plus ancienne ou non comparable refuse ; les mêmes octets restent admis par le comparateur. Les labels n’authentifient pas les sources. `build` peut observer le serveur actif mais ne l’arrête pas. Le nettoyage d’un refus préserve le chemin installé et les deux causes si le nettoyage échoue. Les identifiants `prepared-build-*` du comparateur restent partagés. La recette `local-managed-version-gate.json` couvre treize méthodes inertes du caller, dont le contre-exemple ancien sans DTO ; elle ne prouve ni compilation ni installation réelle.

La sélection explicite ne reconstruit pas les sources plus récentes et refuse une régression de version. Les erreurs et causes de nettoyage restent distinctes. Aucun droit de publication ou de migration de données n’en découle. Les preuves doivent être conservées hors cache avant nettoyage.

Recettes : `local-build-cache-proof.json` et `tests/test_swarm_prepared_build.py`. Ce dernier requiert `SWARM_TEST_BUILD_STATE` pour son cycle réel isolé ; une absence de ce prérequis est un skip, jamais PASS. La recette permanente vérifie trois cas de cache, sept gardes de stabilité et cinq contrôles de sélection/cycle. Aucune acceptation indépendante ou globale déduite.

L’aire de qualification demande le mode Unix 0700. Une erreur de mkdir ou chmod
remonte avec son errno et son objet d’origine avant tout enfant natif ; aucun
nettoyage, retry ou emplacement alternatif n’est tenté après ce refus. L’aire
peut déjà exister ou avoir été créée avant l’échec : aucun rollback n’est déduit.
Les deux gardes inertes de `tests/test_swarm_version_fixture_area.py` couvrent
des dispositions simulées de checkout et de lanceur installé, avec témoin,
refus transmis à `verify_candidate` et reprise saine. Recette maintenue :
`tools/verification/recipes/local-delivery-fixture-area.json`. Le choix courant
source/home reste inchangé ; ce contrôle ne qualifie pas la prise en compte du
réglage `runtime_temporary_directory`, un build ou une installation.

Pour le garde de paire Authority avant `start`/`restart`, un serveur précédemment identifié comme possédé reste associé à son record : une perte d'identité refuse, sans repli sur le chemin d'installation. Le lecteur ouvre son image via `/proc/<pid>/exe` après un premier contrôle de possession, maintient ce descripteur pendant la commande publique `engine-settings show --json`, puis revérifie identité et couple périphérique/inœud. L'enfant reçoit le descripteur par `pass_fds` et utilise `/proc/self/fd/<fd>` ; seul le mode lu ressort après fermeture. Une erreur d'acquisition, de lecture ou de fermeture refuse avant arrêt ; une erreur de fermeture secondaire conserve aussi la cause primaire. Sans serveur possédé, les appels directs gardent la lecture par le binaire courant, mais son absence sur un Root initialisé refuse désormais ; le cas jamais initialisé conserve le comportement antérieur. Cette observation Linux/procfs n'est ni un confinement, ni un bail continu, ni une garantie contre tout échange entre observations. Les politiques existantes de mode, de démon et de protocole restent inchangées. La recette `local-live-engine-reader.json` couvre les fixtures synthétiques du lecteur, le refus historique corrigé et les gardes de version du caller ; elle n'exécute ni le moteur réel, ni un service, et ne qualifie pas une livraison entre checkouts ou un binaire installé.

## Volume externe déclaré par l’opérateur

L’opérateur déclare son volume de preuves dans `~/.config/swarm/recipe-storage.json` : `schema_version` 1, `mountpoint`, `uuid`, `fstype` et `minimum_free_bytes`, sans autre champ. Cette déclaration rend le volume obligatoire pour `swarm.sh` et pour `build.sh`, qui partagent la règle `delivery_storage.external_required`. Les reçus, l’image figée, le Root de la sonde et son canal d’erreur y sont créés, dans un dossier privé neuf sous `swarm-evidence/`. Seul le candidat prêt à installer reste à côté du binaire local ; `build.sh SORTIE` écrit aussi le fichier demandé.

| Situation | Décision |
| --- | --- |
| Volume déclaré, monté, identifié, privé, avec sa réserve libre | Préparation sur ce volume |
| Volume absent, remplacé, en lecture seule, non privé ou sous la réserve | Refus avant construction, rien dans le checkout |
| Déclaration illisible, invalide ou lien pendant | Refus ; elle n’est jamais lue comme absente |
| Cible Cargo dans le checkout alors qu’un volume est déclaré | Refus `delivery-target-outside-external-volume` |
| Aucune déclaration, mais cible Cargo hors du checkout ou livraison précédente externe | Refus, pas de retour au disque local |
| Aucune déclaration, cible par défaut, pas de livraison externe antérieure | Cache local `.cache/local-delivery/`, annoncé à l’écran |

La dernière ligne garde `./swarm.sh build`, `make build` et `./install.sh --mode native` utilisables dans un clone sans volume dédié. `build.sh` y annonce le cache local sur la sortie d’erreur ; sa sortie standard reste du JSON. Avec un volume déclaré, enregistrer la cible par `tools/verification/build_storage.py`, la désigner par `SWARM_RUST_TARGET_DIR` ou `rust_target_dir`, et fournir les variables externes exigées par le collecteur (`CARGO_HOME`, `TMPDIR`, `TMP`, `TEMP`, `SWARM_PROTECTED_FIXTURE_AREA`).

L’état `deploy/local-build.json` porte alors `delivery_storage: "external-v1"` et `build_result`, l’étape retenue (`build` ou `corrected-number`). La relecture exige le même volume, et une image placée à côté de son propre profil. Après publication du nouvel état, l’ancien candidat local est retiré seulement si son image externe a la même empreinte et si aucun lecteur ni worktree ne l’utilise ; `superseded-outcome.json` conserve l’issue. Un échec survenu après le début de cette publication ne supprime plus le candidat que l’état peut déjà nommer.

Recette : `tools/verification/recipes/local-delivery-external-storage.json`. Ses refus passent par l’admission réelle ; compilateur, sonde et, pour les cas sains, montage sont des doubles. Elle ne prouve ni une compilation, ni l’identité d’un disque. Limite : `build_native.py --output` garde le dossier choisi explicitement par l’appelant, sans imposer le volume.

## Décision pure de numérotation

`select_version(published, digest, previous, *, installed=None)` conserve le calcul historique à trois arguments. L'observation facultative `installed` est un dictionnaire dédié portant exactement `version` (forme canonique `vM.m.p-dev.N`, sans zéro de tête) et `binary_sha256` (64 hexadécimaux minuscules). Elle décrit une entrée du calcul, pas une preuve : l'appelant doit encore établir la possession et la fraîcheur de l'image, qualifier son propre historique sous les verrous et revérifier avant remplacement. L'appelant doit fournir l'historique propre à cette source ; le calcul n'en fabrique ni n'en copie.

| Entrées du calcul avec observation | Décision |
| --- | --- |
| Pas d'historique, même famille et compteur observé 381 | Nouveau numéro 382 |
| Historique de même famille sous le compteur observé | Nouvelle allocation au-dessus du compteur observé |
| Historique au-dessus, empreinte de source inchangée | Numéro antérieur conservé |
| Même numéro observé et même source | Conservation seulement si l'image enregistrée est la même ; une empreinte consommée invalide refuse |
| Source changée | Nouvelle allocation qui avance l'historique de la famille cible et respecte le plancher |
| Famille observée inférieure | Pas de plancher de compteur entre familles ; une allocation inchangée dans la famille cible peut être conservée, même au compteur zéro |
| Famille observée ou antérieure supérieure à la cible | Refus, sans inventer une lignée de release |
| Historique présent sans version, observation mal formée ou version non canonique | Refus explicite |

Le calcul ne fait aucune E/S, aucun lancement de processus et aucune mutation de ses entrées. Les limites natives de conversion d'entiers Python restent possibles ; aucun plafond ni réglage d'interpréteur n'est ajouté. Un numéro n'authentifie ni la source ni l'acteur. `prepare` consomme l’observation pour la numérotation, l'admission du cache et `SWARM_VERSION` ; `main` fournit la capture lors d’une préparation fraîche avec serveur possédé. La recette `local-managed-numbering-pure.json` reste une preuve de la seule fonction et de sa compatibilité historique, distincte des recettes du producteur et du caller. Aucun build, parcours de livraison ou nouveau binaire installé n'en découle.

## Refus de build sur une sélection externe

Refus de construction d'un binaire externe : `swarm_local.py build` refuse tout binaire résolu qui n'est pas exactement `bin/swarm` ou `bin/swarm-local` du projet, qu'il soit sélectionné par --binary, SWARM_BINARY ou la configuration persistée. Le refus intervient avant toute création de Root/runtime, tout verrou, toute observation du serveur possédé ou écriture du build, conserve le contrat d'exit 2 et affiche un message clair en français invitant à sélectionner explicitement un chemin source géré, sans aucune valeur de configuration ni secret. Le démarrage, le redémarrage et la configuration d'un binaire externe restent inchangés : il reste externe, sans reconstruction, repli implicite, extension de liste ni historique source copié.

Les réglages et métadonnées de chemin peuvent déjà avoir été lus ; ce contrôle de sélection ne confine pas le processus. Les preuves sont des appels inertes à main avec limites processus/réseau/producteur simulées : elles ne démontrent ni compilation native, ni remplacement réel, ni installation. Le raccordement observé ci-dessous ne change pas ce refus de sélection externe.

## Producteur avec observation optionnelle

L’API interne `prepare(source, binary, installed=observation)` transmet le DTO au sélecteur pour les choix prédits et réels, puis vérifie l’admission du cache et de `SWARM_VERSION`. Pour un serveur possédé actif, le lanceur fournit ce DTO sous les verrous lifecycle/build et conserve sa capture post-build. Ce raccordement source et ses fixtures ne prouvent pas une nouvelle version effectivement installée.

Avec observation, une lecture directe distingue fichier absent et historique présent invalide (y compris `null`) ; les autres erreurs IO/JSON se propagent. Un historique présent exige schema 2/rust, hash d’image canonique et source_digest textuel non vide. Les contrôles existants de `_read_prepared`, limités à cette source, doivent rendre le même enregistrement avant numérotation/cache et lors de sa réutilisation. Une preuve tardivement absente ou un historique modifié refuse ; le repli historique de reconstruction pour preuve de cache absente reste réservé aux appels sans observation. Ces contrôles vérifient les preuves locales existantes, sans signer l’auteur, authentifier tout le graphe source ou certifier le profil natif actuel.

Le cache ne conserve son numéro que si le sélecteur observé retient exactement ce label. Un override dev canonique doit être supérieur à l’observation ; égalité seulement pour réutiliser une image qualifiée identique, jamais pour reconstruire une image inconnue sous ce label. Sans DTO, numérotation, cache, chargement et ordre des erreurs historiques sont conservés. Correction générale distincte dans le même producteur : en cas d’échec primaire puis de nettoyage, les deux causes originales sont groupées ; si le nettoyage réussit, l’erreur primaire est relancée. Ce groupe non intercepté reste une issue non nulle, sans promesse d’exit 2 pour ce double échec. Les commandes de qualification n’incluent pas de lien de connexion ou jeton dans leurs arguments ; aucune nouvelle sortie d’identifiant privé n’est ajoutée.

Le producteur peut déjà avoir lu manifeste, réglages de source et toolchain ; ce n’est pas une garantie zéro IO. Le binaire installé n’est pas remplacé par `prepare`. Les répertoires de staging/preuve peuvent exister après refus ; une erreur de publication/durabilité de l’état peut avoir changé l’enregistrement et ne prouve aucun rollback. Les tests sont inertes : builder, identité source, lecteur de preuves et qualification sont des doubles explicites ; ils établissent les décisions/appels du producteur, pas une compilation, un validateur d’archive réel ou une installation.


## Capture de version sur l’image possédée

Comportement source (pas des binaires installés) : tools/swarm_local.py ajoute owned_running_version(state, address, root). Après le contrôle de propriété pré-ouverture, elle ouvre /proc/<pid enregistré>/exe (O_RDONLY|O_CLOEXEC), revalide l'identité complète et l'inode du descripteur détenu, interroge '/api/v1/native-version' via session_request et urlopen(timeout=1) (délai individuel existant, pas de nouveau chien de garde global), valide schema_version 1 / binary dict / binary.version chaîne non vide (forme canonique et ordre des versions restent au producteur), hache le descripteur détenu jusqu'à EOF via os.read et le buffer stdlib (aucun plafond, délai, retry, processus enfant), revalide identité/inode, referme le descripteur, puis retourne (DTO, sha256). running_version reste inchangée (status et démarrage initial). Dans le bloc géré de main : une construction fraîche avec serveur géré actif fait une pré-capture avant le producteur et lui passe le DTO exact {'version', 'binary_sha256'} via installed= ; après le candidat, toute préparation gérée active dans le bloc build/start/restart refait une capture post et conserve la revalidation owned() et require_prepared_not_older avant tout arrêt ou retour de construction réussi ; pour une pré-capture fraîche, post (version, hash) doit égaler pré, sinon le candidat est refusé même s'il serait plus récent. --prepared-build garde prepare_recorded sans pré-capture, une seule capture post et l'idempotence du start à même image. Sans serveur actif : aucune observation, aucun plancher installé revendiqué (appel producteur legacy à deux arguments). Un build actif observe donc avant et après mais n'arrête jamais le serveur et ne nettoie qu'un candidat inutilisé ; l'image installée/en cache n'est jamais supprimée ; un échec de pré-capture n'appelle ni producteur ni nettoyage. _require_owned_image porte des libellés génériques d'observation d'image (identité « changée », image « remplacée »), la sémantique erreur/propriété/inode restant inchangée. Les libellés de version ordonnent des livraisons locales et ne prouvent pas l'authenticité de la source.

Recette maintenue `local-owned-version-capture.json` : sept méthodes du lecteur, treize du caller, deux gardes existants identité/inœud et quatre appelants du garde de paire. Ces derniers simulent les deux captures de version et vérifient le DTO exact du producteur ; le garde de paire conserve ses routes synthétiques, son témoin sain et ses refus avant arrêt. Les anciens résultats restent liés à leurs sources historiques ; les changements de messages partagés justifient ces deux contrôles ciblés, pas un rejeu des campagnes.
