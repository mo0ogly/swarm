//! Fixture D11 autonome sur Wasmtime 36.0.23.
//!
//! Chaque tentative ouvre un Store neuf et applique les limites avant
//! instanciation. L'admission refuse les imports et la section de démarrage.
//! Le module embarqué manipule uniquement de la mémoire invitée. La sortie
//! bornée est relue et comparée à l'oracle Rust avant restitution.
//!
//! Les valeurs de mémoire, fuel et epoch sont propres aux témoins. La fixture
//! ne mesure pas la mémoire totale de l'hôte et ne qualifie ni Biba/BLP,
//! ni le confinement OS, ni une intégration au runtime Swarm.

#![forbid(unsafe_code)]

use wasmtime::{
    Config, Engine, Instance, Memory, Module, ResourceLimiter, Store, StoreLimits,
    StoreLimitsBuilder,
};

// ---------------------------------------------------------------------------
// ABI minimal fermé (plus petit ABI demandé)
// ---------------------------------------------------------------------------

/// Schéma fermé : les DEUX seuls octets d'exemple (aucune extension possible).
pub const SCHEMA_EXEMPLE: [u8; 2] = [0xD1, 0x1B];

/// Entrée : offset fixe 0, longueur fixe 2 (exactement `SCHEMA_EXEMPLE`).
pub const ENTREE_OFFSET: usize = 0;
pub const ENTREE_LONGUEUR: usize = 2;
/// Sortie : offset fixe 16, longueur retournée par `run`, plafond témoin 32.
pub const SORTIE_OFFSET: usize = 16;
pub const SORTIE_PLAFOND: usize = 32;

/// Profil mémoire témoin : exactement 1 page WASM (double borne : WAT max=1 page
/// ET limiteur). Témoin de test, pas une politique opérateur.
pub const LIMITE_MEMOIRE_OCTETS: usize = 65_536;

/// Budget fuel témoin : minuscule, uniquement pour PROVOQUER l'épuisement sur la
/// boucle synthétique (il laisse largement finir le guest ordinaire fini).
/// Témoin de test, pas une politique opérateur.
pub const FUEL_TEMOIN: u64 = 10_000;
/// Budget fuel neutre : jamais épuisé pendant le témoin epoch (même statut témoin).
pub const FUEL_NEUTRE: u64 = 1 << 40;
/// Deadline epoch « au repos » : mécanisme armé sur chaque tentative, mais hors de
/// portée des témoins qui ne testent pas l'epoch.
pub const EPOCH_IDLE_TICKS: u64 = 1 << 40;

// ---------------------------------------------------------------------------
// WAT embarqués contrôlés — aucun module externe, aucun import (sauf témoin de
// rejet), aucune section `start`, mémoire toujours bornée (min == max).
// ---------------------------------------------------------------------------

/// Guest nominal : calcul ordinaire FINI. Contrat fermé : mem[0..2] doit valoir
/// `SCHEMA_EXEMPLE` sinon trap (unreachable) ; sortie à l'offset 16 =
/// [0xD1, 0x1B, 0xD1^0x5A, 0x1B^0x5A] ; retour = longueur 4.
const GUEST_NOMINAL_WAT: &str = r#"
(module
  (memory (export "mem") 1 1)
  (func (export "run") (result i32)
    (if (i32.ne
          (i32.or
            (i32.shl (i32.load8_u (i32.const 0)) (i32.const 8))
            (i32.load8_u (i32.const 1)))
          (i32.const 0xd11b))
      (then unreachable))
    (i32.store8 (i32.const 16) (i32.const 0xd1))
    (i32.store8 (i32.const 17) (i32.const 0x1b))
    (i32.store8 (i32.const 18) (i32.xor (i32.load8_u (i32.const 0)) (i32.const 0x5a)))
    (i32.store8 (i32.const 19) (i32.xor (i32.load8_u (i32.const 1)) (i32.const 0x5a)))
    (i32.const 4)))
"#;

