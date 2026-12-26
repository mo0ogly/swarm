//! End-to-end deterministic verification suite for `SWARM-APEX-HAMADA-R1`
//! (lots A1, A2, A3, and A4).
//!
//! Covers:
//! - A1: Local pinned hybrid cryptographic identity (`ed25519+ml-dsa-65`),
//!   separation between SHA3-512 content digest, authorship, freshness, and
//!   current scope closure authority (SPIFFE explicitly deferred).
//! - A2: Valid control closure, accepted replay (zero duplicate business effect),
//!   durable post-relay refusal persisted outside any rolled-back closure
//!   transaction, repeated presentation of refused proposal (`ReplayRefused`),
//!   payload conflict under recorded ID (`Conflict` for both accepted and
//!   refused IDs), persistence across SQLite close/reopen, and real
//!   `planning_decision::fence` bridge.
//! - A3: Single logical evidence piece preserved on double late arrival,
//!   separation of conservation, internal engine acknowledgement, authorized
//!   deputy read vs unauthorized/revoked reader refusal (zero bytes disclosed),
//!   interrupted delivery persisting `Unknown` across reopen, reconciliation
//!   against an existing deputy receipt (zero duplicate delivery), and resumed
//!   delivery when absent (zero loss).
//! - A4: Common-window stale-proposal ratio (`None` when 0 evaluated, separate
//!   counters for received-without-verdict, duplicate replays, conflicts, and
//!   non-stale refusals) and relay-to-first-verified-receipt delay (unreceipted
//!   handovers listed separately without zero delay, internal ack excluded from
//!   verified receipts, negative clock anomalies isolated).

use std::{
    collections::{BTreeMap, BTreeSet},
    error::Error as _,
    path::PathBuf,
};
use swarm_engine::{
    observe_work_planning_fence, sha3_512_hex, BusinessRecipient, DecisionProposalEnvelope,
    DeputyInboxWitness, DeputyReceiptEnvelope, EvidencePieceDelivery, EvidenceReadEnvelope,
    HandoverDeliveryState, HandoverReconcileResult, LateDecisionRelayStore,
    LocalIdentityRegistry, LocalPrincipalIdentity, PlanningRequest, PlanningScope, PlanningState,
    ProposalAction, ProposalOutcome, RecordedVerdict, RefusalReason, ScopeState,
    SignedDecisionProposal, SignedDeputyReceipt, SignedReadRequest, Work,
    PROPOSAL_ENVELOPE_SCHEMA_VERSION,
};
use swarm_hybrid_signature::SigningKey;

/// Independent external business recipient ledger kept completely outside the
/// engine SQLite store so tests assert internal state and real recipient effects
/// separately.
#[derive(Default)]
struct IndependentRecipientLedger {
    closures: Vec<(String, String, String, i64)>,
    fail_next: Option<String>,
}

impl IndependentRecipientLedger {
    fn closure_count(&self, work_id: &str, scope_id: &str) -> usize {
        self.closures
            .iter()
            .filter(|(w, s, _, _)| w == work_id && s == scope_id)
            .count()
    }
}

impl BusinessRecipient for IndependentRecipientLedger {
    fn apply_scope_closure(
        &mut self,
        work_id: &str,
        scope_id: &str,
        proposal_id: &str,
        generation: i64,
    ) -> Result<(), String> {
        if let Some(err) = self.fail_next.take() {
            return Err(err);
        }
        self.closures.push((
            work_id.to_string(),
            scope_id.to_string(),
            proposal_id.to_string(),
            generation,
        ));
        Ok(())
    }
}

/// Independent deputy inbox simulator supporting:
/// - normal delivery + signed hybrid receipt,
/// - drop BEFORE deputy receives the piece (resume must deliver once),
/// - drop AFTER deputy receives the piece before receipt reaches engine
///   (reconciliation must recover the existing receipt with zero duplicate delivery).
struct SimulatedDeputyInbox {
    deputy_id: String,
    deputy_key: SigningKey,
    received_at: String,
    drop_before_receive_once: bool,
    drop_after_receive_once: bool,
    delivery_attempts: usize,
    distinct_pieces_stored: BTreeSet<String>,
    stored_receipts: BTreeMap<String, SignedDeputyReceipt>,
}

impl SimulatedDeputyInbox {
    fn new(deputy_id: &str, deputy_key: SigningKey, received_at: &str) -> Self {
        Self {
            deputy_id: deputy_id.to_string(),
            deputy_key,
            received_at: received_at.to_string(),
            drop_before_receive_once: false,
            drop_after_receive_once: false,
            delivery_attempts: 0,
            distinct_pieces_stored: BTreeSet::new(),
            stored_receipts: BTreeMap::new(),
        }
    }

    fn sign_receipt(&self, piece: &EvidencePieceDelivery) -> SignedDeputyReceipt {
        let env = DeputyReceiptEnvelope {
            receipt_id: format!("rcpt-{}", piece.piece_id),
            piece_id: piece.piece_id.clone(),
            work_id: piece.work_id.clone(),
            scope_id: piece.scope_id.clone(),
            relay_generation: piece.relay_generation,
            evidence_digest: piece.evidence_digest.clone(),
            deputy_principal_id: self.deputy_id.clone(),
            received_at: self.received_at.clone(),
        };
        SignedDeputyReceipt::sign(env, &self.deputy_key).expect("sign deputy receipt")
    }
}

impl DeputyInboxWitness for SimulatedDeputyInbox {
    fn find_verified_receipt(
        &self,
        piece_id: &str,
    ) -> Result<Option<SignedDeputyReceipt>, String> {
        Ok(self.stored_receipts.get(piece_id).cloned())
    }

    fn deliver_evidence_piece(
        &mut self,
        piece: &EvidencePieceDelivery,
    ) -> Result<SignedDeputyReceipt, String> {
        self.delivery_attempts += 1;
        if self.drop_before_receive_once {
            self.drop_before_receive_once = false;
            return Err("simulated-network-drop-before-deputy-receive".into());
        }
        self.distinct_pieces_stored.insert(piece.piece_id.clone());
        let receipt = self.sign_receipt(piece);
        self.stored_receipts
            .insert(piece.piece_id.clone(), receipt.clone());
        if self.drop_after_receive_once {
            self.drop_after_receive_once = false;
            return Err("simulated-network-drop-after-deputy-receive-before-ack".into());
        }
        Ok(receipt)
    }
}

fn key(seed: u8) -> SigningKey {
    SigningKey::from_master_seed(&[seed; 32])
}

fn setup_registry() -> (LocalIdentityRegistry, SigningKey, SigningKey, SigningKey) {
    let old_key = key(11);
    let deputy_key = key(22);
    let outsider_key = key(33);
    let mut registry = LocalIdentityRegistry::new();
    registry
        .register(LocalPrincipalIdentity::new("holder-old", old_key.verifying_key()).unwrap())
        .unwrap();
    registry
        .register(LocalPrincipalIdentity::new("deputy-new", deputy_key.verifying_key()).unwrap())
        .unwrap();
    registry
        .register(LocalPrincipalIdentity::new("outsider-bob", outsider_key.verifying_key()).unwrap())
        .unwrap();
    (registry, old_key, deputy_key, outsider_key)
}

