//! Integration tests for `_LD 11 · APEX · Hamada · SPIFFE & identité fédérée`
//! under Swarm Rust's corrected mandatory hybrid decision (`AGENTS.md`, 28 Dec 2026):
//! - Mandatory hybrid `Ed25519 + ML-DSA-65` (FIPS 204) X.509-SVID & JWT-SVID
//!   end-to-end verification (both signatures mandatory over the exact same
//!   domain-separated bytes)
//! - Zero-effect refusals of classical-only (`ECDSA`/`Ed25519`), `ML-DSA-65`-only,
//!   corrupted-half, cross-payload spliced, and downgraded chains
//! - Persisted `EngineSettings` v57 `SpiffeFederationPolicy` runtime enforcement
//! - Additive SQLite v2 → v3 migration + read-only v2 compatibility (`spiffe-status`)
//! - Native HTTP/2 gRPC SPIFFE Workload API client over UDS with true open
//!   server-streaming `FetchX509SVID` behavior, private-key redaction, and guards.

use base64::Engine as _;
use std::collections::BTreeMap;
use std::time::Duration;
use swarm_engine::late_decision_relay::spiffe_workload_api::{
    encode_grpc_frame, encode_jwt_svid_response, encode_x509_svid_response,
    workload_x509_to_presented_and_bundle, SPIFFE_WORKLOAD_HEADER_NAME,
    SPIFFE_WORKLOAD_HEADER_VALUE,
};
use swarm_engine::late_decision_relay::{
    sha3_512_hex, BusinessRecipient, DecisionProposalEnvelope, DeputyReceiptEnvelope,
    EvidenceReadEnvelope, FederatedIdentityRegistry, HybridSignedDecisionProposal,
    HybridSignedDeputyReceipt, HybridSignedReadRequest, HybridSignedRevocationOrder,
    HybridSigningKey, HybridVerifyingKey, JwtSvidAlgorithm, LateDecisionRelayStore, PresentedSvid,
    ProposalAction, ProposalOutcome, RefusalReason, RevocationOrderEnvelope, RevocationOutcome,
    SpiffeJwkKey, SpiffePrincipalBinding, SpiffeTrustBundle, SpiffeWorkloadApiClient, SvidKind,
    WorkloadApiConfig, WorkloadJwtSvid, WorkloadX509Svid, WorkloadX509SvidResponse,
    AUTH_SCHEME_SPIFFE_HYBRID, LATE_DECISION_STORE_SCHEMA_VERSION, OID_HYBRID_ED25519_ML_DSA_65,
    SPIFFE_JWT_SVID_SIGNATURE_DOMAIN, SPIFFE_X509_SVID_SIGNATURE_DOMAIN,
};
use swarm_engine::SpiffeFederationPolicy;
use tempfile::tempdir;
use zeroize::Zeroizing;

struct CountingRecipient {
    closures: usize,
}

impl BusinessRecipient for CountingRecipient {
    fn apply_scope_closure(
        &mut self,
        _work_id: &str,
        _scope_id: &str,
        _proposal_id: &str,
        _generation: i64,
    ) -> Result<(), String> {
        self.closures += 1;
        Ok(())
    }
}

fn enabled_policy(domains: &[&str], audience: &str) -> SpiffeFederationPolicy {
    SpiffeFederationPolicy {
        enabled: true,
        workload_socket_path: "unix:///run/spire/sockets/agent.sock".into(),
        allowed_trust_domains: domains.iter().map(|s| (*s).to_owned()).collect(),
        expected_audience: audience.into(),
        workload_timeout_seconds: 5,
        workload_max_response_bytes: 262_144,
    }
}

// ---------------------------------------------------------------------------
// Minimal deterministic DER X.509 v3 certificate builder (mandatory hybrid Ed25519 + ML-DSA-65)
// ---------------------------------------------------------------------------

fn der_tlv(tag: u8, content: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(content.len() + 6);
    out.push(tag);
    if content.len() < 128 {
        out.push(content.len() as u8);
    } else if content.len() < 256 {
        out.push(0x81);
        out.push(content.len() as u8);
    } else {
        out.push(0x82);
        out.push((content.len() >> 8) as u8);
        out.push((content.len() & 0xff) as u8);
    }
    out.extend_from_slice(content);
    out
}

fn der_seq(parts: &[Vec<u8>]) -> Vec<u8> {
    let mut inner = Vec::new();
    for p in parts {
        inner.extend_from_slice(p);
    }
    der_tlv(0x30, &inner)
}

fn der_oid(bytes: &[u8]) -> Vec<u8> {
    der_tlv(0x06, bytes)
}

fn der_bit_string(bytes: &[u8]) -> Vec<u8> {
    let mut inner = Vec::with_capacity(bytes.len() + 1);
    inner.push(0x00);
    inner.extend_from_slice(bytes);
    der_tlv(0x03, &inner)
}

fn der_integer_u64(val: u64) -> Vec<u8> {
    let be = val.to_be_bytes();
    let first = be.iter().position(|&b| b != 0).unwrap_or(be.len() - 1);
    let mut slice = be[first..].to_vec();
    if slice[0] & 0x80 != 0 {
        slice.insert(0, 0x00);
    }
    der_tlv(0x02, &slice)
}

fn der_cn_name(cn: &str) -> Vec<u8> {
    let atv = der_seq(&[der_oid(&[0x55, 0x04, 0x03]), der_tlv(0x0c, cn.as_bytes())]);
    der_seq(&[der_tlv(0x31, &atv)])
}

fn der_hybrid_alg() -> Vec<u8> {
    der_seq(&[der_oid(OID_HYBRID_ED25519_ML_DSA_65)])
}

fn der_hybrid_spki(pub_key: &HybridVerifyingKey) -> Vec<u8> {
    der_seq(&[der_hybrid_alg(), der_bit_string(&pub_key.to_bytes())])
}

