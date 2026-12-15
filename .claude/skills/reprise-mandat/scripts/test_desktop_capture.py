"""Public CLI regression on synthetic channels. Never open a Desktop profile."""
from contextlib import ExitStack
import hashlib
import json
import os
from pathlib import Path
import selectors
import socket
import subprocess
import sys
import tempfile
import unittest

import desktop_capture
import desktop_witness as witness


class CaptureCLI(unittest.TestCase):
    """Run a positive control before each independent fault on the same inputs."""

    def setUp(self):
        """Keep the fixture on the recipe device with a parent-held descriptor."""
        base = Path(os.environ["TMPDIR"])
        self.volume = os.open(base, os.O_DIRECTORY)
        self.addCleanup(os.close, self.volume)
        self.assertNotEqual(os.stat("/").st_dev, os.fstat(self.volume).st_dev)
        tmp = tempfile.TemporaryDirectory(dir=base)
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        first = dict(client=1, server=2, worker=3, ancestry=[3, 2, 1], start=7,
                     authenticated=True, thread="fixture-thread", profile="fixture-profile",
                     input_sha256="b"*64, turn="fixture-turn")
        self.request = dict(task="fixture", revision=2, attempt="fixture-attempt",
                            step="inspect", first=first, domain="a"*64, ticks=[5, 4, 2])
        self.scope = {k: self.request[k] for k in ("task", "revision", "attempt", "step")}
        self.scope.update({k: first[k] for k in ("thread", "profile", "input_sha256", "turn")})
        self.run_cli(self.root / "control", "ok")

    def run_cli(self, folder, case):
        """Serve independent packet channels and verify disk bytes, exit and unique reply."""
        folder.mkdir(mode=0o700, exist_ok=True)
        path = folder / witness.NAME
        with ExitStack() as stack:
            fd = os.open(folder, os.O_DIRECTORY)
            stack.callback(os.close, fd)
            parent = os.open(folder.parent, os.O_DIRECTORY)
            stack.callback(os.close, parent)
            os.fsync(parent)
            child = []
            peers = {}
            mux = stack.enter_context(selectors.DefaultSelector())
            for role in ("observe", "reread", "state"):
                remote, local = socket.socketpair(type=socket.SOCK_SEQPACKET)
                child.append(stack.enter_context(remote))
                peers[role] = stack.enter_context(local)
                mux.register(local, selectors.EVENT_READ, role)
            fds = [sock.fileno() for sock in child]
            if case == "alias":
                alias = os.dup(fds[0])
                stack.callback(os.close, alias)
                fds[1] = alias
            volume = self.volume
            if case == "same-fd":
                volume = fd
            if case in {"dup-folder", "same-folder"}:
                volume = os.dup(fd) if case == "dup-folder" else os.open(folder, os.O_DIRECTORY)
                stack.callback(os.close, volume)
            stdout = subprocess.PIPE
            if case == "reply-lost":
                read_end, stdout = os.pipe()
                os.close(read_end)
                stack.callback(os.close, stdout)
            command = [sys.executable, "-IB", str(Path(__file__).with_name("desktop_capture.py")),
                       str(volume), str(fd), *map(str, fds)]
            proc = stack.enter_context(subprocess.Popen(
                command, pass_fds=(self.volume, volume, fd, *fds), stdin=subprocess.PIPE,
                stdout=stdout, stderr=subprocess.PIPE))
            for sock in child:
                sock.close()
            if case == "alias":
                mux.unregister(peers["observe"])
            # Separate host input. No observed identity comes from the executable.
            admission = dict(assignment=self.scope, directory=str(folder), reserve_bytes=10 << 30)
            if case == "directory":
                admission["directory"] = str(self.root)
            if case == "reserve":
                stats = os.fstatvfs(fd)
                admission["reserve_bytes"] = stats.f_blocks * stats.f_frsize + 1
            if case == "scope":
                admission["assignment"] = dict(self.scope, turn="wrong-turn")
            proc.stdin.write(json.dumps(admission).encode())
            proc.stdin.close()
            nonces = set()
            phases = []
            while mux.get_map():
                for key, _ in mux.select():
                    peer, role = key.fileobj, key.data
                    message = peer.recv(65536)
                    if not message:
                        mux.unregister(peer)
                        continue
                    challenge = json.loads(message)
                    self.assertEqual(set(challenge), {"role", "nonce"})
                    self.assertEqual(challenge["role"], role)
                    self.assertNotIn(challenge["nonce"], nonces)
                    nonces.add(challenge["nonce"])
                    phases.append(role)
                    if role == "reread":
                        self.assertEqual(path.read_bytes(), witness.payload(**self.request))
                        if case == "lost":
                            mux.unregister(peer)
                            peer.close()
                            continue
                        if case == "cancel":
                            # Leave reread silent. The state peer alone reports exit.
                            mux.unregister(peers["state"])
                            peers["state"].close()
                            continue
                        if case == "stale":
                            challenge["nonce"] = "old"
                    observation = self.request
                    if role == "reread" and case == "contradiction":
                        observation = dict(self.request, ticks=[6, 4, 2])
                    if role == "state" and case == "other":
                        observation = dict(self.request, step="other")
                    if case == "unauthenticated":
                        observation = dict(self.request, first=dict(self.request["first"], authenticated=False))
                    unfinished = not (case == "closed" and role == "state" and path.exists())
                    if case in {"ok", "reply-lost"}:
                        first = observation["first"]
                        page = dict(thread=dict(id=first["thread"]), turns=[
                            dict(id=first["turn"], status="inProgress", error=None, completedAt=None)])
                        record = dict(thread=first["thread"], input=first["input_sha256"],
                                      task=observation["task"], revision=observation["revision"])
                        peer.sendall(desktop_capture.reader_reply(
                            message, role, lambda: (observation, unfinished, page, record)))
                        continue
                    reply = dict(challenge, observation=observation, unfinished=unfinished)
                    peer.sendall(json.dumps(reply).encode())
            out = proc.stdout.read() if proc.stdout is not None else b""
            err = proc.stderr.read()
            code = proc.wait()
            if case == "ok":
                self.assertEqual((code, err), (0, b""))
                self.assertEqual(phases, ["state", "observe", "state", "state", "reread", "state", "state"])
                self.assertEqual(len(out.splitlines()), 1)
                self.assertEqual(witness.confirm(fd, json.loads(out), **self.request),
                                 hashlib.sha256(path.read_bytes()).hexdigest())
            else:
                self.assertEqual((code, out), (1, b""), err)
                self.assertIn(b"capture refused", err)
                self.assertNotIn(b"fixture-", err)
            if case == "reply-lost":
                self.assertIn(b"reply - BrokenPipeError", err)
                self.assertEqual(phases[-3:], ["reread", "state", "state"])
            if case in {"same-fd", "dup-folder", "same-folder"}:
                self.assertEqual(phases, [])
                self.assertFalse(path.exists())
            elif case in {"alias", "scope", "other", "unauthenticated", "directory", "reserve"}:
                self.assertFalse(path.exists())
            else:
                self.assertEqual(path.read_bytes(), witness.payload(**self.request))
                # Keep the actual synthetic bytes and reply in the recipe archive.
                print(json.dumps(dict(case=case, phases=phases, error=err.decode().strip(),
                                      reply=out.decode(), file=path.read_text()), sort_keys=True))
            if case in {"lost", "cancel"}:
                self.assertIn(b"reread EOFError", err)
            if case in {"duplicate", "reserve", "directory"}:
                self.assertEqual(phases, [])

    def retained(self, case):
        """A lost confirmation leaves one unchanged file and no second publication."""
        folder = self.root / case
        self.run_cli(folder, case)
        path = folder / witness.NAME
        before = path.stat()
        self.run_cli(folder, "duplicate")
        self.assertTrue(os.path.samestat(before, path.stat()))
        self.assertEqual(before.st_ctime_ns, path.stat().st_ctime_ns)

    def test_confirm_then_no_duplicate(self):
        self.retained("ok")

    def test_contradictory_generation(self):
        self.retained("contradiction")

    def test_unavailable_reader(self):
        self.retained("lost")

    def test_closed_before_confirmation(self):
        self.retained("closed")

    def test_state_exit_cancels_silent_reread(self):
        self.retained("cancel")

    def test_replayed_challenge(self):
        self.retained("stale")

    def test_different_unfinished_task(self):
        self.run_cli(self.root / "other", "other")

    def test_untrusted_scope_or_authentication(self):
        for case in ("scope", "unauthenticated"):
            self.run_cli(self.root / case, case)

    def test_storage_binding_and_reserve(self):
        for case in ("directory", "reserve"):
            self.run_cli(self.root / case, case)

    def test_duplicated_socket(self):
        self.run_cli(self.root / "alias", "alias")

    def test_distinct_directories(self):
        """Refuse the same destination even with a duplicate or independently opened FD."""
        for case in ("same-fd", "dup-folder", "same-folder"):
            with self.subTest(case=case):
                self.run_cli(self.root / case, case)

    def test_reply_pipe_lost(self):
        """Loss after confirmation preserves the file and blocks a second emission."""
        self.retained("reply-lost")

    def test_reader_binding(self):
        """Require corroboration after each challenge, without leaking public page data."""
        first = self.request["first"]
        turn = dict(id=first["turn"], status="inProgress", completedAt=None, error=None)
        page = dict(thread=dict(id=first["thread"]), turns=[turn], preview="not-forwarded")
        record = dict(thread=first["thread"], task=self.request["task"],
                      revision=self.request["revision"], input=first["input_sha256"])
        samples = []

        def reply(data, active, snapshot, checkpoint):
            def sample():
                samples.append(True)
                return data, active, snapshot, checkpoint

            role = "state"
            packet = json.dumps(dict(role=role, nonce="a"*64)).encode()
            return desktop_capture.reader_reply(packet, role, sample)

        for data, active, snapshot, checkpoint in [
                (self.request, False, page, record),
                (self.request, True, dict(page, turns=[dict(turn, status="completed")]), record),
                (self.request, True, dict(page, turns=[dict(turn, id="other")]), record),
                (self.request, True, page, dict(record, revision=True)),
                (self.request, True, page, dict(record, input="0"*64)),
                (dict(self.request, first=dict(first, authenticated=False)), True, page, record)]:
            before = len(samples)
            raw = reply(self.request, True, page, record)
            self.assertNotIn(b"not-forwarded", raw)
            self.assertEqual(json.loads(raw)["observation"], self.request)
            with self.assertRaises(ValueError):
                reply(data, active, snapshot, checkpoint)
            self.assertEqual(len(samples), before + 2)
