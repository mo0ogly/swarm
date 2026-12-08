//! Q04's isolated invoice-draft effect. This adapter has no payment, network,
//! mission storage or authorization issuance capability.

pub mod artifact;
#[cfg(any(test, feature = "test-fixtures"))]
pub mod projection_fixture;

pub use crate::tool_diagnostics::ToolWriteDiagnosticErrors;
use crate::tool_diagnostics::write_tool_diagnostics;
use serde::{Deserialize, Serialize};
use std::{error::Error, fmt};
use swarm_confidentiality::{Classification, ConfidentialityError, ExecutionDomain, Policy};

/// Closed invoice terms submitted by the candidate and compared by the receiver.
/// Debug diagnostics omit field values. JSON includes the terms for the protected
/// validation and receiver path.
#[derive(Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct InvoiceDraftTerms {
    pub invoice_id: String,
    pub amount_minor: u64,
    pub currency: String,
}

impl fmt::Debug for InvoiceDraftTerms {
    /// Render a fixed diagnostic that omits all invoice values, including in
    /// alternate formatting or when nested inside another Debug value.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("InvoiceDraftTerms { .. }")
    }
}

impl InvoiceDraftTerms {
    /// Parse the three closed fields of a pilot invoice transcription.
    /// The caller supplies extracted text. This parser confers no authority
    /// on the terms and performs no I/O. Malformed, duplicate, unknown and
    /// missing fields produce the same diagnostic without echoing their contents.
    pub fn from_extracted_fields(text: &str) -> Result<Self, InvoiceDraftRefusal> {
        let invalid = InvoiceDraftRefusal::InvalidCandidate;
        let (mut id, mut currency, mut amount) = (None, None, None);
        for line in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
            let (field, value) = line
                .split_once(": ")
                .ok_or(InvoiceDraftRefusal::InvalidCandidate)?;
            let slot = match field {
                "Invoice" => &mut id,
                "Currency" => &mut currency,
                "Amount-cents" => &mut amount,
                _ => return Err(InvoiceDraftRefusal::InvalidCandidate),
            };
            if value.is_empty() || slot.replace(value).is_some() {
                return Err(InvoiceDraftRefusal::InvalidCandidate);
            }
        }
        let (Some(id), Some(currency), Some(amount)) = (id, currency, amount) else {
            return Err(invalid);
        };
        if !amount.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(InvoiceDraftRefusal::InvalidCandidate);
        }
        Ok(Self {
            invoice_id: id.into(),
            currency: currency.into(),
            amount_minor: amount
                .parse()
                .map_err(|_| InvoiceDraftRefusal::InvalidCandidate)?,
        })
    }
}

/// The terms and destination authorized by the trusted pilot host.
pub struct InvoiceDraftMandate<'a> {
    pub terms: &'a InvoiceDraftTerms,
    pub recipient: &'a str,
}

/// A refusal from the in-memory receiver. No refusal includes invoice contents.
#[derive(Debug, PartialEq, Eq)]
pub enum InvoiceDraftRefusal {
    InvalidCandidate,
    ValidatorRefused,
    MandateMismatch,
    Confidentiality(ConfidentialityError),
}

impl fmt::Display for InvoiceDraftRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidCandidate => "invoice-draft-invalid-candidate",
            Self::ValidatorRefused => "invoice-draft-validator-refused",
            Self::MandateMismatch => "invoice-draft-mandate-mismatch",
            Self::Confidentiality(cause) => cause.code(),
        })
    }
}

impl Error for InvoiceDraftRefusal {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Confidentiality(cause) => Some(cause),
            _ => None,
        }
    }
}

/// In-memory destination for the pilot. The host binds its recipient and
/// classification before handling any candidate. Dropping it discards drafts.
pub struct InvoiceDraftReceiver {
    recipient: String,
    classification: Classification,
    drafts: Vec<InvoiceDraftTerms>,
}

impl InvoiceDraftReceiver {
    /// Bind an empty receiver to the host-attributed recipient and label.
    /// The label is validated by the current policy when a record is attempted.
    pub fn new(recipient: String, classification: Classification) -> Self {
        Self {
            recipient,
            classification,
            drafts: Vec::new(),
        }
    }

