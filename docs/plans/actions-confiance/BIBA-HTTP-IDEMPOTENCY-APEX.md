# APEX — Idempotence HTTP des actions de confiance

## Analyse — 22 décembre 2026

Mandat Fabrice, 11 h 15, Swarm local, coordination Swarm 00. Question : une
requête HTTP répétée peut-elle être reliée à l'intention Biba acceptée et à son
effet durable sans modifier l'autorité ni créer un deuxième effet ?

Inventaire lu dans le checkout canonique `deda820a61`, branche
`claude/security-design`, avec modifications préexistantes. La base indiquée
au mandat est `31dae8dacf`. La route `service/trust.rs` sélectionne l'opération,
contrôle la taille et la multiplicité d'Authorization, puis ouvre la racine et
transmet les octets au moteur. Aucun consommateur de l'en-tête HTTP n'a été
trouvé dans les sources Rust. `trust/operations.rs` lie le digest de l'action
au mandat, demandeur authentifié, ressource, montant, devise, bénéficiaire,
clé métier, contexte de données et sélection de connecteur. La révision
courante est contrôlée par le mandat actif. Le rejeu par `event_id` possède son
propre digest et sa propre autorité. `effect_transition` vérifie la chaîne, le
mandat, l'accord et l'autorité, puis écrit un reçu et une entrée locale unique.
`reconcile` vérifie le reçu et l'entrée sans deuxième engagement. Les deux
connecteurs v1 sont simulés. Ces observations portent sur le code et son contrat.

