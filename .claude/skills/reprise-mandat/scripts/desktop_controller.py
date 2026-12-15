"""Linux host API for one independently admitted Desktop attempt.

No authority discovery, retry, client access or observation provider.
The host owns cancellation, mount supervision and independent remeasurement.
"""
from contextlib import ExitStack
from dataclasses import dataclass
import fcntl
import hashlib
import json
import os
from pathlib import Path
import select
import socket
import stat
import subprocess
import sys
from uuid import UUID

import desktop_bridge
import desktop_capture
import desktop_pipeline
import desktop_witness as witness
from desktop_witness import require


PIPELINE = str(Path(__file__).resolve().with_name("desktop_pipeline.py"))
TEMP_KEYS = ("TMPDIR", "TMP", "TEMP")


@dataclass(frozen=True)
class Storage:
    """Trusted canonical paths, ext4 UUID and external floor.

    Only the checkout fixture and readback pass the validated PQ01 operator
    minimum. Ordinary hosts use reserve_bytes on both filesystems.
    """
    mount: Path
    uuid: str
    temporary_root: Path
    temporary: Path
    evidence_root: Path
    reserve_bytes: int
    pq01_minimum: int | None = None  # Only the PQ01 checkout recipe and readback opt in.


class Unconfirmed(RuntimeError):
    """No usable receipt. Preserve and reconcile originals, even on cancellation."""


def mount_id(fd):
    """Read the mount number of a retained Linux descriptor without reopening it."""
    lines = Path(f"/proc/self/fdinfo/{fd}").read_text().splitlines()
    value, = [line.split()[1] for line in lines if line.startswith("mnt_id:")]
    return value


def roots(volume, storage):
    """Check the held mount, space and private temp root without probing by writing."""
    require(type(storage) is Storage and type(storage.reserve_bytes) is int
            and storage.reserve_bytes >= (10 << 30))
    require(str(UUID(storage.uuid)) == storage.uuid)
    device = (Path("/dev/disk/by-uuid") / storage.uuid).stat()
    root = storage.mount
    held = os.fstat(volume)
    require(stat.S_ISBLK(device.st_mode) and device.st_rdev == held.st_dev
            and os.path.samestat(held, root.stat()) and root.resolve(strict=True) == root
            and held.st_dev != os.stat("/").st_dev)
    major_minor = f"{os.major(held.st_dev)}:{os.minor(held.st_dev)}"
    lines = Path("/proc/self/mountinfo").read_text().splitlines()
    escaped = str(root).replace("\\", r"\134").replace(" ", r"\040").replace("\t", r"\011").replace("\n", r"\012")
    row, = [line.split() for line in lines if line.split()[4] == escaped]
    split = row.index("-")
    require(row[0] == mount_id(volume) and row[2:4] == [major_minor, "/"]
            and "rw" in row[5].split(",") and row[split + 1] == "ext4"
            and "rw" in row[split + 3].split(","))
    if storage.pq01_minimum is None:
        for info in (os.statvfs("/"), os.fstatvfs(volume)):
            require(info.f_bavail * info.f_frsize >= storage.reserve_bytes)
    else:
        desktop_capture.check_space(volume, storage.reserve_bytes, storage.pq01_minimum)
    temp, evidence, scratch = storage.temporary, storage.evidence_root, storage.temporary_root
    require(root in scratch.parents and root in evidence.parents and scratch in temp.parents
            and scratch != evidence and evidence not in scratch.parents and scratch not in evidence.parents)
    for path in (scratch, temp, evidence):
        require(path.resolve(strict=True) == path and path.is_dir()
                and path.stat().st_dev == held.st_dev and os.access(path, os.W_OK | os.X_OK))
        fd = os.open(path, os.O_DIRECTORY | os.O_NOFOLLOW)
        try:
            require(mount_id(fd) == row[0] and os.path.samestat(os.fstat(fd), path.stat()))
        finally:
            os.close(fd)
    require(temp.stat().st_uid == os.getuid() and temp.stat().st_mode & 0o077 == 0)
    return temp, evidence


def receive(control, cancel_fd):
    """Read exactly one UTF-8 packet and EOF, rejecting cancellation and truncation."""
    events = select.poll()
    for fd in (control.fileno(), cancel_fd):
        events.register(fd, select.POLLIN | select.POLLRDHUP)
    result = None
    while True:
        ready = events.poll()
        require(len(ready) == 1 and ready[0][0] == control.fileno())
        mask = ready[0][1]
        require(not mask & (select.POLLERR | select.POLLNVAL))
        packet, _, flags, _ = control.recvmsg(65536, 0, socket.MSG_DONTWAIT)
        require(not flags & (socket.MSG_TRUNC | socket.MSG_CTRUNC))
        if not packet:
            require(result is not None and mask & (select.POLLRDHUP | select.POLLHUP))
            return result
        require(result is None)
        result = desktop_bridge.decode(packet)
        require(type(result) is dict and set(result) ==
                {"attempt", "step", "domain", "ticks", "sha256"})
        # On Linux even an empty extra record now generates ancillary data.
        # With zero control space MSG_CTRUNC rejects it without taking any FDs.
        control.setsockopt(socket.SOL_SOCKET, socket.SO_PASSCRED, 1)


