"""Exercise scoped report checks and interruption reconciliation on SWARM2 only."""
import json
import os
from pathlib import Path
import subprocess
import sys
import unittest
import test_plan_check as plans
from reprise import hook, record

GOOD = """**Résultat** — Le filtre sélectionne la revue prévue.
**Effet** — La commande est prête pour la qualification.
**Préparation** — Le filtre a été écrit.
**Vérification** — J’ai relu la commande et le nom du test.
**Exécution** — Aucune compilation.
**Blocage** — La compilation est suspendue.
**Décision** — Non, la pause reste en vigueur.
**Suite** — Exécuter le test ciblé.
**Responsable** — Le coordinateur.
**Déclencheur** — La levée de la pause."""


class ContinuityTests(unittest.TestCase):
    """Use a bound private project, a separate HOME and actual command entry."""
    cli, write = plans.PlanTests.cli, plans.PlanTests.write

    def setUp(self):
        plans.PlanTests.setUp(self)
        self.write(self.b)
        record(self.db, *self.scope, "private-B", 1, "ready", "original mandate")
        self.cli("bind-plan", "--file", str(self.note))

    def event(self, name, turn, text=None, **extra):
        """Pass one event through the same CLI as Stop without touching a client."""
        data = dict(self.stop, hook_event_name=name, turn_id=turn,
                    last_assistant_message=text, **extra)
        return self.invoke(data, "hook")

    def invoke(self, data, *args, code=0):
        """Read JSON only, reject disclosure of the report or mandate."""
        script = Path(__file__).with_name("reprise.py")
        result = subprocess.run([sys.executable, "-I", str(script), *args],
            env={**os.environ, "HOME": str(self.root)}, cwd=self.root, text=True,
            input=json.dumps(data), capture_output=True)
        self.assertEqual(result.returncode, code, result.stderr)
        self.assertNotIn("sensible", result.stdout + result.stderr)
        return json.loads(result.stdout)

    def test_scoped_report(self):
        """A usable report and a vague report receive different targeted guidance."""
        self.event("UserPromptSubmit", "a")
        valid = self.event("Stop", "a", GOOD)
        self.assertEqual(valid["decision"], "block")
        self.assertNotIn("Bilan incomplet", valid["reason"])
        self.event("UserPromptSubmit", "b")
        bad = self.event("Stop", "b", "Terminé. sensible")
        self.assertIn("Bilan incomplet", bad["reason"])
        self.assertIn("Déclencheur", bad["reason"])
        self.assertNotIn("private-B", bad["reason"])
        self.assertEqual(self.event("Stop", "b", "autre"), {})
        self.assertEqual(self.event("Stop", "b", GOOD, stop_hook_active=True), {})
        self.assertNotIn(b"sensible", self.path.read_bytes())

    def test_pending_without_stop(self):
        """Submit is not proof of failure. Keep the candidate across a later submit."""
        self.event("UserPromptSubmit", "a")
        one = self.cli("pending", "--next", "--require-wait", code=3)
        self.assertEqual(one["ready"][0]["available"], False)
        self.assertEqual(one["continuity"]["unresolved"],
                         [dict(task="private-B", revision=1, turn="a")])
        self.assertEqual(one["continuation"], "reconcile_turn_before_resume")
        self.assertEqual(self.cli("pending", "--next")["continuity"], one["continuity"])
        again = self.event("UserPromptSubmit", "b")
        self.assertIn("sans Stop observé", again["hookSpecificOutput"]["additionalContext"])
        self.assertEqual(self.event("Stop", "a", GOOD), {})
        self.assertEqual(self.event("UserPromptSubmit", "b"), {})
        self.event("Stop", "b", GOOD)
        self.assertEqual(self.cli("pending", "--next")["continuity"]["unresolved"],
                         one["continuity"]["unresolved"])
        record(self.db, *self.scope, "private-B", 2, "withdrawn", "withdrawal")
        self.assertEqual(self.cli("pending", "--next")["continuity"]["unresolved"], [])

    def test_public_readback(self):
        """Compare an exact public item with the candidate without inferring delivery."""
        self.event("UserPromptSubmit", "t")
        self.event("Stop", "t", GOOD)
        row = dict(thread_id="local", turn_id="t", item=dict(id="id", type="agentMessage", text=GOOD))
        args = ("pending", "--next", "--expect-project", self.scope[0],
                "--session", "local", "--expect-turn", "t", "--expect-message", "id")
        ok = self.invoke(row, *args)["report"]
        self.assertEqual(ok["comparison"], "same_text")
        self.assertEqual(ok["missing"], [])
        row["item"]["text"] = GOOD.replace("La levée de la pause.", "…")
        changed = self.invoke(row, *args, code=3)["report"]
        self.assertEqual(changed["missing"], ["Déclencheur"])
        self.assertEqual(changed["comparison"], "different_text")
        for bad in (dict(row, thread_id="other"), dict(row, turn_id="wrong"),
                    dict(row, item=dict(row["item"], id="wrong")),
                    dict(row, item=dict(row["item"], type="userMessage"))):
            self.assertEqual(self.invoke(bad, *args, code=3)["report"]["error"], "invalid_item")

    def test_no_evidence_no_claim(self):
        """An absent payload is unknown. A duplicate cannot manufacture a draft."""
        self.event("UserPromptSubmit", "x")
        self.assertIn("indisponible", self.event("Stop", "x")["reason"])
        self.assertEqual(self.event("Stop", "x", GOOD), {})
        view = self.cli("pending", "--next", "--expect-turn", "x")
        self.assertEqual(view["continuity"]["draft"]["status"], "unavailable")
        self.assertEqual(view["continuity"]["unresolved"], [])
        self.assertEqual(hook(self.path, dict(self.stop, session_id="other",
                         turn_id="x", stop_hook_active=True)), {})

    def test_receipt_and_fresh_revision(self):
        """A delivered revision closes the hint, a successor is independent."""
        self.event("UserPromptSubmit", "a")
        self.cli("handoff", "--task", "private-B", "--revision", "1", "--receipt", "proof")
        view = self.cli("pending", "--next", "--from-handoff", "--expect-task",
                        "private-B", "--expect-revision", "2", "--expect-receipt", "proof")
        self.assertTrue(view["receipt_matched"])
        self.assertEqual(view["continuity"]["unresolved"], [])
        record(self.db, *self.scope, "private-B", 3, "ready", "new mandate")
        self.assertFalse(any(row["revision"] == 1 for row in
                             self.cli("pending", "--next")["continuity"]["unresolved"]))

    def test_no_automatic_dispatch(self):
        """Check child isolation and a real hold without blocking independent review."""
        self.event("UserPromptSubmit", "a")
        record(self.db, *self.scope, "private-A", 1, "human", "hold")
        view = self.cli("pending", "--next")
        self.assertEqual([x["task"] for x in view["continuity"]["unresolved"]], ["private-B"])
        self.assertEqual(view["deferred"], [dict(task="private-A", revision=1)])
        self.assertNotIn("Bilan incomplet", str(hook(self.path, dict(
            self.stop, session_id="unlinked", last_assistant_message="Terminé."))))

    def test_mid_turn_successor(self):
        """A new assignment mid-turn gets a distinct marker, never a dispatch."""
        self.event("UserPromptSubmit", "a")
        self.cli("handoff", "--task", "private-B", "--revision", "1", "--receipt", "receipt",
                 "--follow-task", "next", "--follow-evidence", "own mandate")
        self.assertEqual(self.cli("pending", "--next")["continuity"]["unresolved"],
                         [dict(task="next", revision=1, turn="a")])
        self.event("Stop", "a", GOOD)
        self.assertEqual(self.cli("pending", "--next")["continuity"]["unresolved"], [])

    def test_no_draft_or_malformed_item(self):
        """An original item needs its own review, even without an observed Stop."""
        args = ("pending", "--next", "--expect-project", self.scope[0],
                "--session", "local", "--expect-turn", "absent", "--expect-message", "id")
        row = dict(thread_id="local", turn_id="absent", item=dict(id="id", type="agentMessage", text=GOOD))
        self.assertEqual(self.invoke(row, *args)["report"]["comparison"], "unobserved")
        for text in ("", None, GOOD + "\nSuite — autre", GOOD.replace("Non, la pause reste en vigueur.", "…")):
            row["item"]["text"] = text
            self.invoke(row, *args, code=3)