fn db_path(dir: &tempfile::TempDir) -> PathBuf {
    dir.path().join("hamada-late-decision.sqlite3")
}

fn make_proposal(
    proposal_id: &str,
    work_id: &str,
    scope_id: &str,
    author: &str,
    generation: i64,
    scope_revision: i64,
    evidence: &[u8],
    expires_at: &str,
    signer: &SigningKey,
) -> SignedDecisionProposal {
    let envelope = DecisionProposalEnvelope {
        schema_version: PROPOSAL_ENVELOPE_SCHEMA_VERSION,
        proposal_id: proposal_id.into(),
        work_id: work_id.into(),
        scope_id: scope_id.into(),
        author_principal_id: author.into(),
        generation,
        scope_revision,
        action: ProposalAction::CloseScope,
        evidence_digest: sha3_512_hex(evidence),
        expires_at: expires_at.into(),
        reason: "Close scope after verification".into(),
    };
    SignedDecisionProposal::sign(envelope, signer).expect("sign proposal")
}

#[test]
fn hamada_a1_local_identity_digest_signature_freshness_and_authority_separation() {
    let tmp = tempfile::tempdir().expect("isolated temp dir");
    let path = db_path(&tmp);
    let (registry, old_key, deputy_key, outsider_key) = setup_registry();
    let mut store = LateDecisionRelayStore::open(&path).unwrap();
    let mut recipient = IndependentRecipientLedger::default();

    store
        .register_scope("work-a1", "scope-1", "holder-old", 1, 1, true)
        .unwrap();

    // 1. Tampered evidence bytes under valid signature (digest mismatch) -> refused, 0 closure.
    let original_evidence = b"evidence-original-v1";
    let p_tampered = make_proposal(
        "prop-a1-tampered",
        "work-a1",
        "scope-1",
        "holder-old",
        1,
        1,
        original_evidence,
        "2026-12-25T02:00:00Z",
        &old_key,
    );
    let out = store
        .submit_proposal(
            &p_tampered,
            b"evidence-modified-after-sign",
            "2026-12-25T01:00:00Z",
            &registry,
            &mut recipient,
        )
        .unwrap();
    assert_eq!(
        out,
        ProposalOutcome::Refused {
            proposal_id: "prop-a1-tampered".into(),
            reason: RefusalReason::EvidenceDigestMismatch,
            observed_generation: 1,
            current_generation: 1,
            evidence_piece_id: None,
        }
    );
    assert_eq!(recipient.closure_count("work-a1", "scope-1"), 0);

    // 2. Valid SHA3-512 digest alone with corrupted signature -> refused (digest != authorship).
    let mut p_bad_sig = make_proposal(
        "prop-a1-badsig",
        "work-a1",
        "scope-1",
        "holder-old",
        1,
        1,
        original_evidence,
        "2026-12-25T02:00:00Z",
        &old_key,
    );
    p_bad_sig.signature_bytes[0] ^= 0xff;
    let out = store
        .submit_proposal(
            &p_bad_sig,
            original_evidence,
            "2026-12-25T01:01:00Z",
            &registry,
            &mut recipient,
        )
        .unwrap();
    assert!(matches!(
        out,
        ProposalOutcome::Refused {
            reason: RefusalReason::SignatureInvalid,
            evidence_piece_id: None,
            ..
        }
    ));
    assert_eq!(recipient.closure_count("work-a1", "scope-1"), 0);

    // 3. Valid hybrid signature from known local principal WITHOUT authority -> refused
    //    (verified identity != business right to close).
    let p_unauthorized = make_proposal(
        "prop-a1-unauth",
        "work-a1",
        "scope-1",
        "outsider-bob",
        1,
        1,
        original_evidence,
        "2026-12-25T02:00:00Z",
        &outsider_key,
    );
    let out = store
        .submit_proposal(
            &p_unauthorized,
            original_evidence,
            "2026-12-25T01:02:00Z",
            &registry,
            &mut recipient,
        )
        .unwrap();
    assert!(matches!(
        out,
        ProposalOutcome::Refused {
            reason: RefusalReason::UnauthorizedHolder,
            evidence_piece_id: None,
            ..
        }
    ));
    assert_eq!(recipient.closure_count("work-a1", "scope-1"), 0);

    // 4. Unknown / unpinned principal -> refused.
    let unknown_key = key(99);
    let p_unknown = make_proposal(
        "prop-a1-unknown",
        "work-a1",
        "scope-1",
        "ghost-agent",
        1,
        1,
        original_evidence,
        "2026-12-25T02:00:00Z",
        &unknown_key,
    );
    let out = store
        .submit_proposal(
            &p_unknown,
            original_evidence,
            "2026-12-25T01:03:00Z",
            &registry,
            &mut recipient,
        )
        .unwrap();
    assert!(matches!(
        out,
        ProposalOutcome::Refused {
            reason: RefusalReason::UnknownPrincipal,
            evidence_piece_id: None,
            ..
        }
    ));

    // 5. Expired decision at exact boundary (evaluated_at == expires_at) -> refused.
    let p_expired = make_proposal(
        "prop-a1-expired",
        "work-a1",
        "scope-1",
        "holder-old",
        1,
        1,
        original_evidence,
        "2026-12-25T01:04:00Z",
        &old_key,
    );
    let out = store
        .submit_proposal(
            &p_expired,
            original_evidence,
            "2026-12-25T01:04:00Z",
            &registry,
            &mut recipient,
        )
        .unwrap();
    assert!(matches!(
        out,
        ProposalOutcome::Refused {
            reason: RefusalReason::ProposalExpired,
            evidence_piece_id: None,
            ..
        }
    ));
    assert_eq!(recipient.closure_count("work-a1", "scope-1"), 0);

    // 6. Current holder lacking explicit close permission (`can_close == false`) -> refused.
    store
        .register_scope("work-a1", "scope-ro", "deputy-new", 1, 1, false)
        .unwrap();
    let p_no_close_right = make_proposal(
        "prop-a1-no-close",
        "work-a1",
        "scope-ro",
        "deputy-new",
        1,
        1,
        original_evidence,
        "2026-12-25T02:00:00Z",
        &deputy_key,
    );
    let out = store
        .submit_proposal(
            &p_no_close_right,
            original_evidence,
            "2026-12-25T01:04:30Z",
            &registry,
            &mut recipient,
        )
        .unwrap();
    assert!(matches!(
        out,
        ProposalOutcome::Refused {
            reason: RefusalReason::UnauthorizedHolder,
            ..
        }
    ));
    assert_eq!(recipient.closure_count("work-a1", "scope-ro"), 0);

    // 7. Valid control decision by current authorized holder -> Accepted, 1 closure.
    let p_valid = make_proposal(
        "prop-a1-valid",
        "work-a1",
        "scope-1",
        "holder-old",
        1,
        1,
        original_evidence,
        "2026-12-25T02:00:00Z",
        &old_key,
    );
    let out = store
        .submit_proposal(
            &p_valid,
            original_evidence,
            "2026-12-25T01:05:00Z",
            &registry,
            &mut recipient,
        )
        .unwrap();
    assert_eq!(
        out,
        ProposalOutcome::Accepted {
            proposal_id: "prop-a1-valid".into(),
            scope_state: ScopeState::Closed,
            generation: 1,
        }
    );
    assert_eq!(recipient.closure_count("work-a1", "scope-1"), 1);
    assert_eq!(
        store.scope_mandate("work-a1", "scope-1").unwrap().unwrap().state,
        ScopeState::Closed
    );
}

