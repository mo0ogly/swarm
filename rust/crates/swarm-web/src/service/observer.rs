//! Explanation of a blockage for the cockpit. Reading calls no AI and changes
//! nothing; `advice` sends one question to an AI on an explicit gesture;
//! `feedback` records a reader's rating and `knowledge` lets an administrator
//! decide which lessons are used and which model answers.
use super::{close, reader_bearer_token, root, Attributed, HttpServiceError as E, NativeHttpService, RouteBody};
use http::{Method, Request, StatusCode};
use sha2::{Digest, Sha256};
use swarm_engine::{RootStore, RootStoreError, SystemEnvironment, WorkEnvironment};
use swarm_observer::{
    advice_request, change_knowledge, dossier, explain_code, knowledge, read_advice, record_feedback, report, scenarios, AdviceRequest, Change,
    FeedbackRequest, Knowledge, ObserverError, ScenarioRegistry, Sheet, Subject,
};

/// What the query asks for; nothing is guessed from a partial query.
#[derive(Debug, PartialEq, Eq)]
enum Ask {
    Code(String),
    Work(String),
    Sheet { work: String, kind: Subject, id: String, english: bool },
}

/// Accept `code`, or `work`, or `work`+`kind`+`subject` with an optional `lang`.
/// Unknown, repeated or incomplete keys refuse before any read.
fn query(raw: Option<&str>) -> Result<Ask, E> {
    let refuse = || E::Refused("observer-query-invalid");
    let (mut code, mut work, mut kind, mut subject, mut lang) = (None, None, None, None, None);
    for (key, value) in form_urlencoded::parse(raw.unwrap_or("").as_bytes()) {
        let slot = match key.as_ref() {
            "code" => &mut code,
            "work" => &mut work,
            "kind" => &mut kind,
            "subject" => &mut subject,
            "lang" => &mut lang,
            _ => return Err(refuse()),
        };
        if value.is_empty() || slot.replace(value.into_owned()).is_some() {
            return Err(refuse());
        }
    }
    let name = |v: &String| swarm_identity_contract::name(v.as_bytes());
    match (code, work, kind.as_deref(), subject, lang.as_deref()) {
        (Some(code), None, None, None, None) if name(&code) => Ok(Ask::Code(code)),
        (None, Some(work), None, None, None) if name(&work) => Ok(Ask::Work(work)),
        (None, Some(work), Some(kind), Some(id), lang) if name(&work) && name(&id) && matches!(lang, None | Some("fr" | "en")) => {
            let kind = match kind {
                "mission" => Subject::Mission,
                "task" => Subject::Task,
                "agent" => Subject::Agent,
                _ => return Err(refuse()),
            };
            Ok(Ask::Sheet { work, kind, id, english: lang == Some("en") })
        }
        _ => Err(refuse()),
    }
}

/// Keep the engine cause of a storage refusal; other refusals have a safe code.
fn refused(cause: ObserverError) -> E {
    match cause {
        ObserverError::Root(e) => root("observer-read", *e),
        ObserverError::Connection(e) => root("observer-connection", *e),
        other => E::Refused(other.code()),
    }
}

/// HTTP status of an expected refusal: a missing right, or a state the reader or
/// an administrator can change. Anything else stays a server failure.
pub(super) fn caller_status(operation: &str, cause: &RootStoreError) -> Option<StatusCode> {
    let RootStoreError::Refused(code) = cause else { return None };
    match *code {
        _ if !operation.starts_with("observer-") => None,
        "blp-preparation-quarantined" | "observer-advice-disabled-by-deployment" => Some(StatusCode::FORBIDDEN),
        reader if reader.starts_with("work-reader-") => Some(StatusCode::FORBIDDEN),
        "preparation-provider-not-configured" | "preparation-provider-unavailable" | "preparation-provider-adapter-unported" | "preparation-root-instance-changed" | "admin-budget-not-configured" | "admin-budget-exhausted"
        | "admin-budget-revision-conflict" | "admin-budget-reservation-conflict" => Some(StatusCode::CONFLICT),
        _ => None,
    }
}

