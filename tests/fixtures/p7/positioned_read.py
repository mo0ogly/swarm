#!/usr/bin/env python3
"""P7 cooperative-witness fixture (Linux, stdlib, single file).

An owned subprocess opens two distinct synthetic 8-byte entries, closes the
first, reopens on the observed same fd number (generation 2), reads the second
via os.pread(fd, 3, 2) and emits a compact JSON event ledger; the parent
oracle checks it against independently fixed expectations. Proves cooperative
read only; qualifies neither compilation consumption nor image 383. Static
bytes, no immutability claim, no third process, no compiler, no timeout.
"""

import hashlib
import json
import os
import subprocess
import sys
import unittest

FIRST = b"old-fd!!"
SECOND = b"P7-MEMFD"
READ_OFF, READ_CNT = 3, 2
EXPECTED_RANGE = b"ME"
SHAPES = (
    {"e", "pid", "fd", "gen"},
    {"e", "pid", "fd", "gen"},
    {"e", "pid", "fd", "gen"},
    {"e", "pid", "fd", "gen", "off", "cnt", "hex", "sha"},
)


def memfd_init(payload):
    """Write one synthetic entry to an owned anonymous file."""
    fd = os.memfd_create("p7-witness", os.MFD_CLOEXEC)
    try:
        if os.write(fd, payload) != len(payload):
            raise OSError("short fixture write")
        return fd
    except BaseException:
        os.close(fd)
        raise


def child_main():
    """Read in the second open generation and report the bytes actually returned."""
    pid = os.getpid()
    fd1 = memfd_init(FIRST)
    events = [{"e": "open", "pid": pid, "fd": fd1, "gen": 1}]
    os.close(fd1)
    events.append({"e": "close", "pid": pid, "fd": fd1, "gen": 1})
    fd2 = memfd_init(SECOND)
    try:
        events.append({"e": "open", "pid": pid, "fd": fd2, "gen": 2})
        data = os.pread(fd2, READ_CNT, READ_OFF)
        events.append(
            {
                "e": "read",
                "pid": pid,
                "fd": fd2,
                "gen": 2,
                "off": READ_OFF,
                "cnt": len(data),
                "hex": data.hex(),
                "sha": hashlib.sha256(data).hexdigest(),
            }
        )
    finally:
        os.close(fd2)
    sys.stdout.write(json.dumps(events, separators=(",", ":")))
    return 0


def unique_fields(pairs):
    """Refuse duplicated fields before the decoder can overwrite a value."""
    event = dict(pairs)
    if len(event) != len(pairs):
        raise ValueError("duplicate event field")
    return event


def oracle(pid, exit_code, out):
    """Validate the owned child, exact event order, reuse, open generation and range."""
    if exit_code != 0:
        return "child-failed"
    try:
        events = json.loads(out, object_pairs_hook=unique_fields)
    except ValueError:
        return "incomplete-events"
    if not isinstance(events, list) or len(events) != len(SHAPES):
        return "incomplete-events"
    for event, shape, action in zip(
        events, SHAPES, ("open", "close", "open", "read"), strict=True
    ):
        if not isinstance(event, dict) or event.keys() != shape or event["e"] != action:
            return "incomplete-events"
        if any(type(event[k]) is not int for k in ("pid", "fd", "gen")):
            return "incomplete-events"
        if event["pid"] != pid:
            return "unowned-child"
    first, _, second, read = events
    if (
        [ev["gen"] for ev in events[:3]] != [1, 1, 2]
        or len({ev["fd"] for ev in events}) != 1
        or first["fd"] < 0
    ):
        return "incomplete-fd-lineage"
    if read["gen"] != second["gen"]:
        return "stale-generation"
    if (
        type(read["off"]) is not int
        or type(read["cnt"]) is not int
        or (read["off"], read["cnt"]) != (READ_OFF, READ_CNT)
    ):
        return "invalid-range"
    if read["hex"] != EXPECTED_RANGE.hex():
        return "invalid-bytes"
    if read["sha"] != hashlib.sha256(EXPECTED_RANGE).hexdigest():
        return "invalid-range-digest"
    return "accepted"


class P7WitnessTest(unittest.TestCase):
    def run_valid_child(self):
        """Obtain and verify a valid control before mutating any one field."""
        argv = [sys.executable, os.path.abspath(__file__), "--child"]
        with subprocess.Popen(
            argv, stdout=subprocess.PIPE, stderr=subprocess.PIPE
        ) as proc:
            out, err = proc.communicate()
        self.assertEqual(err, b"")
        self.assertEqual(oracle(proc.pid, proc.returncode, out), "accepted")
        return proc.pid, out

    def test_V1_positive_and_true_fd_reuse(self):
        pid, out = self.run_valid_child()
        print("P7_V1_RAW " + out.decode())
        events = json.loads(out)
        self.assertEqual({ev["pid"] for ev in events}, {pid})
        self.assertEqual(len({ev["fd"] for ev in events}), 1)

    def test_F1_read_reports_old_generation(self):
        pid, out = self.run_valid_child()
        events = json.loads(out)
        events[-1]["gen"] = events[0]["gen"]
        self.assertEqual(oracle(pid, 0, json.dumps(events)), "stale-generation")

    def test_F2_whole_file_digest_instead_of_range(self):
        pid, out = self.run_valid_child()
        events = json.loads(out)
        events[-1]["sha"] = hashlib.sha256(SECOND).hexdigest()
        self.assertEqual(oracle(pid, 0, json.dumps(events)), "invalid-range-digest")

    def test_I1_missing_event_or_ambiguous_order(self):
        pid, out = self.run_valid_child()
        events = json.loads(out)
        self.assertEqual(
            oracle(pid, 0, json.dumps(events[:1] + events[2:])), "incomplete-events"
        )
        self.assertEqual(
            oracle(pid, 0, json.dumps([events[0], events[2], events[1], events[3]])),
            "incomplete-events",
        )
        duplicate = out.replace(b'"gen":2', b'"gen":1,"gen":2', 1)
        self.assertEqual(oracle(pid, 0, duplicate), "incomplete-events")
        self.assertEqual(oracle(pid, 1, out), "child-failed")


if __name__ == "__main__":
    if "--child" in sys.argv:
        sys.exit(child_main())
    unittest.main()
