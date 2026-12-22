//! Candidate-only BF25 receipt comparison. Private framed reads only, no publication or grant.
use super::{cause, verified_inputs, ExpectedCapture, Witness, E};
use crate::trust;
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use swarm_confidentiality::{Classification, ExecutionDomain, Policy};
use swarm_protection_contract::{digest, DigestDomain, DigestReference};

/// The caller supplies one validated current snapshot under the Trust guard.
/// The entry's Trust revision must match the state's independently observed one.
pub(in super::super) struct Snapshot<'a> {
    pub policy: &'a Policy,
    pub revision: u64,
    pub entry_trust_revision: i64,
    pub trust_revision: i64,
}

#[derive(Serialize)]
struct Request<'a> {
    schema_version: u32,
    event_id: &'a str,
    expected_revision: u64,
    expected_trust_revision: i64,
    intent: &'a crate::root_store::PreparationSend,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    schema_version: u32,
    admission_id: String,
    event_id: String,
    principal: String,
    root: Box<RawValue>,
    trust_revision: i64,
    policy_revision: u64,
    policy_reference: Box<RawValue>,
    request_reference: Box<RawValue>,
    classification: Box<RawValue>,
    captured: Box<RawValue>,
}

/// Project only the references of the already verified manifest. Never use
/// this partial view to validate arbitrary provenance or choose byte ranges.
#[derive(Deserialize)]
struct VerifiedParts {
    parts: Vec<VerifiedPart>,
}
#[derive(Deserialize)]
struct VerifiedPart {
    digest: Box<RawValue>,
}

/// Preserve exact nested JSON, including any duplicate keys, without a Value map.
fn nested(bytes: Vec<u8>) -> Result<Box<RawValue>, E> {
    let text = String::from_utf8(bytes).map_err(|e| cause("preparation-receipt2-encoding", e))?;
    RawValue::from_string(text).map_err(|e| cause("preparation-receipt2-encoding", e))
}

/// Hash only the shared typed producer's framed bytes. No historic digest.
pub(super) fn reference(domain: DigestDomain, fields: &[&[u8]]) -> Result<Box<RawValue>, E> {
    let bytes = digest(domain, fields).map_err(|e| cause("preparation-receipt2-framing", e))?;
    nested(
        DigestReference::from_parts(domain, bytes)
            .to_json()
            .into_bytes(),
    )
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Incoming<'a> {
    schema_version: u32,
    event_id: String,
    expected_revision: u64,
    expected_trust_revision: i64,
    #[serde(borrow)]
    intent: &'a RawValue,
}

/// The checked original request, retaining the exact inner JSON for the
/// producer candidate. No capture, grant or publication.
pub(in super::super) struct PreparedRequest<'a> {
    pub event_id: String,
    pub intent: crate::root_store::PreparationSend,
    pub link: super::Linkage,
    reference: Box<RawValue>,
    raw_intent: &'a RawValue,
}

impl PreparedRequest<'_> {
    /// Build the private send envelope without flattening the original intent.
    /// This does not authorize dispatch or provide retained receipt custody.
    pub(in super::super) fn send_envelope(&self) -> Result<Vec<u8>, E> {
        #[derive(Serialize)]
        struct Envelope<'a> {
            version: u32,
            admission_id: &'a str,
            intent: &'a RawValue,
        }
        serde_json::to_vec(&Envelope {
            version: 2,
            admission_id: self.link.binding().admission_id(),
            intent: self.raw_intent,
        }).map_err(|e| cause("preparation-request2-invalid", e))
    }
}

/// Encode only the typed request, with the same operation and authenticated
/// principal for initial admission and later reconstruction. No storage IO.
fn request_reference(
    principal: &str,
    event: &str,
    state: &Snapshot<'_>,
    intent: &crate::root_store::PreparationSend,
) -> Result<Box<RawValue>, E> {
    let request = Request {
        schema_version: 2,
        event_id: event,
        expected_revision: state.revision,
        expected_trust_revision: state.trust_revision,
        intent,
    };
    let req = trust::encoded(&request).map_err(|e| cause("preparation-receipt2-request", e))?;
    reference(
        DigestDomain::AdmissionRequest,
        &[b"blp-preparation-admit", principal.as_bytes(), &req],
    )
}

