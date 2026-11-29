"""Guard the ordering and failure modes of the local restart verification."""

import sys
import unittest
from pathlib import Path
from unittest.mock import Mock, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools/verification"))
import verify_authority_restart as verifier


class RestartVerification(unittest.TestCase):
    """Exercise the entry point's verification with transient startup and refusals."""

    digest = "a" * 64

    def harness(self, statuses, pids):
        """Provide startup observations and record cross-boundary call order."""
        calls = Mock()
        self.enterContext(patch.object(verifier.http.client, "HTTPConnection", calls.connect))
        self.enterContext(patch.object(verifier.subprocess, "check_output", calls.command))
        self.enterContext(patch.object(verifier.time, "sleep"))
        calls.connect.return_value.getresponse.side_effect = [
            Mock(status=status) for status in statuses
        ]
        calls.command.side_effect = [str(pids[0]), f"{self.digest}  /proc/22/exe", str(pids[1])]
        return calls

    def test_http_503_is_followed_by_readiness_before_the_first_pid_or_hash(self):
        calls = self.harness([503, 200], [22, 22])
        self.assertEqual(verifier.verify_restart(11, self.digest, 38433, 2), 22)
        entries = calls.mock_calls
        ready = [i for i, event in enumerate(entries)
                 if event[0] == "connect().getresponse"]
        commands = [i for i, event in enumerate(entries) if event[0] == "command"]
        self.assertEqual(len(ready), 2)
        self.assertEqual(len(commands), 3)
        self.assertLess(ready[-1], commands[0])
        self.assertEqual(calls.command.call_args_list[1].args[0][-1], "/proc/22/exe")

    def test_http_redirect_refuses_without_measuring(self):
        calls = self.harness([302], [22, 22])
        with self.assertRaisesRegex(RuntimeError, "HTTP 302"):
            verifier.verify_restart(11, self.digest, 38433, 2)
        calls.command.assert_not_called()

    def test_previous_pid_refuses_without_measuring(self):
        calls = self.harness([200], [11, 11])
        with self.assertRaisesRegex(RuntimeError, "did not change"):
            verifier.verify_restart(11, self.digest, 38433, 2)
        self.assertEqual(calls.command.call_count, 1)

    def test_pid_change_during_hash_refuses(self):
        self.harness([200], [22, 23])
        with self.assertRaisesRegex(RuntimeError, "changed while verifying"):
            verifier.verify_restart(11, self.digest, 38433, 2)

    def test_wrong_executable_refuses_after_readiness(self):
        self.harness([200], [22, 22])
        with self.assertRaisesRegex(RuntimeError, "executable SHA-256"):
            verifier.verify_restart(11, "b" * 64, 38433, 2)


if __name__ == "__main__":
    unittest.main()