/// Guest « boucle synthétique » : calcul volontairement non borné (aucun nombre
/// métier : il n'est stoppé QUE par fuel ou par epoch). Le MÊME guest sert aux
/// deux témoins, démontrés séparément (fuel seul, puis epoch seule).
const GUEST_BOUCLE_WAT: &str = r#"
(module
  (memory (export "mem") 1 1)
  (func (export "run") (result i32)
    (local $i i32)
    (loop $l
      (local.set $i (i32.add (local.get $i) (i32.const 1)))
      (br $l))
    (i32.const 0)))
"#;

/// Témoin de rejet : déclare UN import. Il est compilé (wasmtime valide le
/// binaire) mais ne sera JAMAIS instancié : aucune fonction hôte n'existe ici.
const GUEST_IMPORT_WAT: &str = r#"
(module
  (import "env" "interdit" (func))
  (memory (export "mem") 1 1)
  (func (export "run") (result i32) (i32.const 0)))
"#;

/// Témoin de profil mémoire : 2 pages initiales > limiteur (1 page).
const GUEST_MEMOIRE_2P_WAT: &str = r#"
(module
  (memory (export "mem") 2 2)
  (func (export "run") (result i32) (i32.const 0)))
"#;

/// Témoin « sortie trop grande » : retourne 1000 (> SORTIE_PLAFOND = 32).
const GUEST_SORTIE_LONGUE_WAT: &str = r#"
(module
  (memory (export "mem") 1 1)
  (func (export "run") (result i32)
    (i32.store8 (i32.const 16) (i32.const 0xd1))
    (i32.store8 (i32.const 17) (i32.const 0x1b))
    (i32.const 1000)))
"#;

/// Témoin « sortie mal formée » : étiquette du schéma fermé remplacée par 0x00 0x00.
const GUEST_SORTIE_FAUSSE_WAT: &str = r#"
(module
  (memory (export "mem") 1 1)
  (func (export "run") (result i32)
    (i32.store8 (i32.const 16) (i32.const 0x00))
    (i32.store8 (i32.const 17) (i32.const 0x00))
    (i32.store8 (i32.const 18) (i32.const 0x01))
    (i32.store8 (i32.const 19) (i32.const 0x02))
    (i32.const 4)))
"#;

// ---------------------------------------------------------------------------
// Erreurs observables DISTINCTES de la fixture.
// Les traps wasm (OutOfFuel / Interrupt / UnreachableCodeReached) restent des
// `wasmtime::Trap` observés via `downcast_ref` — voir les témoins.
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FixtureError {
    /// Import déclaré : rejet AVANT instanciation (aucun Store/Instance créé).
    ImportDeclare,
    /// Le profil refuse une fonction de démarrage.
    DemarrageDeclare,
    /// Mémoire initiale hors profil du limiteur : rejet à l'instanciation (pas un trap).
    MemoireHorsProfil,
    /// Longueur retournée négative : rejet après retour.
    LongueurInvalide,
    /// Longueur retournée > plafond : rejet après retour, AVANT toute lecture mémoire.
    SortieTropGrande { longueur: usize, plafond: usize },
    /// Étiquette du schéma fermé absente en tête de sortie : rejet après retour.
    SortieMalFormee,
    /// Contenu divergent de l'oracle Rust indépendant : rejet après retour.
    OracleDivergent,
}

// ---------------------------------------------------------------------------
// Mécanique commune : engine, store limité, validation, instanciation.
// ---------------------------------------------------------------------------

/// Construit un moteur avec les compteurs nécessaires aux témoins.
fn new_engine() -> Engine {
    let mut cfg = Config::new();
    // Fuel et epoch sont armés sur CHAQUE tentative ; chaque témoin resserre
    // l'un ou l'autre. Cranelift seul, pas de WASI, pas d'async.
    cfg.consume_fuel(true);
    cfg.epoch_interruption(true);
    Engine::new(&cfg).expect("moteur wasmtime (fuel+epoch): bug fixture")
}

