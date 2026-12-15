"""Exercise the external observer on synthetic identities and private local files."""
import errno
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import desktop_witness as witness


class Witness(unittest.TestCase):
    """No client process, credentials, signals or native hook involved."""

    def setUp(self):
        """Use a private observer directory separate from the disposable profile."""
        workspace = tempfile.TemporaryDirectory()
        self.addCleanup(workspace.cleanup)
        self.root = Path(workspace.name)
        self.folder = self.root / "observer"
        self.folder.mkdir(mode=0o700)
        self.fd = os.open(self.folder, os.O_DIRECTORY | os.O_RDONLY)
        self.addCleanup(os.close, self.fd)
        self.file = self.folder / witness.NAME
        first = dict(client=8, server=13, worker=16, ancestry=[16,14,13,8],
                     start=1, authenticated=True, thread="thread-id", profile="profile-id",
                     input_sha256="a"*64, turn="first-turn")
        self.request = dict(task="read-only", revision=3, first=first, attempt="new-attempt",
                            domain="b"*64, step="read", ticks=[9,8,7,5])

    def save(self):
        """Create this attempt once and retain the reference for later review."""
        ack = witness.publish(self.fd, **self.request)
        return dict(self.request, checkpoint=dict(ack, directory=str(self.folder)))

    def test_loss_then_read(self):
        """An original outside a discarded profile survives, without any second publication."""
        with tempfile.TemporaryDirectory(dir=self.root) as profile:
            trace = self.save()
        self.assertFalse(Path(profile).exists())
        witness.reconcile(trace)
        with self.assertRaises(FileExistsError):
            self.save()
        witness.reconcile(trace)

    def test_sync_failure(self):
        """A failed directory sync yields no acknowledgement or automatic retry."""
        sync = os.fsync
        def fail(fd):
            """Inject a storage error after the data file has been synced."""
            if fd == self.fd:
                raise OSError(errno.ENOSPC, "directory sync failed")
            sync(fd)
        with patch.object(os, "fsync", fail), self.assertRaises(OSError) as exc:
            self.save()
        self.assertEqual(exc.exception.errno, errno.ENOSPC)
        self.assertTrue(self.file.exists())
        with self.assertRaises(FileExistsError):
            self.save()

    def test_replaced_before_reopen(self):
        """Identical bytes in a substituted file must not create an acknowledgement."""
        sync = os.fsync
        def swap(fd):
            """Replace the file only after the directory sync."""
            sync(fd)
            if fd == self.fd:
                moved = self.file.rename(self.root / "original")
                self.file.write_bytes(moved.read_bytes())
                self.file.chmod(0o600)
        with patch.object(os, "fsync", swap), self.assertRaises(ValueError):
            self.save()

    def test_private_and_corrupt(self):
        """Reject a shared destination, damaged proof, or symlinked parent."""
        self.folder.chmod(0o750)
        with self.assertRaises(ValueError):
            self.save()
        self.folder.chmod(0o700)
        trace = self.save()
        alias = self.root / "alias"
        alias.symlink_to(self.folder)
        with self.assertRaises(OSError):
            witness.reconcile(dict(trace, checkpoint=dict(trace["checkpoint"],directory=str(alias))))
        raw = self.file.read_bytes()
        self.file.write_bytes(raw[:-1] + b"!")
        with self.assertRaises(ValueError):
            witness.reconcile(trace)

    def test_incomplete(self):
        """Require observed first-generation evidence before creating any file."""
        for bad in [dict(ticks=[9,8,7]), dict(ticks=[5,7,8,9]), dict(revision=True),
                    dict(attempt="thread-id"), dict(domain="unbound"),
                    dict(first=dict(self.request['first'], authenticated=False))]:
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                witness.publish(self.fd, **dict(self.request, **bad))
            self.assertFalse(self.file.exists())

    def test_driver_confirmation(self):
        """Neither a delayed acknowledgement nor a stale process permits progression."""
        ack = witness.publish(self.fd, **self.request)
        self.assertEqual(witness.confirm(self.fd, ack, **self.request), ack["sha256"])
        for bad in (None, {}, dict(ack, ticks=[9,8,7,5.0]), dict(ack, attempt="another")):
            with self.assertRaises(ValueError):
                witness.confirm(self.fd, bad, **self.request)
        with self.assertRaises(ValueError):
            witness.confirm(self.fd, ack, **dict(self.request, ticks=[10,8,7,5]))
        self.file.unlink()
        with self.assertRaises(FileNotFoundError):
            witness.confirm(self.fd, ack, **self.request)
