# C07 — Engagement privé du lot personnel

Proposition interne en source, sans activation. Le [module](../rust/crates/swarm-enrollment-authority/src/authenticated_startup/hybrid/commitment.rs) reste privé. Le [parcours actuel](architecture/AGENT-IDENTITY-CONTRACT.md) conserve le démarrage classique et le journal personnel v1. Ne pas transmettre le corps privé à `hybrid::grant_body`, qui recopie le corps dans la demande.

## Encodage proposé

L'appelant protégé doit fournir le projet de 32 octets, la clé publique hybride complète du journal, le droit et sa génération positive, le lot, la tête v2 H0 non initiale permettant deux incréments et le bootstrap actif vérifié à H0. Le droit et le lot doivent être non blancs, sans caractères de contrôle. Les chaînes sont les octets UTF-8 exacts. F préfixe chaque champ par sa longueur en octets u64 grand-boutiste. I encode un i64 grand-boutiste. NUL vaut un octet zéro. H0.digest est le texte hexadécimal canonique.

    D = SHA-512("swarm-personal-account-body-v1" || NUL || F(body))
    C = SHA-512("swarm-personal-batch-v1" || NUL ||
        F(current::PROTOCOL) || F(project) || F(authority.public_bytes()) ||
        F(grant) || I(generation) || F(lot) || I(H0.sequence) || F(H0.digest) ||
        F(encode_bootstrap(bootstrap)) ||
        F("revoke") || F(BOOTSTRAP_ID) || F("") ||
        F("enroll") || F(ACCOUNT_ID) || F(D))
    M = "swarm-personal-batch-signature-v1" || NUL || C

`Batch::commit` refuse un compte non canonique ou différent du bootstrap pour l'installation, le principal, la génération humaine ou les paramètres Argon2id. La génération du droit reste distincte. Le sel et le vérificateur entrent dans D via le corps original. Aucun second exemplaire ne va dans le droit. Conserver C et les originaux sous protection. Aucun journal de diagnostic ne doit contenir ces données.

`verify_commitment` exige Ed25519 **et** ML-DSA-65 sur M avec la clé hybride de l'émetteur épinglée indépendamment. Cette signature détachée est une proposition de contrat, sans émetteur opérationnel établi. `verify_pair` exige aussi les signatures hybrides natives de chaque trame v2. Seule la révocation vérifiée du bootstrap à H0 donne H1. L'inscription du compte doit prolonger H1 et son corps doit satisfaire la signature détachée. Le résultat H2 est une prévision. En cas de refus, seul le libellé externe est destiné au diagnostic, la cause typée reste privée.

## Limite transactionnelle

Après un témoin valide, le cas de régression en source modifie uniquement `proof_commitment`, exige le refus de la signature détachée puis vérifie que les originaux redonnent H2 sans afficher les empreintes privées.

Aucun appelant de production de ce module. La réservation de `hybrid::Signer::propose` expire avant la transaction B2. La vérification des octets ne garantit donc ni la fraîcheur ni la non-consommation du droit. Avant toute signature puis au point d'effet, le futur consommateur doit vérifier l'ancre indépendante, la délégation et le parent actif. Sérialiser ce contrôle avec l'effet. Un retrait du seul parent antérieur à l'effet, un ordre concurrent non résolu ou une ancre inconnue doivent empêcher l'écriture.

Après une issue incertaine, conserver l'intention et les deux trames originales. Relire la tête, le lot exact et le reçu sous autorité indépendante. À H2 concordant, constater sans réémettre. À H0, exiger l'absence d'effet établie et un droit toujours valide avant toute application atomique. À H1 ou en cas de divergence, suspendre pour rapprochement. Le test en source couvre la relecture pure, sans démontrer cette transaction, la résistance à la restauration ni PRE-02.

## Recette isolée du module

La [recette Linux du lot privé](../tools/verification/recipes/pq01-isolated-c07-commitment.json) sélectionne uniquement le test de bibliothèque `authenticated_startup::hybrid::commitment::tests::private_pair_binding_and_readback` par son nom exact. Elle exige le nom réussi, un test passé et aucun échec ou test ignoré. La [rotation des droits](../tools/verification/recipes/pq01-isolated-c07.json) reste une recette indépendante.

Après autorisation de compilation, admettre la cible Cargo externe, le cache et les temporaires sur SWARM2, conserver la réserve hôte et volume après sorties, puis vérifier les preuves avec le lecteur de recettes. Le témoin synthétique et ses refus portent sur les octets en mémoire. Ils ne prouvent ni l’autorité du parent à l’écriture, ni une transaction SQLite, ni une reprise en service.

