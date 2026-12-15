"""One external capture over pre-admitted Linux descriptors, without client control.

The trusted launcher owns admission, isolation, operator storage policy and
channel cancellation. See references/desktop.md for the v1 wire contract.
"""
from contextlib import ExitStack
import errno
import json
import os
from pathlib import Path
import secrets
import select
import socket
import stat
import sys

if __name__ == "__main__":
    # Isolated Python (-I) omits the sibling modules from its import path.
    sys.path.insert(0, str(Path(__file__).resolve().parent))

import desktop_driver
import desktop_witness as witness


def unique(pairs):
    """Reject duplicate keys at every level of the received JSON."""
    result = dict(pairs)
    witness.require(len(pairs) == len(result))
    return result


def storage(volume, fd, admission):
    """Recheck the admitted device, destination identity and free byte floor.

    Neither path is used to write. The launcher retains both descriptors and
    guarantees the mount identity and exclusion of the disposable profile.
    """
    folder = witness.private(fd)
    device = os.fstat(volume)
    witness.require(type(admission["directory"]) is str)
    path = Path(admission["directory"])
    reserve = admission["reserve_bytes"]
    witness.require(type(reserve) is int and reserve > 0 and stat.S_ISDIR(device.st_mode))
    witness.require(folder.st_dev == device.st_dev != os.stat("/").st_dev)
    witness.require(path.is_absolute() and str(path.resolve(strict=True)) == admission["directory"]
                    and os.path.samestat(folder, path.stat()))
    for stats in (os.statvfs("/"), os.fstatvfs(fd)):
        if stats.f_bavail * stats.f_frsize < reserve:
            raise OSError(errno.ENOSPC, "storage reserve")


def exchange(peer, role, monitor):
    """Challenge a dedicated reader for the live step, rejecting stale packets.

    One Unix sequenced packet per direction. The host must close the channel
    on loss of observation or expiry. Never transmit another reader's values.
    """
    query = dict(role=role, nonce=secrets.token_hex(32))
    raw = json.dumps(query).encode()
    witness.require(peer.send(raw) == len(raw))
    # An exit on the state channel must also cancel a silent independent
    # reader. The launcher owns the lifetime of the three dedicated peers.
    events = monitor.poll()
    if any(mask & (select.POLLERR | select.POLLHUP | select.POLLRDHUP | select.POLLNVAL)
           for _, mask in events):
        raise EOFError("reader unavailable")
    witness.require(events == [(peer.fileno(), select.POLLIN)])
    packet, _, flags, _ = peer.recvmsg(65536)
    if not packet:
        raise EOFError("reader unavailable")
    witness.require(not flags & (socket.MSG_TRUNC | socket.MSG_CTRUNC))
    response = json.loads(packet.decode("utf-8"), object_pairs_hook=unique)
    witness.require(type(response) is dict and set(response) ==
                    {"role", "nonce", "unfinished", "observation"})
    witness.require(response["nonce"] == query["nonce"] and response["role"] == role
                    and response["unfinished"] is True)
    return response["observation"]


def run(volume, fd, readers, admission):
    """Bind all status and observation reads to one immutable authenticated generation.

    Consume three dedicated inherited sockets. A mismatch or unavailable
    reader raises without a reply. Never clean up or retry a partial write.
    """
    check = witness.require
    check(type(admission) is dict and set(admission) == {"directory", "reserve_bytes", "assignment"})
    storage(volume, fd, admission)
    if os.listdir(fd):
        raise FileExistsError("reconcile existing evidence")
    check(len(readers) == 3 and len({os.fstat(n).st_ino for n in readers}) == 3)
    with ExitStack() as stack:
        channels = {}
        monitor = select.poll()
        for role, number in zip(("observe", "reread", "state"), readers):
            channel = stack.enter_context(socket.socket(fileno=number))
            check(channel.family == socket.AF_UNIX and channel.type == socket.SOCK_SEQPACKET)
            channel.setblocking(False)
            channels[role] = channel
            monitor.register(channel, select.POLLIN | select.POLLRDHUP)
        pinned = None

        def read(role):
            """Compare complete canonical bytes, including task, process ticks and boot domain."""
            nonlocal pinned
            check(not monitor.poll(0))
            try:
                value = exchange(channels[role], role, monitor)
                raw = witness.payload(**value)
                if pinned is not None:
                    check(raw == pinned)
            except (OSError, EOFError, ValueError, TypeError, KeyError) as error:
                # The role is a local constant. Never print peer data or exception text.
                error.capture_role = role
                raise
            if pinned is None:
                pinned = raw
            check(not monitor.poll(0))
            return value

        def unfinished():
            """Check the same live task and held storage before allowing capture to advance."""
            read("state")
            storage(volume, fd, admission)
            return True

        ack = desktop_driver.capture(fd, assignment=admission["assignment"],
                                     observe=lambda: read("observe"),
                                     reread=lambda: read("reread"), still_open=unfinished)
        check(not monitor.poll(0))
        return ack


def main(args):
    """Read trusted admission from stdin and emit only a confirmed acknowledgement.

    On failure report a safe phase and cause. Missing or partial output always
    requires reconciliation, including a failed write of the reply itself.
    """
    phase = "admission"
    try:
        witness.require(len(args) == 5)
        volume, folder, *readers = map(int, args)
        witness.require(min(volume, folder, *readers) > 2)
        admission = json.loads(sys.stdin.buffer.read().decode("utf-8"), object_pairs_hook=unique)
        phase = "capture"
        ack = run(volume, folder, readers, admission)
        phase = "reply"
        data = (json.dumps(ack, separators=(",", ":")) + "\n").encode()
        witness.require(os.write(1, data) == len(data))
        return 0
    except (OSError, EOFError, ValueError, TypeError, KeyError, RecursionError, OverflowError) as exc:
        print("capture refused", phase, getattr(exc, "capture_role", "-"),
              type(exc).__name__, getattr(exc, "errno", None),
              "reconcile before any retry", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
