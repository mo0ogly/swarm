"""Exercise the two read-only views by default, or resume on a separate fresh Work.
Use resume-file for withdrawal just before atomic publication, resume-output for
withdrawal after publication but before stdout. Require a positive witness and
an unchanged file across refusal. No live state or test-only compiler features."""

from contextlib import ExitStack
import hashlib, json, os, sys, subprocess, shlex
from pathlib import Path
from delivery_storage import admitted_evidence
import runtime510_managed_nominal as n

mode = sys.argv[3] if len(sys.argv) == 4 else "views"
if not __debug__ or len(sys.argv) not in (3, 4) or mode not in ("views", "resume-file", "resume-output"):
    raise SystemExit(
        "use python3 -B s01_work_reader_race.py FRESH_OUTPUT PROFILE_RESULT_JSON [resume-file|resume-output]"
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
held = ExitStack()
try:
    commands = [["work", "show"], ["task", "review-status"]] if mode == "views" else [["resume"]]
    for args in commands:
        name = args[-1]
        cli = [str(binary), *args, f.work, "--root", str(f.root), "--json"]
        if mode != "views":
            for lang in ("fr", "en"):
                positive = subprocess.run(
                    [*cli[:-1], "--lang", lang], env=env, capture_output=True, stdin=subprocess.DEVNULL
                )
                (output / (lang + ".positive")).write_bytes(positive.stdout)
                assert positive.returncode == 0 and positive.stdout and not positive.stderr
                assert positive.stdout == (f.root / ".swarm" / "views" / (f.work + ".md")).read_bytes() + b"\n"
        before = subprocess.run(
            cli, env=env, capture_output=True, stdin=subprocess.DEVNULL
        )
        assert before.returncode == 0 and f.work in before.stdout.decode()
        (output / (name + ".positive")).write_bytes(before.stdout)
        if mode != "views":
            view = f.root / ".swarm" / "views" / (f.work + ".md")
            expected = json.loads(before.stdout)["resume_markdown"].encode()
            assert expected and view.read_bytes() == expected
            # Keep the old inode live so even a same-byte replacement is visible.
            original = held.enter_context(view.open("rb"))
        stdout = output / (name + ".stdout")
        stderr = output / (name + ".stderr")
        run = f"run {shlex.join(cli[1:])} >{shlex.quote(str(stdout))} 2>{shlex.quote(str(stderr))}"
        commands_gdb = [
            "set pagination off",
            "set confirm off",
            "rbreak reserve_work_reader",
        ]
        if mode == "resume-output":
            commands_gdb.append("ignore 1 1")
        commands_gdb.extend([run, "echo STOP_HERE\\n"])
        cmd = ["gdb", "-nx", "-q"]
        for command in commands_gdb:
            cmd.extend(["-ex", command])
        cmd.extend(["--args", *cli])
        (output / (name + ".argv")).write_text(json.dumps(cmd))
        # Check the actual argv before launching. Only resume-output skips
        # the publication stop. Keep the saved argv if this contract fails.
        pairs = cmd[3:cmd.index("--args")]
        count = 6 if mode == "resume-output" else 5
        assert pairs[::2] == ["-ex"] * count and pairs[1::2] == [
            "set pagination off",
            "set confirm off",
            "rbreak reserve_work_reader",
            *(["ignore 1 1"] if mode == "resume-output" else []),
            run,
            "echo STOP_HERE\\n",
        ], (mode, name)
        log = (output / (name + ".gdb")).open("x")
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
    if mode != "views":
        at_stop = held.enter_context(view.open("rb"))
        assert os.path.sameopenfile(original.fileno(), at_stop.fileno()) == (mode == "resume-file")
        assert at_stop.read() == expected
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
        if mode != "views":
            assert os.path.samestat(os.fstat(at_stop.fileno()), view.stat())
            assert view.read_bytes() == expected
            for lang in ("fr", "en"):
                denied = subprocess.run(
                    [*cli[:-1], "--lang", lang], env=env, capture_output=True, stdin=subprocess.DEVNULL
                )
                (output / (lang + ".stderr")).write_bytes(denied.stderr)
                (output / (lang + ".stdout")).write_bytes(denied.stdout)
                assert denied.returncode == 2 and not denied.stdout and denied.stderr
                assert f.work.encode() not in denied.stderr
                assert os.path.samestat(os.fstat(at_stop.fileno()), view.stat())
                assert view.read_bytes() == expected
            recovery = subprocess.run(
                cli, env=dict(env, SWARM_TRUST_TOKEN=n.ADMIN),
                capture_output=True, stdin=subprocess.DEVNULL
            )
            (output / "recovery.stdout").write_bytes(recovery.stdout)
            (output / "recovery.stderr").write_bytes(recovery.stderr)
            assert recovery.returncode == 0 and not recovery.stderr
            assert not os.path.samestat(os.fstat(at_stop.fileno()), view.stat())
            assert view.read_bytes() == json.loads(recovery.stdout)["resume_markdown"].encode()
        print("PASS late withdrawal", name, mode)
finally:
    held.close()
    for proc, log, name in children:
        if proc.poll() is None:
            proc.communicate("quit\n")
        if not log.closed:
            log.close()
