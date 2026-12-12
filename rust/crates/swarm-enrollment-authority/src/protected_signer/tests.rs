//! Isolated actual filesystem/key witnesses; constants are fixture input only.
use super::*;
use ed25519_dalek::{Signer, Verifier};
use std::{
    fs,
    os::unix::fs::{symlink, PermissionsExt},
    sync::Arc,
};
use tempfile::TempDir;
/// Use the same explicit governed root as hybrid fixtures; never create a
/// HOME or system-temp fallback for the historical regression witnesses.
fn area() -> std::path::PathBuf {
    h3_root()
}
/// Existing private root/file, independently pinned fixture seed. No live secret.
fn fixture() -> (TempDir, std::path::PathBuf, [u8; 32]) {
    let d = tempfile::tempdir_in(area()).unwrap();
    fs::set_permissions(d.path(), fs::Permissions::from_mode(0o700)).unwrap();
    let p = d.path().join("signing.seed");
    fs::write(&p, [73; 32]).unwrap();
    fs::set_permissions(&p, fs::Permissions::from_mode(0o600)).unwrap();
    let k = SigningKey::from_bytes(&[73; 32]).verifying_key().to_bytes();
    (d, p, k)
}
/// Assert loaded actual signer, signature and redaction, without exporting seed.
fn valid(p: &Path, k: [u8; 32]) {
    let s = load(p, k).unwrap();
    assert_eq!(s.public_key(), k);
    s.key
        .verifying_key()
        .verify(b"fixture signing", &s.key.sign(b"fixture signing"))
        .unwrap();
    assert_eq!(format!("{s:?}"), "ProtectedSigner { <private key> }");
}
#[test]
fn protected_signer_actual_signature_snapshot_and_zeroize_contract() {
    let (_d, p, k) = fixture();
    valid(&p, k);
    let s = load(&p, k).unwrap();
    fs::write(&p, [19; 32]).unwrap();
    assert_eq!(s.public_key(), k);
    assert_eq!(load(&p, k).unwrap_err().code(), "binding");
    fn zeroize_drop<T: zeroize::ZeroizeOnDrop>() {}
    zeroize_drop::<SigningKey>();
    zeroize_drop::<Zeroizing<[u8; 32]>>();
    fs::write(&p, [73; 32]).unwrap();
    valid(&p, k);
}
#[test]
fn protected_signer_wrong_pin_and_invalid_path_refuse_before_recovery() {
    let (_d, p, k) = fixture();
    valid(&p, k);
    let other = SigningKey::from_bytes(&[19; 32]).verifying_key().to_bytes();
    let e = load(&p, other).unwrap_err();
    assert_eq!(e.code(), "binding");
    let text = format!("{e:?} {e}");
    assert!(!text.contains(p.to_str().unwrap()));
    assert!(!text.contains("73"));
    assert_eq!(
        load(Path::new("signing.seed"), k).unwrap_err().code(),
        "path"
    );
    let alias = p.parent().unwrap().join(".").join("signing.seed");
    assert_eq!(load(&alias, k).unwrap_err().code(), "path");
    assert!(load(&p, [255; 32]).is_err());
    valid(&p, k);
}
#[test]
fn protected_signer_exact_seed_representation_and_missing_recovery() {
    let (_d, p, k) = fixture();
    valid(&p, k);
    for raw in [vec![], vec![73; 31], vec![73; 33], vec![b'A'; 64]] {
        fs::write(&p, raw).unwrap();
        assert_eq!(load(&p, k).unwrap_err().code(), "encoding");
        fs::write(&p, [73; 32]).unwrap();
        valid(&p, k);
    }
    fs::remove_file(&p).unwrap();
    let e = load(&p, k).unwrap_err();
    assert_eq!(e.code(), "open");
    assert!(std::error::Error::source(&e).is_some());
    fs::write(&p, [73; 32]).unwrap();
    fs::set_permissions(&p, fs::Permissions::from_mode(0o600)).unwrap();
    valid(&p, k);
}
#[test]
fn protected_signer_modes_links_and_nonregular_types_refuse_with_valid_control() {
    let (d, p, k) = fixture();
    valid(&p, k);
    for mode in [0o400, 0o640, 0o1600] {
        fs::set_permissions(&p, fs::Permissions::from_mode(mode)).unwrap();
        assert_eq!(load(&p, k).unwrap_err().code(), "path");
        fs::set_permissions(&p, fs::Permissions::from_mode(0o600)).unwrap();
        valid(&p, k);
    }
    fs::set_permissions(d.path(), fs::Permissions::from_mode(0o750)).unwrap();
    assert!(load(&p, k).is_err());
    fs::set_permissions(d.path(), fs::Permissions::from_mode(0o700)).unwrap();
    valid(&p, k);
    let link = d.path().join("other");
    fs::hard_link(&p, &link).unwrap();
    assert_eq!(load(&p, k).unwrap_err().code(), "path");
    fs::remove_file(&link).unwrap();
    valid(&p, k);
    fs::rename(&p, &link).unwrap();
    symlink(&link, &p).unwrap();
    assert_eq!(load(&p, k).unwrap_err().code(), "open");
    fs::remove_file(&p).unwrap();
    fs::create_dir(&p).unwrap();
    assert_eq!(load(&p, k).unwrap_err().code(), "path");
    fs::remove_dir(&p).unwrap();
    unix::mknodat(
        rustix::fs::CWD,
        &p,
        FileType::Fifo,
        Mode::from_raw_mode(0o600),
        0,
    )
    .unwrap();
    assert_eq!(load(&p, k).unwrap_err().code(), "path");
    fs::remove_file(&p).unwrap();
    fs::rename(&link, &p).unwrap();
    valid(&p, k);
}
#[test]
fn protected_signer_name_substitution_is_refused_and_exact_restore_recovers() {
    let (d, p, k) = fixture();
    valid(&p, k);
    let old = d.path().join("held-original");
    let path = p.clone();
    let saved = old.clone();
    let h = Hooks {
        after_read: Some(Arc::new(move || {
            fs::rename(&path, &saved).unwrap();
            fs::write(&path, [73; 32]).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        })),
        ..Hooks::default()
    };
    assert_eq!(load_inner(&p, k, &h).unwrap_err().code(), "path");
    fs::remove_file(&p).unwrap();
    fs::rename(old, &p).unwrap();
    valid(&p, k);
}
#[test]
fn protected_signer_read_stat_both_close_causes_and_recovery() {
    let (_d, p, k) = fixture();
    for mask in [1, 2, 4, 8, 1 | 4 | 8, 2 | 4 | 8] {
        valid(&p, k);
        let e = load_inner(
            &p,
            k,
            &Hooks {
                fail: mask,
                ..Hooks::default()
            },
        )
        .unwrap_err();
        let mut stages = vec![];
        /// Visit every primary/cleanup branch; source() alone would omit closes.
        fn visit(e: &Error, out: &mut Vec<Stage>) {
            match e {
                Error::Io { stage, .. } => out.push(*stage),
                Error::Joined { cause, cleanup } => {
                    visit(cause, out);
                    visit(cleanup, out)
                }
                _ => (),
            }
        }
        visit(&e, &mut stages);
        assert!(std::error::Error::source(&e).is_some());
        assert_eq!(stages.len(), mask.count_ones() as usize);
        if mask & 4 != 0 {
            assert!(stages.contains(&Stage::FileClose));
        }
        if mask & 8 != 0 {
            assert!(stages.contains(&Stage::DirectoryClose));
        }
        assert!(!format!("{e:?} {e}").contains(p.to_str().unwrap()));
        valid(&p, k);
    }
}
#[test]
fn protected_signer_uid_and_directory_symlink_checks_are_actual() {
    let (d, p, k) = fixture();
    valid(&p, k);
    let dir = swarm_enrollment_config::store::open_private_directory(
        d.path(),
        rustix::process::geteuid().as_raw(),
    )
    .unwrap();
    let f = fs::File::open(&p).unwrap();
    let uid = rustix::process::geteuid().as_raw();
    assert_eq!(
        checked_file(&dir, &f, p.file_name().unwrap(), uid.wrapping_add(1))
            .unwrap_err()
            .code(),
        "path"
    );
    // Both owned descriptors above are fixtures. Production load closes explicitly.
    drop(f);
    drop(dir);
    let parent = tempfile::tempdir_in(area()).unwrap();
    let alias = parent.path().join("alias");
    symlink(d.path(), &alias).unwrap();
    assert!(load(&alias.join("signing.seed"), k).is_err());
    valid(&p, k);
}

