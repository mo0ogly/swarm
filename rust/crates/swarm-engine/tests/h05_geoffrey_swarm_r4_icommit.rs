//! H05-Geoffrey-Swarm-R4: Transactional `I_COMMIT` last-use authority tests
//! covering all 5 non-HTTP operation families (`agent.create`, `tool.invoke`,
//! `memory.read`, `memory.summarize`, `memory.transmit`) and full M25+IA2.2
//! memory summary usage admission under held shared `reserve_trust(false)`.
//!
//! Strictly post-quantum: zero Ed25519 / X25519 / RSA / ECDSA / hybrid usage.

#![cfg(unix)]

use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use swarm_engine::{
    agent_identity_kernel::{Actor, GoTime, Grant, Instance, Request, Snapshot},
    IdentityCommitError, RootStore, SystemEnvironment,
};
use swarm_identity_contract::{Permission, Principal, Scope};

const ADMIN_TOKEN: &str = "r4-admin-bearer-0123456789abcdef";
const AGENT_B_TOKEN: &str = "r4-agent-b-bearer-0123456789abcd";
const AGENT_C_TOKEN: &str = "r4-agent-c-bearer-0123456789abcd";

fn sha_hex(ch: char) -> String {
    std::iter::repeat_n(ch, 64).collect()
}

fn go_time(raw: &str) -> GoTime {
    GoTime(
        time::OffsetDateTime::parse(raw, &time::format_description::well_known::Rfc3339)
            .expect("valid RFC3339 fixture timestamp"),
    )
}

fn principal(id: &str, kind: &str) -> Principal {
    Principal {
        id: id.to_owned(),
        kind: kind.to_owned(),
        issuer: "urn:swarm:fixture:issuer".to_owned(),
        subject: format!("sub:{id}"),
    }
}

fn actor(id: &str, kind: &str, instance_id: &str) -> Actor {
    Actor {
        principal: principal(id, kind),
        instance_id: instance_id.to_owned(),
    }
}

fn perm(op: &str, resource: &str) -> Permission {
    Permission {
        operation: op.to_owned(),
        resource: resource.to_owned(),
    }
}

fn scope(work_id: &str) -> Scope {
    Scope {
        work_id: work_id.to_owned(),
        plan_version: 2,
        plan_digest: sha_hex('a'),
    }
}

fn base_policy() -> serde_json::Value {
    json!({
        "mandate_ttl_seconds": 3600,
        "unknown_reconcile_seconds": 0,
        "evidence_retention_days": 365,
        "require_separation": true
    })
}

fn setup_trust_root(root: &Path) -> RootStore {
    let store = RootStore::initialize(root, &mut SystemEnvironment).expect("init RootStore");
    let cfg = json!({
        "schema_version": 1,
        "event_id": "cfg-r4-init",
        "expected_revision": 0,
        "reason": "Bootstrap H05-R4 engine test root",
        "policy": base_policy(),
        "delegation": { "max_depth": 4 },
        "identities": [
            {
                "subject": "admin-root",
                "integrity": 3,
                "roles": ["admin", "requester", "approver", "effect"],
                "token": ADMIN_TOKEN
            },
            {
                "subject": "agent-b",
                "integrity": 2,
                "roles": ["effect"],
                "token": AGENT_B_TOKEN
            },
            {
                "subject": "agent-c",
                "integrity": 2,
                "roles": ["effect"],
                "token": AGENT_C_TOKEN
            }
        ]
    });
    let raw = serde_json::to_vec(&cfg).unwrap();
    store
        .trust("config-apply", &raw, "")
        .expect("config-apply revision 1");
    store
}

