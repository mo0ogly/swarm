"""Source regression for an explicitly admitted isolated SWARM2 recipe only.

Exercise the controller, real pipeline, six bridges and a fixture worker.
External providers and final authentication are simulated. No Desktop access.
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

import desktop_controller as controller
import desktop_witness as witness
from test_desktop_reader import WORKER, public_view
import wait_watch


INVALID = ("thread", "revision", "boolean", "empty-host", "extra-field")
SWARM2 = Path("/run/media/fpizzi/SWARM2")


class Pipeline(unittest.TestCase):
    """Check a complete witness before each loss on a separate attempt."""

    def test_receipt_framing(self):
        """Check packet framing alone. A parsed record never qualifies evidence."""
        value = dict(attempt="fixture", step="step", ticks=[3, 2, 1],
                     domain="a"*64, sha256="b"*64)
        valid = json.dumps(value).encode()

        def parse(packets):
            """Use actual Linux sequenced packets, including a zero-length record."""
            with ExitStack() as stack:
                reader, writer, cancel, _ = [
                    stack.enter_context(sock) for _ in range(2)
                    for sock in socket.socketpair(type=socket.SOCK_SEQPACKET)]
                for packet in packets:
                    self.assertEqual(writer.send(packet, socket.MSG_DONTWAIT), len(packet))
                writer.close()
                return controller.receive(reader, cancel.fileno())

        for packets in ((), (valid, valid), (valid, b""), (valid.ljust(65537),),
                        (valid[:-1] + b',"step":"step"}',), (b'{}',)):
            self.assertEqual(parse((valid,)), value)
            with self.assertRaises(ValueError):
                parse(packets)

    def test_capture_and_loss(self):
        """Check admission before provider I/O and reconcile losses without replay."""
        for fault in (*INVALID, "reserve", "before", "after", "contradiction", "cancel-final"):
            with self.subTest(fault=fault):
                self.exercise(None)
                self.exercise(fault)
                if fault in INVALID:
                    # Preserve the inner boundary on a separate fresh fixture.
                    self.exercise(None)
                    self.exercise(fault, direct=True)

    def exercise(self, fault, direct=False):
        """Pin real Linux objects and drive the public CLI with a single recipient."""
        with ExitStack() as stack:
            def hold(path):
                """Keep a fixture object open until all children have exited."""
                fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW)
                stack.callback(os.close, fd)
                return fd

            volume = hold(SWARM2)
            base = Path(os.environ["TMPDIR"])
            self.assertTrue(all(os.environ[key] == str(base) for key in ("TMPDIR", "TMP", "TEMP")))
            storage = controller.Storage(SWARM2, "569185ea-9043-4407-a987-83c4bb83ac22",
                                         SWARM2 / "tmp", base, SWARM2 / "swarm-evidence", 10 << 30)
            base, evidence_root = controller.roots(volume, storage)
            temp_fd, evidence_fd = hold(base), hold(evidence_root)
            root = Path(stack.enter_context(tempfile.TemporaryDirectory(
                dir=f"/proc/self/fd/{temp_fd}"))).resolve(strict=True)
            self.assertEqual(root.parent, base)
            work = Path(f"/proc/self/fd/{temp_fd}") / root.name / "work"
            outside = evidence_root / root.name
            work.mkdir(mode=0o700)
            os.mkdir(root.name, 0o700, dir_fd=evidence_fd)
            os.fsync(evidence_fd)
            folder = hold(Path(f"/proc/self/fd/{evidence_fd}") / root.name)
            command = [sys.executable, "-IB", "-c", WORKER]
            server = stack.enter_context(subprocess.Popen(
                [sys.executable, "-IB", "-c",
                 "import subprocess,sys; sys.exit(subprocess.call(sys.argv[2:], "
                 "pass_fds=(int(sys.argv[1]),)))", str(volume), *command],
                cwd=work.resolve(strict=True), pass_fds=(volume,),
                stdin=subprocess.PIPE, stdout=subprocess.PIPE))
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
            if fault == "reserve":
                admission["reserve_bytes"] -= 1
            evidence = outside / witness.NAME
            expected = witness.payload(**observed)
            roles = ("observe", "reread", "state")
            links = [(role, method) for role in roles for method in ("read_thread", "observe")]
            with ThreadPoolExecutor(max_workers=1) as pool, ExitStack() as children, ExitStack() as wires:
                ends = {}
                passed = []
                for key in links:
                    local, remote = socket.socketpair(type=socket.SOCK_SEQPACKET)
                    ends[wires.enter_context(local)] = key
                    passed.append(wires.enter_context(remote))
                objects = (volume, folder, directory, step, program)
                if direct:
                    self.assertIn(fault, INVALID)
                    local, remote = socket.socketpair(type=socket.SOCK_SEQPACKET)
                    wires.enter_context(local)
                    wires.enter_context(remote)
                    fds = (*objects, remote.fileno(), *(sock.fileno() for sock in passed))
                    packet = json.dumps(dict(admission=admission, binding=binding, host_id=host)).encode()
                    self.assertEqual(local.send(packet, socket.MSG_DONTWAIT), len(packet))
                    child = children.enter_context(subprocess.Popen(
                        [sys.executable, "-IB", controller.PIPELINE, *map(str, fds)],
                        pass_fds=fds, stdin=subprocess.DEVNULL,
                        stdout=subprocess.PIPE, stderr=subprocess.PIPE))
                    remote.close()
                    for sock in passed:
                        sock.close()
                    remaining = {local, *ends}
                    while remaining:
                        ready, _, _ = select.select(list(remaining), [], [])
                        for sock in ready:
                            self.assertEqual(sock.recv(65536), b"")
                            remaining.remove(sock)
                    self.assertEqual(child.wait(), 1)
                    self.assertEqual(child.stdout.read(), b"")
                    self.assertEqual(child.stderr.read(),
                        b"Desktop pipeline refused or uncertain. Reconcile retained evidence.\n")
                    self.assertEqual(os.listdir(folder), [])
                    return
                cancel, signal = socket.socketpair()
                wires.enter_context(cancel)
                wires.enter_context(signal)
                reads, replies, ids = [], [], set()
                pending = {}
                original = None
                confirmations = []

                def remeasure(cancel_fd):
                    """Sample fixture generation anew without receiving the acknowledgement."""
                    confirmations.append(cancel_fd)
                    fresh = dict(observed, first=dict(first), domain=wait_watch.domain(),
                                 ticks=list(map(wait_watch.producer, chain)))
                    if fault == "contradiction":
                        fresh["first"]["turn"] = "other-turn"
                    if fault == "cancel-final":
                        signal.sendall(b"x")
                    return fresh

                future = pool.submit(controller.capture,
                    objects=objects,
                    providers=tuple(passed), cancel_fd=cancel.fileno(), admission=admission,
                    binding=binding, host_id=host, observe=remeasure, storage=storage)
                while ends:
                    ready, _, _ = select.select(list(ends), [], [])
                    for sock in ready:
                        role, method = ends[sock]
                        packet = sock.recv(65536)
                        if not packet:
                            del ends[sock]
                            continue
                        query = json.loads(packet)
                        self.assertNotIn(fault, (*INVALID, "reserve"), "provider contacted before admission")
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
                                    signal.sendall(b"x")
                                    continue
                            result = json.dumps(public_view(first, "event", line))
                        else:
                            self.assertEqual(pending.pop(role),
                                             (query["nonce"], query["params"]["read_id"]))
                            result = observed
                        sock.sendall(json.dumps(dict(id=query["id"], result=result,
                            request_sha256=hashlib.sha256(packet).hexdigest())).encode())
                if fault is None:
                    replies.append(future.result())
                else:
                    with self.assertRaises(controller.Unconfirmed) as refusal:
                        future.result()
                    phase = ("admission" if fault in INVALID else
                             "storage" if fault == "reserve" else
                             "return" if fault in ("before", "after") else "confirmation")
                    self.assertEqual(str(refusal.exception),
                        f"Desktop capture unconfirmed during {phase}. Preserve originals and reconcile.")
                self.assertTrue(all(sock.fileno() == -1 for sock in passed))
                self.assertEqual(confirmations, [] if fault in (*INVALID, "reserve", "before", "after")
                                 else [cancel.fileno()])
            if fault in (*INVALID, "reserve"):
                self.assertEqual((ids, reads, replies, os.listdir(folder)), (set(), [], [], []))
                return
            sequence = ["state", "observe", "state", "state", "reread", "state", "state"]
            self.assertEqual(reads, sequence[:{"before": 2, "after": 5}.get(fault, 7)])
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
