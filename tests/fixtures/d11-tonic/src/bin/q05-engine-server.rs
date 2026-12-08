//! Serveur de raccord lot 46 : transport gRPC/Tonic sur UDS vers le récepteur
//! métier de mission du moteur Rust.
//!
//! FR — Le serveur garde le contrat de transport du serveur D11 (identité noyau
//! SO_PEERCRED exigée, messages bornés, journal JSON sûr) et délègue l'effet au
//! parcours moteur propriétaire du mandat : il prend lui-même le bail natif de
//! mission (`RootStore::claim_mission_supervision`), le renouvelle avant chaque
//! dépôt (`update_mission_supervision`), puis appelle
//! `RootStore::relay_mission_report(bail, agent)`. L'appelant gRPC ne fournit
//! que l'identifiant de l'agent terminé ; le moteur découvre le rapport et
//! revérifie bail, consentement, producteur d'origine, réglages et octets dans
//! la transaction canonique `task.submit`, y compris avant commit. Ce binaire ne
//! prend aucune décision métier et n'écrit jamais SQL directement.
//!
//! EN — Lot 46 bind server: gRPC/Tonic over UDS to the engine's mission
//! business receiver. The transport contract of the D11 server is kept (kernel
//! peer identity required, bounded messages, safe JSON journal); the effect is
//! delegated to the engine path that owns the mandate: the server claims the
//! native mission lease itself, renews it before each submission, then calls
//! `relay_mission_report(lease, agent)`. The gRPC caller supplies only the
//! completed agent ID; the engine discovers the report and rechecks lease,
//! consent, original producer, settings and bytes inside the canonical
//! `task.submit` writer, including before commit. No business decision and no
//! direct SQL write happens here.
//!
//! Variables d'environnement (toutes requises) / environment (all required):
//! - `Q05_SOCKET` : chemin absolu de la socket UDS créée par le serveur ;
//! - `Q05_PEER_UID` / `Q05_PEER_GID` : identité noyau attendue du client ;
//! - `Q05_ENGINE_ROOT` : racine Swarm initialisée (`.swarm/state.db`) ;
//! - `Q05_ENGINE_WORK_ID` : Work de la mission dont le serveur prend le bail.
//!
//! Arrêt : la fermeture de stdin arrête le service, marque le bail arrêté puis
//! ferme bail et racine ; chaque échec de nettoyage est journalisé et rend un
//! code de sortie non nul. Shutdown: closing stdin stops serving, marks the
//! lease stopped, then closes lease and root; every cleanup failure is logged
//! and yields a nonzero exit.
//!
//! Limites : identité de pair = compte local, pas une authentification d'agent ;
//! le témoin `mode = 2` simule la perte de la réponse après un effet enregistré
//! (fixture de qualification, jamais un comportement de production).
//! Limits: peer identity is a local account, not agent authentication; `mode =
//! 2` simulates losing the reply after a recorded effect (qualification
//! fixture only).

#![forbid(unsafe_code)]

use std::{
    env,
    io::{Read as _, Write as _},
    path::Path,
    sync::{Arc, Mutex},
};

use swarm_engine::{MissionLease, MissionReportRelayOutcome, RootStore, RootStoreError};
use tokio::net::UnixListener;
use tokio_stream::wrappers::UnixListenerStream;
use tonic::{
    Request, Response, Status,
    transport::{Server, server::UdsConnectInfo},
};

use swarm_d11_tonic_fixture::wire::{
    ReadRequest, Reply, SubmitRequest,
    fixture_server::{Fixture, FixtureServer},
};

// Profil de transport (invariants de protocole de la fixture, pas une politique
// opérateur) : révision du message, tailles maximales d'un message gRPC, d'un
// identifiant d'agent et du témoin de charge, modes normal et perte simulée.
const PROTOCOL_REVISION: u64 = 1;
const MAX_RPC_MESSAGE: usize = 256;
const MAX_AGENT_ID: usize = 128;
const MAX_PAYLOAD: usize = 8;
const MODE_NORMAL: u32 = 0;
const MODE_LOSE_REPLY: u32 = 2;
// Étiquette d'attribution du bail (jamais une identité).
const LEASE_SOURCE: &str = "q05-engine-server";

