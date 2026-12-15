"""Persist the first observed Desktop step outside the disposable profile.

The trusted caller owns a fresh private directory on the admitted volume.
No client access, process control, retries, or inference of authorization.
"""
import hashlib
import json
import os
from pathlib import Path
import re
import stat

NAME = "desktop-first.json"


def require(ok):
    """Reject inconsistent observations without including private values."""
    if not ok:
        raise ValueError("Desktop checkpoint missing or inconsistent")


def payload(task, revision, first, attempt, step, domain, ticks):
    """Encode the first unfinished step with its full process generation.

    Supply externally observed fields, a unique attempt and birth ticks in
    worker-to-client order. Reject malformed or ambiguous values before I/O.
    """
    fields = {"thread", "turn", "profile", "authenticated", "start", "input_sha256",
              "client", "server", "worker", "ancestry"}
    require(type(first) is dict and set(first) == fields and first["authenticated"] is True)
    ids = [task, attempt, step, first["thread"], first["turn"], first["profile"]]
    require(all(type(s) is str and s and s.isprintable() and s.strip() == s for s in ids))
    require(len({attempt, first["thread"], first["turn"]}) == 3)
    require(all(type(s) is str and re.fullmatch("[a-f0-9]{64}", s)
                for s in (domain, first["input_sha256"])))
    chain = first["ancestry"]
    require(type(chain) is list and type(ticks) is list and len(chain) == len(ticks) >= 3)
    require(all(type(n) is int and n > 0 for n in
                [revision, first["start"], first["worker"], first["server"], first["client"],
                 *chain, *ticks]))
    require(len(set(chain)) == len(chain) and chain[0] == first["worker"]
            and chain[-1] == first["client"] and first["server"] in chain[1:-1])
    require(all(child >= parent for child, parent in zip(ticks, ticks[1:])))
    body = dict(version=1, task=task, revision=revision, first=first, attempt=attempt,
                step=step, domain=domain, ticks=ticks)
    return (json.dumps(body, sort_keys=True, separators=(",", ":"), allow_nan=False)
            + "\n").encode()


def private(fd):
    """Require a private directory held by the observer, never a path fallback."""
    info = os.fstat(fd)
    require(stat.S_ISDIR(info.st_mode) and info.st_uid == os.getuid()
            and info.st_mode & 0o077 == 0)
    return info


def reread(fd, raw, original=None):
    """Reopen the fixed file by directory FD and compare all bytes and identity."""
    folder = private(fd)
    flags = os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK | os.O_CLOEXEC
    info = os.stat(NAME, dir_fd=fd, follow_symlinks=False)
    require(stat.S_ISREG(info.st_mode) and info.st_uid == os.getuid()
            and info.st_mode & 0o077 == 0 and info.st_dev == folder.st_dev
            and info.st_nlink == 1 and info.st_size == len(raw))
    require(original is None or os.path.samestat(info, original))
    with os.fdopen(os.open(NAME, flags, dir_fd=fd), "rb") as stream:
        require(os.path.samestat(info, os.fstat(stream.fileno())))
        require(stream.read(len(raw) + 1) == raw)
        end = os.stat(NAME, dir_fd=fd, follow_symlinks=False)
        require(os.path.samestat(info, end) and info.st_ctime_ns == end.st_ctime_ns)


def publish(fd, *, task, revision, first, attempt, step, domain, ticks):
    """Create once, sync, reopen and return an acknowledgement for this attempt.

    Pass an independently admitted private directory FD outside the lab.
    On failure propagate the error, leave any partial file for reconciliation
    and withhold the acknowledgement. Never authorize a shutdown here.
    """
    raw = payload(task, revision, first, attempt, step, domain, ticks)
    private(fd)
    flags = os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW | os.O_WRONLY | os.O_CLOEXEC
    with os.fdopen(os.open(NAME, flags, 0o600, dir_fd=fd), "wb") as stream:
        require(stream.write(raw) == len(raw))
        stream.flush()
        os.fsync(stream.fileno())
        original = os.fstat(stream.fileno())
    os.fsync(fd)
    reread(fd, raw, original)
    return dict(attempt=attempt, step=step, domain=domain, ticks=list(ticks),
                sha256=hashlib.sha256(raw).hexdigest())


def reconcile(trace):
    """Check the pinned private checkpoint against a reviewed trace at handoff.

    Called only after checking the criteria digest and scope. No authority,
    authentication or shutdown order follows from structural consistency.
    """
    item = trace.get("checkpoint")
    require(type(item) is dict and set(item) ==
            {"directory", "attempt", "step", "domain", "ticks", "sha256"})
    directory = item["directory"]
    require(type(directory) is str and directory.isprintable()
            and Path(directory).is_absolute() and ".." not in Path(directory).parts
            and str(Path(directory)) == directory)
    raw = payload(trace["task"], trace["revision"], trace["first"], item["attempt"],
                  item["step"], item["domain"], item["ticks"])
    require(hashlib.sha256(raw).hexdigest() == item["sha256"])
    flags = os.O_DIRECTORY | os.O_NOFOLLOW | os.O_CLOEXEC | os.O_RDONLY
    fd = os.open("/", flags)
    try:
        for part in Path(directory).parts[1:]:
            old, fd = fd, os.open(part, flags, dir_fd=fd)
            os.close(old)
        reread(fd, raw)
    finally:
        os.close(fd)


def confirm(fd, acknowledgement, *, task, revision, first, attempt, step, domain, ticks):
    """Match the observer reply with a fresh independent first-step observation.

    Call from the trusted outer driver, with the original directory still
    open. Raise on lost reply, changed generation, or altered evidence.
    A return confirms the checkpoint only. It never signals a process.
    """
    raw = payload(task, revision, first, attempt, step, domain, ticks)
    expected = dict(attempt=attempt, step=step, domain=domain, ticks=ticks,
                    sha256=hashlib.sha256(raw).hexdigest())
    require(type(acknowledgement) is dict and acknowledgement == expected
            and all(type(t) is int for t in acknowledgement["ticks"]))
    reread(fd, raw)
    return expected["sha256"]