fn build_bc_snapshot(sc: &Scope, trust_rev: i64) -> (Snapshot, BTreeSet<String>) {
    let root_issuer = actor("admin-root", "service", "");
    let not_before = Some(go_time("2026-10-01T00:00:00Z"));
    let expires_at = Some(go_time("2027-10-01T00:00:00Z"));

    let grant_b = Grant {
        id: "grant-b".to_owned(),
        parent_id: String::new(),
        issuer: root_issuer.clone(),
        holder: actor("agent-b", "service", "inst-b"),
        scope: sc.clone(),
        trust_revision: trust_rev,
        permissions: vec![
            perm("agent.create", "role/worker-b"),
            perm("tool.invoke", "tool/write-b"),
            perm("memory.read", "memory/b-doc"),
            perm("memory.summarize", "memory/b-doc"),
            perm("memory.transmit", "memory/b-doc"),
        ],
        delegable: vec![],
        not_before,
        expires_at,
        revoked_at: None,
    };
    let grant_b2 = Grant {
        id: "grant-b2".to_owned(),
        parent_id: String::new(),
        issuer: root_issuer.clone(),
        holder: actor("agent-b", "service", "inst-b2"),
        scope: sc.clone(),
        trust_revision: trust_rev,
        permissions: vec![perm("tool.invoke", "tool/write-b2")],
        delegable: vec![],
        not_before,
        expires_at,
        revoked_at: None,
    };
    let grant_c = Grant {
        id: "grant-c".to_owned(),
        parent_id: String::new(),
        issuer: root_issuer,
        holder: actor("agent-c", "service", "inst-c"),
        scope: sc.clone(),
        trust_revision: trust_rev,
        permissions: vec![
            perm("agent.create", "role/worker-c"),
            perm("tool.invoke", "tool/write-c"),
            perm("memory.read", "memory/c-doc"),
            perm("memory.summarize", "memory/c-doc"),
            perm("memory.transmit", "memory/c-doc"),
        ],
        delegable: vec![],
        not_before,
        expires_at,
        revoked_at: None,
    };

    let inst_b = Instance {
        id: "inst-b".to_owned(),
        logical_agent_id: "logical-b".to_owned(),
        principal: principal("agent-b", "service"),
        scope: sc.clone(),
        grant_id: "grant-b".to_owned(),
        binding_id: "bind-b".to_owned(),
        revoked_at: None,
    };
    let inst_b2 = Instance {
        id: "inst-b2".to_owned(),
        logical_agent_id: "logical-b2".to_owned(),
        principal: principal("agent-b", "service"),
        scope: sc.clone(),
        grant_id: "grant-b2".to_owned(),
        binding_id: "bind-b2".to_owned(),
        revoked_at: None,
    };
    let inst_c = Instance {
        id: "inst-c".to_owned(),
        logical_agent_id: "logical-c".to_owned(),
        principal: principal("agent-c", "service"),
        scope: sc.clone(),
        grant_id: "grant-c".to_owned(),
        binding_id: "bind-c".to_owned(),
        revoked_at: None,
    };

    let mut grants = BTreeMap::new();
    grants.insert(grant_b.id.clone(), grant_b);
    grants.insert(grant_b2.id.clone(), grant_b2);
    grants.insert(grant_c.id.clone(), grant_c);

    let mut instances = BTreeMap::new();
    instances.insert(inst_b.id.clone(), inst_b);
    instances.insert(inst_b2.id.clone(), inst_b2);
    instances.insert(inst_c.id.clone(), inst_c);

    let snapshot = Snapshot {
        schema: 1,
        revision: 1,
        grants,
        instances,
    };
    let roots = BTreeSet::from([
        "grant-b".to_owned(),
        "grant-b2".to_owned(),
        "grant-c".to_owned(),
    ]);
    (snapshot, roots)
}

