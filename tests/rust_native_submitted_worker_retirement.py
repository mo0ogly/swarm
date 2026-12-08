#!/usr/bin/env python3
"""Qualify native submitted-copy custody and crash replay on inert local Roots.

The public CLI creates the submitted attempt and applies the exact plan. Strace
interrupts only the fixture CLI at its own post-rename sync boundary. No live
Root, provider, account or delivery is used.
"""
import argparse
import fcntl
import json
import os
import subprocess
from pathlib import Path

import rust_agent_model_route as fixture
import rust_managed_manual_worker as worker
from rust_managed_repository_bootstrap import git
from rust_submitted_worker_custody_fixture import DAT, DAT_BYTES


def context(binary, profile, path):
    """Create one isolated submitted attempt and return its native observations."""
    _, f = worker.run(
        binary, profile, path / "worker", retain_handoff=True, return_fixture=True,
        source_entries={DAT: DAT_BYTES},
    )
    snap = f.snapshot()
    repository = Path(snap[0]["planning"]["repository"]["storage"])
    assert repository.resolve().is_relative_to(f.root / ".swarm")
    subject = [f.work, "task", "session"]
    original = repository / "copies/task-1"
    plan = f.ok(["agent", "custody-submitted-plan", *subject])
    assert plan["schema_version"] == 1 and plan["observation"]["revision"] == snap[0]["revision"]
    assert f.ok(["agent", "custody-submitted-preview", *subject]) == plan["observation"]
    fixture.publish(path / "plan.json", plan)
    archive = original.parent / plan["archive_name"]
    assert archive.parent == original.parent and archive.name.endswith(".copy")
    intent = archive.with_suffix(".intent")
    receipt = archive.with_suffix(".receipt")
    assert original.is_dir() and not archive.exists() and not intent.exists() and not receipt.exists()
    return f, snap, repository, subject, plan, original, archive, intent, receipt


def traced_apply(f, subject, plan_path, trace, *, kill_at=None):
    """Trace actual native renames/syncs, optionally kill at a selected sync."""
    argv = ["strace", "-q", "-s", "256", "-e", "trace=renameat2,fsync", "-o", str(trace)]
    if kill_at is not None:
        argv += ["-e", f"inject=fsync:signal=SIGKILL:when={kill_at}"]
    argv += [str(f.binary), "agent", "custody-submitted-retire", *subject,
             "--root", str(f.root), "--input", str(plan_path), "--json"]
    proc = subprocess.run(argv, stdin=subprocess.DEVNULL, capture_output=True, env=f.environment)
    fixture.publish(trace.with_suffix(".stdout"), proc.stdout)
    fixture.publish(trace.with_suffix(".stderr"), proc.stderr)
    fixture.publish(trace.with_suffix(".call.json"), {"argv": argv, "exit": proc.returncode})
    return proc


def success(f, snap, repo, subject, plan, original, archive, intent, receipt):
    """Verify unchanged native state and preserved immutable report/DAT after move."""
    assert not original.exists() and archive.is_dir()
    info = archive.stat()
    assert [info.st_dev, info.st_ino] == plan["copy_identity"]
    assert json.loads(intent.read_bytes()) == plan and intent.read_bytes() == receipt.read_bytes()
    preview = f.ok(["agent", "custody-submitted-preview", *subject])
    assert preview == plan["observation"] and f.snapshot() == snap
    bare = repo / "repository.git"
    commit = preview["result_commit"]
    report = f.root / preview["report_path"]
    assert fixture.digest(report.read_bytes()) == preview["report_sha256"]
    assert git(bare, "show", commit + ":docs/task.md") == report.read_bytes()
    assert git(bare, "show", commit + ":" + DAT) == DAT_BYTES


def run(binary, profile, out):
    """Exercise control, native reader exclusion, stale plans and OS crash recovery."""
    out.mkdir(mode=0o700, exist_ok=False)
    control = out / "control"
    control.mkdir(mode=0o700)
    one = context(binary, profile, control)
    f, snapshot, repo, subject, plan, original, archive, intent, receipt = one
    command = ["agent", "custody-submitted-retire", *subject]
    lane = next(p for p in (repo / "operation.lock", repo / ".engine-settings.lock") if p.is_file())
    with lane.open("rb") as reader:
        fcntl.flock(reader, fcntl.LOCK_SH | fcntl.LOCK_NB)
        code, failure = f.call(command, plan)
        assert code != 0 and "managed-operation-busy" in json.dumps(failure)
    assert original.is_dir() and not intent.exists() and f.snapshot() == snapshot
    print("PASS native-submitted-retirement-reader-exclusion", flush=True)
    stale = {**plan, "observation": {**plan["observation"], "revision": snapshot[0]["revision"] - 1}}
    code, failure = f.call(command, stale)
    assert code != 0 and "managed-submitted-custody-plan-stale" in json.dumps(failure)
    extra = original / "local-custody-fixture.txt"
    extra.write_bytes(b"local change\n")
    code, failure = f.call(command, plan)
    assert code != 0 and "managed-submitted-custody-plan-stale" in json.dumps(failure)
    assert extra.is_file() and not intent.exists()
    plan = f.ok(["agent", "custody-submitted-plan", *subject])
    one = (*one[:4], plan, *one[5:])
    fixture.publish(control / "plan-with-local-file.json", plan)
    print("PASS native-submitted-retirement-stale-and-original-changed", flush=True)

    trace = control / "retire.strace"
    normal = traced_apply(f, subject, control / "plan-with-local-file.json", trace)
    assert normal.returncode == 0 and json.loads(normal.stdout) == plan, normal.stderr
    assert (archive / extra.name).read_bytes() == b"local change\n"
    success(*one)
    moves = trace.read_text().splitlines()
    rename, = [i for i, line in enumerate(moves) if line.startswith("renameat2(") and archive.name in line and line.endswith("= 0")]
    assert moves[rename + 1].startswith("fsync(")
    sync_count = sum(line.startswith("fsync(") for line in moves[:rename + 2])
    print("PASS native-submitted-retirement-move-and-receipt", flush=True)

    crash = out / "crash"
    crash.mkdir(mode=0o700)
    two = context(binary, profile, crash)
    f, _, _, subject, plan, original, archive, intent, receipt = two
    trace = crash / "retire.strace"
    killed = traced_apply(f, subject, crash / "plan.json", trace, kill_at=sync_count)
    assert killed.returncode != 0 and "killed by SIGKILL" in trace.read_text()
    assert not original.exists() and archive.is_dir() and intent.is_file() and not receipt.exists()
    assert json.loads(intent.read_bytes()) == plan
    command = ["agent", "custody-submitted-retire", *subject]
    assert f.ok(command, plan) == plan
    assert f.ok(command, plan) == plan
    success(*two)
    print("PASS native-submitted-retirement-sigkill-and-exact-replay", flush=True)
    fixture.publish(out / "result.json", {
        "native_retirement": "PASS", "real_root_used": False, "independent_review": False,
        "transport": "same-filesystem rename", "source_copy_deleted": False,
        "control": str(control), "crash": str(crash), "injected_signal": "SIGKILL",
        "injected_fsync_ordinal": sync_count,
    })


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("binary", "profile", "output"):
        parser.add_argument("--" + name, type=Path, required=True)
    args = parser.parse_args()
    run(args.binary.resolve(), args.profile.resolve(), args.output.resolve())
