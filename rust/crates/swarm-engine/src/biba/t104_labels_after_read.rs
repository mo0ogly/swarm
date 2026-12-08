//! T1.04 control experiment. Fixture labels and values are supplied by this test.
//! Both transitions and the in-memory sink use one lock. The experiment does
//! not bind source provenance or an external destination.

use super::{BibaAccess, Integrity, check_biba};
use crate::tool_diagnostics::{ToolWriteDiagnosticErrors, write_tool_diagnostics};
use std::io::Write;
use std::sync::{Mutex, mpsc};
use std::thread;
use swarm_confidentiality::{Classification, ConfidentialityError, ExecutionDomain, Level, Policy};

const PRINCIPAL: &str = "fixture-reader";

#[derive(Debug, Clone, PartialEq, Eq)]
struct Labels {
    integrity: Integrity,
    confidentiality: Classification,
}

#[derive(Debug, PartialEq, Eq)]
enum Refusal {
    Integrity,
    Confidentiality(ConfidentialityError),
    Poisoned,
}

impl Refusal {
    /// Record the fixture's refusal code after the session has released its lock.
    /// Both sinks belong to the test operator. Errors are returned per sink.
    fn write_operator_diagnostics(
        &self,
        journal: &mut impl Write,
        console: &mut impl Write,
    ) -> ToolWriteDiagnosticErrors {
        let code = match self {
            Self::Integrity => "biba-integrity-refused",
            Self::Confidentiality(cause) => cause.code(),
            Self::Poisoned => "biba-fixture-lock-poisoned",
        };
        write_tool_diagnostics("WARN biba-authority-withdrawal", code, journal, console)
    }
}

/// Per-session influence and locally committed fixture effects.
/// The policy is fixed for each experiment.
#[derive(Clone, Copy)]
struct Authority<'a> {
    policy: &'a Policy,
    revision: u64,
}

struct Session<'a> {
    admitted: Authority<'a>,
    state: Mutex<State>,
}

struct State {
    labels: Labels,
    committed: Vec<&'static str>,
}

impl<'a> Session<'a> {
    /// Start an empty sink with a known fixture subject and admitted labels.
    fn new(admitted: Authority<'a>, labels: Labels) -> Result<Self, Refusal> {
        admitted
            .policy
            .check_read(PRINCIPAL, Some(&labels.confidentiality))
            .map_err(Refusal::Confidentiality)?;
        Ok(Self {
            admitted,
            state: Mutex::new(State {
                labels,
                committed: Vec::new(),
            }),
        })
    }

    /// Refuse stale authority and recheck the existing influence label before
    /// any read or sink effect. Caller and policy values belong to the fixture.
    fn check_current(&self, current: Authority<'_>, labels: &Labels) -> Result<(), Refusal> {
        if current.revision != self.admitted.revision || current.policy != self.admitted.policy {
            return Err(Refusal::Confidentiality(
                ConfidentialityError::PolicyChanged,
            ));
        }
        current
            .policy
            .check_read(PRINCIPAL, Some(&labels.confidentiality))
            .map_err(Refusal::Confidentiality)
    }

    /// Check the proposed join under the same lock as the influence update.
    /// Return the fixture bytes after the update. A refusal leaves both labels
    /// and the sink intact. The static value and labels come from the fixture.
    fn read(
        &self,
        current: Authority<'_>,
        value: &'static str,
        source: Labels,
    ) -> Result<&'static str, Refusal> {
        let mut state = self.state.lock().map_err(|_| Refusal::Poisoned)?;
        self.check_current(current, &state.labels)?;
        let confidentiality = self
            .admitted
            .policy
            .join(&[
                Some(state.labels.confidentiality.clone()),
                Some(source.confidentiality),
            ])
            .map_err(Refusal::Confidentiality)?;
        self.admitted
            .policy
            .check_read(PRINCIPAL, Some(&confidentiality))
            .map_err(Refusal::Confidentiality)?;
        // The strict write predicate is also the ordering test "current >= source".
        if check_biba(state.labels.integrity, source.integrity, BibaAccess::Write).is_ok() {
            state.labels.integrity = source.integrity;
        }
        state.labels.confidentiality = confidentiality;
        Ok(value)
    }

    /// Validate both recipient labels and append the value as one in-memory
    /// operation. A refusal or poison leaves the sink untouched.
    fn emit(
        &self,
        current: Authority<'_>,
        value: &'static str,
        destination: &Labels,
    ) -> Result<(), Refusal> {
        let mut state = self.state.lock().map_err(|_| Refusal::Poisoned)?;
        self.check_current(current, &state.labels)?;
        check_biba(
            state.labels.integrity,
            destination.integrity,
            BibaAccess::Write,
        )
        .map_err(|_| Refusal::Integrity)?;
        if !self
            .admitted
            .policy
            .dominates(&destination.confidentiality, &state.labels.confidentiality)
            .map_err(Refusal::Confidentiality)?
        {
            return Err(Refusal::Confidentiality(ConfidentialityError::AccessDenied));
        }
        state.committed.push(value);
        Ok(())
    }
}