#[test]
fn hamada_a2_valid_control_accepted_replay_durable_refusal_replay_and_conflicts() {
    let tmp = tempfile::tempdir().expect("isolated temp dir");
    let path = db_path(&tmp);
    let (registry, old_key, _deputy_key, _outsider_key) = setup_registry();
    let mut recipient = IndependentRecipientLedger::default();

    // Control scope: valid closure + accepted replay + conflict on accepted ID.
    {
        let mut store = LateDecisionRelayStore::open(&path).unwrap();
        store
            .register_scope("work-a2", "scope-ctrl", "holder-old", 1, 1, true)
            .unwrap();
        let evidence = b"control-closure-proof";
        let proposal = make_proposal(
            "prop-ctrl-1",
            "work-a2",
            "scope-ctrl",
            "holder-old",
            1,
            1,
            evidence,
            "2026-12-25T03:00:00Z",
            &old_key,
        );
        let first = store
            .submit_proposal(&proposal, evidence, "2026-12-25T01:00:00Z", &registry, &mut recipient)
            .unwrap();
        assert_eq!(
            first,
            ProposalOutcome::Accepted {
                proposal_id: "prop-ctrl-1".into(),
                scope_state: ScopeState::Closed,
                generation: 1,
            }
        );
        assert_eq!(recipient.closure_count("work-a2", "scope-ctrl"), 1);

        // Exact replay of accepted decision -> ReplayAccepted, still 1 closure.
        let replay = store
            .submit_proposal(&proposal, evidence, "2026-12-25T01:01:00Z", &registry, &mut recipient)
            .unwrap();
        assert_eq!(
            replay,
            ProposalOutcome::ReplayAccepted {
                proposal_id: "prop-ctrl-1".into(),
                scope_state: ScopeState::Closed,
                generation: 1,
            }
        );
        assert_eq!(recipient.closure_count("work-a2", "scope-ctrl"), 1);

        // Modified content under same accepted proposal_id -> Conflict, still 1 closure.
        let modified_evidence = b"control-closure-proof-MUTATED";
        let conflict_prop = make_proposal(
            "prop-ctrl-1",
            "work-a2",
            "scope-ctrl",
            "holder-old",
            1,
            1,
            modified_evidence,
            "2026-12-25T03:00:00Z",
            &old_key,
        );
        let conflict = store
            .submit_proposal(
                &conflict_prop,
                modified_evidence,
                "2026-12-25T01:02:00Z",
                &registry,
                &mut recipient,
            )
            .unwrap();
        assert_eq!(
            conflict,
            ProposalOutcome::Conflict {
                proposal_id: "prop-ctrl-1".into(),
                existing_verdict: RecordedVerdict::Accepted,
            }
        );
        assert_eq!(recipient.closure_count("work-a2", "scope-ctrl"), 1);
    }

    // Relayed scope: pre-relay proposal arrives TWICE after relay with new evidence,
    // plus DB close/reopen between presentations, plus conflict on refused ID!
    let new_evidence = b"late-soc-forensic-log-new-evidence";
    let pre_relay_proposal = make_proposal(
        "prop-late-1",
        "work-a2",
        "scope-relayed",
        "holder-old",
        1,
        1,
        new_evidence,
        "2026-12-25T03:00:00Z",
        &old_key,
    );

    let first_piece_id = {
        let mut store = LateDecisionRelayStore::open(&path).unwrap();
        store
            .register_scope("work-a2", "scope-relayed", "holder-old", 1, 1, true)
            .unwrap();
        store
            .relay_scope_mandate(
                "work-a2",
                "scope-relayed",
                "deputy-new",
                true,
                "2026-12-25T01:10:00Z",
                &[],
            )
            .unwrap();

        let first = store
            .submit_proposal(
                &pre_relay_proposal,
                new_evidence,
                "2026-12-25T01:11:00Z",
                &registry,
                &mut recipient,
            )
            .unwrap();
        match first {
            ProposalOutcome::Refused {
                proposal_id,
                reason,
                observed_generation,
                current_generation,
                evidence_piece_id,
            } => {
                assert_eq!(proposal_id, "prop-late-1");
                assert_eq!(reason, RefusalReason::StaleGeneration);
                assert_eq!(observed_generation, 1);
                assert_eq!(current_generation, 2);
                evidence_piece_id.expect("evidence piece preserved on first late refusal")
            }
            other => panic!("expected Refused, got {other:?}"),
        }
    };

    // Reopen fresh SQLite connection from disk: prove refusal survived close/reopen!
    {
        let mut store = LateDecisionRelayStore::open(&path).unwrap();
        assert_eq!(
            store
                .scope_mandate("work-a2", "scope-relayed")
                .unwrap()
                .unwrap()
                .state,
            ScopeState::Open
        );
        assert_eq!(recipient.closure_count("work-a2", "scope-relayed"), 0);

        // Second presentation of the exact same stale proposal -> ReplayRefused,
        // same single logical piece ID, zero closure, zero duplicate piece.
        let second = store
            .submit_proposal(
                &pre_relay_proposal,
                new_evidence,
                "2026-12-25T01:12:00Z",
                &registry,
                &mut recipient,
            )
            .unwrap();
        assert_eq!(
            second,
            ProposalOutcome::ReplayRefused {
                proposal_id: "prop-late-1".into(),
                reason: RefusalReason::StaleGeneration,
                observed_generation: 1,
                current_generation: 2,
                evidence_piece_id: Some(first_piece_id.clone()),
            }
        );
        assert_eq!(recipient.closure_count("work-a2", "scope-relayed"), 0);
        let pieces = store
            .list_evidence_pieces_for_scope("work-a2", "scope-relayed")
            .unwrap();
        assert_eq!(pieces.len(), 1);
        assert_eq!(pieces[0].piece_id, first_piece_id);

        // Modified content under the SAME refused proposal_id -> Conflict preserving original refusal!
        let altered = b"late-soc-forensic-log-ALTERED";
        let altered_prop = make_proposal(
            "prop-late-1",
            "work-a2",
            "scope-relayed",
            "holder-old",
            1,
            1,
            altered,
            "2026-12-25T03:00:00Z",
            &old_key,
        );
        let conflict = store
            .submit_proposal(
                &altered_prop,
                altered,
                "2026-12-25T01:13:00Z",
                &registry,
                &mut recipient,
            )
            .unwrap();
        assert_eq!(
            conflict,
            ProposalOutcome::Conflict {
                proposal_id: "prop-late-1".into(),
                existing_verdict: RecordedVerdict::Refused(RefusalReason::StaleGeneration),
            }
        );
        assert_eq!(recipient.closure_count("work-a2", "scope-relayed"), 0);
        assert_eq!(
            store
                .list_evidence_pieces_for_scope("work-a2", "scope-relayed")
                .unwrap()
                .len(),
            1
        );

        // Recipient failure rolls back acceptance cleanly without falsely marking closed.
        store
            .register_scope("work-a2", "scope-fail-rec", "holder-old", 1, 1, true)
            .unwrap();
        recipient.fail_next = Some("recipient-unavailable".into());
        let fail_prop = make_proposal(
            "prop-rec-fail",
            "work-a2",
            "scope-fail-rec",
            "holder-old",
            1,
            1,
            b"ev",
            "2026-12-25T03:00:00Z",
            &old_key,
        );
        let err = store
            .submit_proposal(
                &fail_prop,
                b"ev",
                "2026-12-25T01:14:00Z",
                &registry,
                &mut recipient,
            )
            .unwrap_err();
        assert_eq!(err.code(), "late-decision-recipient-failed");
        assert_eq!(
            store
                .scope_mandate("work-a2", "scope-fail-rec")
                .unwrap()
                .unwrap()
                .state,
            ScopeState::Open
        );
        assert_eq!(recipient.closure_count("work-a2", "scope-fail-rec"), 0);
    }
}