def capture(*, objects, providers, cancel_fd, storage, admission, binding, host_id, observe):
    """Consume six owned provider sockets and borrow five pinned FDs plus cancellation.

    The host supplies a dedicated, level-triggered cancellation FD and a fresh
    observe(cancel_fd) independent of all returned data. Return the confirmed
    acknowledgement only after normal child exit. Unconfirmed forbids replay.
    Forward the optional checkout fixture policy only to its isolated pipeline.
    """
    phase = "admission"
    try:
        with ExitStack() as stack:
            for endpoint in providers:
                stack.enter_context(endpoint)
            require(type(providers) is tuple and len(providers) == 6 and callable(observe))
            volume, folder, work, checkpoint, program = objects
            numbers = (volume, folder, work, checkpoint, program)
            inputs = (*numbers, cancel_fd, *(s.fileno() for s in providers))
            require(min(inputs) > 2)
            stats = [os.fstat(fd) for fd in inputs]
            require(len({(s.st_dev, s.st_ino) for s in stats}) == len(stats))
            require(stat.S_ISDIR(stats[2].st_mode) and stat.S_ISREG(stats[3].st_mode)
                    and stat.S_ISREG(stats[4].st_mode))
            require(fcntl.fcntl(checkpoint, fcntl.F_GETFL) & (os.O_ACCMODE | os.O_PATH)
                    == os.O_RDONLY)
            cancelled = select.poll()
            cancelled.register(cancel_fd, select.POLLIN | select.POLLRDHUP)
            require(not cancelled.poll(0))
            for endpoint in providers:
                require(endpoint.family == socket.AF_UNIX and endpoint.type == socket.SOCK_SEQPACKET
                        and os.get_blocking(endpoint.fileno()))
                endpoint.getpeername()
            original = binding["observation"]
            packet = json.dumps(dict(admission=admission, binding=binding, host_id=host_id),
                                allow_nan=False, separators=(",", ":")).encode()
            require(len(packet) <= 65536)
            frozen = desktop_bridge.decode(packet)
            admission, binding = frozen["admission"], frozen["binding"]
            desktop_pipeline.validate_scope(admission, binding, frozen["host_id"])
            pinned = witness.payload(**binding["observation"])
            phase = "storage"
            temp, evidence = roots(volume, storage)
            require(type(admission["reserve_bytes"]) is int
                    and admission["reserve_bytes"] == storage.reserve_bytes)
            tmp_fd = os.open(temp, os.O_DIRECTORY | os.O_NOFOLLOW)
            stack.callback(os.close, tmp_fd)
            witness.private(tmp_fd)
            require(mount_id(tmp_fd) == mount_id(folder) == mount_id(volume))
            require(evidence in Path(admission["directory"]).parents and not os.listdir(folder))
            desktop_capture.storage(volume, folder, admission, pq01_minimum=storage.pq01_minimum)
            env = {key: str(temp) for key in TEMP_KEYS}
            options = desktop_capture.pq01_child(storage.pq01_minimum, env)
            local, remote = desktop_pipeline.pair(stack)
            fds = (*numbers, remote.fileno(), *(sock.fileno() for sock in providers))
            phase = "launch"
            require(not cancelled.poll(0))
            require(local.send(packet, socket.MSG_DONTWAIT) == len(packet))
            require(not cancelled.poll(0))
            child = subprocess.Popen(
                [sys.executable, "-IB", PIPELINE, *options, *map(str, fds)], env=env, pass_fds=fds,
                stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            stack.callback(child.wait)
            # Close CONTROL before wait on every failure, including partial transfer.
            stack.callback(local.close)
            remote.close()
            for sock in providers:
                sock.close()
            phase = "return"
            ack = receive(local, cancel_fd)
            require(child.wait() == 0 and not cancelled.poll(0))
            observation = binding["observation"]
            require(ack == dict(attempt=observation["attempt"], step=observation["step"],
                                domain=observation["domain"], ticks=observation["ticks"],
                                sha256=hashlib.sha256(pinned).hexdigest())
                    and all(type(t) is int for t in ack["ticks"]))
            phase = "confirmation"
            fresh = observe(cancel_fd)
            require(fresh is not original and fresh["first"] is not original["first"])
            require(witness.payload(**fresh) == pinned and not cancelled.poll(0))
            require(roots(volume, storage) == (temp, evidence)
                    and os.path.samestat(os.fstat(tmp_fd), temp.stat()))
            desktop_capture.storage(volume, folder, admission, pq01_minimum=storage.pq01_minimum)
            require(witness.confirm(folder, ack, **fresh) == ack["sha256"])
            require(not cancelled.poll(0))
            return ack
    except Exception:
        raise Unconfirmed("Desktop capture unconfirmed during " + phase +
                          ". Preserve originals and reconcile.") from None
