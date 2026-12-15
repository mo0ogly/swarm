"""Source-only regression for the admitted SWARM2 harness. No Desktop access.

Use real CLI processes and the capture consumer. Only controller replies and
the isolated command are fixtures. The external launcher owns storage guards.
"""
from concurrent.futures import ThreadPoolExecutor
from contextlib import ExitStack
import hashlib
import json
import os
from pathlib import Path
import select
import shlex
import socket
import subprocess
import sys
import tempfile
import unittest

import desktop_capture
from test_desktop_reader import WORKER, public_view
import wait_watch


BRIDGE = str(Path(__file__).resolve().with_name("desktop_bridge.py"))


class Bridge(unittest.TestCase):
    """Require a successful state exchange before injecting each refusal."""

    def test_controller_to_capture(self):
        """Check sparse inProgress, denial, stale replies and normal shutdown."""
        for fault in (None, "exitCode", "durationMs", "completedAt", "error",
                      "denied", "digest", "stale", "generation-loss"):
            with self.subTest(fault=fault):
                self.exercise(fault)

    def exercise(self, fault):
        """Run both CLI roles over dedicated sockets with a live fixture worker."""
        base = Path(os.environ["TMPDIR"])
        self.assertNotEqual(base.stat().st_dev, os.stat("/").st_dev)
        for directory in (base, Path("/")):
            info = os.statvfs(directory)
            self.assertGreaterEqual(info.f_bavail * info.f_frsize, 10 << 30)
        with ExitStack() as stack:
            def hold(path):
                """Retain a read-only fixture object until child shutdown."""
                fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW)
                stack.callback(os.close, fd)
                return fd

            volume = hold(base)
            work = Path(stack.enter_context(tempfile.TemporaryDirectory(dir=base)))
            command = [sys.executable, "-IB", "-c", WORKER]
            server = stack.enter_context(subprocess.Popen(
                [sys.executable, "-IB", "-c",
                 "import subprocess,sys; sys.exit(subprocess.call(sys.argv[2:], "
                 "pass_fds=(int(sys.argv[1]),)))", str(volume), *command],
                cwd=work, pass_fds=(volume,), stdin=subprocess.PIPE, stdout=subprocess.PIPE))
            stack.callback(server.stdin.close)
            record = dict(task="fixture", revision=2, thread="fixture-thread", input="a"*64)
            server.stdin.write(json.dumps(record).encode() + b"\n")
            server.stdin.flush()
            chain = [int(server.stdout.readline()), server.pid, os.getpid()]
            first = dict(client=chain[-1], server=server.pid, worker=chain[0], ancestry=chain,
                         thread=record["thread"], turn="turn", profile="fixture-profile",
                         authenticated=True, start=1, input_sha256=record["input"])
            observation = dict(first=first, task="fixture", revision=2, step="step",
                               attempt=work.name, domain=wait_watch.domain(),
                               ticks=list(map(wait_watch.producer, chain)))
            directory, step = hold(work), hold(work / "step.json")
            program = hold(Path(sys.executable).resolve())
            line = shlex.join(command)
            binding = dict(observation=observation, command_id="event",
                           command_sha256=hashlib.sha256(line.encode()).hexdigest(),
                           checkpoint="step.json", terminal=["receipt.json"],
                           ctime_ns=os.fstat(step).st_ctime_ns,
                           work_ctime_ns=os.fstat(directory).st_ctime_ns)

            def launch(mode, sockets, extra=(), **metadata):
                """Pass only each role's endpoints and close parent duplicates."""
                fds = tuple(sock.fileno() for sock in sockets) + extra
                child = stack.enter_context(subprocess.Popen(
                    [sys.executable, "-IB", BRIDGE, mode, "state", *map(str, fds)],
                    pass_fds=(*fds, volume), stdin=subprocess.PIPE,
                    stdout=subprocess.PIPE, stderr=subprocess.PIPE))
                for sock in sockets:
                    sock.close()
                child.stdin.write(json.dumps(dict(binding=binding, **metadata)).encode())
                child.stdin.close()
                return child

            pool = stack.enter_context(ThreadPoolExecutor(max_workers=1))
            pilot, peer, upstream, channel, public, source, generation, sampler = [
                stack.enter_context(sock) for _ in range(4)
                for sock in socket.socketpair(type=socket.SOCK_SEQPACKET)]
            observer = launch("observer", (channel, source, sampler), host_id="fixture-host")
            reader = launch("reader", (peer, upstream), (directory, step, program))
            for sock in (pilot, public, generation):
                stack.callback(sock.close)
            monitor = select.poll()
            monitor.register(pilot, select.POLLIN | select.POLLRDHUP)
            previous = None
            for problem in (None, fault):
                future = pool.submit(desktop_capture.exchange, pilot, "state", monitor)
                raw = public.recv(65536)
                request = json.loads(raw)
                self.assertEqual(request["method"], "read_thread")
                self.assertEqual(request["version"], 1)
                self.assertEqual(request["role"], "state")
                self.assertEqual(request["params"], dict(
                    hostId="fixture-host", threadId=first["thread"], includeTurns=True,
                    includeOutputs=False, turnLimit=1, itemLimit=100, maxOutputCharsPerItem=20000))
                if previous:
                    for key in ("nonce", "id"):
                        self.assertNotEqual(request[key], previous[key])
                page = public_view(first, "event", line)
                turn = page["turns"][0]
                if problem in ("exitCode", "durationMs"):
                    del turn["items"][0][problem]
                elif problem in ("completedAt", "error"):
                    del turn[problem]
                reply = dict(id=request["id"], request_sha256=hashlib.sha256(raw).hexdigest(),
                             result=json.dumps(page))
                if problem == "digest":
                    reply["request_sha256"] = "0"*64
                elif problem == "stale":
                    reply["id"] = previous["id"]
                elif problem == "denied":
                    del reply["result"]
                    reply["error"] = "private-denial"
                public.sendall(json.dumps(reply).encode())
                wire = generation.recv(65536)
                if problem in (None, "generation-loss"):
                    query = json.loads(wire)
                    self.assertEqual(query["method"], "observe")
                    self.assertEqual(query["nonce"], request["nonce"])
                    self.assertEqual(query["params"], dict(
                        hostId="fixture-host", threadId=first["thread"], turnId="turn",
                        commandId="event", read_id=request["id"]))
                    if problem:
                        generation.close()
                    else:
                        generation.sendall(json.dumps(dict(
                            id=query["id"], request_sha256=hashlib.sha256(wire).hexdigest(),
                            result=observation)).encode())
                else:
                    self.assertEqual(wire, b"", "unexpected generation request")
                if problem:
                    with self.assertRaises(EOFError):
                        future.result()
                    self.assertEqual(public.recv(1), b"")
                else:
                    self.assertEqual(future.result(), observation)
                previous = request
            pilot.close()
            for child in (reader, observer):
                self.assertEqual(child.wait(), int(bool(fault)))
                self.assertEqual(child.stdout.read(), b"")
                self.assertEqual(child.stderr.read(), (
                    b"Desktop bridge refused: check admission, channels and fresh evidence\n"
                    if fault else b""))


if __name__ == "__main__":
    unittest.main()
