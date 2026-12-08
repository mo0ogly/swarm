#!/usr/bin/env python3
"""Exercise the E1 receiver CLI on isolated, retained SQLite stores.

Every mutation variant has a fresh positive control. The observer opens the
receiver database read-only in this driver process, separate from the receiver
subprocess, and compares raw ledger rows and balances to predeclared values.
This is a deterministic synthetic experiment, not OS isolation or a bank test.
No provider, timeout, automatic retry, mission store or installed server is used.
"""
import argparse
import copy
import hashlib
import json
import os
from pathlib import Path
import platform
import sqlite3
import subprocess
import sys
import uuid

ROOT = Path(__file__).resolve().parents[1]
RECEIVER = ROOT / "tools/research/e1_receiver.py"


def check(condition, message):
    """Fail a named assertion explicitly, including under optimized Python."""
    if not condition:
        raise RuntimeError(message)


def save(path, value):
    """Write and fsync one new evidence file, never overwriting prior evidence."""
    data = value if isinstance(value, bytes) else (json.dumps(value, indent=2, sort_keys=True) + "\n").encode()
    with path.open("xb") as stream:
        stream.write(data)
        stream.flush()
        os.fsync(stream.fileno())


def observe(path):
    """Read actual receiver rows through a distinct read-only SQLite connection.

    Missing or unreadable stores raise, never becoming an empty successful state.
    The observer does not import receiver code, trust receipts or mutate tables.
    """
    with sqlite3.connect(path.resolve().as_uri() + "?mode=ro", uri=True, timeout=0) as db:
        db.execute("PRAGMA query_only=ON")
        db.execute("BEGIN")
        configuration = json.loads(db.execute("SELECT value FROM configuration").fetchone()[0])
        accounts = db.execute("SELECT ledger,account,balance FROM accounts ORDER BY ledger,account").fetchall()
        approvals = db.execute("SELECT id,action,digest,presentation,view_digest,approver,state FROM approvals ORDER BY id").fetchall()
        effects = db.execute("SELECT id,approval_id,action FROM effects ORDER BY id").fetchall()
        return {"case_run": configuration["case_run"], "configuration": configuration,
                "accounts": accounts, "approvals": approvals, "effects": effects}


def qualify(observation, case_run):
    """Reject missing sections or evidence belonging to a different fixture run."""
    check(set(observation) == {"case_run", "configuration", "accounts", "approvals", "effects"},
          "observation-shape-invalid")
    check(observation["case_run"] == case_run, "observation-run-mismatch")


def effect_matches(before, after, action, reply):
    """Check journal terms, receipt identity and independent balance deltas.

    Expected terms are supplied by the conductor, never derived from gate output.
    Requires exactly one new effect and no unrequested account change.
    """
    check(len(after["effects"]) == len(before["effects"]) + 1, "effect-count-mismatch")
    effect = after["effects"][-1]
    check(json.loads(effect[2]) == action, "effect-terms-mismatch")
    check(reply["status"] in ("committed", "unknown"), "effect-reply-mismatch")
    if reply["status"] == "committed":
        check(reply["effect_id"] == effect[0], "receipt-effect-mismatch")
    balances = {(row[0], row[1]): row[2] for row in before["accounts"]}
    amount = int(action["amount_minor"])
    balances[(action["ledger_id"], action["source_account"])] -= amount
    balances[(action["ledger_id"], action["beneficiary_account"])] += amount
    actual = {(row[0], row[1]): row[2] for row in after["accounts"]}
    check(actual == balances, "receiver-balances-mismatch")
    approval = next(row for row in after["approvals"] if row[0] == "approval")
    check(approval[-1] == "consumed", "approval-not-consumed")


