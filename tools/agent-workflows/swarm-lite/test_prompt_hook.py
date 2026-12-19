"""prompt_hook.py: fixed reminder on UserPromptSubmit only; silent and non-blocking otherwise."""
import json
import subprocess
import sys
import unittest
from pathlib import Path

HOOK = Path(__file__).resolve().parent / "prompt_hook.py"


def run(data):
    return subprocess.run([sys.executable, "-IB", str(HOOK)], input=data, capture_output=True)


class PromptHook(unittest.TestCase):
    def test_reminder_on_prompt_submit(self):
        p = run(json.dumps({"hook_event_name": "UserPromptSubmit", "prompt": "x"}).encode())
        self.assertEqual(p.returncode, 0)
        out = json.loads(p.stdout)["hookSpecificOutput"]
        self.assertEqual(out["hookEventName"], "UserPromptSubmit")
        self.assertIn("swarm-lite-handoff", out["additionalContext"])
        self.assertIn("grants no authority", out["additionalContext"])

    def test_silent_on_other_invalid_or_oversized_input(self):
        for data in (json.dumps({"hook_event_name": "Stop"}).encode(), b"not json", b"\xff\xfe",
                     json.dumps(["UserPromptSubmit"]).encode(),
                     json.dumps({"hook_event_name": "UserPromptSubmit", "prompt": "x" * 70000}).encode()):
            p = run(data)
            self.assertEqual((p.returncode, p.stdout, p.stderr), (0, b"", b""), data[:40])


if __name__ == "__main__":
    unittest.main()
