//! End-to-end deterministic verification suite for `SWARM-APEX-HAMADA-R1`
//! (lots A1, A2, A3, and A4).
//!
//! Covers:
//! - A1: Local pinned mandatory hybrid cryptographic identity (`Ed25519 + ML-DSA-65`),
//!   separation between SHA3-512 content digest, authorship, freshness, and
//!   current scope closure authority (aligned with mandatory hybrid SPIFFE `_LD 11`).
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

use base64::Engine as _;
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
    ProposalAction, ProposalOutcome, RecordedVerdict, RefusalReason, RevocationConflictKind,
    RevocationOrderEnvelope, RevocationOutcome, ScopeState, SignedDecisionProposal,
    SignedDeputyReceipt, SignedReadRequest, SignedRevocationOrder, Work,
    LATE_DECISION_STORE_SCHEMA_VERSION, PROPOSAL_ENVELOPE_SCHEMA_VERSION,
    REVOCATION_ORDER_SCHEMA_VERSION,
};
use swarm_engine::{
    HybridSigningKey as SigningKey, PinnedPrincipalKeyWire, SignedRevocationOrderWire,
};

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
/// - normal delivery + signed mandatory hybrid `Ed25519 + ML-DSA-65` receipt,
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

    // 3. Valid mandatory hybrid Ed25519+ML-DSA-65 signature from known local principal WITHOUT authority -> refused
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
                assert_eq!(reason.as_str(), "stale_generation");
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

