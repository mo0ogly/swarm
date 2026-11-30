//! T1.04 control experiment. Fixture labels and values are supplied by this test.
//! Both transitions and the in-memory sink use one lock. The experiment does
//! not bind source provenance or an external destination.

use super::{check_biba, BibaAccess, Integrity};
use std::sync::{mpsc, Mutex};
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

/// Per-session influence and locally committed fixture effects.
/// The policy is fixed for each experiment.
struct Session<'a> {
    policy: &'a Policy,
    state: Mutex<State>,
}

struct State {
    labels: Labels,
    committed: Vec<&'static str>,
}

impl<'a> Session<'a> {
    /// Start an empty sink with a known fixture subject and admitted labels.
    fn new(policy: &'a Policy, labels: Labels) -> Result<Self, Refusal> {
        policy
            .check_read(PRINCIPAL, Some(&labels.confidentiality))
            .map_err(Refusal::Confidentiality)?;
        Ok(Self {
            policy,
            state: Mutex::new(State {
                labels,
                committed: Vec::new(),
            }),
        })
    }

    /// Check the proposed join under the same lock as the influence update.
    /// Return the fixture bytes after the update. A refusal leaves both labels
    /// and the sink intact. The static value and labels come from the fixture.
    fn read(&self, value: &'static str, source: Labels) -> Result<&'static str, Refusal> {
        let mut state = self.state.lock().map_err(|_| Refusal::Poisoned)?;
        let confidentiality = self
            .policy
            .join(&[
                Some(state.labels.confidentiality.clone()),
                Some(source.confidentiality),
            ])
            .map_err(Refusal::Confidentiality)?;
        self.policy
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
    fn emit(&self, value: &'static str, destination: &Labels) -> Result<(), Refusal> {
        let mut state = self.state.lock().map_err(|_| Refusal::Poisoned)?;
        check_biba(
            state.labels.integrity,
            destination.integrity,
            BibaAccess::Write,
        )
        .map_err(|_| Refusal::Integrity)?;
        if !self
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

    let session = Session::new(&policy, initial.clone()).unwrap();
    session.emit("before", &initial).unwrap();
    assert_eq!(session.read("data", source), Ok("data"));
    assert_eq!(session.read("prior", initial), Ok("prior"));
    assert_eq!(session.state.lock().unwrap().labels, allowed);
    session.emit("data", &allowed).unwrap();
    assert_eq!(session.state.lock().unwrap().committed, ["before", "data"]);
}

/// A compartment above clearance and an invalid label deliver no value or
/// influence. A later valid read and its output still succeed.
#[test]
fn denied_read_preserves_labels_and_effects() {
    let policy = policy();
    let initial = labels(Integrity::I3, "public", &["a"]);
    let session = Session::new(&policy, initial.clone()).unwrap();
    session.emit("before", &initial).unwrap();
    assert_eq!(
        session.read("outside", labels(Integrity::I0, "internal", &["outside"])),
        Err(Refusal::Confidentiality(ConfidentialityError::AccessDenied))
    );
    assert_eq!(
        session.read("invalid", labels(Integrity::I0, "invalid", &[])),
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
        .emit(session.read("after", initial.clone()).unwrap(), &initial)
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
    let session = Session::new(&policy, initial.clone()).unwrap();
    let allowed = labels(Integrity::I1, "internal", &["a", "b"]);
    let stale_integrity = labels(Integrity::I3, "internal", &["a", "b"]);
    let missing_compartment = labels(Integrity::I1, "internal", &["a"]);
    session.emit("before", &initial).unwrap();

    let (send, receive) = mpsc::sync_channel(0);
    let session = &session;
    thread::scope(|scope| {
        scope.spawn(move || send.send(session.read("data", source).unwrap()).unwrap());
        let value = receive.recv().unwrap();
        assert_eq!(
            session.emit(value, &stale_integrity),
            Err(Refusal::Integrity)
        );
        assert_eq!(
            session.emit(value, &missing_compartment),
            Err(Refusal::Confidentiality(ConfidentialityError::AccessDenied))
        );
        assert_eq!(session.state.lock().unwrap().committed, ["before"]);
        session.emit(value, &allowed).unwrap();
    });
    assert_eq!(session.state.lock().unwrap().committed, ["before", "data"]);
}