/// Crée un Store dont le limiteur sera installé avant tout appel invité.
fn new_store_limite(engine: &Engine) -> Store<StoreLimits> {
    let mut store = Store::new(
        engine,
        StoreLimitsBuilder::new()
            .memory_size(LIMITE_MEMOIRE_OCTETS)
            .memories(1)
            .instances(1)
            .build(),
    );
    // Limiteur posé AVANT l'instanciation (contrat de la fixture).
    store.limiter(|limits: &mut StoreLimits| limits as &mut dyn ResourceLimiter);
    store
}

/// Compile un WAT contrôlé après avoir refusé une section de démarrage.
/// Une erreur d'encodage signale une fixture invalide, avant instanciation.
fn compiler_temoin(engine: &Engine, source: &str) -> Result<Module, FixtureError> {
    let bytes = wat::parse_str(source).expect("WAT contrôlé invalide");
    for payload in wasmparser::Parser::new(0).parse_all(&bytes) {
        if matches!(
            payload.expect("module de fixture invalide"),
            wasmparser::Payload::StartSection { .. }
        ) {
            return Err(FixtureError::DemarrageDeclare);
        }
    }
    Ok(Module::new(engine, &bytes).expect("compilation du WAT contrôlé"))
}

/// Vérifie la liste d'imports avant toute instanciation.
fn verifier_module_controle(module: &Module) -> Result<(), FixtureError> {
    if module.imports().len() != 0 {
        return Err(FixtureError::ImportDeclare);
    }
    Ok(())
}

/// Tentative standard : Store NEUF, limiteur avant instanciation, fuel témoin,
/// deadline epoch « idle », instanciation. Le seul échec d'instanciation
/// anticipé ici est le profil mémoire (témoin T3) ; tout autre échec serait un
/// bug fixture et remonte sous ce même type. Aucune instance partielle n'est
/// exposée en cas de rejet.
fn instancier_temoin(
    engine: &Engine,
    module: &Module,
    fuel: u64,
) -> Result<(Store<StoreLimits>, Instance), FixtureError> {
    verifier_module_controle(module)?;
    let mut store = new_store_limite(engine);
    store
        .set_fuel(fuel)
        .expect("set_fuel (consume_fuel actif): bug fixture");
    store.set_epoch_deadline(EPOCH_IDLE_TICKS);
    let instance =
        Instance::new(&mut store, module, &[]).map_err(|_| FixtureError::MemoireHorsProfil)?;
    Ok((store, instance))
}

/// Oracle établi INDÉPENDEMMENT : recalculé en Rust à partir du contrat fermé,
/// jamais lu depuis le guest ni depuis sa mémoire au-delà de la validation.
pub fn oracle_sortie() -> Vec<u8> {
    vec![0xD1, 0x1B, 0x8B, 0x41]
}

/// Validation Rust APRÈS le retour du guest : longueur (plage, puis plafond),
/// bornes de page, étiquette du schéma fermé, oracle indépendant.
fn valider_sortie(
    store: &Store<StoreLimits>,
    memory: &Memory,
    longueur_i32: i32,
) -> Result<Vec<u8>, FixtureError> {
    // 1) Plage de la longueur AVANT toute lecture mémoire.
    if longueur_i32 < 0 {
        return Err(FixtureError::LongueurInvalide);
    }
    let longueur = longueur_i32 as usize;
    if longueur > SORTIE_PLAFOND {
        return Err(FixtureError::SortieTropGrande {
            longueur,
            plafond: SORTIE_PLAFOND,
        });
    }
    // 2) Bornes de la page bornée (défense en profondeur ; read échouerait sinon).
    if SORTIE_OFFSET + longueur > LIMITE_MEMOIRE_OCTETS {
        return Err(FixtureError::SortieTropGrande {
            longueur,
            plafond: SORTIE_PLAFOND,
        });
    }
    // 3) Lecture bornée puis étiquette du schéma fermé (deux octets d'exemple).
    let mut octets = vec![0u8; longueur];
    memory
        .read(store, SORTIE_OFFSET, &mut octets)
        .expect("lecture sortie bornée: bug fixture");
    if octets.len() < 2 || octets[0] != SCHEMA_EXEMPLE[0] || octets[1] != SCHEMA_EXEMPLE[1] {
        return Err(FixtureError::SortieMalFormee);
    }
    // 4) Oracle indépendant.
    if octets != oracle_sortie() {
        return Err(FixtureError::OracleDivergent);
    }
    Ok(octets)
}