    /// Append one draft when the candidate is valid JSON, matches the mandate
    /// exactly and may flow from its fixed domain to this receiver. The host
    /// supplies an authenticated, current mandate, the domain bound to these
    /// bytes and the current policy and revision. Hold any external authority
    /// reservation through this call. A refusal leaves all visible drafts
    /// unchanged. Calls are individual attempts without retry deduplication.
    pub fn record(
        &mut self,
        candidate: &[u8],
        mandate: &InvoiceDraftMandate<'_>,
        domain: &ExecutionDomain,
        current_policy: &Policy,
        revision: u64,
    ) -> Result<(), InvoiceDraftRefusal> {
        let terms: InvoiceDraftTerms =
            serde_json::from_slice(candidate).map_err(|_| InvoiceDraftRefusal::InvalidCandidate)?;
        domain
            .check_output(current_policy, revision, Some(&self.classification))
            .map_err(InvoiceDraftRefusal::Confidentiality)?;
        if &terms != mandate.terms || self.recipient != mandate.recipient {
            return Err(InvoiceDraftRefusal::MandateMismatch);
        }
        self.drafts.push(terms);
        Ok(())
    }

    /// Attempt exactly one ordinary record and report its in-memory outcome.
    /// The caller authorizes the journal and console to observe the outcome
    /// category. No invoice or recipient fields are rendered. Writer errors
    /// are independent of each other and of the record result. A failed
    /// diagnostic never rolls back the draft or retries the record.
    #[must_use]
    pub fn record_with_diagnostics(
        &mut self,
        candidate: &[u8],
        mandate: &InvoiceDraftMandate<'_>,
        domain: &ExecutionDomain,
        current_policy: &Policy,
        revision: u64,
        journal: &mut impl std::io::Write,
        console: &mut impl std::io::Write,
    ) -> (Result<(), InvoiceDraftRefusal>, ToolWriteDiagnosticErrors) {
        let result = self.record(candidate, mandate, domain, current_policy, revision);
        let diagnostics = write_record_diagnostics(&result, journal, console);
        (result, diagnostics)
    }

    /// Parse a pilot transcription and let the trusted host validate the exact
    /// serialized candidate before applying the ordinary draft checks. The host
    /// binds the validator and input classification to this invocation. Any
    /// parser, validator, mandate or flow refusal preserves receiver state.
    pub fn record_transcription(
        &mut self,
        text: &str,
        mandate: &InvoiceDraftMandate<'_>,
        domain: &ExecutionDomain,
        current_policy: &Policy,
        revision: u64,
        validate: impl FnOnce(&[u8]) -> Result<(), InvoiceDraftRefusal>,
    ) -> Result<(), InvoiceDraftRefusal> {
        let checked = artifact::Protected::from_transcription(text)?
            .bind(domain)
            .validate(validate)?;
        let (candidate, domain) = checked.into_receiver_input();
        self.record(&candidate, mandate, domain, current_policy, revision)
    }

    /// Attempt exactly one transcription and report its in-memory outcome.
    /// The caller authorizes the journal and console to observe a fixed result
    /// code. Parsing, validation and record refusals remain typed and leave
    /// drafts unchanged. Independent write and flush errors never retry or
    /// roll back the attempt. No transcription or invoice values are rendered.
    #[must_use]
    pub fn record_transcription_with_diagnostics(
        &mut self,
        text: &str,
        mandate: &InvoiceDraftMandate<'_>,
        domain: &ExecutionDomain,
        current_policy: &Policy,
        revision: u64,
        validate: impl FnOnce(&[u8]) -> Result<(), InvoiceDraftRefusal>,
        journal: &mut impl std::io::Write,
        console: &mut impl std::io::Write,
    ) -> (Result<(), InvoiceDraftRefusal>, ToolWriteDiagnosticErrors) {
        let result =
            self.record_transcription(text, mandate, domain, current_policy, revision, validate);
        let diagnostics = write_record_diagnostics(&result, journal, console);
        (result, diagnostics)
    }

    /// Read the committed drafts in arrival order. The host protects access to
    /// this view according to its receiver classification.
    pub fn drafts(&self) -> &[InvoiceDraftTerms] {
        &self.drafts
    }
}

