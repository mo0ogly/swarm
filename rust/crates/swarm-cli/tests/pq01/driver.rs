//! PQ01 isolated C01/C11. No provider, payment, live identity or production key.
//! The parent intent and receiver are test oracles. Only the exact enrollment
//! and Root mandate action use product consumers. Every failed assertion aborts.
use super::{command, fixture, root_in, scope, state};
use ed25519_dalek::SigningKey;
use rusqlite::Connection;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};
use swarm_engine::{RootStore, TrustEnrollmentCallError};
use swarm_enrollment_authority::{
    self as authority, authenticated_control::Context as UseContext, authenticated_startup,
    trust_action::Operation,
};
use swarm_enrollment_state::{sign_change, Context, Head, Journal};

/// Resolve a repository-owned test helper without taking executable input from S0.
fn helper(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .canonicalize()
        .unwrap()
        .join(name)
}

/// Capture or restore a closed fixture only. Require exact successful inventory
/// checks by the existing snapshot tool, which explicitly transfers no authority.
fn snapshot(args: &[&str]) {
    let output = Command::new("python3")
        .arg("-B")
        .arg(helper("tools/rust-migration/cutover_snapshot.py"))
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["execution_authority_transferred"], false);
}

/// Restore to a new directory and check the archive against the pre-restore pin.
fn restore(archive: &Path, pin: &[u8], dest: &Path) {
    assert_eq!(fs::read(archive.join("manifest.json")).unwrap(), pin);
    snapshot(&[
        "restore",
        "--snapshot",
        archive.to_str().unwrap(),
        "--destination",
        dest.to_str().unwrap(),
    ]);
    assert_eq!(fs::read(archive.join("manifest.json")).unwrap(), pin);
}

/// Compare native chain verification to a separate, filesystem-write-denied
/// observer of the cold journal. Test process separation is not an OS admin audit.
fn observe(j: &Journal, path: &Path, expected: &Head, active: &[&str]) {
    let (head, ids) = j.snapshot(&Context::new()).unwrap();
    assert_eq!(&head, expected);
    assert_eq!(ids, active);
    let output = Command::new("setpriv").args([
        "--no-new-privs", "--landlock-access",
        "fs:write-file,truncate,remove-file,remove-dir,make-dir,make-reg,make-sym,make-fifo,make-sock,make-char,make-block,refer",
        "python3", "-I", "-B",
    ])
        .arg(helper("tests/pq01_observe.py")).arg(path).output().unwrap();
    assert!(
        output.status.success(),
        "observer: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let observed: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        observed,
        json!({"sequence":expected.sequence,"digest":expected.digest,"write_denied":true})
    );
    println!("PQ01_OA {observed}");
}

/// One inert receiver keyed by stable intent and exact terms. A lost response
/// can be reconciled by reopening; changed terms cannot reuse the same receipt.
fn receiver(path: &Path, intent: &str, terms: &[u8], deliver: bool) -> Option<(i64, String)> {
    let db = Connection::open(path).unwrap();
    db.execute_batch("CREATE TABLE IF NOT EXISTS effects(id INTEGER PRIMARY KEY, intent TEXT UNIQUE NOT NULL, terms BLOB NOT NULL)").unwrap();
    if deliver {
        db.execute(
            "INSERT INTO effects(intent,terms) VALUES(?1,?2) ON CONFLICT(intent) DO NOTHING",
            rusqlite::params![intent, terms],
        )
        .unwrap();
    }
    let count: i64 = db
        .query_row("SELECT count(*) FROM effects", [], |r| r.get(0))
        .unwrap();
    let result = if count == 0 {
        None
    } else {
        assert_eq!(count, 1);
        let id: i64 = db
            .query_row(
                "SELECT id FROM effects WHERE intent=?1 AND terms=?2",
                rusqlite::params![intent, terms],
                |r| r.get(0),
            )
            .unwrap();
        Some((id, format!("{:x}", Sha256::digest(terms))))
    };
    db.close().unwrap();
    result
}

