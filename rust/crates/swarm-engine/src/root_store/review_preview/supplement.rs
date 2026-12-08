//! Writer and reader for supplemental managed review inputs.
//! The Root retains the original binary separately from its citable text.
use super::{inputs, PreparedReview, RootStore, E};
use crate::{
    root_store::{
        native_transaction::{self, Change},
        task_validation,
    },
    AgentLaunchError as A,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::error::Error;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Intent {
    request: Box<serde_json::value::RawValue>,
    sources: Vec<Source>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Source {
    pub(super) name: String,
    pub(super) content: String,
    sha256: String,
    original: Option<Original>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Original {
    name: String,
    sha256: String,
    base64: String,
    comparison_sha256: String,
}

#[derive(Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct Binding {
    work: String,
    task: String,
    attempt: String,
    review: String,
    refused_body_sha256: String,
    candidate: String,
    report_sha256: String,
    controls_sha256: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Supplement {
    schema_version: i64,
    binding: Binding,
    pub(super) sources: Vec<Source>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Reference {
    schema_version: i64,
    body_sha256: String,
    event_id: String,
}

#[derive(Serialize)]
pub struct ReviewSupplementOutcome {
    pub work: crate::Work,
    pub body_sha256: String,
    pub source_count: usize,
}

fn digest(bytes: &[u8]) -> String {
    crate::provider_configuration::configuration_digest(bytes)
}

fn cause(reason: &'static str, error: impl std::error::Error + Send + Sync + 'static) -> E {
    E::Launch(Box::new(A::caused(reason, error)))
}

/// Compute a content-addressed file name and a stable event key. Both are
/// derived from engine observations, never absolute paths from the payload.
fn event(binding: &Binding) -> String {
    format!("review-supplement-{}", digest(binding.review.as_bytes()))
}

fn file(body_sha256: &str) -> String {
    format!("native-review-supplement-{body_sha256}.receipt")
}

impl Supplement {
    /// Rebuild exact coordinates from the verified retry and held control job.
    /// This does not allow the caller to invent a target or supersede a receipt.
    fn binding(
        prepared: &PreparedReview,
        candidate: &task_validation::ReviewCandidate,
    ) -> Result<Binding, E> {
        let retry = prepared
            .recovery
            .as_ref()
            .ok_or(E::Refused("review-supplement-retry-required"))?;
        Ok(Binding {
            work: prepared.work.id.clone(),
            task: prepared.preview.task_id.clone(),
            attempt: retry.previous.attempt.clone(),
            review: retry.previous.id.clone(),
            refused_body_sha256: retry.directive.original_body_sha256.clone(),
            candidate: candidate.candidate().commit.clone(),
            report_sha256: retry.previous.sha256.clone(),
            controls_sha256: retry.validation.receipt_sha256.clone(),
        })
    }

    /// Check complete claimed UTF-8 and binary bytes before writing or quoting.
    /// An external comparison is attributed by digest; this does not parse Word
    /// or certify the transform or its author. Names cannot shadow originals.
    fn validate(&self) -> Result<(), E> {
        if self.schema_version != 1 || self.sources.is_empty() {
            return Err(E::Refused("review-supplement-schema"));
        }
        let mut names = BTreeSet::new();
        for source in &self.sources {
            if !swarm_identity_contract::name(source.name.as_bytes())
                || !names.insert(&source.name)
                || source.content.trim().is_empty()
                || digest(source.content.as_bytes()) != source.sha256
            {
                return Err(E::Refused("review-supplement-source"));
            }
            if let Some(original) = &source.original {
                let bytes = STANDARD
                    .decode(&original.base64)
                    .map_err(|error| cause("review-supplement-binary", error))?;
                if !swarm_identity_contract::name(original.name.as_bytes())
                    || bytes.is_empty()
                    || digest(&bytes) != original.sha256
                    || !valid_sha(&original.comparison_sha256)
                {
                    return Err(E::Refused("review-supplement-original"));
                }
            }
        }
        Ok(())
    }
}

fn valid_sha(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|v| v.is_ascii_digit() || (b'a'..=b'f').contains(&v))
}

/// A comparison is displayed as a reference to independent evidence. Original
/// binary bytes stay in the private frame and never enter the quote catalogue.
pub(super) fn original_provenance(bundle: &Supplement) -> Vec<serde_json::Value> {
    bundle.sources.iter().filter_map(|source| source.original.as_ref().map(|original| {
        serde_json::json!({"projection": format!("supplement/{}", source.name), "projection_sha256":source.sha256,
            "original":original.name,"original_sha256":original.sha256,"comparison_sha256":original.comparison_sha256})
    })).collect()
}

/// Read one exact attached event within the caller's Root snapshot. A missing
/// event preserves historical inspection; malformed or missing original bytes
/// for a recorded event refuse. The frame is anchored to the opened Root.
pub(super) fn read(
    root: &RootStore,
    tx: &rusqlite::Transaction<'_>,
    prepared: &PreparedReview,
    candidate: &task_validation::ReviewCandidate,
) -> Result<Option<Supplement>, E> {
    if candidate.inspection_retry().is_none() {
        return Ok(None);
    }
    let expected = Supplement::binding(prepared, candidate)?;
    let id = event(&expected);
    let row: Option<(String, Vec<u8>)> = crate::agent_launch::query(
        tx,
        "SELECT kind, request FROM events WHERE id=? AND work_id=?",
        rusqlite::params![id, expected.work],
        |rows| {
            rows.next()?
                .map(|row| Ok((row.get(0)?, row.get(1)?)))
                .transpose()
        },
    )
    .map_err(|error| cause("review-supplement-event", error))?;
    let Some((kind, raw)) = row else {
        return Ok(None);
    };
    let reference: Reference = serde_json::from_slice(&raw)
        .map_err(|error| cause("review-supplement-reference", error))?;
    if kind != "task.review-supplement"
        || reference.schema_version != 1
        || reference.event_id.is_empty()
        || !valid_sha(&reference.body_sha256)
    {
        return Err(E::Refused("review-supplement-reference"));
    }
    let raw = root
        .directory
        .read_native_receipt(&file(&reference.body_sha256))
        .map_err(E::Storage)?;
    if digest(&raw) != reference.body_sha256 {
        return Err(E::Refused("review-supplement-digest"));
    }
    let record: Supplement =
        serde_json::from_slice(&raw).map_err(|error| cause("review-supplement-decode", error))?;
    if record.binding != expected {
        return Err(E::Refused("review-supplement-binding"));
    }
    record.validate()?;
    Ok(Some(record))
}

impl RootStore {
    /// Record one immutable supplement on a verified managed retry. The writer
    /// requires the opened writable Root, exact work and settings revisions and
    /// idle review. The same readonly assembler checks limits and originals.
    /// The framed data is durable before its event becomes visible. An error
    /// can leave an unreferenced original, which the reader never falls back to.
    /// Refusals do not spend a review call or change the candidate or verdict.
    pub fn bind_review_supplement(
        &self,
        work: &str,
        raw: &[u8],
    ) -> Result<ReviewSupplementOutcome, E> {
        if !self.writable {
            return Err(E::Refused("root-read-only"));
        }
        if raw.len() > crate::COMMAND_INPUT_MAX_BYTES {
            return Err(E::Refused("review-supplement-command-input-limit"));
        }
        let intent: Intent = serde_json::from_slice(raw)
            .map_err(|error| cause("review-supplement-request", error))?;
        let request = task_validation::decode(intent.request.get().as_bytes())
            .map_err(|error| E::Launch(Box::new(error)))?;
        if request.schema_version != 1 {
            return Err(E::Refused("review-supplement-schema"));
        }
        let (record, settings_revision) = self.with_prepared_review(
            work,
            intent.request.get().as_bytes(),
            true,
            |tx, prepared, candidate| {
                let candidate =
                    candidate.ok_or(E::Refused("review-supplement-managed-required"))?;
                if candidate.inspection_retry().is_none() {
                    return Err(E::Refused("review-supplement-retry-required"));
                }
                let record = Supplement {
                    schema_version: 1,
                    binding: Supplement::binding(&prepared, candidate)?,
                    sources: intent.sources,
                };
                record.validate()?;
                let settings = prepared.settings.revision;
                let reports = super::managed_reports(tx, &prepared.work, candidate)?;
                inputs::assemble_managed_using(
                    &self.root,
                    prepared,
                    candidate,
                    &reports,
                    false,
                    &mut super::reviewer_candidate::diagnostics::Sizes::default(),
                    Some(&record),
                    |prepared, task| {
                            crate::root_store::managed_publication::verify_published_current(
                                self, tx, &prepared.work, task, &prepared.settings)
                    },
                )?;
                Ok((record, settings))
            },
            |value, _| Ok(value),
        )?;
        let data = crate::encode_model(&record).map_err(E::Encode)?;
        let body_sha256 = digest(&data);
        let id = event(&record.binding);
        let name = file(&body_sha256);
        let reference = Reference {
            schema_version: 1,
            body_sha256: body_sha256.clone(),
            event_id: request.event_id,
        };
        let body = crate::encode_model(&reference).map_err(E::Encode)?;
        let mut known = None;
        let result = super::super::material_path::with_material_operation(self, || {
            let value = native_transaction::apply(self, |tx| {
                let mut current = crate::read_recorded_work(tx, work).map_err(E::Work)?;
                let settings = self.read_settings()?;
                if current.revision != request.expected_revision
                    || settings.revision != settings_revision
                {
                    return Err(E::Refused("review-supplement-revision-conflict"));
                }
                let retry = self
                    .managed_review_recovery(tx, &current, &request.task_id, &settings)?
                    .ok_or(E::Refused("review-supplement-retry-required"))?;
                if retry.previous.id != record.binding.review
                    || retry.directive.original_body_sha256 != record.binding.refused_body_sha256
                {
                    return Err(E::Refused("review-supplement-binding"));
                }
                task_validation::require_validation_idle(tx, work, &request.task_id)
                    .map_err(|error| E::Launch(Box::new(error)))?;
                Self::require_idle_task_review(tx, work, &request.task_id)
                    .map_err(|error| E::Launch(Box::new(error)))?;
                let exists: bool = crate::agent_launch::query(
                    tx,
                    "SELECT 1 FROM events WHERE id=?",
                    [id.as_str()],
                    |rows| Ok(rows.next()?.is_some()),
                )
                .map_err(|error| cause("review-supplement-event", error))?;
                if exists {
                    return Err(E::Refused("review-supplement-already-bound"));
                }
                let frame = crate::native_receipt::encode(&data)
                    .map_err(|error| cause("review-supplement-frame", error))?;
                match self.directory.read_native_receipt(&name) {
                    Ok(existing) if existing == data => self
                        .directory
                        .synchronize_existing(&name)
                        .map_err(E::Storage)?,
                    Ok(_) => return Err(E::Refused("review-supplement-digest")),
                    Err(error)
                        if error.operation
                            == crate::local_storage::LocalStorageOperation::OpenFile
                            && error.cleanup.is_none()
                            && error
                                .source()
                                .and_then(|cause| cause.downcast_ref::<rustix::io::Errno>())
                                == Some(&rustix::io::Errno::NOENT) =>
                    {
                        self.directory
                            .publish_new_with_fault(
                                &name,
                                &frame,
                                crate::local_storage::AtomicStorageFault::None,
                            )
                            .map_err(E::Storage)?;
                    }
                    Err(error) => return Err(E::Storage(error)),
                }
                if self
                    .directory
                    .read_native_receipt(&name)
                    .map_err(E::Storage)?
                    != data
                {
                    return Err(E::Refused("review-supplement-digest"));
                }
                current.revision = current
                    .revision
                    .checked_add(1)
                    .ok_or(E::Refused("review-supplement-revision-overflow"))?;
                current.updated = crate::system_timestamp().map_err(E::Runtime)?;
                let staged = crate::stage_recorded_change_with_hook(
                    tx,
                    crate::RecordedChange {
                        work: &current,
                        expected_revision: request.expected_revision,
                        event: &id,
                        kind: "task.review-supplement",
                        request: &body,
                    },
                    |_, _| Ok(()),
                )
                .map_err(|error| cause("review-supplement-stage", error))?;
                if !matches!(staged, crate::RecordedChangeOutcome::Staged) {
                    return Err(E::Refused("review-supplement-stage-conflict"));
                }
                Ok(Change::Mutate(ReviewSupplementOutcome {
                    work: current,
                    body_sha256,
                    source_count: record.sources.len(),
                }))
            })?;
            known = Some((value.work.id.clone(), value.work.revision));
            Ok(value)
        });
        result.map_err(|error| match known {
            Some((work, revision)) => E::WorkRecorded {
                primary: Box::new(error),
                work,
                revision,
            },
            None => error,
        })
    }
}
