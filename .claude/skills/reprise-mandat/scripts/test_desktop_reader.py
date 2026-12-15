"""Source regression for the real driver and readers. No Desktop or accounts.

Run only under the admitted external recipe guard. The public observer is a
test peer. The process tree, work record, terminal entries and sockets are real.
"""
from concurrent.futures import ThreadPoolExecutor
from contextlib import ExitStack
from dataclasses import replace
import errno
import hashlib
import copy
import json
import os
from pathlib import Path
import select
import shlex
import socket
import stat
import subprocess
import sys
import tempfile
import unittest

import desktop_capture
import desktop_controller as controller
import desktop_reader
import desktop_witness
import wait_watch


def public_view(first, event, command):
    """Model the sparse v1 form without using a real thread or its contents."""
    item = dict(type="commandExecution", id=event, command=command, cwd="private-cwd",
                status="inProgress", exitCode=None, durationMs=None)
    turn = dict(id=first["turn"], status="inProgress", error=None,
                completedAt=None, items=[item])
    return dict(schemaVersion=1, page=dict(order="newest_first", limit=1, hasMore=True,
                                          nextCursor="private-older-page"),
                thread=dict(id=first["thread"], hostId="fixture-host", kind="codex",
                            preview="private-preview", status=dict(type="active")), turns=[turn])


class Projection(unittest.TestCase):
    """Exercise raw JSON and request provenance at the authorized observer boundary."""

    def test_driver_eof_does_not_hide_source_loss(self):
        """Only an isolated idle driver EOF may finish a reader without a result."""
        for idle, both in ((True, False), (True, True), (False, False)):
            with self.subTest(idle=idle, both=both), ExitStack() as stack:
                monitor = select.poll()
                driver, peer, reader, source = [
                    stack.enter_context(sock) for _ in range(2)
                    for sock in socket.socketpair(type=socket.SOCK_SEQPACKET)]
                for channel in (peer, reader):
                    monitor.register(channel, select.POLLIN | select.POLLRDHUP)
                driver.close()
                if both:
                    source.close()
                if idle and not both:
                    self.assertIsNone(desktop_reader._receive(monitor, peer, idle=True))
                else:
                    with self.assertRaises(EOFError):
                        desktop_reader._receive(monitor, peer, idle=idle)

    def test_sparse_v1_and_partial_pages(self):
        """Check sparse complete, one-item partial and marked or unmarked prefixes."""
        first = dict(thread="thread", turn="turn", profile="profile", authenticated=True,
                     input_sha256="b"*64, start=1, client=1, server=2, worker=3, ancestry=[3, 2, 1])
        observed = dict(first=first, task="fixture", attempt="attempt", revision=2,
                        step="step", ticks=[3, 2, 1], domain="a"*64)
        command = "private-command".ljust(702, "z")
        pin = hashlib.sha256(command.encode()).hexdigest()
        binding = dict(observation=observed, command_id="event", command_sha256=pin)
        complete = public_view(first, "event", command)
        turn = complete["turns"][0]
        turn["items"][:0] = [dict(id=str(n), type="agentMessage", text="private-text")
                             for n in range(45)]
        calls = []

        def project(raw):
            """Record the exact request, return only the service's wire reply."""
            def read(**request):
                calls.append(request)
                return raw

            challenge = json.dumps(dict(role="state", nonce=f"{len(calls):064x}")).encode()
            return desktop_reader.observer_reply(
                challenge, "state", host_id="fixture-host", binding=binding,
                read_thread=read, observe=lambda: copy.deepcopy(observed))

        for fault in ("partial", "marked", "prefix", "null-flag", "duplicate-key",
                      "other-host", "wrong-order", "unknown-version", "extra-turn",
                      "cursor", "wrong-id", "missing-command", "completed"):
            with self.subTest(fault=fault):
                before = len(calls)
                reply = project(json.dumps(complete))
                self.assertNotIn(b"private-", reply)
                minimal = json.loads(reply)["page"]["turns"][0]
                self.assertIsNone(minimal["nextItemCursor"])
                self.assertIs(minimal["items"][-1]["commandTruncated"], False)
                self.assertEqual(minimal["items"][-1]["command_sha256"], pin)
                invalid = copy.deepcopy(complete)
                current = invalid["turns"][0]
                item = current["items"][-1]
                if fault == "partial":
                    current.update(items=[item], nextItemCursor="private-items")
                elif fault == "marked":
                    item.update(command=command[:200], commandTruncated=True)
                elif fault == "prefix":
                    item["command"] = command[:200]
                elif fault == "null-flag":
                    item["commandTruncated"] = None
                elif fault == "other-host":
                    invalid["thread"]["hostId"] = "elsewhere"
                elif fault == "wrong-order":
                    invalid["page"]["order"] = "oldest_first"
                elif fault == "unknown-version":
                    invalid["schemaVersion"] = True
                elif fault == "extra-turn":
                    invalid["turns"].append(current)
                elif fault == "cursor":
                    invalid["page"]["itemCursor"] = "inbound"
                elif fault == "wrong-id":
                    item["id"] = "other"
                elif fault == "missing-command":
                    del item["command"]
                elif fault == "completed":
                    item.update(status="completed", exitCode=0)
                raw = json.dumps(invalid)
                if fault == "duplicate-key":
                    raw = '{"schemaVersion":1,' + raw[1:]
                with self.assertRaisesRegex(ValueError, "projection") as failure:
                    project(raw)
                self.assertNotIn("private-", str(failure.exception))
                self.assertEqual(len(calls), before + 2)
        for request in calls:
            self.assertEqual(request, dict(hostId="fixture-host", threadId="thread",
                                           includeTurns=True, includeOutputs=False, turnLimit=1,
                                           itemLimit=100, maxOutputCharsPerItem=20000))


