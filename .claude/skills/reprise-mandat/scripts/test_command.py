"""Exercise the installed-style JSON entry point without user configuration."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest


class HookCommand(unittest.TestCase):
    def test_submit_then_stop_with_history(self):
        """Keep old tasks inert, check once, and recognize a later ready revision."""
        script = Path(__file__).with_name("reprise.py")
        # The launcher admits the volume and holds it for the whole recipe.
        # Passing dir explicitly prevents Python from searching local alternatives.
        base = Path(os.environ["TMPDIR"])
        self.assertTrue(base.is_absolute(), "an explicit absolute TMPDIR is required")
        self.assertEqual(base.resolve(strict=True), base, "TMPDIR must be canonical")
        self.assertNotEqual(base.stat().st_dev, os.stat("/").st_dev, "external TMPDIR required")
        with tempfile.TemporaryDirectory(dir=base) as home:
            def invoke(*args, event=None):
                """Launch the real script against a disposable user ledger."""
                result = subprocess.run(
                    [sys.executable, "-I", "-B", str(script), *args],
                    input=json.dumps(event), text=True, capture_output=True,
                    env={**os.environ, "HOME": home}, cwd=home,
                )
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertEqual(result.stderr, "")
                return json.loads(result.stdout) if result.stdout else None

            def ready(revision):
                """Record only synthetic review decisions in the isolated project."""
                invoke("record", "--session", "local", "--task", "review",
                       "--revision", str(revision), "--state", "ready",
                       "--evidence", "fixture")

            stop = dict(session_id="local", cwd=home, stop_hook_active=False,
                        hook_event_name="Stop")
            ready(1)
            submit = stop | {"hook_event_name": "UserPromptSubmit"}
            first = invoke("hook", event=submit)
            self.assertIn("hookSpecificOutput", first)
            last = invoke("hook", event=stop)
            self.assertEqual(last["decision"], "block")
            for value in (first["hookSpecificOutput"]["additionalContext"], last["reason"]):
                self.assertIn("PARENT-SUITE v1", value)
                self.assertIn("APEX", value)
            self.assertEqual(invoke("hook", event=stop), {})
            ready(1)
            self.assertEqual(invoke("hook", event=stop), {})
            ready(2)
            self.assertEqual(invoke("hook", event=stop | {"stop_hook_active": True}), {})
            self.assertEqual(invoke("hook", event=stop)["decision"], "block")
            self.assertEqual(invoke("hook", event=stop), {})