La compilation de la bibliothèque de test intègre `tests/fixtures/paea_provisioning_request.json` dans trois tests de provisionnement. Conserver cette entrée dans la recette même avec un filtre sur un seul test.

## Réservation locale du parent

Le contrat privé de `with_reserved_effect` suppose un journal parent classique épinglé, une tête attendue indépendante et un droit dont le corps est exactement C (64 octets). Ce format expérimental ne modifie pas le droit v1. Après vérification des trames et de la signature hybride détachée, `with_active` réserve le journal en écriture, vérifie la tête, le droit actif, sa génération et C avant de passer H0, les originaux et H2 prédit à une action synchrone. Un autre rédacteur doit attendre la libération ou recevoir un refus de contention.

La [recette ciblée](../tools/verification/recipes/pq01-isolated-c07-reservation.json) utilise deux connexions et une action témoin. Une tête périmée, un autre lot pourtant signé et un retrait bloquent l’action. Seule une action absente garantit que cet appel ne l’a pas engagée. Conserver séparément son résultat et celui de la réservation, même après annulation tardive. Aucun rejeu automatique. Aucun appel de production. B2 devra encore contrôler H0 et le bootstrap, établir la fraîcheur externe et terminer l’écriture dans cette portée. Aucun verrou local ne garantit l’ordre entre systèmes.

## pq01-isolated-c07-durable (Linux, `journal-test-fixtures`)

Deux journaux WAL privés. Le test écrit la paire dans le second sous réservation du premier, annule après écriture, ferme et confirme deux fois les mêmes octets après réouverture. Aucune réapplication. Le banc exige un répertoire temporaire admis. Il ne prouve ni atomicité entre bases, ni résistance à une panne, ni autorité indépendante, ni installation.

Pour la paire C07, `replace_active` vérifie dans la transaction SQLite que la cible de la révocation est active et contient exactement le corps initial approuvé. Un autre engagement, même signé, échoue avant insertion. Ce contrôle local ne prouve ni la fraîcheur externe ni la connaissance du secret.

Le banc ouvre un parent d’inscription dédié. Sa paire clé publique et projet doit différer de celles des permissions métier et du parent Trust éventuel. Le test conserve le même fichier valide et refuse la confusion des rôles et une autre référence. La réservation d’inscription précède le journal personnel. Le chemin métier existant réserve le personnel avant Trust et les permissions métier. Aucun appel métier ne doit être imbriqué dans la réservation d’inscription. Le démarrage réel doit encore fournir les références indépendantes et prouver la séparation des fichiers hors sauvegarde.

Après réouverture, `reconcile_terminal` revérifie les originaux et l’accord hybride, compare H2 observé et le couple engagement et tête du témoin. En cas d’absence ou d’écart, aucun droit de réémettre. Sur le banc, le témoin est synthétique et son indépendance reste à prouver.

Sur banc, le vérificateur fournit la clé de l’observateur et un défi de 32 octets. Les deux signatures du reçu couvrent sous le domaine `swarm-personal-observed-v1` suivi de NUL le SHA-512 de défi || C || I(H2.sequence) || F(H2.digest). Le partage de l’une des deux clés avec le signataire du journal ou de l’accord refuse. Le banc ne prouve ni la fraîcheur réelle du défi ni les droits de l’observateur.

Sur le banc C07, `ObservationRequest::issue` tire le défi auprès du système sans valeur de secours et conserve la clé de l’observateur, C et H2. `finish` consomme le défi avant vérification, même en cas de refus. Une nouvelle observation exige un nouveau défi sans réémettre le lot. La comparaison pure reste répétable. Cette protection locale ne couvre ni une copie du processus ni la restauration de sa mémoire, et aucun service en exploitation ne la consomme.

Après une observation valide, le test durable C07 injecte sur son seul fil un échec unique de tirage partiel. Il exige la cause d’erreur originale du générateur, l’absence de demande et de défi, puis une observation valide sur nouvelle émission sans réappliquer le lot. Seul le système fournit l’aléa en production. Ce test ne provoque aucune panne réelle du système.

## Reprise de l’intention hybride privée

Format interne proposé, distinct du point de contrôle v1. Le préfixe ASCII `swarm-personal-pending-v2` suivi de NUL précède trois champs dans l’ordre révocation, inscription et accord détaché. Chaque champ comporte une longueur u64 grand-boutiste puis les octets originaux. Les deux opérations de codage et de relecture vérifient la paire et l’accord avec le contexte et l’émetteur fournis indépendamment. Refuser toute troncature, substitution non valide ou donnée finale supplémentaire. Ne jamais journaliser ces octets privés.