#[allow(clippy::too_many_arguments)]
fn build_hybrid_x509_cert(
    serial: u64,
    issuer_cn: &str,
    subject_cn: &str,
    not_before_utc: &str,
    not_after_utc: &str,
    subject_pub: &HybridVerifyingKey,
    is_ca: bool,
    uri_sans: &[&str],
    signer: &HybridSigningKey,
) -> Vec<u8> {
    let version = der_tlv(0xa0, &der_integer_u64(2));
    let serial_der = der_integer_u64(serial);
    let sig_alg = der_hybrid_alg();
    let issuer = der_cn_name(issuer_cn);
    let validity = der_seq(&[
        der_tlv(0x17, not_before_utc.as_bytes()),
        der_tlv(0x17, not_after_utc.as_bytes()),
    ]);
    let subject = der_cn_name(subject_cn);
    let spki = der_hybrid_spki(subject_pub);

    let mut exts = Vec::new();
    let bc_val = if is_ca {
        der_seq(&[der_tlv(0x01, &[0xff])])
    } else {
        der_seq(&[])
    };
    exts.push(der_seq(&[
        der_oid(&[0x55, 0x1d, 0x13]),
        der_tlv(0x01, &[0xff]),
        der_tlv(0x04, &bc_val),
    ]));

    if !uri_sans.is_empty() {
        let mut names = Vec::new();
        for uri in uri_sans {
            names.push(der_tlv(0x86, uri.as_bytes()));
        }
        let san_seq = der_seq(&names);
        exts.push(der_seq(&[
            der_oid(&[0x55, 0x1d, 0x11]),
            der_tlv(0x04, &san_seq),
        ]));
    }

    let exts_wrapped = der_tlv(0xa3, &der_seq(&exts));
    let tbs = der_seq(&[
        version,
        serial_der,
        sig_alg.clone(),
        issuer,
        validity,
        subject,
        spki,
        exts_wrapped,
    ]);
    let sig = signer
        .sign(SPIFFE_X509_SVID_SIGNATURE_DOMAIN, &tbs)
        .expect("sign hybrid ed25519+ml-dsa-65 tbs");
    der_seq(&[tbs, sig_alg, der_bit_string(&sig)])
}

fn make_hybrid_jwt(kid: &str, claims: &serde_json::Value, signer: &HybridSigningKey) -> String {
    let header = serde_json::json!({ "alg": "Ed25519+ML-DSA-65", "kid": kid, "typ": "JWT" });
    let h = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .encode(serde_json::to_vec(&header).unwrap());
    let p = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .encode(serde_json::to_vec(claims).unwrap());
    let signing_input = format!("{h}.{p}");
    let sig = signer
        .sign(SPIFFE_JWT_SVID_SIGNATURE_DOMAIN, signing_input.as_bytes())
        .unwrap();
    let s = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(&sig);
    format!("{signing_input}.{s}")
}

