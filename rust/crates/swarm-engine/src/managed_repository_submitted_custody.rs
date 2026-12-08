//! Durable same-filesystem displacement of an attributed submitted worker copy.
use super::{
    E, LocalDirectory, custody, hash, inside, proof, result, with_open_storage, workspace,
};
use crate::{
    Agent, EngineSettingsDocument, SubmittedWorkerCustodyObservation,
    SubmittedWorkerRetirementPlan, Work,
};
use rusqlite::{Connection, params};
use rustix::fs::{self, Mode, OFlags};
use sha2::{Digest, Sha256};
use std::{
    fs::{File, Metadata},
    os::unix::{ffi::OsStrExt, fs::MetadataExt},
    path::Path,
};

/// Use the native writer/runtime custody protocol, including the managed lane.
/// A plan is read-only. A matching intent permits deliberate replay after move.
/// The owned original stays on the same filesystem; no deletion or export occurs.
pub(crate) fn submitted_custody(
    state: &LocalDirectory,
    db: &Connection,
    work: &Work,
    agent: &Agent,
    settings: &EngineSettingsDocument,
    observation: SubmittedWorkerCustodyObservation,
    expected: Option<&SubmittedWorkerRetirementPlan>,
) -> Result<SubmittedWorkerRetirementPlan, E> {
    if db.is_autocommit() {
        return Err(E::Refused("managed-submitted-custody-transaction-required"));
    }
    with_open_storage(state, work, expected.is_some(), |storage| {
        let retained = result::verify_bound_result(storage, work, agent, settings)?;
        if (
            retained.commit.as_str(),
            retained.report_sha256.as_str(),
            retained.report_path.as_str(),
        ) != (
            &*observation.result_commit,
            &*observation.report_sha256,
            &*observation.report_path,
        ) {
            return Err(E::Refused("managed-submitted-custody-result-mismatch"));
        }
        let mut attribution = proof(storage, &format!("native-worker-{}.json", agent.id))?;
        let original = Path::new(&attribution.path)
            .file_name()
            .and_then(|p| p.to_str())
            .ok_or(E::Refused("managed-submitted-custody-copy-name"))?
            .to_owned();
        let stem = custody::retirement_stem(&agent.task_id, &agent.id);
        let archive = format!("{stem}.copy");
        let intent = format!("{stem}.intent");
        let receipt = format!("{stem}.receipt");
        check_dependencies(db, work, agent, &attribution.path)?;
        inside(
            storage
                .child("copies", false)
                .map_err(|e| E::caused("managed-worker-copies-open", e))?,
            |copies| {
                let names = copies
                    .names()
                    .map_err(|e| E::caused("managed-worker-copies-list", e))?;
                let exists = |name: &str| names.iter().any(|entry| entry == name.as_bytes());
                let (active, moved, begun, recorded) = (
                    exists(&original),
                    exists(&archive),
                    exists(&intent),
                    exists(&receipt),
                );
                let prefix = format!(".retire-{}-", hash(agent.task_id.as_bytes()));
                for sibling in &names {
                    if sibling == intent.as_bytes()
                        || !sibling.starts_with(prefix.as_bytes())
                        || !sibling.ends_with(b".intent")
                    {
                        continue;
                    }
                    let sibling = std::str::from_utf8(sibling)
                        .map_err(|e| E::caused("managed-worker-custody-marker-encoding", e))?;
                    let sibling_receipt =
                        format!("{}.receipt", sibling.trim_end_matches(".intent"));
                    if !exists(&sibling_receipt)
                        || read_marker(copies, sibling)? != read_marker(copies, &sibling_receipt)?
                    {
                        return Err(E::Refused("managed-worker-custody-incomplete"));
                    }
                }
                if active == moved || moved && !begun || recorded && !moved {
                    return Err(E::Refused("managed-submitted-custody-inconsistent"));
                }
                if expected.is_none() && begun {
                    return Err(E::Refused("managed-submitted-custody-replay-required"));
                }
                if moved {
                    attribution.path = Path::new(&attribution.path)
                        .with_file_name(&archive)
                        .to_str()
                        .ok_or(E::Refused("managed-submitted-custody-copy-name"))?
                        .to_owned();
                }
                workspace(&attribution, work, settings, false)?;
                let (copy_identity, inventory_sha256) =
                    inventory(copies, if moved { &archive } else { &original })?;
                let actual = SubmittedWorkerRetirementPlan {
                    schema_version: 1,
                    observation,
                    copy_identity,
                    inventory_sha256,
                    archive_name: archive.clone(),
                };
                let Some(expected) = expected else {
                    return Ok(actual);
                };
                if &actual != expected {
                    return Err(E::Refused("managed-submitted-custody-plan-stale"));
                }
                let bytes = crate::encode_model(expected)
                    .map_err(|e| E::caused("managed-submitted-custody-encode", e))?;
                check_or_publish(copies, &intent, begun, &bytes)?;
                if !moved {
                    copies
                        .rename_from(copies, &original, &archive)
                        .map_err(|e| E::caused("managed-submitted-custody-rename", e))?;
                }
                (|| {
                    let after = inventory(copies, &archive)?;
                    if after != (actual.copy_identity, actual.inventory_sha256.clone()) {
                        return Err(E::Refused("managed-submitted-custody-archive-changed"));
                    }
                    check_or_publish(copies, &receipt, recorded, &bytes)?;
                    Ok(actual)
                })()
                .map_err(|cause| {
                    E::caused("managed-submitted-custody-moved-reconcile-required", cause)
                })
            },
        )
    })
}