#[test]
fn hamada_r4_revocation_order_duplicate_policy_conflict_authority_and_late_proposal() {
    let tmp = tempfile::tempdir().expect("isolated temp dir");

    // 0a. Foreign DB with user_version = 1 (without v1 late-decision tables) must refuse
    //     WITHOUT mutating to WAL.
    let foreign_v1 = tmp.path().join("foreign-v1.sqlite3");
    {
        let conn = rusqlite::Connection::open(&foreign_v1).unwrap();
        conn.execute_batch("PRAGMA journal_mode = DELETE; PRAGMA user_version = 1; CREATE TABLE alien(x INT);")
            .unwrap();
    }
    let err = LateDecisionRelayStore::open(&foreign_v1).err().unwrap();
    assert_eq!(err.code(), "late-decision-foreign-database");
    assert!(!tmp.path().join("foreign-v1.sqlite3-wal").exists());
    {
        let conn = rusqlite::Connection::open(&foreign_v1).unwrap();
        let mode: String = conn
            .query_row("PRAGMA journal_mode", [], |row| row.get(0))
            .unwrap();
        assert_eq!(mode.to_ascii_lowercase(), "delete");
    }

    // 0a-2. Foreign DB with user_version = 2 must ALSO refuse WITHOUT mutating to WAL.
    let foreign_v2 = tmp.path().join("foreign-v2.sqlite3");
    {
        let conn = rusqlite::Connection::open(&foreign_v2).unwrap();
        conn.execute_batch("PRAGMA journal_mode = DELETE; PRAGMA user_version = 2; CREATE TABLE alien(x INT);")
            .unwrap();
    }
    let err = LateDecisionRelayStore::open(&foreign_v2).err().unwrap();
    assert_eq!(err.code(), "late-decision-foreign-database");
    assert!(!tmp.path().join("foreign-v2.sqlite3-wal").exists());
    {
        let conn = rusqlite::Connection::open(&foreign_v2).unwrap();
        let mode: String = conn
            .query_row("PRAGMA journal_mode", [], |row| row.get(0))
            .unwrap();
        assert_eq!(mode.to_ascii_lowercase(), "delete");
    }

    // 0a-3. Epoch-1 DB with an extra colliding table must refuse WITHOUT mutating to WAL.
    let colliding_v1 = tmp.path().join("colliding-v1.sqlite3");
    {
        let conn = rusqlite::Connection::open(&colliding_v1).unwrap();
        conn.execute_batch(
            "PRAGMA journal_mode = DELETE;
            CREATE TABLE scope_mandates(x INT); CREATE TABLE scope_holder_history(x INT);
            CREATE TABLE scope_evidence_readers(x INT); CREATE TABLE received_proposals(x INT);
            CREATE TABLE evaluated_proposals(x INT); CREATE TABLE proposal_events(x INT);
            CREATE TABLE evidence_pieces(x INT); CREATE TABLE evidence_read_audit(x INT);
            CREATE TABLE revocation_orders(x INT);
            PRAGMA main.user_version = 1;",
        )
        .unwrap();
    }
    let err = LateDecisionRelayStore::open(&colliding_v1).err().unwrap();
    assert_eq!(err.code(), "late-decision-foreign-database");
    assert!(!tmp.path().join("colliding-v1.sqlite3-wal").exists());
    {
        let conn = rusqlite::Connection::open(&colliding_v1).unwrap();
        let mode: String = conn
            .query_row("PRAGMA journal_mode", [], |row| row.get(0))
            .unwrap();
        assert_eq!(mode.to_ascii_lowercase(), "delete");
    }

    // 0b. Authentic epoch-1 store upgrades additively to epoch 2, preserving existing rows.
    let v1_upgrade_path = tmp.path().join("authentic-v1.sqlite3");
    {
        let conn = rusqlite::Connection::open(&v1_upgrade_path).unwrap();
        conn.execute_batch(
            "CREATE TABLE scope_mandates (
                work_id TEXT NOT NULL, scope_id TEXT NOT NULL, holder_principal_id TEXT NOT NULL,
                generation INTEGER NOT NULL, scope_revision INTEGER NOT NULL, can_close INTEGER NOT NULL,
                state TEXT NOT NULL, transferred_at TEXT, closed_by_proposal_id TEXT, closed_at TEXT,
                PRIMARY KEY (work_id, scope_id)
            );
            CREATE TABLE scope_holder_history (
                work_id TEXT NOT NULL, scope_id TEXT NOT NULL, holder_principal_id TEXT NOT NULL,
                generation INTEGER NOT NULL, relayed_at TEXT NOT NULL,
                PRIMARY KEY (work_id, scope_id, generation)
            );
            CREATE TABLE scope_evidence_readers (
                work_id TEXT NOT NULL, scope_id TEXT NOT NULL, generation INTEGER NOT NULL,
                principal_id TEXT NOT NULL, PRIMARY KEY (work_id, scope_id, generation, principal_id)
            );
            CREATE TABLE received_proposals (
                proposal_id TEXT PRIMARY KEY, work_id TEXT NOT NULL, scope_id TEXT NOT NULL, received_at TEXT NOT NULL
            );
            CREATE TABLE evaluated_proposals (
                proposal_id TEXT PRIMARY KEY, canonical_request_digest TEXT NOT NULL, work_id TEXT NOT NULL,
                scope_id TEXT NOT NULL, author_principal_id TEXT NOT NULL, generation INTEGER NOT NULL,
                scope_revision INTEGER NOT NULL, action TEXT NOT NULL, evidence_digest TEXT NOT NULL,
                expires_at TEXT NOT NULL, evaluated_at TEXT NOT NULL, verdict TEXT NOT NULL,
                refusal_reason TEXT, observed_current_generation INTEGER NOT NULL,
                observed_current_holder TEXT NOT NULL, evidence_piece_id TEXT
            );
            CREATE TABLE proposal_events (
                seq INTEGER PRIMARY KEY AUTOINCREMENT, proposal_id TEXT NOT NULL, event_kind TEXT NOT NULL,
                refusal_reason TEXT, recorded_at TEXT NOT NULL, canonical_request_digest TEXT NOT NULL
            );
            CREATE TABLE evidence_pieces (
                piece_id TEXT PRIMARY KEY, proposal_id TEXT NOT NULL UNIQUE, work_id TEXT NOT NULL,
                scope_id TEXT NOT NULL, source_author_id TEXT NOT NULL, observed_generation INTEGER NOT NULL,
                relay_generation INTEGER NOT NULL, transferred_at TEXT NOT NULL, refusal_reason TEXT NOT NULL,
                refused_at TEXT NOT NULL, evidence_digest TEXT NOT NULL, evidence_bytes BLOB NOT NULL,
                internal_ack_at TEXT, delivery_state TEXT NOT NULL, last_transition_at TEXT NOT NULL,
                receipt_id TEXT, receipt_deputy_id TEXT, receipt_verified_at TEXT, receipt_signature BLOB
            );
            CREATE TABLE evidence_read_audit (
                seq INTEGER PRIMARY KEY AUTOINCREMENT, piece_id TEXT NOT NULL, reader_principal_id TEXT NOT NULL,
                authorized INTEGER NOT NULL, refusal_reason TEXT, observed_at TEXT NOT NULL
            );
            INSERT INTO scope_mandates VALUES (
                'work-legacy', 'scope-legacy', 'holder-old', 1, 1, 1, 'open', NULL, NULL, NULL
            );
            PRAGMA main.user_version = 1;",
        )
        .unwrap();
    }
    {
        let upgraded = LateDecisionRelayStore::open(&v1_upgrade_path).unwrap();
        let preserved = upgraded
            .scope_mandate("work-legacy", "scope-legacy")
            .unwrap()
            .expect("legacy mandate preserved after v1->v2 upgrade");
        assert_eq!(preserved.holder_principal_id, "holder-old");
        assert_eq!(preserved.generation, 1);
    }
    {
        let conn = rusqlite::Connection::open(&v1_upgrade_path).unwrap();
        let version: i64 = conn
            .query_row("PRAGMA main.user_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(version, LATE_DECISION_STORE_SCHEMA_VERSION);
    }

    // 1. Setup local mandatory hybrid Ed25519+ML-DSA-65 identities: old holder, deputy, outsider, and dedicated revocation authority.
    let (mut registry, old_key, deputy_key, outsider_key) = setup_registry();
    let authority_key = key(55);
    let second_deputy_key = key(66);
    registry
        .register(
            LocalPrincipalIdentity::new("revocation-auth-1", authority_key.verifying_key())
                .unwrap(),
        )
        .unwrap();
    registry
        .register(
            LocalPrincipalIdentity::new("deputy-alt", second_deputy_key.verifying_key()).unwrap(),
        )
        .unwrap();

    let path = db_path(&tmp);
    let mut store = LateDecisionRelayStore::open(&path).unwrap();
    let mut recipient = IndependentRecipientLedger::default();

    store
        .register_scope("work-r4", "scope-r4", "holder-old", 1, 1, true)
        .unwrap();
    store
        .grant_revocation_authority(
            "work-r4",
            "scope-r4",
            "revocation-auth-1",
            "2026-12-26T10:00:00Z",
        )
        .unwrap();
    assert_eq!(
        store
            .list_revocation_authorities("work-r4", "scope-r4")
            .unwrap(),
        vec!["revocation-auth-1".to_string()]
    );

    // 2. Unauthorized revocation attempt (valid signature from outsider / old holder),
    //    unpinned principal, and tampered signature must fail with ZERO generation
    //    transition and MUST NOT reserve order_id.
    let unpinned_key = key(77);
    let unpinned_env = RevocationOrderEnvelope {
        schema_version: REVOCATION_ORDER_SCHEMA_VERSION,
        order_id: "rev-order-r4-001".into(),
        work_id: "work-r4".into(),
        scope_id: "scope-r4".into(),
        authority_principal_id: "ghost-authority".into(),
        policy_version: "policy-v1".into(),
        expected_current_generation: 1,
        deputy_principal_id: "deputy-new".into(),
        deputy_can_close: true,
        extra_authorized_readers: vec![],
        issued_at: "2026-12-26T10:00:50Z".into(),
    };
    let unpinned_signed = SignedRevocationOrder::sign(unpinned_env, &unpinned_key).unwrap();
    let err = store
        .apply_revocation_order(&unpinned_signed, "2026-12-26T10:00:51Z", &registry)
        .err()
        .unwrap();
    assert_eq!(err.code(), "revocation-authority-unknown");

    let mut tampered_sig = SignedRevocationOrder::sign(
        RevocationOrderEnvelope {
            schema_version: REVOCATION_ORDER_SCHEMA_VERSION,
            order_id: "rev-order-r4-001".into(),
            work_id: "work-r4".into(),
            scope_id: "scope-r4".into(),
            authority_principal_id: "revocation-auth-1".into(),
            policy_version: "policy-v1".into(),
            expected_current_generation: 1,
            deputy_principal_id: "deputy-new".into(),
            deputy_can_close: true,
            extra_authorized_readers: vec![],
            issued_at: "2026-12-26T10:00:55Z".into(),
        },
        &authority_key,
    )
    .unwrap();
    tampered_sig.signature_bytes[0] ^= 0xff;
    let err = store
        .apply_revocation_order(&tampered_sig, "2026-12-26T10:00:56Z", &registry)
        .err()
        .unwrap();
    assert_eq!(err.code(), "revocation-signature-invalid");

    // Duplicate extra_authorized_readers must be rejected structurally.
    let dup_reader_env = RevocationOrderEnvelope {
        schema_version: REVOCATION_ORDER_SCHEMA_VERSION,
        order_id: "rev-order-r4-001".into(),
        work_id: "work-r4".into(),
        scope_id: "scope-r4".into(),
        authority_principal_id: "revocation-auth-1".into(),
        policy_version: "policy-v1".into(),
        expected_current_generation: 1,
        deputy_principal_id: "deputy-new".into(),
        deputy_can_close: true,
        extra_authorized_readers: vec!["observer-a".into(), "observer-a".into()],
        issued_at: "2026-12-26T10:00:57Z".into(),
    };
    assert_eq!(
        dup_reader_env.validate_structure().err().unwrap().code(),
        "revocation-reader-duplicate"
    );

    let unauth_env = RevocationOrderEnvelope {
        schema_version: REVOCATION_ORDER_SCHEMA_VERSION,
        order_id: "rev-order-r4-001".into(),
        work_id: "work-r4".into(),
        scope_id: "scope-r4".into(),
        authority_principal_id: "outsider-bob".into(),
        policy_version: "policy-v1".into(),
        expected_current_generation: 1,
        deputy_principal_id: "deputy-new".into(),
        deputy_can_close: true,
        extra_authorized_readers: vec![],
        issued_at: "2026-12-26T10:01:00Z".into(),
    };
    let unauth_signed = SignedRevocationOrder::sign(unauth_env, &outsider_key).unwrap();
    let err = store
        .apply_revocation_order(&unauth_signed, "2026-12-26T10:01:05Z", &registry)
        .err()
        .unwrap();
    assert_eq!(err.code(), "revocation-authority-not-granted");
    assert_eq!(
        store
            .scope_mandate("work-r4", "scope-r4")
            .unwrap()
            .unwrap()
            .generation,
        1
    );
    assert!(store.revocation_order("rev-order-r4-001").unwrap().is_none());

    // 3. Control: authorized authority applies revocation order #1 (first delivery).
    let order_env = RevocationOrderEnvelope {
        schema_version: REVOCATION_ORDER_SCHEMA_VERSION,
        order_id: "rev-order-r4-001".into(),
        work_id: "work-r4".into(),
        scope_id: "scope-r4".into(),
        authority_principal_id: "revocation-auth-1".into(),
        policy_version: "policy-v1".into(),
        expected_current_generation: 1,
        deputy_principal_id: "deputy-new".into(),
        deputy_can_close: true,
        extra_authorized_readers: vec![],
        issued_at: "2026-12-26T10:02:00Z".into(),
    };
    let signed_order = SignedRevocationOrder::sign(order_env.clone(), &authority_key).unwrap();
    let first_outcome = store
        .apply_revocation_order(&signed_order, "2026-12-26T10:02:05Z", &registry)
        .unwrap();
    let first_ack = match first_outcome {
        RevocationOutcome::Applied { mandate, ack } => {
            assert_eq!(mandate.holder_principal_id, "deputy-new");
            assert_eq!(mandate.generation, 2);
            assert_eq!(mandate.scope_revision, 2);
            assert_eq!(ack.delivery_seq, 1);
            assert!(!ack.is_duplicate);
            assert_eq!(ack.policy_version, "policy-v1");
            assert_eq!(ack.resulting_generation, 2);
            ack
        }
        other => panic!("expected Applied, got {other:?}"),
    };

    // 4. Second identical delivery of the exact same revocation order (P1-08-Hamada-R4):
    //    - ZERO additional generation transition (generation remains 2, scope_revision remains 2),
    //    - second acknowledgement carries the EXACT SAME decision_id and resulting_generation,
    //      with distinct ack_id, delivery_seq = 2, and is_duplicate = true.
    let second_outcome = store
        .apply_revocation_order(&signed_order, "2026-12-26T10:02:09Z", &registry)
        .unwrap();
    let second_ack = match second_outcome {
        RevocationOutcome::Duplicate { mandate, ack } => {
            assert_eq!(mandate.holder_principal_id, "deputy-new");
            assert_eq!(mandate.generation, 2);
            assert_eq!(mandate.scope_revision, 2);
            assert_eq!(ack.order_id, first_ack.order_id);
            assert_eq!(ack.decision_id, first_ack.decision_id);
            assert_ne!(ack.ack_id, first_ack.ack_id);
            assert_eq!(ack.delivery_seq, 2);
            assert!(ack.is_duplicate);
            assert_eq!(ack.policy_version, "policy-v1");
            assert_eq!(ack.resulting_generation, 2);
            ack
        }
        other => panic!("expected Duplicate, got {other:?}"),
    };

    // 4b. Re-signed identical envelope (fresh valid ML-DSA-65 signature over identical
    //     canonical envelope) must also produce Duplicate with same decision_id and
    //     ZERO generation transition.
    let resigned_order = SignedRevocationOrder::sign(order_env.clone(), &authority_key).unwrap();
    let third_ack = match store
        .apply_revocation_order(&resigned_order, "2026-12-26T10:02:11Z", &registry)
        .unwrap()
    {
        RevocationOutcome::Duplicate { mandate, ack } => {
            assert_eq!(mandate.generation, 2);
            assert_eq!(ack.decision_id, first_ack.decision_id);
            assert_eq!(ack.delivery_seq, 3);
            assert!(ack.is_duplicate);
            ack
        }
        other => panic!("expected Duplicate on re-signed identical envelope, got {other:?}"),
    };
    //    - refused as stale (StaleGeneration), persisted separately with a single logical piece,
    //    - ZERO business closure on independent recipient ledger,
    //    - deputy can read the preserved evidence piece and issue a signed receipt.
    let late_evidence = b"late-soc-evidence-after-duplicate-revocation";
    let late_proposal = make_proposal(
        "prop-r4-late-close",
        "work-r4",
        "scope-r4",
        "holder-old",
        1,
        1,
        late_evidence,
        "2026-12-26T12:00:00Z",
        &old_key,
    );
    let late_outcome = store
        .submit_proposal(
            &late_proposal,
            late_evidence,
            "2026-12-26T10:02:20Z",
            &registry,
            &mut recipient,
        )
        .unwrap();
    let piece_id = match late_outcome {
        ProposalOutcome::Refused {
            reason,
            observed_generation,
            current_generation,
            evidence_piece_id,
            ..
        } => {
            assert_eq!(reason, RefusalReason::StaleGeneration);
            assert_eq!(reason.as_str(), "stale_generation");
            assert_eq!(observed_generation, 1);
            assert_eq!(current_generation, 2);
            evidence_piece_id.expect("evidence piece preserved for deputy")
        }
        other => panic!("expected Refused, got {other:?}"),
    };
    assert_eq!(recipient.closure_count("work-r4", "scope-r4"), 0);
    assert_eq!(
        store
            .scope_mandate("work-r4", "scope-r4")
            .unwrap()
            .unwrap()
            .state,
        ScopeState::Open
    );

    // Deputy reads the preserved piece; old holder is refused.
    let deputy_read = SignedReadRequest::sign(
        EvidenceReadEnvelope {
            piece_id: piece_id.clone(),
            work_id: "work-r4".into(),
            scope_id: "scope-r4".into(),
            reader_principal_id: "deputy-new".into(),
            requested_at: "2026-12-26T10:02:25Z".into(),
        },
        &deputy_key,
    )
    .unwrap();
    let read_result = store
        .read_evidence_piece(&deputy_read, &registry)
        .unwrap();
    assert_eq!(read_result.evidence_bytes, late_evidence);

    let old_holder_read = SignedReadRequest::sign(
        EvidenceReadEnvelope {
            piece_id: piece_id.clone(),
            work_id: "work-r4".into(),
            scope_id: "scope-r4".into(),
            reader_principal_id: "holder-old".into(),
            requested_at: "2026-12-26T10:02:26Z".into(),
        },
        &old_key,
    )
    .unwrap();
    let old_read_err = store
        .read_evidence_piece(&old_holder_read, &registry)
        .err()
        .unwrap();
    assert_eq!(old_read_err.code(), "reader-not-authorized-for-current-generation");

    // 6. Counterexample (P1-08-Hamada-R4): same order_id with DIFFERENT policy_version
    //    must raise explicit PolicyVersionConflict with ZERO generation transition and
    //    ZERO mutation to the original revocation order or acknowledgements.
    let mut conflicting_policy_env = order_env.clone();
    conflicting_policy_env.policy_version = "policy-v2".into();
    let conflicting_policy_order =
        SignedRevocationOrder::sign(conflicting_policy_env, &authority_key).unwrap();
    let policy_conflict = store
        .apply_revocation_order(
            &conflicting_policy_order,
            "2026-12-26T10:02:30Z",
            &registry,
        )
        .unwrap();
    assert_eq!(
        policy_conflict,
        RevocationOutcome::PolicyVersionConflict {
            order_id: "rev-order-r4-001".into(),
            decision_id: first_ack.decision_id.clone(),
            recorded_policy_version: "policy-v1".into(),
            incoming_policy_version: "policy-v2".into(),
            recorded_generation: 2,
            current_generation: 2,
        }
    );

    // 7. Counterexample: same order_id + same policy_version with DIFFERENT deputy
    //    must raise explicit PayloadConflict with ZERO mutation.
    let mut conflicting_payload_env = order_env.clone();
    conflicting_payload_env.deputy_principal_id = "deputy-alt".into();
    let conflicting_payload_order =
        SignedRevocationOrder::sign(conflicting_payload_env, &authority_key).unwrap();
    let payload_conflict = store
        .apply_revocation_order(
            &conflicting_payload_order,
            "2026-12-26T10:02:35Z",
            &registry,
        )
        .unwrap();
    assert_eq!(
        payload_conflict,
        RevocationOutcome::PayloadConflict {
            order_id: "rev-order-r4-001".into(),
            decision_id: first_ack.decision_id.clone(),
            policy_version: "policy-v1".into(),
            recorded_generation: 2,
            current_generation: 2,
        }
    );

    // 8. Unauthorized outsider reusing existing order_id with different policy_version
    //    must be refused without polluting revocation_conflicts.
    let mut outsider_conflict_env = order_env.clone();
    outsider_conflict_env.authority_principal_id = "outsider-bob".into();
    outsider_conflict_env.policy_version = "policy-v9".into();
    let outsider_conflict_order =
        SignedRevocationOrder::sign(outsider_conflict_env, &outsider_key).unwrap();
    let err = store
        .apply_revocation_order(
            &outsider_conflict_order,
            "2026-12-26T10:02:38Z",
            &registry,
        )
        .err()
        .unwrap();
    assert_eq!(err.code(), "revocation-authority-not-granted");

    // 9. Revoking the authority's grant blocks BOTH new revocation orders AND
    //    conflicting re-submissions of prior order_id (Finding 2: zero conflict-audit pollution).
    assert!(store
        .revoke_revocation_authority("work-r4", "scope-r4", "revocation-auth-1")
        .unwrap());
    let mut post_revoke_conflict_env = order_env.clone();
    post_revoke_conflict_env.policy_version = "policy-v3".into();
    let post_revoke_conflict =
        SignedRevocationOrder::sign(post_revoke_conflict_env, &authority_key).unwrap();
    let err = store
        .apply_revocation_order(&post_revoke_conflict, "2026-12-26T10:02:39Z", &registry)
        .err()
        .unwrap();
    assert_eq!(err.code(), "revocation-authority-not-granted");

    let second_order_env = RevocationOrderEnvelope {
        schema_version: REVOCATION_ORDER_SCHEMA_VERSION,
        order_id: "rev-order-r4-002".into(),
        work_id: "work-r4".into(),
        scope_id: "scope-r4".into(),
        authority_principal_id: "revocation-auth-1".into(),
        policy_version: "policy-v2".into(),
        expected_current_generation: 2,
        deputy_principal_id: "deputy-alt".into(),
        deputy_can_close: true,
        extra_authorized_readers: vec![],
        issued_at: "2026-12-26T10:02:40Z".into(),
    };
    let second_signed = SignedRevocationOrder::sign(second_order_env.clone(), &authority_key).unwrap();
    let err = store
        .apply_revocation_order(&second_signed, "2026-12-26T10:02:41Z", &registry)
        .err()
        .unwrap();
    assert_eq!(err.code(), "revocation-authority-not-granted");

    // 9b. Re-grant authority, check transition guards (expected generation mismatch,
    //     same-holder deputy), then apply order_2 (gen 2 -> 3) and re-deliver order_1:
    //     order_1 duplicate must report ack.resulting_generation == 2 while live
    //     mandate stays at generation 3 (zero regression!).
    store
        .grant_revocation_authority("work-r4", "scope-r4", "revocation-auth-1", "2026-12-26T10:02:42Z")
        .unwrap();
    let mut bad_gen_env = second_order_env.clone();
    bad_gen_env.order_id = "rev-order-r4-badgen".into();
    bad_gen_env.expected_current_generation = 1;
    let bad_gen_signed = SignedRevocationOrder::sign(bad_gen_env, &authority_key).unwrap();
    assert_eq!(
        store
            .apply_revocation_order(&bad_gen_signed, "2026-12-26T10:02:43Z", &registry)
            .err()
            .unwrap()
            .code(),
        "revocation-expected-generation-mismatch"
    );
    let mut same_holder_env = second_order_env.clone();
    same_holder_env.order_id = "rev-order-r4-same".into();
    same_holder_env.deputy_principal_id = "deputy-new".into();
    let same_holder_signed = SignedRevocationOrder::sign(same_holder_env, &authority_key).unwrap();
    assert_eq!(
        store
            .apply_revocation_order(&same_holder_signed, "2026-12-26T10:02:44Z", &registry)
            .err()
            .unwrap()
            .code(),
        "relay-deputy-same-as-holder"
    );
    match store
        .apply_revocation_order(&second_signed, "2026-12-26T10:02:45Z", &registry)
        .unwrap()
    {
        RevocationOutcome::Applied { mandate, ack } => {
            assert_eq!(mandate.holder_principal_id, "deputy-alt");
            assert_eq!(mandate.generation, 3);
            assert_eq!(ack.resulting_generation, 3);
        }
        other => panic!("expected Applied for second order, got {other:?}"),
    }
    let fourth_ack = match store
        .apply_revocation_order(&signed_order, "2026-12-26T10:02:46Z", &registry)
        .unwrap()
    {
        RevocationOutcome::Duplicate { mandate, ack } => {
            assert_eq!(mandate.holder_principal_id, "deputy-alt");
            assert_eq!(mandate.generation, 3);
            assert_eq!(ack.decision_id, first_ack.decision_id);
            assert_eq!(ack.resulting_generation, 2);
            assert_eq!(ack.delivery_seq, 4);
            assert!(ack.is_duplicate);
            ack
        }
        other => panic!("expected Duplicate after subsequent relay, got {other:?}"),
    };

    // 10. Close & reopen SQLite store and verify independent authority ledger vs recipient ledger.
    drop(store);
    let reopened = LateDecisionRelayStore::open(&path).unwrap();
    let mandate = reopened.scope_mandate("work-r4", "scope-r4").unwrap().unwrap();
    assert_eq!(mandate.holder_principal_id, "deputy-alt");
    assert_eq!(mandate.generation, 3);
    assert_eq!(mandate.scope_revision, 3);
    assert_eq!(mandate.state, ScopeState::Open);

    let recorded_order = reopened
        .revocation_order("rev-order-r4-001")
        .unwrap()
        .expect("applied revocation order persisted");
    assert_eq!(recorded_order.decision_id, first_ack.decision_id);
    assert_eq!(recorded_order.policy_version, "policy-v1");
    assert_eq!(recorded_order.previous_generation, 1);
    assert_eq!(recorded_order.resulting_generation, 2);

    let acks = reopened
        .revocation_acknowledgements("rev-order-r4-001")
        .unwrap();
    assert_eq!(acks.len(), 4);
    assert_eq!(acks[0], first_ack);
    assert_eq!(acks[1], second_ack);
    assert_eq!(acks[2], third_ack);
    assert_eq!(acks[3], fourth_ack);
    assert!(acks.iter().all(|a| a.decision_id == first_ack.decision_id));
    assert!(!acks[0].is_duplicate);
    assert!(acks[1..].iter().all(|a| a.is_duplicate));

    let conflicts = reopened.revocation_conflicts("rev-order-r4-001").unwrap();
    assert_eq!(conflicts.len(), 2);
    assert_eq!(
        conflicts[0].conflict_kind,
        RevocationConflictKind::PolicyVersionConflict
    );
    assert_eq!(RevocationConflictKind::PolicyVersionConflict.as_str(), "policy_version_conflict");
    assert_eq!(conflicts[0].recorded_policy_version, "policy-v1");
    assert_eq!(conflicts[0].incoming_policy_version, "policy-v2");
    assert_eq!(
        conflicts[1].conflict_kind,
        RevocationConflictKind::PayloadConflict
    );
    assert_eq!(RevocationConflictKind::PayloadConflict.as_str(), "payload_conflict");
    assert_eq!(recipient.closure_count("work-r4", "scope-r4"), 0);
}