WORKER = """
import os, sys
with open("step.json", "xb", opener=lambda name, flags: os.open(name, flags, 0o600)) as step:
    step.write(sys.stdin.buffer.readline())
    step.flush()
    os.fsync(step.fileno())
print(os.getpid(), flush=True)
sys.stdin.buffer.read()
"""


def fixture(stack, case):
    """Pin one SWARM2 fixture through child exit and final evidence reinspection.

    Only the disposable tree is removed. Print a relative locator even on a
    post-publication refusal. Pin the operator minimum before creating anything.
    The launcher retains responsibility for projected capacity.
    """
    check = desktop_witness.require
    mount = Path("/run/media/fpizzi/SWARM2")
    base = Path(os.environ["TMPDIR"])
    check(all(os.environ[k] == str(base) for k in controller.TEMP_KEYS))
    uuid = "569185ea-9043-4407-a987-83c4bb83ac22"
    source = Path.home() / ".config/swarm/recipe-storage.json"
    original = source.read_bytes()
    minimum = desktop_capture.pq01_policy(original, mount, uuid)
    limits = desktop_capture.pq01_limits(minimum)
    policy = controller.Storage(mount, uuid, mount / "tmp", base, mount / "swarm-evidence",
                                limits[1], pq01_minimum=minimum)

    def hold(path, flags=os.O_RDONLY, parent=None):
        """Retain this exact object until all later stack callbacks finish."""
        fd = os.open(path, flags | os.O_NOFOLLOW, dir_fd=parent)
        stack.callback(os.close, fd)
        return fd

    volume = hold(mount, os.O_DIRECTORY)
    _, evidence = controller.roots(volume, policy)
    scratch = hold(base, os.O_DIRECTORY)
    destination = hold(evidence, os.O_DIRECTORY)

    def verify(fd, path):
        """Reject a changed mount, a redirected path or a replaced directory."""
        check(controller.mount_id(fd) == controller.mount_id(volume)
              and path.resolve(strict=True) == path and os.path.samestat(os.fstat(fd), path.stat()))

    verify(scratch, base)
    verify(destination, evidence)
    desktop_witness.private(scratch)
    attempt = Path(stack.enter_context(tempfile.TemporaryDirectory(
        prefix="pq01-", dir=f"/proc/self/fd/{scratch}"))).name
    root = base / attempt
    opened = hold(attempt, os.O_DIRECTORY, scratch)
    verify(opened, root)
    desktop_witness.private(opened)
    for name in ("work", "tmp"):
        os.mkdir(name, 0o700, dir_fd=opened)
    work = root / "work"
    work_fd = hold("work", os.O_DIRECTORY, opened)
    temp = hold("tmp", os.O_DIRECTORY, opened)
    storage = replace(policy, temporary=root / "tmp")
    controller.roots(volume, storage)
    verify(work_fd, work)
    verify(temp, storage.temporary)
    verify(destination, evidence)
    outside = evidence / attempt
    os.mkdir(attempt, 0o700, dir_fd=destination)
    os.fsync(destination)
    folder = hold(attempt, os.O_DIRECTORY, destination)
    desktop_witness.private(folder)
    verify(folder, outside)
    check(not os.listdir(folder))
    reference = dict(fixture=case, directory=str(outside.relative_to(mount)))

    def seal():
        """Sync, reopen and hash retained bytes without printing witness content."""
        check(original == source.read_bytes() and limits == desktop_capture.pq01_limits(minimum))
        controller.roots(volume, storage)
        for fd, path in ((scratch, base), (opened, root), (temp, storage.temporary),
                         (work_fd, work), (destination, evidence), (folder, outside)):
            verify(fd, path)
        os.fsync(folder)
        os.fsync(destination)
        names = os.listdir(folder)
        check(names in ([], [desktop_witness.NAME]))
        if names:
            fd = os.open(desktop_witness.NAME, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK,
                         dir_fd=folder)
            with os.fdopen(fd, "rb") as stream:
                info = os.fstat(fd)
                check(stat.S_ISREG(info.st_mode) and info.st_nlink == 1)
                os.fsync(fd)
                raw = stream.read()
                desktop_witness.reread(folder, raw, info)
            reference["sha256"] = hashlib.sha256(raw).hexdigest()
        controller.roots(volume, storage)
        print(json.dumps(dict(reference, retained=bool(names))), flush=True)

    stack.callback(seal)
    print(json.dumps(reference), flush=True)
    env = {key: str(storage.temporary) for key in controller.TEMP_KEYS}
    return volume, folder, root, work, work_fd, outside, storage, env, hold