/// Refuse known native readers/writers of this workspace under the caller SQL
/// snapshot. The managed lane separately excludes cooperating filesystem readers.
fn check_dependencies(db: &Connection, work: &Work, agent: &Agent, copy: &str) -> Result<(), E> {
    crate::agent_launch::guards_owned(db, &work.id, &agent.task_id, copy, Some(&agent.id))?;
    let overlap = crate::agent_launch::query(
        db,
        "SELECT 1 FROM main.managed_attempts WHERE agent_id<>?1 AND
        (path=?2 OR instr(path,rtrim(?2,'/')||'/')=1 OR instr(?2,rtrim(path,'/')||'/')=1) LIMIT 1",
        params![agent.id, copy],
        |rows| Ok(rows.next()?.is_some()),
    )?;
    if overlap {
        return Err(E::Refused("managed-submitted-custody-referenced"));
    }
    for turn in crate::workspace_turn::read(db)
        .map_err(|e| E::caused("managed-submitted-custody-queue-read", e))?
    {
        if turn.state != crate::workspace_turn::TurnState::Released
            && ((turn.work_id == work.id && turn.task_id == agent.task_id)
                || crate::workspace_turn::overlaps(&turn.workspace, copy))
        {
            return Err(E::Refused("managed-submitted-custody-queued"));
        }
    }
    Ok(())
}

/// Read an owned marker; missing or untrusted bytes retain their storage cause.
fn read_marker(copies: &LocalDirectory, marker: &str) -> Result<Vec<u8>, E> {
    copies
        .read(marker)
        .map_err(|e| E::caused("managed-submitted-custody-marker-read", e))
}

/// Publish once, or check and resync the identical receipt/intent on replay.
fn check_or_publish(
    copies: &LocalDirectory,
    marker: &str,
    exists: bool,
    bytes: &[u8],
) -> Result<(), E> {
    if exists {
        if read_marker(copies, marker)? != bytes {
            return Err(E::Refused("managed-submitted-custody-marker-mismatch"));
        }
        copies
            .synchronize_existing(marker)
            .map_err(|e| E::caused("managed-submitted-custody-marker-sync", e))
    } else {
        copies
            .publish_new_with_fault(
                marker,
                bytes,
                crate::local_storage::AtomicStorageFault::None,
            )
            .map_err(|e| E::caused("managed-submitted-custody-marker-publish", e))
    }
}

/// Hash an owned directory, including ignored entries and Git admin files.
/// Symlinks, external hardlinks, special files and other devices refuse. This
/// is a rechecked observation under cooperation, not a same-UID sandbox.
fn inventory(parent: &LocalDirectory, name: &str) -> Result<((u64, u64), String), E> {
    inside(
        parent
            .child(name, false)
            .map_err(|e| E::caused("managed-submitted-custody-copy-open", e))?,
        |dir| {
            let identity = dir
                .identity()
                .map_err(|e| E::caused("managed-submitted-custody-copy-identity", e))?;
            let mut digest = Sha256::new();
            hash_directory(dir, identity.0, &mut digest)?;
            Ok((identity, format!("{:x}", digest.finalize())))
        },
    )
}

