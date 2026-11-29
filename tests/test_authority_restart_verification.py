"""Guard the ordering and failure modes of the local restart verification."""

import contextlib
import io
import sys
import unittest
from pathlib import Path
from unittest.mock import Mock, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
import swarm_local
from verification import verify_authority_restart as verifier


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


class RestartCommand(unittest.TestCase):
    """Check launcher dispatch, effect scope and post-restart refusal."""

    def harness(self, listen="127.0.0.1:42001", previous_pid=11):
        """Replace only system effects; execute authority CLI dispatch and parsing."""
        calls = Mock()
        calls.pid.return_value = previous_pid
        calls.verify.return_value = 22
        self.enterContext(patch.object(swarm_local, "unit_addresses", return_value=(listen, "127.0.0.1:42002")))
        self.enterContext(patch.object(verifier, "main_pid", calls.pid))
        self.enterContext(patch.object(verifier, "verify_restart", calls.verify))
        self.enterContext(patch.object(swarm_local.subprocess, "run", calls.run))
        self.enterContext(patch.object(swarm_local.Path, "open", side_effect=lambda *_: io.BytesIO(b"authority image")))
        self.output = self.enterContext(contextlib.redirect_stdout(io.StringIO()))
        return calls

    def test_restart_command_verifies_daemon_after_systemctl(self):
        calls = self.harness()
        sha = swarm_local.hashlib.sha256(b"authority image").hexdigest()
        self.assertEqual(swarm_local.authority(["restart", "--startup-timeout", "7"]), 0)
        self.assertEqual([event[0] for event in calls.mock_calls], ["run", "pid", "run", "verify"])
        self.assertEqual([call.args[0] for call in calls.run.call_args_list], [
            ["sudo", "-v"],
            ["sudo", "-n", "--", "systemctl", "restart", "swarm-authority.service"],
        ])
        calls.verify.assert_called_once_with(11, sha, 42001, 7)
        self.assertIn("PID 22", self.output.getvalue())

    def test_restart_command_keeps_verification_failure_visible(self):
        calls = self.harness()
        calls.verify.side_effect = RuntimeError("authority login returned HTTP 403")
        with self.assertRaisesRegex(RuntimeError, "non confirmée .*HTTP 403"):
            swarm_local.authority(["restart"])
        self.assertEqual(calls.run.call_count, 2)
        self.assertNotIn("Démon d’autorité prêt", self.output.getvalue())

    def test_restart_command_refuses_stopped_unit(self):
        calls = self.harness(previous_pid=0)
        with self.assertRaisesRegex(RuntimeError, "d’autorité arrêté"):
            swarm_local.authority(["restart"])
        calls.run.assert_called_once_with(["sudo", "-v"], check=True)
        calls.verify.assert_not_called()

    def test_restart_command_refuses_non_loopback_or_invalid_timeout(self):
        calls = self.harness(listen="192.0.2.1:42001")
        with self.assertRaisesRegex(RuntimeError, "IPv4 locale"):
            swarm_local.authority(["restart"])
        with contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit) as error:
            swarm_local.authority(["restart", "--startup-timeout", "nan"])
        self.assertEqual(error.exception.code, 2)
        self.assertEqual(calls.mock_calls, [])


if __name__ == "__main__":
    unittest.main()