/// Chemin « candidat » : toute branche de rejet renvoie Err et ne publie AUCUN
/// octet ; seul Ok publie un candidat entièrement validé par Rust.
pub fn publier_candidat_nominal() -> Result<Vec<u8>, FixtureError> {
    debug_assert_eq!(
        SCHEMA_EXEMPLE.len(),
        ENTREE_LONGUEUR,
        "contrat fermé : deux octets d'exemple"
    );
    // Engine + Store neufs à chaque tentative (réproductibilité, isolation fuel/epoch).
    let engine = new_engine();
    let module =
        compiler_temoin(&engine, GUEST_NOMINAL_WAT).expect("WAT nominal embarqué: bug fixture");
    let (mut store, instance) = instancier_temoin(&engine, &module, FUEL_TEMOIN)?;
    let memory = instance
        .get_memory(&mut store, "mem")
        .expect("export mémoire 'mem': bug fixture");
    let run = instance
        .get_typed_func::<(), i32>(&mut store, "run")
        .expect("export 'run': bug fixture");
    memory
        .write(&mut store, ENTREE_OFFSET, &SCHEMA_EXEMPLE)
        .expect("écriture entrée bornée: bug fixture");
    let longueur = run
        .call(&mut store, ())
        .expect("appel nominal: aucun trap attendu (bug fixture sinon)");
    valider_sortie(&store, &memory, longueur)
}

// ---------------------------------------------------------------------------
// Témoins demandés (tests nommés). Types d'erreurs distincts :
//   T2 ImportDeclare (pré-instanciation) | T3 rejet limiteur, non-trap |
//   T4 Trap::OutOfFuel | T5 Trap::Interrupt | T6 SortieTropGrande |
//   T7 SortieMalFormee | T8 Trap::UnreachableCodeReached | T1 nominal Ok + oracle.
// ---------------------------------------------------------------------------

#[cfg(test)]
mod temoins {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::thread;
    use wasmtime::Trap;

    /// T1 — nominal : reproductible, Store neuf à chaque tentative, oracle indépendant.
    #[test]
    fn temoin_nominal_reproductible_store_neuf() {
        let premier =
            publier_candidat_nominal().expect("le témoin nominal doit publier un candidat");
        let second = publier_candidat_nominal().expect("la 2e tentative (Store neuf) doit publier");
        assert_eq!(
            premier, second,
            "même entrée fermée => même sortie sur stores neufs"
        );
        assert_eq!(
            premier,
            oracle_sortie(),
            "concordance avec l'oracle Rust indépendant"
        );
        assert!(
            premier.len() <= SORTIE_PLAFOND,
            "longueur sous le plafond témoin"
        );
    }

    /// T2 — import déclaré : rejet AVANT instanciation (aucun Store ni Instance créé :
    /// le rejet précède la création du store dans `instancier_temoin`).
    #[test]
    fn temoin_import_declare_rejete_avant_instanciation() {
        let engine = new_engine();
        let module = compiler_temoin(&engine, GUEST_IMPORT_WAT).expect("WAT import: bug fixture");
        assert_eq!(
            module.imports().len(),
            1,
            "le témoin déclare exactement un import"
        );
        let verdict = instancier_temoin(&engine, &module, FUEL_TEMOIN);
        assert!(
            matches!(verdict, Err(FixtureError::ImportDeclare)),
            "rejet attendu : ImportDeclare"
        );
    }

    /// Une fonction de démarrage déclarée est refusée avant sa compilation.
    #[test]
    fn temoin_demarrage_declare_rejete() {
        let engine = new_engine();
        assert!(matches!(
            compiler_temoin(&engine, "(module (func $start) (start $start))"),
            Err(FixtureError::DemarrageDeclare)
        ));
    }