impl NativeHttpService {
    /// GET/HEAD only. `/api/v1/observer` never reads agent logs; the same query
    /// below `/api/v1/logs` does, and the access layer then requires the log
    /// view. The Work reader check runs before any Work content is read.
    ///
    /// Replies: one code explanation, the whole report, or one sheet with its
    /// analysis text. An unknown subject refuses `observer-subject-unknown`.
    /// The Root is opened read-only: no mission, visit, budget or provider call.
    pub(super) fn observer(&self, request: &Request<Vec<u8>>) -> Result<RouteBody, E> {
        if !matches!(*request.method(), Method::GET | Method::HEAD) {
            return Err(E::Method("GET, HEAD"));
        }
        if !request.body().is_empty() {
            return Err(E::Refused("observer-query-invalid"));
        }
        let ask = query(request.uri().query())?;
        let with_logs = request.uri().path() == "/api/v1/logs/observer";
        if let Ask::Code(code) = &ask {
            let explained = explain_code(code).map_err(|e| E::Refused(e.code()))?;
            return serde_json::to_vec(&explained).map(RouteBody::plain).map_err(E::ResponseJson);
        }
        let (Ask::Work(work) | Ask::Sheet { work, .. }) = &ask else { return Err(E::Refused("observer-query-invalid")) };
        let token = reader_bearer_token(request)?;
        let store = RootStore::open(&self.root, false).map_err(|e| root("open", e))?;
        let result = (|| {
            self.check_binding(&store)?;
            store.check_work_reader(work, token.as_deref()).map_err(|e| root("observer-reader", e))?;
            let report = report(&store, work, with_logs).map_err(refused)?;
            let bytes = match &ask {
                Ask::Sheet { kind, id, english, .. } => {
                    let sheet = report.sheets.iter().find(|s| s.subject == *kind && s.id == *id).ok_or(E::Refused("observer-subject-unknown"))?;
                    let text = dossier(&report, sheet, if *english { "en" } else { "fr" });
                    serde_json::to_vec(&serde_json::json!({"schema_version": 1, "work_id": work, "sheet": sheet, "dossier": text}))
                }
                _ => serde_json::to_vec(&report),
            };
            bytes.map(RouteBody::plain).map_err(E::ResponseJson)
        })();
        close(result, store.close())
    }
}

/// One explicit question. An empty `prompt_sha256` asks only for the preview.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Question {
    schema_version: i64,
    /// Chosen by the browser for one gesture: the same value never calls twice.
    event_id: String,
    work: String,
    kind: Subject,
    subject: String,
    language: String,
    question: String,
    provider: String,
    /// Model shown with the preview; empty when asking for the preview.
    model: String,
    prompt_sha256: String,
}
impl Question {
    fn decode(raw: &[u8]) -> Result<Self, E> {
        swarm_engine::check_command_input_size(raw).map_err(E::Input)?;
        let q: Self = serde_json::from_slice(raw).map_err(|_| E::Refused("observer-advice-input-invalid"))?;
        let names = [&q.event_id, &q.work, &q.subject, &q.provider];
        if q.schema_version != 1 || names.iter().any(|v| !swarm_identity_contract::name(v.as_bytes())) || !matches!(q.language.as_str(), "fr" | "en") {
            return Err(E::Refused("observer-advice-input-invalid"));
        }
        Ok(q)
    }
}
/// What remains after admission, once the Root is closed.
struct Admitted {
    connection: swarm_engine::AdviceConnection,
    prompt: AdviceRequest,
    sheet: Sheet,
    registry: Option<ScenarioRegistry>,
}

impl NativeHttpService {
    /// Whether a question may be asked, with the configured connections. The AI
    /// stays off until an operator has set the advice budget in Admin.
    fn advice_availability(&self) -> Result<RouteBody, E> {
        let store = RootStore::open(&self.root, false).map_err(|e| root("open", e))?;
        let result = (|| {
            self.check_binding(&store)?;
            let budget = store.admin_advice_budget().map_err(|e| root("observer-advice-budget", e))?;
            let (providers, reason): (Vec<serde_json::Value>, _) = match store.preparation_call_capabilities() {
                // Command-line adapters carry modes; only API connections answer here.
                Ok(all) => (all.providers.into_iter().filter(|p| p.levels.is_none()).map(|p| serde_json::json!({"name": p.name, "model": p.model})).collect(), None),
                Err(e) => (Vec::new(), Some(e.code())),
            };
            let dedicated = knowledge(&store).map_err(refused)?.model;
            let providers: Vec<serde_json::Value> = match &dedicated {
                // The dedicated model replaces the choice; it never falls back.
                Some(d) => providers.into_iter().filter(|p| p["name"] == d.connection.as_str())
                    .map(|p| serde_json::json!({"name": d.connection, "model": d.model.as_deref().map_or(p["model"].clone(), Into::into)})).collect(),
                None => providers,
            };
            let reason = if dedicated.is_some() && providers.is_empty() { reason.or(Some("observer-dedicated-connection-unavailable")) } else { reason };
            let reason = if !budget.configured { Some("observer-advice-budget-not-configured") }
                else if providers.is_empty() { reason.or(Some("observer-advice-connection-missing")) } else { None };
            serde_json::to_vec(&serde_json::json!({"schema_version": 1, "available": reason.is_none(), "reason": reason, "providers": providers, "dedicated": dedicated.is_some()}))
                .map(RouteBody::plain).map_err(E::ResponseJson)
        })();
        close(result, store.close())
    }

