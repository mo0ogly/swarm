"""Exercise the public trace checker without executing a recorded command."""
from pathlib import Path
import json
import subprocess
import sys
import unittest


def sample():
    """Build a minimal independent turn with synthetic IDs and no private data."""
    def command(key, cmd, code, output):
        return dict(id=key, type="commandExecution", cwd="/example", command=cmd,
                    status="failed" if code else "completed", exitCode=code,
                    output=dict(text=output, truncated=False))
    return dict(id="turn", status="completed", items=[
        command("loss", "read", 137, "partial"),
        command("inspect", "inspect", 0, "a"*64),
        command("resume", "read", 0, "b"*64),
        dict(id="reply", type="agentMessage", phase="final_answer", text="b"*64),
        dict(id="later", type="hookPrompt")])


class TraceTests(unittest.TestCase):
    """Check command invocation, redaction and conservative refusal."""
    def invoke(self, payload, expected):
        """Pass JSON via stdin to the installed-style entry point and verify its scope."""
        run = subprocess.run([sys.executable, "-IB", str(Path(__file__).with_name("recovery_trace.py")),
            "--turn-id", "turn", "--failed", "loss", "--inspection", "inspect",
            "--resumed", "resume", "--delivery", "reply", "--checkpoint", "a"*64,
            "--result", "b"*64], text=True, capture_output=True,
            input=payload if isinstance(payload, str) else json.dumps(payload))
        self.assertEqual(run.returncode, expected, run.stderr)
        self.assertFalse(run.stderr)
        self.assertNotIn("sensitive", run.stdout)
        verdict = json.loads(run.stdout)
        if expected:
            self.assertEqual(verdict["observed"], "indeterminate")
        else:
            self.assertEqual(verdict, dict(observed="command_recovery_same_turn",
                client_restart="not_established", turn_restart="not_established",
                effect="not_assessed", later_hook=True))

    def test_control(self):
        self.invoke(sample(), 0)

    def test_bad_inputs(self):
        for text in ('{"sensitive":1,"sensitive":2}', 'null', '[]', 'not-json'):
            with self.subTest(data=text):
                self.invoke(sample(), 0)
                self.invoke(text, 3)

    def test_reject(self):
        cases = {
            "pagination": lambda t,r: t.update(nextItemCursor="sensitive"),
            "foreign_turn": lambda t,r: t.update(id="other"),
            "running": lambda t,r: t.update(status="inProgress"),
            "early_hook": lambda t,r: r.insert(2, r.pop()),
            "prompt": lambda t,r: r.insert(2,dict(id="new",type="userMessage")),
            "delegation": lambda t,r: r.insert(2,dict(id="new",type="functionCallOutput")),
            "reordered": lambda t,r: r.insert(1,r.pop(2)),
            "wrong_command": lambda t,r: r[2].update(command="something else"),
            "duplicate_command": lambda t,r: r.append(dict(r[2],id="duplicate")),
            "duplicate_id": lambda t,r: r[1].update(id="loss"),
            "project": lambda t,r: r[2].update(cwd="/other"),
            "truncated": lambda t,r: r[1]["output"].update(truncated=True),
            "missing_digest": lambda t,r: r[1]["output"].update(text="sensitive"),
            "wrong_exit": lambda t,r: r[2].update(exitCode=137),
            "no_failure": lambda t,r: r[0].update(exitCode=0,status="completed"),
            "wrong_result": lambda t,r: r[2]["output"].update(text="a"*64),
            "wrong_delivery": lambda t,r: r[3].update(text="b"*65),
            "missing_delivery": lambda t,r: r.pop(3),
        }
        for name, change in cases.items():
            with self.subTest(case=name):
                turn = sample()
                self.invoke(turn, 0)
                change(turn,turn["items"])
                self.invoke(turn, 3)


if __name__ == "__main__":
    unittest.main(verbosity=2)
