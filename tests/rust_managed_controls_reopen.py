#!/usr/bin/env python3
"""Reopen failed managed controls on a completed submission, on Linux.

Reproducer of BIBA T1.06 (12 December 2026): a managed worker task whose
attempt completed and whose report stands is blocked with
`controls-failed-or-incomplete` after its controls failed. No supported
operation could run its controls again. The operator reopening
(`task update` with `status: "submitted"`, confirmed, fresh contract digest
and reason) returns it to `submitted` without touching attempts, report or
policy, so a new candidate and a new controls run are possible.

Generate the worker, report and submission through native public commands, as
`rust_managed_human_controls.py` does. Seed only a legacy human/no-controls
policy in that isolated fixture after the owned processes exit, then attach a
control that always fails. The managed Git/result/submission proofs stay real.
The fixture refuses to use a live Root. No paid model or global watchdog.
"""
import argparse
from contextlib import closing
import hashlib
import json
import os
from pathlib import Path
import sqlite3
import tempfile
from types import SimpleNamespace

import rust_agent_model_route as fixture
import rust_managed_auto_worker as managed
from rust_native_managed_candidate import invoke
from rust_memory_files import replace_fixture_source


def run(binary, producer, profile, output, projection_probe, workers_evidence=None):
    """Drive failure, refusals, reopening and a second controls run.

    `binary` is the candidate under test; `producer` generated the retained
    workers (it may be the same executable). Every public result and refusal
    is kept in `output` by the shared invocation helper. Assertions name the
    observable outcome; a failure leaves the fixture and evidence in place.
    """
    output.mkdir(mode=0o700)
    digests = {}
    for name, executable in (("candidate", binary), ("producer", producer), ("projection_probe", projection_probe)):
        with executable.open("rb") as stream:
            digests[name] = hashlib.file_digest(stream, "sha256").hexdigest()
    fixture.publish(output / "executable-digests.json", digests)
    fixture.fixture_root = lambda prefix: Path(tempfile.mkdtemp(prefix=prefix, dir=output))
    workers = workers_evidence or (output / "workers")
    failing = dict(
        id="always-fails", command=["python3", "-c", "raise SystemExit(3)"],
        criteria=[1], inputs=["tracked.txt"], justification="Deterministic failing control for the reopening fixture",
    )
    if workers_evidence is None:
        seed = dict(
            id="existing-document", command=["python3", "-c",
                "from pathlib import Path; assert Path('tracked.txt').read_text().strip()"],
            criteria=[1], inputs=["tracked.txt"], justification="Read the original committed artifact",
        )
        managed.worker.subreaper_scope(
            lambda: managed.run(producer, profile, workers, controls=[seed]),
            lambda error: None, managed.parent_death.subreaper,
        )
    retained = json.loads((workers / "result.json").read_bytes())
    assert retained["status"] == "PASS"
    birth = json.loads((workers / "fixture.json").read_bytes())
    root = Path(birth["root"]).resolve()
    work = birth["work"]
    assert root.name.startswith("swarm-model83-")
    env = dict(os.environ, CODEX_HOME=str(root / "codex-home"))

    def call(label, operation, request=None):
        """Use a fresh original record for every actual public CLI operation."""
        return invoke(binary, root, output, label, operation, request, environment=env)

    def require(label, operation, request=None):
        """Return the public result only after command success."""
        code, value = call(label, operation, request)
        assert code == 0, (label, value)
        return value

    def show(label):
        """Read the actual Work from the candidate executable."""
        return require(label, ["work", "show", work])["work"]

    def task_of(state):
        return next(t for t in state["tasks"] if t["id"] == "task")

    def contract(task):
        return hashlib.sha256(json.dumps(
            [task["title"], task["deliverable"], task["criteria"],
             task.get("depends"), task.get("plan_brief_hash", "")],
            ensure_ascii=False, separators=(",", ":"),
        ).encode()).hexdigest()

    def jobs():
        with closing(sqlite3.connect(f"file:{root / '.swarm/state.db'}?mode=ro", uri=True)) as db:
            return db.execute(
                "SELECT count(*) FROM native_validation_jobs WHERE work_id=? AND task_id='task'", (work,),
            ).fetchone()[0]

    original = show("original")
    assert task_of(original)["status"] == "submitted"
    with closing(sqlite3.connect(root / ".swarm/state.db")) as db:
        body = db.execute("SELECT body FROM works WHERE id=?", (work,)).fetchone()[0]
        seeded = json.loads(body)
        policy = task_of(seeded)["validation_policy"]
        policy["mode"] = "human"
        policy.pop("controls", None)
    replace_fixture_source(
        SimpleNamespace(root=root, output=output, projection_probe=projection_probe),
        work, json.dumps(seeded, ensure_ascii=False).encode(),
    )
    fresh = show("seeded")
    mission = require("read-mission", ["mission", "show", work])
    if mission["paused"]:
        require("resume-mission", ["mission", "resume", work],
                dict(schema_version=1, event_id="reopen-fixture-resume",
                     expected_revision=fresh["revision"], reason="Verify owned candidate controls"))
        fresh = show("after-resume-mission")
    if fresh["planning"].get("paused", False):
        require("resume-planning", ["planning", "resume", work],
                dict(schema_version=1, event_id="reopen-planning-resume",
                     expected_revision=fresh["revision"], reason="Verify owned candidate controls"))
        fresh = show("after-resume-planning")
    task = task_of(fresh)
    assert not task.get("memory_selections")
    digest = contract(task)
    require("attach-failing-control", ["task", "update", work], dict(
        schema_version=1, event_id="attach-failing-control", expected_revision=fresh["revision"], id="task",
        confirm_contract_revision=True, expected_contract=digest,
        contract_revision_reason="Attach a deterministic failing control.",
        validation_policy=dict(mode="human", controls=[failing])))

    def run_controls(label):
        state = show(f"before-{label}")
        request = dict(schema_version=1, event_id=f"controls-{label}",
                       expected_revision=state["revision"], task_id="task")
        prepared = require(f"candidate-{label}", ["task", "validation-candidate", work], request)
        assert not prepared["controls_started"] and not prepared["task_accepted"]
        code, value = call(f"validate-{label}", ["task", "validate", work], request)
        assert code != 0 and "task-validation-controls-failed" in value["failure"]["causes"], value
        return show(f"after-{label}")

    failed = run_controls("first")
    blocked = task_of(failed)
    assert blocked["status"] == "blocked" and blocked["blocker"] == "controls-failed-or-incomplete"
    assert blocked["automatic_validation"] and blocked["attempts"][-1]["status"] == "completed"
    assert jobs() == 1
    print("PASS managed-controls-failure-blocks-completed-submission", flush=True)

    operation = ["task", "update", work]
    reopen = dict(schema_version=1, event_id="reopen-controls", expected_revision=failed["revision"],
                  id="task", status="submitted", confirm_contract_revision=True,
                  expected_contract=contract(blocked),
                  contract_revision_reason="Reopen controls: the failure came from the control, not the report.")
    for label, change, cause in (
        ("stale-contract", {"expected_contract": "0" * 64}, "contract-digest-stale"),
        ("short-reason", {"contract_revision_reason": "too short"}, "contract-reason-invalid"),
    ):
        code, value = call(label, operation, {**reopen, **change})
        assert code != 0 and cause in value["failure"]["causes"], (label, value)
        assert show(f"same-after-{label}") == failed
    code, value = call("unconfirmed", operation, {**reopen, "confirm_contract_revision": False})
    assert code != 0, value
    assert show("same-after-unconfirmed") == failed
    print("PASS managed-controls-reopen-refusals-change-nothing", flush=True)

    reopened = require("reopen", operation, reopen)["work"]
    assert reopened["revision"] == failed["revision"] + 1
    after = task_of(reopened)
    assert after["status"] == "submitted" and not after.get("blocker")
    assert not after.get("automatic_validation")
    for field in ("attempts", "validation_policy", "title", "deliverable", "criteria", "next"):
        assert after.get(field) == blocked.get(field), field
    assert not after.get("evidence_stale_reason")
    restart = after["restarts"][-1]
    assert restart["event_id"] == "reopen-controls" and restart["reason"] == reopen["contract_revision_reason"]
    assert restart["actor"] and restart["at"] and restart["previous_blocker"] == "controls-failed-or-incomplete"
    assert restart["previous_attempt"] == blocked["attempts"][-1]["id"]
    assert require("reopen-replay", operation, reopen)["work"] == reopened
    code, value = call("reopen-again", operation, {**reopen, "event_id": "reopen-again",
                                                   "expected_revision": reopened["revision"]})
    assert code != 0 and "managed-controls-reopen-state-invalid" in value["failure"]["causes"], value
    assert show("same-after-reopen-again") == reopened
    print("PASS managed-controls-reopen-returns-to-submitted", flush=True)

    again = run_controls("second")
    assert task_of(again)["status"] == "blocked" and jobs() == 2
    assert task_of(again)["attempts"] == blocked["attempts"]
    print("PASS managed-controls-run-again-after-reopen", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for argument in ("binary", "producer", "profile", "output", "projection_probe"):
        parser.add_argument("--" + argument.replace("_", "-"), type=Path, required=True)
    parser.add_argument("--workers-evidence", type=Path)
    args = parser.parse_args()
    run(*(getattr(args, name).resolve() for name in
          ("binary", "producer", "profile", "output", "projection_probe")),
        workers_evidence=args.workers_evidence.resolve() if args.workers_evidence else None)
