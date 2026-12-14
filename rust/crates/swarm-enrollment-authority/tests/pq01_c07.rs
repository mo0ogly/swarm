//! Explicit synthetic C07. An independent signed legacy grant journal gates
//! v2 proposals. No production service, payment or operational keys.
#![cfg(target_os = "linux")]
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
use ed25519_dalek::SigningKey;
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};
use swarm_enrollment_authority::{
    authenticated_startup::{
        self,
        hybrid::{grant_body, open, Change},
    },
    protected_signer,
};
use swarm_enrollment_config::AuthorityPin;
use swarm_enrollment_state::{
    current::{self, verify_change, Authority},
    sign_change, BoundJournal, Context, Error, Head, Journal,
};
use swarm_hybrid_signature::{SigningKey as Pair, ED25519_SIGNATURE_BYTES};

/// Create private synthetic sources with independent expected public bytes.
/// Existing paths or storage failures abort. No generated real credentials.
fn pair(dir: &Path, name: &str, a: u8, b: u8) -> (PathBuf, PathBuf, Authority) {
    let ed = dir.join(format!("{name}.ed"));
    let ml = dir.join(format!("{name}.ml"));
    for (p, v) in [(&ed, a), (&ml, b)] {
        use std::{io::Write, os::unix::fs::OpenOptionsExt};
        let mut file = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(p)
            .unwrap();
        file.write_all(&[v; 32]).unwrap();
        file.sync_all().unwrap();
    }
    let pin = AuthorityPin::parse(
        &B64.encode(
            Pair::from_seeds(&[a; 32], &[b; 32])
                .verifying_key()
                .to_bytes(),
        ),
    )
    .unwrap();
    (ed, ml, Authority::new(&pin).unwrap())
}

/// Change each half alone without changing canonical field order. Require
/// cryptographic failure rather than a parser rejection on both frames.
fn halves(raw: &[u8], authority: &Authority, project: [u8; 32], base: &current::Head) {
    verify_change(raw, authority, project, base).unwrap();
    let text = std::str::from_utf8(raw).unwrap();
    let value: serde_json::Value = serde_json::from_slice(raw).unwrap();
    let sig = value["signature"].as_str().unwrap();
    for index in [0, ED25519_SIGNATURE_BYTES] {
        let mut bytes = B64.decode(sig).unwrap();
        bytes[index] ^= 1;
        let changed = text.replacen(sig, &B64.encode(bytes), 1);
        assert!(matches!(
            verify_change(changed.as_bytes(), authority, project, base),
            Err(current::Error::Crypto(_))
        ));
    }
}