#[test]
fn h05_r4_01_all_five_icommit_families_admit_and_reject_tampered_or_stale_authority() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = setup_trust_root(dir.path());
    let sc = scope("work-r4-01");
    let (snapshot, roots) = build_bc_snapshot(&sc, 1);
    let at = go_time("2026-12-28T10:00:00Z");

    // Pre-initialization admission fails cleanly without invoking sink.
    let sink_hits = AtomicUsize::new(0);
    let req_create = Request {
        schema: 1,
        event_id: "ev-pre-init".to_owned(),
        scope: sc.clone(),
        grant_id: "grant-b".to_owned(),
        operation: "agent.create".to_owned(),
        resource: "role/worker-b".to_owned(),
        content_digest: sha_hex('1'),
    };
    let pre_err = store
        .with_identity_operation_admission(
            AGENT_B_TOKEN,
            &actor("agent-b", "service", "inst-b"),
            "bind-b",
            &sha_hex('f'),
            &req_create,
            at,
            Some(1),
            Some(1),
            None,
            |_| {
                sink_hits.fetch_add(1, Ordering::SeqCst);
            },
        )
        .unwrap_err();
    assert!(matches!(pre_err, IdentityCommitError::NotInitialized));
    assert_eq!(sink_hits.load(Ordering::SeqCst), 0);

    // Non-admin cannot apply identity authority.
    let non_admin = store
        .apply_identity_authority(AGENT_B_TOKEN, &snapshot, &sc, &roots, Some(1), Some(0))
        .unwrap_err();
    assert_eq!(non_admin.code(), "authorization_required");

    // Admin persists identity snapshot + separate authority binding.
    let receipt = store
        .apply_identity_authority(ADMIN_TOKEN, &snapshot, &sc, &roots, Some(1), Some(0))
        .expect("apply initial identity authority");
    assert_eq!(receipt.snapshot_revision, 1);
    assert_eq!(receipt.trust_revision, 1);
    assert_eq!(receipt.publication, "recorded");
    store.close().expect("close initial store");

    // Reopen RootStore (persistence across reopen) and admit ALL 5 I_OPS families!
    let reopened = RootStore::open(dir.path(), true).expect("reopen RootStore");
    let five_ops = [
        ("ev-op-1", "agent.create", "role/worker-b"),
        ("ev-op-2", "tool.invoke", "tool/write-b"),
        ("ev-op-3", "memory.read", "memory/b-doc"),
        ("ev-op-4", "memory.summarize", "memory/b-doc"),
        ("ev-op-5", "memory.transmit", "memory/b-doc"),
    ];
    let mut first_decision = None;
    for (ev, op, res) in five_ops {
        let req = Request {
            schema: 1,
            event_id: ev.to_owned(),
            scope: sc.clone(),
            grant_id: "grant-b".to_owned(),
            operation: op.to_owned(),
            resource: res.to_owned(),
            content_digest: sha_hex('2'),
        };
        let decision = reopened
            .with_identity_operation_admission(
                AGENT_B_TOKEN,
                &actor("agent-b", "service", "inst-b"),
                "bind-b",
                &sha_hex('f'),
                &req,
                at,
                Some(1),
                Some(1),
                None,
                |adm| {
                    assert_eq!(adm.operation(), op);
                    assert_eq!(adm.resource(), res);
                    assert_eq!(adm.grant_id(), "grant-b");
                    assert_eq!(adm.snapshot_revision(), 1);
                    assert_eq!(adm.trust_revision(), 1);
                    sink_hits.fetch_add(1, Ordering::SeqCst);
                    adm.decision().clone()
                },
            )
            .unwrap_or_else(|e| panic!("family {op} should admit: {e}"));
        if first_decision.is_none() {
            first_decision = Some((req, decision));
        }
    }
    assert_eq!(sink_hits.load(Ordering::SeqCst), 5);

    // Decision reuse works while authority is unchanged.
    let (reuse_req, reuse_dec) = first_decision.unwrap();
    reopened
        .with_identity_operation_admission(
            AGENT_B_TOKEN,
            &actor("agent-b", "service", "inst-b"),
            "bind-b",
            &sha_hex('f'),
            &reuse_req,
            at,
            Some(1),
            Some(1),
            Some(&reuse_dec),
            |_| {
                sink_hits.fetch_add(1, Ordering::SeqCst);
            },
        )
        .expect("decision reuse succeeds while unchanged");
    assert_eq!(sink_hits.load(Ordering::SeqCst), 6);

    // Security guard 1: unauthenticated caller rejected BEFORE revision probing.
    let unauth_err = reopened
        .with_identity_operation_admission(
            "invalid-bearer",
            &actor("agent-b", "service", "inst-b"),
            "bind-b",
            &sha_hex('f'),
            &reuse_req,
            at,
            Some(999),
            Some(999),
            None,
            |_| {
                sink_hits.fetch_add(1, Ordering::SeqCst);
            },
        )
        .unwrap_err();
    assert!(unauth_err.is_trust_authorization_refusal());
    assert_eq!(sink_hits.load(Ordering::SeqCst), 6);

    // Security guard 2: valid agent-c token cannot spoof agent-b's Actor.
    let spoof_err = reopened
        .with_identity_operation_admission(
            AGENT_C_TOKEN,
            &actor("agent-b", "service", "inst-b"),
            "bind-b",
            &sha_hex('f'),
            &reuse_req,
            at,
            Some(1),
            Some(1),
            None,
            |_| {
                sink_hits.fetch_add(1, Ordering::SeqCst);
            },
        )
        .unwrap_err();
    assert!(spoof_err.is_trust_authorization_refusal());
    assert_eq!(sink_hits.load(Ordering::SeqCst), 6);

    // Security guard 3: tampered snapshot file alone cannot confer authority.
    let snap_path = dir.path().join(".swarm").join("agent-identity-snapshot.json");
    let orig_snap_bytes = std::fs::read(&snap_path).expect("read original snapshot");
    let mut tampered = snapshot.clone();
    tampered
        .grants
        .get_mut("grant-b")
        .unwrap()
        .permissions
        .push(perm("tool.invoke", "tool/unauthorized-extra"));
    std::fs::write(&snap_path, serde_json::to_vec_pretty(&tampered).unwrap()).unwrap();
    let extra_req = Request {
        schema: 1,
        event_id: "ev-tampered".to_owned(),
        scope: sc.clone(),
        grant_id: "grant-b".to_owned(),
        operation: "tool.invoke".to_owned(),
        resource: "tool/unauthorized-extra".to_owned(),
        content_digest: sha_hex('3'),
    };
    let tamper_err = reopened
        .with_identity_operation_admission(
            AGENT_B_TOKEN,
            &actor("agent-b", "service", "inst-b"),
            "bind-b",
            &sha_hex('f'),
            &extra_req,
            at,
            Some(1),
            Some(1),
            None,
            |_| {
                sink_hits.fetch_add(1, Ordering::SeqCst);
            },
        )
        .unwrap_err();
    assert_eq!(tamper_err.code(), "agent-identity-snapshot-changed");
    assert_eq!(sink_hits.load(Ordering::SeqCst), 6);
    std::fs::write(&snap_path, &orig_snap_bytes).unwrap();

    // Security guard 4: Trust config-apply bumps st.revision -> stale authority refused.
    let cfg_v2 = json!({
        "schema_version": 1,
        "event_id": "cfg-r4-rev2",
        "expected_revision": 1,
        "reason": "Bump Trust config revision to test stale identity authority",
        "policy": base_policy(),
        "delegation": { "max_depth": 4 },
        "identities": [
            {
                "subject": "admin-root",
                "integrity": 3,
                "roles": ["admin", "requester", "approver", "effect"],
                "token": ADMIN_TOKEN
            },
            {
                "subject": "agent-b",
                "integrity": 2,
                "roles": ["effect"],
                "token": AGENT_B_TOKEN
            },
            {
                "subject": "agent-c",
                "integrity": 2,
                "roles": ["effect"],
                "token": AGENT_C_TOKEN
            }
        ]
    });
    reopened
        .trust("config-apply", &serde_json::to_vec(&cfg_v2).unwrap(), ADMIN_TOKEN)
        .expect("bump Trust config to revision 2");
    let stale_trust_err = reopened
        .with_identity_operation_admission(
            AGENT_B_TOKEN,
            &actor("agent-b", "service", "inst-b"),
            "bind-b",
            &sha_hex('f'),
            &reuse_req,
            at,
            None,
            Some(1),
            None,
            |_| {
                sink_hits.fetch_add(1, Ordering::SeqCst);
            },
        )
        .unwrap_err();
    assert_eq!(stale_trust_err.code(), "agent-identity-authority-unavailable");
    assert_eq!(sink_hits.load(Ordering::SeqCst), 6);
    reopened.close().expect("close reopened store");
}