#[test]
fn hamada_spiffe_hybrid_x509_svid_mandate_refusal_and_post_expiry_audit() {
    let dir = tempdir().unwrap();
    let db_path = dir.path().join("relay-hybrid.sqlite3");
    let mut store = LateDecisionRelayStore::open(&db_path).unwrap();

    // 0. Mandatory hybrid key guards: single-algorithm Ed25519 (32 B) AND ML-DSA-65-only (1952 B) MUST be refused.
    assert_eq!(
        HybridVerifyingKey::from_bytes(&[0x42; 32]).unwrap_err().code(),
        "spiffe-hybrid-single-algorithm-refused"
    );
    assert_eq!(
        HybridVerifyingKey::from_bytes(&[0x99; 1952])
            .unwrap_err()
            .code(),
        "spiffe-hybrid-single-algorithm-refused"
    );

    // 1. Build mandatory hybrid Ed25519 + ML-DSA-65 Root CA + leaf X.509-SVIDs.
    let ca_key = HybridSigningKey::from_master_seed(&[0x01; 32]);
    let holder_key = HybridSigningKey::from_master_seed(&[0x11; 32]);
    let deputy_key = HybridSigningKey::from_master_seed(&[0x22; 32]);

    let root_ca_der = build_hybrid_x509_cert(
        1,
        "swarm-hybrid-root-ca",
        "swarm-hybrid-root-ca",
        "260101000000Z",
        "271231235959Z",
        &ca_key.verifying_key(),
        true,
        &[],
        &ca_key,
    );
    let holder_spiffe = "spiffe://swarm.example.org/workload/holder-old";
    let deputy_spiffe = "spiffe://swarm.example.org/workload/deputy-new";

    let holder_leaf_der = build_hybrid_x509_cert(
        0x101,
        "swarm-hybrid-root-ca",
        "holder-old",
        "261228000000Z",
        "261228120000Z",
        &holder_key.verifying_key(),
        false,
        &[holder_spiffe],
        &ca_key,
    );
    let deputy_leaf_der = build_hybrid_x509_cert(
        0x102,
        "swarm-hybrid-root-ca",
        "deputy-new",
        "261228000000Z",
        "261228120000Z",
        &deputy_key.verifying_key(),
        false,
        &[deputy_spiffe],
        &ca_key,
    );
    let multi_san_leaf_der = build_hybrid_x509_cert(
        0x103,
        "swarm-hybrid-root-ca",
        "holder-old",
        "261228000000Z",
        "261228120000Z",
        &holder_key.verifying_key(),
        false,
        &[holder_spiffe, deputy_spiffe],
        &ca_key,
    );

    let bundle = SpiffeTrustBundle {
        trust_domain: "swarm.example.org".into(),
        bundle_version: "hybrid-bundle-v1".into(),
        x509_root_authorities_der_base64: vec![
            base64::engine::general_purpose::STANDARD.encode(&root_ca_der),
        ],
        jwt_signing_keys: Vec::new(),
        revoked_x509_serials_hex: vec!["deadbeef".into()],
        revoked_jwt_kids: Vec::new(),
        issued_at: "2026-12-28T00:00:00Z".into(),
        refresh_hint_seconds: Some(300),
    };

    let holder_binding =
        SpiffePrincipalBinding::new("holder-old", holder_spiffe, holder_key.verifying_key())
            .unwrap();
    let deputy_binding =
        SpiffePrincipalBinding::new("deputy-new", deputy_spiffe, deputy_key.verifying_key())
            .unwrap();

    store
        .record_spiffe_trust_bundle(&bundle, "2026-12-28T09:00:00Z")
        .unwrap();
    store
        .record_spiffe_principal_binding(&holder_binding, "2026-12-28T09:00:00Z")
        .unwrap();
    store
        .record_spiffe_principal_binding(&deputy_binding, "2026-12-28T09:00:00Z")
        .unwrap();

    let mut registry = FederatedIdentityRegistry::new();
    registry.register_bundle(bundle).unwrap();
    registry.register_binding(holder_binding).unwrap();
    registry.register_binding(deputy_binding).unwrap();

    let policy = enabled_policy(&["swarm.example.org"], "swarm-late-decision");
    store
        .register_scope("work-1", "scope-1", "holder-old", 1, 1, true)
        .unwrap();

    let holder_svid = PresentedSvid::X509Svid {
        leaf_der_base64: base64::engine::general_purpose::STANDARD.encode(&holder_leaf_der),
        intermediates_der_base64: Vec::new(),
    };
    let deputy_svid = PresentedSvid::X509Svid {
        leaf_der_base64: base64::engine::general_purpose::STANDARD.encode(&deputy_leaf_der),
        intermediates_der_base64: Vec::new(),
    };
    let evidence = b"mandatory-hybrid-federated-evidence";

    // 2. Policy enforcement: disabled EngineSettings v57 policy refuses with zero mutation.
    let disabled_policy = SpiffeFederationPolicy {
        enabled: false,
        ..policy.clone()
    };
    let prop_disabled = HybridSignedDecisionProposal::sign(
        DecisionProposalEnvelope {
            schema_version: 1,
            proposal_id: "prop-policy-off".into(),
            work_id: "work-1".into(),
            scope_id: "scope-1".into(),
            author_principal_id: "holder-old".into(),
            generation: 1,
            scope_revision: 1,
            action: ProposalAction::CloseScope,
            evidence_digest: sha3_512_hex(evidence),
            expires_at: "2026-12-28T11:30:00Z".into(),
            reason: "must fail when v57 policy is disabled".into(),
        },
        &holder_key,
    )
    .unwrap();
    let mut recipient = CountingRecipient { closures: 0 };
    assert_eq!(
        store
            .submit_federated_proposal(
                &prop_disabled,
                evidence,
                &holder_svid,
                "2026-12-28T10:00:00Z",
                &disabled_policy,
                &registry,
                &mut recipient,
            )
            .unwrap_err()
            .code(),
        "spiffe-policy-federation-disabled"
    );
    assert_eq!(recipient.closures, 0);

    // 3. Single-algorithm (Ed25519 64 B, ML-DSA-65 3309 B), corrupted Ed25519 half alone,
    //    corrupted ML-DSA-65 half alone, and cross-payload splice MUST all refuse with zero closure.
    let valid_ed_flip = HybridSignedDecisionProposal::sign(
        DecisionProposalEnvelope {
            proposal_id: "prop-ed-flip".into(),
            ..prop_disabled.envelope.clone()
        },
        &holder_key,
    )
    .unwrap();
    let mut sig_ed_flip = valid_ed_flip.signature_bytes.clone();
    sig_ed_flip[0] ^= 0x01;

    let valid_pq_flip = HybridSignedDecisionProposal::sign(
        DecisionProposalEnvelope {
            proposal_id: "prop-pq-flip".into(),
            ..prop_disabled.envelope.clone()
        },
        &holder_key,
    )
    .unwrap();
    let mut sig_pq_flip = valid_pq_flip.signature_bytes.clone();
    sig_pq_flip[64] ^= 0x01;

    let mut sig_spliced = Vec::with_capacity(3373);
    sig_spliced.extend_from_slice(&valid_ed_flip.signature_bytes[..64]);
    sig_spliced.extend_from_slice(&valid_pq_flip.signature_bytes[64..]);

    for (pid, bad_sig, expected_reason) in [
        ("prop-ed-only-refused", vec![0xaa; 64], RefusalReason::SingleAlgorithmRefused),
        ("prop-mldsa-only-refused", vec![0xbb; 3309], RefusalReason::SingleAlgorithmRefused),
        ("prop-ed-flip", sig_ed_flip, RefusalReason::SignatureInvalid),
        ("prop-pq-flip", sig_pq_flip, RefusalReason::SignatureInvalid),
        ("prop-spliced", sig_spliced, RefusalReason::SignatureInvalid),
    ] {
        let mut bad_prop = prop_disabled.clone();
        bad_prop.envelope.proposal_id = pid.into();
        bad_prop.signature_bytes = bad_sig;
        let out_bad = store
            .submit_federated_proposal(
                &bad_prop,
                evidence,
                &holder_svid,
                "2026-12-28T10:00:00Z",
                &policy,
                &registry,
                &mut recipient,
            )
            .unwrap();
        assert!(
            matches!(out_bad, ProposalOutcome::Refused { reason, .. } if reason == expected_reason),
            "pid={pid}: got {out_bad:?}"
        );
    }
    assert_eq!(recipient.closures, 0);

    // 4. Classical ECDSA X.509-SVID, single-algorithm ML-DSA-65 X.509-SVID,
    //    AND 1-bit corrupted Ed25519-only / ML-DSA-65-only halves on a valid
    //    hybrid X.509-SVID leaf signature (and root CA self-signature) MUST
    //    refuse with zero closure.
    let classical_fake_der = der_seq(&[
        der_seq(&[der_integer_u64(1)]),
        der_seq(&[der_oid(&[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x02])]), // ecdsa-with-SHA256
        der_bit_string(&[0x30, 0x06, 0x02, 0x01, 0x01, 0x02, 0x01, 0x01]),
    ]);
    let pq_only_fake_der = der_seq(&[
        der_seq(&[der_integer_u64(1)]),
        der_seq(&[der_oid(&[0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x03, 0x12])]), // id-ml-dsa-65 alone
        der_bit_string(&vec![0xab; 3309]),
    ]);
    let mut leaf_ed_bad = holder_leaf_der.clone();
    let leaf_sig_offset = leaf_ed_bad.len() - 3373;
    leaf_ed_bad[leaf_sig_offset] ^= 0x01; // flip 1 bit in Ed25519 half only
    let mut leaf_pq_bad = holder_leaf_der.clone();
    leaf_pq_bad[leaf_sig_offset + 64] ^= 0x01; // flip 1 bit in ML-DSA-65 half only
    for (pid, fake_der) in [
        ("prop-classical-x509", classical_fake_der),
        ("prop-mldsa-only-x509", pq_only_fake_der),
        ("prop-hybrid-x509-ed-bitflip", leaf_ed_bad),
        ("prop-hybrid-x509-pq-bitflip", leaf_pq_bad),
    ] {
        let bad_svid = PresentedSvid::X509Svid {
            leaf_der_base64: base64::engine::general_purpose::STANDARD.encode(&fake_der),
            intermediates_der_base64: Vec::new(),
        };
        let mut bad_prop = prop_disabled.clone();
        bad_prop.envelope.proposal_id = pid.into();
        let out_bad = store
            .submit_federated_proposal(
                &bad_prop,
                evidence,
                &bad_svid,
                "2026-12-28T10:00:00Z",
                &policy,
                &registry,
                &mut recipient,
            )
            .unwrap();
        assert!(matches!(
            out_bad,
            ProposalOutcome::Refused {
                reason: RefusalReason::SvidInvalid,
                ..
            }
        ));
    }
    // Root CA self-signature corrupted in Ed25519 half alone or ML-DSA-65 half alone MUST fail bundle validation.
    let root_sig_offset = root_ca_der.len() - 3373;
    for flip_offset in [root_sig_offset, root_sig_offset + 64] {
        let mut bad_root = root_ca_der.clone();
        bad_root[flip_offset] ^= 0x01;
        let bad_bundle = SpiffeTrustBundle {
            trust_domain: "swarm.example.org".into(),
            bundle_version: "bundle-bad-root".into(),
            x509_root_authorities_der_base64: vec![
                base64::engine::general_purpose::STANDARD.encode(&bad_root),
            ],
            jwt_signing_keys: Vec::new(),
            revoked_x509_serials_hex: Vec::new(),
            revoked_jwt_kids: Vec::new(),
            issued_at: "2026-12-28T00:00:00Z".into(),
            refresh_hint_seconds: None,
        };
        assert_eq!(
            bad_bundle.validate().unwrap_err().code(),
            "spiffe-bundle-root-signature-invalid"
        );
    }

    // 5. Expired SVID, wrong SPIFFE ID, multi-URI SAN -> refused.
    let mut exp_prop = prop_disabled.clone();
    exp_prop.envelope.proposal_id = "prop-expired".into();
    exp_prop.envelope.expires_at = "2026-12-28T20:00:00Z".into();
    let exp_prop = HybridSignedDecisionProposal::sign(exp_prop.envelope, &holder_key).unwrap();
    assert!(matches!(
        store
            .submit_federated_proposal(
                &exp_prop,
                evidence,
                &holder_svid,
                "2026-12-28T13:00:00Z",
                &policy,
                &registry,
                &mut recipient,
            )
            .unwrap(),
        ProposalOutcome::Refused {
            reason: RefusalReason::SvidExpired,
            ..
        }
    ));

    let multi_san_svid = PresentedSvid::X509Svid {
        leaf_der_base64: base64::engine::general_purpose::STANDARD.encode(&multi_san_leaf_der),
        intermediates_der_base64: Vec::new(),
    };
    let mut multi_prop = prop_disabled.clone();
    multi_prop.envelope.proposal_id = "prop-multi-san".into();
    let multi_prop = HybridSignedDecisionProposal::sign(multi_prop.envelope, &holder_key).unwrap();
    assert!(matches!(
        store
            .submit_federated_proposal(
                &multi_prop,
                evidence,
                &multi_san_svid,
                "2026-12-28T10:00:00Z",
                &policy,
                &registry,
                &mut recipient,
            )
            .unwrap(),
        ProposalOutcome::Refused {
            reason: RefusalReason::SvidInvalid,
            ..
        }
    ));

    // 6. Positive post-relay mandatory-hybrid flow: stale proposal -> preserved piece -> deputy federated read & receipt.
    store
        .relay_scope_mandate(
            "work-1",
            "scope-1",
            "deputy-new",
            true,
            "2026-12-28T10:05:00Z",
            &[],
        )
        .unwrap();
    let stale_prop = HybridSignedDecisionProposal::sign(
        DecisionProposalEnvelope {
            schema_version: 1,
            proposal_id: "prop-stale-hybrid".into(),
            work_id: "work-1".into(),
            scope_id: "scope-1".into(),
            author_principal_id: "holder-old".into(),
            generation: 1,
            scope_revision: 1,
            action: ProposalAction::CloseScope,
            evidence_digest: sha3_512_hex(evidence),
            expires_at: "2026-12-28T11:30:00Z".into(),
            reason: "late closure after relay".into(),
        },
        &holder_key,
    )
    .unwrap();
    let piece_id = match store
        .submit_federated_proposal(
            &stale_prop,
            evidence,
            &holder_svid,
            "2026-12-28T10:10:00Z",
            &policy,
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
        other => panic!("expected Refused(StaleGeneration) with piece, got {other:?}"),
    };
    assert_eq!(recipient.closures, 0);

    let read_req = HybridSignedReadRequest::sign(
        EvidenceReadEnvelope {
            piece_id: piece_id.clone(),
            work_id: "work-1".into(),
            scope_id: "scope-1".into(),
            reader_principal_id: "deputy-new".into(),
            requested_at: "2026-12-28T10:12:00Z".into(),
        },
        &deputy_key,
    )
    .unwrap();
    let read = store
        .read_federated_evidence_piece(&read_req, &deputy_svid, &policy, &registry)
        .unwrap();
    assert_eq!(read.evidence_bytes, evidence);

    store
        .begin_handover_delivery(&piece_id, "deputy-new", "2026-12-28T10:13:00Z")
        .unwrap();
    let receipt = HybridSignedDeputyReceipt::sign(
        DeputyReceiptEnvelope {
            receipt_id: "rcpt-hybrid-1".into(),
            piece_id: piece_id.clone(),
            work_id: "work-1".into(),
            scope_id: "scope-1".into(),
            relay_generation: 2,
            evidence_digest: sha3_512_hex(evidence),
            deputy_principal_id: "deputy-new".into(),
            received_at: "2026-12-28T10:14:00Z".into(),
        },
        &deputy_key,
    )
    .unwrap();
    store
        .confirm_federated_deputy_receipt(&receipt, &deputy_svid, &policy, &registry)
        .unwrap();

    store.close().unwrap();
    let reopened = LateDecisionRelayStore::open_readonly(&db_path).unwrap();
    let prop_prov = reopened.list_federated_auth_provenance("prop-stale-hybrid").unwrap();
    assert_eq!(prop_prov.len(), 1);
    assert_eq!(prop_prov[0].auth_scheme, AUTH_SCHEME_SPIFFE_HYBRID);
    assert_eq!(prop_prov[0].spiffe_id, holder_spiffe);
    assert_eq!(prop_prov[0].svid_kind, SvidKind::X509Svid.as_str());
    let piece_prov = reopened.list_federated_auth_provenance(&piece_id).unwrap();
    assert_eq!(piece_prov.len(), 2);
    reopened.close().unwrap();
}