/// Terminate a separate preparer before publication. Recover its exact batch
/// from disk, compare with the issuer's prediction, then exercise retained
/// old/new startup snapshots at each head. All failures retain private evidence.
#[test]
#[ignore = "explicit C07 isolated storage only"]
fn rotation() {
    let dir = PathBuf::from(std::env::var_os("SWARM_PROTECTED_FIXTURE_AREA").unwrap());
    assert!(dir.is_absolute() && dir.is_dir() && !dir.is_symlink());
    assert_eq!(
        fs::metadata(&dir).unwrap().permissions().mode() & 0o777,
        0o700
    );
    let ctx = Context::new();
    let issuer = SigningKey::from_bytes(&[33; 32]);
    let issuer_pin = issuer.verifying_key().to_bytes();
    let journal = dir.join("grants.sqlite");
    let realm = [22; 32];
    let project = [23; 32];
    let bind = || BoundJournal::open(&ctx, &journal, &issuer_pin, realm).unwrap();
    let staged = dir.join("batch.json");
    if std::env::var_os("C07_PREPARER").is_some() {
        let (head, events): (Head, Vec<Vec<u8>>) =
            serde_json::from_slice(&fs::read(&staged).unwrap()).unwrap();
        let source = bind();
        let preview = source
            .preview_batch(&ctx, &head, &[&events[0], &events[1]])
            .unwrap();
        assert_eq!(preview.predicted_head().sequence, 3);
        let mut out = fs::File::create_new(dir.join("prepared.json")).unwrap();
        serde_json::to_writer(&mut out, preview.predicted_head()).unwrap();
        out.sync_all().unwrap();
        std::process::exit(42);
    }
    assert!(dir.read_dir().unwrap().next().is_none());
    let (ed, ml, old) = pair(&dir, "old", 11, 12);
    let (ed2, ml2, new) = pair(&dir, "new", 13, 14);
    let base = current::Head::genesis();
    let req = Change {
        base: &base,
        operation: "enroll",
        id: "account",
        body: b"synthetic",
    };
    let legacy = Journal::open(&ctx, &journal, &issuer_pin, realm).unwrap();
    let first = sign_change(
        &issuer,
        realm,
        &Head::default(),
        "enroll",
        "old",
        &grant_body(&old, project, &req),
    )
    .unwrap();
    let h1 = legacy.apply(&ctx, &Head::default(), &first).unwrap();
    let grants = bind();
    let a = open(&ed, &ml, old.clone(), project, &grants, "old", 1).unwrap();
    let witness = a.propose(&ctx, &h1, &req).unwrap();
    assert_eq!(witness.body(), req.body);
    halves(witness.raw(), &old, project, &base);
    assert!(verify_change(&first, &old, project, &base).is_err());
    assert!(matches!(
        legacy.apply(&ctx, &h1, witness.raw()),
        Err(Error::Change)
    ));
    assert_eq!(legacy.snapshot(&ctx).unwrap().0, h1);
    assert!(matches!(
        open(&ed, &ml2, old.clone(), project, &grants, "old", 1),
        Err(authenticated_startup::Error::Signing(
            protected_signer::Error::Binding
        ))
    ));
    assert!(matches!(
        open(&ed2, &ml, old.clone(), project, &grants, "old", 1),
        Err(authenticated_startup::Error::Signing(
            protected_signer::Error::Binding
        ))
    ));
    assert!(matches!(
        a.propose(
            &ctx,
            &h1,
            &Change {
                body: b"other",
                ..req
            }
        ),
        Err(Error::Context)
    ));
    assert!(matches!(
        open(&ed, &ml, old.clone(), project, &grants, "old", 2)
            .unwrap()
            .propose(&ctx, &h1, &req),
        Err(Error::Context)
    ));
    println!("C07_WITNESS old=1 cross_version_denied halves_denied scope_denied");
    let b = open(&ed2, &ml2, new.clone(), project, &grants, "new", 3).unwrap();
    let revoke = sign_change(&issuer, realm, &h1, "revoke", "old", &[]).unwrap();
    let middle = grants.preview_batch(&ctx, &h1, &[&revoke]).unwrap();
    let grant = sign_change(
        &issuer,
        realm,
        middle.predicted_head(),
        "enroll",
        "new",
        &grant_body(&new, project, &req),
    )
    .unwrap();
    let expected = grants.preview_batch(&ctx, &h1, &[&revoke, &grant]).unwrap();
    let mut out = fs::File::create_new(&staged).unwrap();
    serde_json::to_writer(&mut out, &(&h1, [&revoke, &grant])).unwrap();
    out.sync_all().unwrap();
    drop(out);
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "rotation", "--ignored"])
        .env("C07_PREPARER", "1")
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(42));
    let predicted: Head =
        serde_json::from_slice(&fs::read(dir.join("prepared.json")).unwrap()).unwrap();
    assert_eq!(&predicted, expected.predicted_head());
    assert_eq!(
        legacy.snapshot(&ctx).unwrap(),
        (h1.clone(), vec!["old".into()])
    );
    assert_eq!(a.propose(&ctx, &h1, &req).unwrap().raw(), witness.raw());
    assert!(matches!(b.propose(&ctx, &h1, &req), Err(Error::Missing)));
    println!("C07_INTERRUPTED exit=42 head=1 old_active new_missing");
    let (start, events): (Head, Vec<Vec<u8>>) =
        serde_json::from_slice(&fs::read(staged).unwrap()).unwrap();
    assert_eq!(start, h1);
    assert_eq!(events, vec![revoke, grant]);
    let writer = bind();
    let batch: [&[u8]; 2] = [&events[0], &events[1]];
    let h3 = writer.apply_batch(&ctx, &start, &batch).unwrap();
    assert_eq!(h3, predicted);
    assert_eq!(writer.apply_batch(&ctx, &start, &batch).unwrap(), h3);
    writer.close().unwrap();
    assert_eq!(
        legacy.snapshot(&ctx).unwrap(),
        (h3.clone(), vec!["new".into()])
    );
    let active = b.propose(&ctx, &h3, &req).unwrap();
    halves(active.raw(), &new, project, &base);
    assert!(matches!(a.propose(&ctx, &h1, &req), Err(Error::Head)));
    assert!(matches!(a.propose(&ctx, &h3, &req), Err(Error::Revoked)));
    assert!(matches!(
        verify_change(active.raw(), &old, project, &base),
        Err(current::Error::Context)
    ));
    assert!(matches!(
        verify_change(witness.raw(), &new, project, &base),
        Err(current::Error::Context)
    ));
    verify_change(witness.raw(), &old, project, &base).unwrap();
    println!(
        "C07_SWITCH head=3 replay_stable stale_denied old_revoked new_verified history_verified"
    );
    let last = sign_change(&issuer, realm, &h3, "revoke", "new", &[]).unwrap();
    let h4 = legacy.apply(&ctx, &h3, &last).unwrap();
    assert!(matches!(b.propose(&ctx, &h4, &req), Err(Error::Revoked)));
    assert_eq!(legacy.snapshot(&ctx).unwrap(), (h4.clone(), vec![]));
    verify_change(active.raw(), &new, project, &base).unwrap();
    fs::write(dir.join("old.v2"), witness.raw()).unwrap();
    fs::write(dir.join("new.v2"), active.raw()).unwrap();
    grants.close().unwrap();
    legacy.close().unwrap();
    println!("C07_RETIRED head=4 no_active_grant history_verified");
}
