//! Serveur de fixture gRPC/Tonic sur socket Unix.
//! Le PID attendu vient du harnais propriétaire. Ce contrôle ne qualifie pas
//! une séparation OS entre processus de même UID.
//!
//! Mode Q05 (variables d'environnement, employé par le harnais de qualification
//! du lot 46 sur la topologie hôte réelle — deux comptes système) :
//! - `Q05_SOCKET` : chemin absolu de la socket (sinon `rpc.sock` relatif) ;
//!   la socket est créée 0660 via umask du lanceur ;
//! - `Q05_PEER_UID` / `Q05_PEER_GID` : identité de pair attendue. Quand les deux
//!   sont posées, l'autorisation compare l'UID/GID noyau du pair (`SO_PEERCRED`)
//!   au lieu du PID — le client tourne sous un autre compte (swarm-q05-engine),
//!   son PID est inconnu du serveur. Un pair dont la lecture des creds échoue ou
//!   dont l'UID/GID diffère est refusé avant toute lecture/écriture métier.
//! Chaque décision observable (refus pair, dépôt, relecture, reprise) émet une
//! ligne JSON unique sur stdout : journal de qualification lu par le harnais.

#![forbid(unsafe_code)]

use std::{env, fs, fs::File, io::Write, sync::Mutex};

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

// Profil constant : un seul principal (PID parent), une seule ressource, une seule opération.
const SOCK: &str = "rpc.sock";
const RECORD: &str = "record";
const RECORD_TMP: &str = "record.tmp";
const ALLOWED_ID: &str = "one";
const EXPECTED_REVISION: u64 = 1;
const MAX_PAYLOAD: usize = 8;
const MAX_RPC_MESSAGE: usize = 128;

/// Chemin de la socket : override Q05 (absolu) ou chemin relatif du cwd privé.
fn socket_path() -> String {
    env::var("Q05_SOCKET").unwrap_or_else(|_| SOCK.to_string())
}

/// Journal de qualification structuré (règle de journalisation Swarm) : une ligne
/// JSON par décision observable avec horodatage RFC3339, niveau, composant, famille,
/// opération, étape et résultat ; le motif conserve `event`/`detail` pour les lecteurs
/// existants. Jamais de charge utile ni de chemin privé — le contenu utile est
/// l'événement et l'identité noyau déjà fournie par le noyau au récepteur.
fn log_event(event: &str, detail: &str) {
    // Horodatage RFC3339 UTC calculé sans dépendance (jours civils depuis l'époque,
    // algorithme de conversion date durable).
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = secs / 86_400;
    let rem = secs % 86_400;
    let (h, mi, s) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    // Civil-from-days (Howard Hinnant) : y/m/d depuis 1970-01-01.
    let z = days as i64 + 719_468;
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    let timestamp = format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        y, m, d, h, mi, s
    );
    let level = match event {
        "peer_refused" | "refused" => "warn",
        "ready" | "commit" | "replay" | "read" => "info",
        _ => "debug",
    };
    let line = format!(
        "{{\"timestamp\":\"{}\",\"level\":\"{}\",\"component\":\"q05-tonic-server\",\"family\":\"biba-transport\",\"operation\":\"{}\",\"step\":\"{}\",\"result\":\"{}\",\"event\":\"{}\",\"detail\":\"{}\"}}\n",
        timestamp,
        level,
        event,
        "effect-point",
        if level == "warn" { "refused" } else { "ok" },
        event,
        detail
    );
    let _ = std::io::stdout().write_all(line.as_bytes());
    let _ = std::io::stdout().flush();
}

#[derive(Clone)]
struct Record {
    id: String,
    payload: Vec<u8>,
}

struct FixtureSvc {
    expected_pid: i32,
    q05_peer: Option<(u32, u32)>,
    record: Mutex<()>,
}