    /// T3 — mémoire initiale hors profil : rejet du limiteur à l'instanciation.
    #[test]
    fn temoin_memoire_initiale_hors_profil() {
        let engine = new_engine();
        let module =
            compiler_temoin(&engine, GUEST_MEMOIRE_2P_WAT).expect("WAT mémoire: bug fixture");
        verifier_module_controle(&module).expect("le témoin mémoire n'a pas d'import: bug fixture");
        let mut store = new_store_limite(&engine);
        store.set_fuel(FUEL_TEMOIN).expect("set_fuel: bug fixture");
        store.set_epoch_deadline(EPOCH_IDLE_TICKS);
        let err = Instance::new(&mut store, &module, &[])
            .expect_err("2 pages > limiteur 1 page : l'instanciation doit échouer");
        // Observable DISTINCT : erreur d'instanciation (rejet du limiteur), PAS un trap.
        let mut permissif = Store::new(&engine, ());
        permissif.set_fuel(FUEL_TEMOIN).expect("fuel témoin");
        permissif.set_epoch_deadline(EPOCH_IDLE_TICKS);
        Instance::new(&mut permissif, &module, &[]).expect("module valide sans limiteur");
        assert!(
            err.downcast_ref::<Trap>().is_none(),
            "le rejet du limiteur ne doit pas être un trap wasm"
        );
    }

    /// T4 — fuel : épuisement sur la boucle synthétique => Trap::OutOfFuel.
    #[test]
    fn temoin_fuel_epuise() {
        let engine = new_engine();
        let module = compiler_temoin(&engine, GUEST_BOUCLE_WAT).expect("WAT boucle: bug fixture");
        let (mut store, instance) = instancier_temoin(&engine, &module, FUEL_TEMOIN)
            .expect("instanciation du témoin: bug fixture");
        let run = instance
            .get_typed_func::<(), i32>(&mut store, "run")
            .expect("export 'run': bug fixture");
        let err = run
            .call(&mut store, ())
            .expect_err("boucle synthétique : épuisement du fuel attendu");
        let trap = err
            .downcast_ref::<Trap>()
            .expect("un trap wasm est attendu");
        assert!(
            matches!(trap, Trap::OutOfFuel),
            "trap attendu OutOfFuel, obtenu: {:?}",
            trap
        );
        assert_eq!(
            store.get_fuel().expect("get_fuel: bug fixture"),
            0,
            "plus aucun fuel résiduel après le trap"
        );
    }

    /// T5 — epoch : signal EXTERNE sans sleep (driver qui incrémente l'epoch du
    /// moteur + yield ; la progression vient du scheduling, pas d'un délai), et
    /// arrêt PROPRE du driver (flag + join) AVANT toute assertion. Même guest que
    /// T4 ; fuel neutre : seul l'epoch arrête le guest.
    #[test]
    fn temoin_epoch_depassee_driver_stop_propre() {
        let engine = new_engine();
        let module = compiler_temoin(&engine, GUEST_BOUCLE_WAT).expect("WAT boucle: bug fixture");
        let (mut store, instance) = instancier_temoin(&engine, &module, FUEL_NEUTRE)
            .expect("instanciation du témoin: bug fixture");
        let run = instance
            .get_typed_func::<(), i32>(&mut store, "run")
            .expect("export 'run': bug fixture");
        store.set_epoch_deadline(1);
        let stop = Arc::new(AtomicBool::new(false));
        let moteur = engine.clone();
        let stop_driver = Arc::clone(&stop);
        let driver = thread::spawn(move || {
            while !stop_driver.load(Ordering::Relaxed) {
                moteur.increment_epoch();
                thread::yield_now();
            }
        });
        let resultat = run.call(&mut store, ());
        // Arrêt propre du driver dans tous les cas, avant les assertions.
        stop.store(true, Ordering::Relaxed);
        driver
            .join()
            .expect("le driver epoch doit s'arrêter proprement");
        let err = resultat.expect_err("la boucle synthétique doit être stoppée par l'epoch");
        let trap = err
            .downcast_ref::<Trap>()
            .expect("un trap wasm est attendu");
        assert!(
            matches!(trap, Trap::Interrupt),
            "trap attendu Interrupt, obtenu: {:?}",
            trap
        );
    }