#[test]
fn hamada_hybrid_mandatory_refuses_single_alg_corrupted_half_and_spliced_chains() {
    let tmp = tempfile::tempdir().expect("isolated temp dir");
    let path = db_path(&tmp);
    let (mut registry, old_key, deputy_key, _outsider_key) = setup_registry();
    let authority_key = key(77);
    registry
        .register(
            LocalPrincipalIdentity::new("rev-auth-hyb", authority_key.verifying_key()).unwrap(),
        )
        .unwrap();

    let mut store = LateDecisionRelayStore::open(&path).unwrap();
    let mut recipient = IndependentRecipientLedger::default();
    store
        .register_scope("work-hyb", "scope-hyb", "holder-old", 1, 1, true)
        .unwrap();
    store
        .grant_revocation_authority("work-hyb", "scope-hyb", "rev-auth-hyb", "2026-12-28T10:00:00Z")
        .unwrap();

    // 1. Wire key refusal: classical Ed25519-only (32 B), ML-DSA-65-only (1952 B),
    //    and degraded/truncated keys MUST all refuse with zero state change.
    for (label, raw_key, expected_code) in [
        ("classical-ed25519-32b", vec![0x11u8; 32], "local-hybrid-single-algorithm-refused"),
        ("ml-dsa-65-only-1952b", vec![0x22u8; 1952], "local-hybrid-single-algorithm-refused"),
        ("degraded-truncated-1000b", vec![0x33u8; 1000], "identity-key-invalid"),
    ] {
        let wire = PinnedPrincipalKeyWire {
            principal_id: "bad-key-actor".into(),
            verifying_key_base64: base64::engine::general_purpose::STANDARD.encode(&raw_key),
        };
        assert_eq!(
            wire.to_identity().unwrap_err().code(),
            expected_code,
            "wire key case {label}"
        );
    }

    // 2. Proposal refusal: classical-only (64 B), ML-DSA-65-only (3309 B),
    //    corrupted Ed25519 half alone, corrupted ML-DSA-65 half alone,
    //    cross-payload spliced halves, and truncated (512 B) signatures MUST
    //    all be refused with ZERO business closure and ZERO piece handover.
    let evidence = b"hybrid-mandatory-evidence-bytes";
    let base_prop = make_proposal(
        "prop-hyb-base",
        "work-hyb",
        "scope-hyb",
        "holder-old",
        1,
        1,
        evidence,
        "2026-12-28T12:00:00Z",
        &old_key,
    );
    let prop_other = make_proposal(
        "prop-hyb-other",
        "work-hyb",
        "scope-hyb",
        "holder-old",
        1,
        1,
        evidence,
        "2026-12-28T12:05:00Z",
        &old_key,
    );
    let valid_for_ed_flip = make_proposal(
        "prop-ed-corrupted",
        "work-hyb",
        "scope-hyb",
        "holder-old",
        1,
        1,
        evidence,
        "2026-12-28T12:00:00Z",
        &old_key,
    );
    let mut ed_flipped_sig = valid_for_ed_flip.signature_bytes.clone();
    ed_flipped_sig[0] ^= 0x01;

    let valid_for_pq_flip = make_proposal(
        "prop-pq-corrupted",
        "work-hyb",
        "scope-hyb",
        "holder-old",
        1,
        1,
        evidence,
        "2026-12-28T12:00:00Z",
        &old_key,
    );
    let mut pq_flipped_sig = valid_for_pq_flip.signature_bytes.clone();
    pq_flipped_sig[64] ^= 0x01;

    let valid_for_splice = make_proposal(
        "prop-spliced",
        "work-hyb",
        "scope-hyb",
        "holder-old",
        1,
        1,
        evidence,
        "2026-12-28T12:00:00Z",
        &old_key,
    );
    let mut spliced_sig = Vec::with_capacity(3373);
    spliced_sig.extend_from_slice(&valid_for_splice.signature_bytes[..64]);
    spliced_sig.extend_from_slice(&prop_other.signature_bytes[64..]);

    for (prop_id, sig_bytes, expected_reason) in [
        ("prop-classical-64b", vec![0x44u8; 64], RefusalReason::SingleAlgorithmRefused),
        ("prop-mldsa-only-3309b", vec![0x55u8; 3309], RefusalReason::SingleAlgorithmRefused),
        ("prop-ed-corrupted", ed_flipped_sig, RefusalReason::SignatureInvalid),
        ("prop-pq-corrupted", pq_flipped_sig, RefusalReason::SignatureInvalid),
        ("prop-spliced", spliced_sig, RefusalReason::SignatureInvalid),
        ("prop-degraded-512b", vec![0x66u8; 512], RefusalReason::SignatureInvalid),
    ] {
        let mut bad_prop = base_prop.clone();
        bad_prop.envelope.proposal_id = prop_id.into();
        bad_prop.signature_bytes = sig_bytes;
        let out = store
            .submit_proposal(
                &bad_prop,
                evidence,
                "2026-12-28T10:01:00Z",
                &registry,
                &mut recipient,
            )
            .unwrap();
        assert_eq!(
            out,
            ProposalOutcome::Refused {
                proposal_id: prop_id.into(),
                reason: expected_reason,
                observed_generation: 1,
                current_generation: 1,
                evidence_piece_id: None,
            }
        );
    }
    assert_eq!(recipient.closure_count("work-hyb", "scope-hyb"), 0);
    assert_eq!(
        store.scope_mandate("work-hyb", "scope-hyb").unwrap().unwrap().state,
        ScopeState::Open
    );

    // 3. Revocation order wire & store refusal: classical-only (64 B), ML-DSA-65-only (3309 B),
    //    corrupted Ed25519 half alone, corrupted ML-DSA-65 half alone, cross-order splice,
    //    and degraded (256 B) signatures refuse with ZERO generation advance and
    //    WITHOUT reserving order_id.
    let rev_env = RevocationOrderEnvelope {
        schema_version: REVOCATION_ORDER_SCHEMA_VERSION,
        order_id: "rev-hyb-mandatory-1".into(),
        work_id: "work-hyb".into(),
        scope_id: "scope-hyb".into(),
        authority_principal_id: "rev-auth-hyb".into(),
        policy_version: "policy-hyb-v1".into(),
        expected_current_generation: 1,
        deputy_principal_id: "deputy-new".into(),
        deputy_can_close: true,
        extra_authorized_readers: vec![],
        issued_at: "2026-12-28T10:02:00Z".into(),
    };
    let valid_rev = SignedRevocationOrder::sign(rev_env.clone(), &authority_key).unwrap();
    let mut rev_env_b = rev_env.clone();
    rev_env_b.policy_version = "policy-hyb-v2".into();
    let valid_rev_b = SignedRevocationOrder::sign(rev_env_b, &authority_key).unwrap();

    let mut rev_ed_bad = valid_rev.signature_bytes.clone();
    rev_ed_bad[0] ^= 0x01;
    let mut rev_pq_bad = valid_rev.signature_bytes.clone();
    rev_pq_bad[64] ^= 0x01;
    let mut rev_spliced = Vec::with_capacity(3373);
    rev_spliced.extend_from_slice(&valid_rev.signature_bytes[..64]);
    rev_spliced.extend_from_slice(&valid_rev_b.signature_bytes[64..]);

    for (sig_bytes, expected_wire_code, expected_store_code) in [
        (vec![0x77u8; 64], Some("local-hybrid-single-algorithm-refused"), "local-hybrid-single-algorithm-refused"),
        (vec![0x88u8; 3309], Some("local-hybrid-single-algorithm-refused"), "local-hybrid-single-algorithm-refused"),
        (rev_ed_bad, None, "revocation-signature-invalid"),
        (rev_pq_bad, None, "revocation-signature-invalid"),
        (rev_spliced, None, "revocation-signature-invalid"),
        (vec![0x99u8; 256], Some("revocation-signature-length-invalid"), "revocation-signature-malformed"),
    ] {
        let wire = SignedRevocationOrderWire {
            envelope: rev_env.clone(),
            signature_base64: base64::engine::general_purpose::STANDARD.encode(&sig_bytes),
        };
        if let Some(wire_code) = expected_wire_code {
            assert_eq!(wire.to_signed().unwrap_err().code(), wire_code);
        } else {
            assert!(wire.to_signed().is_ok());
        }
        let direct = SignedRevocationOrder {
            envelope: rev_env.clone(),
            signature_bytes: sig_bytes,
        };
        assert_eq!(
            store
                .apply_revocation_order(&direct, "2026-12-28T10:02:05Z", &registry)
                .unwrap_err()
                .code(),
            expected_store_code
        );
    }
    assert!(store.revocation_order("rev-hyb-mandatory-1").unwrap().is_none());
    assert_eq!(
        store.scope_mandate("work-hyb", "scope-hyb").unwrap().unwrap().generation,
        1
    );

    // 4. Positive mandatory hybrid Ed25519 + ML-DSA-65 path: apply revocation,
    //    preserve single post-relay piece, verify single-algorithm and corrupted-half
    //    read & receipt attempts are refused with zero effect while valid hybrid
    //    read & receipt succeed.
    assert!(matches!(
        store
            .apply_revocation_order(&valid_rev, "2026-12-28T10:02:10Z", &registry)
            .unwrap(),
        RevocationOutcome::Applied { .. }
    ));

    let late_prop = make_proposal(
        "prop-hyb-late",
        "work-hyb",
        "scope-hyb",
        "holder-old",
        1,
        1,
        evidence,
        "2026-12-28T12:00:00Z",
        &old_key,
    );
    let piece_id = match store
        .submit_proposal(
            &late_prop,
            evidence,
            "2026-12-28T10:03:00Z",
            &registry,
            &mut recipient,
        )
        .unwrap()
    {
        ProposalOutcome::Refused {
            reason: RefusalReason::StaleGeneration,
            evidence_piece_id: Some(pid),
            ..
        } => pid,
        other => panic!("expected StaleGeneration with preserved piece, got {other:?}"),
    };

    // Single-algorithm & corrupted-half read requests MUST be refused with zero disclosure.
    let read_env = EvidenceReadEnvelope {
        piece_id: piece_id.clone(),
        work_id: "work-hyb".into(),
        scope_id: "scope-hyb".into(),
        reader_principal_id: "deputy-new".into(),
        requested_at: "2026-12-28T10:03:10Z".into(),
    };
    let ok_read = SignedReadRequest::sign(read_env.clone(), &deputy_key).unwrap();
    let mut read_ed_bad = ok_read.signature_bytes.clone();
    read_ed_bad[0] ^= 0x01;
    let mut read_pq_bad = ok_read.signature_bytes.clone();
    read_pq_bad[64] ^= 0x01;
    for (bad_sig, expected_code) in [
        (vec![0xaa; 64], "local-hybrid-single-algorithm-refused"),
        (vec![0xbb; 3309], "local-hybrid-single-algorithm-refused"),
        (read_ed_bad, "read-request-signature-invalid"),
        (read_pq_bad, "read-request-signature-invalid"),
    ] {
        let bad_read = SignedReadRequest {
            envelope: read_env.clone(),
            signature_bytes: bad_sig,
        };
        assert_eq!(
            store.read_evidence_piece(&bad_read, &registry).unwrap_err().code(),
            expected_code
        );
    }
    assert_eq!(
        store.read_evidence_piece(&ok_read, &registry).unwrap().evidence_bytes,
        evidence
    );

    // Single-algorithm & corrupted-half deputy receipts MUST be refused without advancing delivery_state.
    store
        .begin_handover_delivery(&piece_id, "deputy-new", "2026-12-28T10:03:20Z")
        .unwrap();
    let rec = store.evidence_piece(&piece_id).unwrap().unwrap();
    let rcpt_env = DeputyReceiptEnvelope {
        receipt_id: "rcpt-hyb-1".into(),
        piece_id: piece_id.clone(),
        work_id: "work-hyb".into(),
        scope_id: "scope-hyb".into(),
        relay_generation: rec.relay_generation,
        evidence_digest: rec.evidence_digest,
        deputy_principal_id: "deputy-new".into(),
        received_at: "2026-12-28T10:03:30Z".into(),
    };
    let ok_rcpt = SignedDeputyReceipt::sign(rcpt_env.clone(), &deputy_key).unwrap();
    let mut rcpt_ed_bad = ok_rcpt.signature_bytes.clone();
    rcpt_ed_bad[0] ^= 0x01;
    let mut rcpt_pq_bad = ok_rcpt.signature_bytes.clone();
    rcpt_pq_bad[64] ^= 0x01;
    for (bad_sig, expected_code) in [
        (vec![0xcc; 64], "local-hybrid-single-algorithm-refused"),
        (vec![0xdd; 3309], "local-hybrid-single-algorithm-refused"),
        (rcpt_ed_bad, "receipt-signature-invalid"),
        (rcpt_pq_bad, "receipt-signature-invalid"),
    ] {
        let bad_rcpt = SignedDeputyReceipt {
            envelope: rcpt_env.clone(),
            signature_bytes: bad_sig,
        };
        assert_eq!(
            store.confirm_deputy_receipt(&bad_rcpt, &registry).unwrap_err().code(),
            expected_code
        );
    }
    assert_eq!(
        store.evidence_piece(&piece_id).unwrap().unwrap().delivery_state,
        HandoverDeliveryState::InFlight
    );
    let verified = store.confirm_deputy_receipt(&ok_rcpt, &registry).unwrap();
    assert_eq!(verified.delivery_state, HandoverDeliveryState::ReceiptVerified);

    // A4 metrics: SingleAlgorithmRefused and SignatureInvalid proposals are counted
    // as non-stale refusals (never inflating distinct_stale).
    let metrics = store
        .compute_window_metrics("2026-12-28T10:00:00Z", "2026-12-28T11:00:00Z")
        .unwrap();
    assert_eq!(metrics.stale_proposals.distinct_evaluated, 7);
    assert_eq!(metrics.stale_proposals.distinct_stale, 1);
    assert_eq!(metrics.stale_proposals.distinct_non_stale_refusals, 6);
}