#[test]
fn hamada_a2_real_work_planning_fence_bridge_refuses_stale_holder_without_mutating_work() {
    let mut work = Work {
        id: "work-fence".into(),
        revision: 2,
        ..Default::default()
    };
    work.planning = Some(Box::new(PlanningState {
        scopes: Some(vec![PlanningScope {
            id: "root".into(),
            revision: 2,
            state: "claimed".into(),
            holder: "deputy-new".into(),
            generation: 2,
            lease_until: "2026-12-25T02:00:00Z".into(),
            ..Default::default()
        }]),
        ..Default::default()
    }));

    let stale_request = PlanningRequest {
        schema_version: 1,
        event_id: "ev-stale-close".into(),
        scope: "root".into(),
        scope_revision: 2,
        holder: "holder-old".into(),
        generation: 1,
        reason: "late close from superseded holder".into(),
        ..Default::default()
    };
    let err = observe_work_planning_fence(&work, &stale_request, "2026-12-25T01:15:00Z")
        .expect_err("real planning_decision::fence must refuse superseded holder");
    assert_eq!(err.code(), "stale_lease");
    assert!(err.source().is_some(), "original AgentLaunchError cause must be preserved");

    // Current deputy passes the real fence.
    let deputy_request = PlanningRequest {
        schema_version: 1,
        event_id: "ev-deputy-close".into(),
        scope: "root".into(),
        scope_revision: 2,
        holder: "deputy-new".into(),
        generation: 2,
        reason: "current deputy action".into(),
        ..Default::default()
    };
    observe_work_planning_fence(&work, &deputy_request, "2026-12-25T01:15:00Z")
        .expect("current deputy passes real planning_decision::fence");
}