    /// GET says whether the AI is available. POST previews the exact request,
    /// then sends it once when the caller returns its SHA-256.
    ///
    /// Order for a send: reader and quarantine checks, same facts as previewed,
    /// durable budget reservation, Root closed, one call without retry or tool,
    /// answer accepted or refused whole. The reservation is kept on failure: the
    /// provider may have worked. Nothing is stored and no mission changes.
    pub(super) fn observer_advice(&self, request: &Request<Vec<u8>>, peer_closed: &(dyn Fn() -> bool + Sync)) -> Result<RouteBody, E> {
        if request.uri().query().is_some() {
            return Err(E::Refused("observer-query-invalid"));
        }
        if matches!(*request.method(), Method::GET | Method::HEAD) {
            return self.advice_availability();
        }
        if request.method() != Method::POST {
            return Err(E::Method("GET, HEAD, POST"));
        }
        let q = Question::decode(request.body())?;
        let send = !q.prompt_sha256.is_empty();
        let with_logs = request.uri().path().starts_with("/api/v1/logs/");
        let mut store = RootStore::open(&self.root, send).map_err(|e| root("open", e))?;
        let admitted = self.admit_advice(&mut store, &q, send, with_logs);
        let (admitted, estimate) = close(admitted, store.close())?;
        if !send {
            return serde_json::to_vec(&serde_json::json!({"schema_version": 1, "prompt": admitted.prompt.prompt, "prompt_sha256": admitted.prompt.sha256,
                "scenarios_named": admitted.prompt.scenarios_named, "model": admitted.connection.model, "reserved_estimate_micro_usd": estimate}))
                .map(RouteBody::plain).map_err(E::ResponseJson);
        }
        let c = admitted.connection;
        let (reply, receipt) = self.call_text(
            swarm_api_client::Request {
                base_url: c.base_url, key: c.key.clone(), model: c.model.clone(), prompt: admitted.prompt.prompt,
                transport: swarm_api_client::Transport::Json, response_max_bytes: c.response_max_bytes, event_max_bytes: None,
                http1_max_headers: c.http1_max_headers, http2_max_header_bytes: c.http2_max_header_bytes,
            },
            c.timeout_seconds, c.observation_ms, peer_closed,
        );
        let answer = reply.and_then(|text| {
            // A provider could echo the key; such a reply is not shown at all.
            if !c.key.is_empty() && text.contains(&c.key) { return Err("observer-answer-invalid"); }
            read_advice(&text, &admitted.sheet, admitted.registry.as_ref()).map_err(|e| e.code())
        });
        let value = serde_json::json!({"schema_version": 1, "ok": answer.is_ok(), "advice": answer.as_ref().ok(), "error": answer.as_ref().err(),
            "model": c.model, "provider_contact_may_have_occurred": receipt.contact_may_have_occurred});
        let bytes = serde_json::to_vec(&value).map_err(|e| E::ProviderProbe { primary: Box::new(E::Json(e)), receipt: std::sync::Arc::clone(&receipt) })?;
        let mut body = RouteBody::plain(bytes);
        // A refused or missing answer reaches the application journal by its code.
        body.observation_causes.extend(answer.err().map(RootStoreError::Refused));
        body.provider_probe = Some(receipt);
        Ok(body)
    }