/// Authentifie le pair selon le mode :
/// - fixture : le PID de `UdsConnectInfo.peer_cred` (UCred.pid, Option<i32>) doit
///   égaler le PID parent passé en argv[1] ;
/// - Q05 : l'UID/GID noyau du pair doivent égaler l'attendu (le noyau fournit
///   l'identité réelle du compte client — swarm-q05-engine 992/987 —, un champ
///   déclaratif client serait falsifiable).
/// Dans les deux modes, l'absence d'extension UDS, une lecture impossible ou un
/// écart refuse avant toute opération métier. Chaque refus est journalisé.
fn authorize<T>(req: &Request<T>, svc: &FixtureSvc) -> Result<(), Status> {
    let info = req
        .extensions()
        .get::<UdsConnectInfo>()
        .cloned()
        .ok_or_else(|| Status::unauthenticated("no uds connect info"))?;
    let cred = info.peer_cred.as_ref().ok_or_else(|| {
        log_event("peer_refused", "no peer cred");
        Status::permission_denied("peer cred unavailable")
    })?;
    if let Some((uid, gid)) = svc.q05_peer {
        match (cred.uid(), cred.gid()) {
            (u, g) if u == uid && g == gid => Ok(()),
            (u, g) => {
                log_event("peer_refused", &format!("uid {u} gid {g} mismatch"));
                Err(Status::permission_denied("peer identity mismatch"))
            }
        }
    } else {
        match cred.pid() {
            Some(pid) if pid == svc.expected_pid => Ok(()),
            other => {
                log_event("peer_refused", &format!("pid {other:?} mismatch"));
                Err(Status::permission_denied("peer pid mismatch"))
            }
        }
    }
}

/// Sérialisation minimale longueur-préfixée : [u32 LE |id|][id][payload].
fn encode(rec: &Record) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 + rec.id.len() + rec.payload.len());
    out.extend_from_slice(&(rec.id.len() as u32).to_le_bytes());
    out.extend_from_slice(rec.id.as_bytes());
    out.extend_from_slice(&rec.payload);
    out
}

/// Décode le seul enregistrement fixture et refuse les octets hors profil.
fn decode(buf: &[u8]) -> Option<Record> {
    let n = u32::from_le_bytes(buf.get(..4)?.try_into().ok()?) as usize;
    let end = 4usize.checked_add(n)?;
    let id = String::from_utf8(buf.get(4..end)?.to_vec()).ok()?;
    let payload = buf.get(end..)?;
    (id == ALLOWED_ID && payload.len() <= MAX_PAYLOAD).then(|| Record {
        id,
        payload: payload.to_vec(),
    })
}

/// Distingue l'absence d'enregistrement d'une erreur de lecture ou d'un fichier invalide.
fn load() -> Result<Option<Record>, Status> {
    match fs::read(RECORD) {
        Ok(bytes) => decode(&bytes)
            .map(Some)
            .ok_or_else(|| Status::data_loss("invalid fixture record")),
        Err(cause) if cause.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(cause) => Err(Status::internal(format!("read fixture record: {cause}"))),
    }
}

/// Écriture durable dans le cwd privé : fichier tmp + fsync, rename atomique, puis fsync du répertoire.
fn persist(rec: &Record) -> std::io::Result<()> {
    fs::write(RECORD_TMP, encode(rec))?;
    File::open(RECORD_TMP)?.sync_all()?;
    fs::rename(RECORD_TMP, RECORD)?;
    File::open(".")?.sync_all()?;
    Ok(())
}

impl FixtureSvc {
    /// Commit idempotent du seul enregistrement autorisé.
    /// Même (id, payload) : relecture pure (aucune écriture) ; même id, payload différent : AlreadyExists.
    /// Synchrone : jamais appelé à travers un await, le guard ne traverse aucun point de suspension.
    fn commit(&self, id: &str, payload: &[u8]) -> Result<Vec<u8>, Status> {
        let _guard = self
            .record
            .lock()
            .map_err(|_| Status::internal("record lock poisoned"))?;
        if let Some(rec) = load()? {
            return if rec.id == id && rec.payload == payload {
                log_event("replay", "identical terms, no write");
                Ok(rec.payload.clone())
            } else {
                log_event("refused", "record exists with a different payload");
                Err(Status::already_exists(
                    "record exists with a different payload",
                ))
            };
        }
        let rec = Record {
            id: id.to_owned(),
            payload: payload.to_vec(),
        };
        persist(&rec).map_err(|e| Status::internal(format!("persist failed: {e}")))?;
        log_event("commit", "durable record written");
        Ok(rec.payload)
    }
}

