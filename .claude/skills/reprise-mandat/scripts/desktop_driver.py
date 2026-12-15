"""One-shot witness capture for an already admitted isolated Desktop attempt.

No client lifecycle control, permission grant, hook, retry or automatic dispatch.
The host owns the assignment, observation channels and private storage.
"""
import os

import desktop_witness as witness


def capture(fd, *, assignment, observe, reread, still_open):
    """Return a checkpoint acknowledgement only after two correlated reads.

    Hold a private directory FD outside the disposable profile. Supply an
    independently verified assignment and two trusted, distinct zero-argument
    readers of the unfinished step. Each returns a fresh publish() request.
    still_open() must independently attest that the attempt is still in
    progress. A missing, stale or concurrent exit observation fails closed.
    Preserve the write on error, propagate storage and channel exceptions,
    and raise ValueError on inconsistency. Never infer authority to close.
    This adapter cannot authenticate its callers or prevent a later exit.
    """
    check = witness.require
    check(type(assignment) is dict and type(assignment.get("revision")) is int)
    check(callable(observe) and callable(reread) and callable(still_open)
          and observe is not reread)
    pinned = assignment.copy()
    folder = witness.private(fd)
    check(still_open() is True)
    source = observe()
    check(type(source) is dict)
    raw = witness.payload(**source)
    scope = {k: source[k] for k in ("task", "revision", "attempt", "step")}
    scope.update({k: source["first"][k] for k in ("thread", "profile", "input_sha256", "turn")})
    check(scope == pinned and still_open() is True)
    check(os.path.samestat(folder, witness.private(fd)))
    ack = witness.publish(fd, **source)
    flags = os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK | os.O_CLOEXEC
    held = os.open(witness.NAME, flags, dir_fd=fd)
    try:
        original = os.fstat(held)
        check(still_open() is True)
        fresh = reread()
        check(type(fresh) is dict and fresh is not source and fresh.get("first") is not source["first"])
        check(witness.payload(**fresh) == raw and still_open() is True)
        check(os.path.samestat(folder, witness.private(fd)))
        check(witness.confirm(fd, ack, **fresh) == ack["sha256"])
        witness.reread(fd, raw, original)
        check(original.st_ctime_ns == os.fstat(held).st_ctime_ns)
        check(still_open() is True)
        return ack
    finally:
        os.close(held)
