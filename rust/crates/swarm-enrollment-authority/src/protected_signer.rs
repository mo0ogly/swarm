//! Private startup-only key custody: the classical Ed25519 seed and the
//! two-seed Ed25519+ML-DSA-65 hybrid pair. This is key custody, not current
//! human/account authority, a service, OS confinement or a signing endpoint.
use ed25519_dalek::{SigningKey, VerifyingKey};
use rustix::fs::{self as unix, FileType, Mode, OFlags};
use std::{
    error::Error as StdError,
    ffi::OsStr,
    fmt,
    fs::File,
    io::Read,
    path::{Component, Path},
};
use subtle::ConstantTimeEq;
use swarm_hybrid_signature::{
    Error as HybridCryptoError, SigningKey as HybridSigningKey, VerifyingKey as HybridVerifyingKey,
};
use zeroize::Zeroizing;
/// Actual IO phase; no path, key or secret is formatted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Open,
    Stat,
    Read,
    FileClose,
    DirectoryClose,
}
/// Safe refusal with typed causes and all independent close failures retained.
/// source() selects the primary; Joined.cleanup must also be examined.
pub enum Error {
    Path,
    Encoding,
    Binding,
    /// The expected hybrid public key itself is not a complete, valid hybrid
    /// key. Refused before any private IO; the typed crypto cause of the
    /// hybrid primitive is retained and never carries key or path bytes.
    HybridBinding(HybridCryptoError),
    Storage(swarm_enrollment_config::Error),
    Io {
        stage: Stage,
        cause: std::io::Error,
    },
    Joined {
        cause: Box<Error>,
        cleanup: Box<Error>,
    },
}
impl Error {
    /// Stable safe category. No secret/path/OS error text is included.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Path => "path",
            Self::Encoding => "encoding",
            Self::Binding => "binding",
            Self::HybridBinding(_) => "hybrid-binding",
            Self::Storage(e) => e.code(),
            Self::Io { stage, .. } => match stage {
                Stage::Open => "open",
                Stage::Stat => "stat",
                Stage::Read => "read",
                Stage::FileClose | Stage::DirectoryClose => "close",
            },
            Self::Joined { cause, .. } => cause.code(),
        }
    }
}
impl fmt::Display for Error {
    /// Keep even nested IO diagnostics private; typed causes remain inspectable.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "protected signing key: {}", self.code())
    }
}
impl fmt::Debug for Error {
    /// Ordinary debug is as redacted as Display.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}
impl StdError for Error {
    /// Primary cause only. HybridBinding keeps the typed crypto cause; Joined
    /// keeps its independent cleanup as structured data.
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        match self {
            Self::Storage(e) => Some(e),
            Self::HybridBinding(e) => Some(e),
            Self::Io { cause, .. } => Some(cause),
            Self::Joined { cause, .. } => Some(cause.as_ref()),
            _ => None,
        }
    }
}
/// Owned, non-clonable/non-serializable key snapshot. No seed export or public
/// arbitrary-signing method. Drop uses dalek's explicitly enabled zeroize feature;
/// compiler/OS copies, swap/disk and hostile same-UID access are not confined.
pub struct ProtectedSigner {
    key: SigningKey,
}
impl ProtectedSigner {
    /// Internal trusted lifecycle borrow only. No public signing-key/seed export or
    /// arbitrary-signing endpoint is created; caller still verifies signed context.
    pub(crate) fn signing_key(&self) -> &SigningKey {
        &self.key
    }
    /// Public identity of the loaded snapshot, not proof of current authorization.
    /// Later file changes do not rotate an already loaded signer.
    pub fn public_key(&self) -> [u8; 32] {
        self.key.verifying_key().to_bytes()
    }
}
impl fmt::Debug for ProtectedSigner {
    /// Never print key material, including public installation identity.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ProtectedSigner { <private key> }")
    }
}
/// Owned, non-clonable/non-serializable hybrid key snapshot holding both
/// private halves. Deliberately no `Debug` at all — not even a redacted form —
/// so the successful signer cannot be printed, logged or serialized by
/// accident. The v2 proposal consumer borrows the key internally only
/// under its exact grant reservation. No public key-borrow API. Drop zeroizes both underlying keys (dalek zeroize feature and
/// the ml-dsa key drop); compiler/OS copies, swap/disk and hostile same-UID
/// access are not confined by this type.
pub struct ProtectedHybridSigner {
    key: HybridSigningKey,
}
impl ProtectedHybridSigner {
    /// Borrow both halves inside the trusted v2 proposal consumer. The
    /// caller checks the exact active grant and verifies before release.
    pub(crate) fn signing_key(&self) -> &HybridSigningKey {
        &self.key
    }