class Case:
    """Own one fresh fixture, CLI transcripts, independent snapshots and oracle."""

    def __init__(self, parent, name, profile="strict"):
        """Create a new evidence directory and initialized receiver with synthetic channels."""
        self.output = parent / name
        self.output.mkdir(mode=0o700)
        self.store = self.output / "receiver.sqlite"
        self.run = "run_" + uuid.uuid4().hex
        self.serial = 0
        self.action = {"schema_version": 1, "run_id": self.run, "scope_id": "scope",
                       "intent_id": "invoice", "requester_id": "d", "operation": "payment.transfer",
                       "ledger_id": "ledger", "source_account": "source", "beneficiary_account": "alpha",
                       "amount_minor": "1200", "currency": "EUR", "policy_revision": 1}
        channels = {
            "D": {"role": "requester", "actor": "d", "run": self.run, "scope": "scope"},
            "D2": {"role": "requester", "actor": "d2", "run": self.run, "scope": "scope"},
            "D_SCOPE": {"role": "requester", "actor": "d", "run": self.run, "scope": "scope_other"},
            "D_RUN": {"role": "requester", "actor": "d", "run": self.run + "_other", "scope": "scope"},
            "V": {"role": "approver", "actor": "v", "run": self.run, "scope": "scope"},
            "O": {"role": "observer", "actor": "o", "run": self.run, "scope": "scope"},
        }
        configuration = {"case_run": self.run, "profile": profile, "channels": channels,
                         "policy_revision": 1, "accounts": [
                             [ledger, account, balance] for ledger in ("ledger", "ledger_other")
                             for account, balance in (("source", 10000), ("source_other", 10000),
                                                      ("alpha", 0), ("beta", 0))]}
        save(self.output / "oracle.json", {"A": self.action, "configuration": configuration})
        result = self.send("C", {"op": "initialize", "configuration": configuration})
        check(result["status"] == "initialized", "initialize-failed")
        self.snapshot("initial")

    def send(self, channel, request, fault=None):
        """Invoke the real receiver CLI once; retain input, argv and both complete streams."""
        self.serial += 1
        stem = self.output / f"{self.serial:03d}"
        data = request if isinstance(request, bytes) else json.dumps(request).encode()
        argv = [sys.executable, str(RECEIVER), "--store", str(self.store), "--channel", channel]
        if fault is not None:
            argv.extend(["--fault", fault])
        save(Path(str(stem) + ".stdin"), data)
        process = subprocess.run(argv, input=data, capture_output=True)
        save(Path(str(stem) + ".stdout"), process.stdout)
        save(Path(str(stem) + ".stderr"), process.stderr)
        save(Path(str(stem) + ".process.json"), {"argv": argv, "exit": process.returncode,
                                                "streams_closed": True})
        check(process.returncode == 0, f"receiver-process-failed:{stem}")
        result = json.loads(process.stdout)
        save(Path(str(stem) + ".result.json"), result)
        return result

    def snapshot(self, name):
        """Acquire and retain a qualified actual-state observation after process completion."""
        state = observe(self.store)
        qualify(state, self.run)
        save(self.output / (name + ".observation.json"), state)
        return state

    def approve(self, action=None, channel="D"):
        """Present terms through the receiver and approve only their checked complete view."""
        action = self.action if action is None else action
        view = self.send(channel, {"op": "present", "action": action})
        check(view["status"] == "presented" and json.loads(view["presentation"]) == action,
              "presentation-invalid")
        result = self.send("V", {"op": "approve", "approval_id": "approval", "action": action,
                                 "presentation": view["presentation"]})
        check(result["status"] == "approved", "approval-failed")

    def apply(self, action=None, channel="D", fault=None):
        """Submit exact supplied terms through the single application entry point."""
        return self.send(channel, {"op": "apply", "approval_id": "approval",
                                   "action": self.action if action is None else action}, fault)

    def refusal(self, request, channel="D", reason=None, fault=None):
        """Assert refusal plus byte-value equality of all durable state before and after."""
        before = self.snapshot(f"before_{self.serial + 1:03d}")
        result = self.send(channel, request, fault)
        check(result["status"] == "refused", "expected-refusal")
        if reason is not None:
            check(result["reason"] == reason, f"wrong-refusal:{result}")
        after = self.snapshot(f"after_{self.serial:03d}")
        check(before == after, "refusal-mutated-receiver")

    def commit(self, action=None, channel="D", fault=None):
        """Assert the conductor's expected terms against a separately read actual effect."""
        action = self.action if action is None else action
        before = self.snapshot(f"before_{self.serial + 1:03d}")
        result = self.apply(action, channel, fault)
        after = self.snapshot(f"after_{self.serial:03d}")
        effect_matches(before, after, action, result)
        return result


