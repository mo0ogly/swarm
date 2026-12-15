"""Regression cases for thread-to-thread delivery and native children."""
from concurrent.futures import ThreadPoolExecutor
from contextlib import closing
import os
from pathlib import Path
import tempfile
import unittest

from reprise import hook, connect, record


class Delegation(unittest.TestCase):
    def setUp(self):
        """Use a private register and a prior completed human turn."""
        # The launcher admits the volume and holds it for the whole recipe.
        # Passing dir explicitly prevents Python from searching local alternatives.
        base = Path(os.environ["TMPDIR"])
        self.assertTrue(base.is_absolute(), "an explicit absolute TMPDIR is required")
        self.assertEqual(base.resolve(strict=True), base, "TMPDIR must be canonical")
        self.assertNotEqual(base.stat().st_dev, os.stat("/").st_dev, "external TMPDIR required")
        tmp = tempfile.TemporaryDirectory(dir=base)
        self.addCleanup(tmp.cleanup)
        self.path = Path(tmp.name) / "ledger"
        self.stop = dict(cwd=tmp.name, session_id="parent", turn_id="first",
                         hook_event_name="Stop", stop_hook_active=False)
        self.child = self.stop | dict(hook_event_name="SubagentStop", agent_id="child",
                                      agent_type="worker")
        hook(self.path, self.stop | dict(hook_event_name="UserPromptSubmit"))
        self.assertEqual(hook(self.path, self.stop)["decision"], "block")

    def test_interthread_once(self):
        """A new identified stop without human submit gets exactly one check."""
        event = self.stop | dict(turn_id="delegated")
        with ThreadPoolExecutor(4) as pool:
            result = list(pool.map(lambda _: hook(self.path,event), range(4)))
        self.assertEqual(sum(r.get("decision") == "block" for r in result), 1)
        self.assertFalse(hook(self.path,event))

    def test_child_cannot_spend_parent(self):
        """A child reminder leaves an independent parent revision available."""
        with closing(connect(self.path)) as db, db:
            record(db,self.stop["cwd"],"parent","other",1,"ready","allowed")
            self.assertEqual(hook(self.path,self.child).get("decision"),"block")
            self.assertFalse(hook(self.path,self.child))
            self.assertEqual(db.execute("SELECT available FROM tasks").fetchone(),(1,))
        self.assertIn("déclarée prête",hook(self.path,self.stop | dict(turn_id="next"))["reason"])

    def test_scope_and_loop(self):
        """Claude has no turn ID. Isolate siblings and refuse invalid/internal events."""
        event = self.child.copy()
        del event["turn_id"]
        for patch in (dict(agent_id=""),dict(agent_type=""),dict(stop_hook_active=True),
                      dict(stop_hook_active=None),dict(agent_id=[])):
            self.assertFalse(hook(self.path,event | patch))
        for patch in ({},dict(agent_id="sibling"),dict(session_id="other"),dict(cwd="/")):
            self.assertEqual(hook(self.path,event | patch).get("decision"),"block")
            self.assertFalse(hook(self.path,event | patch))

    def test_parent_context(self):
        """Only Agent returns provide reconciliation guidance. Never echo the result."""
        event = dict(cwd=self.stop["cwd"],session_id="parent",hook_event_name="PostToolUse",
                     tool_name="Agent",tool_use_id="tool1",tool_response="SECRET")
        result = hook(self.path,event)
        self.assertEqual(result["hookSpecificOutput"]["hookEventName"],"PostToolUse")
        self.assertIn("PARENT-SUITE v1", str(result))
        self.assertIn("APEX", str(result))
        self.assertNotIn("SECRET",str(result))
        self.assertFalse(hook(self.path,event | dict(tool_name="Read")))
        self.assertFalse(hook(self.path,event))

    def test_early_handback(self):
        """Check before a Claude native handback and never request two passes."""
        child = self.child.copy()
        del child["turn_id"]
        pre = child | dict(hook_event_name="PreToolUse", tool_name="SubagentHandback",
                           tool_use_id="first", tool_input={"message":"SECRET"})
        self.assertFalse(hook(self.path,pre | dict(tool_name="Read")))
        self.assertFalse(hook(self.path,pre | dict(agent_id=None)))
        first = hook(self.path,pre)
        self.assertEqual(first["hookSpecificOutput"]["permissionDecision"],"deny")
        self.assertIn("PARENT-SUITE v1", str(first))
        self.assertIn("APEX", str(first))
        self.assertNotIn("SECRET",str(first))
        self.assertEqual(hook(self.path,pre),first)
        self.assertFalse(hook(self.path,pre | dict(tool_use_id="second")))
        self.assertFalse(hook(self.path,child))
        self.assertEqual(hook(self.path,child | dict(agent_id="other"))["decision"],"block")
        self.assertFalse(hook(self.path,pre | dict(agent_id="other")))

    def test_incomplete_schema_rolls_back(self):
        """Keep a conflicting legacy table intact without creating a partial ledger."""
        import sqlite3
        broken = self.path.with_name("incompatible")
        with closing(sqlite3.connect(broken)) as db, db:
            db.execute("CREATE TABLE identified_turns (legacy TEXT)")
            db.execute("INSERT INTO identified_turns VALUES ('kept')")
        with self.assertRaises(sqlite3.OperationalError):
            connect(broken)
        with closing(sqlite3.connect(broken)) as db, db:
            self.assertEqual(db.execute("SELECT * FROM identified_turns").fetchall(), [("kept",)])
            self.assertEqual(db.execute("SELECT name FROM sqlite_master WHERE type='table'").fetchall(),
                             [("identified_turns",)])