#[test]
fn hamada_a3_handover_access_control_internal_ack_interruption_reconcile_and_resume() {
    let tmp = tempfile::tempdir().expect("isolated temp dir");
    let path = db_path(&tmp);
    let (registry, old_key, deputy_key, outsider_key) = setup_registry();
    let mut recipient = IndependentRecipientLedger::default();

    let evidence_a = b"piece-A-forensic-attachment";
    let evidence_b = b"piece-B-forensic-attachment";

    let (piece_a_id, piece_b_id) = {
        let mut store = LateDecisionRelayStore::open(&path).unwrap();
        store
            .register_scope("work-a3", "scope-a", "holder-old", 1, 1, true)
            .unwrap();
        store
            .relay_scope_mandate(
                "work-a3",
                "scope-a",
                "deputy-new",
                true,
                "2026-12-25T01:00:00Z",
                &[],
            )
            .unwrap();
        store
            .register_scope("work-a3", "scope-b", "holder-old", 1, 1, true)
            .unwrap();
        store
            .relay_scope_mandate(
                "work-a3",
                "scope-b",
                "deputy-new",
                true,
                "2026-12-25T01:00:00Z",
                &[],
            )
            .unwrap();

        let p_a = make_proposal(
            "prop-a3-a",
            "work-a3",
            "scope-a",
            "holder-old",
            1,
            1,
            evidence_a,
            "2026-12-25T03:00:00Z",
            &old_key,
        );
        let p_b = make_proposal(
            "prop-a3-b",
            "work-a3",
            "scope-b",
            "holder-old",
            1,
            1,
            evidence_b,
            "2026-12-25T03:00:00Z",
            &old_key,
        );
        let id_a = match store
            .submit_proposal(&p_a, evidence_a, "2026-12-25T01:01:00Z", &registry, &mut recipient)
            .unwrap()
        {
            ProposalOutcome::Refused {
                evidence_piece_id: Some(pid),
                ..
            } => pid,
            other => panic!("expected preserved piece for scope-a, got {other:?}"),
        };
        let id_b = match store
            .submit_proposal(&p_b, evidence_b, "2026-12-25T01:01:00Z", &registry, &mut recipient)
            .unwrap()
        {
            ProposalOutcome::Refused {
                evidence_piece_id: Some(pid),
                ..
            } => pid,
            other => panic!("expected preserved piece for scope-b, got {other:?}"),
        };

        // Internal acknowledgement does NOT promote delivery_state to ReceiptVerified!
        let acked = store
            .record_internal_ack(&id_a, "2026-12-25T01:01:10Z")
            .unwrap();
        assert_eq!(acked.delivery_state, HandoverDeliveryState::Preserved);
        assert_eq!(acked.internal_ack_at.as_deref(), Some("2026-12-25T01:01:10Z"));
        assert!(acked.receipt_verified_at.is_none());

        // Access control on read:
        // (i) Outsider refused, zero bytes disclosed.
        let outsider_read = SignedReadRequest::sign(
            EvidenceReadEnvelope {
                piece_id: id_a.clone(),
                work_id: "work-a3".into(),
                scope_id: "scope-a".into(),
                reader_principal_id: "outsider-bob".into(),
                requested_at: "2026-12-25T01:01:20Z".into(),
            },
            &outsider_key,
        )
        .unwrap();
        let err = store.read_evidence_piece(&outsider_read, &registry).unwrap_err();
        assert_eq!(err.code(), "reader-not-authorized-for-current-generation");

        // (ii) Superseded former holder ALSO refused on post-relay generation!
        let old_holder_read = SignedReadRequest::sign(
            EvidenceReadEnvelope {
                piece_id: id_a.clone(),
                work_id: "work-a3".into(),
                scope_id: "scope-a".into(),
                reader_principal_id: "holder-old".into(),
                requested_at: "2026-12-25T01:01:25Z".into(),
            },
            &old_key,
        )
        .unwrap();
        let err = store
            .read_evidence_piece(&old_holder_read, &registry)
            .unwrap_err();
        assert_eq!(err.code(), "reader-not-authorized-for-current-generation");

        // (iii) Authorized deputy succeeds, gets exact bytes + verified digest;
        //       reading STILL does NOT mark ReceiptVerified!
        let deputy_read = SignedReadRequest::sign(
            EvidenceReadEnvelope {
                piece_id: id_a.clone(),
                work_id: "work-a3".into(),
                scope_id: "scope-a".into(),
                reader_principal_id: "deputy-new".into(),
                requested_at: "2026-12-25T01:01:30Z".into(),
            },
            &deputy_key,
        )
        .unwrap();
        let read_ok = store.read_evidence_piece(&deputy_read, &registry).unwrap();
        assert_eq!(read_ok.evidence_bytes, evidence_a);
        assert_eq!(read_ok.record.delivery_state, HandoverDeliveryState::Preserved);

        let audit = store.evidence_read_audit(&id_a).unwrap();
        assert_eq!(audit.len(), 3);
        assert!(!audit[0].authorized);
        assert!(!audit[1].authorized);
        assert!(audit[2].authorized);
        assert_eq!(audit[2].reader_principal_id, "deputy-new");

        (id_a, id_b)
    };

    // Scenario A (scope-a): Interruption AFTER deputy received piece, BEFORE ack returned.
    // Must persist `Unknown` across DB reopen, then reconcile with ZERO duplicate delivery!
    let mut inbox_a = SimulatedDeputyInbox::new(
        "deputy-new",
        key(22),
        "2026-12-25T01:02:00Z",
    );
    inbox_a.drop_after_receive_once = true;
    {
        let mut store = LateDecisionRelayStore::open(&path).unwrap();
        let err = store
            .reconcile_or_resume_handover(
                &piece_a_id,
                "deputy-new",
                &mut inbox_a,
                &registry,
                "2026-12-25T01:02:00Z",
            )
            .unwrap_err();
        assert_eq!(err.code(), "late-decision-handover-witness-failed");
        assert_eq!(inbox_a.delivery_attempts, 1);
    }
    // Reopen from disk: `Unknown` MUST survive close/reopen!
    {
        let mut store = LateDecisionRelayStore::open(&path).unwrap();
        let rec = store.evidence_piece(&piece_a_id).unwrap().unwrap();
        assert_eq!(rec.delivery_state, HandoverDeliveryState::Unknown);
        assert!(rec.receipt_verified_at.is_none());

        let reconciled = store
            .reconcile_or_resume_handover(
                &piece_a_id,
                "deputy-new",
                &mut inbox_a,
                &registry,
                "2026-12-25T01:03:00Z",
            )
            .unwrap();
        assert!(matches!(
            reconciled,
            HandoverReconcileResult::ReconciledExistingReceipt(ref r)
                if r.delivery_state == HandoverDeliveryState::ReceiptVerified
                    && r.receipt_deputy_id.as_deref() == Some("deputy-new")
                    && r.receipt_verified_at.as_deref() == Some("2026-12-25T01:02:00Z")
        ));
        // Zero duplicate delivery on reconciliation!
        assert_eq!(inbox_a.delivery_attempts, 1);
        assert_eq!(inbox_a.distinct_pieces_stored.len(), 1);

        // Subsequent call is idempotent no-op.
        let again = store
            .reconcile_or_resume_handover(
                &piece_a_id,
                "deputy-new",
                &mut inbox_a,
                &registry,
                "2026-12-25T01:04:00Z",
            )
            .unwrap();
        assert!(matches!(again, HandoverReconcileResult::AlreadyVerified(_)));
        assert_eq!(inbox_a.delivery_attempts, 1);
    }

    // Scenario B (scope-b): Interruption BEFORE deputy received piece.
    // Must persist `Unknown` across DB reopen, then resume ONCE with ZERO loss!
    let mut inbox_b = SimulatedDeputyInbox::new(
        "deputy-new",
        key(22),
        "2026-12-25T01:05:00Z",
    );
    inbox_b.drop_before_receive_once = true;
    {
        let mut store = LateDecisionRelayStore::open(&path).unwrap();
        let err = store
            .reconcile_or_resume_handover(
                &piece_b_id,
                "deputy-new",
                &mut inbox_b,
                &registry,
                "2026-12-25T01:02:30Z",
            )
            .unwrap_err();
        assert_eq!(err.code(), "late-decision-handover-witness-failed");
        assert_eq!(inbox_b.distinct_pieces_stored.len(), 0);
    }
    {
        let mut store = LateDecisionRelayStore::open(&path).unwrap();
        assert_eq!(
            store.evidence_piece(&piece_b_id).unwrap().unwrap().delivery_state,
            HandoverDeliveryState::Unknown
        );
        let resumed = store
            .reconcile_or_resume_handover(
                &piece_b_id,
                "deputy-new",
                &mut inbox_b,
                &registry,
                "2026-12-25T01:05:00Z",
            )
            .unwrap();
        assert!(matches!(
            resumed,
            HandoverReconcileResult::ResumedAndVerified(ref r)
                if r.delivery_state == HandoverDeliveryState::ReceiptVerified
                    && r.receipt_verified_at.as_deref() == Some("2026-12-25T01:05:00Z")
        ));
        assert_eq!(inbox_b.delivery_attempts, 2);
        assert_eq!(inbox_b.distinct_pieces_stored.len(), 1);
    }
}