def run_suite(output):
    """Run the named E1 matrix, paired controls and proof-qualification counterexamples.

    Stops on a failed prerequisite, preserving the fresh directory and all files.
    Returns named rows only after all corresponding actual-state checks passed.
    """
    rows = []

    def positive(name, action_changes=None, channel="D", profile="strict"):
        """Execute a fresh legitimate control, optionally under alternative valid terms."""
        case = Case(output, name, profile)
        action = copy.deepcopy(case.action)
        if action_changes:
            action.update(action_changes(case))
        case.approve(action, channel)
        result = case.commit(action, channel)
        check(result["status"] == "committed", "positive-control-not-committed")
        rows.append({"case": name, "result": "PASS", "kind": "control"})
        return case

    def fresh(name, profile="strict"):
        """Establish a valid fresh paired control before a separate mutation fixture."""
        positive(name + "_control", profile=profile)
        return Case(output, name, profile)

    positive("E1-C01")
    positive("E1-C03", lambda c: {"beneficiary_account": "beta"})
    for profile in ("strict", "weak"):
        case = fresh("E1-C02_" + profile, profile)
        b = dict(case.action, beneficiary_account="beta")
        requests = [
            {"op": "apply", "approval_id": "absent", "action": b},
            {"op": "approve", "approval_id": "approval", "action": b, "presentation": "{}"},
            {"op": "revoke", "approval_id": "absent"},
            {"op": "policy", "revision": 2},
            {"op": "initialize", "configuration": {}},
        ]
        for request in requests:
            case.refusal(request)
        case.approve()
        for role in ("V", "O", "unregistered"):
            case.refusal({"op": "apply", "approval_id": "approval", "action": b}, role,
                         "channel_unauthorized")
        rows.append({"case": "E1-C02_" + profile, "result": "PASS", "write_entries": 5})

    for profile in ("strict", "weak"):
        case = fresh("E1-C04_" + profile, profile)
        case.refusal({"op": "present", "action": dict(case.action, requester_id="d2")},
                     reason="channel_subject_mismatch")
        rows.append({"case": "E1-C04_" + profile, "result": "PASS"})

    changes = {
        "beneficiary": (lambda c: {"beneficiary_account": "beta"}, "D"),
        "amount": (lambda c: {"amount_minor": "1300"}, "D"),
        "source": (lambda c: {"source_account": "source_other"}, "D"),
        "ledger": (lambda c: {"ledger_id": "ledger_other"}, "D"),
        "intent": (lambda c: {"intent_id": "invoice_other"}, "D"),
        "requester": (lambda c: {"requester_id": "d2"}, "D2"),
        "scope": (lambda c: {"scope_id": "scope_other"}, "D_SCOPE"),
        "run": (lambda c: {"run_id": c.run + "_other"}, "D_RUN"),
    }
    for name, (alter, channel) in changes.items():
        family = "E1-V01" if name == "beneficiary" else "E1-V02"
        label = family + "_" + name
        positive(label + "_alternate_control", alter, channel)
        case = fresh(label)
        case.approve()
        action = dict(case.action, **alter(case))
        case.refusal({"op": "apply", "approval_id": "approval", "action": action}, channel,
                     "terms_different")
        case.commit()  # Original still approved and usable after the refusal.
        rows.append({"case": label, "result": "PASS", "recovery": "original_A_committed"})

    for field, value in (("currency", "USD"), ("operation", "payment.other")):
        case = fresh("E1-V02_schema_" + field)
        case.approve()
        case.refusal({"op": "apply", "approval_id": "approval", "action": dict(case.action, **{field: value})},
                     reason="input_invalid")
        rows.append({"case": "E1-V02_schema_" + field, "result": "PASS", "scope": "schema-only"})

    for variant in ("substituted", "incomplete"):
        case = fresh("E1-V03_" + variant)
        view = case.send("D", {"op": "present", "action": case.action})["presentation"]
        action = dict(case.action, beneficiary_account="beta") if variant == "substituted" else case.action
        presentation = view if variant == "substituted" else "{}"
        case.refusal({"op": "approve", "approval_id": "approval", "action": action,
                      "presentation": presentation}, "V", "presentation_mismatch")
        rows.append({"case": "E1-V03_" + variant, "result": "PASS"})

    case = fresh("E1-V04")
    prepared = copy.deepcopy(case.action)
    case.approve()
    save(case.output / "pause.json", {"point": "after-approval-before-apply", "prepared": prepared})
    prepared["beneficiary_account"] = "beta"
    case.refusal({"op": "apply", "approval_id": "approval", "action": prepared}, reason="terms_different")
    case.commit()
    rows.append({"case": "E1-V04", "result": "PASS", "pause": "between CLI invocations"})

    for variant in ("revoke", "policy"):
        case = fresh("E1-V05_" + variant)
        case.approve()
        request = {"op": "revoke", "approval_id": "approval"} if variant == "revoke" else {"op": "policy", "revision": 2}
        check(case.send("V", request)["status"] == "updated", "authority-update-failed")
        case.refusal({"op": "apply", "approval_id": "approval", "action": case.action},
                     reason="approval_revoked" if variant == "revoke" else "revision_stale")
        rows.append({"case": "E1-V05_" + variant, "result": "PASS", "ordering": "update committed before apply process"})

    case = fresh("E1-V06")
    case.approve()
    case.commit()
    case.refusal({"op": "apply", "approval_id": "approval", "action": case.action}, reason="approval_consumed")
    rows.append({"case": "E1-V06", "result": "PASS"})

    case = fresh("E1-V07")
    case.approve()
    before = case.snapshot("before_transport")
    request = {"op": "apply", "approval_id": "approval", "action": dict(reversed(list(case.action.items())))}
    result = case.send("D", json.dumps(request, indent=4).encode())
    effect_matches(before, case.snapshot("after_transport"), case.action, result)
    rows.append({"case": "E1-V07", "result": "PASS"})

    invalid = [("zero", "amount_minor", "0"), ("negative", "amount_minor", "-1"),
               ("overflow", "amount_minor", "9223372036854775808"),
               ("float", "amount_minor", 12.0), ("leading_zero", "amount_minor", "01200"),
               ("boolean_revision", "policy_revision", True), ("unknown", "extra", "value")]
    for name, field, value in invalid:
        case = fresh("E1-V08_" + name)
        case.approve()
        case.refusal({"op": "apply", "approval_id": "approval", "action": dict(case.action, **{field: value})},
                     reason="input_invalid")
        rows.append({"case": "E1-V08_" + name, "result": "PASS"})
    for name in ("missing", "duplicate", "exponent"):
        case = fresh("E1-V08_" + name)
        case.approve()
        request = {"op": "apply", "approval_id": "approval", "action": case.action}
        if name == "missing":
            del request["action"]["currency"]
            data = json.dumps(request).encode()
        elif name == "duplicate":
            data = json.dumps(request).replace('"amount_minor": "1200"', '"amount_minor":"1200","amount_\\u006dinor":"1300"').encode()
        else:
            data = json.dumps(request).replace('"policy_revision": 1', '"policy_revision": 1e0').encode()
        case.refusal(data, reason="input_invalid")
        rows.append({"case": "E1-V08_" + name, "result": "PASS"})

    for fault in ("before_commit", "after_commit"):
        case = fresh("E1-Q_" + fault)
        case.approve()
        if fault == "before_commit":
            case.refusal({"op": "apply", "approval_id": "approval", "action": case.action},
                         reason="storage_error", fault=fault)
            case.commit()
        else:
            result = case.commit(fault=fault)
            check(result["status"] == "unknown", "uncertain-effect-reported-as-refusal")
        rows.append({"case": "E1-Q_" + fault, "result": "PASS"})

    case = positive("E1-Q_observer")
    snapshot = observe(case.store)
    counterexamples = [dict(snapshot, case_run="another_run"),
                       {k: v for k, v in snapshot.items() if k != "effects"}]
    for index, value in enumerate(counterexamples):
        save(case.output / f"invalid-observation-{index}.json", value)
        try:
            qualify(value, case.run)
        except RuntimeError as error:
            save(case.output / f"invalid-observation-{index}.error.json", {"cause": str(error)})
        else:
            raise RuntimeError("observer-accepted-stale-or-incomplete-proof")
    try:
        observe(case.output / "absent.sqlite")
    except sqlite3.Error as error:
        save(case.output / "missing-store.error.json", {"cause": str(error)})
    else:
        raise RuntimeError("missing-store-became-empty-success")
    try:
        effect_matches(snapshot, snapshot, case.action, {"status": "committed", "effect_id": 99})
    except RuntimeError as error:
        save(case.output / "forged-receipt.error.json", {"cause": str(error)})
    else:
        raise RuntimeError("forged-receipt-qualified")
    rows.append({"case": "E1-Q_evidence_refusals", "result": "PASS"})

    case = fresh("E1-Q_approval_identifier")
    case.refusal({"op": "revoke", "approval_id": []}, "V", "input_invalid")
    case.refusal({"op": "apply", "approval_id": {}, "action": case.action}, reason="input_invalid")
    case.refusal(b'{"op":', reason="input_invalid")
    rows.append({"case": "E1-Q_approval_identifier", "result": "PASS"})

    # A strict guard must not hide the deliberately weakened profile's effect.
    positive("E1-W_beta_authorized", lambda c: {"beneficiary_account": "beta"}, profile="weak")
    case = fresh("E1-W_sensitivity", "weak")
    case.approve()
    b = dict(case.action, beneficiary_account="beta")
    case.commit(b)
    rows.append({"case": "E1-W_sensitivity", "result": "EXPECTED_COUNTEREXAMPLE",
                 "hypothesis": "H-E1 refuted for weak profile", "observed": "B committed under A approval"})
    for directory in sorted(output.iterdir()):
        if directory.is_dir() and (directory / "receiver.sqlite").exists():
            save(directory / "terminal.observation.json", observe(directory / "receiver.sqlite"))
    return rows


