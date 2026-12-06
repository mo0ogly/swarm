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
//! Chaque décision observable (refus d'identité, refus de validation,
//! annulation de contrôle, dépôt, relecture pure, relecture) émet une ligne
//! JSON unique sur stdout : journal de qualification lu par le harnais. Ce
//! journal est un témoin local de transport : il n'alimente pas le journal
//! protégé du moteur (les événements `task.submit.*` du moteur restent dans
//! `main.agent_logs` côté moteur). Champs sûrs uniquement — timestamp RFC3339
//! UTC `Z`, niveau, composant, famille, opération, étape, résultat, code
//! stable — ; jamais de chemin de socket, de PID brut hors contrôle
//! d'identité ni de charge utile.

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

// Journal : composant, famille et résultats (ensembles fermés).
const LOG_COMPONENT: &str = "q05-tonic-server";
const LOG_FAMILY: &str = "biba-transport";
const RESULT_OK: &str = "ok";
const RESULT_REFUSED: &str = "refused";
const RESULT_FAILED: &str = "failed";

// Codes stables du journal fixture (ensemble fermé, un code par issue
// observable ; préfixe `q05-fixture-` pour ne pas empiéter sur le vocabulaire
// moteur `task-report-*` / `task.submit.*`).
const CODE_READY: &str = "q05-fixture-ready";
const CODE_PEER_CRED_MISSING: &str = "q05-fixture-peer-cred-missing";
const CODE_PEER_IDENTITY_MISMATCH: &str = "q05-fixture-peer-identity-mismatch";
const CODE_SUBMIT_ID_REFUSED: &str = "q05-fixture-submit-id-refused";
const CODE_SUBMIT_REVISION_REFUSED: &str = "q05-fixture-submit-revision-refused";
const CODE_SUBMIT_PAYLOAD_REFUSED: &str = "q05-fixture-submit-payload-refused";
const CODE_SUBMIT_MODE_REFUSED: &str = "q05-fixture-submit-mode-refused";
const CODE_SUBMIT_CANCELLED: &str = "q05-fixture-submit-cancelled";
const CODE_SUBMIT_REPLAY: &str = "q05-fixture-submit-replay";
const CODE_SUBMIT_CONFLICT: &str = "q05-fixture-submit-conflict";
const CODE_MANDATE_WITNESS_REFUSED: &str = "q05-fixture-mandate-witness-refused";
const CODE_SUBMIT_PERSIST_FAILED: &str = "q05-fixture-submit-persist-failed";
const CODE_SUBMIT_APPLIED: &str = "q05-fixture-submit-applied";
const CODE_RECORD_LOAD_FAILED: &str = "q05-fixture-record-load-failed";
const CODE_RECORD_LOCK_POISONED: &str = "q05-fixture-record-lock-poisoned";
const CODE_READ_ARGS_REFUSED: &str = "q05-fixture-read-args-refused";
const CODE_READ_HIT: &str = "q05-fixture-read-hit";
const CODE_READ_ABSENT: &str = "q05-fixture-read-absent";

/// Chemin de la socket : override Q05 (absolu) ou chemin relatif du cwd privé.
fn socket_path() -> String {
    env::var("Q05_SOCKET").unwrap_or_else(|_| SOCK.to_string())
}

/// Horodatage RFC3339 UTC (suffixe `Z`, précision à la seconde), calculé sans
/// dépendance : secondes depuis l'époque, conversion civil-from-days
/// (Howard Hinnant). Aide unique partagée par tous les sites de journalisation.
///
/// FR — But : produire l'horodatage du journal. Entrées : aucune (horloge
/// système). Sorties : chaîne `AAAA-MM-JJTHH:MM:SSZ`. Erreurs : aucune.
/// Effets de bord : aucun. Limites : une horloge antérieure à l'époque rend
/// l'époque elle-même ; pas de fraction de seconde ; secondes intercalaires
/// non représentées (00-59 seulement).
///
/// EN — Purpose: produce the journal timestamp. Inputs: none (system clock).
/// Output: "YYYY-MM-DDTHH:MM:SSZ". Errors: none. Side effects: none. Limits:
/// a clock earlier than the epoch yields the epoch itself; no sub-second
/// precision; leap seconds not represented (00-59 only).
fn rfc3339_utc_now() -> String {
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
    format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z", y, m, d, h, mi, s)
}