// Journal : composant, famille et résultats (ensembles fermés).
const LOG_COMPONENT: &str = "q05-engine-server";
const LOG_FAMILY: &str = "biba-transport";
const RESULT_OK: &str = "ok";
const RESULT_REFUSED: &str = "refused";
const RESULT_FAILED: &str = "failed";

// Codes stables du serveur ; le code moteur d'origine est porté par
// `engine_code`, sans message brut, chemin ni charge utile.
const CODE_READY: &str = "q05-bind-ready";
const CODE_CONFIG_INVALID: &str = "q05-bind-config-invalid";
const CODE_ROOT_REFUSED: &str = "q05-bind-root-refused";
const CODE_LEASE_REFUSED: &str = "q05-bind-lease-refused";
const CODE_PEER_CRED_MISSING: &str = "q05-bind-peer-cred-missing";
const CODE_PEER_MISMATCH: &str = "q05-bind-peer-identity-mismatch";
const CODE_REQUEST_REFUSED: &str = "q05-bind-request-refused";
const CODE_LEASE_RENEW_REFUSED: &str = "q05-bind-lease-renew-refused";
const CODE_SUBMITTED: &str = "q05-bind-submitted";
const CODE_REPLY_DROPPED: &str = "q05-bind-reply-dropped";
const CODE_NOT_APPLICABLE: &str = "q05-bind-not-applicable";
const CODE_WAITING: &str = "q05-bind-waiting";
const CODE_ENGINE_REFUSED: &str = "q05-bind-engine-refused";
const CODE_ENGINE_RECORDED: &str = "q05-bind-engine-recorded-uncertain";
const CODE_READ_DONE: &str = "q05-bind-read";
const CODE_READ_FAILED: &str = "q05-bind-read-failed";
const CODE_READ_WORK_MISMATCH: &str = "q05-bind-read-work-mismatch";
const CODE_SHUTDOWN: &str = "q05-bind-shutdown";
const CODE_SHUTDOWN_FAILED: &str = "q05-bind-shutdown-failed";

/// Horodatage RFC3339 UTC de l'horloge système, via l'aide du moteur.
///
/// Erreur si l'horloge précède l'époque ou sort de la plage représentable ;
/// l'appelant la journalise et refuse, sans valeur de repli.
fn now_utc() -> Result<String, String> {
    let elapsed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|_| "clock-before-epoch".to_string())?;
    let seconds = i64::try_from(elapsed.as_secs()).map_err(|_| "clock-unrepresentable".to_string())?;
    swarm_engine::format_utc_timestamp(seconds, i64::from(elapsed.subsec_nanos()))
        .map_err(|_| "clock-unrepresentable".to_string())
}