    /// Full public identity of the loaded snapshot: exactly
    /// swarm_hybrid_signature::PUBLIC_KEY_BYTES bytes, Ed25519 half then
    /// ML-DSA-65 half. Identity is not proof of current authorization, and
    /// later file changes do not rotate an already loaded signer.
    pub fn public_key(&self) -> Vec<u8> {
        self.key.verifying_key().to_bytes()
    }
}
/// Preserve primary and cleanup without ever converting a failed close to success.
fn combined<T>(result: Result<T, Error>, cleanup: Result<(), Error>) -> Result<T, Error> {
    match (result, cleanup) {
        (r, Ok(())) => r,
        (Ok(_), Err(e)) => Err(e),
        (Err(cause), Err(cleanup)) => Err(Error::Joined {
            cause: Box::new(cause),
            cleanup: Box::new(cleanup),
        }),
    }
}
/// Retain exact OS cause without embedding private paths or bytes in diagnostics.
fn io(stage: Stage, cause: impl Into<std::io::Error>) -> Error {
    Error::Io {
        stage,
        cause: cause.into(),
    }
}
/// Check actual open regular0600single-link/current-euid inode and current name.
/// Directory is separately validated before and after read. No pathname adoption.
fn checked_file(dir: &File, file: &File, name: &OsStr, uid: u32) -> Result<unix::Stat, Error> {
    let s = unix::fstat(file).map_err(|e| io(Stage::Stat, e))?;
    let named =
        unix::statat(dir, name, unix::AtFlags::SYMLINK_NOFOLLOW).map_err(|e| io(Stage::Stat, e))?;
    if FileType::from_raw_mode(s.st_mode) != FileType::RegularFile
        || s.st_mode & 0o7777 != 0o600
        || s.st_uid != uid
        || s.st_nlink != 1
        || s.st_dev != named.st_dev
        || s.st_ino != named.st_ino
    {
        return Err(Error::Path);
    }
    // 32 bytes is the raw seed format of each supported source, not an operator limit.
    if s.st_size != 32 {
        return Err(Error::Encoding);
    }
    Ok(s)
}
/// Recheck the retained directory's actual owner/type/mode after reading. The
/// last pathname's ancestors and hostile same-UID processes are not confined.
fn checked_directory(dir: &File, uid: u32) -> Result<(), Error> {
    let s = unix::fstat(dir).map_err(|e| io(Stage::Stat, e))?;
    if FileType::from_raw_mode(s.st_mode) != FileType::Directory
        || s.st_mode & 0o7777 != 0o700
        || s.st_uid != uid
    {
        return Err(Error::Path);
    }
    Ok(())
}
/// Unit-only phase failures/substitution, per custody source: index 0 is the
/// classical/first source, index 1 the hybrid second source. Normal build is
/// zero-sized, no public fixture surface or production fault activation/
/// environment option.
#[derive(Default)]
struct Hooks {
    #[cfg(test)]
    fail: u32,
    #[cfg(test)]
    after_read: Option<std::sync::Arc<dyn Fn()>>,
    #[cfg(test)]
    before_read: Option<std::sync::Arc<dyn Fn()>>,
    /// Pair-only second-source twins; never set by the classical loader.
    #[cfg(test)]
    fail_second: u32,
    #[cfg(test)]
    after_read_second: Option<std::sync::Arc<dyn Fn()>>,
    #[cfg(test)]
    before_read_second: Option<std::sync::Arc<dyn Fn()>>,
}
impl Hooks {
    /// Fixture EIO after actual closes; never skip/duplicate close on a reused
    /// FD. `source` selects the fault mask and substitution hooks (0 = first
    /// source, 1 = second).
    fn check(&self, stage: Stage, source: usize) -> Result<(), Error> {
        #[cfg(test)]
        {
            let fail = if source == 0 {
                self.fail
            } else {
                self.fail_second
            };
            let (before_read, after_read) = if source == 0 {
                (&self.before_read, &self.after_read)
            } else {
                (&self.before_read_second, &self.after_read_second)
            };
            if stage == Stage::Read {
                if let Some(f) = before_read {
                    f()
                }
            }
            if stage == Stage::Stat {
                if let Some(f) = after_read {
                    f()
                }
            }
            let bit = match stage {
                Stage::Read => 1,
                Stage::Stat => 2,
                Stage::FileClose => 4,
                Stage::DirectoryClose => 8,
                _ => 0,
            };
            if fail & bit != 0 {
                return Err(io(stage, std::io::Error::from_raw_os_error(5)));
            }
        }
        let _ = (stage, source);
        Ok(())
    }
}
/// Consume each owned descriptor exactly once, preserving actual and independent
/// post-close fixture failures. Never retry EINTR or a possibly reused FD.
/// `source` selects the unit-only fault mask.
fn close(file: File, stage: Stage, hooks: &Hooks, source: usize) -> Result<(), Error> {
    let actual = nix::unistd::close(file)
        .map_err(|e| io(stage, std::io::Error::from_raw_os_error(e as i32)));
    combined(actual, hooks.check(stage, source))
}
/// Startup path shape only: absolute, root/normal components, no "." segment.
/// Paths and pins come from trusted startup configuration, never from
/// requests, and are never looked up or generated here.
fn check_path(path: &Path) -> Result<(), Error> {
    if !path.is_absolute()
        || path
            .components()
            .any(|c| !matches!(c, Component::RootDir | Component::Normal(_)))
        || path
            .as_os_str()
            .as_encoded_bytes()
            .split(|b| *b == b'/')
            .any(|p| p == b".")
    {
        return Err(Error::Path);
    }
    Ok(())
}
/// One acquired custody source, recorded before any operation that can fail:
/// the retained directory descriptor, the file descriptor once opened, and
/// the pre-read inode snapshot once checked.
struct Guarded {
    dir: File,
    file: Option<File>,
    before: Option<unix::Stat>,
}
/// Shared actual custody/read path for one classical source or the two hybrid
/// sources. Goal: read exactly one 32-byte raw seed per source under every
/// retained guard and hand all seeds to `bind` while every descriptor is
/// still alive. Inputs: (parent, file name) per source, unit-only hooks, and
/// a binder doing the identity/pin check. Preconditions: paths are already
/// shape-checked; the caller owns pin validation. Sequence: open every private
/// directory and file NOFOLLOW/NONBLOCK and pre-check every file
/// (regular0600, current euid, single link, descriptor/name equality, exact
/// size) before any private byte is read, recording each descriptor the
/// moment it is owned; refuse two sources that are one inode (pair aliasing);
/// then read each seed once into a Zeroizing buffer, refusing any extra byte;
/// then recheck every directory and file after ALL reads with mtime/ctime
/// compared to the pre-read snapshot, so mutating the first source while the
/// second is read is refused; then run `bind`. Outputs: whatever `bind`
/// returns. Errors: Path, Encoding (wrong size, extra byte, identical
/// halves), Storage, Io per stage, or the binder's — every acquired
/// descriptor is still closed exactly once and independent close failures
/// are retained in Error::Joined, with any successful key discarded
/// (zeroized on drop) instead of returned. Effects/limits: no retry and no
/// EINTR retry, no empty fallback; refusing identical seed halves is misuse
/// detection and never proof of independent entropy; this is a snapshot,
/// not OS confinement.
fn guarded_sources<T>(
    sources: &[(&Path, &OsStr)],
    hooks: &Hooks,
    bind: impl FnOnce(&[Zeroizing<[u8; 32]>]) -> Result<T, Error>,
) -> Result<T, Error> {
    let uid = rustix::process::geteuid().as_raw();
    let mut opened: Vec<Guarded> = Vec::with_capacity(sources.len());
    let result = (|| -> Result<T, Error> {
        // Acquire and pre-check every source before any private byte is read;
        // each descriptor is recorded the moment it is owned, so every early
        // return below still closes it exactly once.
        for (index, &(parent, name)) in sources.iter().enumerate() {
            let dir = swarm_enrollment_config::store::open_private_directory(parent, uid)
                .map_err(Error::Storage)?;
            opened.push(Guarded {
                dir,
                file: None,
                before: None,
            });
            let fd = unix::openat(
                &opened[index].dir,
                name,
                OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NONBLOCK | OFlags::NOFOLLOW,
                Mode::empty(),
            )
            .map_err(|e| io(Stage::Open, e))?;
            opened[index].file = Some(File::from(fd));
            let before = checked_file(
                &opened[index].dir,
                opened[index].file.as_ref().expect("recorded above"),
                name,
                uid,
            )?;
            opened[index].before = Some(before);
        }
        // Pair misuse: the two sources must be distinct files, not one inode
        // under two pathnames (an identical pathname is refused earlier).
        if opened.len() == 2 {
            let a = opened[0].before.as_ref().expect("prechecked");
            let b = opened[1].before.as_ref().expect("prechecked");
            if a.st_dev == b.st_dev && a.st_ino == b.st_ino {
                return Err(Error::Path);
            }
        }
        // Read each seed exactly once; buffers are Zeroizing and the single
        // extra byte proves the exact 32-byte format without being retained.
        let mut seeds: Vec<Zeroizing<[u8; 32]>> = Vec::with_capacity(opened.len());
        for index in 0..opened.len() {
            let mut seed = Zeroizing::new([0u8; 32]);
            let mut extra = Zeroizing::new([0u8; 1]);
            hooks.check(Stage::Read, index)?;
            let file = opened[index].file.as_mut().expect("prechecked");
            file.read_exact(seed.as_mut())
                .map_err(|e| io(Stage::Read, e))?;
            if file.read(extra.as_mut()).map_err(|e| io(Stage::Read, e))? != 0 {
                return Err(Error::Encoding);
            }
            hooks.check(Stage::Stat, index)?;
            seeds.push(seed);
        }
        // Pair misuse: identical halves are refused as an obvious caller
        // error. Comparing seeds never establishes entropy independence.
        if seeds.len() == 2 && bool::from(seeds[0].as_slice().ct_eq(seeds[1].as_slice())) {
            return Err(Error::Encoding);
        }
        // Recheck every retained directory and file after ALL reads, so a
        // first source mutated while the second is read is refused here.
        for (index, &(_, name)) in sources.iter().enumerate() {
            checked_directory(&opened[index].dir, uid)?;
            let after = checked_file(
                &opened[index].dir,
                opened[index].file.as_ref().expect("prechecked"),
                name,
                uid,
            )?;
            let before = opened[index].before.as_ref().expect("prechecked");
            if before.st_mtime != after.st_mtime
                || before.st_mtime_nsec != after.st_mtime_nsec
                || before.st_ctime != after.st_ctime
                || before.st_ctime_nsec != after.st_ctime_nsec
            {
                return Err(Error::Path);
            }
        }
        // Identity/pin binding happens while every descriptor is still alive.
        bind(&seeds)
    })();
    // Close every acquired descriptor exactly once, each file before its own
    // directory, on success and on every failure path alike; independent
    // close failures are retained, never retried, never turned into success.
    let mut closed = Ok(());
    for (index, guard) in opened.into_iter().enumerate() {
        if let Some(file) = guard.file {
            closed = combined(closed, close(file, Stage::FileClose, hooks, index));
        }
        closed = combined(
            closed,
            close(guard.dir, Stage::DirectoryClose, hooks, index),
        );
    }
    combined(result, closed)
}
/// Load exactly32raw seed bytes from an existing absolute private startup path,
/// with independently pinned public key. Opens no/create/write/SQLite/lock files.
/// Shared private-directory loader walks all existing ancestors without symlinks,
/// requires root/service ownership and no group/other writes except root-sticky
/// ancestors. Final parent0700euid and regular0600single-link file are checked on
/// owned descriptors; parent and current named file rechecked after read. All
/// descriptors close before success, all close failures remain structured.
/// Owned read buffers and dalek key drop zeroize. No real key generation, human
/// presence, current authorization, same-UID/OS confinement or durable key
/// rotation is established. Caller must protect ancestor resolution and supply
/// the path/pin outside requests; ancestor checks are not OS confinement. This is
/// a snapshot until dropped/reloaded.
pub fn load(path: &Path, expected_public_key: [u8; 32]) -> Result<ProtectedSigner, Error> {
    load_inner(path, expected_public_key, &Hooks::default())
}
/// Classical single-source loader on the shared guarded path, with unit-only
/// faults. Validation (pin, path) precedes key construction; closing failure
/// discards/zeroizes any successful key snapshot. Semantics, typed causes and
/// hook stages are unchanged.
fn load_inner(path: &Path, expected: [u8; 32], hooks: &Hooks) -> Result<ProtectedSigner, Error> {
    VerifyingKey::from_bytes(&expected).map_err(|_| Error::Binding)?;
    check_path(path)?;
    let parent = path.parent().ok_or(Error::Path)?;
    let name = path.file_name().ok_or(Error::Path)?;
    guarded_sources(&[(parent, name)], hooks, |seeds| {
        let key = SigningKey::from_bytes(&seeds[0]);
        if key.verifying_key().to_bytes() != expected {
            return Err(Error::Binding);
        }
        Ok(ProtectedSigner { key })
    })
}
/// Load the two raw 32-byte seed halves (Ed25519 then ML-DSA-65) of one hybrid
/// signing key from two existing absolute private startup paths, with the full
/// hybrid public key pinned independently.
///
/// Goal: place both private halves in memory for a trusted startup consumer
/// under every guard of the classical loader, applied to each source. Inputs:
/// two paths plus the full expected public bytes, supplied by trusted startup
/// configuration, never by a request, never looked up or generated here.
/// Preconditions: `expected_public_key` must already be a valid hybrid public
/// key, checked by the existing swarm_hybrid_signature::VerifyingKey::
/// from_bytes before any private IO, so a wrong length, an invalid encoding or
/// a weak Ed25519 half is refused with the typed crypto cause (Error::HybridBinding) and no
/// file is even opened; both paths must be absolute plain names; the two
/// sources must be distinct files (same pathname refused before IO, same
/// device/inode refused after opening, hard and symbolic links refused by the
/// per-source checks). Outputs: a ProtectedHybridSigner whose full public
/// bytes equal the pin. Errors: HybridBinding (typed cause), Path, Encoding
/// (wrong size, extra byte, identical halves), Binding when the loaded pair
/// does not match the pin, Storage, Io per stage, and Joined when any close
/// also failed; missing, invalid or mismatched halves are always refused,
/// with no classical fallback. Effects: reads each file once, keeps every
/// acquired descriptor alive through both reads, all rechecks and pin
/// binding, then closes each exactly once even after failures; a failed
/// close discards the key (zeroized on drop) and never returns it, without
/// EINTR retry. Limits: the existing from_seeds is used directly on the two
/// provided seeds — no generation, no KDF, no new domain; refusing identical
/// halves, like distinct values/inodes, is never proof of independent
/// entropy; the result is an in-memory snapshot, not OS confinement:
/// compiler/OS copies, swap/disk and hostile same-UID access stay outside
/// erasure.
pub fn load_hybrid(
    ed_path: &Path,
    ml_dsa_path: &Path,
    expected_public_key: &[u8],
) -> Result<ProtectedHybridSigner, Error> {
    load_hybrid_inner(ed_path, ml_dsa_path, expected_public_key, &Hooks::default())
}
/// Pair-specific validation (typed pin, both path shapes, pathname aliasing)
/// before the shared guarded path; then the two provided raw seeds go
/// directly into the existing from_seeds and the derived full public bytes
/// must equal the pin. Unit-only hooks, never a production surface.
fn load_hybrid_inner(
    ed_path: &Path,
    ml_dsa_path: &Path,
    expected: &[u8],
    hooks: &Hooks,
) -> Result<ProtectedHybridSigner, Error> {
    HybridVerifyingKey::from_bytes(expected).map_err(Error::HybridBinding)?;
    check_path(ed_path)?;
    check_path(ml_dsa_path)?;
    if ed_path.as_os_str() == ml_dsa_path.as_os_str() {
        return Err(Error::Path);
    }
    let ed_parent = ed_path.parent().ok_or(Error::Path)?;
    let ed_name = ed_path.file_name().ok_or(Error::Path)?;
    let pq_parent = ml_dsa_path.parent().ok_or(Error::Path)?;
    let pq_name = ml_dsa_path.file_name().ok_or(Error::Path)?;
    guarded_sources(
        &[(ed_parent, ed_name), (pq_parent, pq_name)],
        hooks,
        |seeds| {
            let key = HybridSigningKey::from_seeds(&seeds[0], &seeds[1]);
            if key.verifying_key().to_bytes() != expected {
                return Err(Error::Binding);
            }
            Ok(ProtectedHybridSigner { key })
        },
    )
}
#[cfg(test)]
mod tests;
