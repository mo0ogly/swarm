"""Supervisor fixture. No Codex or Claude process is launched."""
import hashlib
import json
from pathlib import Path
from contextlib import closing
import sqlite3
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

from launch import RecoveryError, control, inspect, register, run
from operation import acknowledge


class ReleasableStream:
    """Hold the fixture child until its native identity has been consumed."""
    def __init__(self, process):
        self.process = process

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        self.process.stdin.close()
        self.process.stdout.close()

    def __iter__(self):
        yield self.process.stdout.readline()
        self.process.stdin.close()
        yield from self.process.stdout


class ChildFixture:
    """Expose the real held PID and approved argv to the protocol verifier."""
    def __init__(self, child, argv):
        self.child = child
        self.args = argv
        self.pid = child.pid
        self.stdout = ReleasableStream(child)

    def poll(self):
        return self.child.poll()

    def wait(self):
        return self.child.wait()


class LaunchTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve()
        self.project = self.root / "project"
        self.project.mkdir()
        self.spool = self.root / "spool"
        self.spool.mkdir(mode=0o700)
        self.executable = Path(sys.executable).resolve()
        self.manifest = self.root / "manifest.json"
        self.data = {
            "client": "codex", "scope": "read-only", "project": str(self.project),
            "executable": str(self.executable),
            "binary_sha256": hashlib.sha256(self.executable.read_bytes()).hexdigest(),
            "task": "qualification", "revision": 1, "owner": "operator", "requester": "reviewer",
            "request": "Return EXPECTED without using tools.", "expected_receipt": "EXPECTED",
        }
        profile = patch("launch.shutil.which", return_value=str(self.executable))
        profile.start()
        self.addCleanup(profile.stop)
        self.launches = []

    def register(self, **overrides):
        """Create a fresh registered fixture manifest."""
        self.manifest.write_text(json.dumps(self.data | overrides))
        return register(self.spool, self.manifest)

    def fixture(self, initial_exit, include_receipt=False, *, start_codex_turn=True, crash=False):
        """Return a launcher with a native held child and synthetic CLI JSON events."""
        def launch(argv, *, cwd, stdin, stdout, stderr, start_new_session):
            """Model a new CLI and its single native resume; never start a client."""
            self.launches.append(argv)
            if "--session-id" in argv:
                self.session = argv[argv.index("--session-id") + 1]
            is_claude = "--print" in argv
            if len(self.launches) == 1 and not is_claude:
                self.session = "6a4b60b1-ead0-40e6-a30f-68220f3c1cf6"
            identity = ({"type": "system", "subtype": "init", "session_id": self.session} if is_claude
                        else {"type": "thread.started", "thread_id": self.session})
            if len(self.launches) > 1:
                resume = "--resume" if is_claude else "resume"
                self.assertEqual(argv[argv.index(resume) + 1], self.session)
                final = ([{"type": "result", "subtype": "success", "session_id": self.session,
                           "result": "EXPECTED"}] if is_claude else
                         [{"type": "turn.started"},
                          {"type": "item.completed", "item": {"type": "agent_message", "text": "EXPECTED"}},
                          {"type": "turn.completed"}])
                for event in [identity, *final]:
                    stdout.write((json.dumps(event) + "\n").encode())
                return type("Exit", (), {"wait": lambda _: 0})()

            self.assertNotIn("--resume", argv)
            self.assertNotIn("resume", argv)
            final = [{"type": "turn.started"}] if not is_claude and start_codex_turn else []
            if include_receipt:
                final.append({"type": "item.completed",
                              "item": {"type": "agent_message", "text": "EXPECTED"}})
            if initial_exit == 0:
                final.append({"type": "turn.completed"})
            code = ("import sys; print(sys.argv[1], flush=True); sys.stdin.read(); "
                    "print(sys.argv[2], end='', flush=True); sys.exit(int(sys.argv[3]))")
            child = subprocess.Popen([str(self.executable), "-B", "-c", code, json.dumps(identity),
                                      "".join(json.dumps(event)+"\n" for event in final),
                                      str(initial_exit)], cwd=cwd, stdin=subprocess.PIPE,
                                     stdout=subprocess.PIPE, start_new_session=start_new_session)
            self.addCleanup(child.wait)
            self.addCleanup(child.stdin.close)
            self.addCleanup(child.stdout.close)
            wrapped = ChildFixture(child, argv)
            if crash:
                # Model wait status without deliberately dumping a client core.
                def waited():
                    """Reap the disposable process and model a negative signal return."""
                    return -child.wait()
                wrapped.wait = waited
            return wrapped
        return launch

    def test_registered_crash(self):
        """One kernel-attested crash may resume each client without a Stop or an operator call."""
        for rev, client in enumerate(("codex","claude"), 1):
            with self.subTest(client=client):
                self.launches.clear()
                job = self.register(client=client, revision=rev, recovery="kernel-crash-v1")
                session_dir = self.root / "projects" / "test"
                session_dir.mkdir(parents=True,exist_ok=True)
                def fault(pid):
                    """Generate a dedicated synthetic persisted user record before exit."""
                    if client == "claude":
                        (session_dir / (self.session + ".jsonl")).write_text(json.dumps({
                            "type":"user","sessionId":self.session,"cwd":str(self.project),
                            "message":{"content":self.data["request"]}}))
                    return 11
                with patch.dict("os.environ", CLAUDE_CONFIG_DIR=str(self.root)), patch("launch.kernel_crash", side_effect=fault), \
                     patch("launch.select.select", side_effect=AssertionError("waited for Stop")):
                    run(job, launcher=self.fixture(11, crash=True))
                self.assertEqual(len(self.launches), 2)
                self.assertEqual(inspect(job)["delivery"], "received")
                with self.assertRaises(RecoveryError):
                    run(job, launcher=self.fixture(11))

    def test_partial_or_uncertain_start(self):
        """Neither partial output nor a missing Claude prompt permits automatic confirmation."""
        from launch import clean_start, read_manifest
        job = self.register()
        session = "6a4b60b1-ead0-40e6-a30f-68220f3c1cf6"
        mandate = read_manifest(job / "manifest.json").mandate(session)
        trace = job / "initial.jsonl"
        events = [{"type":"thread.started", "thread_id":session},{"type":"turn.started"}]
        trace.write_text("".join(json.dumps(e)+"\n" for e in events))
        self.assertTrue(clean_start(mandate, trace))
        for extra in ({"type":"item.completed", "item":{"type":"agent_message","text":"partial"}},
                      {"type":"turn.failed"}, {"type":"error"}):
            trace.write_text("".join(json.dumps(e)+"\n" for e in events+[extra]))
            self.assertFalse(clean_start(mandate, trace))
        other = self.register(client="claude",revision=2)
        claude = read_manifest(other / "manifest.json").mandate(session)
        trace.write_text(json.dumps({"type":"system","subtype":"init","session_id":session}))
        with patch.dict("os.environ", CLAUDE_CONFIG_DIR=str(self.root)):
            self.assertFalse(clean_start(claude, trace))

    def test_crash_policy(self):
        """Only kernel-reported fatal faults qualify; ambiguous stops and mismatches fail closed."""
        import os, signal
        from types import SimpleNamespace
        from launch import kernel_crash
        with self.assertRaises(RecoveryError):
            self.register(recovery=True)
        for code, sig, expected in [(os.CLD_DUMPED,signal.SIGSEGV,11),
                                    (os.CLD_KILLED,signal.SIGKILL,None),
                                    (os.CLD_EXITED,11,None),
                                    (os.CLD_DUMPED,signal.SIGQUIT,None),
                                    (os.CLD_KILLED,signal.SIGTERM,None)]:
            with patch("launch.os.waitid",return_value=SimpleNamespace(si_pid=101,si_code=code,si_status=sig)):
                self.assertEqual(kernel_crash(101),expected)

    def test_inspect_distinguishes_local_result_and_operator_pause(self):
        """Inspection preserves a prior result and never claims a new attempt."""
        job = self.register()
        self.assertEqual(inspect(job)["next_check"], "check_initial_launch_eligibility")
        control(job, "paused")
        self.assertEqual(inspect(job)["next_check"], "respect_operator_decision")
        job = self.register(revision=2)
        run(job, launcher=self.fixture(0, include_receipt=True))
        result = inspect(job)
        self.assertEqual(result["phase"], "result")
        self.assertEqual(result["next_check"], "verify_requester_receipt")
        self.assertFalse((job / "attempts.sqlite").exists())

    def test_model_is_pinned_for_initial_and_resume_without_global_config(self):
        """One Codex model from the manifest appears in both command lines."""
        for overrides in ({"model": None}, {"model": "--config"}, {"model": "bad model"},
                          {"model": "a" * 129}, {"model": "gpt-6.2-sol", "client": "claude"}):
            with self.subTest(overrides=overrides), self.assertRaisesRegex(
                RecoveryError, "invalid explicit Codex model"
            ):
                self.register(**overrides)

        job = self.register(model="gpt-6.2-sol")

        def wake(*args):
            """Reconcile the simulated interruption without a second inscription."""
            status = json.loads((job / "status.json").read_text())
            control(job, "confirm", status["initial_sha256"], "fixture assessment")
            return [], [], []

        with patch("launch.select.select", side_effect=wake):
            run(job, launcher=self.fixture(9))
        initial, resumed = self.launches
        for command in (initial, resumed):
            self.assertEqual(command[command.index("--model") + 1], "gpt-6.2-sol")
        self.assertNotIn("resume", initial)
        self.assertIn("resume", resumed)
        self.assertEqual(initial[-1], self.data["request"])
        self.assertTrue(resumed[-1].endswith(self.data["request"]))

    def test_validate_register_and_refuse_second_start(self):
        """A narrow checked manifest reserves one directory and one initial execution."""
        with self.assertRaises(RecoveryError):
            self.register(scope="write")
        with self.assertRaises(RecoveryError):
            self.register(revision=True)
        with self.assertRaises(RecoveryError):
            self.register(binary_sha256="0"*64)
        job = self.register()
        with self.assertRaises(FileExistsError):
            self.register()
        run(job, launcher=self.fixture(0, include_receipt=True))
        result = json.loads((job / "status.json").read_text())
        self.assertEqual(result["phase"], "result")
        self.assertFalse(result["resumed"])
        with self.assertRaisesRegex(RecoveryError, "already started"):
            run(job, launcher=self.fixture(0, include_receipt=True))
        self.assertEqual(len(self.launches), 1)

    def test_both_clients_resume_same_session_after_confirmation(self):
        """An exact-fingerprint operator confirmation admits a single recovery."""
        for rev, client in enumerate(("codex", "claude"), 1):
            with self.subTest(client=client):
                self.launches.clear()
                job = self.register(revision=rev, client=client)
                def wake(*args):
                    """Emulate the independent operator when the worker would block."""
                    status = json.loads((job / "status.json").read_text())
                    self.assertEqual(status["phase"], "awaiting_reconciliation")
                    with self.assertRaises(RecoveryError):
                        control(job, "confirm", "0"*64, "fixture assessment")
                    control(job, "confirm", status["initial_sha256"], "fixture assessment")
                    return [], [], []
                with patch("launch.select.select", side_effect=wake):
                    run(job, launcher=self.fixture(9))
                result = json.loads((job / "status.json").read_text())
                self.assertTrue(result["resumed"])
                self.assertEqual(result["session"], self.session)
                self.assertEqual(len(self.launches), 2)
                claim = result["claim"]
                receipt = result["receipt_sha256"]
                journal = job / "attempts.sqlite"
                raw = (job / claim / "stdout.jsonl").read_bytes()
                self.assertEqual(hashlib.sha256(raw).hexdigest(), receipt)
                self.assertEqual(inspect(job)["next_check"], "verify_requester_receipt")
                with closing(sqlite3.connect(journal)) as db, db:
                    before = db.execute(
                        "SELECT session, revision, state, acknowledgement FROM attempts"
                    ).fetchone()
                    self.assertEqual(before, (self.session, rev, "received", None))
                    with self.assertRaises(RecoveryError):
                        acknowledge(journal, claim, "0" * 64, "fixture requester receipt")
                    acknowledge(journal, claim, receipt, "fixture requester receipt")
                    after = db.execute(
                        "SELECT session, revision, state, acknowledgement FROM attempts"
                    ).fetchone()
                    self.assertEqual(after, (self.session, rev, "delivered", "fixture requester receipt"))
                    with self.assertRaises(RecoveryError):
                        acknowledge(journal, claim, receipt, "duplicate acknowledgement")

    def test_codex_thread_id_without_started_turn_is_not_recoverable(self):
        """An ID alone must not open reconciliation or create a recovery claim."""
        job = self.register()
        with self.assertRaisesRegex(RecoveryError, "initial Codex turn is not uniquely started"):
            run(job, launcher=self.fixture(9, start_codex_turn=False))
        self.assertEqual(len(self.launches), 1)
        self.assertFalse((job / "attempts.sqlite").exists())
        self.assertEqual(json.loads((job / "status.json").read_text())["phase"], "blocked")

    def test_changed_confirmed_trace_never_claims_recovery(self):
        """Refuse even valid initial events if the confirmed bytes changed."""
        job = self.register()

        def wake(*args):
            """Confirm the original trace, then replace it with a different valid trace."""
            status = json.loads((job / "status.json").read_text())
            control(job, "confirm", status["initial_sha256"], "fixture assessment")
            with (job / "initial.jsonl").open("ab") as trace:
                trace.write(b"\n")
            return [], [], []

        with patch("launch.select.select", side_effect=wake):
            with self.assertRaisesRegex(RecoveryError, "initial trace changed"):
                run(job, launcher=self.fixture(9))
        self.assertEqual(len(self.launches), 1)
        self.assertFalse((job / "attempts.sqlite").exists())
        self.assertEqual(json.loads((job / "status.json").read_text())["phase"], "blocked")

    def test_pause_or_withdraw_never_launches_resume(self):
        """Operator decisions unblock the wait without granting retry."""
        for revision, action in enumerate(("paused", "withdrawn"), 1):
            with self.subTest(action=action):
                self.launches.clear()
                job = self.register(revision=revision)
                def wake(*args):
                    """Persist a stop decision from a separate actor."""
                    control(job, action)
                    return [], [], []
                with patch("launch.select.select", side_effect=wake):
                    with self.assertRaisesRegex(RecoveryError, "paused or withdrawn"):
                        run(job, launcher=self.fixture(9))
                self.assertEqual(len(self.launches), 1)
                self.assertFalse((job / "attempts.sqlite").exists())

    def test_ambiguous_prior_receipt_never_relaunches(self):
        """An error after emission leaves an unresolved initial run."""
        job = self.register()
        with self.assertRaisesRegex(RecoveryError, "requires reconciliation"):
            run(job, launcher=self.fixture(9, include_receipt=True))
        self.assertEqual(len(self.launches), 1)
        self.assertFalse((job / "attempts.sqlite").exists())
