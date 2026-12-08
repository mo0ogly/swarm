//! Observe an owned private PAEA recipient target without performing an effect.
use crate::{
    local_storage::LocalDirectory, root_store::finished, AgentLaunchError, RootStoreError as E,
};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    fs::{File, Metadata},
    io::Read,
    os::unix::fs::MetadataExt,
    path::Path,
};

/// Safe physical observation made by the recipient's OS account. The version
/// binds this named file generation. Neither digest establishes a mandate,
/// classification, durable receipt, or authority to replace anything.
#[derive(Debug, Serialize)]
pub struct PaeaFileTargetObservation {
    pub schema_version: u32,
    pub scope: &'static str,
    pub expected_version: String,
    pub expected_sha256: String,
    pub effect: &'static str,
}

/// Retain the actual I/O cause privately and expose only a stable operation code.
fn caused(code: &'static str, cause: std::io::Error) -> E {
    E::Launch(Box::new(AgentLaunchError::caused(code, cause)))
}

/// State used to detect a substituted object or changed generation, excluding
/// atime. Reuse the held descriptor; a tuple does not pin the inode by itself.
#[derive(PartialEq, Eq)]
struct Generation {
    device: u64,
    inode: u64,
    uid: u32,
    gid: u32,
    mode: u32,
    links: u64,
    size: u64,
    modified: (i64, i64),
    changed: (i64, i64),
}

impl From<Metadata> for Generation {
    fn from(m: Metadata) -> Self {
        Self {
            device: m.dev(),
            inode: m.ino(),
            uid: m.uid(),
            gid: m.gid(),
            mode: m.mode(),
            links: m.nlink(),
            size: m.size(),
            modified: (m.mtime(), m.mtime_nsec()),
            changed: (m.ctime(), m.ctime_nsec()),
        }
    }
}

impl Generation {
    /// Hash fixed-width, domain-separated physical terms and the content digest.
    /// The version differs across logical names and recipient directories even
    /// if two snapshots have the same content. It carries no raw inode or path.
    fn version(&self, directory: (u64, u64), name: &str, content: &[u8]) -> String {
        let mut digest = Sha256::new();
        digest.update(b"swarm-paea-file-target-generation-v1\0");
        for n in [
            directory.0,
            directory.1,
            self.device,
            self.inode,
            u64::from(self.uid),
            u64::from(self.gid),
            u64::from(self.mode),
            self.links,
            self.size,
        ] {
            digest.update(n.to_be_bytes());
        }
        for n in [
            self.modified.0,
            self.modified.1,
            self.changed.0,
            self.changed.1,
        ] {
            digest.update(n.to_be_bytes());
        }
        digest.update(content);
        // Final variable field, after the fixed-width metadata and SHA-256.
        digest.update(name.as_bytes());
        format!("{:x}", digest.finalize())
    }
}

/// Read the generation from the actual open file without re-resolving its name.
fn generation(file: &File) -> Result<Generation, E> {
    file.metadata()
        .map(Generation::from)
        .map_err(|e| caused("paea-file-target-stat", e))
}

/// Hash the full held regular file, with memory independent of its length.
/// Report read failures with their original cause. No application size or
/// retry policy is introduced.
fn content_hash(file: &mut File) -> Result<sha2::digest::Output<Sha256>, E> {
    let mut buffer = [0; 8192];
    let mut digest = Sha256::new();
    loop {
        let count = file
            .read(&mut buffer)
            .map_err(|e| caused("paea-file-target-read", e))?;
        if count == 0 {
            return Ok(digest.finalize());
        }
        digest.update(&buffer[..count]);
    }
}

/// Observe one operator-selected file as its existing recipient account.
/// Require a canonical absolute private parent and a single private, owned,
/// single-link regular file. Reject aliases, non-regular objects and any
/// detected change to the parent/name/generation while reading. Do not write
/// state, change atime, emit document bytes or grant authority. The observation
/// is historical on return. A future effect must repeat these checks while
/// excluding other writers and holding current authority at publication.
pub fn observe_paea_file_target(parent: &Path, name: &str) -> Result<PaeaFileTargetObservation, E> {
    let canonical = parent
        .canonicalize()
        .map_err(|e| caused("paea-file-target-parent", e))?;
    if !parent.is_absolute() || canonical.as_os_str() != parent.as_os_str() {
        return Err(E::Refused("paea-file-target-parent-noncanonical"));
    }
    let directory = LocalDirectory::open(parent).map_err(E::Storage)?;
    let result = (|| {
        let identity = directory.identity().map_err(E::Storage)?;
        let mut target = directory.open_unaccessed_stream(name).map_err(E::Storage)?;
        let observation = (|| {
            let before = generation(&target)?;
            let digest = content_hash(&mut target)?;
            let current_parent = LocalDirectory::open(parent).map_err(E::Storage)?;
            let current = (|| {
                if current_parent.identity().map_err(E::Storage)? != identity {
                    return Err(E::Refused("paea-file-target-parent-changed"));
                }
                let named = current_parent
                    .open_unaccessed_stream(name)
                    .map_err(E::Storage)?;
                let checked = (|| {
                    if generation(&named)? != before || generation(&target)? != before {
                        return Err(E::Refused("paea-file-target-generation-changed"));
                    }
                    Ok(())
                })();
                finished(
                    checked,
                    LocalDirectory::close_stream(named).map_err(E::Storage),
                )
            })();
            finished(current, current_parent.close().map_err(E::Storage))?;
            Ok(PaeaFileTargetObservation {
                schema_version: 1,
                scope: "recipient-target-observation-only",
                expected_version: before.version(identity, name, &digest),
                expected_sha256: format!("{digest:x}"),
                effect: "not-established",
            })
        })();
        finished(
            observation,
            LocalDirectory::close_stream(target).map_err(E::Storage),
        )
    })();
    finished(result, directory.close().map_err(E::Storage))
}
