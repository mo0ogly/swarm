"""Receipt integrity checks on isolated fixtures only, without CLI providers."""
import hashlib
import json
import sqlite3
from contextlib import closing
import unittest
from unittest.mock import patch

import test_launch
from launch import RecoveryError, control, inspect, run
from operation import acknowledge


class ReceiptTests(unittest.TestCase):
    """Reuse the child fixture, never collect the historical launch suite."""

    def setUp(self):
        self.fx = test_launch.LaunchTests()
        self.fx.setUp()
        self.addCleanup(self.fx.doCleanups)

    def resumed(self, client):
        """Create a received fixture under the same registration and confirmation flow."""
        job = self.fx.register(client=client)

        def confirm(*_):
            status = json.loads((job / "status.json").read_text())
            control(job, "confirm", status["initial_sha256"], "fixture")
            return [], [], []

        with patch("launch.select.select", side_effect=confirm):
            run(job, launcher=self.fx.fixture(9))
        return job, json.loads((job / "status.json").read_text())

    def test_delivery_matches_exact_attempt(self):
        job, status = self.resumed("claude")
        journal = job / "attempts.sqlite"
        self.assertEqual(inspect(job)["next_check"], "verify_requester_receipt")
        acknowledge(journal, status["claim"], status["receipt_sha256"], "fixture return")
        self.assertEqual(inspect(job)["next_check"], "review_remaining_criteria")
        self.assertNotIn("fixture return", str(inspect(job)))
        with closing(sqlite3.connect(journal)) as db, db:
            db.execute("UPDATE attempts SET revision = revision + 1")
        with self.assertRaises(RecoveryError):
            inspect(job)
        self.assertEqual(len(self.fx.launches), 2)

    def test_changed_stream_or_missing_journal(self):
        job, status = self.resumed("codex")
        self.assertEqual(inspect(job)["phase"], "result")
        trace = job / status["claim"] / "stdout.jsonl"
        original = trace.read_bytes()
        trace.write_bytes(original + b"\n")
        with self.assertRaises(RecoveryError):
            inspect(job)
        trace.write_bytes(original)
        self.assertEqual(inspect(job)["delivery"], "received")
        journal = job / "attempts.sqlite"
        journal.rename(job / "saved.sqlite")
        with self.assertRaises(RecoveryError):
            inspect(job)
        self.assertFalse(journal.exists())

    def test_initial_result_and_ambiguous_status(self):
        job = self.fx.register()
        run(job, launcher=self.fx.fixture(0, include_receipt=True))
        self.assertEqual(inspect(job)["next_check"], "verify_requester_receipt")
        path = job / "status.json"
        original = path.read_text()
        path.write_text('{"phase":"blocked",' + original[1:])
        with self.assertRaises(RecoveryError):
            inspect(job)
        path.write_text(original)
        (job / "initial.jsonl").write_bytes(b"")
        with self.assertRaises(RecoveryError):
            inspect(job)
        self.assertFalse((job / "attempts.sqlite").exists())


    def test_interruption_after_tool_requires_reconciliation(self):
        """Neither interrupted client may convert possible tool effects into permission."""
        from launch import read_manifest
        from operation import HeldProcess
        for revision, client in enumerate(("codex", "claude"), 1):
            job = self.fx.register(client=client, revision=revision)
            req = read_manifest(job / "manifest.json")
            m = req.mandate("6a4b60b1-ead0-40e6-a30f-68220f3c1cf6")
            path = job / "initial.jsonl"
            held = HeldProcess(m, None, path)
            if client == "codex":
                start = [{"type": "thread.started", "thread_id": m.session}, {"type": "turn.started"}]
                tool = {"type": "item.started", "item": {"type": "command_execution"}}
            else:
                start = [{"type": "system", "subtype": "init", "session_id": m.session}]
                tool = {"type": "assistant", "message": {"content": [{"type": "tool_use"}]}}
            raw = b"".join(json.dumps(e).encode() + b"\n" for e in start)
            path.write_bytes(raw)
            self.assertEqual(held.verify_initial_receipt_absent(),
                             hashlib.sha256(raw).hexdigest())
            for event in (json.dumps(tool), '{"type":"error","type":"system"}'):
                with self.subTest(client=client, event=event):
                    path.write_bytes(raw + event.encode())
                    with self.assertRaises(RecoveryError):
                        held.verify_initial_receipt_absent()

    def check_transcript(self, client, valid, invalid):
        """Check matched bytes first, then independent conflicts and intact recovery.

        Only the fixture trace and its matching digest change. Inspection reads
        an initial local result without launching any client or acknowledging it.
        """
        from launch import read_manifest
        from operation import verify_receipt
        job = self.fx.register(client=client)
        session = "6a4b60b1-ead0-40e6-a30f-68220f3c1cf6"
        mandate = read_manifest(job / "manifest.json").mandate(session)
        trace = job / "initial.jsonl"
        status = job / "status.json"

        def store(events):
            """Publish a synthetic result and its exact digest in the private fixture."""
            raw = b"".join(json.dumps(e).encode() + b"\n" for e in events)
            digest = hashlib.sha256(raw).hexdigest()
            trace.write_bytes(raw)
            status.write_text(json.dumps(dict(phase="result", session=session,
                                              resumed=False, receipt_sha256=digest)))
            return digest

        for name, events in invalid.items():
            digest = store(valid)
            self.assertEqual(verify_receipt(mandate, trace, 0), digest)
            self.assertEqual(inspect(job)["delivery"], "local")
            store(events)
            before = trace.read_bytes(), status.read_bytes()
            for reader in ("exit", "inspect"):
                with self.subTest(case=name, reader=reader):
                    with self.assertRaises(RecoveryError) as error:
                        if reader == "exit":
                            verify_receipt(mandate, trace, 0)
                        else:
                            inspect(job)
                    self.assertNotIn("PRIVATE", str(error.exception))
            self.assertEqual(before, (trace.read_bytes(), status.read_bytes()))
            self.assertFalse((job / "attempts.sqlite").exists())
        store(valid)
        self.assertEqual(inspect(job)["next_check"], "verify_requester_receipt")
        self.assertFalse(self.fx.launches)

    def test_codex_receipt_consensus(self):
        """Keep repeated identical completed replies but refuse contradictory evidence."""
        thread = {"type": "thread.started", "thread_id": "6a4b60b1-ead0-40e6-a30f-68220f3c1cf6"}
        start = [thread, {"type": "turn.started"}]
        reply = {"type": "item.completed", "item": {"type": "agent_message", "text": "EXPECTED"}}
        end = [reply, {"type": "turn.completed"}]
        wrong = dict(reply, item=dict(reply["item"], text="PRIVATE contradiction"))
        self.check_transcript("codex", start + [reply] + end, {
            "prefix": start + [wrong] + end,
            "middle": start + [reply, wrong] + end,
            "non-string": start + [dict(reply, item=dict(reply["item"], text=False))] + end,
            "no text": start + end[1:],
            "two endings": start + end + end[1:],
            "foreign": start + [dict(reply, thread_id="another")] + end,
        })

    def test_claude_receipt_consensus(self):
        """Allow metadata and synthetic input, never a conflicting assistant block."""
        session = "6a4b60b1-ead0-40e6-a30f-68220f3c1cf6"
        init = {"type": "system", "subtype": "init", "session_id": session}
        start = [{"type": "system", "subtype": "hook_started"}, init]
        text = {"type": "text", "text": "EXPECTED"}
        reply = {"type": "assistant", "message": {"content": [text]}}
        other = {"type": "text", "text": "PRIVATE contradiction"}
        synthetic = {"type": "user", "isSynthetic": True, "message": {"content": [other]}}
        end = {"type": "result", "session_id": session, "subtype": "success",
               "is_error": False, "result": "EXPECTED"}
        valid = start + [reply, synthetic, {"type": "assistant", "message": {
            "content": [{"type": "thinking"}, text]}}, end]
        self.check_transcript("claude", valid, {
            "prefix": start + [dict(reply, message={"content": [other]}), reply, end],
            "mixed": start + [dict(reply, message={"content": [text, other]}), end],
            "missing text": start + [dict(reply, message={"content": [{"type": "text"}]}), end],
            "non-string": start + [dict(reply, message={"content": [dict(text, text=0)]}), end],
            "before init": [reply, init, end],
            "foreign": start + [dict(reply, session_id="another"), end],
            "error flag": start + [reply, dict(end, is_error=0)],
            "two endings": start + [reply, end, end],
            "wrong terminal": start + [reply, dict(end, result="PRIVATE wrong")],
        })

    def test_inspect_conflict_requires_reconciliation(self):
        """Check the isolated public reader, safe error output and read-only recovery."""
        from pathlib import Path
        import subprocess
        import sys

        session = "6a4b60b1-ead0-40e6-a30f-68220f3c1cf6"
        job = self.fx.register()
        command = [sys.executable, "-IB", str(Path(__file__).with_name("launch.py").resolve()),
                   "inspect", str(job)]
        trace = job / "initial.jsonl"
        status = job / "status.json"
        for text in ("EXPECTED", "PRIVATE contradiction", "EXPECTED"):
            events = [{"type": "thread.started", "thread_id": session}, {"type": "turn.started"},
                      {"type": "item.completed", "item": {"type": "agent_message", "text": text}},
                      {"type": "item.completed", "item": {"type": "agent_message", "text": "EXPECTED"}},
                      {"type": "turn.completed"}]
            raw = b"".join(json.dumps(e).encode() + b"\n" for e in events)
            trace.write_bytes(raw)
            status.write_text(json.dumps(dict(phase="result", session=session, resumed=False,
                                              receipt_sha256=hashlib.sha256(raw).hexdigest())))
            saved = status.read_bytes()
            result = subprocess.run(command, capture_output=True, text=True)
            if text == "EXPECTED":
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertEqual(json.loads(result.stdout)["delivery"], "local")
            else:
                self.assertEqual(result.returncode, 1)
                self.assertEqual(result.stdout, "")
                self.assertIn("reconcil", result.stderr)
                self.assertNotIn("PRIVATE", result.stderr)
                self.assertNotIn("EXPECTED", result.stderr)
            self.assertEqual(trace.read_bytes(), raw)
            self.assertEqual(status.read_bytes(), saved)
            self.assertFalse((job / "attempts.sqlite").exists())
        self.assertFalse(self.fx.launches)

    def test_conflict_after_claim_keeps_reservation(self):
        """Use a disposable child with ordinary exit and a synthetic resume response.

        The exact control must be received first. A contradictory resume keeps
        its reservation unresolved, never releases a receipt or starts again.
        """
        from pathlib import Path
        for client in ("codex", "claude"):
            for conflict in (False, True):
                with self.subTest(client=client, conflict=conflict):
                    fx = test_launch.LaunchTests()
                    fx.setUp()
                    self.addCleanup(fx.doCleanups)
                    job = fx.register(client=client)
                    fixture = fx.fixture(9)

                    def confirm(*_):
                        """Confirm only the initial fixture bytes, without a real client."""
                        status = json.loads((job / "status.json").read_text())
                        control(job, "confirm", status["initial_sha256"], "fixture")
                        return [], [], []

                    def launch_with_reply(argv, **kwargs):
                        """Insert a conflicting assistant reply before the synthetic success."""
                        child = fixture(argv, **kwargs)
                        if conflict and len(fx.launches) == 2:
                            stream = kwargs["stdout"]
                            stream.flush()
                            raw = Path(stream.name).read_bytes().splitlines(True)
                            if client == "codex":
                                event = {"type": "item.completed",
                                         "item": {"type": "agent_message", "text": "PRIVATE"}}
                            else:
                                event = {"type": "assistant", "message": {
                                    "content": [{"type": "text", "text": "PRIVATE"}]}}
                            raw.insert(len(raw) - (2 if client == 'codex' else 1), json.dumps(event).encode() + b"\n")
                            stream.seek(0)
                            stream.write(b"".join(raw))
                        return child

                    with patch("launch.select.select", side_effect=confirm):
                        if conflict:
                            with self.assertRaises(RecoveryError):
                                run(job, launcher=launch_with_reply)
                        else:
                            run(job, launcher=launch_with_reply)
                    result = inspect(job)
                    self.assertEqual(len(fx.launches), 2)
                    if not conflict:
                        self.assertEqual(result["delivery"], "received")
                        continue
                    self.assertEqual(result["next_check"], "reconcile_blocked_attempt")
                    self.assertNotIn("delivery", result)
                    self.assertNotIn("PRIVATE", (job / "status.json").read_text())
                    with closing(sqlite3.connect((job / "attempts.sqlite").as_uri() + "?mode=ro",
                                                 uri=True)) as db:
                        self.assertEqual(db.execute(
                            "SELECT state,receipt,acknowledgement FROM attempts").fetchall(),
                            [("claimed", None, None)])
                    with self.assertRaises(RecoveryError):
                        run(job, launcher=launch_with_reply)
                    self.assertEqual(len(fx.launches), 2)