/// Échappement JSON défensif d'une valeur de champ de journal.
///
/// FR — But : garantir qu'aucune valeur ne peut casser la structure de la
/// ligne JSON (guillemets, barres obliques inverses, caractères de contrôle
/// < 0x20). Entrées : `value` (valeur de champ), `out` (ligne en
/// construction). Sorties : valeur échappée, guillemets compris, ajoutée à
/// `out`. Erreurs : aucune. Effets de bord : aucun. Limites : défensif
/// seulement — tous les champs passés à `log_event` proviennent d'ensembles
/// fermés de constantes du module ; les caractères >= 0x20 passent tels
/// quels (UTF-8 valide en JSON).
///
/// EN — Purpose: guarantee no field value can break the JSON line structure
/// (quotes, backslashes, control chars < 0x20). Inputs: `value`, `out`.
/// Output: escaped value (quotes included) appended to `out`. Errors: none.
/// Side effects: none. Limits: defensive only — every field passed to
/// `log_event` comes from closed sets of module constants; chars >= 0x20
/// pass through unchanged (valid UTF-8 in JSON).
fn json_escape(value: &str, out: &mut String) {
    out.push('"');
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

/// Journal de qualification structuré (règle de journalisation Swarm) : une
/// ligne JSON par décision observable sur stdout, sérialisation sûre.
///
/// FR — But : émettre exactement une ligne JSONL par décision observable,
/// champs sûrs uniquement : timestamp (rfc3339_utc_now), level (dérivé du
/// résultat), component, family, operation, step, result, code. Jamais de
/// chemin de socket, de PID brut hors contrôle d'identité, de charge utile
/// ni de texte libre interpolé. Entrées : `operation`
/// (ready|peer_refused|submit|read), `step`
/// (startup|identity|validate|effect-point), `result` (ok|refused|failed),
/// `code` (constante CODE_*) — ensembles fermés. Sorties : aucune.
/// Erreurs : aucune — un échec d'écriture/flush est préservé comme
/// diagnostic stderr et n'altère jamais l'état de mutation rapporté par
/// l'appelant. Effets de bord : écriture + flush stdout (sous verrou, lignes
/// non entrelacées), éventuellement un diagnostic stderr. Limites : témoin
/// local de transport — n'alimente pas le journal protégé du moteur ;
/// l'identité de pair observée n'est pas journalisée (la Status retournée
/// conserve la cause).
///
/// EN — Purpose: emit exactly one JSONL line per observable decision, safe
/// fields only: timestamp (rfc3339_utc_now), level (derived from result),
/// component, family, operation, step, result, code. Never a socket path, a
/// raw PID outside identity control, a payload, or interpolated free text.
/// Inputs: closed-set `operation`/`step`/`result`/`code`. Output: none.
/// Errors: none — a write/flush failure is preserved as a stderr diagnostic
/// and never alters the mutation state reported by the caller. Side
/// effects: stdout write + flush (under lock, no interleaved lines),
/// possibly a stderr diagnostic. Limits: local transport witness — does not
/// feed the engine's protected journal; the observed peer identity is
/// deliberately not journaled (the returned Status preserves the cause).
fn log_event(operation: &str, step: &str, result: &str, code: &str) {
    let level = match result {
        RESULT_REFUSED => "warn",
        RESULT_FAILED => "error",
        _ => "info",
    };
    let mut line = String::with_capacity(192);
    line.push_str("{\"timestamp\":");
    json_escape(&rfc3339_utc_now(), &mut line);
    line.push_str(",\"level\":");
    json_escape(level, &mut line);
    line.push_str(",\"component\":");
    json_escape(LOG_COMPONENT, &mut line);
    line.push_str(",\"family\":");
    json_escape(LOG_FAMILY, &mut line);
    line.push_str(",\"operation\":");
    json_escape(operation, &mut line);
    line.push_str(",\"step\":");
    json_escape(step, &mut line);
    line.push_str(",\"result\":");
    json_escape(result, &mut line);
    line.push_str(",\"code\":");
    json_escape(code, &mut line);
    line.push_str("}\n");
    // Écriture + flush sous le même verrou ; en cas d'échec, la cause est
    // préservée en diagnostic stderr (la ligne prévue ne contient que des
    // champs sûrs) et l'état de mutation rapporté au client est inchangé.
    // L'échec du diagnostic lui-même est ignoré, faute de canal de repli.
    // EN: write + flush under one lock; on failure the cause is preserved as
    // a stderr diagnostic (the intended line carries safe fields only) and
    // the mutation state reported to the client is unchanged. The diagnostic's
    // own failure is ignored, no fallback channel exists.
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    if let Err(cause) = out.write_all(line.as_bytes()).and_then(|()| out.flush()) {
        let _ = std::io::stderr().write_all(
            format!(
                "q05-tonic-server: journal emit failed: {cause}; intended line: {}\n",
                line.trim_end()
            )
            .as_bytes(),
        );
    }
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
/// écart refuse avant toute opération métier. Chaque refus est journalisé avec
/// un code stable (`q05-fixture-peer-cred-missing` ou
/// `q05-fixture-peer-identity-mismatch`) ; l'identité de pair observée
/// (UID/GID/PID) n'est jamais écrite dans le journal — le schéma n'embarque
/// aucune valeur d'identité brute, la Status retournée conserve la cause.
///
/// FR — But : refuser tout pair dont l'identité noyau (Q05) ou le PID (fixture)
/// ne correspond pas, avant toute opération métier. Entrées : requête gRPC
/// générique (extensions `UdsConnectInfo`), état du service (`q05_peer`,
/// `expected_pid`). Sorties : `Ok(())` si l'identité correspond. Erreurs :
/// unauthenticated (extension absente), permission_denied (creds indisponibles
/// ou écart d'identité). Effets de bord : une ligne de journal par refus.
/// Limites : le contrôle PID ne qualifie pas une séparation OS entre processus
/// de même UID ; en Q05, l'identité noyau validée, l'autorité de mandat reste
/// déléguée au moteur (la fixture ne réinvente pas la décision).
///
/// EN — Purpose: refuse any peer whose kernel identity (Q05) or PID (fixture
/// mode) does not match, before any business operation. Inputs: generic gRPC
/// request (`UdsConnectInfo` extensions), service state (`q05_peer`,
/// `expected_pid`). Output: `Ok(())` on identity match. Errors:
/// unauthenticated (missing extension), permission_denied (unavailable creds
/// or identity mismatch). Side effects: one journal line per refusal. Limits:
/// the PID check does not qualify an OS separation between same-UID processes;
/// in Q05 mode, once kernel identity is validated, mandate authority stays
/// delegated to the engine (the fixture never re-invents the decision).
fn authorize<T>(req: &Request<T>, svc: &FixtureSvc) -> Result<(), Status> {
    let info = req
        .extensions()
        .get::<UdsConnectInfo>()
        .cloned()
        .ok_or_else(|| {
            log_event(
                "peer_refused",
                "identity",
                RESULT_REFUSED,
                CODE_PEER_CRED_MISSING,
            );
            Status::unauthenticated("no uds connect info")
        })?;
    let cred = info.peer_cred.as_ref().ok_or_else(|| {
        log_event(
            "peer_refused",
            "identity",
            RESULT_REFUSED,
            CODE_PEER_CRED_MISSING,
        );
        Status::permission_denied("peer cred unavailable")
    })?;
    if let Some((uid, gid)) = svc.q05_peer {
        match (cred.uid(), cred.gid()) {
            (u, g) if u == uid && g == gid => Ok(()),
            (_, _) => {
                // Identité observée volontairement hors journal (champs sûrs).
                // EN: observed identity deliberately kept out of the journal
                // (safe fields only).
                log_event(
                    "peer_refused",
                    "identity",
                    RESULT_REFUSED,
                    CODE_PEER_IDENTITY_MISMATCH,
                );
                Err(Status::permission_denied("peer identity mismatch"))
            }
        }
    } else {
        match cred.pid() {
            Some(pid) if pid == svc.expected_pid => Ok(()),
            _ => {
                log_event(
                    "peer_refused",
                    "identity",
                    RESULT_REFUSED,
                    CODE_PEER_IDENTITY_MISMATCH,
                );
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
    /// Même (id, payload) : relecture pure (aucune écriture) ; même id, payload
    /// différent : AlreadyExists. Synchrone : jamais appelé à travers un await,
    /// le guard ne traverse aucun point de suspension.
    ///
    /// FR — But : appliquer le dépôt au point d'effet. Entrées : id, revision,
    /// payload (déjà validés à l'entrée de `submit`). Sorties : payload de
    /// l'enregistrement. Erreurs : internal (verrou empoisonné, échec de
    /// lecture/écriture), already_exists (conflit de charge utile),
    /// out_of_range (témoin de mandat refusé). Effets de bord : écriture
    /// durable (persist) et une ligne de journal par issue (replay, conflit,
    /// témoin refusé, échecs internes, succès — codes q05-fixture-*).
    /// Limites : le témoin appelé juste avant `persist` simule le mandat par
    /// la constante de révision — la porte métier reste côté moteur.
    ///
    /// EN — Purpose: apply the submit at the point of effect. Inputs: id,
    /// revision, payload (already validated at the `submit` entrance).
    /// Output: the record payload. Errors: internal (poisoned lock, read/write
    /// failure), already_exists (payload conflict), out_of_range (mandate
    /// witness refused). Side effects: durable write (persist) and one
    /// journal line per outcome (replay, conflict, witness refused, internal
    /// failures, success — q05-fixture-* codes). Limits: the witness invoked
    /// right before `persist` simulates the mandate via the revision
    /// constant — the business gate stays engine-side.
    fn commit(&self, id: &str, revision: u64, payload: &[u8]) -> Result<Vec<u8>, Status> {
        let _guard = self
            .record
            .lock()
            .map_err(|_| {
                log_event(
                    "submit",
                    "effect-point",
                    RESULT_FAILED,
                    CODE_RECORD_LOCK_POISONED,
                );
                Status::internal("record lock poisoned")
            })?;
        if let Some(rec) = load().map_err(|status| {
            log_event(
                "submit",
                "effect-point",
                RESULT_FAILED,
                CODE_RECORD_LOAD_FAILED,
            );
            status
        })? {
            return if rec.id == id && rec.payload == payload {
                log_event("submit", "effect-point", RESULT_OK, CODE_SUBMIT_REPLAY);
                Ok(rec.payload.clone())
            } else {
                log_event("submit", "effect-point", RESULT_REFUSED, CODE_SUBMIT_CONFLICT);
                Err(Status::already_exists(
                    "record exists with a different payload",
                ))
            };
        }
        // Témoin de mandat courant au point d'effet, juste avant l'écriture
        // durable (simulation par la constante de révision ; la porte métier
        // du mandat reste côté moteur).
        // EN: current-mandate witness at the effect point, right before the
        // durable write (revision-constant simulation; the business mandate
        // gate stays engine-side).
        mandate_witness(revision)?;
        let rec = Record {
            id: id.to_owned(),
            payload: payload.to_vec(),
        };
        persist(&rec).map_err(|cause| {
            log_event(
                "submit",
                "effect-point",
                RESULT_FAILED,
                CODE_SUBMIT_PERSIST_FAILED,
            );
            Status::internal(format!("persist failed: {cause}"))
        })?;
        log_event("submit", "effect-point", RESULT_OK, CODE_SUBMIT_APPLIED);
        Ok(rec.payload)
    }
}

/// Témoin de mandat courant au point d'effet (simulation fixture).
///
/// FR — But : au point d'effet, juste avant l'écriture durable, revérifier que
/// la révision reçue correspond encore à la constante `EXPECTED_REVISION` de
/// la fixture. C'est un témoin de TRANSPORT simulé par cette constante : ce
/// n'est PAS la porte métier du mandat (opérateur sans mission accepté ;
/// mission / conducteur revalidés par le binding ; origine inconnue refusée —
/// codes `task-report-mandate-*`), qui reste intégralement côté moteur. En
/// mode Q05, la fixture vérifie l'identité noyau puis délègue l'autorité au
/// moteur : elle ne réinvente aucune décision de mandat. Entrées : `revision`
/// (u64 du request). Sorties : `Ok(())`. Erreurs : `Status::out_of_range` si
/// la révision diffère de la constante. Effets de bord : une ligne de journal
/// (result=refused, code=q05-fixture-mandate-witness-refused) en cas de refus.
/// Limites : ne prouve rien sur le mandat réel ; aujourd'hui la validation
/// d'entrée de `submit` garantit déjà l'égalité — le témoin est une défense
/// en profondeur pour tout futur site d'appel de `commit`.
///
/// EN — Purpose: at the point of effect, just before the durable write,
/// re-check that the received revision still matches the fixture's
/// `EXPECTED_REVISION` constant. This is a simulated TRANSPORT witness driven
/// by that constant: it is NOT the business mandate gate (operator without
/// accepted mission; mission/driver revalidated by binding; unknown origin
/// refused — `task-report-mandate-*` codes), which stays entirely
/// engine-side. In Q05 mode the fixture verifies kernel identity then
/// delegates authority to the engine: it never re-invents a mandate decision.
/// Inputs: `revision` (u64 from the request). Output: `Ok(())`. Errors:
/// `Status::out_of_range` when the revision differs from the constant. Side
/// effects: one journal line (result=refused,
/// code=q05-fixture-mandate-witness-refused) on refusal. Limits: proves
/// nothing about the real mandate; the submit entrance validation already
/// enforces equality today — the witness is defence in depth for any future
/// `commit` call site.
fn mandate_witness(revision: u64) -> Result<(), Status> {
    if revision == EXPECTED_REVISION {
        Ok(())
    } else {
        log_event(
            "submit",
            "effect-point",
            RESULT_REFUSED,
            CODE_MANDATE_WITNESS_REFUSED,
        );
        Err(Status::out_of_range("fixture revision witness refused"))
    }
}

#[tonic::async_trait]
impl Fixture for FixtureSvc {
    /// Dépôt au point d'effet après identité et validation de transport.
    ///
    /// FR — But : valider le profil de transport (id, révision simulée du
    /// mandat, taille, mode) puis déléguer l'effet à `commit`. Chaque refus de
    /// validation et chaque issue de `commit` émet une ligne de journal à
    /// champs sûrs avec code stable. Entrées : SubmitRequest {id, revision,
    /// payload, mode}. Sorties : Reply{payload} en mode 0. Erreurs :
    /// invalid_argument (id, taille, mode), out_of_range (révision),
    /// cancelled (contrôle de fixture mode 1), et celles de `commit`. Effets
    /// de bord : journalisation ; mode 1 : rien n'est écrit ; mode 2 : le
    /// processus se coupe après l'enregistrement durable (réponse jamais
    /// envoyée). Limites : la révision est un témoin de transport simulé —
    /// la décision de mandat reste côté moteur.
    ///
    /// EN — Purpose: validate the transport profile (id, simulated mandate
    /// revision, size, mode) then delegate the effect to `commit`. Every
    /// validation refusal and every `commit` outcome emits a safe-fields
    /// journal line with a stable code. Inputs: SubmitRequest {id, revision,
    /// payload, mode}. Output: Reply{payload} in mode 0. Errors:
    /// invalid_argument (id, size, mode), out_of_range (revision), cancelled
    /// (fixture control mode 1), plus `commit`'s errors. Side effects:
    /// journaling; mode 1: nothing is written; mode 2: the process exits
    /// after the durable record (reply never sent). Limits: the revision is
    /// a simulated transport witness — the mandate decision stays
    /// engine-side.
    async fn submit(&self, request: Request<SubmitRequest>) -> Result<Response<Reply>, Status> {
        authorize(&request, self)?;
        let req = request.into_inner();
        if req.id != ALLOWED_ID {
            log_event("submit", "validate", RESULT_REFUSED, CODE_SUBMIT_ID_REFUSED);
            return Err(Status::invalid_argument("id not allowed"));
        }
        if req.revision != EXPECTED_REVISION {
            log_event(
                "submit",
                "validate",
                RESULT_REFUSED,
                CODE_SUBMIT_REVISION_REFUSED,
            );
            return Err(Status::out_of_range("revision must be 1"));
        }
        if req.payload.len() > MAX_PAYLOAD {
            log_event(
                "submit",
                "validate",
                RESULT_REFUSED,
                CODE_SUBMIT_PAYLOAD_REFUSED,
            );
            return Err(Status::invalid_argument("payload too large"));
        }
        match req.mode {
            // Mode 0 : nominal.
            0 => Ok(Response::new(Reply {
                payload: self.commit(&req.id, req.revision, &req.payload)?,
            })),
            // Contrôle de fixture : annulation avant tout enregistrement (rien n'est écrit).
            1 => {
                log_event(
                    "submit",
                    "effect-point",
                    RESULT_REFUSED,
                    CODE_SUBMIT_CANCELLED,
                );
                Err(Status::cancelled("fixture: cancelled before commit"))
            }
            // Le témoin coupe le serveur après la synchronisation du résultat
            // et avant l'envoi de la réponse gRPC.
            2 => {
                self.commit(&req.id, req.revision, &req.payload)?;
                std::process::exit(0)
            }
            _ => {
                log_event(
                    "submit",
                    "validate",
                    RESULT_REFUSED,
                    CODE_SUBMIT_MODE_REFUSED,
                );
                Err(Status::invalid_argument("unknown fixture mode"))
            }
        }
    }

    /// Relecture pure : ne crée jamais rien.
    ///
    /// FR — But : relire l'enregistrement engagé. Chaque issue émet une ligne
    /// de journal à champs sûrs avec code stable (arguments refusés, échec
    /// interne, enregistrement présent, absence). Entrées :
    /// ReadRequest {id, revision}. Sorties : Reply{payload} si présent.
    /// Erreurs : invalid_argument (id/révision hors profil), internal
    /// (verrou/lecture), not_found (aucun enregistrement engagé). Effets de
    /// bord : journalisation uniquement — aucune écriture. Limites : la
    /// révision est un profil de transport, pas la porte métier du mandat.
    ///
    /// EN — Purpose: pure read-back; never creates anything. Every outcome
    /// emits a safe-fields journal line with a stable code (refused args,
    /// internal failure, record present, absence). Inputs: ReadRequest {id,
    /// revision}. Output: Reply{payload} when present. Errors:
    /// invalid_argument (out-of-profile id/revision), internal (lock/read),
    /// not_found (no committed record). Side effects: journaling only — no
    /// write. Limits: the revision is a transport profile, not the business
    /// mandate gate.
    async fn read(&self, request: Request<ReadRequest>) -> Result<Response<Reply>, Status> {
        authorize(&request, self)?;
        let req = request.into_inner();
        if req.id != ALLOWED_ID || req.revision != EXPECTED_REVISION {
            log_event(
                "read",
                "validate",
                RESULT_REFUSED,
                CODE_READ_ARGS_REFUSED,
            );
            return Err(Status::invalid_argument("id/revision not allowed"));
        }
        // Relecture : ne crée jamais rien.
        let _guard = self
            .record
            .lock()
            .map_err(|_| {
                log_event(
                    "read",
                    "effect-point",
                    RESULT_FAILED,
                    CODE_RECORD_LOCK_POISONED,
                );
                Status::internal("record lock poisoned")
            })?;
        match load().map_err(|status| {
            log_event(
                "read",
                "effect-point",
                RESULT_FAILED,
                CODE_RECORD_LOAD_FAILED,
            );
            status
        })? {
            Some(rec) if rec.id == req.id => {
                log_event("read", "effect-point", RESULT_OK, CODE_READ_HIT);
                Ok(Response::new(Reply {
                    payload: rec.payload.clone(),
                }))
            }
            _ => {
                log_event("read", "effect-point", RESULT_REFUSED, CODE_READ_ABSENT);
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

    // Journal structuré : la socket est effectivement en écoute. Le chemin de
    // socket n'est pas journalisé (champ interdit) — le harnais le connaît via
    // Q05_SOCKET ou le cwd privé.
    // EN: structured journal: the socket is actually listening. The socket
    // path is not journaled (forbidden field) — the harness knows it via
    // Q05_SOCKET or the private cwd.
    log_event("ready", "startup", RESULT_OK, CODE_READY);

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
