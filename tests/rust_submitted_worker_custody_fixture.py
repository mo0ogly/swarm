#!/usr/bin/env python3
"""Exercise a proposed custody sequence only on a newly created inert Swarm fixture.

The CLI creates and submits the real fixture attempt. The filesystem sequence is
a test prototype. It does not provide an engine operation, live reader exclusion,
installation or permission to retire the user's copy.
"""
import argparse
import fcntl
import hashlib
import os
import stat
import subprocess
from pathlib import Path

import rust_agent_model_route as fixture
import rust_managed_manual_worker as worker
from rust_managed_repository_bootstrap import git


DAT = "docs/DAT-submitted-custody.md"
DAT_BYTES = b"Submitted worker custody fixture: retained DAT.\n"


class Refused(Exception):
    """Preserve the specific prerequisite that refused a fixture operation."""


def sha(path):
    """Hash a closed, regular fixture file from its actual bytes."""
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def identity(path):
    """Return an observed device and inode without following its final component."""
    info = path.lstat()
    return info.st_dev, info.st_ino


def sync_directory(path):
    """Sync a directory after publishing an entry in the owned fixture."""
    fd = os.open(path, os.O_DIRECTORY | os.O_NOFOLLOW)
    try:
        os.fsync(fd)
    finally:
        os.close(fd)


def inventory(directory):
    """Bind fixture paths, bytes and restorable metadata. Reject special entries.

    The fixture creates its own ordinary Git copy. Symlinks and hardlinks are
    outside this prototype and are explicit refusals, as are foreign devices.
    """
    device, _ = identity(directory)
    result = {}
    for path in (directory, *sorted(directory.rglob("*"))):
        info = path.lstat()
        if info.st_dev != device:
            raise Refused("fixture-foreign-device")
        relative = "." if path == directory else path.relative_to(directory).as_posix()
        item = {
            "mode": stat.S_IMODE(info.st_mode),
            "uid": info.st_uid,
            "gid": info.st_gid,
            "mtime_ns": info.st_mtime_ns,
            "xattrs": {
                name: os.getxattr(path, name, follow_symlinks=False).hex()
                for name in sorted(os.listxattr(path, follow_symlinks=False))
            },
        }
        if stat.S_ISDIR(info.st_mode):
            item["kind"] = "directory"
        elif stat.S_ISREG(info.st_mode) and info.st_nlink == 1:
            item.update(kind="file", sha256=sha(path))
        else:
            raise Refused("fixture-entry-not-supported")
        result[relative] = item
    return result


def archive(source, output):
    """Create and sync a POSIX archive of the fixture copy without moving it."""
    with output.open("xb") as stream:
        subprocess.run([
            "tar", "--create", "--format=pax", "--acls", "--xattrs",
            "--xattrs-include=*", "--numeric-owner",
            "--directory", str(source.parent), "--file=-", "--", source.name,
        ], stdout=stream, check=True)
        stream.flush()
        os.fsync(stream.fileno())
    sync_directory(output.parent)
    return sha(output)


def restore(output, expected_hash, directory, original_name):
    """Extract the unchanged archive built by this fixture into an empty destination."""
    if sha(output) != expected_hash:
        raise Refused("fixture-archive-digest-changed")
    directory.mkdir(mode=0o700, exist_ok=False)
    subprocess.run([
        "tar", "--extract", "--acls", "--xattrs", "--xattrs-include=*",
        "--numeric-owner", "--same-permissions", "--directory", str(directory),
        "--file", str(output),
    ], check=True)
    return directory / original_name


def expect_refusal(action, code):
    """Record only the selected refusal, without letting other failures pass."""
    try:
        action()
    except Refused as error:
        assert str(error) == code, error
    else:
        raise AssertionError(f"expected {code}")


