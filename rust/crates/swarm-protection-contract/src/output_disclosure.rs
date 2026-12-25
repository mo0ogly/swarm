//! Pure PQ03 preparation-output disclosure contract covering the seven O-D
//! output surfaces (Provider CLI, Provider HTTP, CLI return, Web response,
//! History/Dialogue, User diagnostics, and Internal traces).
//!
//! Performs deterministic classification, clearance dominance, withdrawal,
//! universal content-exclusion and destination-binding checks without IO,
//! clock reads, authentication or encryption. Callers must establish
//! authenticated identity, current policy revision and real transport
//! confinement separately.
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, error::Error as StdError, fmt};

/// The seven preparation output surfaces tracked by PQ03 / O-D.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutputSurface {
    ProviderCli,
    ProviderHttp,
    CliReturn,
    WebResponse,
    HistoryDialogue,
    UserDiagnostics,
    InternalTraces,
}

/// Ordered confidentiality levels for strict Bell-LaPadula read dominance.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClassificationLevel {
    Public = 0,
    Internal = 1,
    Secret = 2,
    TopSecret = 3,
}

/// Confidentiality label attached to one output envelope.
/// Every compartment name must be non-empty, trimmed and free of control chars.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClassificationLabel {
    pub level: ClassificationLevel,
    pub compartments: BTreeSet<String>,
}

/// Current authenticated reader/recipient clearance snapshot supplied by the
/// protected policy boundary. Restoration must never reactivate a withdrawn grant.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReaderClearance {
    pub level: ClassificationLevel,
    pub compartments: BTreeSet<String>,
    pub active: bool,
    pub withdrawn: bool,
}

impl ReaderClearance {
    /// True iff this active, non-withdrawn clearance dominates `label`.
    pub fn dominates(&self, label: &ClassificationLabel) -> bool {
        self.active
            && !self.withdrawn
            && self.level >= label.level
            && label.compartments.is_subset(&self.compartments)
    }
}

/// Canonical destination identity established by the caller's transport boundary.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DestinationBinding {
    pub destination_id: String,
    pub verified: bool,
    pub policy_revision: u64,
}

/// Structural attributes of one candidate preparation output before release.
///
/// `contains_private_prompt` marks an unadmitted/hidden private draft prompt;
/// admitted provider requests carry `admission_present: true` and
/// `contains_private_prompt: false`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutputEnvelope {
    pub surface: OutputSurface,
    pub label: ClassificationLabel,
    pub admission_present: bool,
    pub contains_private_prompt: bool,
    pub contains_secret_or_raw: bool,
    pub contains_revoked_revision: bool,
    pub policy_revision: u64,
}

/// Explicit typed refusal codes; never returns a silent empty success.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DisclosureRefusal {
    PolicyRevisionInvalid,
    PolicyRevisionStale,
    DestinationUnverified,
    InvalidLabel,
    ClearanceWithdrawn,
    ClearanceInsufficient,
    AdmissionRequired,
    PrivatePromptForbidden,
    SecretOrRawForbidden,
    RevokedRevisionForbidden,
}

impl DisclosureRefusal {
    /// Stable safe public refusal code without echoing payload or identities.
    pub fn code(self) -> &'static str {
        match self {
            Self::PolicyRevisionInvalid => "pq03-policy-revision-invalid",
            Self::PolicyRevisionStale => "pq03-policy-revision-stale",
            Self::DestinationUnverified => "pq03-destination-unverified",
            Self::InvalidLabel => "pq03-classification-label-invalid",
            Self::ClearanceWithdrawn => "pq03-clearance-withdrawn",
            Self::ClearanceInsufficient => "pq03-clearance-insufficient",
            Self::AdmissionRequired => "pq03-admission-required",
            Self::PrivatePromptForbidden => "pq03-private-prompt-forbidden",
            Self::SecretOrRawForbidden => "pq03-secret-or-raw-forbidden",
            Self::RevokedRevisionForbidden => "pq03-revoked-revision-forbidden",
        }
    }
}

impl fmt::Display for DisclosureRefusal {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(self.code())
    }
}

impl StdError for DisclosureRefusal {}

/// Pure structural verdict for a single output release check.
/// Confers no OS, network, encryption or operational deployment authority.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DisclosureVerdict {
    pub surface: OutputSurface,
    pub policy_revision: u64,
    pub destination_verified: bool,
    pub clearance_dominates: bool,
    pub operational_authority_established: bool,
}

fn is_canonical_token(s: &str) -> bool {
    !s.is_empty() && s.trim() == s && !s.chars().any(char::is_control)
}

fn compartments_valid(compartments: &BTreeSet<String>) -> bool {
    compartments.iter().all(|c| is_canonical_token(c))
}