/// Walk using owned directory descriptors. Type, mode, UID/GID, mtime, xattrs
/// and content enter a length-framed hash. Directory ctime is excluded because
/// the supported rename changes it. Read/type/attribute errors refuse.
fn hash_directory(dir: &LocalDirectory, device: u64, digest: &mut Sha256) -> Result<(), E> {
    let io = |e: std::io::Error| E::caused("managed-submitted-custody-inventory", e);
    let opened = File::open(dir.process_path()).map_err(io)?;
    digest.update(b"D");
    metadata(&opened, &opened.metadata().map_err(io)?, device, digest)?;
    let mut names = dir
        .names_owned()
        .map_err(|e| E::caused("managed-submitted-custody-list", e))?;
    names.sort();
    for raw in names {
        if raw == b"." || raw == b".." {
            continue;
        }
        let name = std::str::from_utf8(&raw)
            .map_err(|e| E::caused("managed-submitted-custody-name", e))?;
        frame(digest, &raw);
        let path = dir.process_path().join(name);
        let info = std::fs::symlink_metadata(&path).map_err(io)?;
        if info.is_dir() {
            inside(
                LocalDirectory::open_owned(&path)
                    .map_err(|e| E::caused("managed-submitted-custody-child", e))?,
                |sub| {
                    if sub
                        .owned_identity()
                        .map_err(|e| E::caused("managed-submitted-custody-child-identity", e))?
                        != (info.dev(), info.ino())
                    {
                        return Err(E::Refused("managed-submitted-custody-entry-changed"));
                    }
                    hash_directory(sub, device, digest)
                },
            )?;
        } else if info.is_file() && info.nlink() == 1 {
            let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
            let fd = fs::open(&path, flags, Mode::empty())
                .map_err(|e| E::caused("managed-submitted-custody-file", e))?;
            let mut file = File::from(fd);
            let before = file.metadata().map_err(io)?;
            if !before.is_file()
                || before.nlink() != 1
                || before.uid() != nix::unistd::geteuid().as_raw()
                || before.ino() != info.ino()
                || before.dev() != info.dev()
            {
                return Err(E::Refused("managed-submitted-custody-entry-changed"));
            }
            digest.update(b"F");
            metadata(&file, &before, device, digest)?;
            digest.update(before.len().to_le_bytes());
            let mut content = Sha256::new();
            std::io::copy(&mut file, &mut content).map_err(io)?;
            digest.update(content.finalize());
            let after = file.metadata().map_err(io)?;
            if (after.len(), after.ctime(), after.ctime_nsec())
                != (before.len(), before.ctime(), before.ctime_nsec())
            {
                return Err(E::Refused("managed-submitted-custody-entry-changed"));
            }
            LocalDirectory::close_stream(file)
                .map_err(|e| E::caused("managed-submitted-custody-file-close", e))?;
        } else {
            return Err(E::Refused("managed-submitted-custody-entry-unsupported"));
        }
    }
    digest.update(b"E");
    LocalDirectory::close_stream(opened)
        .map_err(|e| E::caused("managed-submitted-custody-directory-close", e))
}

/// Hash POSIX metadata and Linux extended attributes, refusing foreign mounts.
fn metadata(file: &File, info: &Metadata, device: u64, digest: &mut Sha256) -> Result<(), E> {
    if info.dev() != device {
        return Err(E::Refused("managed-submitted-custody-device"));
    }
    for field in [
        u64::from(info.mode()),
        u64::from(info.uid()),
        u64::from(info.gid()),
        info.mtime() as u64,
        info.mtime_nsec() as u64,
    ] {
        digest.update(field.to_le_bytes());
    }
    // Linux XATTR_LIST_MAX and XATTR_SIZE_MAX are each 64 KiB.
    let mut raw = vec![0u8; 65536];
    let mut value = vec![0u8; 65536];
    let len = fs::flistxattr(file, raw.as_mut_slice())
        .map_err(|e| E::caused("managed-submitted-custody-xattrs", e))?;
    let mut names: Vec<_> = raw[..len]
        .split(|b| *b == 0)
        .filter(|name| !name.is_empty())
        .collect();
    names.sort_unstable();
    digest.update((names.len() as u64).to_le_bytes());
    for name in names {
        let name = std::ffi::OsStr::from_bytes(name);
        let size = fs::fgetxattr(file, name, value.as_mut_slice())
            .map_err(|e| E::caused("managed-submitted-custody-xattr", e))?;
        frame(digest, name.as_bytes());
        frame(digest, &value[..size]);
    }
    Ok(())
}

/// Keep arbitrary path and attribute bytes unambiguous in the stream.
fn frame(digest: &mut Sha256, value: &[u8]) {
    digest.update((value.len() as u64).to_le_bytes());
    digest.update(value);
}
