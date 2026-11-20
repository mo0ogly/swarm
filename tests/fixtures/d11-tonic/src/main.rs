//! Serveur de fixture gRPC/Tonic sur socket Unix.
//! Le PID attendu vient du harnais propriétaire. Ce contrôle ne qualifie pas
//! une séparation OS entre processus de même UID.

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

#[derive(Clone)]
struct Record {
    id: String,
    payload: Vec<u8>,
}

struct FixtureSvc {
    expected_pid: i32,
    record: Mutex<()>,
}

/// Authentifie le pair : le PID de `UdsConnectInfo.peer_cred` (UCred.pid, Option<i32>)
/// doit égaler le PID parent passé en argv[1] ; tout autre pair est rejeté.
fn authorize<T>(req: &Request<T>, expected_pid: i32) -> Result<(), Status> {
    let info = req
        .extensions()
        .get::<UdsConnectInfo>()
        .cloned()
        .ok_or_else(|| Status::unauthenticated("no uds connect info"))?;
    match info.peer_cred.as_ref().and_then(|c| c.pid()) {
        Some(pid) if pid == expected_pid => Ok(()),
        _ => Err(Status::permission_denied("peer pid mismatch")),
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
                Ok(rec.payload.clone())
            } else {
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
        Ok(rec.payload)
    }
}

#[tonic::async_trait]
impl Fixture for FixtureSvc {
    async fn submit(&self, request: Request<SubmitRequest>) -> Result<Response<Reply>, Status> {
        authorize(&request, self.expected_pid)?;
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
        authorize(&request, self.expected_pid)?;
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
            Some(rec) if rec.id == req.id => Ok(Response::new(Reply {
                payload: rec.payload.clone(),
            })),
            _ => Err(Status::not_found("no committed record")),
        }
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // PID du parent (argv[1]) : unique principal accepté sur la socket.
    let expected_pid: i32 = env::args()
        .nth(1)
        .ok_or("usage: <bin> <parent-pid>")?
        .parse()?;

    let listener = UnixListener::bind(SOCK)?;

    println!("READY");
    std::io::stdout().flush()?;

    // Serveur inerte : aucune connexion sortante, écoute uniquement sur rpc.sock (UDS).
    Server::builder()
        .add_service(
            FixtureServer::new(FixtureSvc {
                expected_pid,
                record: Mutex::new(()),
            })
            .max_decoding_message_size(MAX_RPC_MESSAGE)
            .max_encoding_message_size(MAX_RPC_MESSAGE),
        )
        .serve_with_incoming(UnixListenerStream::new(listener))
        .await?;
    Ok(())
}