#[test]
fn hamada_spiffe_hybrid_jwt_svid_and_r4_revocation_order() {
    let dir = tempdir().unwrap();
    let db_path = dir.path().join("relay-jwt-hybrid.sqlite3");
    let mut store = LateDecisionRelayStore::open(&db_path).unwrap();

    let jwt_issuer_key = HybridSigningKey::from_master_seed(&[0x55; 32]);
    let auth_key = HybridSigningKey::from_master_seed(&[0x33; 32]);
    let auth_spiffe = "spiffe://corp.example.org/authority/revoker-1";

    let bundle = SpiffeTrustBundle {
        trust_domain: "corp.example.org".into(),
        bundle_version: "jwt-hybrid-v1".into(),
        x509_root_authorities_der_base64: Vec::new(),
        jwt_signing_keys: vec![SpiffeJwkKey {
            kid: "hyb-key-2026-01".into(),
            alg: JwtSvidAlgorithm::Ed25519MlDsa65,
            public_key_base64: base64::engine::general_purpose::STANDARD
                .encode(jwt_issuer_key.verifying_key().to_bytes()),
        }],
        revoked_x509_serials_hex: Vec::new(),
        revoked_jwt_kids: vec!["hyb-key-revoked".into()],
        issued_at: "2026-12-28T00:00:00Z".into(),
        refresh_hint_seconds: Some(60),
    };
    let auth_binding =
        SpiffePrincipalBinding::new("rev-auth-1", auth_spiffe, auth_key.verifying_key()).unwrap();
    store
        .record_spiffe_principal_binding(&auth_binding, "2026-12-28T09:00:00Z")
        .unwrap();

    let mut registry = FederatedIdentityRegistry::new();
    registry.register_bundle(bundle).unwrap();
    registry.register_binding(auth_binding).unwrap();

    let policy = enabled_policy(&["corp.example.org"], "swarm-late-decision");
    store
        .register_scope("work-r4", "scope-r4", "holder-old", 1, 1, true)
        .unwrap();
    store
        .grant_revocation_authority("work-r4", "scope-r4", "rev-auth-1", "2026-12-28T09:05:00Z")
        .unwrap();

    let order = HybridSignedRevocationOrder::sign(
        RevocationOrderEnvelope {
            schema_version: 1,
            order_id: "rev-hyb-1".into(),
            work_id: "work-r4".into(),
            scope_id: "scope-r4".into(),
            authority_principal_id: "rev-auth-1".into(),
            policy_version: "policy-v1".into(),
            expected_current_generation: 1,
            deputy_principal_id: "deputy-new".into(),
            deputy_can_close: true,
            extra_authorized_readers: Vec::new(),
            issued_at: "2026-12-28T10:00:00Z".into(),
        },
        &auth_key,
    )
    .unwrap();

    // Classical/single-algorithm/downgraded JWT algs (including ML-DSA-65 alone!) + crit header MUST refuse.
    for bad_alg in ["ES256", "EdDSA", "RS256", "none", "ML-DSA-65"] {
        let h = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(
            serde_json::to_vec(&serde_json::json!({"alg": bad_alg, "kid": "hyb-key-2026-01"}))
                .unwrap(),
        );
        let p = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(
            serde_json::to_vec(&serde_json::json!({"sub": auth_spiffe, "aud": "swarm-late-decision", "exp": 1798459200i64}))
                .unwrap(),
        );
        let fake_jwt = PresentedSvid::JwtSvid {
            token: format!("{h}.{p}.AAAA"),
            expected_audience: "swarm-late-decision".into(),
        };
        assert_eq!(
            store
                .apply_federated_revocation_order(
                    &order,
                    &fake_jwt,
                    "2026-12-28T10:01:00Z",
                    &policy,
                    &registry,
                )
                .unwrap_err()
                .code(),
            "spiffe-jwt-non-hybrid-alg-refused",
            "alg={bad_alg}"
        );
    }

    let crit_h = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(
        serde_json::to_vec(&serde_json::json!({"alg": "Ed25519+ML-DSA-65", "kid": "hyb-key-2026-01", "crit": ["exp"]}))
            .unwrap(),
    );
    let crit_jwt = PresentedSvid::JwtSvid {
        token: format!("{crit_h}.e30.AAAA"),
        expected_audience: "swarm-late-decision".into(),
    };
    assert_eq!(
        store
            .apply_federated_revocation_order(
                &order,
                &crit_jwt,
                "2026-12-28T10:01:00Z",
                &policy,
                &registry,
            )
            .unwrap_err()
            .code(),
        "spiffe-jwt-crit-unsupported"
    );

    // Valid mandatory hybrid Ed25519 + ML-DSA-65 JWT-SVID + corrupted half refusals.
    let valid_jwt = make_hybrid_jwt(
        "hyb-key-2026-01",
        &serde_json::json!({
            "sub": auth_spiffe,
            "aud": ["swarm-late-decision"],
            "exp": 1798459200i64,
            "iat": 1798440000i64
        }),
        &jwt_issuer_key,
    );
    // Flip 1 bit in Ed25519 half and 1 bit in ML-DSA-65 half of JWT signature -> refused.
    let jwt_parts: Vec<&str> = valid_jwt.split('.').collect();
    let jwt_sig_raw = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(jwt_parts[2])
        .unwrap();
    for flip_idx in [0usize, 64usize] {
        let mut flipped = jwt_sig_raw.clone();
        flipped[flip_idx] ^= 0x01;
        let bad_jwt = PresentedSvid::JwtSvid {
            token: format!(
                "{}.{}.{}",
                jwt_parts[0],
                jwt_parts[1],
                base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(&flipped)
            ),
            expected_audience: "swarm-late-decision".into(),
        };
        assert_eq!(
            store
                .apply_federated_revocation_order(
                    &order,
                    &bad_jwt,
                    "2026-12-28T10:01:30Z",
                    &policy,
                    &registry,
                )
                .unwrap_err()
                .code(),
            "spiffe-jwt-signature-invalid"
        );
    }

    let presented_jwt = PresentedSvid::JwtSvid {
        token: valid_jwt,
        expected_audience: "swarm-late-decision".into(),
    };
    let applied = store
        .apply_federated_revocation_order(
            &order,
            &presented_jwt,
            "2026-12-28T10:02:00Z",
            &policy,
            &registry,
        )
        .unwrap();
    assert!(matches!(applied, RevocationOutcome::Applied { .. }));
    let dup = store
        .apply_federated_revocation_order(
            &order,
            &presented_jwt,
            "2026-12-28T10:03:00Z",
            &policy,
            &registry,
        )
        .unwrap();
    assert!(matches!(dup, RevocationOutcome::Duplicate { .. }));

    // Unauthorized federated principal reusing an existing order_id with conflicting policy_version
    // MUST be refused with UnauthorizedRevocation WITHOUT polluting revocation_conflicts.
    let rogue_key = HybridSigningKey::from_master_seed(&[0x77; 32]);
    let rogue_spiffe = "spiffe://corp.example.org/authority/rogue-1";
    let rogue_binding =
        SpiffePrincipalBinding::new("rogue-auth", rogue_spiffe, rogue_key.verifying_key()).unwrap();
    store
        .record_spiffe_principal_binding(&rogue_binding, "2026-12-28T10:03:30Z")
        .unwrap();
    registry.register_binding(rogue_binding).unwrap();
    let rogue_jwt = PresentedSvid::JwtSvid {
        token: make_hybrid_jwt(
            "hyb-key-2026-01",
            &serde_json::json!({
                "sub": rogue_spiffe,
                "aud": ["swarm-late-decision"],
                "exp": 1798459200i64
            }),
            &jwt_issuer_key,
        ),
        expected_audience: "swarm-late-decision".into(),
    };
    let rogue_conflict = HybridSignedRevocationOrder::sign(
        RevocationOrderEnvelope {
            schema_version: 1,
            order_id: "rev-hyb-1".into(),
            work_id: "work-r4".into(),
            scope_id: "scope-r4".into(),
            authority_principal_id: "rogue-auth".into(),
            policy_version: "policy-v99".into(),
            expected_current_generation: 1,
            deputy_principal_id: "deputy-new".into(),
            deputy_can_close: true,
            extra_authorized_readers: Vec::new(),
            issued_at: "2026-12-28T10:03:40Z".into(),
        },
        &rogue_key,
    )
    .unwrap();
    assert_eq!(
        store
            .apply_federated_revocation_order(
                &rogue_conflict,
                &rogue_jwt,
                "2026-12-28T10:03:45Z",
                &policy,
                &registry,
            )
            .unwrap_err()
            .code(),
        "revocation-authority-not-granted"
    );
    assert!(store.revocation_conflicts("rev-hyb-1").unwrap().is_empty());

    // Revoking persisted binding atomically blocks subsequent federated orders.
    assert!(store
        .revoke_spiffe_principal_binding("rev-auth-1", "2026-12-28T10:04:00Z")
        .unwrap());
    let order2 = HybridSignedRevocationOrder::sign(
        RevocationOrderEnvelope {
            schema_version: 1,
            order_id: "rev-hyb-2".into(),
            work_id: "work-r4".into(),
            scope_id: "scope-r4".into(),
            authority_principal_id: "rev-auth-1".into(),
            policy_version: "policy-v2".into(),
            expected_current_generation: 2,
            deputy_principal_id: "deputy-3".into(),
            deputy_can_close: true,
            extra_authorized_readers: Vec::new(),
            issued_at: "2026-12-28T10:05:00Z".into(),
        },
        &auth_key,
    )
    .unwrap();
    assert_eq!(
        store
            .apply_federated_revocation_order(
                &order2,
                &presented_jwt,
                "2026-12-28T10:06:00Z",
                &policy,
                &registry,
            )
            .unwrap_err()
            .code(),
        "spiffe-binding-revoked"
    );
    store.close().unwrap();
}