Référence externe : [Internet-Draft IETF HTTPAPI -09, §§2.1–2.7 et 5](https://datatracker.ietf.org/doc/draft-ietf-httpapi-idempotency-key-header/09/),
travail en cours du 21 novembre 2026. La valeur est une chaîne Structured
Field. Le serveur définit le périmètre, la validité et le fingerprint de la
clé. Un client doit connaître la prise en charge du serveur avant de compter
sur son effet. Le draft recommande notamment 422 en cas de réutilisation
discordante et 409 en cas de concurrence.

**Référence comparative — banc Python Billing.** Sur `main` au SHA
[`197c6ec4789c2555794d7738a1c498fea942b7d1`](https://github.com/mo0ogly/swarm/commit/197c6ec4789c2555794d7738a1c498fea942b7d1),
le simulateur `/pay` extrait la clé du champ JSON `idem_key` et la transmet
à `ledger.pay`. L'en-tête IETF reste hors du contrat de cette route. Le banc
renvoie HTTP 409 sur `IdempotencyConflict`. [Source, lignes 190–210](https://github.com/mo0ogly/swarm/blob/197c6ec4789c2555794d7738a1c498fea942b7d1/benchmarks/billing/bench/payment_api.py#L190-L210).
Le test `test_lost_response_has_paid_and_left_marker` vérifie dans son scénario
un paiement lors de la perte de réponse, son marqueur et le rejeu reconnu.
Le test `test_same_key_different_content_is_409_without_write` exige un conflit
409 lorsque le montant change et un seul paiement enregistré. [Témoins, lignes
37–45](https://github.com/mo0ogly/swarm/blob/197c6ec4789c2555794d7738a1c498fea942b7d1/benchmarks/billing/tests/test_payment_api.py#L37-L45)
et [79–88](https://github.com/mo0ogly/swarm/blob/197c6ec4789c2555794d7738a1c498fea942b7d1/benchmarks/billing/tests/test_payment_api.py#L79-L88).
Cette convention JSON/409 du banc et le conflit Rust historique sont distincts
des sémantiques 422/409 recommandées par le draft HTTPAPI -09. Témoins relus
en source, sans nouvelle exécution. La conformité d'un adaptateur HTTP externe
reste non établie, et les critères de qualification et d'admission du lot
restent ouverts.

## Plan et décision

Deux routes examinées : un registre HTTP séparé permettrait des clés opaques
et des cycles de vie propres à chaque endpoint, mais exigerait un engagement
atomique avec le registre métier, de nouvelles politiques et une migration.
Un raccord à la clé métier existante conserve le verrou, les originaux,
l'isolation par Root et les contrôles d'autorité déjà présents. Pour ce lot,
choisir le deuxième : l'en-tête, lorsqu'il est présent sur POST `request`,
doit être une chaîne entre guillemets correspondant exactement à la clé JSON
existante. Les deux représentations restent explicites. Le corps original
reste transmis intact. Le format métier existant (1 à 100 caractères ASCII
alphanumériques, tiret ou soulignement) définit le sous-ensemble accepté.
Les clients historiques sans en-tête conservent leur contrat. Les autres
opérations Trust refusent un en-tête présent. `commit` et `reconcile` gardent
leurs identifiants d'action et d'événement distincts. Aucune expiration ou
nouvelle politique d'exécution n'est introduite. Les conflits métier gardent
le code HTTP 409 existant. Ce lot constitue un raccord défensif borné ; la
conformité complète au draft et les connecteurs HTTP externes restent ouverts.

## Critères et étapes

| ID | Critère observable | Propriétaire |
| --- | --- | --- |
| H1 | Route protégée : en-tête absent compatible, présent unique/valide et lié exactement au corps d'un `request`. Refus avant écriture pour forme, opération ou correspondance invalide. | Ce fil, puis Swarm 00 pour l'intégration |
| H2 | Intention identique et même clé : identifiant d'action unique, rejeu exact, conflit 409 sur montant ou cible admissible changés. Révision/event incompatibles refusés par le moteur. | Ce fil |
| H3 | Mandat, approbation séparée, effet autorisé, réponse simulée inconnue, rejeu sans effet supplémentaire, réconciliation du reçu durable après réouverture. | Ce fil |
| H4 | Identité, session, isolation Root, refus sans mutation métier et diagnostics sans divulgation vérifiés. | Ce fil |
| H5 | Recette Rust nommée exécutée sur source/profil exact sous stockage admis, revue indépendante et validation Fabrice. | Swarm 00 et Fabrice |

Ordre : écrire le reproduiseur, implémenter le raccord pur, joindre un diff
isolé de l'appelant, vérifier la composition et la documentation FR/EN,
puis compiler et exécuter le test public. `service/trust.rs` et les guides
existants contiennent des hunks d'un autre chantier ; Swarm 00 garde
l'exclusivité d'intégration. Le module et le test nouveaux restent dédiés à
ce mandat. Ne pas recouvrir Q04, A2A, AG01/02 ou PQ.

Prévol du contexte de ce fil : `findmnt -T /run/media/fpizzi/SWARM2` observe
`/dev/sda2`, ext4, UUID `569185ea-9043-4407-a987-83c4bb83ac22`, options `ro`.
`df -h` observe 18 Gio disponibles sur l'hôte et 2,3 Tio sur le volume.
Le montage en lecture seule interdit la compilation et les fixtures. Replan :
préparer la source et le contrat, contrôler le diff sans écrire les preuves de
recette. Reprise avec montage réel rw dans le contexte du producteur,
prévol des réserves et des emplacements privés (descripteurs maintenus),
exclusivité du raccord et révision figée. Le responsable du stockage doit
rétablir l'admission. Aucun repli local et aucun appel à un service réel.

État initial : analyse réalisée, H1–H5 à vérifier. Aucun résultat de recette,
de livraison ou d'acceptation établi.

## Réalisation candidate et remise — 22 décembre 2026

Livrés dans le checkout canonique, sous fichiers dédiés :

- [`idempotency.rs`](../../../rust/crates/swarm-web/src/service/trust/idempotency.rs),
  SHA-256 `ad89ce7fef2784448082c5f5d5706dfca927e5fc6e37cae12d1f0e2cdb1e0e6e`.
- [`trust_http_idempotency.rs`](../../../rust/crates/swarm-web/tests/trust_http_idempotency.rs),
  SHA-256 `4dbae056386be9a898cb347737b6e228f01d2771f7d7870baa465b6889e99327`.
- [Raccord isolé Rust et guides FR/EN](BIBA-HTTP-IDEMPOTENCY-ROUTE.patch),
  SHA-256 `e81311eedae07c1a44c7b081b6e48ed53fae5de863b85fb13ebd4ac04ca42bf2`.
- [Recette](../../../tools/verification/recipes/biba-http-idempotency.json),
  SHA-256 `e867382b1974c39446e0a3c111253ab45cbea39de4d252fc026ab702c06c935d`.
- [Contrat EN](../../en/plans/actions-confiance/BIBA-HTTP-IDEMPOTENCY-APEX.md).

`rustfmt --check --edition 2021` réussit sur les deux nouveaux fichiers Rust.
`git apply --check` réussit sur le raccord isolé (27 insertions dans la route
et les guides). Le véritable lecteur `recipe.load_recipe` accepte un seul
pas nommé. Le `git diff --check` des trois fichiers cibles préexistants est
vert ; le contrôle global signale deux anomalies antérieures hors attribution
dans `reprise-stockage-20261024.md:67` et
`tools/providers/codex-ipc/codex-0.166.0-alias-permissions.patch:6`.
Le raccord n'a pas été appliqué aux fichiers partagés. Ces checks statiques
ne constituent ni compilation, ni test comportemental. Le reproduiseur a été
préparé avant le module ; le rouge n'a pas pu être exécuté.

### Revue des contrats

- **Politiques.** L'alphabet et la longueur sont l'invariant de représentation
  de `swarm_identity_contract::name`. Il n'existe aucun plafond ou délai
  opérationnel nouveau. Les 10 Gio, UUID, mountpoint, valeurs de mandat et
  identités sont des préconditions opérateur ou données du banc, jamais des
  valeurs de politique imposées par le produit. Le domaine reste le Root.
- **Fonctions.** Le validateur et la projection JSON sont commentés. La route
  doit appeler le validateur après la vérification de taille et avant toute
  ouverture du Root, après le contrôle Host/session/CSRF. La recette vérifie
  aussi la conservation exacte de l'original, l'absence de second effet avant
  accord et après rejeu, la réconciliation après réouverture et le refus d'une
  nouvelle demande sous mandat périmé après renouvellement de politique.
- **Erreurs.** Les quatre refus propres au transport empruntent les codes
  stables `HttpServiceError::Refused`, mappés 400 par `status()` ; le décodage
  conserve sa cause `Json` et retourne `web-document-invalid`. `error_reply`
  rend la famille seule ; les valeurs d'en-tête et le corps ne sont pas inclus.
  Les refus d'autorité, erreurs métier, erreurs de fermeture et publication
  incertaine gardent le parcours existant. Les conflits d'intention valides
  restent 409 ; une demande hors mandat reste un refus métier. Vérification
  par lecture des sources, à exercer par la recette.

### Conditions de reprise

Le montage reste `ro` dans ce contexte au dernier contrôle, hôte disponible
18 826 485 760 octets, SWARM2 2 510 359 248 896 octets. De plus le seuil
persisté du lanceur de recette observé est 2 000 000 000 octets, inférieur à
la réserve de 10 Gio imposée au mandat. `deploy/local-web.json` sélectionne
par défaut une cible Cargo sur l'ancien volume `SWARM`. Il faut donc un
prévol effectif conforme à la réserve la plus stricte, une cible externe
SWARM2 admise et attribuée, des temporaires privés neufs, et la vérification
des chemins effectifs jusqu'aux enfants. `build_entry.py` fixe actuellement
TMPDIR/TMP/TEMP à la valeur de `runtime_temporary_directory` configurée
(`/run/media/fpizzi/SWARM2/tmp`) ; le lanceur doit garantir les sous-répertoires
privés de compilation avant exécution. Le test vérifie l'identité ext4 rw du
volume et conserve les descripteurs du montage, scratch et hôte pendant les
fixtures ; il ne remplace pas l'admission préalable à Cargo.

Swarm 00 intègre le raccord après réservation des trois fichiers cibles et
rapprochement de la cible d'intégration actuelle. Une fois les préconditions
établies, utiliser la recette nommée avec un dossier neuf `swarm-evidence/`
sur SWARM2 et le profil exact. La commande centrale prévue est :

```sh
python3 -B tools/verification/build_entry.py test --manifest-path rust/Cargo.toml --offline --locked -p swarm-web --test trust_http_idempotency trust_http_idempotency_protected_effect_and_reconciliation -- --exact --nocapture
```

Ne pas lancer ce texte seul tant que le chemin effectif de compilation, la
réserve et la capture ne sont pas admis. La preuve attendue est le nom du test,
un test réellement exécuté, aucun échec et les assertions métier du test,
avec la révision/entrées effectives gelées. Revue indépendante puis validation
Fabrice. Aucun commit/fusion, installation ou mutation d'une mission.

Version configurée localement : fichier précompilé `swarm-cockpit-dev.512-…`
présent ; le PID 381003 du registre est absent du `/proc` de ce contexte.
L'identité du processus réel reste donc non établie ici. Le contrôle de reprise
du fil (`pending --next --require-wait`) indique « no decision for the assigned
project and session ». Le mandat direct et le rapprochement de Swarm 00 dans
la fiche `Swarm.md` restent les références ; aucune acceptation n'est inférée.

**Réalisation comportementale : 0/5 critères vérifiés.** Analyse et sources
candidates préparées, raccord applicable en lecture seule. Statut bloqué sur
intégration exclusive et admission de la recette ; stockage et Swarm 00 sont
les propriétaires de ces préconditions. Validation finale par Fabrice.

**Réception rapprochée à 11 h 42.** Swarm 00 a relu les quatre empreintes et
exécuté indépendamment `git apply --check --whitespace=error` avec succès.
Le [registre de coordination](<file:///home/fpizzi/Documents/Pilotage%20des%20projets/Swarm.md>)
le consigne sous « Idempotency-Key HTTP et Magentic-One — réception des pièces,
22 décembre 2026 à 11 h 42 ». Le registre confirme que la route reste non
raccordée et que la seule cible SWARM2 enregistrée au prévol appartient à un
autre lot. Le seuil Cargo de 10 000 000 000 octets est également inférieur à
10 Gio. L'intégrateur garde la réservation, le rapprochement et la recette.
La [fiche BIBA](<file:///home/fpizzi/Documents/Pilotage%20des%20projets/BIBA%20%E2%80%94%20Validation%20dans%20Swarm.md>)
a été actualisée et relue. Les originaux et leurs empreintes sont conservés dans
leurs emplacements de travail ; aucun temporaire de compilation ou preuve de
recette n'a été produit. L'archive des nouvelles preuves attendra la recette
et le montage admis. Cette réception ne vaut pas revue fonctionnelle ou
acceptation du résultat.

## Revue, corrections, raccord et recette SWARM2 — 23 décembre 2026

À la demande directe de Fabrice (« revue, amélioration, correction et termine »),
revue complète des pièces du 22 décembre, corrections appliquées, raccord
intégré sur les trois fichiers cibles (en préservant les hunks préexistants) et
recette permanente exécutée sur `SWARM2` (monté `rw`, `ext4`, UUID
`569185ea-9043-4407-a987-83c4bb83ac22`, 13 589 618 688 octets libres sur `/`
et 2 493 677 617 152 octets libres sur `SWARM2`).

### Constats de revue et corrections appliquées

1. **Fuite de répertoires temporaires sur succès** (`trust_http_idempotency.rs`) :
   `.keep()` était appelé inconditionnellement sans nettoyage en fin de succès,
   contrairement à la docstring (« retain the fixture on failure »). Corrigé par
   suppression explicite de `first` et `second` après `close()` et
   `verify_reserve(&descriptors)` sur le chemin nominal (rétention conservée sur
   panique/échec). Vérifié : aucun dossier `trust-http-*` résiduel dans
   `/run/media/fpizzi/SWARM2/tmp/runner-tmp`.
2. **Assertions de codes stables, cause `source()` et non-divulgation** :
   les refus HTTP 400 ne contrôlaient que le statut sans vérifier le code stable
   (`trust-idempotency-header-invalid`, `trust-idempotency-header-mismatch`,
   `trust-idempotency-header-duplicate`, `trust-idempotency-header-operation`,
   `web-document-invalid`), ni `Error::source().is_some()` sur les erreurs JSON,
   ni l'absence de fuite des valeurs rejetées (`http-intent-2`, `p=1`). Ajoutés,
   ainsi que les bornes 101 octets, guillemet isolé `"`, clé JSON absente,
   `GET /api/v1/trust-actions` avec en-tête et `POST reconcile` avec en-tête.
3. **Renforcement H3 (rejeu `commit` sur nouvel `event_id`)** :
   ajout d'un second `commit` avec un nouvel identifiant (`commit-retry`) sur
   l'action à l'état `unknown`, prouvant qu'au-delà du cache d'`event_id`, le
   moteur conserve l'état `unknown` et `ledger.len() == 1` sans second effet.
4. **Tests unitaires purs dans `idempotency.rs`** :
   ajout de 3 tests unitaires couvrant la matrice pure (`absent_header_preserves_legacy_callers`,
   `valid_quoted_identifiers_bind_exact_json_key_including_bounds` aux bornes
   1 et 100 caractères, et
   `rejects_duplicate_operation_syntax_mismatch_and_json_errors_with_stable_codes`
   incluant octets non-UTF-8 et `HEAD`).
5. **Intégration et recette permanente** :
   raccord appliqué dans `rust/crates/swarm-web/src/service/trust.rs`,
   `docs/actions-confiance-rust.md` et `docs/en/actions-confiance-rust.md`
   (hunks préexistants conservés ; `BIBA-HTTP-IDEMPOTENCY-ROUTE.patch` gardé
   comme trace historique). Recette `tools/verification/recipes/biba-http-idempotency.json`
   étendue à deux étapes nommées.

### Empreintes SHA-256 exercées par la recette (base Git `deda820a61`, branche `claude/security-design`, checkout dirty)

- [`idempotency.rs`](../../../rust/crates/swarm-web/src/service/trust/idempotency.rs) :
  `1e5b3910542a58461da23921597dce03190117448616ad20a1b620c02faeda34`
- [`trust_http_idempotency.rs`](../../../rust/crates/swarm-web/tests/trust_http_idempotency.rs) :
  `0ab8b4ebff0a7f777808b579f5e840fbf047a24a84e04391d7abdf4da51f8a83`
- [`trust.rs`](../../../rust/crates/swarm-web/src/service/trust.rs) :
  `8cb0487a1f7d66a7d9c57d6699b01ff62ad6f4fb1090e396bfdccf569f308af0`
- [`biba-http-idempotency.json`](../../../tools/verification/recipes/biba-http-idempotency.json) :
  `542f2becb6c45bba4967d061a9bced6e7b7ea66f7dde1d37b04fd55c4c74968d`
- [`docs/actions-confiance-rust.md`](../../actions-confiance-rust.md) :
  `2ced5ea35d4a51a8619e3d0f03522a32fefc8287d12c5e835c8a0ca084dd5a9b`
- [`docs/en/actions-confiance-rust.md`](../../en/actions-confiance-rust.md) :
  `467facc806ee367c5871d48bdacdb56313824352dd35b0ada071ec09fdf5b520`

### Preuve de recette vérifiée

- Commande :
  `CARGO_TARGET_DIR=/run/media/fpizzi/SWARM2/tmp/swarm-biba02-03.IoYaWUQT/target python3 -B tools/verification/recipe.py run --recipe tools/verification/recipes/biba-http-idempotency.json --output /run/media/fpizzi/SWARM2/swarm-evidence/biba-http-idempotency-20261223T1308Z`
- Vérification d'intégrité :
  `python3 -B tools/verification/recipe.py verify --evidence /run/media/fpizzi/SWARM2/swarm-evidence/biba-http-idempotency-20261223T1308Z`
  → `{"integrity": "VERIFIED", "recorded_status": "PASS", "recipe": "biba-http-idempotency"}`
- Étape 1 (`pure-idempotency-header-unit-matrix`) : **PASS** (`3 passed; 0 failed; 0 ignored`).
- Étape 2 (`protected-trust-request-and-synthetic-effect`) : **PASS** (`1 passed; 0 failed; 0 ignored`, 6,26 s, profil `test` unoptimized `--offline --locked`, aucun avertissement dans les fichiers du lot).
- Note de stabilité des entrées : la présente mise à jour des plans APEX FR/EN
  est postérieure à l'exécution ; les sources Rust, le test, la recette et les
  guides FR/EN sont inchangés depuis la capture vérifiée.

### Matrice H1–H5

| Critère | Statut | Preuve / limite |
| --- | --- | --- |
| H1 | **PASS** | Recette `biba-http-idempotency-20261223T1308Z` (étapes 1 et 2) : compatibilité sans en-tête, liaison exacte `POST request`, refus 400 typés sans écriture sur forme, doublon, discordance, JSON invalide/manquant, `GET`, `POST commit` et `POST reconcile`. |
| H2 | **PASS** | Étape 2 : identifiant d'action unique, rejeu exact et nouvel `event_id` sur même intention, conflits HTTP 409 `event_conflict` et `idempotency_conflict` sans mutation. |
| H3 | **PASS** | Étape 2 : mandat, refus `commit` avant accord et acteur non autorisé, approbation séparée, `commit` `lose_response:true` → `unknown`, rejeu même `event_id` et nouvel `event_id` (`commit-retry`) avec 1 seule ligne ledger, réouverture Root et réconciliation `reconciled`, puis refus sous mandat périmé après renouvellement de politique. |
| H4 | **PASS** | Étape 2 : session/CSRF/token inconnu (403), isolation de deux Roots indépendants, absence de fuite des valeurs d'en-tête rejetées dans le corps d'erreur, conservation de `Error::source()`. |
| H5 | **PARTIAL** | Recette nommée exécutée et vérifiée (`VERIFIED`/`PASS`) sur `SWARM2` (4/4 critères techniques H1–H4 prouvés). Restent ouverts : revue indépendante hors même session, validation Fabrice, intégration Git/installation locale (`deploy/local-web.json` pointe sur un binaire précompilé `dev.513` et la copie contient d'autres chantiers dirty non livrés) et mise à jour du coffre Obsidian externe (non monté dans le sandbox). |

## Contre-revue indépendante, correctifs M1/m1–m3/O1 et recette renouvelée — 23 décembre 2026

Une revue indépendante en lecture seule (contexte séparé, conversation
`fe20255c-5f08-4907-b0f4-fdb39daf2a67`) a confirmé l'absence de défaut dans le
code de production (`idempotency.rs` et raccord `trust.rs`) et a émis
`request changes` sur 1 constat majeur (**M1**), 3 mineurs (**m1–m3**) et
1 observation (**O1**), tous traités ci-dessous :

- **M1 (portabilité du test par défaut)** : suppression du montage/UUID/réserve
  codés en dur dans [`trust_http_idempotency.rs`](../../../rust/crates/swarm-web/tests/trust_http_idempotency.rs)
  au profit de `swarm_engine::fixture_area()` et `TempDir` RAII (identique aux
  autres tests `swarm-web/tests/`, résolvant `runtime_temporary_directory` =
  `/run/media/fpizzi/SWARM2/tmp` sur ce poste tout en laissant l'admission
  volume/UUID/réserve centralisée dans `recipe.py` et `build_entry.py`).
- **m1 (guides FR/EN)** : mention obsolète de validation de recette actualisée
  dans [`docs/actions-confiance-rust.md`](../../actions-confiance-rust.md) et
  [`docs/en/actions-confiance-rust.md`](../../en/actions-confiance-rust.md),
  avec précision du refus 400 `web-document-invalid` sur clé JSON absente/invalide.
- **m2 (dérive d'entrées de la recette)** : retrait des deux registres APEX
  mutables des `inputs` de [`biba-http-idempotency.json`](../../../tools/verification/recipes/biba-http-idempotency.json)
  (20 motifs conservés : sources Rust, test, recette et guides FR/EN).
- **m3 (contrôle des dossiers résiduels)** : vérification effectuée dans
  `/run/media/fpizzi/SWARM2/tmp/trust-http-*` (destination effective de
  `build_entry.py` et `swarm_engine::fixture_area()`) ainsi que
  `/run/media/fpizzi/SWARM2/tmp/runner-tmp/trust-http-*` : aucun résidu.
- **O1 (rustdoc `trust_actions`)** : phrase ajoutée dans
  [`trust.rs`](../../../rust/crates/swarm-web/src/service/trust.rs) résumant
  l'admission facultative `Idempotency-Key` sur `POST request` avant ouverture
  du Root.

### Empreintes SHA-256 finales exercées par la recette renouvelée (`deda820a61`, branche `claude/security-design`)

- [`idempotency.rs`](../../../rust/crates/swarm-web/src/service/trust/idempotency.rs) :
  `1e5b3910542a58461da23921597dce03190117448616ad20a1b620c02faeda34`
- [`trust_http_idempotency.rs`](../../../rust/crates/swarm-web/tests/trust_http_idempotency.rs) :
  `038510fffa58d66ac2755b2e8bf55a7e4d1239b629bf326d615f34a004ce97f9`
- [`trust.rs`](../../../rust/crates/swarm-web/src/service/trust.rs) :
  `a1453d4d37d721c0cd589b9f2bae6b0bd3705bc4bcc9f1e87fa12beccb7cb932`
- [`biba-http-idempotency.json`](../../../tools/verification/recipes/biba-http-idempotency.json) :
  `1c30cc33314a0ca9a9cc133e8774b93503672323355584447a1149eb202f392e`
- [`docs/actions-confiance-rust.md`](../../actions-confiance-rust.md) :
  `8b9cf4d7c58424b44819b307f40d9db49af13e8adb8e5fc9bd7494caffa7ae8c`
- [`docs/en/actions-confiance-rust.md`](../../en/actions-confiance-rust.md) :
  `fd456b430453d080f8cd5350bc45094ff0b487bd0ea2ec107b2733b4d2e4231e`

### Preuve de recette renouvelée (sans dérive d'entrées)

- Dossier : `/run/media/fpizzi/SWARM2/swarm-evidence/biba-http-idempotency-20261223T1325Z`
- Intégrité (`recipe.py verify`) :
  `{"integrity": "VERIFIED", "recorded_status": "PASS", "recipe": "biba-http-idempotency"}`
- Étape 1 (`pure-idempotency-header-unit-matrix`) : **PASS** (`3 passed; 0 failed; 0 ignored`).
- Étape 2 (`protected-trust-request-and-synthetic-effect`) : **PASS** (`1 passed; 0 failed; 0 ignored`, 10,73 s).
- Nettoyage vérifié : aucun répertoire `trust-http-*` dans `/run/media/fpizzi/SWARM2/tmp/` ni `runner-tmp/`.
- Contre-revue indépendante (`fe20255c-5f08-4907-b0f4-fdb39daf2a67`) : verdict **`approve`** sur les empreintes finales ci-dessus (M1, m1–m3 et O1 résolus, aucun défaut introduit ; le dossier `SWARM2` reste hors du sandbox de lecture du réviseur, vérifié par `recipe.py verify` côté coordinateur).
- **Fusion dans `main` — 23 décembre 2026** (autorisation explicite Fabrice : push, merge et rapports Obsidian) :
  - PR [#293](https://github.com/mo0ogly/swarm/pull/293) fusionnée dans `origin/main` au commit **`89e6edc87648397999aea2588507b336345e7440`** (commits portés : `8c2c75d4fa` + alignement recette `main` `ed42803d19`, sur base `40a2063ecc`).
  - Recette `biba-http-idempotency` vérifiée directement sur le worktree `origin/main` (`ed42803d19`) : `/run/media/fpizzi/SWARM2/swarm-evidence/biba-http-idempotency-pr293-20261223T1343Z` (`recipe.py verify` = `VERIFIED`/`PASS`, `result.json` SHA-256 `78009def94d17dcb83c22fd884e4b2356035663bb82788cf155b0b910fb935e7`).
  - CI GitHub Actions (run [`51334215646`](https://github.com/mo0ogly/swarm/actions/runs/51334215646)) : `CI/install` **PASS** (8m 55s) et `CI/checks` **PASS** (39m 16s).
  - Rapports Obsidian actualisés dans `Swarm.md` et `BIBA — Validation dans Swarm.md`.
  - Limite maintenue : installation locale non modifiée (`deploy/local-web.json` pointe sur le binaire précompilé externe `dev.513`, et la copie locale `claude/security-design` porte d'autres chantiers dirty non livrés).