/// Échappement JSON défensif d'une valeur de journal.
fn json_escape(value: &str, out: &mut String) {
    out.push('"');
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

/// Émet une ligne JSON sûre sur stdout pour une décision observable.
///
/// Champs : horodatage, niveau, composant, famille, opération, étape,
/// résultat, code stable, puis `engine_code` facultatif (code moteur stable).
/// Un échec d'écriture est signalé sur stderr avec la ligne prévue ; il ne
/// modifie pas l'issue métier déjà déterminée.
fn log(operation: &str, step: &str, result: &str, code: &str, engine_code: Option<&str>) {
    let level = match result {
        RESULT_REFUSED => "warn",
        RESULT_FAILED => "error",
        _ => "info",
    };
    let timestamp = now_utc().unwrap_or_else(|cause| format!("unavailable:{cause}"));
    let mut line = String::from("{");
    let fields = [
        ("timestamp", timestamp.as_str()),
        ("level", level),
        ("component", LOG_COMPONENT),
        ("family", LOG_FAMILY),
        ("operation", operation),
        ("step", step),
        ("result", result),
        ("code", code),
    ];
    for (index, (key, value)) in fields.iter().enumerate() {
        if index > 0 {
            line.push(',');
        }
        json_escape(key, &mut line);
        line.push(':');
        json_escape(value, &mut line);
    }
    if let Some(engine_code) = engine_code {
        line.push_str(",\"engine_code\":");
        json_escape(engine_code, &mut line);
    }
    line.push_str("}\n");
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    if let Err(cause) = out.write_all(line.as_bytes()).and_then(|()| out.flush()) {
        let _ = writeln!(
            std::io::stderr(),
            "q05-engine-server: journal write failed: {cause}; line: {}",
            line.trim_end()
        );
    }
}

/// Racine ouverte, bail possédé par ce processus et Work de la mission
/// configurée (`Q05_ENGINE_WORK_ID`), seule portée servie en lecture.
struct Engine {
    store: RootStore,
    lease: MissionLease,
    work_id: String,
}

/// Service gRPC : moteur sérialisé par un verrou (`None` après l'arrêt) et
/// identité noyau attendue du client.
struct BindService {
    engine: Mutex<Option<Engine>>,
    peer: (u32, u32),
}

/// Vérifie l'identité noyau du pair (uid et gid exacts) avant toute lecture.
///
/// Erreurs : `unauthenticated` sans information UDS, `permission_denied` sans
/// identité noyau ou pour une identité différente ; chaque refus est journalisé.
fn authorize<T>(request: &Request<T>, peer: (u32, u32), operation: &str) -> Result<(), Status> {
    let Some(info) = request.extensions().get::<UdsConnectInfo>() else {
        log(operation, "identity", RESULT_REFUSED, CODE_PEER_CRED_MISSING, None);
        return Err(Status::unauthenticated(CODE_PEER_CRED_MISSING));
    };
    let Some(cred) = info.peer_cred.as_ref() else {
        log(operation, "identity", RESULT_REFUSED, CODE_PEER_CRED_MISSING, None);
        return Err(Status::permission_denied(CODE_PEER_CRED_MISSING));
    };
    if (cred.uid(), cred.gid()) != peer {
        log(operation, "identity", RESULT_REFUSED, CODE_PEER_MISMATCH, None);
        return Err(Status::permission_denied(CODE_PEER_MISMATCH));
    }
    Ok(())
}

/// Valide la forme de l'identifiant d'agent reçu : non vide, borné, ASCII
/// imprimable. Le moteur reste seul juge de son existence et de son mandat.
fn agent_id_valid(value: &str) -> bool {
    !value.is_empty() && value.len() <= MAX_AGENT_ID && value.bytes().all(|b| b.is_ascii_graphic())
}

/// Traduit une erreur moteur en statut gRPC et ligne de journal.
///
/// `WorkRecorded` signifie que le Work a été enregistré avant un échec tardif :
/// issue incertaine (`data_loss`), jamais présentée comme un refus sans effet.
/// Les autres erreurs sont des refus typés (`failed_precondition`) portant le
/// code moteur stable.
fn engine_error(operation: &str, error: &RootStoreError) -> Status {
    let code = error.code();
    if matches!(error, RootStoreError::WorkRecorded { .. }) {
        log(operation, "engine", RESULT_FAILED, CODE_ENGINE_RECORDED, Some(code));
        return Status::data_loss(format!("{CODE_ENGINE_RECORDED}: {code}"));
    }
    log(operation, "engine", RESULT_REFUSED, CODE_ENGINE_REFUSED, Some(code));
    Status::failed_precondition(format!("{CODE_ENGINE_REFUSED}: {code}"))
}

#[tonic::async_trait]
impl Fixture for BindService {
    /// Dépôt au point d'effet par le relais moteur sous le bail du serveur.
    ///
    /// Entrées : `id` = identifiant de l'agent terminé, `revision` = 1,
    /// `payload` ≤ 8 octets (témoin de transport, non transmis au moteur),
    /// `mode` 0 (normal) ou 2 (perte simulée de la réponse après effet).
    /// Sorties : `submitted` (effet enregistré) ou `not-applicable` (aucune
    /// mutation : déjà soumis ou hors relais). Erreurs : identité, requête hors
    /// contrat, renouvellement du bail refusé, attente du rapport
    /// (`unavailable`), refus moteur typé (`failed_precondition`), issue
    /// enregistrée incertaine (`data_loss`). Effet : au plus une transaction
    /// moteur `task.submit` ; aucune nouvelle tentative automatique.
    async fn submit(&self, request: Request<SubmitRequest>) -> Result<Response<Reply>, Status> {
        authorize(&request, self.peer, "submit")?;
        let req = request.into_inner();
        if req.revision != PROTOCOL_REVISION
            || req.payload.len() > MAX_PAYLOAD
            || !matches!(req.mode, MODE_NORMAL | MODE_LOSE_REPLY)
            || !agent_id_valid(&req.id)
        {
            log("submit", "validate", RESULT_REFUSED, CODE_REQUEST_REFUSED, None);
            return Err(Status::invalid_argument(CODE_REQUEST_REFUSED));
        }
        let mut guard = self
            .engine
            .lock()
            .map_err(|_| Status::internal("q05-bind-lock-poisoned"))?;
        let engine = guard.as_mut().ok_or_else(|| Status::unavailable(CODE_SHUTDOWN))?;
        let now = now_utc().map_err(|cause| {
            log("submit", "lease", RESULT_FAILED, CODE_LEASE_RENEW_REFUSED, Some(&cause));
            Status::unavailable(CODE_LEASE_RENEW_REFUSED)
        })?;
        if let Err(error) = engine.store.update_mission_supervision(&engine.lease, &now, false) {
            log("submit", "lease", RESULT_REFUSED, CODE_LEASE_RENEW_REFUSED, Some(error.code()));
            return Err(Status::failed_precondition(format!(
                "{CODE_LEASE_RENEW_REFUSED}: {}",
                error.code()
            )));
        }
        match engine.store.relay_mission_report(&engine.lease, &req.id) {
            Ok(MissionReportRelayOutcome::Submitted { .. }) if req.mode == MODE_LOSE_REPLY => {
                log("submit", "engine", RESULT_OK, CODE_SUBMITTED, None);
                log("submit", "reply", RESULT_FAILED, CODE_REPLY_DROPPED, None);
                Err(Status::unavailable(CODE_REPLY_DROPPED))
            }
            Ok(MissionReportRelayOutcome::Submitted { .. }) => {
                log("submit", "engine", RESULT_OK, CODE_SUBMITTED, None);
                Ok(Response::new(Reply { payload: b"submitted".to_vec() }))
            }
            Ok(MissionReportRelayOutcome::NotApplicable) => {
                log("submit", "engine", RESULT_OK, CODE_NOT_APPLICABLE, None);
                Ok(Response::new(Reply { payload: b"not-applicable".to_vec() }))
            }
            Ok(MissionReportRelayOutcome::Waiting { reason }) => {
                log("submit", "engine", RESULT_REFUSED, CODE_WAITING, Some(reason));
                Err(Status::unavailable(format!("{CODE_WAITING}: {reason}")))
            }
            Err(error) => Err(engine_error("submit", &error)),
        }
    }

    /// Relecture sans mutation du statut de la tâche d'un agent de la mission.
    ///
    /// Entrées : `id` = identifiant d'agent, `revision` = 1. Sortie : statut
    /// enregistré de sa tâche (`submitted`, `blocked`…). Portée : l'agent doit
    /// appartenir au Work de la mission configurée, comme pour le dépôt ; un
    /// agent d'un autre Work est refusé (`permission_denied`,
    /// `q05-bind-read-work-mismatch`) avant toute lecture de ce Work et sans
    /// rien révéler de son statut. Autres erreurs : identité, requête hors
    /// contrat, tâche absente (`not_found`), lecture moteur refusée. Aucun
    /// effet hors journal ; le bail n'est ni vérifié ni renouvelé.
    async fn read(&self, request: Request<ReadRequest>) -> Result<Response<Reply>, Status> {
        authorize(&request, self.peer, "read")?;
        let req = request.into_inner();
        if req.revision != PROTOCOL_REVISION || !agent_id_valid(&req.id) {
            log("read", "validate", RESULT_REFUSED, CODE_REQUEST_REFUSED, None);
            return Err(Status::invalid_argument(CODE_REQUEST_REFUSED));
        }
        let guard = self
            .engine
            .lock()
            .map_err(|_| Status::internal("q05-bind-lock-poisoned"))?;
        let engine = guard.as_ref().ok_or_else(|| Status::unavailable(CODE_SHUTDOWN))?;
        let agent = match engine.store.read_agent(&req.id) {
            Ok(agent) => agent,
            Err(error) => {
                log("read", "engine", RESULT_REFUSED, CODE_READ_FAILED, Some(error.code()));
                return Err(Status::failed_precondition(format!(
                    "{CODE_READ_FAILED}: {}",
                    error.code()
                )));
            }
        };
        if agent.work_id != engine.work_id {
            log("read", "scope", RESULT_REFUSED, CODE_READ_WORK_MISMATCH, None);
            return Err(Status::permission_denied(CODE_READ_WORK_MISMATCH));
        }
        let status = engine.store.read_work(&engine.work_id).map(|work| {
            work
                .tasks
                .iter()
                .flatten()
                .find(|t| t.id == agent.task_id)
                .map(|t| t.status.clone())
        });
        match status {
            Ok(Some(status)) => {
                log("read", "engine", RESULT_OK, CODE_READ_DONE, None);
                Ok(Response::new(Reply { payload: status.into_bytes() }))
            }
            Ok(None) => {
                log("read", "engine", RESULT_REFUSED, CODE_READ_FAILED, Some("task-missing"));
                Err(Status::not_found(CODE_READ_FAILED))
            }
            Err(error) => {
                log("read", "engine", RESULT_REFUSED, CODE_READ_FAILED, Some(error.code()));
                Err(Status::failed_precondition(format!("{CODE_READ_FAILED}: {}", error.code())))
            }
        }
    }
}

/// Lit une variable requise ; refuse une valeur absente ou vide.
fn required(name: &str) -> Result<String, String> {
    match env::var(name) {
        Ok(value) if !value.is_empty() => Ok(value),
        _ => Err(format!("{name} required")),
    }
}

/// Ouvre la racine en écriture et prend le bail de mission du Work.
///
/// Erreurs journalisées : racine refusée (`q05-bind-root-refused`), horloge ou
/// bail refusé (`q05-bind-lease-refused`, code moteur conservé, par exemple
/// `mission-lease-already-held`). Après un refus du bail, la racine est fermée
/// et un échec de fermeture est journalisé séparément.
fn open_engine(root: &str, work: &str) -> Result<Engine, String> {
    let store = RootStore::open(Path::new(root), true).map_err(|error| {
        log("ready", "root", RESULT_FAILED, CODE_ROOT_REFUSED, Some(error.code()));
        format!("{CODE_ROOT_REFUSED}: {}", error.code())
    })?;
    let claimed = now_utc()
        .map_err(|cause| (cause.clone(), cause))
        .and_then(|now| {
            store
                .claim_mission_supervision(work, LEASE_SOURCE, &now)
                .map_err(|error| (error.code().to_string(), error.code().to_string()))
        });
    match claimed {
        Ok(lease) => Ok(Engine { store, lease, work_id: work.to_owned() }),
        Err((engine_code, message)) => {
            log("ready", "lease", RESULT_REFUSED, CODE_LEASE_REFUSED, Some(&engine_code));
            if let Err(close) = store.close() {
                log("ready", "root-close", RESULT_FAILED, CODE_SHUTDOWN_FAILED, Some(close.code()));
            }
            Err(format!("{CODE_LEASE_REFUSED}: {message}"))
        }
    }
}

/// Marque le bail arrêté, puis ferme bail et racine sans masquer d'échec.
/// Retourne le nombre d'échecs de nettoyage, chacun journalisé.
fn close_engine(engine: Engine) -> usize {
    let mut failures = 0;
    let stopped = now_utc().and_then(|now| {
        engine
            .store
            .update_mission_supervision(&engine.lease, &now, true)
            .map_err(|error| error.code().to_string())
    });
    if let Err(code) = stopped {
        failures += 1;
        log("shutdown", "lease-stop", RESULT_FAILED, CODE_SHUTDOWN_FAILED, Some(&code));
    }
    if let Err(error) = engine.lease.close() {
        failures += 1;
        log("shutdown", "lease-close", RESULT_FAILED, CODE_SHUTDOWN_FAILED, Some(error.code()));
    }
    if let Err(error) = engine.store.close() {
        failures += 1;
        log("shutdown", "root-close", RESULT_FAILED, CODE_SHUTDOWN_FAILED, Some(error.code()));
    }
    failures
}

/// Lit et valide la configuration d'environnement (voir l'en-tête du module).
fn config() -> Result<(String, (u32, u32), String, String), String> {
    let socket = required("Q05_SOCKET")?;
    if !Path::new(&socket).is_absolute() {
        return Err("Q05_SOCKET must be absolute".into());
    }
    let uid = required("Q05_PEER_UID")?
        .parse::<u32>()
        .map_err(|e| format!("Q05_PEER_UID: {e}"))?;
    let gid = required("Q05_PEER_GID")?
        .parse::<u32>()
        .map_err(|e| format!("Q05_PEER_GID: {e}"))?;
    Ok((socket, (uid, gid), required("Q05_ENGINE_ROOT")?, required("Q05_ENGINE_WORK_ID")?))
}

#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let (socket, peer, root, work) = config().inspect_err(|_| {
        log("ready", "config", RESULT_FAILED, CODE_CONFIG_INVALID, None);
    })?;
    let engine = open_engine(&root, &work)?;
    let listener = match UnixListener::bind(&socket) {
        Ok(listener) => listener,
        Err(cause) => {
            log("ready", "socket", RESULT_FAILED, CODE_CONFIG_INVALID, Some("socket-bind"));
            close_engine(engine);
            return Err(cause.into());
        }
    };
    let service = Arc::new(BindService { engine: Mutex::new(Some(engine)), peer });
    let (stop_tx, stop_rx) = tokio::sync::oneshot::channel::<()>();
    std::thread::spawn(move || {
        // Fin de stdin (EOF ou erreur de lecture) : demande d'arrêt.
        let mut sink = Vec::new();
        let _ = std::io::stdin().read_to_end(&mut sink);
        let _ = stop_tx.send(());
    });
    log("ready", "startup", RESULT_OK, CODE_READY, None);
    let served = Server::builder()
        .add_service(
            FixtureServer::from_arc(service.clone())
                .max_decoding_message_size(MAX_RPC_MESSAGE)
                .max_encoding_message_size(MAX_RPC_MESSAGE),
        )
        .serve_with_incoming_shutdown(UnixListenerStream::new(listener), async {
            let _ = stop_rx.await;
        })
        .await;
    let engine = service
        .engine
        .lock()
        .map_err(|_| "q05-bind-lock-poisoned")?
        .take();
    let mut failures = engine.map_or(0, close_engine);
    if let Err(cause) = std::fs::remove_file(&socket) {
        failures += 1;
        log("shutdown", "socket", RESULT_FAILED, CODE_SHUTDOWN_FAILED, Some(&cause.kind().to_string()));
    }
    served?;
    if failures > 0 {
        return Err(format!("{CODE_SHUTDOWN_FAILED}: {failures} cleanup failures").into());
    }
    log("shutdown", "stop", RESULT_OK, CODE_SHUTDOWN, None);
    Ok(())
}