    /// T6 — sortie trop grande : rejet Rust APRÈS retour, AVANT toute lecture mémoire ;
    /// aucun octet publié.
    #[test]
    fn temoin_sortie_trop_grande_rejetee() {
        let engine = new_engine();
        let module =
            compiler_temoin(&engine, GUEST_SORTIE_LONGUE_WAT).expect("WAT longue: bug fixture");
        let (mut store, instance) = instancier_temoin(&engine, &module, FUEL_TEMOIN)
            .expect("instanciation du témoin: bug fixture");
        let memory = instance
            .get_memory(&mut store, "mem")
            .expect("export 'mem': bug fixture");
        let run = instance
            .get_typed_func::<(), i32>(&mut store, "run")
            .expect("export 'run': bug fixture");
        memory
            .write(&mut store, ENTREE_OFFSET, &SCHEMA_EXEMPLE)
            .expect("écriture entrée: bug fixture");
        let longueur = run
            .call(&mut store, ())
            .expect("le témoin longue retourne normalement (pas de trap)");
        assert_eq!(longueur, 1000, "le guest témoin annonce 1000 octets");
        assert!(
            matches!(
                valider_sortie(&store, &memory, longueur),
                Err(FixtureError::SortieTropGrande { .. })
            ),
            "rejet attendu : SortieTropGrande"
        );
    }

    /// T7 — sortie mal formée : étiquette du schéma fermé absente => rejet Rust.
    #[test]
    fn temoin_sortie_mal_formee_rejetee() {
        let engine = new_engine();
        let module =
            compiler_temoin(&engine, GUEST_SORTIE_FAUSSE_WAT).expect("WAT fausse: bug fixture");
        let (mut store, instance) = instancier_temoin(&engine, &module, FUEL_TEMOIN)
            .expect("instanciation du témoin: bug fixture");
        let memory = instance
            .get_memory(&mut store, "mem")
            .expect("export 'mem': bug fixture");
        let run = instance
            .get_typed_func::<(), i32>(&mut store, "run")
            .expect("export 'run': bug fixture");
        memory
            .write(&mut store, ENTREE_OFFSET, &SCHEMA_EXEMPLE)
            .expect("écriture entrée: bug fixture");
        let longueur = run
            .call(&mut store, ())
            .expect("le témoin fausse retourne normalement (pas de trap)");
        assert_eq!(longueur, 4, "longueur cohérente mais contenu invalide");
        assert!(
            matches!(
                valider_sortie(&store, &memory, longueur),
                Err(FixtureError::SortieMalFormee)
            ),
            "rejet attendu : SortieMalFormee"
        );
    }

    /// T8 — entrée hors schéma fermé : trap du guest (unreachable), assertion de
    /// trap réelle sur la variante exacte.
    #[test]
    fn temoin_entree_mal_formee_trap_unreachable() {
        let engine = new_engine();
        let module = compiler_temoin(&engine, GUEST_NOMINAL_WAT).expect("WAT nominal: bug fixture");
        let (mut store, instance) = instancier_temoin(&engine, &module, FUEL_TEMOIN)
            .expect("instanciation du témoin: bug fixture");
        let memory = instance
            .get_memory(&mut store, "mem")
            .expect("export 'mem': bug fixture");
        let run = instance
            .get_typed_func::<(), i32>(&mut store, "run")
            .expect("export 'run': bug fixture");
        // Entrée qui viole le schéma fermé (≠ [0xD1, 0x1B]).
        memory
            .write(&mut store, ENTREE_OFFSET, &[0x00, 0x42])
            .expect("écriture entrée: bug fixture");
        let err = run
            .call(&mut store, ())
            .expect_err("entrée hors schéma fermé : trap attendu");
        let trap = err
            .downcast_ref::<Trap>()
            .expect("un trap wasm est attendu");
        assert!(
            matches!(trap, Trap::UnreachableCodeReached),
            "trap attendu UnreachableCode, obtenu: {:?}",
            trap
        );
    }
}
