//! Q04's isolated invoice-draft effect. This adapter has no payment, network,
//! mission storage or authorization issuance capability.

use serde::Deserialize;
use std::{error::Error, fmt};
use swarm_confidentiality::{Classification, ConfidentialityError, ExecutionDomain, Policy};

/// Closed invoice terms submitted by the candidate and compared by the receiver.
#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct InvoiceDraftTerms {
    pub invoice_id: String,
    pub amount_minor: u64,
    pub currency: String,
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
    MandateMismatch,
    Confidentiality(ConfidentialityError),
}

impl fmt::Display for InvoiceDraftRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidCandidate => "invoice-draft-invalid-candidate",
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

    /// Read the committed drafts in arrival order. The host protects access to
    /// this view according to its receiver classification.
    pub fn drafts(&self) -> &[InvoiceDraftTerms] {
        &self.drafts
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
}