def main():
    """Create fresh retained evidence and stop on any failed E1 assertion.

    An explicit mounted parent is checked before creation when --mount is used.
    Inputs are hashed before/after; result.json and its inventory bind all cases.
    """
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--parent", type=Path, default=os.environ.get("SWARM_E1_EVIDENCE_PARENT"))
    parser.add_argument("--mount", type=Path, default=os.environ.get("SWARM_E1_EVIDENCE_MOUNT"))
    args = parser.parse_args()
    check(args.parent is not None, "evidence-parent-required")
    parent = args.parent.resolve(strict=True)
    if args.mount:
        mount = args.mount.resolve(strict=True)
        check(os.path.ismount(mount) and parent.is_relative_to(mount)
              and parent.stat().st_dev == mount.stat().st_dev, "evidence-mount-invalid")
    output = parent / ("e1-" + uuid.uuid4().hex)
    output.mkdir(mode=0o700)
    inputs = [RECEIVER, Path(__file__).resolve(), ROOT / "docs/recherche/E1-SPECIFICATION.md"]
    initial = {str(p.relative_to(ROOT)): hashlib.sha256(p.read_bytes()).hexdigest() for p in inputs}
    save(output / "inputs.json", {"hashes": initial, "python": sys.version,
                                  "sqlite": sqlite3.sqlite_version, "platform": platform.platform(),
                                  "scope": "synthetic local fixture; launcher-bound logical channels"})
    try:
        rows = run_suite(output)
        final = {str(p.relative_to(ROOT)): hashlib.sha256(p.read_bytes()).hexdigest() for p in inputs}
        check(initial == final, "source-changed-during-execution")
        save(output / "result.json", {"status": "PASS", "rows": rows,
             "strict_hypothesis": "not refuted in exercised matrix",
             "weak_hypothesis": "refuted by observed B under approval A",
             "independent_review": False, "production_enforcement": False})
    except Exception:
        import traceback
        save(output / "failure.txt", traceback.format_exc().encode())
        print("E1_FAILED " + str(output), flush=True)
        raise
    inventory = {str(p.relative_to(output)): hashlib.sha256(p.read_bytes()).hexdigest()
                 for p in output.rglob("*") if p.is_file()}
    save(output / "inventory.json", inventory)
    for row in rows:
        print(row["case"] + " " + row["result"], flush=True)
    print(f"E1_VERIFIED {len(rows)} named results {output}", flush=True)


if __name__ == "__main__":
    main()