La [recette ciblée](../tools/verification/recipes/pq01-isolated-c07-intent.json) demande un témoin valide avant les refus, une seule écriture sous réservation puis, après annulation tardive, la relecture du fichier privé et la confirmation de H2 après réouverture. H2 calculée reste une prévision. Le test ne remplace ni la publication atomique du point de contrôle, ni la vérification indépendante du reçu, ni le raccord CLI. Aucune reprise automatique de l’écriture.

## Confirmation B2 en lecture seule

Le lecteur privé C07 `Batch::confirm_intent` contrôle les originaux et l’accord avant d’appeler `confirm_current_pair` sans fonctionnalité de banc requise. L’appelant fournit séparément le chemin absolu protégé contre la substitution, les autorités, le projet et H0. SQLite ouvre le journal WAL existant en lecture seule, refuse le lien final et peut gérer des fichiers auxiliaires WAL. Un instantané différé vérifie l’historique et la paire exacte à H2. Les écrivains conservent leur réservation immédiate. Toute erreur de lecture, annulation ou fermeture interdit de conclure au succès ou de répéter l’écriture.

La [recette](../tools/verification/recipes/pq01-isolated-c07-confirm.json) utilise un journal synthétique, vérifie H2, refuse H0, accord altéré, fichier absent, annulation et lien symbolique, puis relit H2. Cette observation locale ne prouve ni fraîcheur indépendante ni droit d’exploitation. La CLI personnelle reste en v1.

## Point de contrôle privé sur disque `pending-v2`

Les méthodes privées `Batch::persist_intent` et `Batch::recover_intent` (`commitment/pending_file.rs`) s’appuient sur le magasin protégé `Documents` (`0700`, verrou coopératif, `0600`, `O_NOFOLLOW`, création atomique `NOREPLACE`, `fsync` fichier et répertoire) sous le nom fermé `personal-pending-v2.bin`, strictement distinct du point de contrôle v1 `personal-checkpoint.json`. `persist_intent` vérifie et encode l’intention avant tout accès disque, refuse d’écraser un fichier existant (`Exists`) et conserve la phase de publication observée (`Publication`) ainsi que toute erreur secondaire de libération (`finish`) sans effacer une publication durable déjà acquise. `recover_intent` relit `personal-pending-v2.bin` dans une mémoire effacée à la libération (`PrivateBytes`), libère la réservation fichier **avant** d’ouvrir le journal SQLite WAL en lecture seule, puis confirme H2 par `Batch::confirm_intent` sans jamais réécrire, signer ni rejouer automatiquement.

La [recette](../tools/verification/recipes/pq01-isolated-c07-pending-file.json) vérifie sur répertoire `0700` et journal WAL synthétiques la création atomique `0600`, le refus à H0 avant application, la confirmation répétable de H2 après annulation tardive et réouverture, les refus sans mutation (signature invalide, fichier déjà présent, absent, JSON v1, octet altéré, lien symbolique, annulations fichier/journal, fautes injectées `Write`, `Unlock`, `Write+Unlock`, `ReadClose`), la rédaction sûre des erreurs et la reprise propre. Aucun appelant production, aucune déclaration hybride v4, aucune fraîcheur externe ni aucun droit d’exploitation ne sont établis par ce lot.

## Déclaration authentifiée hybride v4

Le format fermé `HybridAuthenticatedDocument` (`schema_version = 4`, `swarm-enrollment-bootstrap::hybrid_authenticated`) est strictement distinct de la déclaration classique v3 (`AuthenticatedDocument`, préservée sans modification). Il combine le contrôle métier v2, un parent d’inscription dédié (`EnrollmentParentDeclaration`, clé Ed25519 32 octets, projet distinct, `grant_id`, `grant_generation`, tête v1) et la déclaration personnelle hybride (`HybridPersonalDeclaration`, deux clés publiques complètes Ed25519+ML-DSA-65 distinctes validées par `AuthorityPin::parse` pour le journal et l’émetteur d’accord détaché, projet distinct, tête v2 SHA3-512 sur 128 hexadécimaux, chemin WAL v2 et répertoire `pending-v2`). Les six racines de stockage sont contrôlées sans recouvrement logique ni alias physique (`distinct_root` sur descripteurs ouverts) et les trois journaux sont vérifiés en `0600` avec `O_NOFOLLOW` par `load_hybrid_authenticated`.

