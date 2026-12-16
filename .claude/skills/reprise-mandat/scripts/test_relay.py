"""Run relay transactions in a private fixture, never against a real client."""
import json
import os
from pathlib import Path
import subprocess
import sys
import unittest

import test_plan_check as plans
from reprise import hook, record


class RelayTests(unittest.TestCase):
    """Use two bound plans, distinct sessions and the configured hook entry point."""
    cli, write = plans.PlanTests.cli, plans.PlanTests.write

    def setUp(self):
        plans.PlanTests.setUp(self)
        self.write(self.b)
        self.cli("bind-plan", "--file", str(self.note))
        record(self.db, *self.scope, "private-B", 1, "ready", "original mandate")
        self.sender = self.root / "sender"
        self.sender.mkdir()
        note = self.sender / "actions.md"
        data = dict(version=1, session="worker", project=str(self.sender), actions=[self.a])
        note.write_text("```reprise-plan\n" + json.dumps(data) + "\n```\n")
        note.chmod(0o600)
        self.worker("bind-plan", "--file", str(note))
        self.base = ("relay", "--task", "private-B", "--revision", "1",
                     "--sender-project", str(self.sender), "--sender-session", "worker")

    def worker(self, *args, data=None, code=0):
        """Invoke the worker with its own cwd and the same private operator ledger."""
        cmd = [sys.executable, "-I", str(Path(__file__).with_name("reprise.py")), *args]
        if args[0] != "hook":
            cmd.extend(["--expect-project", str(self.sender), "--session", "worker"])
        proc = subprocess.run(cmd, text=True, cwd=self.sender, input=data, capture_output=True,
                              env={**os.environ, "HOME": str(self.root)})
        self.assertEqual(proc.returncode, code, proc.stderr)
        self.assertNotIn("confidentiel", proc.stdout + proc.stderr)
        return json.loads(proc.stdout) if not code else None

    def reserve(self):
        """Reserve once and return the public correlation marker."""
        return self.cli(*self.base)["ticket"]

    def bind(self, ticket):
        """Pin the real turn reported by the host after dispatch."""
        self.cli(*self.base, "--ticket", ticket, "--turn", "one")

    def body(self, ticket):
        """Include private surrounding text to detect accidental copying."""
        return ("confidentiel\nRETOUR " + ticket + "\nRésultat — Deux pièces lues.\n"
                "Limite — Qualification suspendue.\nSuite — Attendre la décision.\nFIN RETOUR\nconfidentiel")

    def stop_event(self, text, turn="one"):
        """Use a real fixture Stop and never echo the packet in the reminder."""
        return self.worker("hook", data=json.dumps(dict(self.stop, cwd=str(self.sender),
                           session_id="worker", turn_id=turn, last_assistant_message=text)))

    def inbox(self):
        """Read only the receiving scope."""
        return self.cli("pending", "--next")["inbox"]

    def test_delivery(self):
        """A single Stop fills the receiver inbox without reading the worker transcript."""
        ticket = self.reserve()
        self.bind(ticket)
        self.stop_event(self.body(ticket))
        item, = self.inbox()
        self.assertEqual(item["report"]["Résultat"], "Deux pièces lues.")
        self.assertNotIn("confidentiel", str(item))
        self.assertNotIn(b"confidentiel", self.path.read_bytes())
        self.assertEqual(self.stop_event(self.body(ticket)), {})
        self.assertEqual(self.inbox(), [item])
        self.assertFalse(self.worker("pending", "--next")["inbox"])
        self.assertIn("retour reçu", str(hook(self.path, dict(self.stop, turn_id="parent"))))
        hand = ("handoff", "--task", "private-B", "--revision", "1", "--receipt", "verified")
        self.cli(*hand, code=1)
        self.cli(*hand, "--relay-sha256", "0"*64, code=1)
        self.cli(*hand, "--relay-sha256", item["sha256"])
        self.assertEqual(self.inbox(), [])

    def test_wrong_turn_or_sender(self):
        """An unrelated sender, token or turn cannot deposit a result."""
        ticket = self.reserve()
        self.bind(ticket)
        hook(self.path, dict(self.stop, turn_id="one", last_assistant_message=self.body(ticket)))
        self.stop_event(self.body(ticket), "other")
        self.stop_event(self.body("0"*64))
        self.assertEqual(self.inbox()[0]["state"], "awaiting_return")

    def test_withdrawal(self):
        """A human hold disables delivery even if the worker has its old ticket."""
        ticket = self.reserve()
        self.bind(ticket)
        record(self.db, *self.scope, "private-B", 2, "human", "hold")
        self.stop_event(self.body(ticket))
        self.assertEqual(self.inbox(), [])
        self.cli(*self.base, code=1)

    def test_no_resend(self):
        """An uncertain dispatch prevents a second reservation and a blind reminder."""
        ticket = self.reserve()
        self.cli(*self.base, code=1)
        record(self.db, *self.scope, "other", 1, "ready", "separate task")
        self.cli(*("other" if x == "private-B" else x for x in self.base), code=1)
        self.assertEqual(self.inbox()[0]["state"], "reconcile_dispatch")
        self.assertEqual(next(x["check"] for x in self.cli("pending", "--next")["next_checks"] if x.get("task") == "private-B"),
                         "reconcile_relay_no_resend")
        self.bind(ticket)
        self.cli(*self.base, "--ticket", ticket, "--turn", "other", code=1)

    def test_early_stop_and_invalid_packet(self):
        """Before the turn is pinned the receiver cannot see the candidate body."""
        ticket = self.reserve()
        self.stop_event(self.body(ticket))
        self.assertNotIn("report", self.inbox()[0])
        self.cli(*self.base, "--ticket", ticket, "--turn", "other", code=1)
        self.bind(ticket)
        self.assertEqual(self.inbox()[0]["state"], "received")
        self.assertNotIn("confidentiel", str(self.inbox()))

    def test_invalid_fallback(self):
        """Only matching, complete fields may use the explicit producer fallback."""
        ticket = self.reserve()
        self.bind(ticket)
        args = ("relay-return", "--turn", "one", "--ticket", ticket)
        for text in ("", self.body(ticket).replace("Suite", "Résultat"),
                     self.body(ticket)*2, self.body("0"*64)):
            self.worker(*args, data=text, code=1)
        self.worker(*args, data=self.body(ticket))
        self.worker(*args, data=self.body(ticket), code=1)
        self.assertEqual(self.inbox()[0]["via"], "explicit")

    def test_slow_input_does_not_lock(self):
        """Another writer must obtain the ledger while fallback input is being read."""
        from unittest.mock import patch
        from types import SimpleNamespace
        import sqlite3
        import return_relay
        ticket = self.reserve()
        self.bind(ticket)
        args = SimpleNamespace(mode="relay-return", turn="one", ticket=ticket)

        def read_packet():
            with sqlite3.connect(self.path, timeout=0) as writer:
                writer.execute("BEGIN IMMEDIATE")
                writer.rollback()
            return self.body(ticket)

        with patch("sys.stdin.read", side_effect=read_packet):
            return_relay.route(self.db, (str(self.sender), "worker"), args)
        self.assertEqual(self.inbox()[0]["via"], "explicit")

    def test_markdown_and_french_spacing(self):
        """Keep French punctuation, tolerate Markdown line endings and exclude other text."""
        ticket = self.reserve()
        self.bind(ticket)
        self.stop_event(self.body(ticket).replace("lues.", "lues\u202f!").replace("\n", "  \n"))
        self.assertEqual(self.inbox()[0]["report"]["Résultat"], "Deux pièces lues\u202f!")
