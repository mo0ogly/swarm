#!/usr/bin/env python3
"""A managed control's deadline covers its command, not helper preparation.

Reproducer of BIBA T1.06 and T2.04 (12-14 December 2026): controls whose
command takes 0.1 s failed with "délai de 60s dépassé" because the deadline
was armed before the private `_validation_gate` helper opened the Root,
re-observed the 1.1 GB candidate and prepared I0 confinement. In this small
fixture that preparation already takes about 1.2 s (PR 273 evidence), so a
1-second control that sleeps 0.5 s is enough to show the defect.

Two controls with `timeout_seconds: 1` run in one native validation:
`fits` (sleeps 0.5 s) must pass; `overlong` (sleeps 5 s) must still be
stopped by its own deadline, well before its 5 s end. Before the fix both
fail. The separate preparation bound is then checked as an operator setting
(installation value 600 s, zero refused by the public preview). Its expiry is
then made deterministic: after the operator reopening, a one-second bound is
applied and the private helper is held with SIGSTOP before its exec, so the
validation must refuse with `task-validation-preparation-expired` and the
held helper must be killed and reaped. Workers, report and submission come from native public commands, as in
`rust_managed_controls_reopen.py`; only a legacy human/no-controls policy is
seeded in the isolated fixture. No live Root, paid model or global watchdog.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import sqlite3
from contextlib import closing
import signal
import tempfile
import threading
import time
from types import SimpleNamespace

import rust_agent_model_route as fixture
import rust_managed_auto_worker as managed
from rust_native_managed_candidate import invoke
from rust_memory_files import replace_fixture_source


def run(binary, producer, profile, output, projection_probe):
    """Attach two 1-second controls, validate once and judge each control.

    `binary` is the candidate under test; `producer` generates the workers.
    Every public result and refusal is kept in `output`. A failure leaves the
    fixture and evidence in place for diagnosis.
    """
    output.mkdir(mode=0o700)
    digests = {}
    for name, executable in (("candidate", binary), ("producer", producer), ("projection_probe", projection_probe)):
        with executable.open("rb") as stream:
            digests[name] = hashlib.file_digest(stream, "sha256").hexdigest()
    fixture.publish(output / "executable-digests.json", digests)
    fixture.fixture_root = lambda prefix: Path(tempfile.mkdtemp(prefix=prefix, dir=output))
    workers = output / "workers"
    seed = dict(
        id="existing-document", command=["python3", "-c",
            "from pathlib import Path; assert Path('tracked.txt').read_text().strip()"],
        criteria=[1], inputs=["tracked.txt"], justification="Read the original committed artifact",
    )
    managed.worker.subreaper_scope(
        lambda: managed.run(producer, profile, workers, controls=[seed]),
        lambda error: None, managed.parent_death.subreaper,
    )
    assert json.loads((workers / "result.json").read_bytes())["status"] == "PASS"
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
        return require(label, ["work", "show", work])["work"]

    def task_of(state):
        return next(t for t in state["tasks"] if t["id"] == "task")

    def contract(task):
        return hashlib.sha256(json.dumps(
            [task["title"], task["deliverable"], task["criteria"],
             task.get("depends"), task.get("plan_brief_hash", "")],
            ensure_ascii=False, separators=(",", ":"),
        ).encode()).hexdigest()

    assert task_of(show("original"))["status"] == "submitted"
    with closing(sqlite3.connect(root / ".swarm/state.db")) as db:
        seeded = json.loads(db.execute("SELECT body FROM works WHERE id=?", (work,)).fetchone()[0])
        policy = task_of(seeded)["validation_policy"]
        policy["mode"] = "human"
        policy.pop("controls", None)
    replace_fixture_source(
        SimpleNamespace(root=root, output=output, projection_probe=projection_probe),
        work, json.dumps(seeded, ensure_ascii=False).encode(),
    )
    fresh = show("seeded")
    if require("read-mission", ["mission", "show", work])["paused"]:
        require("resume-mission", ["mission", "resume", work],
                dict(schema_version=1, event_id="deadline-fixture-resume",
                     expected_revision=fresh["revision"], reason="Verify owned candidate controls"))
        fresh = show("after-resume-mission")
    if fresh["planning"].get("paused", False):
        require("resume-planning", ["planning", "resume", work],
                dict(schema_version=1, event_id="deadline-planning-resume",
                     expected_revision=fresh["revision"], reason="Verify owned candidate controls"))
        fresh = show("after-resume-planning")

    def sleeper(name, seconds, why):
        return dict(id=name, command=["python3", "-c", f"import time; time.sleep({seconds})"],
                    criteria=[1], inputs=["tracked.txt"], timeout_seconds=1, justification=why)

    controls = [
        sleeper("fits", 0.5, "Command shorter than its own one-second deadline"),
        sleeper("overlong", 5, "Command longer than its own one-second deadline"),
    ]
    require("attach-controls", ["task", "update", work], dict(
        schema_version=1, event_id="attach-deadline-controls", expected_revision=fresh["revision"],
        id="task", confirm_contract_revision=True, expected_contract=contract(task_of(fresh)),
        contract_revision_reason="Attach two one-second controls.",
        validation_policy=dict(mode="human", controls=controls)))
    attached = task_of(show("attached"))["validation_policy"]["controls"]
    assert [c["timeout_seconds"] for c in attached] == [1, 1], attached

    state = show("before-controls")
    request = dict(schema_version=1, event_id="deadline-controls",
                   expected_revision=state["revision"], task_id="task")
    prepared = require("candidate", ["task", "validation-candidate", work], request)
    assert not prepared["controls_started"] and not prepared["task_accepted"]
    before = set((root / ".swarm").glob("native-validation-public-*.json"))
    code, value = call("validate", ["task", "validate", work], request)
    assert code != 0 and "task-validation-controls-failed" in value["failure"]["causes"], value
    published = set((root / ".swarm").glob("native-validation-public-*.json")) - before
    assert len(published) == 1, published
    record = json.loads(published.pop().read_bytes())
    fixture.publish(output / "validation-public.json", record)
    results = {c["id"]: c for c in record["controls"]}
    fits, overlong = results["fits"], results["overlong"]
    assert fits["executed"] and fits["passed"] and fits["exit_code"] == 0, fits
    print(f"PASS managed-control-deadline-excludes-helper-preparation wall_ms={fits['wall_duration_ms']}",
          flush=True)
    assert overlong["executed"] and not overlong["passed"] and overlong["exit_code"] == -1, overlong
    assert overlong["summary"] == "délai de 1s dépassé", overlong
    assert overlong["wall_duration_ms"] < 5000, overlong
    assert [f["control_id"] for f in record["failures"]] == ["overlong"], record["failures"]
    print(f"PASS managed-control-deadline-still-stops-overlong-command wall_ms={overlong['wall_duration_ms']}",
          flush=True)

    # The preparation bound is an operator setting: installation value, typed
    # refusal of zero through the public preview, and no change on refusal.
    settings = require("settings-show", ["engine-settings", "show"])
    assert settings["schema_version"] == 56, settings["schema_version"]
    assert str(settings["values"]["validation_preparation_timeout_seconds"]) == "600", settings["values"]
    change = dict(schema_version=settings["schema_version"], event_id="preparation-timeout-zero",
                  expected_revision=settings["revision"], reason="Refuse a zero preparation bound",
                  values={**settings["values"], "validation_preparation_timeout_seconds": "0"},
                  preview_token="")
    code, refused = call("settings-preview-zero", ["engine-settings", "preview"], change)
    assert code != 0 and "settings-validation-preparation-timeout-invalid" in json.dumps(refused), refused
    assert require("settings-after-refusal", ["engine-settings", "show"]) == settings
    print("PASS managed-control-preparation-bound-is-a-validated-setting", flush=True)

    # Expiry: reopen the failed controls, set a one-second preparation bound
    # through the public preview/apply flow, then hold the helper with SIGSTOP
    # before its exec. Its preparation can only expire: typed refusal, no PASS,
    # and the stopped helper is killed and reaped with its group.
    blocked = show("before-reopen")
    require("reopen", ["task", "update", work], dict(
        schema_version=1, event_id="reopen-for-preparation-expiry", expected_revision=blocked["revision"],
        id="task", status="submitted", confirm_contract_revision=True,
        expected_contract=contract(task_of(blocked)),
        contract_revision_reason="Reopen controls to exercise the preparation bound."))
    bounded = dict(change, event_id="preparation-timeout-one",
                   reason="One-second preparation bound for the expiry case",
                   values={**settings["values"], "validation_preparation_timeout_seconds": "1"})
    preview = require("settings-preview-one", ["engine-settings", "preview"], bounded)
    bounded["preview_token"] = preview["preview_token"]
    require("settings-apply-one", ["engine-settings", "apply"], bounded)
    applied = require("settings-show-one", ["engine-settings", "show"])
    assert str(applied["values"]["validation_preparation_timeout_seconds"]) == "1", applied["values"]

    held = []
    done = threading.Event()

    def hold_helper():
        """SIGSTOP the first private gate helper of this fixture Root."""
        marker = str(root).encode()
        while not done.is_set() and not held:
            for entry in Path("/proc").iterdir():
                if not entry.name.isdigit():
                    continue
                try:
                    argv = (entry / "cmdline").read_bytes().split(b"\0")
                except OSError:
                    continue
                if b"_validation_gate" in argv and marker in argv:
                    try:
                        os.kill(int(entry.name), signal.SIGSTOP)
                    except ProcessLookupError:
                        continue
                    held.append(int(entry.name))
                    return
            time.sleep(0.005)

    state = show("before-expiry")
    request = dict(schema_version=1, event_id="deadline-expiry", expected_revision=state["revision"],
                   task_id="task")
    require("candidate-expiry", ["task", "validation-candidate", work], request)
    watcher = threading.Thread(target=hold_helper, daemon=True)
    watcher.start()
    code, value = call("validate-expiry", ["task", "validate", work], request)
    done.set()
    watcher.join()
    assert held, "no private gate helper observed"
    assert code != 0 and "task-validation-preparation-expired" in json.dumps(value), value
    assert not Path(f"/proc/{held[0]}").exists(), held
    expired = task_of(show("after-expiry"))
    assert expired["status"] == "blocked" and expired["blocker"] == "controls-failed-or-incomplete", expired
    print("PASS managed-control-preparation-expiry-refuses-and-kills-helper", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for argument in ("binary", "producer", "profile", "output", "projection_probe"):
        parser.add_argument("--" + argument.replace("_", "-"), type=Path, required=True)
    args = parser.parse_args()
    run(*(getattr(args, name).resolve() for name in
          ("binary", "producer", "profile", "output", "projection_probe")))
