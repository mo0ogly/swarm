"""Source regressions for Linux reconstruction. No real process, account or receipt."""
from contextlib import ExitStack
import stat
import unittest
from unittest.mock import Mock, call, patch

import desktop_generation as generation


class Generation(unittest.TestCase):
    def test_final_binding(self):
        """A last read ID alone cannot authorize a different command, role or nonce."""
        context = dict(hostId="host", threadId="thread", turnId="turn", commandId="command",
                       command_sha256="a"*64, attempt="attempt", role="final",
                       nonce="b"*64, read_id="c"*64)
        generation._correlate(context.copy(), context)
        for key in context:
            with self.assertRaises(ValueError):
                generation._correlate(dict(context, **{key: "foreign"}), context)
        with self.assertRaises(ValueError):
            generation._correlate(dict(context, extra="x"), context)

    def test_chain(self):
        """Keep an intermediate handle through remeasurement. Reject losses and broken links."""
        ids = dict(client=10, server=20, worker=40)
        handles = {10: 11, 20: 12, 40: 13}
        monitor = Mock()
        monitor.poll.return_value = []
        parents = {40: 30, 30: 20, 20: 10}
        with patch.object(generation, "os") as system, patch.object(
                generation, "_pid", side_effect={11: 10, 12: 20, 13: 40, 14: 30}.__getitem__), patch.object(
                generation, "_parent", side_effect=lambda pid, ticks: parents[pid]), patch.object(
                generation.wait_watch, "producer", side_effect=lambda pid: pid + 1):
            system.pidfd_open.return_value = 14
            with ExitStack() as stack:
                def walk():
                    return generation._walk(ids, handles, stack, monitor)

                expected = ([40, 30, 20, 10], [41, 31, 21, 11])
                self.assertEqual(walk(), expected)
                self.assertEqual(walk(), expected)
                system.pidfd_open.assert_called_once_with(30)
                system.close.assert_not_called()
                for bad in (10, 40):
                    parents[30] = bad
                    with self.assertRaises(ValueError):
                        walk()
                parents[30] = 20
                handles[40] = 12
                with self.assertRaises(ValueError):
                    walk()
                handles[40] = 13
                monitor.poll.return_value = [(14, 1)]
                with self.assertRaises(ValueError):
                    walk()
            system.close.assert_called_once_with(14)

    def test_birth_and_identity(self):
        """Reject a changed birth, substituted executable or changed worker directory."""
        with patch.object(generation, "Path") as path:
            path.return_value.read_bytes.return_value = b"40 (a) b) S 30 " + b"0 " * 17 + b"41"
            self.assertEqual(generation._parent(40, 41), 30)
            with self.assertRaises(ValueError):
                generation._parent(40, 42)
        ids = dict(client=10, server=20, worker=40)
        programs = dict(client=14, server=15, worker=16)
        with patch.object(generation, "os") as system:
            system.path.samestat.side_effect = lambda a, b: a == b
            system.fstat.side_effect = lambda fd: fd
            for index in (None, 0, 1, 2, 3):
                files = [14, 15, 16, 17]
                if index is None:
                    system.stat.side_effect = files
                    generation._identity(ids, programs, 17)
                else:
                    files[index] = 18
                    system.stat.side_effect = files
                    with self.assertRaises(ValueError):
                        generation._identity(ids, programs, 17)

    def test_pidfd(self):
        """Parse synthetic Linux fdinfo and reject dead, ambiguous and unrelated descriptors."""
        with patch.object(generation, "os") as system, patch.object(generation, "Path") as path:
            system.readlink.return_value = "anon_inode:[pidfd]"
            read = path.return_value.read_bytes
            read.return_value = b"pos:\t0\nPid:\t27\nNSpid:\t27\t1\n"
            self.assertEqual(generation._pid(7), 27)
            path.assert_called_once_with("/proc/self/fdinfo/7")
            for bad in (b"", b"Pid: -1", b"Pid: 0", b"Pid: 27\nPid: 27", b"Pid: 27x"):
                read.return_value = bad
                with self.assertRaises(ValueError):
                    generation._pid(7)
            system.readlink.return_value = "pipe:[7]"
            read.return_value = b"Pid: 27"
            with self.assertRaises(ValueError):
                generation._pid(7)

    def test_capture_boundary(self):
        """Synthetic authority and procfs only. Check actual provider outputs outside capture."""
        readers = {role: Mock() for role in generation.desktop_pipeline.ROLES}
        attestors = {role: Mock() for role in (*readers, "final")}
        args = dict(objects=(4, 5, 6, 7, 8), cancel_fd=9, storage=None, admission={},
                    binding={}, host_id="host", readers=readers, attestors=attestors,
                    pidfds=dict(client=10, server=11, worker=12), client_exe=13, server_exe=14)
        monitor = Mock()
        monitor.poll.return_value = []

        contexts = {}
        results = {}
        fault = None

        def inspect(**kwargs):
            """Invoke the bound operations without publishing or claiming a receipt."""
            results.clear()
            for index, role in enumerate(("observe", "reread", "state", "final")):
                fn = kwargs["observe"] if role == "final" else kwargs["sources"][role][1]
                context = dict(hostId="host", threadId="thread", turnId="turn", commandId="command",
                               command_sha256="a"*64, attempt="attempt", role=role,
                               nonce=f"{index+1:064x}", read_id=f"{min(index, 2)+10:064x}")
                contexts[role] = context.copy()
                facts = dict(task="task", revision=1, step="step", profile="profile",
                             authenticated=True, start=1, input_sha256="c"*64,
                             client=20, server=21, worker=22)
                if role == "final" and fault:
                    facts.update(fault)
                attestors[role].return_value = dict(context=context, facts=facts)
                results[role] = fn(9, **context)
            return "synthetic"

        with patch.object(generation, "os") as system, patch.object(
                generation.select, "poll", return_value=monitor), patch.object(
                generation, "_pid", side_effect=lambda fd: fd + 10), patch.object(
                generation.desktop_sources, "capture", side_effect=inspect) as service, patch.object(
                generation.wait_watch, "domain", return_value="d"*64), patch.object(
                generation.wait_watch, "producer", side_effect=lambda pid: pid+100), patch.object(
                generation, "_parent", side_effect=lambda pid, ticks: pid-1), patch.object(
                generation, "_identity"), patch.object(generation.desktop_reader, "_generation") as check:
            system.fstat.return_value.st_mode = stat.S_IFREG
            system.readlink.return_value = str(system.getpid.return_value)
            self.assertEqual(generation.capture(**args), "synthetic")
            service.assert_called_once()
            first = dict(thread="thread", turn="turn", profile="profile", authenticated=True,
                         start=1, input_sha256="c"*64, client=20, server=21, worker=22,
                         ancestry=[22, 21, 20])
            expected = dict(task="task", revision=1, first=first, attempt="attempt",
                            step="step", domain="d"*64, ticks=[122, 121, 120])
            self.assertEqual(check.call_args_list, [call(expected, 6, 8)]*4)
            for role, operation in attestors.items():
                operation.assert_called_once_with(9, **contexts[role])
                self.assertEqual(results[role], dict(context=contexts[role], observation=expected))
            for fault in (dict(worker=23), dict(authenticated=False)):
                with self.assertRaises(generation.desktop_controller.Unconfirmed):
                    generation.capture(**args)
                self.assertEqual(set(results), {"observe", "reread", "state"})
            service.reset_mock()
            monitor.poll.return_value = [(9, 1)]
            with self.assertRaises(generation.desktop_controller.Unconfirmed):
                generation.capture(**args)
            service.assert_not_called()
            self.assertIn(call.register(9, generation.select.POLLIN | generation.select.POLLRDHUP),
                          monitor.mock_calls)
