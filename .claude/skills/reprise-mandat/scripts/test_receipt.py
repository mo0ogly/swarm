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