class Readers(unittest.TestCase):
    """Compare a working capture to a single fault after actual publication."""

    def exercise(self, fault=None):
        """Drive three socket services against an isolated, still-running command."""
        with ExitStack() as stack:
            volume, folder, root, work, work_fd, outside, storage, env, hold = fixture(
                stack, "reader-" + (fault or "ok"))
            program = hold(Path(sys.executable).resolve())
            command = [sys.executable, "-IB", "-c", WORKER]
            server = stack.enter_context(subprocess.Popen(
                [sys.executable, "-IB", "-c",
                 "import subprocess,sys; sys.exit(subprocess.call(sys.argv[2:], "
                 "pass_fds=(int(sys.argv[1]),)))", str(volume), *command],
                cwd=work, env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                pass_fds=(volume,)))
            stack.callback(server.stdin.close)
            checkpoint = work / "step.json"
            receipt = work / "receipt.json"
            record = dict(task="fixture", revision=2, thread="fixture-thread",
                          input=hashlib.sha256(b"input").hexdigest())
            server.stdin.write(json.dumps(record).encode() + b"\n")
            server.stdin.flush()
            worker = int(server.stdout.readline())
            original = hold(checkpoint)
            chain = [worker, server.pid, os.getpid()]
            first = dict(client=chain[-1], server=server.pid, worker=worker, ancestry=chain,
                         thread=record["thread"], turn="fixture-turn", profile="fixture-profile",
                         authenticated=True, start=1, input_sha256=record["input"])
            observation = dict(task=record["task"], revision=record["revision"],
                               step="fixture-step", attempt=root.name, first=first,
                               domain=wait_watch.domain(), ticks=list(map(wait_watch.producer, chain)))
            digest = hashlib.sha256(shlex.join(command).encode()).hexdigest()
            binding = dict(observation=observation, command_id="fixture-command",
                           command_sha256=digest, checkpoint=checkpoint.name,
                           work_ctime_ns=os.fstat(work_fd).st_ctime_ns,
                           terminal=[receipt.name], ctime_ns=os.fstat(original).st_ctime_ns)
            scope = {k: observation[k] for k in ("task", "revision", "step", "attempt")}
            scope.update({k: first[k] for k in ("thread", "turn", "profile", "input_sha256")})
            evidence = outside / desktop_witness.NAME
            seen = []
            exited = []

            def external(channel, role):
                """Run both real socket endpoints. Substitute only the two trusted sources."""
                def read(**request):
                    seen.append(role)
                    page = public_view(first, binding["command_id"], shlex.join(command))
                    turn = page["turns"][0]
                    item = turn["items"][0]
                    if role == "reread":
                        self.assertEqual(evidence.read_bytes(),
                                         desktop_witness.payload(**observation))
                        if fault == "finished":
                            item.update(status="completed", exitCode=0, durationMs=1)
                        elif fault == "wrong-command":
                            item["id"] = "different"
                        elif fault == "turn":
                            turn["id"] = "different"
                        elif fault == "receipt":
                            receipt.write_bytes(b"partial")
                        elif fault == "withdrawn-receipt":
                            receipt.write_bytes(b"partial")
                            receipt.unlink()
                        elif fault == "replace":
                            checkpoint.unlink()
                            checkpoint.write_bytes(json.dumps(record).encode() + b"\n")
                        elif fault == "lost":
                            raise EOFError("source lost")
                        elif fault == "exit":
                            server.stdin.close()
                            self.assertEqual(server.wait(), 0)
                            # Keep this peer alive. Only the pidfd can cancel the wait.
                            self.assertEqual(channel.recv(65536), b"")
                            exited.append(True)
                            raise EOFError("worker ended")
                    return json.dumps(page)

                desktop_reader.serve_observer(
                    channel, role, host_id="fixture-host", binding=binding,
                    read_thread=read, observe=lambda: copy.deepcopy(observation))

            admission = dict(assignment=scope, directory=str(outside), reserve_bytes=storage.reserve_bytes)
            def release_unclaimed(fd, identity):
                """Close a channel left by a failed preflight, never a reused FD."""
                try:
                    if os.path.samestat(identity, os.fstat(fd)):
                        os.close(fd)
                except OSError as error:
                    if error.errno != errno.EBADF:
                        raise

            # One reader and one independent source peer per protocol channel.
            with ThreadPoolExecutor(max_workers=6) as pool, ExitStack() as wires:
                clients, readers, sources = [], [], []
                for role in ("observe", "reread", "state"):
                    driver, peer = socket.socketpair(type=socket.SOCK_SEQPACKET)
                    local, remote = socket.socketpair(type=socket.SOCK_SEQPACKET)
                    clients.append(driver.detach())
                    wires.callback(release_unclaimed, clients[-1], os.fstat(clients[-1]))
                    sources.append(pool.submit(external, remote, role))
                    readers.append(pool.submit(desktop_reader.serve, peer, local, role,
                                               binding=binding, work_fd=work_fd,
                                               checkpoint_fd=original, executable_fd=program))
                try:
                    if fault is None:
                        ack = desktop_capture.run(volume, folder, clients, admission,
                                                  pq01_minimum=storage.pq01_minimum)
                        self.assertEqual(desktop_witness.confirm(folder, ack, **observation),
                                         hashlib.sha256(evidence.read_bytes()).hexdigest())
                    else:
                        with self.assertRaises((ValueError, EOFError, OSError)):
                            desktop_capture.run(volume, folder, clients, admission,
                                                pq01_minimum=storage.pq01_minimum)
                finally:
                    wires.close()
                for index, source in enumerate(sources):
                    if index == 1 and fault in {"finished", "wrong-command", "turn", "lost", "exit"}:
                        phase = "public read" if fault in {"lost", "exit"} else "projection"
                        with self.assertRaisesRegex(ValueError, phase):
                            source.result()
                    else:
                        source.result()
                errors = [future.exception() for future in readers]
                if fault is None:
                    self.assertEqual(errors, [None] * 3)
                else:
                    self.assertIsInstance(errors[1], (ValueError, EOFError, OSError))
            self.assertEqual(seen.count("reread"), 1)
            self.assertEqual(exited, [True] if fault == "exit" else [])
            if fault is None:
                self.assertEqual(seen, ["state", "observe", "state", "state",
                                        "reread", "state", "state"])
            self.assertEqual(evidence.read_bytes(), desktop_witness.payload(**observation))
            old = evidence.stat()
            with self.assertRaises(FileExistsError):
                desktop_capture.run(volume, folder, clients, admission,
                                    pq01_minimum=storage.pq01_minimum)
            self.assertTrue(os.path.samestat(old, evidence.stat()))
            self.assertEqual(old.st_ctime_ns, evidence.stat().st_ctime_ns)

    def test_live_turn_is_not_a_live_command(self):
        """The public turn remains active while its command finishes or changes."""
        for fault in ("finished", "wrong-command", "turn"):
            with self.subTest(fault=fault):
                self.exercise()
                self.exercise(fault)

    def test_reopen_after_publication(self):
        """Reject a new receipt or an identical replacement during the fresh read."""
        for fault in ("receipt", "withdrawn-receipt", "replace"):
            with self.subTest(fault=fault):
                self.exercise()
                self.exercise(fault)

    def test_lost_reply_and_worker_exit(self):
        """Drop a reply or let the real worker finish. Do not retry publication."""
        for fault in ("lost", "exit"):
            with self.subTest(fault=fault):
                self.exercise()
                self.exercise(fault)