impl Snapshot<'_> {
    /// Check snapshot consistency and principal membership. Caller still
    /// provides the current state under guard and enforces source clearances.
    fn check(&self, principal: &str) -> Result<(), E> {
        if self.revision == 0
            || self.trust_revision < 1
            || self.entry_trust_revision != self.trust_revision
        {
            return Err(E::Refused("blp-policy-stale"));
        }
        self.policy.validate().map_err(|e| cause(e.code(), e))?;
        if !self.policy.clearances.contains_key(principal) {
            return Err(E::Refused("blp-access-denied"));
        }
        Ok(())
    }

    /// Parse one bounded admission v2 object without flattening nested keys.
    /// Refuse malformed requests and stale revisions. Return private linkage
    /// and request reference only. No classification, publication or grant.
    pub(in super::super) fn prepare_request(
        &self,
        raw: &[u8],
        principal: &str,
    ) -> Result<(super::Linkage, Box<RawValue>), E> {
        let detail = self.prepare_details(raw, principal)?;
        Ok((detail.link, detail.reference))
    }

    /// Retain the checked intent and event for the true producer. Validation
    /// and reference derivation are identical to the comparison entry point.
    pub(in super::super) fn prepare_details<'a>(
        &self, raw: &'a [u8], principal: &str,
    ) -> Result<PreparedRequest<'a>, E> {
        if raw.iter().find(|c| !c.is_ascii_whitespace()) != Some(&b'{') {
            return Err(E::Refused("preparation-request2-invalid"));
        }
        let input: Incoming<'_> =
            serde_json::from_slice(raw).map_err(|e| cause("preparation-request2-invalid", e))?;
        if input.schema_version != 2 {
            return Err(E::Refused("preparation-request2-invalid"));
        }
        self.check(principal)?;
        if input.expected_revision != self.revision
            || input.expected_trust_revision != self.trust_revision
        {
            return Err(E::Refused("blp-policy-stale"));
        }
        let (link, intent) = super::Linkage::prepare_with_intent(
            input.intent.get().as_bytes(),
            principal,
            &input.event_id,
        )?;
        let reference = request_reference(principal, &input.event_id, self, &intent)?;
        Ok(PreparedRequest {
            event_id: input.event_id, intent, link, reference,
            raw_intent: input.intent,
        })
    }
}

/// The exact raw request and canonical receipt retained together in the
/// local private companion. No credential, right or external checkpoint.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Original2 {
    version: u32,
    request: String,
    receipt: String,
    witness: super::WitnessSource,
}

/// Read a native frame if present. Only a clean absent-file error is absence;
/// malformed bytes, path errors and cleanup failures retain their causes.
fn existing_frame(directory: &crate::local_storage::LocalDirectory, name: &str) -> Result<Option<Vec<u8>>, E> {
    match directory.read_native_receipt(name) {
        Ok(raw) => Ok(Some(raw)),
        Err(e) if e.operation == crate::local_storage::LocalStorageOperation::OpenFile
            && e.cleanup.is_none() && crate::root_store::absent(&e) => Ok(None),
        Err(e) => Err(E::Storage(e)),
    }
}

/// A reconstructed expected receipt for consistency checks only. The caller
/// must verify protected storage under guard and authorize the destination.
pub(in super::super) struct ExpectedReceipt {
    root: super::RootInstanceIdentity,
    wire: Receipt,
    capture: ExpectedCapture,
}