#[test]
fn protected_signer_actual_partial_read_preserves_eof_and_recovers() {
    let (_d, p, k) = fixture();
    valid(&p, k);
    let path = p.clone();
    let e = load_inner(
        &p,
        k,
        &Hooks {
            before_read: Some(Arc::new(move || {
                fs::OpenOptions::new()
                    .write(true)
                    .open(&path)
                    .unwrap()
                    .set_len(16)
                    .unwrap();
            })),
            ..Hooks::default()
        },
    )
    .unwrap_err();
    match e {
        Error::Io {
            stage: Stage::Read,
            cause,
        } => assert_eq!(cause.kind(), std::io::ErrorKind::UnexpectedEof),
        _ => panic!("actual partial read cause lost"),
    }
    fs::write(&p, [73; 32]).unwrap();
    valid(&p, k);
}

// --- H3: two-source hybrid pair (synthetic halves, admitted external root) ---
/// Admitted external private fixture root for the two-source hybrid fixtures,
/// provided explicitly by SWARM_PROTECTED_FIXTURE_AREA or the recipe runner
/// TMPDIR (never a product surface).
/// There is deliberately no home-directory or /tmp fallback and no creation of
/// the root itself: a missing, relative or non-directory root is a hard
/// fixture error, and the root's own ancestor chain is the admitted one.
fn h3_root() -> std::path::PathBuf {
    let raw = std::env::var_os("SWARM_PROTECTED_FIXTURE_AREA")
        .or_else(|| std::env::var_os("TMPDIR"))
        .expect("an explicit SWARM_PROTECTED_FIXTURE_AREA or governed TMPDIR is required");
    let root = std::path::PathBuf::from(raw);
    assert!(
        root.is_absolute(),
        "SWARM_PROTECTED_FIXTURE_AREA must be an absolute directory: {}",
        root.display()
    );
    let meta = fs::metadata(&root).unwrap_or_else(|e| {
        panic!(
            "SWARM_PROTECTED_FIXTURE_AREA {} must exist: {e}",
            root.display()
        )
    });
    assert!(
        meta.is_dir(),
        "SWARM_PROTECTED_FIXTURE_AREA {} must be a directory",
        root.display()
    );
    root
}
/// One private two-source fixture inside the admitted root: a fresh 0700
/// directory holding two 0600 files with synthetic distinct halves
/// ([73;32] classical, [91;32] post-quantum) and the full hybrid pin derived
/// from exactly those synthetic seeds. No real key material is ever used.
fn hybrid_fixture(name: &str) -> (TempDir, std::path::PathBuf, std::path::PathBuf, Vec<u8>) {
    let d = tempfile::Builder::new()
        .prefix(name)
        .tempdir_in(h3_root())
        .unwrap();
    fs::set_permissions(d.path(), fs::Permissions::from_mode(0o700)).unwrap();
    let ed = d.path().join("ed.seed");
    let pq = d.path().join("mldsa.seed");
    fs::write(&ed, [73u8; 32]).unwrap();
    fs::write(&pq, [91u8; 32]).unwrap();
    fs::set_permissions(&ed, fs::Permissions::from_mode(0o600)).unwrap();
    fs::set_permissions(&pq, fs::Permissions::from_mode(0o600)).unwrap();
    let pin = swarm_hybrid_signature::SigningKey::from_seeds(&[73u8; 32], &[91u8; 32])
        .verifying_key()
        .to_bytes();
    (d, ed, pq, pin)
}
/// Assert a loaded actual hybrid signer: full public bytes equal the pin and
/// the existing primitive signs and verifies both halves over the same bytes.
fn hybrid_valid(ed: &Path, pq: &Path, pin: &[u8]) -> ProtectedHybridSigner {
    let s = load_hybrid(ed, pq, pin).unwrap();
    assert_eq!(s.public_key(), pin);
    let domain: &[u8] = b"paea-fixture\0";
    let signature = s.key.sign(domain, b"fixture signing").unwrap();
    assert_eq!(
        signature.ed25519().len(),
        swarm_hybrid_signature::ED25519_SIGNATURE_BYTES
    );
    assert_eq!(
        signature.ml_dsa().len(),
        swarm_hybrid_signature::ML_DSA_SIGNATURE_BYTES
    );
    swarm_hybrid_signature::VerifyingKey::from_bytes(pin)
        .unwrap()
        .verify(domain, b"fixture signing", &signature)
        .unwrap();
    s
}
#[test]
fn protected_hybrid_pair_signature_full_pin_and_snapshot() {
    let (_d, ed, pq, pin) = hybrid_fixture("hybrid-primary");
    assert_eq!(pin.len(), swarm_hybrid_signature::PUBLIC_KEY_BYTES);
    let s = hybrid_valid(&ed, &pq, &pin);
    // The loaded signer is a snapshot: changing a file does not rotate it,
    // and the mismatched file is refused with no classical fallback.
    fs::write(&ed, [19u8; 32]).unwrap();
    fs::set_permissions(&ed, fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(s.public_key(), pin);
    assert_eq!(
        load_hybrid(&ed, &pq, &pin)
            .err()
            .expect("changed half must refuse the key")
            .code(),
        "binding"
    );
    fs::write(&ed, [73u8; 32]).unwrap();
    fs::set_permissions(&ed, fs::Permissions::from_mode(0o600)).unwrap();
    hybrid_valid(&ed, &pq, &pin);
}
#[test]
fn protected_hybrid_invalid_pins_refused_before_private_io() {
    let (_d, ed, pq, pin) = hybrid_fixture("hybrid-pins");
    hybrid_valid(&ed, &pq, &pin);
    let long = [pin.as_slice(), &[0u8]].concat();
    let mut weak = vec![0u8; swarm_hybrid_signature::ED25519_PUBLIC_BYTES];
    weak.extend_from_slice(&pin[swarm_hybrid_signature::ED25519_PUBLIC_BYTES..]);
    for bad in [
        &[][..],
        &pin[..31],
        &pin[..swarm_hybrid_signature::PUBLIC_KEY_BYTES - 1],
        &long[..],
        &weak[..],
    ] {
        hybrid_valid(&ed, &pq, &pin);
        let e = load_hybrid(&ed, &pq, bad)
            .err()
            .expect("invalid pin must refuse without producing a key");
        assert_eq!(e.code(), "hybrid-binding");
        assert!(std::error::Error::source(&e).is_some());
    }
    // Pin validation strictly precedes private IO: a missing file with an
    // invalid pin is still refused as an invalid pin, never as an open error.
    let missing = _d.path().join("missing.seed");
    assert_eq!(
        load_hybrid(&missing, &pq, &[])
            .err()
            .expect("invalid pin must refuse")
            .code(),
        "hybrid-binding"
    );
    hybrid_valid(&ed, &pq, &pin);
}
#[test]
fn protected_hybrid_wrong_half_pins_and_swapped_roles_refuse() {
    let (_d, ed, pq, pin) = hybrid_fixture("hybrid-halves");
    hybrid_valid(&ed, &pq, &pin);
    // Valid hybrid pins whose classical or post-quantum half is wrong: both
    // must refuse only at binding, proving both halves are bound.
    let wrong_ed = swarm_hybrid_signature::SigningKey::from_seeds(&[19u8; 32], &[91u8; 32])
        .verifying_key()
        .to_bytes();
    assert_eq!(
        load_hybrid(&ed, &pq, &wrong_ed)
            .err()
            .expect("wrong classical half must refuse")
            .code(),
        "binding"
    );
    hybrid_valid(&ed, &pq, &pin);
    let wrong_pq = swarm_hybrid_signature::SigningKey::from_seeds(&[73u8; 32], &[29u8; 32])
        .verifying_key()
        .to_bytes();
    assert_eq!(
        load_hybrid(&ed, &pq, &wrong_pq)
            .err()
            .expect("wrong post-quantum half must refuse")
            .code(),
        "binding"
    );
    hybrid_valid(&ed, &pq, &pin);
    // Swapped roles: the classical path receives the post-quantum seed.
    assert_eq!(
        load_hybrid(&pq, &ed, &pin)
            .err()
            .expect("swapped roles must refuse")
            .code(),
        "binding"
    );
    hybrid_valid(&ed, &pq, &pin);
}
#[test]
fn protected_hybrid_same_path_inode_alias_hardlink_symlink_refuse() {
    let (d, ed, pq, pin) = hybrid_fixture("hybrid-alias");
    hybrid_valid(&ed, &pq, &pin);
    // Same pathname: refused before any IO.
    assert_eq!(
        load_hybrid(&ed, &ed, &pin)
            .err()
            .expect("same path must refuse")
            .code(),
        "path"
    );
    hybrid_valid(&ed, &pq, &pin);
    // One inode under two pathnames (non-canonical spelling): refused after
    // opening, before any read, by the device/inode alias check.
    let alias = std::path::PathBuf::from(format!("{}//ed.seed", d.path().display()));
    assert_eq!(
        load_hybrid(&ed, &alias, &pin)
            .err()
            .expect("inode alias must refuse")
            .code(),
        "path"
    );
    hybrid_valid(&ed, &pq, &pin);
    // Hard link: the single-link check refuses both names.
    let hard = d.path().join("ed-hardlink");
    fs::hard_link(&ed, &hard).unwrap();
    assert_eq!(
        load_hybrid(&ed, &hard, &pin)
            .err()
            .expect("hard link must refuse")
            .code(),
        "path"
    );
    fs::remove_file(&hard).unwrap();
    hybrid_valid(&ed, &pq, &pin);
    // Symbolic link: NOFOLLOW open refuses with the open cause.
    let soft = d.path().join("ed-symlink");
    symlink(&ed, &soft).unwrap();
    assert_eq!(
        load_hybrid(&ed, &soft, &pin)
            .err()
            .expect("symlink must refuse")
            .code(),
        "open"
    );
    fs::remove_file(&soft).unwrap();
    hybrid_valid(&ed, &pq, &pin);
}
#[test]
fn protected_hybrid_modes_lengths_and_extra_bytes_refuse_each_source() {
    let (d, ed, pq, pin) = hybrid_fixture("hybrid-shapes");
    hybrid_valid(&ed, &pq, &pin);
    for mode in [0o400, 0o640, 0o1600] {
        fs::set_permissions(&ed, fs::Permissions::from_mode(mode)).unwrap();
        assert_eq!(
            load_hybrid(&ed, &pq, &pin)
                .err()
                .expect("wrong mode must refuse")
                .code(),
            "path"
        );
        fs::set_permissions(&ed, fs::Permissions::from_mode(0o600)).unwrap();
        hybrid_valid(&ed, &pq, &pin);
    }
    for mode in [0o400, 0o640] {
        fs::set_permissions(&pq, fs::Permissions::from_mode(mode)).unwrap();
        assert_eq!(
            load_hybrid(&ed, &pq, &pin)
                .err()
                .expect("wrong mode must refuse")
                .code(),
            "path"
        );
        fs::set_permissions(&pq, fs::Permissions::from_mode(0o600)).unwrap();
        hybrid_valid(&ed, &pq, &pin);
    }
    for raw in [vec![], vec![73u8; 31], vec![73u8; 33], vec![b'A'; 64]] {
        fs::write(&ed, &raw).unwrap();
        assert_eq!(
            load_hybrid(&ed, &pq, &pin)
                .err()
                .expect("wrong length must refuse")
                .code(),
            "encoding"
        );
        fs::write(&ed, [73u8; 32]).unwrap();
        fs::set_permissions(&ed, fs::Permissions::from_mode(0o600)).unwrap();
        hybrid_valid(&ed, &pq, &pin);
    }
    for raw in [vec![], vec![91u8; 31], vec![91u8; 33], vec![b'B'; 64]] {
        fs::write(&pq, &raw).unwrap();
        assert_eq!(
            load_hybrid(&ed, &pq, &pin)
                .err()
                .expect("wrong length must refuse")
                .code(),
            "encoding"
        );
        fs::write(&pq, [91u8; 32]).unwrap();
        fs::set_permissions(&pq, fs::Permissions::from_mode(0o600)).unwrap();
        hybrid_valid(&ed, &pq, &pin);
    }
    fs::set_permissions(d.path(), fs::Permissions::from_mode(0o750)).unwrap();
    assert!(load_hybrid(&ed, &pq, &pin).is_err());
    fs::set_permissions(d.path(), fs::Permissions::from_mode(0o700)).unwrap();
    hybrid_valid(&ed, &pq, &pin);
}
#[test]
fn protected_hybrid_uid_checks_use_the_actual_helper() {
    let (_d, ed, pq, pin) = hybrid_fixture("hybrid-uid");
    hybrid_valid(&ed, &pq, &pin);
    let dir = swarm_enrollment_config::store::open_private_directory(
        ed.parent().unwrap(),
        rustix::process::geteuid().as_raw(),
    )
    .unwrap();
    let fed = fs::File::open(&ed).unwrap();
    let fpq = fs::File::open(&pq).unwrap();
    let uid = rustix::process::geteuid().as_raw();
    // No chown rights are needed: the actual checked_file helper is asked for
    // a wrong expected uid and must refuse both halves.
    assert_eq!(
        checked_file(&dir, &fed, ed.file_name().unwrap(), uid.wrapping_add(1))
            .unwrap_err()
            .code(),
        "path"
    );
    assert_eq!(
        checked_file(&dir, &fpq, pq.file_name().unwrap(), uid.wrapping_add(1))
            .unwrap_err()
            .code(),
        "path"
    );
    // Both owned descriptors above are fixtures. Production load closes explicitly.
    drop(fed);
    drop(fpq);
    drop(dir);
    hybrid_valid(&ed, &pq, &pin);
}
#[test]
fn protected_hybrid_first_source_replacement_while_second_is_read_refused() {
    let (d, ed, pq, pin) = hybrid_fixture("hybrid-replacement");
    hybrid_valid(&ed, &pq, &pin);
    // Rename+recreate of the first source between the two reads.
    let ed_path = ed.clone();
    let held = d.path().join("held-original-ed");
    let held_in_hook = held.clone();
    let rename_hook = Hooks {
        after_read: Some(Arc::new(move || {
            fs::rename(&ed_path, &held_in_hook).unwrap();
            fs::write(&ed_path, [73u8; 32]).unwrap();
            fs::set_permissions(&ed_path, fs::Permissions::from_mode(0o600)).unwrap();
        })),
        ..Hooks::default()
    };
    assert_eq!(
        load_hybrid_inner(&ed, &pq, &pin, &rename_hook)
            .err()
            .expect("replacement must refuse")
            .code(),
        "path"
    );
    fs::remove_file(&ed).unwrap();
    fs::rename(&held, &ed).unwrap();
    hybrid_valid(&ed, &pq, &pin);
    // In-place rewrite of the first source while the second is read.
    let ed_path = ed.clone();
    let inplace_hook = Hooks {
        before_read_second: Some(Arc::new(move || {
            fs::write(&ed_path, [19u8; 32]).unwrap();
        })),
        ..Hooks::default()
    };
    assert_eq!(
        load_hybrid_inner(&ed, &pq, &pin, &inplace_hook)
            .err()
            .expect("in-place rewrite must refuse")
            .code(),
        "path"
    );
    fs::write(&ed, [73u8; 32]).unwrap();
    fs::set_permissions(&ed, fs::Permissions::from_mode(0o600)).unwrap();
    hybrid_valid(&ed, &pq, &pin);
    // The same misuse on the second source.
    let pq_path = pq.clone();
    let held_pq = d.path().join("held-original-pq");
    let held_pq_in_hook = held_pq.clone();
    let rename_hook_second = Hooks {
        after_read_second: Some(Arc::new(move || {
            fs::rename(&pq_path, &held_pq_in_hook).unwrap();
            fs::write(&pq_path, [91u8; 32]).unwrap();
            fs::set_permissions(&pq_path, fs::Permissions::from_mode(0o600)).unwrap();
        })),
        ..Hooks::default()
    };
    assert_eq!(
        load_hybrid_inner(&ed, &pq, &pin, &rename_hook_second)
            .err()
            .expect("replacement must refuse")
            .code(),
        "path"
    );
    fs::remove_file(&pq).unwrap();
    fs::rename(&held_pq, &pq).unwrap();
    hybrid_valid(&ed, &pq, &pin);
}
#[test]
fn protected_hybrid_actual_partial_read_of_second_source_preserves_eof() {
    let (_d, ed, pq, pin) = hybrid_fixture("hybrid-partial");
    hybrid_valid(&ed, &pq, &pin);
    let pq_path = pq.clone();
    let e = load_hybrid_inner(
        &ed,
        &pq,
        &pin,
        &Hooks {
            before_read_second: Some(Arc::new(move || {
                fs::OpenOptions::new()
                    .write(true)
                    .open(&pq_path)
                    .unwrap()
                    .set_len(16)
                    .unwrap();
            })),
            ..Hooks::default()
        },
    )
    .err()
    .expect("actual partial read must refuse");
    match e {
        Error::Io {
            stage: Stage::Read,
            cause,
        } => assert_eq!(cause.kind(), std::io::ErrorKind::UnexpectedEof),
        _ => panic!("actual partial read cause lost"),
    }
    fs::write(&pq, [91u8; 32]).unwrap();
    fs::set_permissions(&pq, fs::Permissions::from_mode(0o600)).unwrap();
    hybrid_valid(&ed, &pq, &pin);
    // Extend after the exact-size precheck to reach the actual EOF guard,
    // rather than merely exercising the metadata size rejection.
    for (second, target, original) in [(false, &ed, 73u8), (true, &pq, 91u8)] {
        hybrid_valid(&ed, &pq, &pin);
        let target_in_hook = target.clone();
        let append: Arc<dyn Fn()> = Arc::new(move || {
            use std::io::Write;
            fs::OpenOptions::new()
                .append(true)
                .open(&target_in_hook)
                .unwrap()
                .write_all(&[0xA5])
                .unwrap();
        });
        let hooks = if second {
            Hooks {
                before_read_second: Some(append),
                ..Hooks::default()
            }
        } else {
            Hooks {
                before_read: Some(append),
                ..Hooks::default()
            }
        };
        assert_eq!(
            load_hybrid_inner(&ed, &pq, &pin, &hooks)
                .err()
                .expect("post-precheck extra byte must refuse")
                .code(),
            "encoding"
        );
        fs::write(target, [original; 32]).unwrap();
        fs::set_permissions(target, fs::Permissions::from_mode(0o600)).unwrap();
        hybrid_valid(&ed, &pq, &pin);
    }
}
#[test]
fn protected_hybrid_identical_halves_refused_as_misuse() {
    let (_d, ed, pq, pin) = hybrid_fixture("hybrid-duplicate");
    hybrid_valid(&ed, &pq, &pin);
    // Identical halves are an obvious from_seeds misuse; refusing them is
    // misuse detection and never proof of entropy independence.
    fs::write(&pq, [73u8; 32]).unwrap();
    fs::set_permissions(&pq, fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(
        load_hybrid(&ed, &pq, &pin)
            .err()
            .expect("identical halves must refuse")
            .code(),
        "encoding"
    );
    fs::write(&pq, [91u8; 32]).unwrap();
    fs::set_permissions(&pq, fs::Permissions::from_mode(0o600)).unwrap();
    hybrid_valid(&ed, &pq, &pin);
}
#[test]
fn protected_hybrid_read_stat_close_faults_branch_to_consumer() {
    let (_d, ed, pq, pin) = hybrid_fixture("hybrid-faults");
    /// Visit every primary/cleanup branch; source() alone would omit closes.
    fn visit(e: &Error, out: &mut Vec<Stage>) {
        match e {
            Error::Io { stage, .. } => out.push(*stage),
            Error::Joined { cause, cleanup } => {
                visit(cause, out);
                visit(cleanup, out)
            }
            _ => (),
        }
    }
    for (fail, fail_second, expected) in [
        (1u32, 0u32, vec![Stage::Read]),
        (2, 0, vec![Stage::Stat]),
        (0, 1, vec![Stage::Read]),
        (0, 2, vec![Stage::Stat]),
        (4 | 8, 0, vec![Stage::FileClose, Stage::DirectoryClose]),
        (0, 4 | 8, vec![Stage::FileClose, Stage::DirectoryClose]),
        (
            1,
            4 | 8,
            vec![Stage::Read, Stage::FileClose, Stage::DirectoryClose],
        ),
        (
            2,
            4 | 8,
            vec![Stage::Stat, Stage::FileClose, Stage::DirectoryClose],
        ),
        (
            4 | 8,
            1,
            vec![Stage::Read, Stage::FileClose, Stage::DirectoryClose],
        ),
        (4, 4, vec![Stage::FileClose, Stage::FileClose]),
        (8, 8, vec![Stage::DirectoryClose, Stage::DirectoryClose]),
        (
            4 | 8,
            4 | 8,
            vec![
                Stage::FileClose,
                Stage::DirectoryClose,
                Stage::FileClose,
                Stage::DirectoryClose,
            ],
        ),
    ] {
        hybrid_valid(&ed, &pq, &pin);
        let e = load_hybrid_inner(
            &ed,
            &pq,
            &pin,
            &Hooks {
                fail,
                fail_second,
                ..Hooks::default()
            },
        )
        .err()
        .expect("injected fault must refuse the hybrid key");
        let mut stages = vec![];
        visit(&e, &mut stages);
        assert_eq!(
            stages, expected,
            "fail={fail:#b} fail_second={fail_second:#b}"
        );
        assert!(std::error::Error::source(&e).is_some());
        let text = format!("{e:?} {e}");
        assert!(!text.contains(ed.to_str().unwrap()));
        assert!(!text.contains(pq.to_str().unwrap()));
        assert!(!text.contains("73") && !text.contains("91"));
        hybrid_valid(&ed, &pq, &pin);
    }
}
#[test]
fn protected_hybrid_error_display_and_debug_are_redacted() {
    let (_d, ed, pq, pin) = hybrid_fixture("hybrid-redaction");
    hybrid_valid(&ed, &pq, &pin);
    // Invalid pin: typed crypto cause retained, redacted Display/Debug.
    let e = load_hybrid(&ed, &pq, &[])
        .err()
        .expect("invalid pin must refuse");
    assert_eq!(e.code(), "hybrid-binding");
    assert_eq!(
        std::error::Error::source(&e)
            .expect("typed crypto cause retained")
            .to_string(),
        "hybrid-key-invalid"
    );
    let text = format!("{e:?} {e}");
    assert!(text.starts_with("protected signing key: hybrid-binding"));
    assert!(!text.contains(ed.to_str().unwrap()));
    assert!(!text.contains(pq.to_str().unwrap()));
    assert!(!text.contains("73") && !text.contains("91"));
    hybrid_valid(&ed, &pq, &pin);
    // Pin mismatch after read: no seed, half or path is ever formatted.
    let wrong = swarm_hybrid_signature::SigningKey::from_seeds(&[19u8; 32], &[91u8; 32])
        .verifying_key()
        .to_bytes();
    let e = load_hybrid(&ed, &pq, &wrong)
        .err()
        .expect("pin mismatch must refuse");
    assert_eq!(e.code(), "binding");
    let text = format!("{e:?} {e}");
    assert!(text.starts_with("protected signing key: binding"));
    assert!(!text.contains(ed.to_str().unwrap()));
    assert!(!text.contains(pq.to_str().unwrap()));
    assert!(!text.contains("73") && !text.contains("91") && !text.contains("19"));
    hybrid_valid(&ed, &pq, &pin);
    // Alias refusal.
    let e = load_hybrid(&ed, &ed, &pin)
        .err()
        .expect("same path must refuse");
    assert_eq!(e.code(), "path");
    let text = format!("{e:?} {e}");
    assert!(text.starts_with("protected signing key: path"));
    assert!(!text.contains(ed.to_str().unwrap()));
    hybrid_valid(&ed, &pq, &pin);
}