/// Construct a test label from the test catalog below.
fn labels(integrity: Integrity, level: &str, compartments: &[&str]) -> Labels {
    Labels {
        integrity,
        confidentiality: Classification {
            level: level.into(),
            compartments: compartments.iter().map(|name| (*name).into()).collect(),
        },
    }
}

/// Use two independent compartments within the clearance and one outside.
fn policy() -> Policy {
    Policy {
        schema_version: 1,
        levels: ["public", "internal"]
            .into_iter()
            .map(|id| Level {
                id: id.into(),
                name_fr: id.into(),
                name_en: id.into(),
            })
            .collect(),
        compartments: ["a", "b", "outside"]
            .into_iter()
            .map(String::from)
            .collect(),
        clearances: [(
            PRINCIPAL.into(),
            labels(Integrity::I0, "internal", &["a", "b"]).confidentiality,
        )]
        .into(),
        preparation_quarantine: false,
        provider_internet_denied: false,
    }
}

/// Compare the same source with the real strict Biba and fixed BLP reference.
#[test]
fn dynamic_read_joins_compartments_and_lowers_integrity() {
    let policy = policy();
    let initial = labels(Integrity::I3, "public", &["a"]);
    let source = labels(Integrity::I1, "internal", &["b"]);
    let allowed = labels(Integrity::I1, "internal", &["a", "b"]);
    let fixed = ExecutionDomain::prepare(
        &policy,
        1,
        PRINCIPAL,
        &[Some(initial.confidentiality.clone())],
    )
    .unwrap();
    assert!(check_biba(initial.integrity, initial.integrity, BibaAccess::Read).is_ok());
    assert_eq!(fixed.check_input(Some(&initial.confidentiality)), Ok(()));
    assert!(check_biba(initial.integrity, source.integrity, BibaAccess::Read).is_err());
    assert_eq!(
        fixed.check_input(Some(&source.confidentiality)),
        Err(ConfidentialityError::AccessDenied)
    );
    assert_eq!(fixed.output_classification(), &initial.confidentiality);

    let current = Authority {
        policy: &policy,
        revision: 1,
    };
    let session = Session::new(current, initial.clone()).unwrap();
    session.emit(current, "before", &initial).unwrap();
    assert_eq!(session.read(current, "data", source), Ok("data"));
    assert_eq!(session.read(current, "prior", initial), Ok("prior"));
    assert_eq!(session.state.lock().unwrap().labels, allowed);
    session.emit(current, "data", &allowed).unwrap();
    assert_eq!(session.state.lock().unwrap().committed, ["before", "data"]);
}

/// A compartment above clearance and an invalid label deliver no value or
/// influence. A later valid read and its output still succeed.
#[test]
fn denied_read_preserves_labels_and_effects() {
    let policy = policy();
    let initial = labels(Integrity::I3, "public", &["a"]);
    let current = Authority {
        policy: &policy,
        revision: 1,
    };
    let session = Session::new(current, initial.clone()).unwrap();
    session.emit(current, "before", &initial).unwrap();
    assert_eq!(
        session.read(
            current,
            "outside",
            labels(Integrity::I0, "internal", &["outside"])
        ),
        Err(Refusal::Confidentiality(ConfidentialityError::AccessDenied))
    );
    assert_eq!(
        session.read(current, "invalid", labels(Integrity::I0, "invalid", &[])),
        Err(Refusal::Confidentiality(
            ConfidentialityError::InvalidClassification
        ))
    );
    {
        let state = session.state.lock().unwrap();
        assert_eq!(state.labels, initial);
        assert_eq!(state.committed, ["before"]);
    }
    session
        .emit(
            current,
            session.read(current, "after", initial.clone()).unwrap(),
            &initial,
        )
        .unwrap();
    assert_eq!(session.state.lock().unwrap().committed, ["before", "after"]);
}

/// A separate sink receives bytes through a rendezvous. Test each refusal
/// independently so one guard cannot mask a regression in the other.
#[test]
fn concurrent_dependent_output_uses_both_updated_labels() {
    let policy = policy();
    let initial = labels(Integrity::I3, "public", &["a"]);
    let source = labels(Integrity::I1, "internal", &["b"]);
    let current = Authority {
        policy: &policy,
        revision: 1,
    };
    let session = Session::new(current, initial.clone()).unwrap();
    let allowed = labels(Integrity::I1, "internal", &["a", "b"]);
    let stale_integrity = labels(Integrity::I3, "internal", &["a", "b"]);
    let missing_compartment = labels(Integrity::I1, "internal", &["a"]);
    session.emit(current, "before", &initial).unwrap();

    let (send, receive) = mpsc::sync_channel(0);
    let session = &session;
    thread::scope(|scope| {
        scope.spawn(move || {
            send.send(session.read(current, "data", source).unwrap())
                .unwrap()
        });
        let value = receive.recv().unwrap();
        assert_eq!(
            session.emit(current, value, &stale_integrity),
            Err(Refusal::Integrity)
        );
        assert_eq!(
            session.emit(current, value, &missing_compartment),
            Err(Refusal::Confidentiality(ConfidentialityError::AccessDenied))
        );
        assert_eq!(session.state.lock().unwrap().committed, ["before"]);
        session.emit(current, value, &allowed).unwrap();
    });
    assert_eq!(session.state.lock().unwrap().committed, ["before", "data"]);
}