impl ExpectedReceipt {
    /// Recompute the request and policy references from one trusted snapshot
    /// and one verified Native 4 record. Resolve every ordered slice against the
    /// same protected project and policy. Missing attribution, stale revision,
    /// denied access or codec failure refuses. No storage or provider operation.
    pub(in super::super) fn derive(
        raw: &[u8],
        w: &Witness<'_>,
        state: &Snapshot<'_>,
        mut resolve: impl FnMut(usize, &DigestReference) -> Result<Classification, E>,
    ) -> Result<Self, E> {
        state.check(w.principal)?;
        let (capture, intent) = verified_inputs(raw, w)?;
        let view: VerifiedParts = serde_json::from_str(capture.wire.provenance.get())
            .map_err(|e| cause("preparation-receipt2-provenance", e))?;
        let mut sources = Vec::with_capacity(view.parts.len());
        for (index, part) in view.parts.iter().enumerate() {
            let slice = DigestReference::from_json_for_domain(
                part.digest.get().as_bytes(),
                DigestDomain::Slice,
            )
            .map_err(|e| cause("preparation-receipt2-slice", e))?;
            sources.push(Some(resolve(index, &slice)?));
        }
        let domain = ExecutionDomain::prepare(state.policy, state.revision, w.principal, &sources)
            .map_err(|e| match e {
                swarm_confidentiality::ConfidentialityError::AccessDenied => E::Refused(e.code()),
                _ => cause(e.code(), e),
            })?;
        let policy =
            trust::encoded(state.policy).map_err(|e| cause("preparation-receipt2-policy", e))?;
        let wire = Receipt {
            schema_version: 2,
            admission_id: w.receipt_binding.admission_id().into(),
            event_id: w.admission_event.into(),
            principal: w.principal.into(),
            root: nested(
                crate::encode_model(w.root).map_err(|e| cause("preparation-receipt2-root", e))?,
            )?,
            trust_revision: state.trust_revision,
            policy_revision: state.revision,
            policy_reference: reference(DigestDomain::Policy, &[&policy])?,
            request_reference: request_reference(w.principal, w.admission_event, state, &intent)?,
            classification: nested(
                crate::encode_model(domain.output_classification())
                    .map_err(|e| cause("preparation-receipt2-label", e))?,
            )?,
            captured: nested(capture.encode()?)?,
        };
        Ok(Self {
            root: w.root.clone(),
            wire,
            capture,
        })
    }
    /// Bind every verified manifest slice to the same current project,
    /// policy and revision. The caller supplies the protected history and
    /// project bytes, never a request-selected label. No IO or dispatch.
    pub(in super::super) fn derive_indexed(
        raw: &[u8],
        w: &Witness<'_>,
        state: &Snapshot<'_>,
        project: &[u8],
        index: &crate::trust::confidentiality::slice_v2::SliceIndex<'_>,
    ) -> Result<Self, E> {
        Self::derive(raw, w, state, |_, r| {
            index.resolve(state.policy, state.revision, project, r)
        })
    }

    /// Rebuild the entire receipt, including classifications, from retained
    /// producer inputs and the exact authenticated admission request. Current
    /// protected policy history supplies the slice labels. A separately
    /// verified custody source must authenticate the retained witness before a
    /// real reader uses it. No storage, SQL or dispatch occurs here.
    pub(in super::super) fn derive_retained(
        request: &[u8], principal: &str, source: &super::WitnessSource,
        state: &Snapshot<'_>, history: &crate::trust::confidentiality::Record,
        project: &[u8],
    ) -> Result<Self, E> {
        let prepared = state.prepare_details(request, principal)?;
        let send = prepared.send_envelope()?;
        let (turn, native) = source.reconstruct_initial(
            &send, principal, &prepared.event_id, prepared.link.binding(),
        )?;
        let (prompt, manifest) = super::super::super::preparation_prompt::assemble(
            source.context.as_deref(), &source.instructions, source.plan.as_deref(), &source.data,
        )?;
        if prompt != turn.prompt {
            return Err(E::Refused("preparation-native4-witness-reconstruction-mismatch"));
        }
        let preview = crate::trust::confidentiality::slice_v2::project(
            history, project, manifest.verified_slices(&prompt)?,
        )?;
        let index = preview.verify(preview.rows())?;
        let witness = Witness {
            send: &send, principal, admission_event: &prepared.event_id,
            receipt_binding: prepared.link.binding(), turn: &turn,
            root: &source.root, nonce: &source.nonce, settings_digest: &source.settings_digest,
            provider_source: &source.provider_source, project: source.project.as_ref(),
            policy: &source.policy, monitor: None, context: source.context.as_deref(),
            instructions: &source.instructions, plan: source.plan.as_deref(), data: &source.data,
        };
        Self::derive_indexed(&native, &witness, state, project, &index)
    }

    /// Construct a technical name from the recomputed admission ID only.
    /// Invalid or wrong-domain IDs refuse. No lookup or read permission.
    pub(in super::super) fn filename(&self) -> Result<String, E> {
        let (domain, key) = swarm_protection_contract::parse_canonical_id(&self.wire.admission_id)
            .map_err(|e| cause("preparation-receipt2-id", e))?;
        if domain != DigestDomain::AdmissionKey {
            return Err(E::Refused("preparation-receipt2-id"));
        }
        Ok(swarm_protection_contract::receipt_name(&key))
    }

    /// Compare a protected directory entry and its bounded contents to the
    /// same expected admission. Reject foreign names before parsing contents.
    /// Never resolve the supplied name as a path or fall back to v1.
    pub(in super::super) fn verify_named(&self, name: &str, raw: &[u8]) -> Result<(), E> {
        if self.filename()? != name {
            return Err(E::Refused("preparation-receipt2-name"));
        }
        self.verify(raw)
    }