#[test]
fn hamada_a4_window_metrics_undefined_ratio_distinct_counts_unreceipted_and_clock_anomalies() {
    let tmp = tempfile::tempdir().expect("isolated temp dir");
    let path = db_path(&tmp);
    let (registry, old_key, deputy_key, outsider_key) = setup_registry();
    let mut store = LateDecisionRelayStore::open(&path).unwrap();
    let mut recipient = IndependentRecipientLedger::default();

    // 1. Inverted window refused explicitly (never silent empty metrics).
    let err = store
        .compute_window_metrics("2026-12-25T02:00:00Z", "2026-12-25T01:00:00Z")
        .unwrap_err();
    assert_eq!(err.code(), "metrics-window-inverted");

    // 2. Empty window: stale_ratio MUST be None (never 0.0), delay stats MUST be None!
    store
        .record_proposal_received("prop-pending-only", "work-a4", "s1", "2026-12-25T01:00:05Z")
        .unwrap();
    let empty_metrics = store
        .compute_window_metrics("2026-12-25T01:00:00Z", "2026-12-25T02:00:00Z")
        .unwrap();
    assert_eq!(empty_metrics.stale_proposals.distinct_evaluated, 0);
    assert_eq!(empty_metrics.stale_proposals.distinct_stale, 0);
    assert_eq!(empty_metrics.stale_proposals.stale_ratio, None);
    assert_eq!(empty_metrics.stale_proposals.received_without_verdict, 1);
    assert_eq!(empty_metrics.relay_receipts.min_delay_ms, None);
    assert_eq!(empty_metrics.relay_receipts.max_delay_ms, None);
    assert_eq!(empty_metrics.relay_receipts.mean_delay_ms, None);

    // 3. Populate controlled distinct proposals in [01:00:00Z, 02:00:00Z):
    //    - 1 accepted (+ 1 replay_accepted + 1 conflict)
    //    - 1 non-stale refusal (outsider unauthorized)
    //    - 2 stale post-relay refusals (+ 1 replay_refused + 1 conflict):
    //      * piece 1: verified receipt at +12_500 ms
    //      * piece 2: internal ack ONLY (unreceipted -> must NOT get 0 ms delay!)
    //    - 1 stale post-relay refusal whose receipt timestamp precedes transferred_at (clock anomaly!)
    store.register_scope("work-a4", "s-ok", "holder-old", 1, 1, true).unwrap();
    let p_ok = make_proposal(
        "prop-ok",
        "work-a4",
        "s-ok",
        "holder-old",
        1,
        1,
        b"ok-ev",
        "2026-12-25T03:00:00Z",
        &old_key,
    );
    store
        .submit_proposal(&p_ok, b"ok-ev", "2026-12-25T01:05:00Z", &registry, &mut recipient)
        .unwrap();
    // Replay accepted + conflict on accepted.
    store
        .submit_proposal(&p_ok, b"ok-ev", "2026-12-25T01:05:30Z", &registry, &mut recipient)
        .unwrap();
    let p_ok_conflict = make_proposal(
        "prop-ok",
        "work-a4",
        "s-ok",
        "holder-old",
        1,
        1,
        b"ok-ev-mutated",
        "2026-12-25T03:00:00Z",
        &old_key,
    );
    store
        .submit_proposal(
            &p_ok_conflict,
            b"ok-ev-mutated",
            "2026-12-25T01:05:45Z",
            &registry,
            &mut recipient,
        )
        .unwrap();

    // Non-stale refusal (unauthorized outsider).
    store.register_scope("work-a4", "s-nonstale", "holder-old", 1, 1, true).unwrap();
    let p_unauth = make_proposal(
        "prop-unauth",
        "work-a4",
        "s-nonstale",
        "outsider-bob",
        1,
        1,
        b"ev-u",
        "2026-12-25T03:00:00Z",
        &outsider_key,
    );
    store
        .submit_proposal(&p_unauth, b"ev-u", "2026-12-25T01:06:00Z", &registry, &mut recipient)
        .unwrap();

    // Relayed scope 1 -> receipt verified at +12_500 ms.
    store.register_scope("work-a4", "s-r1", "holder-old", 1, 1, true).unwrap();
    store
        .relay_scope_mandate("work-a4", "s-r1", "deputy-new", true, "2026-12-25T01:10:00Z", &[])
        .unwrap();
    let p_r1 = make_proposal(
        "prop-r1",
        "work-a4",
        "s-r1",
        "holder-old",
        1,
        1,
        b"ev-r1",
        "2026-12-25T03:00:00Z",
        &old_key,
    );
    let piece_r1 = match store
        .submit_proposal(&p_r1, b"ev-r1", "2026-12-25T01:10:05Z", &registry, &mut recipient)
        .unwrap()
    {
        ProposalOutcome::Refused {
            evidence_piece_id: Some(pid),
            ..
        } => pid,
        other => panic!("expected piece for s-r1, got {other:?}"),
    };
    // Duplicate refused replay + conflict on refused proposal.
    store
        .submit_proposal(&p_r1, b"ev-r1", "2026-12-25T01:10:06Z", &registry, &mut recipient)
        .unwrap();
    let p_r1_conflict = make_proposal(
        "prop-r1",
        "work-a4",
        "s-r1",
        "holder-old",
        1,
        1,
        b"ev-r1-mutated",
        "2026-12-25T03:00:00Z",
        &old_key,
    );
    store
        .submit_proposal(
            &p_r1_conflict,
            b"ev-r1-mutated",
            "2026-12-25T01:10:07Z",
            &registry,
            &mut recipient,
        )
        .unwrap();
    let mut inbox_r1 =
        SimulatedDeputyInbox::new("deputy-new", key(22), "2026-12-25T01:10:12.500Z");
    store
        .reconcile_or_resume_handover(
            &piece_r1,
            "deputy-new",
            &mut inbox_r1,
            &registry,
            "2026-12-25T01:10:12.500Z",
        )
        .unwrap();

    // Relayed scope 2 -> internal ack ONLY (unreceipted).
    store.register_scope("work-a4", "s-r2", "holder-old", 1, 1, true).unwrap();
    store
        .relay_scope_mandate("work-a4", "s-r2", "deputy-new", true, "2026-12-25T01:20:00Z", &[])
        .unwrap();
    let p_r2 = make_proposal(
        "prop-r2",
        "work-a4",
        "s-r2",
        "holder-old",
        1,
        1,
        b"ev-r2",
        "2026-12-25T03:00:00Z",
        &old_key,
    );
    let piece_r2 = match store
        .submit_proposal(&p_r2, b"ev-r2", "2026-12-25T01:20:05Z", &registry, &mut recipient)
        .unwrap()
    {
        ProposalOutcome::Refused {
            evidence_piece_id: Some(pid),
            ..
        } => pid,
        other => panic!("expected piece for s-r2, got {other:?}"),
    };
    store
        .record_internal_ack(&piece_r2, "2026-12-25T01:20:06Z")
        .unwrap();

    // Relayed scope 3 -> clock anomaly (receipt timestamp 500 ms BEFORE transferred_at).
    store.register_scope("work-a4", "s-r3", "holder-old", 1, 1, true).unwrap();
    store
        .relay_scope_mandate("work-a4", "s-r3", "deputy-new", true, "2026-12-25T01:30:00Z", &[])
        .unwrap();
    let p_r3 = make_proposal(
        "prop-r3",
        "work-a4",
        "s-r3",
        "holder-old",
        1,
        1,
        b"ev-r3",
        "2026-12-25T03:00:00Z",
        &old_key,
    );
    let piece_r3 = match store
        .submit_proposal(&p_r3, b"ev-r3", "2026-12-25T01:30:05Z", &registry, &mut recipient)
        .unwrap()
    {
        ProposalOutcome::Refused {
            evidence_piece_id: Some(pid),
            ..
        } => pid,
        other => panic!("expected piece for s-r3, got {other:?}"),
    };
    store
        .begin_handover_delivery(&piece_r3, "deputy-new", "2026-12-25T01:30:06Z")
        .unwrap();
    let rec_r3 = store.evidence_piece(&piece_r3).unwrap().unwrap();
    let skewed_receipt = SignedDeputyReceipt::sign(
        DeputyReceiptEnvelope {
            receipt_id: "rcpt-skewed".into(),
            piece_id: piece_r3.clone(),
            work_id: "work-a4".into(),
            scope_id: "s-r3".into(),
            relay_generation: rec_r3.relay_generation,
            evidence_digest: rec_r3.evidence_digest,
            deputy_principal_id: "deputy-new".into(),
            received_at: "2026-12-25T01:29:59.500Z".into(),
        },
        &deputy_key,
    )
    .unwrap();
    store.confirm_deputy_receipt(&skewed_receipt, &registry).unwrap();

    let metrics = store
        .compute_window_metrics("2026-12-25T01:00:00Z", "2026-12-25T02:00:00Z")
        .unwrap();

    // Distinct evaluated = 5 (prop-ok, prop-unauth, prop-r1, prop-r2, prop-r3).
    // Distinct stale = 3 (prop-r1, prop-r2, prop-r3) -> exact ratio 3/5 = 0.6.
    // Replays (2), conflicts (2), non-stale refusals (1), and pending without verdict (1)
    // are strictly separated from the denominator/numerator!
    assert_eq!(metrics.stale_proposals.distinct_evaluated, 5);
    assert_eq!(metrics.stale_proposals.distinct_stale, 3);
    assert_eq!(metrics.stale_proposals.distinct_accepted, 1);
    assert_eq!(metrics.stale_proposals.distinct_non_stale_refusals, 1);
    assert_eq!(metrics.stale_proposals.received_without_verdict, 1);
    assert_eq!(metrics.stale_proposals.replay_accepted_count, 1);
    assert_eq!(metrics.stale_proposals.replay_refused_count, 1);
    assert_eq!(metrics.stale_proposals.duplicate_replays, 2);
    assert_eq!(metrics.stale_proposals.conflicts, 2);
    assert!((metrics.stale_proposals.stale_ratio.unwrap() - 0.6).abs() < 1e-12);

    // Relay receipt delays:
    // - 1 valid verified delay: 12_500 ms (s-r1)
    // - 1 unreceipted handover (s-r2, has_internal_ack == true, NOT counted as 0 ms!)
    // - 1 clock anomaly (s-r3, raw_delta_ms == -500, NOT clamped to 0 ms!)
    assert_eq!(metrics.relay_receipts.verified_handovers.len(), 1);
    assert_eq!(metrics.relay_receipts.verified_handovers[0].delay_ms, 12_500);
    assert_eq!(metrics.relay_receipts.min_delay_ms, Some(12_500));
    assert_eq!(metrics.relay_receipts.max_delay_ms, Some(12_500));
    assert_eq!(metrics.relay_receipts.mean_delay_ms, Some(12_500.0));

    assert_eq!(metrics.relay_receipts.unreceipted_handovers.len(), 1);
    assert_eq!(metrics.relay_receipts.unreceipted_handovers[0].piece_id, piece_r2);
    assert_eq!(metrics.relay_receipts.unreceipted_handovers[0].delivery_state, "preserved");
    assert!(metrics.relay_receipts.unreceipted_handovers[0].has_internal_ack);

    assert_eq!(metrics.relay_receipts.clock_anomalies.len(), 1);
    assert_eq!(metrics.relay_receipts.clock_anomalies[0].piece_id, piece_r3);
    assert_eq!(metrics.relay_receipts.clock_anomalies[0].raw_delta_ms, -500);
    assert_eq!(
        metrics.relay_receipts.clock_anomalies[0].raw_delta_ns,
        -500_000_000
    );
}

