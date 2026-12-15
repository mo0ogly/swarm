"""Source regression for an explicitly admitted isolated SWARM2 recipe only.

Exercise the real pipeline, six bridge processes and one fixture worker.
Only the two external providers per role are simulated. No Desktop access.
"""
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

import desktop_witness as witness
from test_desktop_reader import WORKER, public_view
import wait_watch


PIPELINE = str(Path(__file__).resolve().with_name("desktop_pipeline.py"))
INVALID = ("thread", "revision", "boolean", "empty-host", "extra-field")


class Pipeline(unittest.TestCase):
    """Check a complete witness before each loss on a separate attempt."""

    def test_capture_and_loss(self):
        """Check admission before provider I/O and reconcile losses without replay."""
        for fault in (*INVALID, "before", "after"):
            with self.subTest(fault=fault):
                self.exercise(None)
                self.exercise(fault)

    def exercise(self, fault):
        """Pin real Linux objects and drive the public CLI with a single recipient."""
        base = Path(os.environ["TMPDIR"])
        self.assertNotEqual(base.stat().st_dev, os.stat("/").st_dev)
        for directory in (base, Path("/")):
            info = os.statvfs(directory)
            self.assertGreaterEqual(info.f_bavail * info.f_frsize, 10 << 30)
        with ExitStack() as stack:
            def hold(path):
                """Keep a fixture object open until all children have exited."""
                fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW)
                stack.callback(os.close, fd)
                return fd

            volume = hold(base)
            root = Path(stack.enter_context(tempfile.TemporaryDirectory(dir=base)))
            work, outside = root / "work", root / "evidence"
            work.mkdir(mode=0o700)
            outside.mkdir(mode=0o700)
            os.fsync(hold(root))
            folder = hold(outside)
            command = [sys.executable, "-IB", "-c", WORKER]
            server = stack.enter_context(subprocess.Popen(
                [sys.executable, "-IB", "-c",
                 "import subprocess,sys; sys.exit(subprocess.call(sys.argv[2:], "
                 "pass_fds=(int(sys.argv[1]),)))", str(volume), *command],
                cwd=work, pass_fds=(volume,), stdin=subprocess.PIPE, stdout=subprocess.PIPE))
            stack.callback(server.stdin.close)
            record = dict(task="fixture", revision=1, thread="fixture-thread", input="a"*64)
            server.stdin.write(json.dumps(record).encode() + b"\n")
            server.stdin.flush()
            chain = [int(server.stdout.readline()), server.pid, os.getpid()]
            first = dict(client=chain[-1], server=server.pid, worker=chain[0], ancestry=chain,
                         thread=record["thread"], turn="turn", profile="fixture-profile",
                         authenticated=True, start=1, input_sha256=record["input"])
            observed = dict(first=first, task="fixture", revision=1, step="step",
                            attempt=root.name, domain=wait_watch.domain(),
                            ticks=list(map(wait_watch.producer, chain)))
            directory, step = hold(work), hold(work / "step.json")
            program = hold(Path(sys.executable).resolve())
            line = shlex.join(command)
            binding = dict(observation=observed, command_id="event",
                           command_sha256=hashlib.sha256(line.encode()).hexdigest(),
                           checkpoint="step.json", terminal=["receipt.json"],
                           ctime_ns=os.fstat(step).st_ctime_ns,
                           work_ctime_ns=os.fstat(directory).st_ctime_ns)
            scope = {k: observed[k] for k in ("task", "revision", "attempt", "step")}
            scope.update({k: first[k] for k in ("thread", "profile", "input_sha256", "turn")})
            host = "fixture-host"
            if fault == "thread":
                scope["thread"] = "other-thread"
            elif fault == "revision":
                scope["revision"] = 2
            elif fault == "boolean":
                scope["revision"] = True  # Equality alone would accept True == 1.
            elif fault == "empty-host":
                host = " "
            elif fault == "extra-field":
                scope["unexpected"] = "extra"
            admission = dict(directory=str(outside.resolve()), reserve_bytes=10 << 30,
                             assignment=scope)
            evidence = outside / witness.NAME
            expected = witness.payload(**observed)
            roles = ("observe", "reread", "state")
            links = [("control", "")] + [(role, method) for role in roles
                                          for method in ("read_thread", "observe")]
            with ExitStack() as children, ExitStack() as wires:
                ends = {}
                passed = []
                for key in links:
                    local, remote = socket.socketpair(type=socket.SOCK_SEQPACKET)
                    ends[wires.enter_context(local)] = key
                    passed.append(wires.enter_context(remote))
                control = next(iter(ends))
                fds = (volume, folder, directory, step, program, *(s.fileno() for s in passed))
                child = children.enter_context(subprocess.Popen(
                    [sys.executable, "-IB", PIPELINE, *map(str, fds)], pass_fds=fds,
                    stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE))
                for sock in passed:
                    sock.close()
                control.sendall(json.dumps(dict(binding=binding, admission=admission,
                                                host_id=host)).encode())
                reads, replies, ids = [], [], set()
                pending = {}
                original = None
                while ends:
                    ready, _, _ = select.select(list(ends), [], [])
                    for sock in ready:
                        role, method = ends[sock]
                        packet = sock.recv(65536)
                        if not packet:
                            del ends[sock]
                            continue
                        query = json.loads(packet)
                        if sock is control:
                            replies.append(query)
                            continue
                        self.assertNotIn(fault, INVALID, "provider contacted before admission")
                        self.assertEqual((query["role"], query["method"]), (role, method))
                        self.assertNotIn(query["id"], ids)
                        ids.add(query["id"])
                        if method == "read_thread":
                            self.assertNotIn(role, pending)
                            pending[role] = (query["nonce"], query["id"])
                            reads.append(role)
                            if role == "observe":
                                self.assertFalse(evidence.exists())
                                if fault == "before":
                                    del ends[sock]
                                    sock.close()
                                    continue
                            if role == "reread":
                                self.assertEqual(evidence.read_bytes(), expected)
                                original = evidence.stat()
                                if fault == "after":
                                    # Keep this provider silent. Only control loss cancels.
                                    del ends[control]
                                    control.close()
                                    continue
                            result = json.dumps(public_view(first, "event", line))
                        else:
                            self.assertEqual(pending.pop(role),
                                             (query["nonce"], query["params"]["read_id"]))
                            result = observed
                        sock.sendall(json.dumps(dict(id=query["id"], result=result,
                            request_sha256=hashlib.sha256(packet).hexdigest())).encode())
                self.assertEqual(child.wait(), int(fault is not None))
                self.assertEqual(child.stdout.read(), b"")
                self.assertEqual(child.stderr.read(), (
                    b"Desktop pipeline refused or uncertain. Reconcile retained evidence.\n"
                    if fault else b""))
            if fault in INVALID:
                self.assertEqual((ids, reads, replies, os.listdir(folder)), (set(), [], [], []))
                return
            sequence = ["state", "observe", "state", "state", "reread", "state", "state"]
            self.assertEqual(reads, sequence[:{"before": 2, "after": 5, None: 7}[fault]])
            self.assertEqual(len(replies), int(fault is None))
            if fault == "before":
                self.assertEqual(os.listdir(folder), [])
                return
            self.assertEqual(os.listdir(folder), [witness.NAME])
            self.assertIsNotNone(original)
            witness.reread(folder, expected, original)
            self.assertEqual(original.st_ctime_ns, evidence.stat().st_ctime_ns)
            if fault is None:
                self.assertFalse(pending)
                self.assertEqual(witness.confirm(folder, replies[0], **observed),
                                 hashlib.sha256(expected).hexdigest())


if __name__ == "__main__":
    unittest.main()
