# Stockage des compilations locales

[English](BUILD-STORAGE.en.md)

Les futurs appels Cargo depuis ce checkout ou ses sous-dossiers chargent
`.cargo/config.toml`. Les profils `dev` et `test` utilisent `debug = 0` et
`incremental = false` : moins de symboles de débogage et aucun cache incrémental
rustc. Optimisation, assertions de débogage, contrôles de débordement, gestion des
paniques et features ne sont pas modifiés. Le profil `release` n'est pas modifié.
Les sorties précédentes ne sont ni supprimées, ni déplacées, ni réécrites par
cette configuration. Une nouvelle combinaison de paramètres entraîne une
recompilation ; les anciens artefacts ne disparaissent pas automatiquement.

## Admission avant compilation

Cargo utilise `tools/verification/cargo_space_guard.py` comme `rustc-wrapper`.
Avant chaque commande ayant `--out-dir`, le garde lit
`.cargo/storage-policy.json` et vérifie les octets disponibles pour l'utilisateur
sur le volume du checkout et celui des sorties. La décision utilisateur ramenant la réserve à 10 Gio, confirmée dans le mandat
du 12 décembre 2026, fixe `minimum_free_bytes = 10737418240`, soit **10 Gio**
(environ 10,7 Go décimaux). Sous cette réserve, le compilateur n'est pas démarré,
le refus explique la mesure et le seuil, et Cargo termine en échec. Les sondes
de découverte du compilateur restent possibles. Une mesure impossible ou une
politique absente/invalide refuse la compilation, sans seuil de repli.

```sh
python3 tools/verification/cargo_space_guard.py --status
python3 tools/verification/cargo_space_guard.py --set-minimum-free-bytes 10737418240
```

Le fichier JSON est la seule source de ce seuil. L'écriture CLI est atomique et
synchronisée : une erreur avant remplacement conserve l'original ; une erreur
de synchronisation après remplacement n'implique pas un retour arrière.
Cette politique concerne le poste et son outillage de compilation, pas les
budgets, délais ou politiques d'exécution du moteur Swarm dans Admin/API/CLI.

Le garde ne supprime rien, ne surveille rien en arrière-plan et ne termine aucun
processus en cours. Il ne change ni les cibles choisies explicitement par les
recettes ni la séparation des builds de production et de fixtures. Les appels
hors de l'arborescence utilisant seulement `--manifest-path` doivent charger
explicitement ce fichier de configuration avec `--config`, ou être lancés depuis
le checkout. Les surcharges Cargo de profil/wrapper par environnement ou CLI
restent possibles : leur consommation doit être conservée dans les preuves.

## Limites et reprise

**Ce contrôle d'admission n'est ni un quota ni une réservation atomique.** Un
compilateur déjà admis, des compilations concurrentes, un build script, rustdoc,
un autre programme ou une commande directe contournant Cargo peuvent consommer
la réserve après la mesure. Les processus déjà démarrés restent inchangés.
Il ne garantit donc pas que le filesystem ne pourra jamais être plein.

Après refus, libérer uniquement des caches inutilisés avec le vrai verrou du
producteur, ou choisir un volume adapté. Reprendre avec les mêmes 10 Gio : ne
pas diminuer le seuil pour faire passer une preuve. Aucune purge automatique,
suppression de preuves ou modification du service actif n'est impliquée.
Pour un débogage source explicite, on peut choisir un profil avec symboles
(`CARGO_PROFILE_DEV_DEBUG=2` / `CARGO_PROFILE_TEST_DEBUG=2`), en conservant la
réserve et en assumant le coût disque. Ne pas changer un profil en cours de test.

Un plafond strict exige un filesystem/quota dédié aux sorties : préparer un
nouveau volume Unix de taille bornée, vérifier les verrous Cargo et les recettes,
puis raccorder seulement les nouvelles exécutions. Ne pas utiliser FAT32 pour
les builds ni SSHFS sans qualification des verrous. Ne pas déplacer les sorties
d'une exécution active. Sur ce poste, l'activation d'un montage dédié exige une
authentification administrateur non disponible à l'agent ; ce plafond n'est pas
installé. Réduire les symboles seul ou répéter des nettoyages ne prouve pas ce
plafond. Les chemins `debug/deps` de plusieurs consommateurs interdisent aussi
de modifier globalement `build.build-dir` sans adapter et vérifier ces parcours.

## Vérification et provenance

La recette permanente `recipes/build-storage.json` couvre le refus sans lancement,
la reprise, les frontières, les erreurs de mesure et d'écriture, la configuration
persistée, les paramètres réellement consommés par Cargo et les entrées de
qualification. Les seuils de fixture sont des données de test isolées ; ils ne
modifient jamais la réserve du checkout.