#[test]
fn hamada_review_regressions_deputy_isolation_outsider_nonstale_subms_skew_and_safe_open() {
    let tmp = tempfile::tempdir().expect("isolated temp dir");

    // 1 (Medium #6): Opening a wrong-version DELETE-mode DB must refuse WITHOUT mutating to WAL.
    let v37_path = tmp.path().join("legacy-v37.sqlite3");
    {
        let conn = rusqlite::Connection::open(&v37_path).unwrap();
        conn.execute_batch("PRAGMA journal_mode = DELETE; PRAGMA user_version = 37; CREATE TABLE works(id TEXT);")
            .unwrap();
    }
    let err = LateDecisionRelayStore::open(&v37_path).err().unwrap();
    assert_eq!(err.code(), "late-decision-schema-version-mismatch");
    assert!(!tmp.path().join("legacy-v37.sqlite3-wal").exists());
    {
        let conn = rusqlite::Connection::open(&v37_path).unwrap();
        let mode: String = conn
            .query_row("PRAGMA journal_mode", [], |row| row.get(0))
            .unwrap();
        assert_eq!(mode.to_ascii_lowercase(), "delete");
    }

    // Foreign non-empty DB with user_version == 0 must also refuse without mutating.
    let foreign_path = tmp.path().join("foreign-v0.sqlite3");
    {
        let conn = rusqlite::Connection::open(&foreign_path).unwrap();
        conn.execute_batch("PRAGMA journal_mode = DELETE; CREATE TABLE alien(x INT);")
            .unwrap();
    }
    let err = LateDecisionRelayStore::open(&foreign_path).err().unwrap();
    assert_eq!(err.code(), "late-decision-foreign-database");
    assert!(!tmp.path().join("foreign-v0.sqlite3-wal").exists());

    // 2 (High #1, #2, #3, #4, Medium #5, Low #9): Full regression run on a fresh store.
    let path = db_path(&tmp);
    let (mut registry, old_key, deputy_key, outsider_key) = setup_registry();
    let observer_key = key(44);
    registry
        .register(LocalPrincipalIdentity::new("observer-1", observer_key.verifying_key()).unwrap())
        .unwrap();

    let mut store = LateDecisionRelayStore::open(&path).unwrap();
    let mut recipient = IndependentRecipientLedger::default();

    // High #1: relay with read-only observer-1.
    store
        .register_scope("work-reg", "scope-obs", "holder-old", 1, 1, true)
        .unwrap();
    store
        .relay_scope_mandate(
            "work-reg",
            "scope-obs",
            "deputy-new",
            true,
            "2026-12-25T01:30:00.000000Z",
            &["observer-1"],
        )
        .unwrap();
    let p_stale = make_proposal(
        "prop-reg-stale",
        "work-reg",
        "scope-obs",
        "holder-old",
        1,
        1,
        b"obs-evidence",
        "2026-12-25T03:00:00Z",
        &old_key,
    );
    let piece_id = match store
        .submit_proposal(
            &p_stale,
            b"obs-evidence",
            "2026-12-25T01:30:01Z",
            &registry,
            &mut recipient,
        )
        .unwrap()
    {
        ProposalOutcome::Refused {
            evidence_piece_id: Some(pid),
            ..
        } => pid,
        other => panic!("expected preserved piece, got {other:?}"),
    };

    // observer-1 CAN read the evidence piece...
    let obs_read = SignedReadRequest::sign(
        EvidenceReadEnvelope {
            piece_id: piece_id.clone(),
            work_id: "work-reg".into(),
            scope_id: "scope-obs".into(),
            reader_principal_id: "observer-1".into(),
            requested_at: "2026-12-25T01:30:02Z".into(),
        },
        &observer_key,
    )
    .unwrap();
    assert_eq!(
        store.read_evidence_piece(&obs_read, &registry).unwrap().evidence_bytes,
        b"obs-evidence"
    );

    // Low #9: bad-signature read attempt is audited with authorized == false!
    let mut bad_read = obs_read.clone();
    bad_read.signature_bytes[0] ^= 0x55;
    assert_eq!(
        store
            .read_evidence_piece(&bad_read, &registry)
            .unwrap_err()
            .code(),
        "read-request-signature-invalid"
    );
    let audit = store.evidence_read_audit(&piece_id).unwrap();
    assert_eq!(audit.len(), 2);
    assert!(audit[0].authorized);
    assert!(!audit[1].authorized);
    assert_eq!(
        audit[1].refusal_reason.as_deref(),
        Some("read-request-signature-invalid")
    );

    // ...but observer-1 CANNOT dispatch handover or sign deputy receipts!
    assert_eq!(
        store
            .begin_handover_delivery(&piece_id, "observer-1", "2026-12-25T01:30:03Z")
            .unwrap_err()
            .code(),
        "deputy-not-current-scope-holder"
    );

    // High #3: witness returning an observer-signed receipt during deputy handover MUST fail
    // AND transition the piece durably to `Unknown` (never stuck `InFlight`).
    let mut wrong_deputy_inbox = SimulatedDeputyInbox::new(
        "observer-1",
        key(44),
        "2026-12-25T01:30:04Z",
    );
    let err = store
        .reconcile_or_resume_handover(
            &piece_id,
            "deputy-new",
            &mut wrong_deputy_inbox,
            &registry,
            "2026-12-25T01:30:04Z",
        )
        .unwrap_err();
    assert_eq!(err.code(), "receipt-deputy-mismatch");
    let after_bad_receipt = store.evidence_piece(&piece_id).unwrap().unwrap();
    assert_eq!(after_bad_receipt.delivery_state, HandoverDeliveryState::Unknown);
    assert_eq!(after_bad_receipt.last_transition_at, "2026-12-25T01:30:04Z");

    // High #4: sub-millisecond negative clock anomaly (-500 us) MUST land in clock_anomalies,
    // NEVER verified_handovers with 0 ms!
    let rec = store.evidence_piece(&piece_id).unwrap().unwrap();
    let subms_receipt = SignedDeputyReceipt::sign(
        DeputyReceiptEnvelope {
            receipt_id: "rcpt-subms-skew".into(),
            piece_id: piece_id.clone(),
            work_id: "work-reg".into(),
            scope_id: "scope-obs".into(),
            relay_generation: rec.relay_generation,
            evidence_digest: rec.evidence_digest,
            deputy_principal_id: "deputy-new".into(),
            received_at: "2026-12-25T01:29:59.999500Z".into(),
        },
        &deputy_key,
    )
    .unwrap();
    store.confirm_deputy_receipt(&subms_receipt, &registry).unwrap();

    // High #3: unauthorized caller on an AlreadyVerified piece MUST be refused!
    let mut dummy_inbox = SimulatedDeputyInbox::new("deputy-new", key(22), "2026-12-25T01:31:00Z");
    assert_eq!(
        store
            .reconcile_or_resume_handover(
                &piece_id,
                "outsider-bob",
                &mut dummy_inbox,
                &registry,
                "2026-12-25T01:31:00Z",
            )
            .unwrap_err()
            .code(),
        "deputy-not-current-scope-holder"
    );

    // High #2A: outsider with stale gen OR expired proposal MUST be UnauthorizedHolder (non-stale).
    let p_outsider_stale_gen = make_proposal(
        "prop-out-stale-gen",
        "work-reg",
        "scope-obs",
        "outsider-bob",
        1,
        1,
        b"out-ev",
        "2026-12-25T01:00:00Z", // also expired!
        &outsider_key,
    );
    let out = store
        .submit_proposal(
            &p_outsider_stale_gen,
            b"out-ev",
            "2026-12-25T01:30:10Z",
            &registry,
            &mut recipient,
        )
        .unwrap();
    assert!(matches!(
        out,
        ProposalOutcome::Refused {
            reason: RefusalReason::UnauthorizedHolder,
            evidence_piece_id: None,
            ..
        }
    ));

    // High #2B: current deputy submitting expired proposal MUST NOT create an evidence_pieces row!
    let p_deputy_expired = make_proposal(
        "prop-dep-expired",
        "work-reg",
        "scope-obs",
        "deputy-new",
        2,
        2,
        b"dep-expired-ev",
        "2026-12-25T01:30:05Z",
        &deputy_key,
    );
    let out = store
        .submit_proposal(
            &p_deputy_expired,
            b"dep-expired-ev",
            "2026-12-25T01:30:15Z",
            &registry,
            &mut recipient,
        )
        .unwrap();
    assert!(matches!(
        out,
        ProposalOutcome::Refused {
            reason: RefusalReason::ProposalExpired,
            evidence_piece_id: None,
            ..
        }
    ));
    assert_eq!(
        store.list_evidence_pieces_for_scope("work-reg", "scope-obs").unwrap().len(),
        1
    );

    // Medium #5: ProposalAction::Observe accepted + replayed preserves ScopeState::Open.
    let observe_env = DecisionProposalEnvelope {
        schema_version: PROPOSAL_ENVELOPE_SCHEMA_VERSION,
        proposal_id: "prop-observe-1".into(),
        work_id: "work-reg".into(),
        scope_id: "scope-obs".into(),
        author_principal_id: "deputy-new".into(),
        generation: 2,
        scope_revision: 2,
        action: ProposalAction::Observe,
        evidence_digest: sha3_512_hex(b"obs-note"),
        expires_at: "2026-12-25T03:00:00Z".into(),
        reason: "Record observation without closing".into(),
    };
    let p_obs = SignedDecisionProposal::sign(observe_env, &deputy_key).unwrap();
    assert_eq!(
        store
            .submit_proposal(&p_obs, b"obs-note", "2026-12-25T01:30:20Z", &registry, &mut recipient)
            .unwrap(),
        ProposalOutcome::Accepted {
            proposal_id: "prop-observe-1".into(),
            scope_state: ScopeState::Open,
            generation: 2,
        }
    );
    assert_eq!(
        store
            .submit_proposal(&p_obs, b"obs-note", "2026-12-25T01:30:21Z", &registry, &mut recipient)
            .unwrap(),
        ProposalOutcome::ReplayAccepted {
            proposal_id: "prop-observe-1".into(),
            scope_state: ScopeState::Open,
            generation: 2,
        }
    );
    assert_eq!(recipient.closure_count("work-reg", "scope-obs"), 0);

    // Check A4 metrics on [01:30:00Z, 01:31:00Z):
    // - sub-ms negative skew (-500_000 ns) is isolated in clock_anomalies, NOT verified_handovers!
    // - outsider refusal is in distinct_non_stale_refusals (1), NOT distinct_stale!
    let metrics = store
        .compute_window_metrics("2026-12-25T01:30:00Z", "2026-12-25T01:31:00Z")
        .unwrap();
    assert_eq!(metrics.stale_proposals.distinct_evaluated, 4);
    assert_eq!(metrics.stale_proposals.distinct_stale, 2); // prop-reg-stale + prop-dep-expired
    assert_eq!(metrics.stale_proposals.distinct_non_stale_refusals, 1); // outsider
    assert_eq!(metrics.stale_proposals.distinct_accepted, 1); // observe
    assert_eq!(metrics.relay_receipts.verified_handovers.len(), 0);
    assert_eq!(metrics.relay_receipts.min_delay_ms, None);
    assert_eq!(metrics.relay_receipts.clock_anomalies.len(), 1);
    assert_eq!(metrics.relay_receipts.clock_anomalies[0].raw_delta_ms, -1);
    assert_eq!(metrics.relay_receipts.clock_anomalies[0].raw_delta_ns, -500_000);
}