#[test]
fn h05_r4_02_concurrent_grant_and_instance_revocation_blocks_b_while_c_succeeds() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = setup_trust_root(dir.path());
    let sc = scope("work-r4-02");
    let (snapshot, roots) = build_bc_snapshot(&sc, 1);
    let at = go_time("2026-12-28T10:15:00Z");

    store
        .apply_identity_authority(ADMIN_TOKEN, &snapshot, &sc, &roots, Some(1), Some(0))
        .expect("apply initial authority");
    store.close().expect("close setup store");

    let root_path = dir.path().to_path_buf();
    let (entered_tx, entered_rx) = mpsc::channel::<()>();
    let sink_c_completed = Arc::new(AtomicUsize::new(0));
    let revoke_finished_while_c_in_sink = Arc::new(AtomicUsize::new(0));

    // Thread C holds shared `reserve_trust(false)` across its `agent.create` sink.
    let c_root = root_path.clone();
    let c_sc = sc.clone();
    let c_done = Arc::clone(&sink_c_completed);
    let c_rev_flag = Arc::clone(&revoke_finished_while_c_in_sink);
    let handle_c = thread::spawn(move || {
        let store_c = RootStore::open(&c_root, false).expect("open readonly RootStore C");
        let req_c = Request {
            schema: 1,
            event_id: "ev-c-concurrent".to_owned(),
            scope: c_sc,
            grant_id: "grant-c".to_owned(),
            operation: "agent.create".to_owned(),
            resource: "role/worker-c".to_owned(),
            content_digest: sha_hex('c'),
        };
        store_c
            .with_identity_operation_admission(
                AGENT_C_TOKEN,
                &actor("agent-c", "service", "inst-c"),
                "bind-c",
                &sha_hex('c'),
                &req_c,
                at,
                Some(1),
                Some(1),
                None,
                |adm| {
                    assert_eq!(adm.operation(), "agent.create");
                    let _ = entered_tx.send(());
                    // Hold shared lock briefly while exclusive revoker waits on flock.
                    thread::sleep(std::time::Duration::from_millis(80));
                    // Exclusive revoker MUST NOT have completed while shared lock is held.
                    assert_eq!(c_rev_flag.load(Ordering::SeqCst), 0);
                    c_done.fetch_add(1, Ordering::SeqCst);
                },
            )
            .expect("independent authorized task C succeeds");
        store_c.close().expect("close store C");
    });

    // Main thread waits until C is inside `sink` (fails immediately if thread C panics).
    entered_rx
        .recv()
        .expect("thread C must enter sink before revocation starts");
    let revoker = RootStore::open(&root_path, true).expect("open revoker store");
    let rev_grant_receipt = revoker
        .revoke_identity_grant(ADMIN_TOKEN, "grant-b", at, Some(1))
        .expect("revoke grant-b");
    revoke_finished_while_c_in_sink.fetch_add(1, Ordering::SeqCst);
    assert_eq!(rev_grant_receipt.snapshot_revision, 2);

    let rev_inst_receipt = revoker
        .revoke_identity_instance(ADMIN_TOKEN, "inst-b2", at, Some(2))
        .expect("revoke inst-b2");
    assert_eq!(rev_inst_receipt.snapshot_revision, 3);

    handle_c.join().expect("thread C joined cleanly");
    assert_eq!(sink_c_completed.load(Ordering::SeqCst), 1);

    // Repeating revocation refuses cleanly without silent no-op.
    let dup_err = revoker
        .revoke_identity_grant(ADMIN_TOKEN, "grant-b", at, Some(3))
        .unwrap_err();
    assert_eq!(dup_err.code(), "identity-commit-grant-already-revoked");

    // B is now blocked across agent.create, tool.invoke, and memory.read with 0 sink hits.
    let b_hits = AtomicUsize::new(0);
    for (ev, op, res) in [
        ("ev-b-after-1", "agent.create", "role/worker-b"),
        ("ev-b-after-2", "tool.invoke", "tool/write-b"),
        ("ev-b-after-3", "memory.read", "memory/b-doc"),
    ] {
        let req_b = Request {
            schema: 1,
            event_id: ev.to_owned(),
            scope: sc.clone(),
            grant_id: "grant-b".to_owned(),
            operation: op.to_owned(),
            resource: res.to_owned(),
            content_digest: sha_hex('b'),
        };
        let err = revoker
            .with_identity_operation_admission(
                AGENT_B_TOKEN,
                &actor("agent-b", "service", "inst-b"),
                "bind-b",
                &sha_hex('b'),
                &req_b,
                at,
                Some(1),
                Some(3),
                None,
                |_| {
                    b_hits.fetch_add(1, Ordering::SeqCst);
                },
            )
            .unwrap_err();
        assert_eq!(err.code(), "agent-identity-grant-inactive");
    }

    // B2 (revoked runtime instance) is blocked on tool.invoke with 0 sink hits.
    let req_b2 = Request {
        schema: 1,
        event_id: "ev-b2-after".to_owned(),
        scope: sc.clone(),
        grant_id: "grant-b2".to_owned(),
        operation: "tool.invoke".to_owned(),
        resource: "tool/write-b2".to_owned(),
        content_digest: sha_hex('b'),
    };
    let err_b2 = revoker
        .with_identity_operation_admission(
            AGENT_B_TOKEN,
            &actor("agent-b", "service", "inst-b2"),
            "bind-b2",
            &sha_hex('b'),
            &req_b2,
            at,
            Some(1),
            Some(3),
            None,
            |_| {
                b_hits.fetch_add(1, Ordering::SeqCst);
            },
        )
        .unwrap_err();
    assert_eq!(err_b2.code(), "agent-identity-binding-mismatch");
    assert_eq!(b_hits.load(Ordering::SeqCst), 0);

    // Independent task C continues to succeed at snapshot revision 3 across tool.invoke & memory.transmit!
    let c_after_hits = AtomicUsize::new(0);
    for (ev, op, res) in [
        ("ev-c-after-1", "tool.invoke", "tool/write-c"),
        ("ev-c-after-2", "memory.transmit", "memory/c-doc"),
    ] {
        let req_c = Request {
            schema: 1,
            event_id: ev.to_owned(),
            scope: sc.clone(),
            grant_id: "grant-c".to_owned(),
            operation: op.to_owned(),
            resource: res.to_owned(),
            content_digest: sha_hex('c'),
        };
        revoker
            .with_identity_operation_admission(
                AGENT_C_TOKEN,
                &actor("agent-c", "service", "inst-c"),
                "bind-c",
                &sha_hex('c'),
                &req_c,
                at,
                Some(1),
                Some(3),
                None,
                |adm| {
                    assert_eq!(adm.snapshot_revision(), 3);
                    c_after_hits.fetch_add(1, Ordering::SeqCst);
                },
            )
            .expect("C continues while B stays blocked");
    }
    assert_eq!(c_after_hits.load(Ordering::SeqCst), 2);
    revoker.close().expect("close revoker");
}

