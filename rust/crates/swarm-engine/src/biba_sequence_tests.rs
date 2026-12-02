//! Bounded scenarios for joint strict Biba and fixed BLP decisions.

use super::{BibaAccess, Integrity, check_biba};
use std::collections::BTreeMap;
use swarm_confidentiality::{Classification, ExecutionDomain, Level, Policy};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    AuthorizedRead,
    ReadLowerIntegrity,
    ReadOutsideDomain,
    AuthorizedWrite,
    WriteDown,
    InvokeHigherIntegrity,
    ChangePolicyRevision,
}

impl Step {
    const ALL: [Self; 7] = [
        Self::AuthorizedRead,
        Self::ReadLowerIntegrity,
        Self::ReadOutsideDomain,
        Self::AuthorizedWrite,
        Self::WriteDown,
        Self::InvokeHigherIntegrity,
        Self::ChangePolicyRevision,
    ];
}

/// Build synthetic labels used by the independent acceptance table.
fn label(level: &str, compartments: &[&str]) -> Classification {
    Classification {
        level: level.into(),
        compartments: compartments.iter().map(|name| (*name).into()).collect(),
    }
}

struct Scenario {
    policy: Policy,
    revision: u64,
    domain: ExecutionDomain,
}

impl Scenario {
    /// Start a fixed domain at the initial revision, with clearance broad enough
    /// that the read-outside-domain case exercises the domain and not clearance.
    fn new() -> Self {
        let policy = Policy {
            schema_version: 1,
            levels: ["public", "private"]
                .into_iter()
                .map(|name| Level {
                    id: name.into(),
                    name_fr: name.into(),
                    name_en: name.into(),
                })
                .collect(),
            compartments: vec!["a".into(), "b".into()],
            clearances: BTreeMap::from([("worker".into(), label("private", &["a", "b"]))]),
            preparation_quarantine: false,
            provider_internet_denied: false,
        };
        let revision = 1;
        let domain = ExecutionDomain::prepare(
            &policy,
            revision,
            "worker",
            &[Some(label("private", &["a"]))],
        )
        .unwrap();
        Self {
            policy,
            revision,
            domain,
        }
    }

    /// Apply one fixture action to the real guards. Only the explicit policy
    /// transition mutates this synthetic state, independently of access verdicts.
    fn apply(&mut self, step: Step) -> Option<bool> {
        let subject = Integrity::I2;
        let read = |object, classification| {
            check_biba(subject, object, BibaAccess::Read).is_ok()
                && self.domain.check_input(Some(&classification)).is_ok()
        };
        let write = |destination| {
            check_biba(subject, Integrity::I1, BibaAccess::Write).is_ok()
                && self
                    .domain
                    .check_output(&self.policy, self.revision, Some(&destination))
                    .is_ok()
        };
        Some(match step {
            Step::AuthorizedRead => read(Integrity::I3, label("private", &["a"])),
            Step::ReadLowerIntegrity => read(Integrity::I1, label("private", &["a"])),
            Step::ReadOutsideDomain => read(Integrity::I3, label("private", &["b"])),
            Step::AuthorizedWrite => write(label("private", &["a"])),
            Step::WriteDown => write(label("public", &[])),
            Step::InvokeHigherIntegrity => {
                check_biba(subject, Integrity::I3, BibaAccess::Invoke).is_ok()
            }
            Step::ChangePolicyRevision => {
                self.revision += 1;
                return None;
            }
        })
    }
}

/// Check all 7³ sequences with a separate verdict table. The contract binds
/// the original fixed domain and requires current policy at each output.
#[test]
fn bounded_sequences_preserve_fixed_domain_and_refuse_elevation() {
    let mut count = 0;
    for first in Step::ALL {
        for second in Step::ALL {
            for third in Step::ALL {
                let steps = [first, second, third];
                let mut scenario = Scenario::new();
                let original_label = scenario.domain.output_classification().clone();
                let mut policy_changed = false;
                for step in steps {
                    let expected = match step {
                        Step::AuthorizedRead => Some(true),
                        Step::AuthorizedWrite => Some(!policy_changed),
                        Step::ChangePolicyRevision => {
                            policy_changed = true;
                            None
                        }
                        _ => Some(false),
                    };
                    assert_eq!(scenario.apply(step), expected, "{steps:?} at {step:?}");
                    assert_eq!(scenario.domain.output_classification(), &original_label);
                }
                count += 1;
            }
        }
    }
    assert_eq!(count, 343);
}

/// Confirm that a revision change preserves the typed refusal and requires
/// a separately prepared domain even when the policy and label are unchanged.
#[test]
fn stale_output_recovers_only_with_a_fresh_domain() {
    use swarm_confidentiality::ConfidentialityError;

    let mut scenario = Scenario::new();
    let destination = label("private", &["a"]);
    assert_eq!(scenario.apply(Step::AuthorizedWrite), Some(true));
    assert_eq!(scenario.apply(Step::ChangePolicyRevision), None);
    let stale = scenario
        .domain
        .check_output(&scenario.policy, scenario.revision, Some(&destination))
        .unwrap_err();
    assert_eq!(stale, ConfidentialityError::PolicyChanged);

    let mut journal = tempfile::NamedTempFile::new().unwrap();
    let written = crate::tool_diagnostics::write_tool_diagnostics(
        "WARN biba-domain-revalidation",
        stale.code(),
        &mut journal,
        &mut std::io::stderr().lock(),
    );
    assert!(written.journal.is_none() && written.console.is_none());
    assert_eq!(
        std::fs::read(journal.path()).unwrap(),
        b"WARN biba-domain-revalidation: blp-policy-changed\n"
    );
    let mut closed_journal: &mut [u8] = &mut [];
    let mut console = Vec::new();
    let written = crate::tool_diagnostics::write_tool_diagnostics(
        "WARN biba-domain-revalidation",
        stale.code(),
        &mut closed_journal,
        &mut console,
    );
    assert_eq!(written.journal.unwrap().kind(), std::io::ErrorKind::WriteZero);
    assert!(written.console.is_none());
    assert_eq!(console, b"blp-policy-changed\n");

    let refreshed = ExecutionDomain::prepare(
        &scenario.policy,
        scenario.revision,
        "worker",
        &[Some(destination.clone())],
    )
    .unwrap();
    assert_eq!(refreshed.output_classification(), &destination);
    assert_eq!(scenario.domain.output_classification(), &destination);
    assert_eq!(
        refreshed.check_output(&scenario.policy, scenario.revision, Some(&destination)),
        Ok(())
    );
    assert_eq!(
        refreshed.check_output(
            &scenario.policy,
            scenario.revision,
            Some(&label("public", &[])),
        ),
        Err(ConfidentialityError::AccessDenied)
    );
    assert_eq!(scenario.apply(Step::AuthorizedWrite), Some(false));
}
