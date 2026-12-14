"""Check the observable order of a command recovery inside one completed turn.

Read one public turn JSON on stdin. Never execute commands in the transcript.
Proof of application restart, valid authority and effect reconciliation are
outside this tool's scope. Exit 3 on missing or contradictory evidence.
"""
import argparse
import json
import re
import sys


class Incomplete(ValueError):
    """Fixed diagnostic codes only, without private event payloads."""


def require(condition, reason):
    """Reject uncertainty without exposing transcript contents."""
    if not condition:
        raise Incomplete(reason)


def unique(pairs):
    """Reject duplicate JSON object keys at every level before validation."""
    obj = {}
    for key, value in pairs:
        require(key not in obj, "duplicate_key")
        obj[key] = value
    return obj


def contains(event, digest):
    """Match a whole hexadecimal SHA-256 token in a complete command output."""
    out = event.get("output")
    require(isinstance(out, dict) and out.get("truncated") is False
            and isinstance(out.get("text"), str), "incomplete_output")
    return re.search(r"(?<![0-9a-fA-F])" + digest + r"(?![0-9a-fA-F])", out["text"])


def check(turn, *, turn_id, failed, inspection, resumed, delivery, checkpoint, result):
    """Verify an ordered subsequence against independent IDs and digests.

    Requires a full public turn and an identical command before and after the
    observed inspection. Returns command-level evidence only. Raises Incomplete
    on a gap, additional invocation, early hook, prompt or ambiguous identity.
    """
    require(isinstance(turn, dict) and isinstance(turn_id, str) and turn_id.strip() and turn.get("id") == turn_id
            and turn.get("status") == "completed" and not turn.get("error")
            and turn.get("nextItemCursor") is None, "incomplete_turn")
    require(checkpoint != result and all(isinstance(d, str) and re.fullmatch("[0-9a-f]{64}", d)
            for d in (checkpoint, result)), "invalid_digest")
    rows = turn.get("items")
    require(isinstance(rows, list) and rows, "missing_events")
    order = {}
    for n, event in enumerate(rows):
        require(isinstance(event, dict) and isinstance(event.get("id"), str)
                and event["id"].strip() and event["id"] not in order, "bad_event_id")
        order[event["id"]] = n
    ids = (failed, inspection, resumed, delivery)
    require(all(i in order for i in ids), "missing_event")
    a, b, c, d = (order[i] for i in ids)
    require(a < b < c < d, "wrong_order")
    for event in rows[a:d+1]:
        require(event.get("type") in ("commandExecution", "agentMessage", "reasoning"),
                "intervening_event")
    for n in (a, b, c):
        event = rows[n]
        require(event.get("type") == "commandExecution" and type(event.get("exitCode")) is int,
                "missing_exit")
        ok = n != a
        require((event["exitCode"] == 0) == ok and
                event.get("status") == ("completed" if ok else "failed"), "wrong_exit")
    cwd = rows[a].get("cwd")
    require(isinstance(cwd, str) and cwd.strip() and
            all(rows[n].get("cwd") == cwd for n in (b, c)), "project_mismatch")
    for event in rows:
        if event.get("type") == "commandExecution":
            require(isinstance(event.get("command"), str) and event["command"].strip(),
                    "incomplete_command")
    cmd = rows[a].get("command")
    require(isinstance(cmd, str) and cmd.strip() and
            [n for n, e in enumerate(rows) if e.get("type") == "commandExecution"
             and e.get("command") == cmd] == [a,c], "command_mismatch")
    require(contains(rows[b], checkpoint), "missing_checkpoint")
    require(contains(rows[c], result), "missing_result")
    reply = rows[d]
    require(reply.get("type") == "agentMessage" and reply.get("phase") == "final_answer"
            and isinstance(reply.get("text"), str) and re.search(
                r"(?<![0-9a-fA-F])" + result + r"(?![0-9a-fA-F])", reply["text"]),
            "missing_delivery")
    return dict(observed="command_recovery_same_turn", client_restart="not_established",
                turn_restart="not_established", effect="not_assessed",
                later_hook=any(e.get("type") == "hookPrompt" for e in rows[d+1:]))


def main():
    """Emit a bounded public verdict. Never echo the input or trigger a retry."""
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    for name in ("turn-id", "failed", "inspection", "resumed", "delivery", "checkpoint", "result"):
        parser.add_argument("--"+name, required=True)
    args = parser.parse_args()
    try:
        turn = json.load(sys.stdin, object_pairs_hook=unique)
        verdict = check(turn, **vars(args))
    except (ValueError, RecursionError, OSError) as exc:
        print(json.dumps(dict(observed="indeterminate",
                              reason=str(exc) if isinstance(exc, Incomplete) else "unreadable")))
        return 3
    print(json.dumps(verdict))
    return 0


if __name__ == "__main__":
    sys.exit(main())