#[test]
fn h05_r4_04_tampered_snapshot_stale_trust_invalid_initial_and_effect_execute_refused() {
    let dir = tempfile::tempdir().expect("tempdir");
    setup_trust_root(dir.path());
    let store = RootStore::open(dir.path(), true).expect("open store");
    let at = t("2026-10-17T00:05:00Z");
    let sc = scope();
    let root_p = principal("admin", "human");

    // 1. Initial apply with invalid grant record (not_before >= expires_at) MUST refuse
    //    and leave zero persisted identity files on disk.
    let mut bad_snap = initial_snapshot();
    bad_snap.grants.get_mut("grant-b").unwrap().expires_at =
        bad_snap.grants["grant-b"].not_before;
    let err_bad = store
        .apply_identity_authority(
            ADMIN_TOKEN,
            &bad_snap,
            &sc,
            std::slice::from_ref(&root_p),
            Some(1),
            Some(0),
        )
        .unwrap_err();
    assert_eq!(err_bad.code(), "agent-identity-transition-invalid");
    assert!(!dir.path().join(".swarm/agent-identity-snapshot.json").exists());
    assert!(!dir.path().join(".swarm/agent-identity-authority.json").exists());

    // 2. Valid initial apply succeeds.
    let snap1 = initial_snapshot();
    store
        .apply_identity_authority(
            ADMIN_TOKEN,
            &snap1,
            &sc,
            std::slice::from_ref(&root_p),
            Some(1),
            Some(0),
        )
        .expect("valid initial apply");

    // 3. effect.execute MUST be refused on with_identity_operation_admission (routed via TrustLoopbackEffectBridge).
    let req_effect = Request {
        schema: 1,
        event_id: "ev-effect-denied".to_owned(),
        scope: sc.clone(),
        grant_id: "grant-b".to_owned(),
        operation: "effect.execute".to_owned(),
        resource: "http://127.0.0.1:8080/pay".to_owned(),
        content_digest: sha_hex('e'),
    };
    let err_effect = store
        .with_identity_operation_admission(
            AGENT_B_TOKEN,
            &actor("agent-b", "service", "inst-b"),
            "bind-b",
            &sha_hex('b'),
            &req_effect,
            at,
            Some(1),
            Some(1),
            None,
            |_| unreachable!("effect.execute sink must not run"),
        )
        .unwrap_err();
    assert_eq!(err_effect.code(), "identity-commit-operation-unsupported");

    // 4. Tamper on-disk agent-identity-snapshot.json: revoke_identity_grant,
    //    revoke_identity_instance, apply_identity_authority, and admission MUST all
    //    refuse `agent-identity-snapshot-changed` with ZERO file mutation (no laundering!).
    let snap_path = dir.path().join(".swarm/agent-identity-snapshot.json");
    let auth_path = dir.path().join(".swarm/agent-identity-authority.json");
    let orig_snap = std::fs::read(&snap_path).expect("read original snap");
    let orig_auth = std::fs::read(&auth_path).expect("read original auth");
    let mut tampered: Value = serde_json::from_slice(&orig_snap).expect("parse snap");
    tampered["revision"] = json!(9);
    let tampered_bytes = serde_json::to_vec_pretty(&tampered).expect("encode tampered");
    std::fs::write(&snap_path, &tampered_bytes).expect("write tampered snap");

    assert_eq!(
        store
            .revoke_identity_grant(ADMIN_TOKEN, "grant-b", at, Some(9))
            .unwrap_err()
            .code(),
        "agent-identity-snapshot-changed"
    );
    assert_eq!(
        store
            .revoke_identity_instance(ADMIN_TOKEN, "inst-b2", at, Some(9))
            .unwrap_err()
            .code(),
        "agent-identity-snapshot-changed"
    );
    let mut snap2 = snap1.clone();
    snap2.revision = 2;
    assert_eq!(
        store
            .apply_identity_authority(
                ADMIN_TOKEN,
                &snap2,
                &sc,
                std::slice::from_ref(&root_p),
                Some(1),
                None,
            )
            .unwrap_err()
            .code(),
        "agent-identity-snapshot-changed"
    );
    // Admission also reports agent-identity-snapshot-changed (not SnapshotRevisionMismatch).
    let req_b = Request {
        schema: 1,
        event_id: "ev-tampered-rev".to_owned(),
        scope: sc.clone(),
        grant_id: "grant-b".to_owned(),
        operation: "tool.invoke".to_owned(),
        resource: "tool/write-b".to_owned(),
        content_digest: sha_hex('b'),
    };
    assert_eq!(
        store
            .with_identity_operation_admission(
                AGENT_B_TOKEN,
                &actor("agent-b", "service", "inst-b"),
                "bind-b",
                &sha_hex('b'),
                &req_b,
                at,
                Some(1),
                Some(1),
                None,
                |_| unreachable!("tampered snapshot must not admit"),
            )
            .unwrap_err()
            .code(),
        "agent-identity-snapshot-changed"
    );
    assert_eq!(std::fs::read(&snap_path).unwrap(), tampered_bytes);
    assert_eq!(std::fs::read(&auth_path).unwrap(), orig_auth);

    // 5. Restore untampered snapshot, bump Trust revision to 2 via config-apply:
    //    revoke_identity_grant MUST refuse `agent-identity-authority-unavailable`
    //    rather than silently re-stamping authority.trust_revision = 2.
    std::fs::write(&snap_path, &orig_snap).expect("restore snap");
    let bump_cfg = json!({
        "schema_version": 1,
        "event_id": "bump-trust-rev-2",
        "expected_revision": 1,
        "reason": "Bump trust revision to invalidate stale identity authority before revoke",
        "policy": {
            "mandate_ttl_seconds": 3600,
            "unknown_reconcile_seconds": 0,
            "evidence_retention_days": 365,
            "require_separation": true
        },
        "delegation": {"max_depth": 1},
        "identities": [
            {"subject": "admin", "token": ADMIN_TOKEN, "integrity": 3, "roles": ["admin"]},
            {"subject": "agent-b", "token": AGENT_B_TOKEN, "integrity": 1, "roles": ["requester"]},
            {"subject": "agent-c", "token": AGENT_C_TOKEN, "integrity": 1, "roles": ["requester"]}
        ]
    });
    store
        .trust("config-apply", &serde_json::to_vec(&bump_cfg).unwrap(), ADMIN_TOKEN)
        .expect("bump trust revision");
    assert_eq!(
        store
            .revoke_identity_grant(ADMIN_TOKEN, "grant-b", at, Some(1))
            .unwrap_err()
            .code(),
        "agent-identity-authority-unavailable"
    );
    assert_eq!(std::fs::read(&snap_path).unwrap(), orig_snap);
    assert_eq!(std::fs::read(&auth_path).unwrap(), orig_auth);
    store.close().expect("close store");
}