`verify_native_profile.py` pré-lie et archive aussi les octets du garde et de sa
politique : leur changement ou disparition invalide une réutilisation. Les
preuves historiques ne sont pas réécrites et une ancienne qualification n'est
pas une qualification des nouveaux paramètres. Le garde n'est pas une frontière
de sécurité et sa présence ne prouve ni une livraison native ni une acceptation.

```sh
python3 tools/verification/recipe.py run --recipe tools/verification/recipes/build-storage.json --output .cache/verification/build-storage-NEW
python3 tools/verification/recipe.py verify --evidence .cache/verification/build-storage-NEW
```

Utiliser un dossier neuf sur filesystem Unix, puis archiver les preuves vérifiées
sur la clé USB avec un index local. Le protocole de publication de la recette
emploie des liens Unix, incompatibles avec un dossier de preuves direct sur FAT32.
Voir aussi [le guide de vérification](README.md) et
[la documentation Cargo](https://doc.rust-lang.org/cargo/reference/profiles.html).

## Cibles externes temporaires enregistrées (STOCK-EXT-01)

Le collecteur de profil natif `verify_native_profile.py` exige, pour une cible externe enregistrée, un `CARGO_HOME` explicite, canonique, privé, situé sur le même montage admis. Il tient son descripteur, refuse les deux fichiers `config` et `config.toml` ainsi que les configurations Cargo des ancêtres du checkout, et recontrôle leur absence, l’identité et la réserve avant/après Cargo. Les autres variables de surcharge compilateur restent refusées. Le même contrat de placement que `external-run` lie les sorties finales et intermédiaires à la cible admise, tient les descripteurs des scratch et recontrôle `TMPDIR`, `TMP`, `TEMP`, `CARGO_HOME` et `SWARM_PROTECTED_FIXTURE_AREA`. Les anciens appelants sans `TMP`/`TEMP` les reçoivent explicitement à la valeur `TMPDIR` ; une destination hors montage est refusée. Le reçu `cargo_home_admission` identifie le cache et son contrôle ; les anciens reçus sans cette déclaration restent lisibles. Le vérificateur de l’exemple SDK exige la même identité de cache que le profil normal et valide séparément la portée des ancêtres. Cette déclaration prouve les observations de placement/configuration, sans confinement ni qualification du runtime.


Le disque externe reçoit uniquement preuves, fixtures et caches/sorties temporaires
de compilation. Le checkout, `.git`, configurations, données de missions, service
et binaire installé restent locaux. `verify_native_profile.py` place
l’image gelée à côté de ses reçus : sur le volume pour une livraison externe, dans
`.cache/rust-migration-binaries` pour des reçus locaux. Le lanceur en copie les
octets vérifiés vers le candidat local. Aucun service n’est installé depuis le
cache externe. `swarm.sh` et `build.sh` exigent en plus la
[déclaration du volume](../../docs/architecture/LOCAL-DELIVERY-CACHE-PROOF.md#volume-externe-déclaré-par-lopérateur).

Par défaut la cible reste dans le checkout. Une cible externe exacte doit être
enregistrée localement dans `.cargo/external-targets.json` (fichier opérateur non
versionné, sans secret). Sélection du chemin : `deploy/local-web.json`
`rust_target_dir`, surcharge historique `SWARM_RUST_TARGET_DIR`, ou argument
explicite du builder. La sélection ne confère aucune admission. Enregistrement :

```sh
python3 tools/verification/build_storage.py --root /CHECKOUT register --target /MONTAGE/cache/cible --mountpoint /MONTAGE --uuid UUID_OBSERVE --fstype ext4
```

Le registre contient `schema_version:1` et `targets`, avec `path`, `mountpoint`,
`uuid`, `fstype`. Chemins absolus canoniques, clés inconnues/doublons, propriétaire,
droits du fichier, liens, montage réel et identité sont validés. Le writer prend
un verrou coopératif non bloquant ; refus sur concurrence, sans effacement du
verrou. L’écriture adjacente est relue/synchronisée puis remplacée atomiquement.
Un échec avant remplacement préserve le précédent registre et conserve le
temporaire pour diagnostic ; un échec après remplacement ne signifie pas rollback.
Les modes des répertoires existants sont conservés ; ce dispositif ne garantit
pas la disponibilité face à un acteur pouvant modifier le checkout lui-même.

`build_storage.admitted()` est l’unique entrée publique de durée de vie. Builder
et collecteur tiennent leurs descripteurs jusqu’à la fin du sous-processus :
UUID/fstype, `findmnt` exact, rw/sans noexec, major/minor, dev/inode de l’ancre et
de la cible, chemin et octets du registre/méthode sont contrôlés avant Cargo puis
après exécution. Traversée par descripteurs avec O_NOFOLLOW ; composant d’un autre
périphérique refusé avant Cargo. Aucun repli sous un montage absent. Le FD empêche
un démontage ordinaire ; ce n’est ni un confinement contre le même UID ni une
garantie contre détachement forcé/lazy privilégié. Un refus après exécution
conserve des sorties non qualifiées et ne prouve pas absence d’écriture.

Python 3.11+ est requis pour conserver les groupes de causes. ext4 est la portée
technique qualifiée par les témoins Unix ; un autre filesystem exige sa propre
qualification, ce n’est pas un plafond de politique opérateur. Le garde de réserve
hôte/sorties reste inchangé. Les empreintes du registre et du helper sont liées
aux entrées effectives/archives ; invocation et résultat conservent aussi les faits
d’admission. `deploy/local-web.json` complet n’est pas archivé par ce mécanisme.

Recette permanente : `recipes/external-build-storage.json`. Ses simulations ne
prouvent pas un vrai montage ou un vrai build ; les témoins réels et le profil
Cargo effectivement exercé restent des preuves séparées. Les historiques locaux
sans registre externe restent compatibles ; aucune configuration absente
n’autorise une cible externe.

### Issue du sous-processus et refus postérieur

`native_build_outcome.execute` est commun au builder et au collecteur. Il ferme
et relit les canaux sans masquer sortie/signal, tente le reçu immuable
`collector-result.json` ou `cargo-result.json` **avant** le contrôle postérieur,
puis écrit un reçu distinct `*-admission-after.json` : issue du processus,
admission et état de la première publication. Le `failure.json` final contient
`native_outcome` structuré et les causes imbriquées, même si la publication d’un
reçu échoue. Un lancement sans issue connue conserve returncode:null ; aucun zéro
n’est inventé. Un échec interdit la qualification ; erreur de canal/fermeture/hash
ne devient pas succès vide.

Recette : `recipes/native-build-outcomes.json`, cinq cas simulés refus/reprise et
deux consommateurs de métadonnées ciblés, sans processus Cargo. Refus originaux et
profils de production antérieurs restent distincts ; une méthode modifiée exige
sa qualification fraîche. La recette unitaire d’admission externe n’exige pas le
registre réel du poste : montage/enregistrement sont isolés. Les vrais builds
lient toujours le registre optionnel et les empreintes des méthodes de contrôle.


### Exécution Cargo externe et fixtures de garde

Les recettes `paea-protected-signer`, `paea-personal-lifecycle` et `paea-initial-provisioning` passent par `build_storage.py external-run -- <arguments Cargo>`. Le lanceur exige `CARGO_TARGET_DIR` enregistré sur un montage externe admis et les répertoires existants `CARGO_HOME`, `TMPDIR`, `SWARM_PROTECTED_FIXTURE_AREA` sur ce même support, sans ancêtre inscriptible par groupe/autres jusqu’au montage. La réserve vient de `.cargo/storage-policy.json` et est vérifiée avant/après ; les fd sont maintenus pendant Cargo. Aucun repli local, watchdog global ou retry. Le statut Cargo et les erreurs indépendantes de postcontrôle/fermeture sont conservés ; la console de contrôle écrit sur stderr les chemins temporaires effectifs et l’admission, jamais les graines. Les fixtures classiques et hybrides partagent la racine explicite ; les anciens appels de fixture authentifiée sans sélection gardent leur contrat historique. Une recette ne prouve pas une installation ou une rotation.

Le sous-parcours `external-run` accepte les opérations Cargo intégrées documentées (build/check/test/doc/tree/metadata et aide/version), pas les alias, install/run/rustc ou les sélecteurs de toolchain. Il refuse avant Cargo les arguments de destination, `--config`, `-Z` et `-C` avant le séparateur des arguments de l'enfant. Les valeurs d'environnement `CARGO_BUILD_TARGET_DIR` et `CARGO_BUILD_BUILD_DIR` contradictoires sont refusées ; les deux valeurs transmises sont explicitement liées à la cible admise, pour supplanter les réglages enregistrés. Les arguments du programme de test après `--` restent des arguments du programme, pas de Cargo. Ce contrôle ne confine ni wrappers, scripts de build ou programmes de test ; il ne remplace pas leur qualification.

`clippy` est exclu de ce sous-parcours : Cargo peut le développer via un alias externe après contrôle. Un éventuel parcours Clippy exige son admission distincte ; le lanceur ne doit pas transmettre cet alias comme une commande intégrée.