def run(binary, profile, out):
    """Qualify a filesystem sequence against one newly submitted native fixture."""
    out.mkdir(mode=0o700, exist_ok=False)
    proof, f = worker.run(
        binary, profile, out / "native", retain_handoff=True, return_fixture=True,
        source_entries={DAT: DAT_BYTES},
    )
    assert Path(proof["root"]) == f.root and f.root.name.startswith("swarm-model83-")
    snapshot = f.snapshot()
    work = snapshot[0]
    task = next(row for row in work["tasks"] if row["id"] == "task")
    assert task["status"] == "submitted"
    repo = Path(work["planning"]["repository"]["storage"])
    assert repo.resolve().is_relative_to(f.root / ".swarm")
    copy = repo / "copies/task-1"
    moved = copy.with_name("task-1.fixture-retired")
    assert copy.resolve() == copy and not moved.exists()
    report = repo / "results/session/report.md"
    report_bytes = report.read_bytes()
    bare = repo / "repository.git"
    ref = "refs/swarm/attempts/session"
    commit = git(bare, "rev-parse", ref).decode().strip()
    assert git(bare, "show", commit + ":docs/task.md") == report_bytes
    assert git(bare, "show", commit + ":" + DAT) == DAT_BYTES
    worker_head = git(copy, "rev-parse", "HEAD").decode().strip()
    assert worker_head != commit

    tracked = copy / "tracked.txt"
    tracked.chmod(0o640)
    os.setxattr(tracked, "user.swarm.fixture", b"custody")
    original_identity = identity(copy)
    entries = inventory(copy)
    package = out / "copy.tar"
    package_hash = archive(copy, package)
    assert inventory(copy) == entries
    witness = restore(package, package_hash, out / "verification", copy.name)
    assert inventory(witness) == entries and identity(witness) != original_identity
    plan = {
        "revision": work["revision"], "work": work["id"], "attempt": task["attempts"][-1],
        "result_commit": commit, "source_identity": original_identity,
        "source_git_identity": identity(copy / ".git"),
        "report_sha256": fixture.digest(report_bytes), "dat_sha256": fixture.digest(DAT_BYTES),
        "package_sha256": package_hash, "inventory": entries,
    }
    intent, receipt = out / "intent.json", out / "receipt.json"
    lock_path = out / "fixture-reader.lock"

    def retire(expected_revision, *, interrupt_after_move=False):
        """Apply or resume the fixture move after rechecking its exact observations."""
        with lock_path.open("a+b") as lock:
            try:
                fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError as error:
                raise Refused("fixture-reader-active") from error
            if expected_revision != f.snapshot()[0]["revision"]:
                raise Refused("fixture-revision-stale")
            if git(bare, "rev-parse", ref).decode().strip() != commit:
                raise Refused("fixture-result-reference-changed")
            if moved.exists() == copy.exists() or (moved.exists() and not intent.is_file()):
                raise Refused("fixture-retirement-state-inconsistent")
            current = moved if moved.exists() else copy
            if (identity(current) != original_identity
                    or identity(current / ".git") != plan["source_git_identity"]
                    or inventory(current) != entries):
                raise Refused("fixture-original-changed")
            if sha(package) != package_hash:
                raise Refused("fixture-archive-digest-changed")
            if not intent.exists():
                fixture.publish(intent, plan)
            if not moved.exists():
                copy.rename(moved)
                sync_directory(moved.parent)
            if interrupt_after_move:
                return
            assert inventory(moved) == entries and not copy.exists()
            if not receipt.exists():
                fixture.publish(receipt, intent.read_bytes())
            assert receipt.read_bytes() == intent.read_bytes()

    expect_refusal(lambda: retire(work["revision"] - 1), "fixture-revision-stale")
    git(bare, "update-ref", ref, worker_head, commit)
    try:
        expect_refusal(lambda: retire(work["revision"]), "fixture-result-reference-changed")
        assert copy.exists() and not moved.exists() and not intent.exists()
    finally:
        git(bare, "update-ref", ref, commit, worker_head)
    with lock_path.open("a+b") as reader:
        fcntl.flock(reader, fcntl.LOCK_SH | fcntl.LOCK_NB)
        expect_refusal(lambda: retire(work["revision"]), "fixture-reader-active")
    original = tracked.read_bytes()
    tracked.write_bytes(original + b"changed\n")
    expect_refusal(lambda: retire(work["revision"]), "fixture-original-changed")
    assert copy.exists() and not moved.exists() and not intent.exists()
    tracked.write_bytes(original)
    os.utime(tracked, ns=(tracked.stat().st_atime_ns, entries["tracked.txt"]["mtime_ns"]))
    assert inventory(copy) == entries

    retire(work["revision"], interrupt_after_move=True)
    assert intent.exists() and not receipt.exists() and not copy.exists()
    retire(work["revision"])
    retire(work["revision"])
    restored = restore(package, package_hash, out / "restored", copy.name)
    assert inventory(restored) == entries and identity(restored) != original_identity
    assert git(restored, "rev-parse", "HEAD") == git(moved, "rev-parse", "HEAD")
    assert git(bare, "show", commit + ":docs/task.md") == report_bytes
    assert git(bare, "show", commit + ":" + DAT) == DAT_BYTES
    assert report.read_bytes() == report_bytes and f.snapshot() == snapshot
    result = {
        "status": "PASS", "scope": "filesystem prototype on a native submitted fixture",
        "fixture_root": str(f.root), "plan": str(intent), "receipt": str(receipt),
        "archive_sha256": package_hash, "restored": str(restored), "result_ref": commit,
        "report_sha256": plan["report_sha256"], "dat_sha256": plan["dat_sha256"],
        "assertions": [
            "stale revision", "changed frozen reference", "active cooperative reader", "modified original",
            "verified bytes and metadata before move", "interruption after move and before receipt",
            "same-intent resume and idempotence", "restoration at new inode",
            "frozen report and DAT available without active copy", "native Work and budget preserved",
        ],
        "engine_retirement_operation": False, "live_root_used": False,
    }
    fixture.publish(out / "result.json", result)
    print("PASS submitted-custody-fixture", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("binary", "profile", "output"):
        parser.add_argument("--" + name, type=Path, required=True)
    args = parser.parse_args()
    run(args.binary.resolve(), args.profile.resolve(), args.output.resolve())
