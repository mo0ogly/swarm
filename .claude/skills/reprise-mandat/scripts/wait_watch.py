"""One-shot observation of an explicitly reviewed Linux producer and its local journals.

No polling, content reads from journals, signal, command or permission grant.
Only compare after the independent criteria block has matched its recorded digest.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import stat


def identity(path):
    """Fingerprint a canonical private regular file by metadata. Never open its contents.

    Reject foreign owners, symlinks, group/world writers and special files. Metadata
    can invalidate waiting, but it does not authenticate a result or prove progress.
    """
    p = Path(path)
    if not p.is_absolute() or str(p) != path or p.resolve(strict=True) != p:
        raise ValueError("noncanonical journal")
    info = p.lstat()
    if not stat.S_ISREG(info.st_mode) or info.st_uid != os.getuid() or info.st_mode & 0o022:
        raise ValueError("untrusted journal")
    return [info.st_dev, info.st_ino, info.st_size, info.st_mtime_ns, info.st_ctime_ns]


def producer(pid):
    """Read Linux start ticks for an owned live PID or reject a lost or stopped producer."""
    if type(pid) is not int or pid <= 0:
        raise ValueError("invalid pid")
    proc = Path("/proc") / str(pid)
    if proc.stat().st_uid != os.getuid():
        raise ValueError("foreign producer")
    # comm can contain spaces, newlines and parentheses. The suffix starts at field 3.
    fields = (proc / "stat").read_bytes().rpartition(b") ")[2].split()
    if len(fields) < 20 or fields[0] not in (b"R", b"S", b"D", b"I"):
        raise ValueError("producer not running")
    return int(fields[19])


def domain():
    """Bind PID observations to a boot and PID namespace without emitting the raw boot ID."""
    boot = Path("/proc/sys/kernel/random/boot_id").read_bytes().strip()
    if not boot:
        raise ValueError("missing boot id")
    return hashlib.sha256(boot + b"/" + os.readlink(b"/proc/self/ns/pid")).hexdigest()


def validate(watch):
    """Check the private JSON shape without consulting any path supplied by the note."""
    def invalid():
        raise ValueError("invalid wait witness")

    if type(watch) is not dict or set(watch) != {"domain", "producers", "journals"}:
        invalid()
    token = watch["domain"]
    if not isinstance(token, str) or len(token) != 64 or set(token) - set("0123456789abcdef"):
        invalid()
    for key in ("producers", "journals"):
        if not isinstance(watch[key], list) or not watch[key]:
            invalid()
        seen = set()
        for pair in watch[key]:
            if type(pair) is not list or len(pair) != 2:
                invalid()
            name, value = pair
            if key == "producers":
                if type(name) is not int or name <= 0 or type(value) is not int or value < 0:
                    invalid()
            elif (not isinstance(name, str) or not name.isprintable() or not Path(name).is_absolute()
                  or str(Path(name)) != name or ".." in Path(name).parts or type(value) is not list
                  or len(value) != 5 or any(type(n) is not int for n in value)):
                invalid()
            if name in seen:
                invalid()
            seen.add(name)


def capture(paths, pids):
    """Return a reviewed baseline for one external wait. No registry or note is written."""
    watch = {"domain": domain(), "producers": [[pid, producer(pid)] for pid in pids],
             "journals": [[str(p), identity(str(p))] for p in paths]}
    validate(watch)
    if changes(watch):
        raise ValueError("unstable wait witness")
    return watch


def changes(watch):
    """Return private reason codes on drift or failed observation of a validated pinned watch.

    Check journals even if the producer exited, since a receipt may already exist.
    A stable snapshot is not a guarantee of continued execution.
    """
    reasons = []
    try:
        if domain() != watch["domain"] or any(producer(p) != start for p, start in watch["producers"]):
            reasons.append("result_producer_lost")
    except (OSError, ValueError, OverflowError):
        reasons.append("result_producer_lost")
    for path, expected in watch["journals"]:
        try:
            if identity(path) != expected:
                reasons.append("result_journal_changed")
        except (OSError, ValueError, RuntimeError, OverflowError):
            reasons.append("result_journal_unavailable")
    return list(dict.fromkeys(reasons))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--pid", type=int, action="append", required=True)
    parser.add_argument("--journal", action="append", required=True)
    args = parser.parse_args()
    try:
        print(json.dumps(capture(args.journal, args.pid)))
    except (OSError, ValueError, RuntimeError, OverflowError) as error:
        parser.exit(1, f"wait_watch: {type(error).__name__}. Check process and journal identities.\n")
