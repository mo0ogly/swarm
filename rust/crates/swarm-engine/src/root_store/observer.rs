//! Documents of the observer, kept beside the other project files: imported
//! scenarios, and what readers taught it. The engine stores their bytes and
//! never interprets them: neither can influence a launch, a review or a right.
use super::{absent, finished, RootStore, RootStoreError as E};

const SCENARIOS: &str = "observer-scenarios.json";
const KNOWLEDGE: &str = "observer-knowledge.json";

impl RootStore {
    /// Exact bytes of a document; `None` only when it was never written. Any
    /// other storage failure propagates, never as an absent document. The size
    /// bound is the transport bound applied when writing.
    fn observer_document(&self, name: &str) -> Result<Option<Vec<u8>>, E> {
        match self.directory.regular_identity(name) {
            Ok(_) => self.directory.read_capped(name, Some(crate::COMMAND_INPUT_MAX_BYTES)).map(Some).map_err(E::Storage),
            Err(e) if absent(&e) => Ok(None),
            Err(e) => Err(E::Storage(e)),
        }
    }

    /// Imported scenario document, if any.
    pub fn observer_scenarios(&self) -> Result<Option<Vec<u8>>, E> {
        self.observer_document(SCENARIOS)
    }

    /// Saved observer knowledge (feedback, lessons, dedicated model), if any.
    pub fn observer_knowledge(&self) -> Result<Option<Vec<u8>>, E> {
        self.observer_document(KNOWLEDGE)
    }

    /// Replace the scenario document atomically. The caller has validated it.
    /// Requires a writable Root; a refusal leaves the previous document in
    /// place. No mission, event or setting changes.
    pub fn publish_observer_scenarios(&self, raw: &[u8]) -> Result<(), E> {
        self.replace_observer_document(SCENARIOS, |_| Ok::<_, std::convert::Infallible>((Some(raw.to_vec()), ())))
            .map(|done| done.unwrap_or_else(|never| match never {}))
    }

    /// Read, change and replace the observer knowledge under one lock, so a
    /// concurrent change is never lost: a second writer refuses at once.
    ///
    /// `change` receives the current bytes and returns the next ones, or `None`
    /// to keep them. Its own refusal is the inner error and writes nothing.
    pub fn change_observer_knowledge<T, X>(
        &self, change: impl FnOnce(Option<Vec<u8>>) -> Result<(Option<Vec<u8>>, T), X>,
    ) -> Result<Result<T, X>, E> {
        self.replace_observer_document(KNOWLEDGE, change)
    }

    fn replace_observer_document<T, X>(
        &self, name: &str, change: impl FnOnce(Option<Vec<u8>>) -> Result<(Option<Vec<u8>>, T), X>,
    ) -> Result<Result<T, X>, E> {
        if !self.writable {
            return Err(E::Refused("root-read-only"));
        }
        let lock = self.directory.reserve_observer().map_err(E::Storage)?;
        let result = (|| {
            let (next, value) = match change(self.observer_document(name)?) {
                Ok(done) => done,
                Err(refused) => return Ok(Err(refused)),
            };
            if let Some(raw) = next {
                crate::check_command_input_size(&raw).map_err(E::Input)?;
                self.directory.publish(name, &raw).map_err(E::Storage)?;
            }
            Ok(Ok(value))
        })();
        finished(result, lock.close().map_err(E::Storage))
    }
}

/// One configured API connection with the saved call limits, for a single
/// explicit question. No Debug or Serialize: the key must not reach a log or a
/// reply. Holding it grants no call; the caller reserves the budget first.
pub struct AdviceConnection {
    pub base_url: String,
    pub key: String,
    pub model: String,
    /// Zero means no total limit, as saved.
    pub timeout_seconds: u64,
    pub observation_ms: u64,
    /// Saved limit of one request, in bytes.
    pub context_max_bytes: Option<usize>,
    pub response_max_bytes: Option<usize>,
    pub http1_max_headers: usize,
    pub http2_max_header_bytes: u32,
    /// Changes with the connection or its catalogue.
    pub digest: String,
}

impl RootStore {
    /// Refuse to take content out of a Work that needs an authorized reader: the
    /// observer has no classified transport, and its lessons serve every Work.
    /// The quarantine is read now; a change made after this check is not seen.
    pub fn check_observer_share(&self, work: &str) -> Result<(), E> {
        self.check_work_reader(work, None)?;
        self.with_preparation_egress(|| Ok(()))
    }

    /// Same check for an AI question; the emergency switch of AI preparation
    /// applies as well.
    pub fn check_observer_advice(&self, work: &str) -> Result<(), E> {
        if super::preparation_call::deployment_disabled() {
            return Err(E::Refused("observer-advice-disabled-by-deployment"));
        }
        self.check_observer_share(work)
    }

    /// Sequence of the oldest retained log row of an agent, `None` without any.
    /// It reads that single row, never the mission: a recorded Work can weigh
    /// tens of megabytes. Callers confirm the agent and the reader first.
    pub fn observer_log_start(&self, agent: &str) -> Result<Option<i64>, E> {
        self.db.query_row("SELECT min(seq) FROM main.agent_logs WHERE agent_id=?1", [agent], |row| row.get(0)).map_err(E::Sql)
    }

    /// Whether the mission is paused, and whether automatic progress is
    /// authorized, from the recorded decisions alone. For a mission whose
    /// status the engine cannot compute. Nothing recorded means neither.
    pub fn observer_launch(&self, work: &str) -> Result<(bool, bool), E> {
        let recorded = self.read_mission_controls(work)
            .map_err(|e| E::Mutation(crate::WorkEngineError::Mission(Box::new(e))))?;
        let controls = recorded.controls.as_ref();
        let authorized = recorded.consent.as_ref().is_some_and(|c| c.enabled)
            && controls.is_some_and(|c| c.autonomy == super::MissionAutonomy::Automatic);
        Ok((controls.is_some_and(|c| c.paused), authorized))
    }

    /// Resolve an active API connection by its public name (`api-…`) and the
    /// saved limits of AI calls. Reads only; it contacts nobody. A missing
    /// policy or connection refuses: there is no default provider.
    pub fn observer_connection(&self, provider: &str) -> Result<AdviceConnection, E> {
        let lock = self.directory.reserve(false, false).map_err(E::Storage)?;
        let result = (|| {
            let settings = self.read_settings()?;
            let limits = settings.values.preparation_call_policy().map_err(E::Settings)?;
            let (connection, digest) = self.preparation_api_provider(provider, &settings.values)?;
            Ok(AdviceConnection {
                base_url: connection.base_url,
                key: connection.key,
                model: connection.model,
                timeout_seconds: limits.timeout_seconds,
                observation_ms: limits.observation_ms,
                context_max_bytes: limits.context_max_bytes,
                response_max_bytes: limits.response_max_bytes,
                http1_max_headers: limits.http1_max_headers,
                http2_max_header_bytes: limits.http2_max_header_bytes,
                digest,
            })
        })();
        finished(result, lock.close().map_err(E::Storage))
    }
}
