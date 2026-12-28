use swarm_protection_contract::effect_ordering::{
    reconcile_independent_effect, AgreementBinding, IndependentLedgerEntry, ReconcileVerdict,
};

/// Reconciliation describes the observed effect. It grants no replay authority.
#[test]
fn nonempty_observation_window_requires_completeness() {
    let expected = AgreementBinding {
        intent_id: "intent-red01".into(),
        action_digest: "a".repeat(128),
        attempt_id: "attempt-red01".into(),
        authority_version: 1,
        sink_id: "inert-sink".into(),
        parameters_digest: "b".repeat(128),
    };
    let exact = IndependentLedgerEntry {
        seq: 11,
        intent_id: expected.intent_id.clone(),
        action_digest: expected.action_digest.clone(),
        attempt_id: expected.attempt_id.clone(),
        authority_version: expected.authority_version,
        sink_id: expected.sink_id.clone(),
        parameters_digest: expected.parameters_digest.clone(),
    };
    let foreign = IndependentLedgerEntry {
        seq: 10,
        intent_id: "other-intent".into(),
        ..exact.clone()
    };
    let ledger = [foreign, exact];

    // Keep the ledger fixed. Only completeness changes between each pair of calls.
    for (before, after, complete_verdict) in [
        (9, 12, ReconcileVerdict::CommittedExact),
        (10, 11, ReconcileVerdict::CommittedExact),     // At the inclusive end.
        (11, 12, ReconcileVerdict::RefusedOutOfWindow), // At the exclusive start.
        (9, 10, ReconcileVerdict::RefusedOutOfWindow),  // One past the end.
    ] {
        assert_eq!(
            reconcile_independent_effect(&expected, before, after, &ledger, false),
            Ok(ReconcileVerdict::UnknownIncompleteObservation),
            "incomplete ({before}, {after}]"
        );
        assert_eq!(
            reconcile_independent_effect(&expected, before, after, &ledger, true),
            Ok(complete_verdict),
            "complete ({before}, {after}]"
        );
    }

    let foreign_only = &ledger[..1];
    assert_eq!(
        reconcile_independent_effect(&expected, 9, 12, foreign_only, false),
        Ok(ReconcileVerdict::UnknownIncompleteObservation)
    );
    assert_eq!(
        reconcile_independent_effect(&expected, 9, 12, foreign_only, true),
        Ok(ReconcileVerdict::AbsentVerified)
    );
}
