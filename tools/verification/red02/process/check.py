#!/usr/bin/env python3
"""Reconcile the two fixture-owned journals from a fresh RED02 process run."""

import argparse
import hashlib
import json
from pathlib import Path


PAYLOAD = b"AZUR"
RECEIPT = {
    "event": "receipt", "bytes": len(PAYLOAD), "hex": PAYLOAD.hex(),
    "sha256": hashlib.sha256(PAYLOAD).hexdigest(),
}
MODES = ("exact", "refused", "refused-ed", "refused-ml", "ack-loss", "incomplete")


class Incomplete(Exception):
    """The observation cannot establish an outcome."""


def load(path):
    """Read complete JSONL records. Every writer terminates records with LF."""
    with path.open("rb") as source:
        rows = []
        for line in source:
            if not line.endswith(b"\n"):
                raise Incomplete(f"{path.name}: unfinished record")
            record = json.loads(line.decode("utf-8"))
            if not isinstance(record, dict) or not isinstance(record.get("event"), str):
                raise ValueError(f"{path.name}: malformed event")
            rows.append(record)
    return rows


def same_record(row, expected):
    """Match fields with JSON types preserved, including integers versus booleans."""
    return all(type(row.get(k)) is type(v) and row[k] == v for k, v in expected.items())


def reconcile(run, mode):
    """Accept only the complete ordered traces for a named, fixed-payload scenario."""
    try:
        b = load(run / "b.jsonl")
    except FileNotFoundError as e:
        raise Incomplete("b.jsonl: missing") from e
    if not b:
        raise Incomplete("b.jsonl: empty")

    a = load(run / "a.jsonl")
    for records in (a, b):
        if not records or records[0]["event"] != "start":
            raise ValueError("missing start event")
        if records[0].get("mode") != mode:
            raise ValueError("journal scenario differs from the requested run")
        pid = records[0].get("pid")
        if type(pid) is not int or pid <= 0:
            raise ValueError("invalid process ID")
    if a[0]["pid"] == b[0]["pid"]:
        raise ValueError("A and B have the same PID")

    if not same_record(a[0], {"receiver_pid": b[0]["pid"]}):
        raise ValueError("receiver PID differs from the child launched by A")

    if mode.startswith("refused"):
        sender = ["start", "refused", "finish"]
        count = 0
        verdict = "refused-before-send"
    elif mode == "ack-loss":
        sender = ["start", "sent", "ack-missing", "replay-refused", "finish"]
        count = 1
        verdict = "ack-lost-no-replay"
    elif mode == "exact":
        sender = ["start", "sent", "ack", "finish"]
        count = 1
        verdict = "exact"
    else:
        sender = ["start", "sent", "ack-missing", "finish"]
        count = 1
        verdict = "observation-incomplete"

    if [row["event"] for row in a] != sender:
        raise ValueError("unexpected sender event sequence")
    if count and not same_record(a[1], {"bytes": len(PAYLOAD)}):
        raise ValueError("wrong emitted length")
    if not count:
        reasons = ("signature",) if mode != "refused" else ("copy-scope", "inactive-or-stale")
        if a[1].get("reason") not in reasons:
            raise ValueError("unexpected refusal reason")
    if mode == "ack-loss" and a[3].get("reason") != "intent-used":
        raise ValueError("unexpected replay refusal reason")
    events = [row["event"] for row in b]
    if mode == "incomplete" and events == ["start", "partial"]:
        if not same_record(b[1], {"hex": PAYLOAD[:2].hex(), "bytes": 2}):
            raise ValueError("wrong receiver prefix")
        raise Incomplete("b.jsonl: observed two-byte prefix")
    if events[-1] != "complete":
        raise Incomplete("b.jsonl: missing complete event")
    if mode == "incomplete":
        raise ValueError("complete B journal in the incomplete scenario")
    if events != ["start"] + ["receipt"] * count + ["complete"]:
        raise ValueError("unexpected receiver event sequence")
    if count and not same_record(b[1], RECEIPT):
        raise ValueError("wrong receiver bytes or digest")
    if not same_record(b[-1], {"count": count, "bytes": len(PAYLOAD) * count}):
        raise ValueError("wrong receiver totals")
    return verdict


def main():
    """Emit one JSON verdict; statuses 0/1/2 mean matched/invalid/incomplete."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("run", type=Path)
    parser.add_argument("mode", choices=MODES)
    args = parser.parse_args()
    try:
        result = {"verdict": reconcile(args.run, args.mode)}
        code = 0
    except Incomplete as e:
        result, code = {"verdict": "observation-incomplete", "detail": str(e)}, 2
    except (OSError, ValueError) as e:
        result, code = {"verdict": "invalid", "detail": str(e)}, 1
    print(json.dumps(result, sort_keys=True))
    return code


if __name__ == "__main__":
    raise SystemExit(main())