/// Revocation blocks reads and output without changing the state. Restoring
/// the grant at a new revision still requires an explicitly readmitted session.
#[test]
fn revoked_authority_refuses_read_and_effect_until_readmission() {
    let policy = policy();
    let initial = labels(Integrity::I3, "public", &["a"]);
    let admitted = Authority {
        policy: &policy,
        revision: 1,
    };
    let session = Session::new(admitted, initial.clone()).unwrap();
    session.emit(admitted, "before", &initial).unwrap();
    let mut withdrawn = policy.clone();
    withdrawn.clearances.remove(PRINCIPAL);
    let revoked = Authority {
        policy: &withdrawn,
        revision: 2,
    };
    let policy_changed = Err(Refusal::Confidentiality(
        ConfidentialityError::PolicyChanged,
    ));
    assert_eq!(
        session.read(revoked, "refused", initial.clone()),
        policy_changed
    );
    let refusal = session.emit(revoked, "refused", &initial).unwrap_err();
    assert_eq!(
        refusal,
        Refusal::Confidentiality(ConfidentialityError::PolicyChanged)
    );
    let mut journal = tempfile::NamedTempFile::new().unwrap();
    let errors = refusal.write_operator_diagnostics(&mut journal, &mut std::io::stderr().lock());
    assert!(errors.journal.is_none() && errors.console.is_none());
    assert_eq!(
        std::fs::read(journal.path()).unwrap(),
        b"WARN biba-authority-withdrawal: blp-policy-changed\n"
    );
    let mut closed_journal: &mut [u8] = &mut [];
    let mut console = Vec::new();
    let errors = refusal.write_operator_diagnostics(&mut closed_journal, &mut console);
    assert_eq!(errors.journal.unwrap().kind(), std::io::ErrorKind::WriteZero);
    assert!(errors.console.is_none());
    assert_eq!(console, b"blp-policy-changed\n");
    assert!(matches!(
        Session::new(revoked, initial.clone()),
        Err(Refusal::Confidentiality(ConfidentialityError::AccessDenied))
    ));
    let restored = Authority {
        policy: &policy,
        revision: 3,
    };
    assert_eq!(
        session.read(restored, "stale", initial.clone()),
        policy_changed
    );
    let state = session.state.lock().unwrap();
    assert_eq!(state.labels, initial);
    assert_eq!(state.committed, ["before"]);
    drop(state);
    let new_session = Session::new(restored, initial.clone()).unwrap();
    let value = new_session
        .read(restored, "after", initial.clone())
        .unwrap();
    new_session.emit(restored, value, &initial).unwrap();
    assert_eq!(new_session.state.lock().unwrap().committed, ["after"]);
}

/// A value returned by an admitted read still requires current authority
/// at the in-memory sink. A restored grant does not revive that session.
#[test]
fn pending_output_is_refused_after_withdrawal_and_restoration() {
    let policy = policy();
    let initial = labels(Integrity::I3, "public", &["a"]);
    let input = labels(Integrity::I1, "internal", &["b"]);
    let influenced = labels(Integrity::I1, "internal", &["a", "b"]);
    let admitted = Authority {
        policy: &policy,
        revision: 1,
    };
    let session = Session::new(admitted, initial.clone()).unwrap();
    let baseline = session.read(admitted, "before", input.clone()).unwrap();
    session.emit(admitted, baseline, &influenced).unwrap();
    let pending = session.read(admitted, "pending", input.clone()).unwrap();

    let mut withdrawn = policy.clone();
    withdrawn.clearances.remove(PRINCIPAL);
    let restored = Authority {
        policy: &policy,
        revision: 3,
    };
    for current in [
        Authority {
            policy: &withdrawn,
            revision: 2,
        },
        restored,
    ] {
        assert_eq!(
            session.emit(current, pending, &influenced),
            Err(Refusal::Confidentiality(
                ConfidentialityError::PolicyChanged
            ))
        );
        let state = session.state.lock().unwrap();
        assert_eq!(state.labels, influenced);
        assert_eq!(state.committed, ["before"]);
    }

    let replacement = Session::new(restored, initial).unwrap();
    let fresh = replacement.read(restored, "fresh", input).unwrap();
    replacement.emit(restored, fresh, &influenced).unwrap();
    assert_eq!(replacement.state.lock().unwrap().committed, ["fresh"]);
    assert_eq!(session.state.lock().unwrap().committed, ["before"]);
}
