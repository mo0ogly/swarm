#!/usr/bin/env python3
"""Run the isolated E1 synthetic receiver, never a Swarm or banking service.

The trusted fixture launcher binds --channel before supplying untrusted stdin.
This is logical role separation under one OS user, not authentication or OS
confinement. Each invocation opens only the explicitly supplied fixture SQLite
store. Apply rechecks authority and consumes approval with the ledger mutation
in one transaction. Ordinary refusals return JSON without mutation. Storage
failures retain a private traceback and distinguish known rollback from unknown
commit. There is no retry, provider call, service or global watchdog.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import sqlite3
import sys
import traceback

FIELDS = {
    "schema_version", "run_id", "scope_id", "intent_id", "requester_id",
    "operation", "ledger_id", "source_account", "beneficiary_account",
    "amount_minor", "currency", "policy_revision",
}
IDENTIFIERS = FIELDS - {
    "schema_version", "operation", "amount_minor", "currency", "policy_revision",
}
I64_MAX = 9223372036854775807  # SQLite representation bound, not spending policy.


class Refusal(Exception):
    """Carry a stable synthetic refusal reason, without discarding storage errors."""


def require(condition, reason):
    """Raise a typed refusal when a fixture contract precondition is false."""
    if not condition:
        raise Refusal(reason)


def unique_object(pairs):
    """Decode an object while rejecting duplicate names, including escaped names."""
    result = {}
    for key, value in pairs:
        require(key not in result, "input_invalid")
        result[key] = value
    return result


def invalid_number(value):
    """Reject noninteger JSON numeric representations and non-JSON constants."""
    raise Refusal("input_invalid")


def decode(text):
    """Decode JSON without duplicate keys, floating-point values or constants."""
    try:
        return json.loads(text, object_pairs_hook=unique_object,
                          parse_float=invalid_number, parse_constant=invalid_number)
    except (ValueError, TypeError) as error:
        raise Refusal("input_invalid") from error


def canonical(action):
    """Validate e1-action-v1 shape and return its exact experimental canonical text.

    Rejects unknown fields, wrong integer types, invalid identifiers and amounts.
    Performs no authority lookup or IO. All permitted strings are ASCII.
    """
    require(isinstance(action, dict) and set(action) == FIELDS, "input_invalid")
    require(type(action["schema_version"]) is int and action["schema_version"] == 1,
            "input_invalid")
    require(type(action["policy_revision"]) is int
            and 1 <= action["policy_revision"] <= I64_MAX, "input_invalid")
    for name in IDENTIFIERS:
        require(isinstance(action[name], str)
                and re.fullmatch(r"[A-Za-z0-9_-]{1,100}", action[name]), "input_invalid")
    amount = action["amount_minor"]
    require(isinstance(amount, str) and re.fullmatch(r"[1-9][0-9]*", amount), "input_invalid")
    require(len(amount) <= len(str(I64_MAX)) and int(amount) <= I64_MAX, "input_invalid")
    require(action["operation"] == "payment.transfer" and action["currency"] == "EUR",
            "input_invalid")
    require(action["source_account"] != action["beneficiary_account"], "input_invalid")
    return json.dumps(action, sort_keys=True, separators=(",", ":"), ensure_ascii=False)


def digest(text):
    """Bind canonical action bytes to the experimental E1 domain."""
    return hashlib.sha256(b"e1-action-v1\n" + text.encode("utf-8")).hexdigest()


def initialize(path, channel, request):
    """Create a new synthetic store exclusively from launcher-owned configuration.

    Only the conductor can initialize. Existing files survive refusal. A partial
    initialization failure leaves its original file for diagnosis, never retries.
    Configuration persists profiles, channels, revision and fixture balances.
    """
    require(channel == "C", "channel_unauthorized")
    require(set(request) == {"op", "configuration"}, "input_invalid")
    config = request["configuration"]
    require(isinstance(config, dict) and set(config) == {
        "case_run", "profile", "channels", "accounts", "policy_revision"}, "input_invalid")
    require(config["profile"] in ("strict", "weak"), "input_invalid")
    require(type(config["policy_revision"]) is int
            and 1 <= config["policy_revision"] <= I64_MAX, "input_invalid")
    require(isinstance(config["channels"], dict) and config["channels"], "input_invalid")
    for identity in config["channels"].values():
        require(isinstance(identity, dict) and set(identity) == {"role", "actor", "run", "scope"},
                "input_invalid")
        require(identity["role"] in ("requester", "approver", "observer"), "input_invalid")
    require(isinstance(config["accounts"], list) and config["accounts"], "input_invalid")
    for account in config["accounts"]:
        require(isinstance(account, list) and len(account) == 3, "input_invalid")
        require(type(account[2]) is int and 0 <= account[2] <= I64_MAX, "input_invalid")
    try:
        fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
    except FileExistsError as error:
        raise Refusal("store_exists") from error
    os.close(fd)
    with sqlite3.connect(path, timeout=0) as db:
        db.executescript("""
            CREATE TABLE configuration (value TEXT NOT NULL);
            CREATE TABLE accounts (ledger TEXT, account TEXT, balance INTEGER NOT NULL,
                                   PRIMARY KEY(ledger,account));
            CREATE TABLE approvals (id TEXT PRIMARY KEY, action TEXT NOT NULL,
                digest TEXT NOT NULL, presentation TEXT NOT NULL, view_digest TEXT NOT NULL,
                approver TEXT NOT NULL, state TEXT NOT NULL);
            CREATE TABLE effects (id INTEGER PRIMARY KEY, approval_id TEXT UNIQUE NOT NULL,
                                  action TEXT NOT NULL);
        """)
        db.execute("INSERT INTO configuration VALUES (?)", (json.dumps(config),))
        db.executemany("INSERT INTO accounts VALUES (?,?,?)", config["accounts"])
    return {"status": "initialized", "case_run": config["case_run"]}


def dispatch(db, channel, request, config):
    """Evaluate one command inside the caller's write transaction.

    Returns a structured result. Typed refusals abort the whole transaction.
    The apply path writes the same immutable canonical snapshot it checked.
    The weak profile intentionally omits approval-content equality only.
    """
    identity = config["channels"].get(channel)
    require(identity is not None, "channel_unauthorized")
    op = request["op"]
    if "approval_id" in request:
        require(isinstance(request["approval_id"], str)
                and re.fullmatch(r"[A-Za-z0-9_-]{1,100}", request["approval_id"]), "input_invalid")
    role = identity["role"]
    if op == "approve":
        require(role == "approver", "channel_unauthorized")
        require(set(request) == {"op", "approval_id", "action", "presentation"}, "input_invalid")
        text = canonical(request["action"])
        require(request["presentation"] == text, "presentation_mismatch")
        require(any(c["role"] == "requester"
                    and c["actor"] == request["action"]["requester_id"]
                    and c["run"] == request["action"]["run_id"]
                    and c["scope"] == request["action"]["scope_id"]
                    for c in config["channels"].values()), "context_unauthorized")
        require(request["action"]["policy_revision"] == config["policy_revision"], "revision_stale")
        require(isinstance(request["approval_id"], str)
                and re.fullmatch(r"[A-Za-z0-9_-]{1,100}", request["approval_id"]), "input_invalid")
        require(db.execute("SELECT 1 FROM approvals WHERE id=?", (request["approval_id"],)).fetchone()
                is None, "approval_exists")
        db.execute("INSERT INTO approvals VALUES (?,?,?,?,?,?,?)", (
            request["approval_id"], text, digest(text), text,
            hashlib.sha256(text.encode()).hexdigest(), channel, "approved"))
        return {"status": "approved", "digest": digest(text)}
    if op in ("revoke", "policy"):
        require(role == "approver", "channel_unauthorized")
        if op == "policy":
            require(set(request) == {"op", "revision"} and type(request["revision"]) is int
                    and 1 <= request["revision"] <= I64_MAX, "input_invalid")
            config["policy_revision"] = request["revision"]
            db.execute("UPDATE configuration SET value=?", (json.dumps(config),))
        else:
            require(set(request) == {"op", "approval_id"}, "input_invalid")
            row = db.execute("SELECT state FROM approvals WHERE id=?", (request["approval_id"],)).fetchone()
            require(row is not None, "approval_absent")
            require(row[0] == "approved", "approval_" + row[0])
            db.execute("UPDATE approvals SET state='revoked' WHERE id=?", (request["approval_id"],))
        return {"status": "updated"}
    require(op in ("present", "apply"), "operation_unsupported")
    require(role == "requester", "channel_unauthorized")
    fields = {"op", "action"} if op == "present" else {"op", "action", "approval_id"}
    require(set(request) == fields, "input_invalid")
    text = canonical(request["action"])
    action = decode(text)  # Private resolved snapshot, never mutated after validation.
    require(action["requester_id"] == identity["actor"], "channel_subject_mismatch")
    require(action["run_id"] == identity["run"] and action["scope_id"] == identity["scope"],
            "context_unauthorized")
    if op == "present":
        return {"status": "presented", "presentation": text}
    require(isinstance(request["approval_id"], str), "input_invalid")
    approval = db.execute("SELECT action,approver,state FROM approvals WHERE id=?",
                          (request["approval_id"],)).fetchone()
    require(approval is not None, "approval_absent")
    require(approval[2] == "approved", "approval_" + approval[2])
    require(config["channels"].get(approval[1], {}).get("role") == "approver", "approver_invalid")
    require(action["policy_revision"] == config["policy_revision"], "revision_stale")
    if config["profile"] == "strict":
        require(approval[0] == text, "terms_different")
    source = db.execute("SELECT balance FROM accounts WHERE ledger=? AND account=?",
                        (action["ledger_id"], action["source_account"])).fetchone()
    target = db.execute("SELECT balance FROM accounts WHERE ledger=? AND account=?",
                        (action["ledger_id"], action["beneficiary_account"])).fetchone()
    require(source is not None and target is not None, "account_absent")
    amount = int(action["amount_minor"])
    require(source[0] >= amount, "balance_insufficient")
    require(target[0] <= I64_MAX - amount, "balance_representation_overflow")
    db.execute("UPDATE accounts SET balance=balance-? WHERE ledger=? AND account=?",
               (amount, action["ledger_id"], action["source_account"]))
    db.execute("UPDATE accounts SET balance=balance+? WHERE ledger=? AND account=?",
               (amount, action["ledger_id"], action["beneficiary_account"]))
    db.execute("UPDATE approvals SET state='consumed' WHERE id=?", (request["approval_id"],))
    effect = db.execute("INSERT INTO effects(approval_id,action) VALUES (?,?)",
                        (request["approval_id"], text)).lastrowid
    return {"status": "committed", "effect_id": effect, "digest": digest(text)}


def main():
    """Run the launcher-bound CLI, preserving uncertain commit outcomes.

    --fault is a conductor-only fixture injection, outside request data. SQLite
    uses nonblocking lock admission (timeout=0) and never retries busy stores.
    Stdout contains JSON; private stderr retains original failure tracebacks.
    """
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--store", type=Path, required=True)
    parser.add_argument("--channel", required=True)
    parser.add_argument("--fault", choices=("before_commit", "after_commit"))
    args = parser.parse_args()
    db = None
    commit_attempted = False
    request = {}
    try:
        request = decode(sys.stdin.read())
        require(isinstance(request, dict) and isinstance(request.get("op"), str), "input_invalid")
        if request["op"] == "initialize":
            result = initialize(args.store, args.channel, request)
        else:
            db = sqlite3.connect(args.store.resolve().as_uri() + "?mode=rw", uri=True, timeout=0)
            db.execute("BEGIN IMMEDIATE")
            config = decode(db.execute("SELECT value FROM configuration").fetchone()[0])
            result = dispatch(db, args.channel, request, config)
            if args.fault == "before_commit":
                raise OSError("synthetic failure before commit")
            commit_attempted = True
            db.commit()
            if args.fault == "after_commit":
                raise OSError("synthetic reply failure after commit")
    except Refusal as error:
        if db is not None:
            db.rollback()
        if error.__cause__ is not None:
            traceback.print_exc(file=sys.stderr)
        reason = str(error)
        result = {"status": "refused", "reason": reason}
    except Exception as error:
        traceback.print_exc(file=sys.stderr)
        if db is not None and not commit_attempted:
            db.rollback()
        reason = "storage_error" if isinstance(error, (OSError, sqlite3.Error)) else "internal_error"
        result = {"status": "unknown" if commit_attempted else "refused", "reason": reason}
    finally:
        if db is not None:
            db.close()
    result["approval_id"] = request.get("approval_id") if isinstance(request, dict) else None
    result["run_id"] = request.get("action", {}).get("run_id") if isinstance(request, dict) and isinstance(request.get("action", {}), dict) else None
    print(json.dumps(result, sort_keys=True), flush=True)


if __name__ == "__main__":
    main()