/// Evaluate whether `envelope` may be released to `destination` under
/// `clearance` at `current_policy_revision`.
///
/// Preconditions: `current_policy_revision > 0`; `destination_id` and every
/// label/clearance compartment must be non-empty, trimmed, and free of control
/// characters; clearance and destination come from the caller's authoritative
/// boundary.
/// Errors: returns an explicit [`DisclosureRefusal`] before any byte is emitted,
/// enforcing:
/// 1. revision validity and exact freshness (`PolicyRevisionInvalid`, `PolicyRevisionStale`);
/// 2. verified canonical destination (`DestinationUnverified`);
/// 3. valid compartment labels on envelope and clearance (`InvalidLabel`);
/// 4. active, non-withdrawn clearance (`ClearanceWithdrawn`);
/// 5. universal fail-closed exclusions across all seven surfaces
///    (`SecretOrRawForbidden`, `RevokedRevisionForbidden`, `PrivatePromptForbidden`);
/// 6. mandatory admission on `ProviderCli` and `ProviderHttp` (`AdmissionRequired`);
/// 7. strict Bell-LaPadula dominance (`ClearanceInsufficient`).
/// Side effects: none (pure evaluation).
pub fn evaluate_output_disclosure(
    envelope: &OutputEnvelope,
    clearance: &ReaderClearance,
    destination: &DestinationBinding,
    current_policy_revision: u64,
) -> Result<DisclosureVerdict, DisclosureRefusal> {
    if current_policy_revision == 0 {
        return Err(DisclosureRefusal::PolicyRevisionInvalid);
    }
    if envelope.policy_revision != current_policy_revision
        || destination.policy_revision != current_policy_revision
    {
        return Err(DisclosureRefusal::PolicyRevisionStale);
    }
    if !destination.verified || !is_canonical_token(&destination.destination_id) {
        return Err(DisclosureRefusal::DestinationUnverified);
    }
    if !compartments_valid(&envelope.label.compartments)
        || !compartments_valid(&clearance.compartments)
    {
        return Err(DisclosureRefusal::InvalidLabel);
    }
    if !clearance.active || clearance.withdrawn {
        return Err(DisclosureRefusal::ClearanceWithdrawn);
    }
    if envelope.contains_secret_or_raw {
        return Err(DisclosureRefusal::SecretOrRawForbidden);
    }
    if envelope.contains_revoked_revision {
        return Err(DisclosureRefusal::RevokedRevisionForbidden);
    }
    if envelope.contains_private_prompt {
        return Err(DisclosureRefusal::PrivatePromptForbidden);
    }
    if matches!(
        envelope.surface,
        OutputSurface::ProviderCli | OutputSurface::ProviderHttp
    ) && !envelope.admission_present
    {
        return Err(DisclosureRefusal::AdmissionRequired);
    }
    if !clearance.dominates(&envelope.label) {
        return Err(DisclosureRefusal::ClearanceInsufficient);
    }
    Ok(DisclosureVerdict {
        surface: envelope.surface,
        policy_revision: current_policy_revision,
        destination_verified: true,
        clearance_dominates: true,
        operational_authority_established: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(items: &[&str]) -> BTreeSet<String> {
        items.iter().map(|s| (*s).to_owned()).collect()
    }

    fn secret_label() -> ClassificationLabel {
        ClassificationLabel {
            level: ClassificationLevel::Secret,
            compartments: set(&["a", "b"]),
        }
    }

    fn full_clearance() -> ReaderClearance {
        ReaderClearance {
            level: ClassificationLevel::TopSecret,
            compartments: set(&["a", "b", "c"]),
            active: true,
            withdrawn: false,
        }
    }

    fn verified_dest(id: &str) -> DestinationBinding {
        DestinationBinding {
            destination_id: id.into(),
            verified: true,
            policy_revision: 3,
        }
    }

    fn base_envelope(surface: OutputSurface) -> OutputEnvelope {
        OutputEnvelope {
            surface,
            label: secret_label(),
            admission_present: true,
            contains_private_prompt: false,
            contains_secret_or_raw: false,
            contains_revoked_revision: false,
            policy_revision: 3,
        }
    }

    #[test]
    fn pq03_all_seven_surfaces_allow_valid_and_refuse_violations() {
        let all = [
            OutputSurface::ProviderCli,
            OutputSurface::ProviderHttp,
            OutputSurface::CliReturn,
            OutputSurface::WebResponse,
            OutputSurface::HistoryDialogue,
            OutputSurface::UserDiagnostics,
            OutputSurface::InternalTraces,
        ];
        for surface in all {
            let env = base_envelope(surface);
            let verdict =
                evaluate_output_disclosure(&env, &full_clearance(), &verified_dest("sink-1"), 3)
                    .unwrap();
            assert_eq!(verdict.surface, surface);
            assert!(!verdict.operational_authority_established);

            // Revision 0 is invalid.
            assert_eq!(
                evaluate_output_disclosure(&env, &full_clearance(), &verified_dest("sink-1"), 0)
                    .unwrap_err(),
                DisclosureRefusal::PolicyRevisionInvalid
            );

            // Unverified, empty, padded, or control-char destination always refuses.
            let mut bad_dest = verified_dest("sink-1");
            bad_dest.verified = false;
            assert_eq!(
                evaluate_output_disclosure(&env, &full_clearance(), &bad_dest, 3).unwrap_err(),
                DisclosureRefusal::DestinationUnverified
            );
            for bad_id in ["", " ", " sink-1", "sink-1 ", "sink\n1"] {
                assert_eq!(
                    evaluate_output_disclosure(&env, &full_clearance(), &verified_dest(bad_id), 3)
                        .unwrap_err(),
                    DisclosureRefusal::DestinationUnverified
                );
            }

            // Invalid compartment names in label or clearance refuse.
            for bad_comp in ["", " a", "a ", "a\tb"] {
                let mut bad_env = env.clone();
                bad_env.label.compartments.insert(bad_comp.into());
                assert_eq!(
                    evaluate_output_disclosure(
                        &bad_env,
                        &full_clearance(),
                        &verified_dest("sink-1"),
                        3
                    )
                    .unwrap_err(),
                    DisclosureRefusal::InvalidLabel
                );
                let mut bad_clr = full_clearance();
                bad_clr.compartments.insert(bad_comp.into());
                assert_eq!(
                    evaluate_output_disclosure(&env, &bad_clr, &verified_dest("sink-1"), 3)
                        .unwrap_err(),
                    DisclosureRefusal::InvalidLabel
                );
            }

            // Inactive or withdrawn clearance always refuses (including post-restoration).
            let mut withdrawn = full_clearance();
            withdrawn.withdrawn = true;
            assert_eq!(
                evaluate_output_disclosure(&env, &withdrawn, &verified_dest("sink-1"), 3)
                    .unwrap_err(),
                DisclosureRefusal::ClearanceWithdrawn
            );
            let mut inactive = full_clearance();
            inactive.active = false;
            assert_eq!(
                evaluate_output_disclosure(&env, &inactive, &verified_dest("sink-1"), 3)
                    .unwrap_err(),
                DisclosureRefusal::ClearanceWithdrawn
            );

            // Universal fail-closed content exclusions across ALL 7 surfaces:
            let mut secret = env.clone();
            secret.contains_secret_or_raw = true;
            assert_eq!(
                evaluate_output_disclosure(&secret, &full_clearance(), &verified_dest("sink-1"), 3)
                    .unwrap_err(),
                DisclosureRefusal::SecretOrRawForbidden
            );
            let mut revoked = env.clone();
            revoked.contains_revoked_revision = true;
            assert_eq!(
                evaluate_output_disclosure(
                    &revoked,
                    &full_clearance(),
                    &verified_dest("sink-1"),
                    3
                )
                .unwrap_err(),
                DisclosureRefusal::RevokedRevisionForbidden
            );
            let mut private_prompt = env.clone();
            private_prompt.contains_private_prompt = true;
            assert_eq!(
                evaluate_output_disclosure(
                    &private_prompt,
                    &full_clearance(),
                    &verified_dest("sink-1"),
                    3
                )
                .unwrap_err(),
                DisclosureRefusal::PrivatePromptForbidden
            );

            // Missing compartment or lower level refuses strict dominance.
            let low_comp = ReaderClearance {
                level: ClassificationLevel::Secret,
                compartments: set(&["a"]),
                active: true,
                withdrawn: false,
            };
            assert_eq!(
                evaluate_output_disclosure(&env, &low_comp, &verified_dest("sink-1"), 3)
                    .unwrap_err(),
                DisclosureRefusal::ClearanceInsufficient
            );
            let low_level = ReaderClearance {
                level: ClassificationLevel::Internal,
                compartments: set(&["a", "b", "c"]),
                active: true,
                withdrawn: false,
            };
            assert_eq!(
                evaluate_output_disclosure(&env, &low_level, &verified_dest("sink-1"), 3)
                    .unwrap_err(),
                DisclosureRefusal::ClearanceInsufficient
            );

            // Stale policy revision refuses.
            assert_eq!(
                evaluate_output_disclosure(&env, &full_clearance(), &verified_dest("sink-1"), 4)
                    .unwrap_err(),
                DisclosureRefusal::PolicyRevisionStale
            );
        }

        // Provider surfaces specifically require admission.
        for provider in [OutputSurface::ProviderCli, OutputSurface::ProviderHttp] {
            let mut no_admit = base_envelope(provider);
            no_admit.admission_present = false;
            assert_eq!(
                evaluate_output_disclosure(&no_admit, &full_clearance(), &verified_dest("p"), 3)
                    .unwrap_err(),
                DisclosureRefusal::AdmissionRequired
            );
        }

        // Display + std::error::Error surface safe public codes without payload leaks.
        let err: Box<dyn StdError> = Box::new(DisclosureRefusal::InvalidLabel);
        assert_eq!(err.to_string(), "pq03-classification-label-invalid");
    }
}