/// Freeze one signed fixture intent before S0. Only its exact subject, scope
/// and bytes may be rebound. No permission is inferred from restored data.
fn intent(work: &str, root: &Path, raw: &[u8]) -> Vec<u8> {
    serde_json::to_vec(&json!({"subject":"operator","action":"mandate-create","scope":scope(root,work),"terms":format!("{:x}",Sha256::digest(raw))})).unwrap()
}

/// Exercise fresh binding, real revocation, stale-root recovery and one
/// synthetic effect. Assertions preserve all failed scratch roots for review.
#[test]
#[ignore = "requires explicit PQ01 fixture storage and Linux Landlock"]
fn restored_authority_and_single_effect() {
    std::env::var_os("SWARM_PROTECTED_FIXTURE_AREA").expect("explicit PQ01 area required");
    let area = fixture::area();
    assert!(
        area.read_dir().unwrap().next().is_none(),
        "fresh area required"
    );
    let scratch = tempfile::Builder::new()
        .prefix("pq01-")
        .tempdir_in(&area)
        .unwrap()
        .keep();
    fs::set_permissions(
        &scratch,
        std::os::unix::fs::PermissionsExt::from_mode(0o700),
    )
    .unwrap();
    println!("PQ01_SCRATCH {}", scratch.display());
    let (original, root, work) = root_in(&scratch);
    let original = original.keep();
    let raw = command();
    let op = Operation::MandateCreate;
    let initial = root.trust_enrollment_request(op, &raw).unwrap();
    let old = initial.request().root_digest().to_owned();
    initial.close().unwrap();
    root.close().unwrap();
    let terms = intent(&work, &original, &raw);
    let ctx = Context::new();
    let parent_key = SigningKey::from_bytes(&[19; 32]);
    let parent_path = scratch.join("parent.sqlite");
    let parent = Journal::open(
        &ctx,
        &parent_path,
        &parent_key.verifying_key().to_bytes(),
        [23; 32],
    )
    .unwrap();
    let change = |base: &Head, kind: &str, id: &str, body: &[u8]| {
        parent
            .apply(
                &ctx,
                base,
                &sign_change(&parent_key, [23; 32], base, kind, id, body).unwrap(),
            )
            .unwrap()
    };
    let p1 = change(&Head::default(), "enroll", "parent", &terms);
    observe(&parent, &parent_path, &p1, &["parent"]);
    let archive = scratch.join("s0");
    snapshot(&[
        "capture",
        "--fixture-root",
        original.to_str().unwrap(),
        "--output",
        archive.to_str().unwrap(),
    ]);
    let pin = fs::read(archive.join("manifest.json")).unwrap();
    let manifest: Value = serde_json::from_slice(&pin).unwrap();
    assert!(manifest["entries"][".swarm/state.db"].is_object());
    let restored = scratch.join("valid");
    let effects = scratch.join("receiver.sqlite");
    assert_eq!(receiver(&effects, &work, &terms, false), None);
    restore(&archive, &pin, &restored);
    observe(&parent, &parent_path, &p1, &["parent"]);
    let bound = intent(&work, &restored, &raw);
    parent
        .with_active(&ctx, &p1, "parent", |record| {
            assert_eq!(record.body, bound);
            Ok(())
        })
        .unwrap();
    let root = RootStore::open(&restored, true).unwrap();
    let request = root.trust_enrollment_request(op, &raw).unwrap();
    assert_ne!(old, request.request().root_digest());
    let mut f = fixture::Fixture::build_for_trust_in(
        request.request().permission(),
        scope(&restored, &work),
        1,
        &scratch,
    );
    f.retain_directory();
    let business = PathBuf::from(&f.doc.control.journal_path);
    for excluded in [&parent_path, &effects, &business, &f.path] {
        assert!(
            excluded.starts_with(&scratch)
                && !excluded.starts_with(&original)
                && !excluded.starts_with(&restored)
        );
    }
    println!("PQ01_S0 {:x} fresh_binding=true", Sha256::digest(&pin));
    observe(
        &f.business,
        &business,
        &f.doc.control.authority_head,
        &["business-grant"],
    );
    let (auth, h1) = authenticated_startup::open(&ctx, f.path.to_str().unwrap(), &f.pin).unwrap();
    assert_eq!(h1, f.doc.control.authority_head);
    let password = b"STARTUP_FIXTURE_PASSWORD";
    let use_ctx = UseContext::new();
    let mut grant = f
        .business
        .with_active(&ctx, &h1, "business-grant", |r| {
            Ok(authority::decode(&r.body).unwrap())
        })
        .unwrap();
    let positive = root
        .call_trust_as_enrolled(&request, &auth, &use_ctx, &h1, password, &raw)
        .unwrap();
    assert_eq!(positive.publication, Some("recorded"));
    let before = state(&restored);
    let stored: Value = serde_json::from_slice(&before).unwrap();
    assert_eq!(
        stored["evidence"].as_array().unwrap().last().unwrap()["identity_context"]["principal_id"],
        "operator"
    );
    println!("PQ01_VALID recorded");
    let key = SigningKey::from_bytes(&[7; 32]);
    let p2 = change(&p1, "revoke", "parent", &[]);
    let revoke = sign_change(&key, [11; 32], &h1, "revoke", "business-grant", &[]).unwrap();
    let h2 = f.business.apply(&ctx, &h1, &revoke).unwrap();
    let denied = scratch.join("withdrawn");
    restore(&archive, &pin, &denied);
    observe(&parent, &parent_path, &p2, &[]);
    assert!(matches!(
        parent.with_active::<()>(&ctx, &p2, "parent", |_| panic!("withdrawn parent")),
        Err(swarm_enrollment_state::Error::Revoked)
    ));
    let next = RootStore::open(&denied, true).unwrap();
    let fresh = next.trust_enrollment_request(op, &raw).unwrap();
    assert_ne!(
        fresh.request().root_digest(),
        request.request().root_digest()
    );
    let untouched = state(&denied);
    for (store, attempt) in [(&root, &request), (&next, &fresh)] {
        match store.call_trust_as_enrolled(attempt, &auth, &use_ctx, &h2, password, &raw) {
            Err(TrustEnrollmentCallError::Authority(used)) => {
                assert!(matches!(
                    used.authority,
                    Err(authority::control::Error::Authority(
                        swarm_enrollment_state::Error::Revoked
                    ))
                ));
                assert!(used.action.is_none());
            }
            _ => panic!("expected specific native withdrawal"),
        }
    }
    assert_eq!(state(&restored), before);
    assert_eq!(state(&denied), untouched);
    assert_eq!(receiver(&effects, &work, &terms, false), None);
    println!("PQ01_REVOKED exact_and_fresh no_action");
    auth.close().unwrap();
    observe(&f.business, &business, &h2, &[]);
    request.close().unwrap();
    root.close().unwrap();
    // Test operator decision, separate from restore. Append to both histories;
    // never mutate a previous enrollment, adopt a restored head or extend time.
    assert_eq!(intent(&work, &denied, &raw), terms);
    let p3 = change(&p2, "enroll", "successor", &terms);
    parent
        .with_active(&ctx, &p3, "successor", |record| {
            assert_eq!(record.body, terms);
            Ok(())
        })
        .unwrap();
    grant.enrollment_id = "successor-grant".into();
    grant.generation = h2.sequence + 1;
    grant.permissions = vec![fresh.request().permission()];
    let signed = authority::sign_enrollment(&key, [11; 32], &h2, &grant).unwrap();
    let h3 = f.business.apply(&ctx, &h2, &signed).unwrap();
    f.doc.control.authority_head = h3.clone();
    f.doc.control.enrollment_id = grant.enrollment_id.clone();
    f.doc.control.generation = grant.generation;
    f.save();
    observe(&f.business, &business, &h3, &["successor-grant"]);
    let (renewed, head) =
        authenticated_startup::open(&ctx, f.path.to_str().unwrap(), &f.pin).unwrap();
    assert_eq!(head, h3);
    observe(&parent, &parent_path, &p3, &["successor"]);
    let apply = || {
        next.call_trust_as_enrolled(&fresh, &renewed, &use_ctx, &head, password, &raw)
            .unwrap()
    };
    assert_eq!(apply().publication, Some("recorded"));
    let committed = state(&denied);
    drop(receiver(&effects, &work, &terms, true));
    let receipt = receiver(&effects, &work, &terms, false).expect("lost reply must reconcile");
    assert_eq!(apply().publication, Some("replayed"));
    assert_eq!(state(&denied), committed);
    assert_eq!(
        receiver(&effects, &work, &terms, true),
        Some(receipt.clone())
    );
    let p4 = change(&p3, "revoke", "successor", &[]);
    let signed = sign_change(&key, [11; 32], &h3, "revoke", "successor-grant", &[]).unwrap();
    let h4 = f.business.apply(&ctx, &h3, &signed).unwrap();
    observe(&parent, &parent_path, &p4, &[]);
    let refused = next.call_trust_as_enrolled(&fresh, &renewed, &use_ctx, &h4, password, &raw);
    assert!(
        matches!(refused,Err(TrustEnrollmentCallError::Authority(ref u)) if u.action.is_none() && matches!(u.authority,Err(authority::control::Error::Authority(swarm_enrollment_state::Error::Revoked))))
    );
    assert_eq!(state(&denied), committed);
    println!("PQ01_POST_REVOKE no_action");
    assert_eq!(
        receiver(&effects, &work, &terms, false),
        Some(receipt.clone())
    );
    fresh.close().unwrap();
    next.close().unwrap();
    renewed.close().unwrap();
    observe(&f.business, &business, &h4, &[]);
    f.close();
    parent.close().unwrap();
    println!(
        "PQ01_RECOVERED native_replayed fixture_effects=1 receipt={} digest={}",
        receipt.0, receipt.1
    );
}

