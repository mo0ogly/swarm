//! Governed operator fallback fixture area for tests in this crate.
//!
//! These fixtures open private journals whose callers contract private
//! directories; the repository fixture area lives inside the Swarm checkout
//! whose ancestors are group-writable, so it cannot host them. The operator
//! fallback area (`~/.local/state/swarm-fixtures`, 0700 chain) realizes the
//! precondition. This module replicates `swarm_engine::fallback_area()`
//! inline because this crate must not depend on swarm-engine.

use std::path::PathBuf;

/// Return an existing explicit protected fixture directory when selected.
/// Invalid explicit selection refuses without fallback. Without that selection,
/// preserve the historical private operator area. This test helper does not
/// establish mount identity: the external launcher holds and validates it.
pub(crate) fn area() -> PathBuf {
    if let Some(raw) = std::env::var_os("SWARM_PROTECTED_FIXTURE_AREA") {
        let root = PathBuf::from(raw);
        assert!(
            root.is_absolute() && root.is_dir(),
            "explicit protected fixture root required"
        );
        return root;
    }
    use std::os::unix::fs::DirBuilderExt;
    let home = std::env::var_os("HOME")
        .unwrap_or_else(|| panic!("HOME required for the operator fallback fixture area"));
    let area = std::path::Path::new(&home).join(".local/state/swarm-fixtures");
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&area)
        .unwrap_or_else(|e| {
            panic!(
                "fallback fixture area {} cannot be created: {e}",
                area.display()
            )
        });
    area
}
