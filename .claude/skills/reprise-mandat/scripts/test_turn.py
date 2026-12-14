"""Isolated regression for historical rows and repeated empty-ledger Stops."""
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import sqlite3
from contextlib import closing
import tempfile
import unittest

from reprise import hook


class TurnChecks(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.db = Path(self.temp.name) / "decisions.sqlite3"
        self.event = dict(session_id="test", cwd=self.temp.name,
                          hook_event_name="Stop", stop_hook_active=False)

    def test_legacy_history_does_not_hide_new_turn(self):
        """Keep historical states and consume one check after invalidation."""
        with closing(sqlite3.connect(self.db)) as db, db:
            db.execute("CREATE TABLE tasks (project TEXT, session TEXT, task TEXT, rev INTEGER, state TEXT, evidence TEXT, available INTEGER, PRIMARY KEY(project,session,task))")
            for name, state, available in [("review", "ready", 1), ("pause", "human", 0),
                                           ("claude", "external", 0), ("withdrawn", "withdrawn", 0)]:
                db.execute("INSERT INTO tasks VALUES (?,?,?,?,?,?,?)",
                           (self.temp.name, "test", name, 2, state, "evidence", available))
        hook(self.db, self.event | {"hook_event_name": "UserPromptSubmit"})
        self.assertEqual(hook(self.db, self.event | {"stop_hook_active": True}), {})
        self.assertEqual(hook(self.db, self.event).get("decision"), "block")
        self.assertEqual(hook(self.db, self.event), {})
        with closing(sqlite3.connect(self.db)) as db, db:
            self.assertEqual(db.execute("SELECT rev,state,available FROM tasks ORDER BY task").fetchall(),
                             [(2,"external",0),(2,"human",0),(2,"ready",0),(2,"withdrawn",0)])

    def test_empty_scope_only_blocks_once_until_prompt(self):
        """Deduplicate first Stop across concurrent calls and reopen."""
        with ThreadPoolExecutor(4) as executor:
            outcomes = list(executor.map(lambda _: hook(self.db, self.event), range(4)))
        self.assertEqual(sum(r.get("decision") == "block" for r in outcomes), 1)
        self.assertEqual(hook(self.db, self.event), {})
        hook(self.db, self.event | {"hook_event_name": "UserPromptSubmit"})
        self.assertEqual(hook(self.db, self.event).get("decision"), "block")
        self.assertEqual(hook(self.db, self.event), {})
        for change in ({"session_id":"other"}, {"cwd":"/"}):
            self.assertEqual(hook(self.db, self.event | change).get("decision"), "block")
        self.assertEqual(hook(self.db, self.event), {})

    def test_ready_revision_and_prompt_share_one_check(self):
        """A ready task consumes the same check as the generic reconciliation."""
        from reprise import connect, record
        hook(self.db, self.event | {"hook_event_name": "UserPromptSubmit"})
        with closing(connect(self.db)) as db, db:
            record(db, self.temp.name, "test", "review", 1, "ready", "authorized")
            record(db, self.temp.name, "test", "independent", 1, "ready", "authorized")
        self.assertIn("déclarée prête", hook(self.db, self.event)["reason"])
        self.assertEqual(hook(self.db, self.event), {})
        with closing(sqlite3.connect(self.db)) as db, db:
            self.assertEqual(db.execute("SELECT sum(available) FROM tasks").fetchone(), (1,))

    def test_identified_replay_and_late_stop(self):
        """A replay cannot invalidate tasks or consume a different identified turn."""
        submit_a = self.event | {"hook_event_name": "UserPromptSubmit", "turn_id": "a"}
        stop_a = self.event | {"turn_id": "a"}
        hook(self.db, submit_a)
        self.assertEqual(hook(self.db, stop_a).get("decision"), "block")
        hook(self.db, submit_a)
        self.assertEqual(hook(self.db, stop_a), {})
        hook(self.db, submit_a | {"turn_id": "c"})
        self.assertEqual(hook(self.db, stop_a), {})
        self.assertEqual(hook(self.db, self.event | {"turn_id": "late-unknown"}), {})
        self.assertEqual(hook(self.db, stop_a | {"turn_id": "c"}).get("decision"), "block")
        self.assertEqual(hook(self.db, stop_a | {"turn_id": "c"}), {})

    def test_identified_new_ready_without_submit(self):
        """A fresh ready revision can serve a new identified Stop exactly once."""
        from reprise import connect, record
        with closing(connect(self.db)) as db, db:
            record(db, self.temp.name, "test", "review", 2, "ready", "original")
        hook(self.db, self.event | {"hook_event_name": "UserPromptSubmit", "turn_id": "a"})
        hook(self.db, self.event | {"turn_id": "a"})
        with closing(connect(self.db)) as db, db:
            record(db, self.temp.name, "test", "review", 3, "ready", "authorized")
        hook(self.db, self.event | {"hook_event_name": "UserPromptSubmit", "turn_id": "a"})
        self.assertEqual(hook(self.db, self.event | {"turn_id": "a"}), {})
        stop_b = self.event | {"turn_id": "b"}
        self.assertIn("déclarée prête", hook(self.db, stop_b).get("reason",""))
        self.assertEqual(hook(self.db, stop_b), {})
        with closing(sqlite3.connect(self.db)) as db, db:
            self.assertEqual(db.execute("SELECT rev,available FROM tasks").fetchone(), (3,0))

    def test_unidentified_new_revision_after_check(self):
        """Only new available decisions can reopen a consumed unidentified check."""
        from reprise import connect, record
        scope = (self.temp.name, "test")
        hook(self.db, self.event | {"hook_event_name": "UserPromptSubmit"})
        with closing(connect(self.db)) as db, db:
            record(db, *scope, "a", 1, "ready", "original")
            record(db, *scope, "old", 1, "ready", "older")
        self.assertIn("déclarée prête", hook(self.db, self.event)["reason"])
        self.assertEqual(hook(self.db, self.event), {})
        with closing(connect(self.db)) as db, db:
            record(db, *scope, "old", 1, "ready", "older")
            record(db, *scope, "review", 2, "ready", "withdraw later")
            record(db, *scope, "review", 3, "withdrawn", "withdrawn")
        self.assertEqual(hook(self.db, self.event), {})
        with closing(connect(self.db)) as db, db:
            record(db, *scope, "review", 4, "ready", "new authorization")
            record(db, *scope, "review", 4, "ready", "new authorization")
        self.assertIn("déclarée prête", hook(self.db, self.event)["reason"])
        self.assertEqual(hook(self.db, self.event), {})
        with closing(sqlite3.connect(self.db)) as db, db:
            self.assertEqual(db.execute("SELECT task,rev,available FROM tasks ORDER BY task").fetchall(),
                             [("a",1,0), ("old",1,1), ("review",4,0)])