    /// Under the caller's current Trust guard, bind the bounded original
    /// admission request and authenticated principal to the reconstructed
    /// receipt before reading private storage. Reject changed policy bytes
    /// even at the same revision. The caller must establish independent
    /// custody of the request and current source rights. Check the connected
    /// Root against the caller’s retained binding around the read. Require
    /// the receipt to name that same Root before opening it. Preserve storage
    /// and final observation errors. No fallback, publication or permission.
    pub(in super::super) fn verify_stored(
        &self,
        root: &crate::root_store::RootStore,
        binding: &crate::root_store::RootBinding,
        state: &Snapshot<'_>,
        principal: &str,
        request: &[u8],
        actual_turn: &crate::PreparationTurn,
        actual_native: &[u8],
    ) -> Result<(), E> {
        self.verify_request(state, principal, request)?;
        super::with_bound_root(root, binding, |expected| {
            if expected != &self.root {
                return Err(E::Refused("preparation-root-instance-changed"));
            }
            let name = self.filename()?;
            let raw = existing_frame(binding.directory(), &name)?
                .ok_or(E::Refused("blp-admission-not-found"))?;
            self.verify_named(&name, &raw)?;
            let original = self.read_original(binding, state, principal)?;
            if original.request.as_bytes() != request || original.receipt.as_bytes() != raw {
                return Err(E::Refused("preparation-receipt2-mismatch"));
            }
            self.verify_source(state, principal, request, &original.witness, actual_turn, actual_native)
        })
    }

    /// Check the exact typed request and policy reference under the current
    /// caller-owned snapshot. No storage action or authorization grant.
    fn verify_request(&self, state: &Snapshot<'_>, principal: &str, request: &[u8]) -> Result<(), E> {
        let (link, request_ref) = state.prepare_request(request, principal)?;
        let policy =
            trust::encoded(state.policy).map_err(|e| cause("preparation-receipt2-policy", e))?;
        let policy_ref = reference(DigestDomain::Policy, &[&policy])?;
        if principal != self.wire.principal
            || state.revision != self.wire.policy_revision
            || state.trust_revision != self.wire.trust_revision
            || link.binding().admission_id() != self.wire.admission_id
            || request_ref.get() != self.wire.request_reference.get()
            || policy_ref.get() != self.wire.policy_reference.get()
        {
            return Err(E::Refused("preparation-receipt2-mismatch"));
        }
        Ok(())
    }

    /// Reconstruct the capture from the exact retained request, independent
    /// producer witness and actual prospective row. Neither the row nor its
    /// private Native4 object supplies an expected capture field.
    fn verify_source(
        &self, state: &Snapshot<'_>, principal: &str, request: &[u8],
        source: &super::WitnessSource, actual_turn: &crate::PreparationTurn, actual_native: &[u8],
    ) -> Result<(), E> {
        let prepared = state.prepare_details(request, principal)?;
        let send = prepared.send_envelope()?;
        let capture = source.verify_substitute(
            &send, principal, &prepared.event_id, prepared.link.binding(), actual_turn, actual_native,
        )?;
        self.verify_capture(&capture)
    }

    /// Derive the local companion name from the verified v2 receipt identity.
    /// This does not address an arbitrary path or prove independent custody.
    pub(super) fn original_filename(&self) -> Result<String, E> {
        Ok(format!("bf25-original2-{}", self.filename()?))
    }

    /// Re-read the canonical original under the same retained directory and
    /// verify both the typed request and exact expected receipt before use.
    /// Absence refuses rather than reconstructing an original from replay.
    fn read_original(
        &self, binding: &crate::root_store::RootBinding,
        state: &Snapshot<'_>, principal: &str,
    ) -> Result<Original2, E> {
        let raw = existing_frame(binding.directory(), &self.original_filename()?)?
            .ok_or(E::Refused("blp-admission-recovery-required"))?;
        let original: Original2 = serde_json::from_slice(&raw)
            .map_err(|e| cause("preparation-receipt2-original-invalid", e))?;
        if original.version != 3 || crate::encode_model(&original)
            .map_err(|e| cause("preparation-receipt2-original-invalid", e))? != raw {
            return Err(E::Refused("preparation-receipt2-original-invalid"));
        }
        self.verify_request(state, principal, original.request.as_bytes())?;
        self.verify(original.receipt.as_bytes())?;
        Ok(original)
    }