Au démarrage (`authenticated_startup::hybrid::declaration::load_hybrid_startup`), la sélection v4 est explicite et ne tente jamais v3 en secours : le chargeur vérifie d’abord le condensat SHA-256 de la déclaration v4, valide le contexte et charge les deux graines protégées distinctes (`ed_seed_path`, `ml_seed_path`) contre la clé hybride déclarée via `protected_signer::load_hybrid` avant toute ouverture de journal ou verrou. La [recette](../tools/verification/recipes/pq01-isolated-c07-declaration.json) (profil normal sans feature de fixture) exerce le témoin v4 complet, le refus croisé v3/v4, les refus de clé 32 octets, émetteur identique, tête v1 64 hex ou séquence 0, collision de projet, recouvrement ou alias symlink de racine, mauvais condensat de déclaration, graines erronées ou aliasées, champs inconnus/non canoniques, puis la reprise valide. Le cycle de vie `PersonalLifecycle` et la CLI personnelle restent en v1/v3 ; aucun service, raccord d’installation ou droit PRE-02 n’est activé.

## Coordinateur d’enrôlement hybride C07 isolé

`HybridEnrollmentCoordinator` (`authenticated_startup::hybrid::coordinator`) assemble `PreparedHybridStartup` (v4), le parent d’inscription dédié (`EnrollmentParent`), le magasin privé `Documents` (`personal-pending-v2.bin`) et le nouveau handle de journal v2 existant `CurrentJournal` (`swarm-enrollment-state`, `O_NOFOLLOW`, sans création ni migration). À l’ouverture, toute collision entre le parent d’inscription et le journal métier ou le parent Trust optionnel refuse avant tout accès disque ; en cas d’échec tardif, chaque ressource déjà ouverte est fermée avec conservation des causes secondaires. `enroll_once` vérifie le bootstrap, le corps de compte et l’accord hybride détaché avant toute signature ou écriture, publie atomiquement `personal-pending-v2.bin` et libère le verrou répertoire **avant** d’entrer sous le verrou `EnrollmentParent` pour appeler `CurrentJournal::replace_active`. Les phases `Progress { intent, journal }` restent séparées (`JournalOutcome::NotAttempted` uniquement si la réservation parentale a refusé avant l’écriture enfant, `JournalOutcome::Unknown` sur toute erreur d’écriture enfant, `JournalOutcome::Acknowledged(H2)` même après annulation tardive du parent). `recover_committed` relit `personal-pending-v2.bin` et confirme H2 en lecture seule sans signer ni réécrire.

La [recette](../tools/verification/recipes/pq01-isolated-c07-coordinator.json) exerce de bout en bout la chaîne v4 → ouverture → refus pré-IO (signature altérée, bootstrap incompatible) → enrôlement unique H2 → refus `Exists` au second appel → réouverture complète et double confirmation H2 → refus collision pin Trust → refus parent révoqué (`intent=Durable`, `journal=NotAttempted`, `recover_committed` refuse `Head`) → faute `Unlock` après publication (`intent=Durable`, `journal=NotAttempted`) → fermeture explicite. Aucun appelant CLI, aucun raccord `PersonalLifecycle` ni aucune habilitation d’exploitation PRE-02 ne sont activés.

## Vérification à usage unique du reçu d’observateur hybride

`HybridEnrollmentCoordinator::issue_observation` et `verify_observation` raccordent `ObservationRequest` et `Batch::reconcile_terminal` au coordinateur isolé sans jamais écrire dans la WAL ni rejouer l’enrôlement. `issue_observation` contrôle d’abord l’indépendance des deux composantes de clé de l’observateur (ni la moitié Ed25519 ni la moitié ML-DSA-65 ne peut être partagée avec le journal personnel ou l’émetteur d’accord détaché), relit `personal-pending-v2.bin` en mémoire effacée à la libération (`PrivateBytes`), libère la réservation fichier **avant** de confirmer H2 en lecture seule sur la WAL, puis tire un défi OS de 32 octets sans secours (`ObserverChallenge` non clonable et rédigé en `Debug`). `verify_observation` refuse immédiatement un défi déjà consommé (`Error::Spent`) sans accès disque ni SQLite, consomme le défi sur chaque tentative (y compris en cas d’échec de lecture, de WAL ou de signature) et vérifie les deux signatures Ed25519 et ML-DSA-65 sous `swarm-personal-observed-v1`.

La [recette](../tools/verification/recipes/pq01-isolated-c07-observer.json) exerce le témoin positif après réouverture complète, le refus `Spent` après succès, les refus d’altération Ed25519 et ML-DSA-65 avec consommation du défi, le refus de réponse périmée, le refus d’observateur partageant une demi-clé (Ed25519 ou ML-DSA-65) avec le journal ou l’émetteur, le refus à H0 avant application, la faute d’aléa OS injectée puis la reprise propre avec un nouveau défi sans réécriture. L’indépendance physique et les droits effectifs de l’observateur d’exploitation relèvent toujours de PRE-02 r4.