#[test]
fn hamada_spiffe_sqlite_v2_to_v3_additive_migration_and_readonly_compat() {
    let dir = tempdir().unwrap();
    let db_path = dir.path().join("legacy-v2.sqlite3");

    let store = LateDecisionRelayStore::open(&db_path).unwrap();
    store.close().unwrap();
    let conn = rusqlite::Connection::open(&db_path).unwrap();
    conn.execute_batch(
        "DROP TABLE spiffe_trust_bundles;
         DROP TABLE spiffe_principal_bindings;
         DROP TABLE federated_auth_provenance;
         PRAGMA main.user_version = 2;",
    )
    .unwrap();
    conn.close().unwrap();

    // open_readonly MUST accept v2 AND return empty lists for SPIFFE tables without erroring.
    let ro = LateDecisionRelayStore::open_readonly(&db_path).unwrap();
    assert!(ro.list_spiffe_trust_bundles().unwrap().is_empty());
    assert!(ro.list_spiffe_principal_bindings().unwrap().is_empty());
    assert!(ro.list_federated_auth_provenance("any").unwrap().is_empty());
    ro.close().unwrap();

    let conn = rusqlite::Connection::open(&db_path).unwrap();
    let v_before: i64 = conn
        .query_row("PRAGMA main.user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(v_before, 2);
    conn.close().unwrap();

    // Writable open upgrades v2 -> v3 additively.
    let upgraded = LateDecisionRelayStore::open(&db_path).unwrap();
    assert!(upgraded.list_spiffe_trust_bundles().unwrap().is_empty());
    upgraded.close().unwrap();

    let conn = rusqlite::Connection::open(&db_path).unwrap();
    let v_after: i64 = conn
        .query_row("PRAGMA main.user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(v_after, LATE_DECISION_STORE_SCHEMA_VERSION);
    conn.close().unwrap();
}

#[test]
fn hamada_spiffe_workload_api_grpc_uds_streaming_and_security_guards() {
    let dir = tempdir().unwrap();
    let socket_path = dir.path().join("spire-agent.sock");
    let symlink_path = dir.path().join("spire-link.sock");
    std::os::unix::fs::symlink(&socket_path, &symlink_path).unwrap();
    let regular_file = dir.path().join("not-a-socket");
    std::fs::write(&regular_file, b"hello").unwrap();

    let ca_key = HybridSigningKey::from_master_seed(&[0x61; 32]);
    let agent_key = HybridSigningKey::from_master_seed(&[0x62; 32]);
    let workload_spiffe = "spiffe://uds.example.org/workload/agent-1";

    let root_ca_der = build_hybrid_x509_cert(
        1,
        "uds-hybrid-root-ca",
        "uds-hybrid-root-ca",
        "260101000000Z",
        "271231235959Z",
        &ca_key.verifying_key(),
        true,
        &[],
        &ca_key,
    );
    let leaf_der = build_hybrid_x509_cert(
        0x42,
        "uds-hybrid-root-ca",
        "agent-1",
        "261228000000Z",
        "261228120000Z",
        &agent_key.verifying_key(),
        false,
        &[workload_spiffe],
        &ca_key,
    );
    let x509_resp = WorkloadX509SvidResponse {
        svids: vec![WorkloadX509Svid {
            spiffe_id: workload_spiffe.into(),
            x509_svid_chain_der: vec![leaf_der],
            x509_svid_key_der: Zeroizing::new(vec![0xde, 0xad, 0xbe, 0xef]),
            bundle_der: vec![root_ca_der],
            hint: "primary".into(),
        }],
        crls_der: Vec::new(),
        federated_bundles: BTreeMap::new(),
    };
    // Verify private key is redacted in Debug and omitted from Serialize.
    let dbg_str = format!("{:?}", x509_resp.svids[0]);
    assert!(dbg_str.contains("<redacted>"));
    assert!(!dbg_str.contains("222")); // 0xde
    let json_str = serde_json::to_string(&x509_resp.svids[0]).unwrap();
    assert!(!json_str.contains("x509_svid_key_der"));

    let x509_frame = encode_grpc_frame(&encode_x509_svid_response(&x509_resp)).unwrap();
    let jwt_token = make_hybrid_jwt(
        "uds-hyb-kid-1",
        &serde_json::json!({
            "sub": workload_spiffe,
            "aud": ["swarm-uds"],
            "exp": 1798459200i64
        }),
        &ca_key,
    );
    let jwt_frame = encode_grpc_frame(&encode_jwt_svid_response(&[WorkloadJwtSvid {
        spiffe_id: workload_spiffe.into(),
        svid: jwt_token.clone(),
        hint: "jwt-primary".into(),
    }]))
    .unwrap();

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();

    rt.block_on(async move {
        let listener = tokio::net::UnixListener::bind(&socket_path).unwrap();
        let x509_frame_srv = x509_frame.clone();
        let jwt_frame_srv = jwt_frame.clone();
        let server_task = tokio::spawn(async move {
            for _ in 0..3 {
                let Ok((stream, _)) = listener.accept().await else {
                    break;
                };
                let x509_f = x509_frame_srv.clone();
                let jwt_f = jwt_frame_srv.clone();
                tokio::spawn(async move {
                    let mut conn = h2::server::handshake(stream).await.unwrap();
                    while let Some(Ok((req, mut respond))) = conn.accept().await {
                        let hdr_ok = req
                            .headers()
                            .get(SPIFFE_WORKLOAD_HEADER_NAME)
                            .and_then(|v| v.to_str().ok())
                            == Some(SPIFFE_WORKLOAD_HEADER_VALUE);
                        assert!(hdr_ok, "missing mandatory workload.spiffe.io: true header");
                        let path = req.uri().path().to_owned();
                        let resp = c_http::Response::builder()
                            .status(c_http::StatusCode::OK)
                            .header("content-type", "application/grpc")
                            .body(())
                            .unwrap();
                        let mut send = respond.send_response(resp, false).unwrap();
                        if path.ends_with("FetchX509SVID") {
                            // True SPIRE Agent server-streaming behavior: send first frame
                            // and KEEP STREAM OPEN (no END_STREAM / no trailers) while
                            // continuing to drive the h2 connection so DATA flushes immediately.
                            send.send_data(bytes::Bytes::from(x509_f.clone()), false)
                                .unwrap();
                            tokio::spawn(async move {
                                let _keep_stream_open = send;
                                tokio::time::sleep(Duration::from_secs(30)).await;
                            });
                        } else {
                            send.send_data(bytes::Bytes::from(jwt_f.clone()), false)
                                .unwrap();
                            let mut trailers = c_http::HeaderMap::new();
                            trailers.insert("grpc-status", "0".parse().unwrap());
                            send.send_trailers(trailers).unwrap();
                        }
                    }
                });
            }
        });

        // Guard: nested Tokio runtime in *_blocking refuses instead of panicking.
        let policy_cfg = SpiffeFederationPolicy {
            enabled: true,
            workload_socket_path: format!("unix://{}", socket_path.display()),
            allowed_trust_domains: vec!["uds.example.org".into()],
            expected_audience: "swarm-uds".into(),
            workload_timeout_seconds: 2,
            workload_max_response_bytes: 262_144,
        };
        let client = SpiffeWorkloadApiClient::new(policy_cfg.workload_api_config().unwrap());
        assert_eq!(
            client.fetch_x509_svid_blocking().unwrap_err().code(),
            "spiffe-workload-nested-runtime"
        );

        // Guard: symlink socket refused before connect.
        let symlink_client = SpiffeWorkloadApiClient::new(WorkloadApiConfig {
            socket_path: format!("unix://{}", symlink_path.display()),
            timeout: Duration::from_secs(2),
            max_response_bytes: 65_536,
        });
        assert_eq!(
            symlink_client.fetch_x509_svid().await.unwrap_err().code(),
            "spiffe-workload-socket-symlink"
        );

        // Guard: regular file refused before connect.
        let file_client = SpiffeWorkloadApiClient::new(WorkloadApiConfig {
            socket_path: regular_file.to_string_lossy().into_owned(),
            timeout: Duration::from_secs(2),
            max_response_bytes: 65_536,
        });
        assert_eq!(
            file_client.fetch_x509_svid().await.unwrap_err().code(),
            "spiffe-workload-socket-not-unix-socket"
        );

        // Guard: oversized response cap refused.
        let tiny_cap_client = SpiffeWorkloadApiClient::new(WorkloadApiConfig {
            socket_path: format!("unix://{}", socket_path.display()),
            timeout: Duration::from_secs(2),
            max_response_bytes: 64,
        });
        assert_eq!(
            tiny_cap_client.fetch_x509_svid().await.unwrap_err().code(),
            "spiffe-workload-response-too-large"
        );

        // Server-streaming FetchX509SVID MUST return immediately on first frame
        // even though server keeps the stream open for 30s (timeout is 2s!).
        let fetched_x509 = client.fetch_x509_svid().await.unwrap();
        assert_eq!(fetched_x509.svids.len(), 1);
        assert_eq!(fetched_x509.svids[0].spiffe_id, workload_spiffe);

        let (presented_x509, bundle) = workload_x509_to_presented_and_bundle(
            &fetched_x509.svids[0],
            "uds-pq-bundle-v1",
            "2026-12-28T09:50:00Z",
        )
        .unwrap();

        let binding =
            SpiffePrincipalBinding::new("agent-1", workload_spiffe, agent_key.verifying_key())
                .unwrap();
        let mut registry = FederatedIdentityRegistry::new();
        registry.register_bundle(bundle).unwrap();
        registry.register_binding(binding.clone()).unwrap();

        let db_path = dir.path().join("uds-hybrid-relay.sqlite3");
        let mut store = LateDecisionRelayStore::open(&db_path).unwrap();
        store
            .record_spiffe_principal_binding(&binding, "2026-12-28T09:50:00Z")
            .unwrap();
        store
            .register_scope("work-uds", "scope-uds", "agent-1", 1, 1, true)
            .unwrap();
        let evidence = b"uds-fetched-hybrid-evidence";
        let proposal = HybridSignedDecisionProposal::sign(
            DecisionProposalEnvelope {
                schema_version: 1,
                proposal_id: "prop-uds-hyb-1".into(),
                work_id: "work-uds".into(),
                scope_id: "scope-uds".into(),
                author_principal_id: "agent-1".into(),
                generation: 1,
                scope_revision: 1,
                action: ProposalAction::CloseScope,
                evidence_digest: sha3_512_hex(evidence),
                expires_at: "2026-12-28T11:30:00Z".into(),
                reason: "uds-sourced mandatory hybrid Ed25519+ML-DSA-65 x509 svid".into(),
            },
            &agent_key,
        )
        .unwrap();
        let mut recipient = CountingRecipient { closures: 0 };
        let outcome = store
            .submit_federated_proposal(
                &proposal,
                evidence,
                &presented_x509,
                "2026-12-28T10:00:00Z",
                &policy_cfg,
                &registry,
                &mut recipient,
            )
            .unwrap();
        assert!(
            matches!(outcome, ProposalOutcome::Accepted { .. }),
            "expected Accepted, got {outcome:?}"
        );
        assert_eq!(recipient.closures, 1);

        // Unary FetchJWTSVID over real HTTP/2 gRPC UDS.
        let fetched_jwt = client
            .fetch_jwt_svid(&["swarm-uds".into()], Some(workload_spiffe))
            .await
            .unwrap();
        assert_eq!(fetched_jwt.len(), 1);
        assert_eq!(fetched_jwt[0].svid, jwt_token);

        store.close().unwrap();
        server_task.abort();
    });
}
