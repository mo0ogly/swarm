//! Lot 56 (BT02, stale attribution): the I0 boundary is prepared for the
//! workspace instance that was attributed, not for whatever directory the
//! pathname designates later. Standard library only; the fixture lives under
//! the repository fixture area, never `/tmp`.
#![cfg(target_os = "linux")]
use std::{
    fs,
    os::unix::fs::{DirBuilderExt, MetadataExt},
    path::{Path, PathBuf},
};
use swarm_biba_linux::{available, Sandbox};

/// Device and inode of a directory: the engine's attribution of an instance.
fn attribution(directory: &Path) -> (u64, u64) {
    let observed = fs::metadata(directory).unwrap();
    (observed.dev(), observed.ino())
}

fn entries(directory: &Path) -> usize {
    fs::read_dir(directory).unwrap().count()
}

/// Same instance: the boundary is prepared. Replaced directory at the same
/// pathname with the earlier attribution: refused with
/// `biba-workspace-instance-changed` before any rule is installed, both
/// directories left empty, and the retained original still matches the earlier
/// attribution (the pathname alone did not qualify the instance). A new
/// attribution observed on the replacement is then accepted: recovery needs a
/// fresh attribution, not a retry of the stale one. Preparation enforces
/// nothing and executes nothing; no provider is involved.
///
/// Requires Landlock ABI 6. On a host without it, preparation refuses earlier
/// with its own typed stage for valid and stale attributions alike; the test
/// then checks only that and prints that the instance check was not exercised.
#[test]
fn stale_workspace_attribution_is_refused_until_a_fresh_one_is_supplied() {
    let base = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../.swarm-fixtures");
    fs::create_dir_all(&base).unwrap();
    let root = base.join(format!(
        "lot56-workspace-instance-{}-{}",
        std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
    ));
    let workspace = root.join("out");
    let retained = root.join("out.retained");
    for directory in [&root, &root.join(".swarm"), &workspace] {
        fs::DirBuilder::new().mode(0o700).create(directory).unwrap();
    }
    let original = attribution(&workspace);

    if let Err(unavailable) = available() {
        for (case, expected) in [("valid", original), ("stale", (original.0, original.1 ^ 1))] {
            let refused = Sandbox::prepare_bound(&root, &workspace, expected).err().unwrap_or_else(|| panic!("{case}: prepared without Landlock"));
            assert_eq!(refused.stage, unavailable.stage, "{case}");
        }
        println!("lot56-instance-witness landlock={} instance_check=not-exercised", unavailable.stage);
        fs::remove_dir_all(&root).ok();
        return;
    }

    // Valid witness: same instance as attributed.
    Sandbox::prepare_bound(&root, &workspace, original).unwrap().close().unwrap();

    // The directory is replaced at the same pathname.
    fs::rename(&workspace, &retained).unwrap();
    fs::DirBuilder::new().mode(0o700).create(&workspace).unwrap();
    let replacement = attribution(&workspace);
    assert_ne!(replacement, original);
    assert_eq!(attribution(&retained), original);
    let refused = Sandbox::prepare_bound(&root, &workspace, original).err().expect("stale attribution prepared a boundary");
    assert_eq!(refused.stage, "biba-workspace-instance-changed");
    assert_eq!(refused.to_string(), "biba-workspace-instance-changed");
    assert!(!format!("{refused:?}").contains(root.to_str().unwrap()), "diagnostic disclosed the fixture path");
    assert_eq!((entries(&workspace), entries(&retained)), (0, 0), "a refused preparation left an effect");
    // Repeating the stale attribution does not become valid.
    assert_eq!(Sandbox::prepare_bound(&root, &workspace, original).err().unwrap().stage, "biba-workspace-instance-changed");

    // Recovery: a fresh attribution of the instance now at that pathname.
    Sandbox::prepare_bound(&root, &workspace, replacement).unwrap().close().unwrap();
    assert_eq!((entries(&workspace), entries(&retained)), (0, 0));
    println!("lot56-instance-witness landlock_abi={} instance_check=exercised", available().unwrap());

    fs::remove_dir_all(&root).ok();
}