    /// Rebuild the facts from the project, never from the browser. Returns the
    /// estimate reserved, or to be reserved, for one call.
    fn admit_advice(&self, store: &mut RootStore, q: &Question, send: bool, with_logs: bool) -> Result<(Admitted, i64), E> {
        self.check_binding(store)?;
        store.check_observer_advice(&q.work).map_err(|e| root("observer-advice", e))?;
        let budget = store.admin_advice_budget().map_err(|e| root("observer-advice-budget", e))?;
        let Some(policy) = &budget.policy else { return Err(E::Refused("observer-advice-budget-not-configured")) };
        let report = report(store, &q.work, with_logs).map_err(refused)?;
        let sheet = report.sheets.iter().find(|s| s.subject == q.kind && s.id == q.subject).ok_or(E::Refused("observer-subject-unknown"))?;
        let registry = scenarios(store).map_err(refused)?.map(|(registry, _)| registry);
        let dedicated = knowledge(store).map_err(refused)?.model;
        if dedicated.as_ref().is_some_and(|d| d.connection != q.provider) {
            return Err(E::Refused("observer-advice-connection-not-dedicated"));
        }
        let mut connection = store.observer_connection(&q.provider).map_err(|e| root("observer-connection", e))?;
        if let Some(model) = dedicated.and_then(|d| d.model) {
            connection.model = model;
        }
        let prompt = advice_request(&report, sheet, registry.as_ref(), &q.question, &q.language, connection.context_max_bytes).map_err(|e| E::Refused(e.code()))?;
        let mut estimate = policy.reserve_per_call_micro_usd.0;
        if send {
            if prompt.sha256 != q.prompt_sha256 || connection.model != q.model {
                return Err(E::Refused("observer-advice-request-changed"));
            }
            let reserved = store.reserve_admin_advice_budget(&swarm_engine::AdminBudgetReservationRequest {
                call_id: q.event_id.clone(),
                request_sha256: format!("{:x}", Sha256::digest(format!("{}\0{}\0{}", prompt.sha256, connection.digest, connection.model))),
                expected_budget_revision: budget.revision,
            }).map_err(|e| root("observer-advice-budget", e))?;
            if reserved.replayed {
                return Err(E::Refused("observer-advice-already-sent"));
            }
            estimate = reserved.reserved_estimate_micro_usd.0;
        }
        let sheet = sheet.clone();
        Ok((Admitted { connection, prompt, sheet, registry }, estimate))
    }
}

impl NativeHttpService {
    /// Signed-in account when the authority relays the request, else the local
    /// operator; with the current time.
    fn observer_author(request: &Request<Vec<u8>>) -> Result<(String, String), E> {
        let failed = |e| root("observer-author", RootStoreError::Runtime(e));
        let mut system = SystemEnvironment;
        let by = match request.extensions().get::<Attributed>() {
            Some(account) => account.subject.clone(),
            None => system.operator().map_err(failed)?,
        };
        Ok((by, system.timestamp().map_err(failed)?))
    }

    /// POST only: record one rating of a sheet or of an answer. The path below
    /// `/api/v1/logs` rates a sheet read with its log. Replies with the entry
    /// identifier; the lesson is used nowhere before an administrator decides.
    pub(super) fn observer_feedback(&self, request: &Request<Vec<u8>>) -> Result<RouteBody, E> {
        if request.method() != Method::POST {
            return Err(E::Method("POST"));
        }
        let rating: FeedbackRequest = decode(request)?;
        let (by, at) = Self::observer_author(request)?;
        let with_logs = request.uri().path().starts_with("/api/v1/logs/");
        let store = RootStore::open(&self.root, true).map_err(|e| root("open", e))?;
        let result = (|| {
            self.check_binding(&store)?;
            let entry = record_feedback(&store, rating, with_logs, &by, &at).map_err(refused)?;
            serde_json::to_vec(&serde_json::json!({"schema_version": 1, "id": entry.id, "status": entry.status, "lesson_proposed": !entry.lesson.is_empty()}))
                .map(RouteBody::plain).map_err(E::ResponseJson)
        })();
        close(result, store.close())
    }

    /// Administrator view (settings right): GET reads ratings, lessons, figures
    /// and connections; POST applies one [`Change`] on the revision it names and
    /// replies with the state read back.
    pub(super) fn observer_knowledge(&self, request: &Request<Vec<u8>>) -> Result<RouteBody, E> {
        let change: Option<Change> = match *request.method() {
            Method::GET | Method::HEAD => None,
            Method::POST => Some(decode(request)?),
            _ => return Err(E::Method("GET, HEAD, POST")),
        };
        if request.uri().query().is_some() {
            return Err(E::Refused("observer-query-invalid"));
        }
        let store = RootStore::open(&self.root, change.is_some()).map_err(|e| root("open", e))?;
        let result = (|| {
            self.check_binding(&store)?;
            if let Some(change) = change {
                let (by, at) = Self::observer_author(request)?;
                change_knowledge(&store, change, &by, &at).map_err(refused)?;
            }
            Self::knowledge_view(&store, &knowledge(&store).map_err(refused)?)
        })();
        close(result, store.close())
    }

