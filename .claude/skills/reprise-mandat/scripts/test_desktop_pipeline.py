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
import unittest
from unittest.mock import patch

import desktop_controller as controller
import desktop_capture
import desktop_sources as sources
import desktop_witness as witness
from test_desktop_reader import WORKER, fixture, public_view
import wait_watch


INVALID = ("thread", "revision", "boolean", "empty-host", "extra-field")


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

    def test_host_sources(self):
        """Check the host API with actual bridges before each source-side failure."""
        for fault in ("thread", "oversize", "source-loss", "cancel-source", "final-mismatch"):
            with self.subTest(fault=fault):
                self.exercise(None, integrated=True)
                self.exercise(fault, integrated=True)

    def test_source_requests(self):
        """Reject foreign requests before use and stale provider replies before forwarding."""
        self.measurement_contract()
        for fault in ("role", "channel", "version", "host", "thread", "cursor", "limit",
                      "boolean", "duplicate", "oversize", "reused-id", "reused-nonce",
                      "turn", "command", "read-id", "nonce", "stale-measure"):
            with self.subTest(fault=fault):
                self.protocol(None)
                self.protocol(fault)

    def measurement_contract(self):
        """Require a valid control before each altered reply, including a final replay."""
        first = dict(thread="thread", turn="turn", profile="profile", authenticated=True,
                     input_sha256="b"*64, start=1, client=1, server=2, worker=3, ancestry=[3, 2, 1])
        observed = dict(first=first, task="fixture", attempt="attempt", revision=2,
                        step="step", ticks=[3, 2, 1], domain="a"*64)
        pinned = witness.payload(**observed)
        current = dict(role="final", nonce="1"*64, read_id="2"*64, attempt="attempt",
                       hostId="fixture-host", threadId="thread", turnId="turn",
                       commandId="event", command_sha256=hashlib.sha256(b"command").hexdigest())
        valid = dict(context=current, observation=observed)
        previous = dict(current, role="state", nonce="3"*64)
        used = {previous["nonce"], previous["read_id"], "4"*64}
        for repeated in used:
            with patch.object(sources.secrets, "token_hex",
                              side_effect=[current["nonce"], repeated]) as draw:
                self.assertEqual(sources._final_context(previous, used), current)
                with self.assertRaises(ValueError):
                    sources._final_context(previous, used)
                self.assertEqual(draw.call_count, 2)

        def verify(reply):
            """Use the host validator with a fixed return, independent of supplied arguments."""
            return sources._measure(lambda fd, **params: reply, 7, current, pinned)

        for key in current:
            with self.subTest(field=key):
                self.assertEqual(verify(valid), observed)
                with self.assertRaises(ValueError):
                    verify(dict(valid, context={**current, key: "f"*64}))
        for invalid in (observed, dict(valid, extra=True), dict(valid, context={}),
                        dict(valid, context=dict(current, nonce=True)),
                        dict(valid, context=previous),
                        dict(valid, observation=dict(observed, attempt="foreign"))):
            self.assertEqual(verify(valid), observed)
            with self.assertRaises(ValueError):
                verify(invalid)

    def protocol(self, fault):
        """Drive a valid state pair then attempt the next read and measurement."""
        first = dict(thread="thread", turn="turn", profile="profile", authenticated=True,
                     input_sha256="b"*64, start=1, client=1, server=2, worker=3, ancestry=[3, 2, 1])
        observed = dict(first=first, task="fixture", attempt="attempt", revision=2,
                        step="step", ticks=[3, 2, 1], domain="a"*64)
        binding = dict(observation=observed, command_id="event",
                       command_sha256=hashlib.sha256(b"command").hexdigest())
        calls, measurements = [], []

        def read(fd, **params):
            """Count a public request and return only the synthetic command page."""
            calls.append("read")
            return json.dumps(public_view(first, "event", "command"))

        def measure(fd, **params):
            """Replay the first envelope only when testing a stale provider response."""
            calls.append("measure")
            measurements.append(dict(context=params, observation=observed))
            return measurements[0 if fault == "stale-measure" else -1]

        with ThreadPoolExecutor(max_workers=1) as pool, ExitStack() as peers, ExitStack() as setup:
            cancel, signal = socket.socketpair()
            peers.enter_context(cancel)
            peers.enter_context(signal)
            channels, remote, actions = {}, {}, {}
            for role in ("observe", "reread", "state"):
                for method, operation in (("read_thread", read), ("observe", measure)):
                    key = (role, method)
                    local, peer = socket.socketpair(type=socket.SOCK_SEQPACKET)
                    channels[key] = setup.enter_context(local)
                    remote[key] = peers.enter_context(peer)
                    actions[key] = operation
            service = pool.submit(sources._serve, channels, actions, cancel.fileno(),
                                  "fixture-host", binding)
            setup.pop_all()
            generation_fault = fault in ("turn", "command", "read-id", "nonce", "stale-measure")
            for index, role in enumerate(("state", "observe")):
                token = f"{3*index+1:064x}"
                nonce = f"{3*index+2:064x}"
                for method in ("read_thread", "observe"):
                    public = method == "read_thread"
                    params = (dict(hostId="fixture-host", threadId="thread", includeTurns=True,
                                   includeOutputs=False, turnLimit=1, itemLimit=100,
                                   maxOutputCharsPerItem=20000) if public else
                              dict(hostId="fixture-host", threadId="thread", turnId="turn",
                                   commandId="event", read_id=token))
                    query = dict(version=1, role=role, method=method, nonce=nonce,
                                 id=token if public else f"{3*index+3:064x}", params=params)
                    endpoint = remote[role, method]
                    bad = index == 1 and fault is not None and public != generation_fault
                    if bad:
                        if fault == "channel":
                            endpoint = remote["reread", method]
                        query.update({
                            "role": dict(role="state"), "version": dict(version=True),
                            "reused-id": dict(id=f"{1:064x}"), "reused-nonce": dict(nonce=f"{2:064x}"),
                            "nonce": dict(nonce="a"*64),
                        }.get(fault, {}))
                        params.update({
                            "host": dict(hostId="other"), "thread": dict(threadId="other"),
                            "cursor": dict(cursor=None), "limit": dict(turnLimit=True),
                            "boolean": dict(includeOutputs=0), "turn": dict(turnId="other"),
                            "command": dict(commandId="other"), "read-id": dict(read_id="c"*64),
                        }.get(fault, {}))
                    wire = json.dumps(query).encode()
                    if bad and fault == "duplicate":
                        wire = b'{"version":1,' + wire[1:]
                    if bad and fault == "oversize":
                        wire = wire.ljust(65537)
                    before = list(calls)
                    self.assertEqual(endpoint.send(wire, socket.MSG_DONTWAIT), len(wire))
                    try:
                        answer = endpoint.recv(65536)
                    except ConnectionResetError:
                        # Closing with the wrong-channel packet unread can reset its peer.
                        if not bad or fault != "channel":
                            raise
                        answer = b""
                    if bad:
                        self.assertEqual(answer, b"")
                        with self.assertRaises((ValueError, EOFError)):
                            service.result()
                        self.assertEqual(calls, before + (["measure"] if fault == "stale-measure" else []))
                        return
                    reply = json.loads(answer)
                    self.assertEqual(reply["id"], query["id"])
                    self.assertEqual(reply["request_sha256"], hashlib.sha256(wire).hexdigest())
                    if not public:
                        self.assertEqual(reply["result"], observed)
            self.assertIsNone(fault)
            self.assertEqual(calls, ["read", "measure"] * 2)
            signal.sendall(b"x")
            with self.assertRaises(EOFError):
                service.result()

    def exercise(self, fault, direct=False, integrated=False):
        """Pin real Linux objects and drive the public CLI with a single recipient."""
        with ExitStack() as stack:
            mode = "sources" if integrated else "pipeline" if direct else "controller"
            volume, folder, root, work, directory, outside, storage, env, hold = fixture(
                stack, mode + "-" + (fault or "ok"))
            command = [sys.executable, "-IB", "-c", WORKER]
            server = stack.enter_context(subprocess.Popen(
                [sys.executable, "-IB", "-c",
                 "import subprocess,sys; sys.exit(subprocess.call(sys.argv[2:], "
                 "pass_fds=(int(sys.argv[1]),)))", str(volume), *command],
                cwd=work, env=env, pass_fds=(volume,),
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
            step = hold(work / "step.json")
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
            admission = dict(directory=str(outside.resolve()), reserve_bytes=storage.reserve_bytes,
                             assignment=scope)
            if fault == "reserve":
                admission["reserve_bytes"] -= 1
            evidence = outside / witness.NAME
            expected = witness.payload(**observed)
            roles = ("observe", "reread", "state")
            objects = (volume, folder, directory, step, program)
            if integrated:
                cancel, signal = socket.socketpair()
                stack.enter_context(cancel)
                stack.enter_context(signal)
                calls, originals = [], []
                measurements = []

                def envelope(role, params, observation):
                    """Check each actual host challenge before simulating a provider response."""
                    nonce, read_id = params["nonce"], params["read_id"]
                    self.assertRegex(nonce, "^[0-9a-f]{64}$")
                    self.assertRegex(read_id, "^[0-9a-f]{64}$")
                    self.assertEqual(params, dict(hostId=host, threadId=first["thread"],
                        turnId=first["turn"], commandId="event", command_sha256=binding["command_sha256"],
                        attempt=observed["attempt"], role=role, nonce=nonce, read_id=read_id))
                    self.assertNotEqual(nonce, read_id)
                    self.assertNotIn(nonce, [token for pair in measurements for token in pair])
                    if role == "final":
                        self.assertEqual(read_id, measurements[-1][1])
                    else:
                        self.assertNotIn(read_id, [token for pair in measurements for token in pair])
                    measurements.append((nonce, read_id))
                    return dict(context=params, observation=observation)

                def sample():
                    """Simulate identity only. Remeasure the actual fixture PID chain."""
                    return dict(observed, first=dict(first), domain=wait_watch.domain(),
                                ticks=list(map(wait_watch.producer, chain)))

                def capabilities(role):
                    """Provide only the two external operations for this fixture role."""
                    def read(fd, **params):
                        """Check the scoped call, record its role and simulate page loss or cancellation."""
                        self.assertEqual(fd, cancel.fileno())
                        self.assertEqual(params, dict(hostId="fixture-host", threadId=first["thread"],
                            includeTurns=True, includeOutputs=False, turnLimit=1,
                            itemLimit=100, maxOutputCharsPerItem=20000))
                        calls.append((role, "read"))
                        page = public_view(first, "event", line)
                        if fault == "oversize":
                            page["thread"]["preview"] = "x" * 65536
                        if role == "reread":
                            self.assertEqual(evidence.read_bytes(), expected)
                            originals.append(evidence.stat())
                            if fault == "source-loss":
                                raise OSError("private-source-failure")
                            if fault == "cancel-source":
                                signal.sendall(b"x")
                        return json.dumps(page)

                    def measure(fd, **params):
                        """Check the correlated target, record the call and sample the fixture processes."""
                        self.assertEqual(fd, cancel.fileno())
                        calls.append((role, "measure"))
                        return envelope(role, params, sample())
                    return read, measure

                def final(fd, **params):
                    """Observe after the real child return without access to its reply."""
                    self.assertEqual(fd, cancel.fileno())
                    calls.append(("final", "measure"))
                    fresh = sample()
                    if fault == "final-mismatch":
                        fresh["first"]["turn"] = "other-turn"
                    return envelope("final", params, fresh)

                args = dict(objects=objects, cancel_fd=cancel.fileno(), storage=storage,
                            admission=admission, binding=binding, host_id=host,
                            sources={role: capabilities(role) for role in roles}, observe=final)
                if fault is None:
                    ack = sources.capture(**args)
                    self.assertEqual(witness.confirm(folder, ack, **sample()),
                                     hashlib.sha256(expected).hexdigest())
                else:
                    with self.assertRaises(controller.Unconfirmed) as refusal:
                        sources.capture(**args)
                    self.assertNotIn("private", str(refusal.exception))
                    self.assertIsNone(refusal.exception.__context__)
                order = ("state", "observe", "state", "state", "reread", "state", "state")
                full = [(r, op) for r in order for op in ("read", "measure")] + [("final", "measure")]
                count = {"thread": 0, "oversize": 1, "source-loss": 9, "cancel-source": 9}
                self.assertEqual(calls, full[:count.get(fault, len(full))])
                if fault in ("thread", "oversize"):
                    self.assertEqual(os.listdir(folder), [])
                else:
                    original, = originals
                    self.assertEqual(os.listdir(folder), [witness.NAME])
                    witness.reread(folder, expected, original)
                    self.assertEqual(evidence.stat().st_ctime_ns, original.st_ctime_ns)
                return
            links = [(role, method) for role in roles for method in ("read_thread", "observe")]
            with ThreadPoolExecutor(max_workers=1) as pool, ExitStack() as children, ExitStack() as wires:
                ends = {}
                passed = []
                for key in links:
                    local, remote = socket.socketpair(type=socket.SOCK_SEQPACKET)
                    ends[wires.enter_context(local)] = key
                    passed.append(wires.enter_context(remote))
                if direct:
                    self.assertIn(fault, INVALID)
                    local, remote = socket.socketpair(type=socket.SOCK_SEQPACKET)
                    wires.enter_context(local)
                    wires.enter_context(remote)
                    fds = (*objects, remote.fileno(), *(sock.fileno() for sock in passed))
                    packet = json.dumps(dict(admission=admission, binding=binding, host_id=host)).encode()
                    self.assertEqual(local.send(packet, socket.MSG_DONTWAIT), len(packet))
                    options = desktop_capture.pq01_child(storage.pq01_minimum, env)
                    child = children.enter_context(subprocess.Popen(
                        [sys.executable, "-IB", controller.PIPELINE, *options, *map(str, fds)],
                        pass_fds=fds, env=env, stdin=subprocess.DEVNULL,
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