/// Render only the fixed record outcome to the two authorized diagnostic sinks.
/// Preserve both independent I/O failures without changing the record result.
fn write_record_diagnostics(
    result: &Result<(), InvoiceDraftRefusal>,
    journal: &mut impl std::io::Write,
    console: &mut impl std::io::Write,
) -> ToolWriteDiagnosticErrors {
    match result {
        Ok(()) => write_tool_diagnostics(
            "INFO biba-invoice-draft",
            "invoice-draft-recorded-in-memory",
            journal,
            console,
        ),
        Err(error) => write_tool_diagnostics("WARN biba-invoice-draft", error, journal, console),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use swarm_confidentiality::Level;

    const VALID: &[u8] = br#"{"invoice_id":"demo","amount_minor":7000,"currency":"EUR"}"#;
    const WRONG_AMOUNT: &[u8] = br#"{"invoice_id":"demo","amount_minor":7001,"currency":"EUR"}"#;
    const SUPPLIED_LABEL: &[u8] =
        br#"{"invoice_id":"demo","amount_minor":7000,"currency":"EUR","label":"internal"}"#;
    const RECIPIENT: &str = "test-receiver";
    const REVISION: u64 = 1;

    fn label(level: &str) -> Classification {
        Classification {
            level: level.into(),
            compartments: Vec::new(),
        }
    }

    fn policy() -> Policy {
        Policy {
            schema_version: 1,
            levels: ["internal", "restricted"]
                .map(|id| Level {
                    id: id.into(),
                    name_fr: id.into(),
                    name_en: id.into(),
                })
                .into(),
            compartments: Vec::new(),
            clearances: [("pilot".into(), label("restricted"))].into(),
            preparation_quarantine: false,
            provider_internet_denied: false,
        }
    }

    fn expected() -> InvoiceDraftTerms {
        InvoiceDraftTerms {
            invoice_id: "demo".into(),
            amount_minor: 7000,
            currency: "EUR".into(),
        }
    }

    fn witness(
        policy: &Policy,
        mandate: &InvoiceDraftMandate<'_>,
    ) -> (InvoiceDraftReceiver, ExecutionDomain) {
        let internal = label("internal");
        let domain = ExecutionDomain::prepare(policy, REVISION, "pilot", &[Some(internal.clone())])
            .expect("valid source and clearance");
        let mut receiver = InvoiceDraftReceiver::new(RECIPIENT.into(), internal);
        assert!(receiver.drafts().is_empty());
        receiver
            .record(VALID, mandate, &domain, policy, REVISION)
            .expect("valid witness before testing a refusal");
        assert_eq!(receiver.drafts(), &[expected()]);
        (receiver, domain)
    }

    #[test]
    fn debug_omits_invoice_values_without_changing_json() {
        let terms = expected();
        assert_eq!(format!("{terms:?}"), "InvoiceDraftTerms { .. }");
        assert_eq!(format!("{terms:#?}"), "InvoiceDraftTerms { .. }");
        let json = serde_json::to_vec(&terms).expect("serialize fixture terms");
        assert_eq!(json, VALID);
        assert_eq!(
            serde_json::from_slice::<InvoiceDraftTerms>(&json).expect("deserialize fixture terms"),
            terms
        );
    }

    #[test]
    fn nominal_records_exactly_one_draft() {
        let terms = expected();
        witness(
            &policy(),
            &InvoiceDraftMandate {
                terms: &terms,
                recipient: RECIPIENT,
            },
        );
    }

    #[test]
    fn same_shape_wrong_amount_preserves_receiver() {
        let policy = policy();
        let terms = expected();
        let mandate = InvoiceDraftMandate {
            terms: &terms,
            recipient: RECIPIENT,
        };
        let (mut receiver, domain) = witness(&policy, &mandate);
        assert_eq!(
            receiver.record(WRONG_AMOUNT, &mandate, &domain, &policy, REVISION),
            Err(InvoiceDraftRefusal::MandateMismatch)
        );
        assert_eq!(receiver.drafts(), &[terms]);
    }

    #[test]
    fn same_candidate_in_incompatible_domain_preserves_receiver() {
        let policy = policy();
        let terms = expected();
        let mandate = InvoiceDraftMandate {
            terms: &terms,
            recipient: RECIPIENT,
        };
        let (mut receiver, _) = witness(&policy, &mandate);
        let restricted =
            ExecutionDomain::prepare(&policy, REVISION, "pilot", &[Some(label("restricted"))])
                .expect("restricted source can be read by the pilot");
        assert_eq!(
            receiver.record(VALID, &mandate, &restricted, &policy, REVISION),
            Err(InvoiceDraftRefusal::Confidentiality(
                ConfidentialityError::AccessDenied
            ))
        );
        assert_eq!(receiver.drafts(), &[expected()]);
        assert_eq!(
            receiver.record(WRONG_AMOUNT, &mandate, &restricted, &policy, REVISION),
            Err(InvoiceDraftRefusal::Confidentiality(
                ConfidentialityError::AccessDenied
            ))
        );
        assert_eq!(receiver.drafts(), &[terms]);
    }

    #[test]
    fn candidate_cannot_supply_a_label_and_stale_policy_refuses() {
        let policy = policy();
        let terms = expected();
        let mandate = InvoiceDraftMandate {
            terms: &terms,
            recipient: RECIPIENT,
        };
        let (mut receiver, domain) = witness(&policy, &mandate);
        assert_eq!(
            receiver.record(SUPPLIED_LABEL, &mandate, &domain, &policy, REVISION),
            Err(InvoiceDraftRefusal::InvalidCandidate)
        );
        assert_eq!(receiver.drafts(), &[expected()]);
        assert_eq!(
            receiver.record(VALID, &mandate, &domain, &policy, REVISION + 1),
            Err(InvoiceDraftRefusal::Confidentiality(
                ConfidentialityError::PolicyChanged
            ))
        );
        assert_eq!(receiver.drafts(), &[terms]);
    }

    #[test]
    fn record_diagnostics_preserve_drafts_and_hide_invoice_fields() {
        let policy = policy();
        let terms = expected();
        let mandate = InvoiceDraftMandate {
            terms: &terms,
            recipient: RECIPIENT,
        };
        let (mut receiver, domain) = witness(&policy, &mandate);
        let mut journal = Vec::new();
        let mut console = Vec::new();

        for (candidate, revision, expected_refusal, message) in [
            (
                WRONG_AMOUNT,
                REVISION,
                InvoiceDraftRefusal::MandateMismatch,
                "invoice-draft-mandate-mismatch",
            ),
            (
                VALID,
                REVISION + 1,
                InvoiceDraftRefusal::Confidentiality(ConfidentialityError::PolicyChanged),
                "blp-policy-changed",
            ),
        ] {
            let (result, outputs) = receiver.record_with_diagnostics(
                candidate,
                &mandate,
                &domain,
                &policy,
                revision,
                &mut journal,
                &mut console,
            );
            let error = result.unwrap_err();
            assert_eq!(error, expected_refusal);
            if revision != REVISION {
                assert_eq!(
                    error
                        .source()
                        .unwrap()
                        .downcast_ref::<ConfidentialityError>(),
                    Some(&ConfidentialityError::PolicyChanged),
                );
            }
            assert!(outputs.journal.is_none() && outputs.console.is_none());
            assert_eq!(receiver.drafts(), &[expected()]);
            assert_eq!(
                journal,
                format!("WARN biba-invoice-draft: {message}\n").as_bytes()
            );
            assert_eq!(console, format!("{message}\n").as_bytes());
            journal.clear();
            console.clear();
        }

        let (result, outputs) = receiver.record_with_diagnostics(
            VALID,
            &mandate,
            &domain,
            &policy,
            REVISION,
            &mut journal,
            &mut console,
        );
        assert!(result.is_ok());
        assert!(outputs.journal.is_none() && outputs.console.is_none());
        assert_eq!(receiver.drafts(), &[expected(), expected()]);
        assert_eq!(
            journal,
            b"INFO biba-invoice-draft: invoice-draft-recorded-in-memory\n"
        );
        assert_eq!(console, b"invoice-draft-recorded-in-memory\n");
    }

    /// Lot 49 (Q04), absent right: a mandate issued for ANOTHER recipient
    /// confers nothing on this receiver. Same receiver, domain, policy,
    /// revision and exact candidate as the valid control recorded by
    /// `witness`; only the mandate's recipient differs. Proves the typed
    /// `MandateMismatch` on the plain and on the diagnosed path, an unchanged
    /// draft list after each refusal, the fixed safe code in journal and
    /// console with neither recipient nor any invoice value, and that the
    /// valid mandate then appends exactly one more draft. In-memory pilot
    /// only: no authenticated mandate issuer, storage or delivery is proven.
    #[test]
    fn mandate_for_another_recipient_preserves_receiver_and_hides_recipients() {
        const OTHER: &str = "other-receiver";
        let policy = policy();
        let terms = expected();
        let valid = InvoiceDraftMandate {
            terms: &terms,
            recipient: RECIPIENT,
        };
        let other = InvoiceDraftMandate {
            terms: &terms,
            recipient: OTHER,
        };
        let (mut receiver, domain) = witness(&policy, &valid);
        assert_eq!(
            receiver.record(VALID, &other, &domain, &policy, REVISION),
            Err(InvoiceDraftRefusal::MandateMismatch)
        );
        assert_eq!(receiver.drafts(), &[expected()]);

        let mut journal = Vec::new();
        let mut console = Vec::new();
        let (result, outputs) = receiver.record_with_diagnostics(
            VALID,
            &other,
            &domain,
            &policy,
            REVISION,
            &mut journal,
            &mut console,
        );
        assert_eq!(result, Err(InvoiceDraftRefusal::MandateMismatch));
        assert!(outputs.journal.is_none() && outputs.console.is_none());
        assert_eq!(receiver.drafts(), &[expected()]);
        assert_eq!(
            journal,
            b"WARN biba-invoice-draft: invoice-draft-mandate-mismatch\n"
        );
        assert_eq!(console, b"invoice-draft-mandate-mismatch\n");
        for output in [&journal, &console] {
            let text = String::from_utf8(output.clone()).expect("ASCII diagnostics");
            for private in [OTHER, RECIPIENT, "demo", "7000", "EUR"] {
                assert!(!text.contains(private), "diagnostic exposed {private}");
            }
        }

        receiver
            .record(VALID, &valid, &domain, &policy, REVISION)
            .expect("the valid mandate still records after the refusals");
        assert_eq!(receiver.drafts(), &[expected(), expected()]);
    }

    /// Failed diagnostics preserve the single draft append or the typed policy
    /// refusal. Observe the actual safe journal and stderr bytes separately.
    #[test]
    fn record_diagnostic_write_failures_preserve_draft_and_policy_refusal() {
        use std::io;

        let policy = policy();
        let terms = expected();
        let mandate = InvoiceDraftMandate {
            terms: &terms,
            recipient: RECIPIENT,
        };
        let (mut receiver, domain) = witness(&policy, &mandate);
        let expected_drafts = [expected(), expected(), expected()];
        let mut closed_journal: &mut [u8] = &mut [];
        let mut closed_console: &mut [u8] = &mut [];

        let (result, outputs) = receiver.record_with_diagnostics(
            VALID,
            &mandate,
            &domain,
            &policy,
            REVISION,
            &mut closed_journal,
            &mut io::stderr().lock(),
        );
        assert_eq!(result, Ok(()));
        assert_eq!(outputs.journal.unwrap().kind(), io::ErrorKind::WriteZero);
        assert!(outputs.console.is_none());
        assert_eq!(receiver.drafts(), &expected_drafts[..2]);

        let mut journal = tempfile::NamedTempFile::new().unwrap();
        let (result, outputs) = receiver.record_with_diagnostics(
            VALID,
            &mandate,
            &domain,
            &policy,
            REVISION,
            &mut journal,
            &mut closed_console,
        );
        assert_eq!(result, Ok(()));
        assert!(outputs.journal.is_none());
        assert_eq!(outputs.console.unwrap().kind(), io::ErrorKind::WriteZero);
        assert_eq!(receiver.drafts(), &expected_drafts);
        assert_eq!(
            std::fs::read(journal.path()).unwrap(),
            b"INFO biba-invoice-draft: invoice-draft-recorded-in-memory\n"
        );

        let (result, outputs) = receiver.record_with_diagnostics(
            VALID,
            &mandate,
            &domain,
            &policy,
            REVISION + 1,
            &mut closed_journal,
            &mut closed_console,
        );
        let refusal = result.unwrap_err();
        assert_eq!(
            refusal,
            InvoiceDraftRefusal::Confidentiality(ConfidentialityError::PolicyChanged)
        );
        assert_eq!(
            refusal.source().unwrap().downcast_ref::<ConfidentialityError>(),
            Some(&ConfidentialityError::PolicyChanged)
        );
        assert_eq!(outputs.journal.unwrap().kind(), io::ErrorKind::WriteZero);
        assert_eq!(outputs.console.unwrap().kind(), io::ErrorKind::WriteZero);
        assert_eq!(receiver.drafts(), &expected_drafts);
    }
}
