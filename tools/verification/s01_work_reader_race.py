"""SWARM2 read-only disclosure race. Use a fresh isolated fixture, stop both owned CLIs
after rendering and before the release reservation. Revoke and rebind via public Trust;
assert no payload escaped. No live state or test-only compiler features."""

import hashlib, json, os, sys, subprocess, shlex
from pathlib import Path
from delivery_storage import admitted_evidence
import runtime510_managed_nominal as n

if not __debug__ or len(sys.argv) != 3:
    raise SystemExit(
        "use python3 -B s01_work_reader_race.py FRESH_OUTPUT PROFILE_RESULT_JSON"
    )
mount, base = admitted_evidence(Path(__file__).resolve().parents[2], writable=True)
output = Path(sys.argv[1]).resolve()
assert (
    output.parent.is_relative_to(base.resolve())
    and output.parent.stat().st_dev == mount.stat().st_dev
)
assert Path(os.environ["TMPDIR"]).stat().st_dev == mount.stat().st_dev
profile = json.loads(Path(sys.argv[2]).read_bytes())
binary = Path(profile["binary"]).resolve(strict=True)
assert (
    profile["status"] == "VERIFIED_DEFAULT_NATIVE_PROFILE"
    and profile["no_fixture_feature"]
)
assert hashlib.sha256(binary.read_bytes()).hexdigest() == profile["sha256"]
assert not any(c in str(output) + str(binary) for c in "\r\n")
output.mkdir(mode=0o700)
f = n.fixture.Fixture(binary, output, "race")
n.configure_security(f)


def change(op, body):
    """Apply a test control through public CLI with a scoped synthetic admin token."""
    f.environment["SWARM_TRUST_TOKEN"] = n.ADMIN
    try:
        return f.ok(["trust", op], body)
    finally:
        f.environment.pop("SWARM_TRUST_TOKEN", None)


change("blp-object-attribute", n.work_attribute(f.root, f.work, 1))
env = dict(f.environment, LC_ALL="C", SWARM_TRUST_TOKEN=n.READER)
children = []
try:
    for args in [["work", "show"], ["task", "review-status"]]:
        name = args[1]
        cli = [str(binary), *args, f.work, "--root", str(f.root), "--json"]
        before = subprocess.run(
            cli, env=env, capture_output=True, stdin=subprocess.DEVNULL
        )
        assert before.returncode == 0 and f.work in before.stdout.decode()
        (output / (name + ".positive")).write_bytes(before.stdout)
        log = (output / (name + ".gdb")).open("x")
        stdout = output / (name + ".stdout")
        stderr = output / (name + ".stderr")
        cmd = [
            "gdb",
            "-nx",
            "-q",
            "-ex",
            "set pagination off",
            "-ex",
            "set confirm off",
            "-ex",
            "rbreak reserve_work_reader",
            "-ex",
            f"run {shlex.join(cli[1:])} >{shlex.quote(str(stdout))} 2>{shlex.quote(str(stderr))}",
            "-ex",
            "echo STOP_HERE\\n",
            "--args",
            *cli,
        ]
        (output / (name + ".argv")).write_text(json.dumps(cmd))
        proc = subprocess.Popen(
            cmd,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
            env=env,
        )
        children.append((proc, log, name))
        hit = False
        for line in proc.stdout:
            log.write(line)
            log.flush()
            if "Breakpoint 1," in line:
                hit = True
            if "STOP_HERE" in line:
                break
        assert hit and stdout.read_bytes() == b"", name
        print("held", name, flush=True)
    data = change("blp-show", {})
    policy = data["record"]["history"][-1]["policy"]
    policy["clearances"]["fixture-reader"] = dict(level="public", compartments=[])
    change(
        "blp-policy-apply",
        dict(
            schema_version=1,
            event_id="late-withdraw",
            expected_revision=1,
            expected_trust_revision=1,
            reason="Between projection and disclosure",
            policy=policy,
        ),
    )
    change("blp-object-attribute", n.work_attribute(f.root, f.work, 2))
    for proc, log, name in children:
        result = proc.communicate("continue\nquit\n")[0]
        log.write(result)
        log.close()
        assert (
            "exited with code 02" in result
            and (output / (name + ".stdout")).read_bytes() == b""
        ), name
        error = json.loads((output / (name + ".stderr")).read_bytes())
        assert "work-reader-access-denied" in error["failure"][
            "causes"
        ] and f.work not in str(error)
        print("PASS late withdrawal", name)
finally:
    for proc, log, name in children:
        if proc.poll() is None:
            proc.communicate("quit\n")
        if not log.closed:
            log.close()