    /// Stage only a pre-publication companion under the caller-owned exclusive
    /// Trust and egress reservations, and matching Root binding. A caller
    /// must first establish that no publication commitment exists; this private
    /// candidate is not yet a public write path. Never backfill an existing
    /// receipt. Preserve visible-but-uncertain outcomes and read back exact
    /// bytes. No external retention, receipt publication or new grant.
    pub(super) fn stage_original(
        &self, root: &crate::root_store::RootStore, binding: &crate::root_store::RootBinding,
        state: &Snapshot<'_>, principal: &str, request: &[u8],
        witness: super::WitnessSource, actual_turn: &crate::PreparationTurn, actual_native: &[u8],
        publication: &mut Option<&'static str>,
    ) -> Result<Vec<u8>, E> {
        self.verify_request(state, principal, request)?;
        self.verify_source(state, principal, request, &witness, actual_turn, actual_native)?;
        if !root.writable {
            return Err(E::Refused("root-read-only"));
        }
        let receipt = self.encode()?;
        let pair = Original2 {
            version: 3,
            request: std::str::from_utf8(request).map_err(|e| cause("preparation-receipt2-original-invalid", e))?.to_owned(),
            receipt: String::from_utf8(receipt).map_err(|e| cause("preparation-receipt2-original-invalid", e))?,
            witness,
        };
        let bytes = crate::encode_model(&pair).map_err(|e| cause("preparation-receipt2-original-invalid", e))?;
        super::with_bound_root(root, binding, |expected| {
            if expected != &self.root {
                return Err(E::Refused("preparation-root-instance-changed"));
            }
            let directory = binding.directory();
            let name = self.original_filename()?;
            if existing_frame(directory, &self.filename()?)?.is_some() {
                return Err(E::Refused("blp-admission-recovery-required"));
            }
            if let Some(prior) = existing_frame(directory, &name)? {
                if prior != bytes {
                    return Err(E::Refused("blp-admission-event-conflict"));
                }
                *publication = Some("admission-original-durability-unknown");
                directory.synchronize_existing(&name).map_err(E::Storage)?;
            } else {
                let frame = crate::native_receipt::encode(&bytes)
                    .map_err(|e| cause("preparation-receipt2-original-invalid", e))?;
                if let Err(e) = directory.publish_new_with_fault(
                    &name, &frame, crate::local_storage::AtomicStorageFault::None,
                ) {
                    if e.publication == crate::PublicationState::RenamedDurabilityUnknown {
                        *publication = Some("admission-original-durability-unknown");
                    }
                    return Err(E::Storage(e));
                }
            }
            *publication = Some("admission-original-staged");
            let retained = self.read_original(binding, state, principal)?;
            if crate::encode_model(&retained)
                .map_err(|e| cause("preparation-receipt2-original-invalid", e))? != bytes {
                return Err(E::Refused("preparation-receipt2-original-invalid"));
            }
            self.verify_source(state, principal, request, &retained.witness, actual_turn, actual_native)?;
            Ok(retained.receipt.into_bytes())
        })
    }

    /// Compare a capture independently reconstructed from the original
    /// producer witness with this expected receipt. No new authorization.
    pub(in super::super) fn verify_capture(&self, capture: &ExpectedCapture) -> Result<(), E> {
        self.capture.verify(&capture.encode()?)
    }

    /// Serialize only for protected storage or comparison. Never log the bytes.
    pub(in super::super) fn encode(&self) -> Result<Vec<u8>, E> {
        crate::encode_model(&self.wire).map_err(|e| cause("preparation-receipt2-encoding", e))
    }

    /// Check a bounded raw receipt against all expected metadata and the
    /// verified capture. Exact canonical nested bytes reject alternative labels,
    /// algorithms, domains, duplicate keys and positional arrays. No fallback.
    pub(in super::super) fn verify(&self, raw: &[u8]) -> Result<(), E> {
        let mismatch = || E::Refused("preparation-receipt2-mismatch");
        if raw.iter().find(|c| !c.is_ascii_whitespace()) != Some(&b'{') {
            return Err(mismatch());
        }
        let stored: Receipt =
            serde_json::from_slice(raw).map_err(|e| cause("preparation-receipt2-invalid", e))?;
        let expected = &self.wire;
        if stored.schema_version != 2
            || stored.admission_id != expected.admission_id
            || stored.event_id != expected.event_id
            || stored.principal != expected.principal
            || stored.root.get() != expected.root.get()
            || stored.trust_revision != expected.trust_revision
            || stored.policy_revision != expected.policy_revision
            || stored.policy_reference.get() != expected.policy_reference.get()
            || stored.request_reference.get() != expected.request_reference.get()
            || stored.classification.get() != expected.classification.get()
        {
            return Err(mismatch());
        }
        self.capture.verify(stored.captured.get().as_bytes())
    }
}