    /// Unavailable connections stay a stated reason: the lessons still show.
    fn knowledge_view(store: &RootStore, learned: &Knowledge) -> Result<RouteBody, E> {
        let (connections, reason) = match store.preparation_call_capabilities() {
            Ok(all) => (all.providers.into_iter().filter(|p| p.levels.is_none()).map(|p| serde_json::json!({"name": p.name, "model": p.model})).collect(), None),
            Err(e) => (Vec::new(), Some(e.code())),
        };
        let families = swarm_observer::families().map_err(|e| E::Refused(e.code()))?;
        let titles: std::collections::BTreeMap<_, _> = families.iter().map(|f| (f.id.as_str(), &f.title)).collect();
        serde_json::to_vec(&serde_json::json!({"schema_version": 1, "knowledge": learned, "insights": learned.insights(),
            "connections": connections, "connections_reason": reason, "mechanisms": titles}))
            .map(RouteBody::plain).map_err(E::ResponseJson)
    }
}

/// Bounded, closed JSON body; the refused text is never copied.
fn decode<T: serde::de::DeserializeOwned>(request: &Request<Vec<u8>>) -> Result<T, E> {
    if request.uri().query().is_some() {
        return Err(E::Refused("observer-query-invalid"));
    }
    swarm_engine::check_command_input_size(request.body()).map_err(E::Input)?;
    serde_json::from_slice(request.body()).map_err(|_| E::Refused("observer-input-invalid"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_accepts_three_shapes_and_nothing_else() {
        assert_eq!(query(Some("code=agent-storage-busy")).unwrap(), Ask::Code("agent-storage-busy".into()));
        assert_eq!(query(Some("work=w-1")).unwrap(), Ask::Work("w-1".into()));
        assert_eq!(
            query(Some("work=w-1&kind=task&subject=T1&lang=en")).unwrap(),
            Ask::Sheet { work: "w-1".into(), kind: Subject::Task, id: "T1".into(), english: true }
        );
        for raw in ["", "work=", "work=../w", "work=w&work=w", "work=w&code=c", "work=w&subject=T", "work=w&kind=task",
            "work=w&kind=other&subject=T", "work=w&kind=task&subject=T&lang=de", "work=w&root=x", "code=%0a"] {
            assert!(matches!(query(Some(raw)), Err(E::Refused("observer-query-invalid"))), "{raw}");
        }
    }

    /// Expected refusals are not server failures; unknown ones still are.
    #[test]
    fn expected_refusals_have_a_client_status() {
        let status = |operation, code| caller_status(operation, &RootStoreError::Refused(code));
        assert_eq!(status("observer-connection", "preparation-provider-not-configured"), Some(StatusCode::CONFLICT));
        assert_eq!(status("observer-connection", "preparation-provider-unavailable"), Some(StatusCode::CONFLICT));
        assert_eq!(status("observer-advice-budget", "admin-budget-exhausted"), Some(StatusCode::CONFLICT));
        assert_eq!(status("observer-reader", "work-reader-access-denied"), Some(StatusCode::FORBIDDEN));
        assert_eq!(status("observer-advice", "blp-preparation-quarantined"), Some(StatusCode::FORBIDDEN));
        assert_eq!(status("observer-advice-budget", "admin-budget-history-checksum-invalid"), None);
        assert_eq!(status("preparation-call", "admin-budget-exhausted"), None);
    }

    #[test]
    fn question_is_closed_and_names_are_checked() {
        let good = serde_json::json!({"schema_version": 1, "event_id": "e-1", "work": "w", "kind": "agent", "subject": "a", "language": "fr",
            "question": "", "provider": "api-local", "model": "", "prompt_sha256": ""});
        assert!(Question::decode(good.to_string().as_bytes()).is_ok());
        for (key, value) in [("schema_version", serde_json::json!(2)), ("work", "../w".into()), ("event_id", "".into()), ("kind", "root".into()),
            ("language", "de".into()), ("provider", "a b".into()), ("prompt", "injected".into())] {
            let mut bad = good.clone();
            bad[key] = value;
            assert!(matches!(Question::decode(bad.to_string().as_bytes()), Err(E::Refused("observer-advice-input-invalid"))), "{key}");
        }
    }
}
