//! Trusted operator inputs for one delegated CLI or HTTP source.
use super::Parent;
use crate::control::Error;
use std::{
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::Arc,
};
use swarm_enrollment_config::{
    self as cfg,
    store::{self, documents::Documents},
};
use swarm_enrollment_state::{self as state, Head};

/// Private stdin v2 declaration. Never deserialize from a web request.
/// The journal and current head live in an operator-controlled directory.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Declaration {
    directory: PathBuf,
    key: [u8; 32],
    project: [u8; 32],
    id: String,
    generation: i64,
}

/// Both owners must survive the server and close after request drain.
pub struct Feed {
    parent: Arc<Parent>,
    documents: Documents,
}

/// Preserve protected file errors without granting configuration effects.
fn storage(cause: cfg::Error) -> Error {
    Error::Storage {
        cause,
        effect_unknown: false,
    }
}

impl Feed {
    /// Require a separate absolute private directory and existing 0600,
    /// single-link journal. Paths, pins, ancestry and exclusive provisioning
    /// are trusted startup inputs. No protection against hostile same-UID
    /// replacement, bind mounts or rollback of both independent sources.
    pub fn open(root: &Path, d: Declaration) -> Result<Self, Error> {
        let uid = rustix::process::geteuid().as_raw();
        let io = |e| Error::Authority(state::Error::Io(e));
        let root = root.canonicalize().map_err(io)?;
        let dir = d.directory.canonicalize().map_err(io)?;
        if dir != d.directory || dir.starts_with(&root) || root.starts_with(&dir) {
            return Err(Error::Binding);
        }
        let path = dir.join("parent.sqlite");
        let meta = path.symlink_metadata().map_err(io)?;
        if !meta.is_file()
            || meta.uid() != uid
            || meta.mode() & 0o7777 != 0o600
            || meta.nlink() != 1
        {
            return Err(Error::Binding);
        }
        let documents = Documents::open(&dir, uid).map_err(storage)?;
        match Parent::open(
            &state::Context::new(),
            &path,
            d.key,
            d.project,
            &d.id,
            d.generation,
        ) {
            Ok(parent) => Ok(Self {
                parent: Arc::new(parent),
                documents,
            }),
            Err(cause) => Err(match documents.close() {
                Ok(()) => Error::Authority(cause),
                Err(cleanup) => Error::AuthorityRefusal {
                    cause,
                    refusal: Box::new(storage(cleanup)),
                },
            }),
        }
    }

    /// Retain the same parent handle for the entire authenticated startup.
    pub fn parent(&self) -> Arc<Parent> {
        self.parent.clone()
    }

    /// Read a canonical independent checkpoint on every use. Finish the file
    /// reservation before personal authentication. A concurrent change in
    /// SQLite is caught under the parent write reservation, without adoption.
    pub fn head(&self) -> Result<Head, Error> {
        let ctx = store::Context::new();
        let guard = self.documents.reserve(&ctx).map_err(storage)?;
        let result = guard.read("head.json").and_then(|bytes| {
            let head: Head = serde_json::from_slice(&bytes).map_err(cfg::Error::Frame)?;
            if !head.valid()
                || head.sequence <= 0
                || serde_json::to_vec(&head).map_err(cfg::Error::Frame)? != bytes
            {
                return Err(cfg::Error::Head);
            }
            Ok(head)
        });
        match (result, guard.finish()) {
            (Ok(h), Ok(())) => Ok(h),
            (Err(cause), Err(cleanup)) => Err(storage(cfg::Error::Joined {
                cause: Box::new(cause),
                cleanup: Box::new(cleanup),
            })),
            (Err(e), _) | (_, Err(e)) => Err(storage(e)),
        }
    }

    /// Attempt both closes once and retain independent errors without retry.
    pub fn close(self) -> Result<(), Error> {
        let authority = self.parent.close().err();
        let storage = self.documents.close().err();
        if authority.is_some() || storage.is_some() {
            Err(Error::Close { authority, storage })
        } else {
            Ok(())
        }
    }
}
