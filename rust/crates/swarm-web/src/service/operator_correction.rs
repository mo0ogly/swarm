//! Protected operator corrections of one task (CR-T4/CR-T5): the receipt
//! history and the record/withdraw operations on the bound Root.
//!
//! `GET /api/v1/task-corrections?work=W&task=T` returns the task's receipt
//! lines. `POST /api/v1/task-corrections?work=W&action=record|withdraw` runs
//! the engine operation `task.correct` / `task.correct-withdraw` with the body
//! unchanged (replay, revision and register guards stay in the engine), then
//! returns the receipt lines of the request's task. The route adds no policy:
//! a correction grants no right, and its delivery is not proof of application.
use super::{close, root, HttpServiceError as E, NativeHttpService, RouteBody};
use http::{Method, Request};
use swarm_engine::{RootStore, RootStoreError, SystemEnvironment};

/// Exactly the expected query keys, each once, with engine identifiers or the
/// fixed action words; anything else refuses before the Root is opened.
fn query(request: &Request<Vec<u8>>, second: &str) -> Result<(String, String), E> {
    let mut work = None;
    let mut value = None;
    for (key, text) in form_urlencoded::parse(request.uri().query().unwrap_or("").as_bytes()) {
        let slot = if key == "work" { &mut work } else if key == second { &mut value }
            else { return Err(E::Refused("task-correction-query-invalid")); };
        if slot.replace(text.into_owned()).is_some() {
            return Err(E::Refused("task-correction-query-invalid"));
        }
    }
    let (Some(work), Some(value)) = (work, value) else {
        return Err(E::Refused("task-correction-query-invalid"));
    };
    if !swarm_identity_contract::name(work.as_bytes()) {
        return Err(E::Refused("task-correction-query-invalid"));
    }
    let valid = if second == "action" {
        matches!(value.as_str(), "record" | "withdraw")
    } else {
        swarm_identity_contract::name(value.as_bytes())
    };
    if !valid {
        return Err(E::Refused("task-correction-query-invalid"));
    }
    Ok((work, value))
}

/// Encode receipt lines as the route body; `recorded` carries a committed
/// mutation so a later failure still reports it.
fn body(lines: &[swarm_engine::OperatorCorrectionView], recorded: Option<(String, i64)>) -> Result<RouteBody, E> {
    let bytes = serde_json::to_vec(lines).map_err(E::ResponseJson)?;
    Ok(RouteBody { task_review_timing: None, auxiliary_effects: Vec::new(), provider_probe: None,
        preparation_receipt: None, trust_publication: None, observation_causes: Vec::new(),
        bytes, recorded_work: recorded, configuration_recorded: false, recorded_configuration: None })
}

impl NativeHttpService {
    /// Serve the receipt read (GET/HEAD) or one record/withdraw mutation (POST).
    /// Input errors refuse before any Root access. A committed mutation whose
    /// receipt read or output then fails is reported as recorded with its Work
    /// revision, never as a plain failure. No provider is started.
    pub(super) fn task_corrections(&self, request: &Request<Vec<u8>>) -> Result<RouteBody, E> {
        if matches!(*request.method(), Method::GET | Method::HEAD) {
            if !request.body().is_empty() { return Err(E::Refused("task-correction-query-invalid")); }
            let (work, task) = query(request, "task")?;
            let store = RootStore::open(&self.root, false).map_err(|e| root("open", e))?;
            let result = self.check_binding(&store).and_then(|()| {
                let lines = store.operator_corrections(&work, &task).map_err(|e| root("task-correction-read", e))?;
                body(&lines, None)
            });
            return close(result, store.close());
        }
        if request.method() != Method::POST {
            return Err(E::Method("GET, HEAD, POST"));
        }
        let (work, action) = query(request, "action")?;
        swarm_engine::check_command_input_size(request.body()).map_err(E::Input)?;
        let withdraw = action == "withdraw";
        let decoded = swarm_engine::decode_task_correction_request(request.body(), withdraw)
            .map_err(|e| root("task-correction-request", RootStoreError::Launch(Box::new(e))))?;
        let kind = if withdraw { "task.correct-withdraw" } else { "task.correct" };
        let mut store = RootStore::open(&self.root, true).map_err(|e| root("open", e))?;
        let mut recorded = None;
        let result = (|| {
            self.check_binding(&store)?;
            let outcome = store.execute_external(&work, kind, request.body(), &mut SystemEnvironment)
                .map_err(|e| root("task-correction-mutate", e))?;
            recorded = Some((outcome.result.work.id.clone(), outcome.result.work.revision));
            let lines = store.operator_corrections(&work, &decoded.task_id)
                .map_err(|e| root("task-correction-read", e))?;
            body(&lines, recorded.clone())
        })();
        match (close(result, store.close()), recorded) {
            (Err(primary), Some((work, revision))) => Err(E::Recorded { primary: Box::new(primary), work, revision }),
            (result, _) => result,
        }
    }
}
