"""Linux Desktop reader and observer entry points for an admitted launcher.

No discovery, client control or credentials. The controller owns authentication,
fresh sampling and cancellation. See references/desktop.md for the wire format.
"""
from contextlib import ExitStack
import hashlib
import json
import os
from pathlib import Path
import secrets
import select
import socket
import sys

if __name__ == "__main__":
    sys.path.insert(0, str(Path(__file__).resolve().parent))

import desktop_capture as capture
import desktop_reader as reader
from desktop_witness import require


def decode(raw):
    """Reject duplicate keys and invalid UTF-8 before consuming private packets."""
    return json.loads(raw.decode("utf-8"), object_pairs_hook=capture.unique)


class ChallengeSocket(socket.socket):
    """Keep the original reader challenge in scope during serve_observer calls."""

    def attach(self, public, generation, binding, host):
        """Watch all dedicated endpoints together, including during idle waits."""
        self.public, self.generation = public, generation
        first = binding["observation"]["first"]
        self.target = dict(hostId=host, threadId=first["thread"], turnId=first["turn"],
                           commandId=binding["command_id"])
        self.monitor = select.poll()
        for endpoint in (self, public, generation):
            self.monitor.register(endpoint, select.POLLIN | select.POLLRDHUP)

    def recvmsg(self, *args, **kwargs):
        """Capture the nonce before projection. Only isolated reader EOF is normal."""
        events = self.monitor.poll()
        require(len(events) == 1 and events[0][0] == self.fileno())
        packet = super().recvmsg(*args, **kwargs)
        data, _, flags, _ = packet
        require(not flags & (socket.MSG_TRUNC | socket.MSG_CTRUNC))
        mask = events[0][1]
        if data:
            require(mask == select.POLLIN)
            self.query = decode(data)
        else:
            require(mask & (select.POLLHUP | select.POLLRDHUP)
                    and not mask & (select.POLLERR | select.POLLNVAL))
        return packet

    def send(self, data, flags=0):
        """Refuse queued data or a detected loss before forwarding a projection."""
        require(not self.monitor.poll(0))
        return super().send(data, flags | socket.MSG_DONTWAIT)

    def request(self, endpoint, method, params):
        """Exchange one private packet pair. Correlation does not authenticate peers."""
        token = secrets.token_hex(32)
        envelope = dict(version=1, id=token, method=method, params=params,
                        role=self.query["role"], nonce=self.query["nonce"])
        wire = json.dumps(envelope, allow_nan=False, separators=(",", ":")).encode()
        require(len(wire) <= 65536 and not self.monitor.poll(0))
        require(endpoint.send(wire, socket.MSG_DONTWAIT) == len(wire))
        reply = decode(reader._receive(self.monitor, endpoint))
        require(type(reply) is dict and set(reply) == {"id", "request_sha256", "result"})
        require(reply["id"] == token and
                reply["request_sha256"] == hashlib.sha256(wire).hexdigest())
        return reply["result"], token

    def read_thread(self, **params):
        """Forward the service's complete fresh query and preserve raw JSON text."""
        raw, self.read_id = self.request(self.public, "read_thread", params)
        require(type(raw) is str)
        return raw

    def observe(self):
        """Request independent measurement tied to this challenge and public read."""
        result, _ = self.request(self.generation, "observe",
                                 dict(self.target, read_id=self.read_id))
        require(type(result) is dict)
        return result


def run(argv):
    """Consume inherited FDs and admission JSON to EOF. Raise on loss, never retry."""
    mode, role, *numbers = argv
    require(role in ("observe", "reread", "state"))
    require((mode == "reader" and len(numbers) == 5)
            or (mode == "observer" and len(numbers) == 3))
    fds = list(map(int, numbers))
    require(min(fds) > 2)
    files = [os.fstat(fd) for fd in fds]
    require(len({(f.st_dev, f.st_ino) for f in files}) == len(files))
    with ExitStack() as stack:
        def channel(fd, cls=socket.socket):
            """Own one connected, blocking Unix packet endpoint until exit."""
            sock = stack.enter_context(cls(fileno=fd))
            require(sock.family == socket.AF_UNIX and sock.type == socket.SOCK_SEQPACKET
                    and os.get_blocking(fd))
            sock.getpeername()
            return sock

        admission = decode(sys.stdin.buffer.read())
        require(type(admission) is dict)
        binding = admission["binding"]
        if mode == "reader":
            require(set(admission) == {"binding"})
            reader.serve(channel(fds[0]), channel(fds[1]), role, binding=binding,
                         work_fd=fds[2], checkpoint_fd=fds[3], executable_fd=fds[4])
        else:
            require(set(admission) == {"binding", "host_id"})
            host = admission["host_id"]
            peer = channel(fds[0], ChallengeSocket)
            peer.attach(channel(fds[1]), channel(fds[2]), binding, host)
            reader.serve_observer(peer, role, host_id=host, binding=binding,
                                  read_thread=peer.read_thread, observe=peer.observe)


if __name__ == "__main__":
    try:
        run(sys.argv[1:])
    except Exception:
        sys.exit("Desktop bridge refused: check admission, channels and fresh evidence")
