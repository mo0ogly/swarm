"""File provider channel: entry, end of stream and reuse, without any Root runtime.

The provider side is an owned Python child that only writes the channel file
the way the fixture provider does (temporary file then rename). Every wait is
bound to a kernel event (channel publication, child exit); no duration is used.
"""
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

from fixture_area import fixture_area
import rust_mission_watch_worker as worker

PROVIDER = r'''
import json, os, sys
mode = sys.argv[1]
def publish(line):
    with open('provider-channel.tmp', 'xb') as stream:
        stream.write(line); stream.flush(); os.fsync(stream.fileno())
    os.rename('provider-channel.tmp', 'provider-channel.jsonl')
frame = (json.dumps(dict(pid=os.getpid(), mode=mode)) + '\n').encode()
if mode == 'absent':
    sys.exit(0)
if mode == 'noise-first':
    with open('unrelated.json', 'x') as stream:
        stream.write('{}')
    sys.stdin.buffer.read(1)
publish(frame)
sys.stdin.buffer.read()
if mode == 'late-frame':
    with open('provider-channel.jsonl', 'ab') as stream:
        stream.write(b'{"last": true}\n'); stream.flush(); os.fsync(stream.fileno())
'''


class FileProviderChannelTest(unittest.TestCase):
    """Reproduce each channel contract against a real process and real files."""

    def setUp(self):
        self.area = tempfile.TemporaryDirectory(dir=fixture_area(), prefix='file-provider-channel-')
        self.addCleanup(self.area.cleanup)
        self.workspace = Path(self.area.name) / 'watch-worker'
        self.listener = worker.FileProviderListener(self.workspace)
        self.addCleanup(self.listener.close)

    def provider(self, mode):
        """Start the owned provider in the workspace and hold a pidfd of it."""
        process = subprocess.Popen([sys.executable, '-I', '-c', PROVIDER, mode], cwd=self.workspace,
                                   stdin=subprocess.PIPE)
        self.addCleanup(process.wait)
        self.addCleanup(process.stdin.close)
        fd = os.pidfd_open(process.pid)
        self.addCleanup(os.close, fd)
        return process, fd

    def entry(self, mode):
        process, fd = self.provider(mode)
        channel = worker.await_provider(self.listener, [fd], 'provider ended before entry')
        self.addCleanup(channel.close)
        self.assertEqual(worker.peer_credentials(channel), (process.pid, os.getuid()))
        self.assertEqual(worker.frame(channel), dict(pid=process.pid, mode=mode))
        return process, channel

    def test_silent_provider_exit_is_end_of_stream(self):
        process, channel = self.entry('silent')
        process.stdin.close()
        self.assertEqual(channel.recv(1), b'')
        with self.assertRaisesRegex(RuntimeError, 'EOF before complete frame'):
            worker.frame(channel)

    def test_bytes_written_before_exit_precede_end_of_stream(self):
        process, channel = self.entry('late-frame')
        process.stdin.close()
        self.assertEqual(process.wait(), 0)
        self.assertEqual(worker.frame(channel), dict(last=True))
        self.assertEqual(channel.recv(1), b'')

    def test_owned_exit_without_channel_refuses_entry(self):
        process, fd = self.provider('absent')
        with self.assertRaisesRegex(RuntimeError, 'ended before entry'):
            worker.await_provider(self.listener, [fd], 'provider ended before entry')
        with self.assertRaisesRegex(RuntimeError, 'not published'):
            self.listener.accept()

    def test_unrelated_workspace_file_is_not_an_entry(self):
        process, fd = self.provider('noise-first')
        while not (self.workspace / 'unrelated.json').exists():
            os.sched_yield()
        self.assertFalse(self.listener.ready())
        process.stdin.write(b'G'); process.stdin.flush()
        channel = worker.await_provider(self.listener, [fd], 'provider ended before entry')
        self.addCleanup(channel.close)
        self.assertEqual(worker.frame(channel)['pid'], process.pid)

    def test_retired_channel_lets_next_provider_enter(self):
        process, channel = self.entry('silent')
        channel.sendall(b'Q')
        process.stdin.close()
        self.assertEqual(channel.recv(1), b'')
        self.assertFalse(self.listener.ready())
        archive = Path(self.area.name) / 'archive'
        self.listener.retire(archive)
        self.assertEqual(sorted(item.name for item in archive.iterdir()), ['probe-1', 'provider-channel.jsonl'])
        self.assertEqual(sorted(item.name for item in self.workspace.iterdir()), [])
        with self.assertRaisesRegex(RuntimeError, 'no accepted provider channel'):
            self.listener.retire(Path(self.area.name) / 'archive-2')
        second, _ = self.entry('silent')
        self.assertNotEqual(second.pid, process.pid)


if __name__ == '__main__':
    unittest.main()