/// Keep both exact grants in one business record. Only the external parent
/// changes. Observe the inert receiver read-only across another cold restore.
/// The test leaves synthetic evidence on the admitted volume on any failure.
#[test]
#[ignore = "explicit PQ01 isolated storage only"]
fn parent_only() {
    use authority::control::{parent::Parent, Error as Denial};
    use std::sync::Arc;
    use swarm_enrollment_state::Error as State;
    let area = PathBuf::from(std::env::var_os("SWARM_PROTECTED_FIXTURE_AREA").unwrap());
    assert!(area.is_absolute() && area.read_dir().unwrap().next().is_none());
    let scratch = tempfile::Builder::new()
        .prefix("parent-")
        .tempdir_in(&area)
        .unwrap()
        .keep();
    fs::set_permissions(
        &scratch,
        std::os::unix::fs::PermissionsExt::from_mode(0o700),
    )
    .unwrap();
    let (original, source, work) = root_in(&scratch);
    let original = original.keep();
    let raw = command();
    let op = Operation::MandateCreate;
    let initial = source.trust_enrollment_request(op, &raw).unwrap();
    let principal = swarm_identity_contract::Principal {
        id: "operator".into(),
        kind: "human".into(),
        issuer: "https://fixture.invalid".into(),
        subject: "stable-person".into(),
    };
    let plan = scope(&original, &work);
    let terms = Parent::intent(initial.request(), &principal, &plan, &"0b".repeat(32), 1).unwrap();
    initial.close().unwrap();
    source.close().unwrap();
    let ctx = Context::new();
    let key = SigningKey::from_bytes(&[19; 32]);
    let pin = key.verifying_key().to_bytes();
    let path = scratch.join("parent.sqlite");
    let writer = Journal::open(&ctx, &path, &pin, [23; 32]).unwrap();
    let genesis = Head::default();
    let p1 = writer
        .apply(
            &ctx,
            &genesis,
            &sign_change(&key, [23; 32], &genesis, "enroll", "parent", &terms).unwrap(),
        )
        .unwrap();
    observe(&writer, &path, &p1, &["parent"]);
    let parent = Arc::new(Parent::open(&ctx, &path, pin, [23; 32], "parent", 1).unwrap());
    let archive = scratch.join("s0");
    snapshot(&[
        "capture",
        "--fixture-root",
        original.to_str().unwrap(),
        "--output",
        archive.to_str().unwrap(),
    ]);
    let manifest = fs::read(archive.join("manifest.json")).unwrap();
    let valid = scratch.join("valid");
    let denied = scratch.join("denied");
    restore(&archive, &manifest, &valid);
    restore(&archive, &manifest, &denied);
    assert_eq!(scope(&valid, &work), plan);
    assert_eq!(scope(&denied, &work), plan);
    let a = RootStore::open(&valid, true).unwrap();
    let b = RootStore::open(&denied, true).unwrap();
    let ra = a.trust_enrollment_request(op, &raw).unwrap();
    let rb = b.trust_enrollment_request(op, &raw).unwrap();
    assert_ne!(ra.request().root_digest(), rb.request().root_digest());
    let rights = vec![
        parent.permission(ra.request()),
        parent.permission(rb.request()),
    ];
    let mut f = fixture::Fixture::build_for_trust_actions(rights.clone(), plan.clone(), 1);
    f.retain_directory();
    let password = b"STARTUP_FIXTURE_PASSWORD";
    let p = f.path.to_str().unwrap();
    let (auth, h) =
        authenticated_startup::open_with_parent(&ctx, p, &f.pin, parent.clone()).unwrap();
    let live = UseContext::new().with_parent_head(p1.clone());
    let untouched = state(&denied);
    let effects = scratch.join("receiver.sqlite");
    assert_eq!(receiver(&effects, &work, &terms, false), None);
    let check = auth
        .with_trust_action(&live, &h, password, rb.request(), |id| {
            Ok::<_, ()>(id.principal().clone())
        })
        .unwrap();
    check.authority.unwrap();
    assert_eq!(check.action.unwrap().unwrap(), principal);
    let yes = a
        .call_trust_as_enrolled(&ra, &auth, &live, &h, password, &raw)
        .unwrap();
    assert_eq!(yes.publication, Some("recorded"));
    let committed = state(&valid);
    let result: Value = serde_json::from_slice(&committed).unwrap();
    assert_eq!(
        result["evidence"].as_array().unwrap().last().unwrap()["identity_context"]["principal_id"],
        "operator"
    );
    assert_ne!(committed, untouched);
    assert_eq!(state(&denied), untouched);
    println!("PARENT_VALID recorded both_permissions_active");
    // A competing connection can reserve before and after the callback,
    // but not while Trust is publishing. Never wait on the writer we hold.
    let probe =
        Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE).unwrap();
    probe.busy_timeout(std::time::Duration::ZERO).unwrap();
    probe.execute_batch("BEGIN IMMEDIATE; ROLLBACK").unwrap();
    let ending = UseContext::new().with_parent_head(p1.clone());
    let late = auth.with_trust_action(&ending, &h, password, ra.request(), |id| {
        let blocked = probe.execute_batch("BEGIN IMMEDIATE").unwrap_err();
        assert_eq!(
            blocked.sqlite_error_code(),
            Some(rusqlite::ErrorCode::DatabaseBusy)
        );
        let reply = a.trust_as_enrolled(&ra, id, &raw);
        ending.cancel();
        reply
    });
    let failure = match late {
        Err(e) => TrustEnrollmentCallError::Personal(e),
        Ok(_) => panic!("late cancellation was lost"),
    };
    assert_eq!(failure.publication(), Some("replayed"));
    assert_eq!(failure.known_reply().unwrap().publication, Some("replayed"));
    assert!(matches!(failure,TrustEnrollmentCallError::Personal(
        authority::personal::coordinator::UseError::AfterUse{outcome:Ok(ref u),..}
    ) if matches!(u.authority,Err(Denial::Parent{cause:State::Canceled,inner:Some(_)}))));
    probe.execute_batch("BEGIN IMMEDIATE; ROLLBACK").unwrap();
    probe.close().unwrap();
    assert_eq!(state(&valid), committed);
    println!("PARENT_HELD competing_writer_refused late_replay_retained");
    let receipt = receiver(&effects, &work, &terms, true).unwrap();
    let inspect = || {
        let db = Connection::open_with_flags(&effects, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap();
        let n: i64 = db
            .query_row("SELECT count(*) FROM effects", [], |row| row.get(0))
            .unwrap();
        assert_eq!(n, 1);
        let id: i64 = db
            .query_row(
                "SELECT id FROM effects WHERE intent=?1 AND terms=?2",
                rusqlite::params![work, terms],
                |row| row.get(0),
            )
            .unwrap();
        db.close().unwrap();
        assert_eq!((id, format!("{:x}", Sha256::digest(&terms))), receipt);
    };
    inspect();
    assert!(
        matches!(b.call_trust_as_enrolled(&rb,&auth,&UseContext::new(),&h,password,&raw),
        Err(TrustEnrollmentCallError::Authority(ref u)) if u.action.is_none() && matches!(u.authority,Err(Denial::Binding)))
    );
    let revoke = sign_change(&key, [23; 32], &p1, "revoke", "parent", &[]).unwrap();
    let p2 = writer.apply(&ctx, &p1, &revoke).unwrap();
    let withdrawn = UseContext::new().with_parent_head(p2.clone());
    assert!(
        matches!(b.call_trust_as_enrolled(&rb,&auth,&live,&h,password,&raw),
        Err(TrustEnrollmentCallError::Authority(ref u)) if u.action.is_none() && matches!(u.authority,Err(Denial::Parent{cause:State::Head,inner:None})))
    );
    for (root, request) in [(&a, &ra), (&b, &rb)] {
        let refused = root.call_trust_as_enrolled(request, &auth, &withdrawn, &h, password, &raw);
        assert!(
            matches!(refused,Err(TrustEnrollmentCallError::Authority(ref u)) if u.action.is_none() && matches!(u.authority,Err(Denial::Parent{cause:State::Revoked,inner:None})))
        );
    }
    assert_eq!(state(&valid), committed);
    assert_eq!(state(&denied), untouched);
    inspect();
    println!("PARENT_ONLY revoked fresh_and_replay no_action stale_and_missing_denied");
    auth.close().unwrap();
    let (direct, head) = authenticated_startup::open(&ctx, p, &f.pin).unwrap();
    assert_eq!(head, h);
    assert!(
        matches!(b.call_trust_as_enrolled(&rb,&direct,&UseContext::new(),&head,password,&raw),
        Err(TrustEnrollmentCallError::Authority(ref u)) if u.action.is_none() && matches!(u.authority,Err(Denial::Permission)))
    );
    direct.close().unwrap();
    f.business
        .with_active(&ctx, &h, "business-grant", |r| {
            let doc = authority::decode(&r.body).unwrap();
            assert!(rights.iter().all(|p| doc.permissions.contains(p)));
            Ok(())
        })
        .unwrap();
    assert_eq!(state(&denied), untouched);
    ra.close().unwrap();
    rb.close().unwrap();
    a.close().unwrap();
    b.close().unwrap();
    parent.close().unwrap();
    let recovery = scratch.join("recovery");
    restore(&archive, &manifest, &recovery);
    assert_eq!(state(&recovery), untouched);
    assert_eq!(scope(&recovery, &work), plan);
    observe(&writer, &path, &p2, &[]);
    observe(
        &f.business,
        Path::new(&f.doc.control.journal_path),
        &h,
        &["business-grant"],
    );
    inspect();
    writer.close().unwrap();
    f.close();
    println!(
        "PARENT_RESTORED business_active receipt={} digest={} effects=1 no_redelivery",
        receipt.0, receipt.1
    );
}
mod transport;