#[tonic::async_trait]
impl Fixture for FixtureSvc {
    async fn submit(&self, request: Request<SubmitRequest>) -> Result<Response<Reply>, Status> {
        authorize(&request, self)?;
        let req = request.into_inner();
        if req.id != ALLOWED_ID {
            return Err(Status::invalid_argument("id not allowed"));
        }
        if req.revision != EXPECTED_REVISION {
            return Err(Status::out_of_range("revision must be 1"));
        }
        if req.payload.len() > MAX_PAYLOAD {
            return Err(Status::invalid_argument("payload too large"));
        }
        match req.mode {
            // Mode 0 : nominal.
            0 => Ok(Response::new(Reply {
                payload: self.commit(&req.id, &req.payload)?,
            })),
            // Contrôle de fixture : annulation avant tout enregistrement (rien n'est écrit).
            1 => Err(Status::cancelled("fixture: cancelled before commit")),
            // Le témoin coupe le serveur après la synchronisation du résultat
            // et avant l'envoi de la réponse gRPC.
            2 => {
                self.commit(&req.id, &req.payload)?;
                std::process::exit(0)
            }
            _ => Err(Status::invalid_argument("unknown fixture mode")),
        }
    }

    async fn read(&self, request: Request<ReadRequest>) -> Result<Response<Reply>, Status> {
        authorize(&request, self)?;
        let req = request.into_inner();
        if req.id != ALLOWED_ID || req.revision != EXPECTED_REVISION {
            return Err(Status::invalid_argument("id/revision not allowed"));
        }
        // Relecture : ne crée jamais rien.
        let _guard = self
            .record
            .lock()
            .map_err(|_| Status::internal("record lock poisoned"))?;
        match load()? {
            Some(rec) if rec.id == req.id => {
                log_event("read", "committed record replayed, no write");
                Ok(Response::new(Reply {
                    payload: rec.payload.clone(),
                }))
            }
            _ => {
                log_event("refused", "no committed record for read");
                Err(Status::not_found("no committed record"))
            }
        }
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // PID du parent (argv[1]) : principal fixture en mode relatif ; ignoré en mode Q05
    // (l'identité vient alors de l'UID/GID noyau), un 0 factice suffit à l'argument.
    let expected_pid: i32 = env::args()
        .nth(1)
        .ok_or("usage: <bin> <parent-pid>")?
        .parse()?;
    let q05_peer = match (
        env::var("Q05_PEER_UID"),
        env::var("Q05_PEER_GID"),
    ) {
        (Ok(u), Ok(g)) => Some((
            u.parse::<u32>()
                .map_err(|e| format!("Q05_PEER_UID invalid: {e}"))?,
            g.parse::<u32>()
                .map_err(|e| format!("Q05_PEER_GID invalid: {e}"))?,
        )),
        (Err(_), Err(_)) => None,
        _ => return Err("Q05_PEER_UID and Q05_PEER_GID must be set together".into()),
    };
    let path = socket_path();

    // La socket hérite du propriétaire du compte lanceur (swarm-q05-effect) et,
    // via le bit setgid du répertoire Q05, du groupe technique (swarm-q05-engine).
    // L'umask 0117 du lanceur borne les droits effectifs à 0660.
    let listener = UnixListener::bind(&path)?;

    println!("READY");
    std::io::stdout().flush()?;

    // Journal structuré : la socket est effectivement en écoute.
    log_event("ready", &format!("listening on {path}"));

    // Serveur inerte : aucune connexion sortante, écoute uniquement sur sa socket UDS.
    Server::builder()
        .add_service(
            FixtureServer::new(FixtureSvc {
                expected_pid,
                q05_peer,
                record: Mutex::new(()),
            })
            .max_decoding_message_size(MAX_RPC_MESSAGE)
            .max_encoding_message_size(MAX_RPC_MESSAGE),
        )
        .serve_with_incoming(UnixListenerStream::new(listener))
        .await?;
    Ok(())
}
