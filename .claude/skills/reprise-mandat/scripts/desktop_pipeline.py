"""One admitted Linux Desktop capture. See references/desktop.md.

Use only inherited endpoints and pinned objects. The controller authenticates
sources, supervises storage and cancels by closing the sole return channel.
"""
from contextlib import ExitStack
import errno
import json
import os
from pathlib import Path
import select
import socket
import subprocess
import sys
import threading

HERE = Path(__file__).resolve().parent
if __name__ == "__main__":
    sys.path.insert(0, str(HERE))

import desktop_bridge
import desktop_capture
from desktop_witness import payload, require


ROLES = ("observe", "reread", "state")


def validate_scope(admission, binding, host):
    """Reject mismatched pre-admitted scopes before any provider can be queried.

    Validate both types and values. Agreement never establishes authorization.
    """
    require(type(host) is str and host.isprintable() and host.strip() == host and host)
    require(type(admission) is dict and set(admission) ==
            {"assignment", "directory", "reserve_bytes"})
    observed = binding["observation"]
    payload(**observed)
    expected = {key: observed[key] for key in ("task", "revision", "attempt", "step")}
    expected.update({key: observed["first"][key]
                     for key in ("thread", "turn", "profile", "input_sha256")})
    assigned = admission["assignment"]
    require(type(assigned) is dict and set(assigned) == set(expected))
    require(all(type(assigned[k]) is type(value) and assigned[k] == value
                for k, value in expected.items()))


def pair(stack):
    """Own both ends of a private packet link, including on partial startup."""
    return tuple(stack.enter_context(s) for s in socket.socketpair(type=socket.SOCK_SEQPACKET))


def launch(children, mode, role, volume, sockets, metadata, objects=()):
    """Start one bridge with only its FDs. Preload private stdin without blocking."""
    fds = tuple(sock.fileno() for sock in sockets) + objects
    data = json.dumps(metadata, allow_nan=False, separators=(",", ":")).encode()
    source, writer = socket.socketpair()
    with source, writer:
        writer.setblocking(False)
        writer.sendall(data)
        writer.close()
        child = subprocess.Popen(
            [sys.executable, "-IB", str(HERE / "desktop_bridge.py"), mode, role,
             *map(str, fds)], stdin=source, stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL, close_fds=True, pass_fds=(volume, *fds))
        children.callback(child.wait)
    for sock in sockets:
        sock.close()
    return child


def release(fd, identity):
    """Close only an unclaimed pilot endpoint if run failed before taking ownership."""
    try:
        if os.path.samestat(identity, os.fstat(fd)):
            os.close(fd)
    except OSError as exc:
        if exc.errno != errno.EBADF:
            raise


def capture(volume, folder, pilots, admission, control, pq01_minimum=None):
    """Keep the fixture policy through publication and wake silent exchanges on cancellation."""
    with ExitStack() as stack:
        stop, watch = pair(stack)
        clean = threading.Event()
        failures = []

        def cancel():
            """Watch the return peer until capture finishes. Fail closed on loss."""
            try:
                monitor = select.poll()
                for sock in (control, watch):
                    monitor.register(sock, select.POLLIN | select.POLLRDHUP)
                events = monitor.poll()
                if len(events) == 1 and events[0][0] == watch.fileno():
                    clean.set()
            except OSError as exc:
                failures.append(exc)
            finally:
                if not clean.is_set():
                    for sock in pilots:
                        try:
                            sock.shutdown(socket.SHUT_RDWR)
                        except OSError as exc:
                            if exc.errno != errno.ENOTCONN:
                                failures.append(exc)

        clients = []
        for pilot in pilots:
            fd = os.dup(pilot.fileno())
            stack.callback(release, fd, os.fstat(fd))
            clients.append(fd)
        watcher = threading.Thread(target=cancel)
        watcher.start()
        try:
            ack = desktop_capture.run(volume, folder, clients, admission, pq01_minimum=pq01_minimum)
        finally:
            stop.close()
            watcher.join()
            if failures:
                raise OSError("cancellation channel failure") from failures[0]
        require(clean.is_set())
        return ack


def run(numbers, *, pq01_minimum=None):
    """Own one attempt. Only the fixture launcher passes a separate operator minimum."""
    require(len(numbers) == 12 and min(numbers) > 2)
    info = [os.fstat(fd) for fd in numbers]
    require(len({(item.st_dev, item.st_ino) for item in info}) == len(numbers))
    volume, folder, work, checkpoint, executable, *links = numbers
    with ExitStack() as outer:
        channels = [outer.enter_context(socket.socket(fileno=fd)) for fd in links]
        for sock in channels:
            require(sock.family == socket.AF_UNIX and sock.type == socket.SOCK_SEQPACKET
                    and os.get_blocking(sock.fileno()))
            sock.getpeername()
        control, *sources = channels
        initial = select.poll()
        for sock in channels:
            initial.register(sock, select.POLLIN | select.POLLRDHUP)
        require(initial.poll() == [(control.fileno(), select.POLLIN)])
        packet, _, flags, _ = control.recvmsg(65536)
        require(not flags & (socket.MSG_TRUNC | socket.MSG_CTRUNC))
        data = desktop_bridge.decode(packet)
        require(type(data) is dict and set(data) == {"admission", "binding", "host_id"})
        admission, binding = data["admission"], data["binding"]
        validate_scope(admission, binding, data["host_id"])
        require(type(admission["reserve_bytes"]) is int and admission["reserve_bytes"] >= (10 << 30))

        def verify_storage():
            """Keep both floors across bridge launches and final confirmation."""
            desktop_capture.storage(volume, folder, admission, pq01_minimum=pq01_minimum)

        verify_storage()
        if os.listdir(folder):
            raise FileExistsError("reconcile")
        guard = select.poll()
        guard.register(control, select.POLLIN | select.POLLRDHUP)
        processes = []
        pilots = []
        # All local endpoints close before any child wait, including partial setup.
        with ExitStack() as children, ExitStack() as wires:
            for index, role in enumerate(ROLES):
                verify_storage()
                require(not guard.poll(0))
                pilot, peer = pair(wires)
                pilots.append(pilot)
                upstream, channel = pair(wires)
                public, generation = sources[2*index:2*index+2]
                processes.append(launch(children, "observer", role, volume,
                                        (channel, public, generation),
                                        dict(binding=binding, host_id=data["host_id"])))
                verify_storage()
                require(not guard.poll(0))
                processes.append(launch(children, "reader", role, volume, (peer, upstream),
                                        dict(binding=binding), (work, checkpoint, executable)))
            require(not guard.poll(0))
            ack = capture(volume, folder, pilots, admission, control, pq01_minimum)
        require(all(child.returncode == 0 for child in processes))
        verify_storage()
        result = json.dumps(ack, separators=(",", ":"), allow_nan=False).encode()
        require(len(result) <= 65536 and not guard.poll(0))
        require(control.send(result, socket.MSG_DONTWAIT) == len(result))


def arguments(args):
    """Parse inherited descriptors and optional canonical fixture policy before I/O."""
    minimum = None
    if args[:1] == ["--pq01-minimum"]:
        require(len(args) >= 2)
        minimum = int(args[1])
        require(str(minimum) == args[1])
        desktop_capture.pq01_limits(minimum)
        args = args[2:]
    return list(map(int, args)), minimum


if __name__ == "__main__":
    try:
        descriptors, minimum = arguments(sys.argv[1:])
        run(descriptors, pq01_minimum=minimum)
    except Exception:
        sys.exit("Desktop pipeline refused or uncertain. Reconcile retained evidence.")
