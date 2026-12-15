"""Read back one explicitly selected completed PQ01 run without rerunning it.

The coordinator supplies a protected result digest. The current checkout and
the official verification launcher must match the captured inputs. No Desktop
authentication, shutdown decision, new receipt, repair or replay.
"""
from contextlib import ExitStack, contextmanager
import hashlib
import json
import os
from pathlib import Path
import re
import stat
import sys

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[1]
SKILL = REPO / ".claude/skills/reprise-mandat/scripts"
sys.path[:0] = [str(HERE), str(SKILL)]
try:
    import recipe
    import desktop_controller as controller
    import desktop_capture
    import desktop_witness as witness
    from desktop_capture import unique
    from desktop_witness import require
finally:
    del sys.path[:2]


MOUNT = Path("/run/media/fpizzi/SWARM2")
EVIDENCE = MOUNT / "swarm-evidence"
READERS = "pq01-desktop-readers"
MEASURE = "pq01-desktop-measure"
TOTALS = {READERS: (65, 42, 23), MEASURE: (10, 8, 2)}


def select_profile(profile):
    """Allow only an explicit caller choice, never a path or a recorded recipe ID."""
    require(type(profile) is str and profile in TOTALS)
    if profile == MEASURE:
        require(desktop_capture.PQ01_HOST not in os.environ)
    return profile


def arguments(args):
    """Consume the mandatory profile flag before touching evidence or creating files."""
    require(len(args) >= 2 and args[0] == "--profile")
    return select_profile(args[1]), args[2:]


def cases(profile):
    """Expected publication per attempt in unittest discovery order, including controls."""
    select_profile(profile)
    sources = []
    for fault in ("thread", "oversize", "source-loss", "cancel-source", "final-mismatch"):
        sources.extend([("sources-ok", True), ("sources-" + fault, fault not in ("thread", "oversize"))])
    if profile == MEASURE:
        return {"desktop-measure": sources}
    readers, bridge, pipeline = [], [], []
    for fault in ("finished", "wrong-command", "turn", "lost", "exit",
                  "receipt", "withdrawn-receipt", "replace"):
        readers.extend([("reader-ok", True), ("reader-" + fault, True)])
    for fault in ("ok", "exitCode", "durationMs", "completedAt", "error",
                  "denied", "digest", "stale", "generation-loss"):
        bridge.append(("bridge-" + fault, False))
    invalid = ("thread", "revision", "boolean", "empty-host", "extra-field")
    for fault in (*invalid, "reserve", "before", "after", "contradiction", "cancel-final"):
        pipeline.extend([("controller-ok", True),
                         ("controller-" + fault, fault in ("after", "contradiction", "cancel-final"))])
        if fault in invalid:
            pipeline.extend([("controller-ok", True), ("pipeline-" + fault, False)])
    pipeline.extend(sources)
    return {"desktop-reader": readers, "desktop-bridge": bridge, "desktop-pipeline": pipeline}


def decode(raw):
    """Reject duplicate keys in private records before interpreting their fields."""
    return json.loads(raw.decode("utf-8"), object_pairs_hook=unique)


def records(raw, expected, seen):
    """Pair each locator with exactly one seal. Never follow a supplied path."""
    lines = raw.split(b"\n")
    require(lines[-1] == b"" and len(lines) == 2 * len(expected) + 1)
    for index, (case, retained) in enumerate(expected):
        start, end = map(decode, lines[2*index:2*index+2])
        require(type(start) is dict and set(start) == {"fixture", "directory"})
        require(start["fixture"] == case and type(end) is dict and end["retained"] is retained)
        match = re.fullmatch(r"swarm-evidence/(pq01-[a-zA-Z0-9_-]+)", start["directory"])
        require(match and match[1] not in seen)
        seen.add(match[1])
        fields = dict(start, retained=retained)
        if retained:
            require(re.fullmatch("[0-9a-f]{64}", end["sha256"]))
            fields["sha256"] = end["sha256"]
        require(end == fields)
        yield case, match[1], fields.get("sha256")


def read_file(folder, name):
    """Read one regular single-link file relative to an open directory, rejecting swaps."""
    require(name not in ("", ".", "..") and "/" not in name)
    fd = os.open(name, os.O_RDONLY | os.O_NONBLOCK | os.O_NOFOLLOW, dir_fd=folder)
    with os.fdopen(fd, "rb") as stream:
        info = os.fstat(fd)
        require(stat.S_ISREG(info.st_mode) and info.st_nlink == 1
                and controller.mount_id(fd) == controller.mount_id(folder))
        raw = stream.read()
        end = os.stat(name, dir_fd=folder, follow_symlinks=False)
        require(os.path.samestat(info, end) and len(raw) == info.st_size
                and info.st_ctime_ns == end.st_ctime_ns)
        return raw, info


def check_payload(raw, case, attempt, digest):
    """Check witness bytes against the seal and the particular fixture contract."""
    require(hashlib.sha256(raw).hexdigest() == digest)
    body = decode(raw)
    require(body.pop("version") == 1 and witness.payload(**body) == raw)
    require(body["attempt"] == attempt and body["task"] == "fixture")
    first = body["first"]
    require(first["thread"] == "fixture-thread" and first["profile"] == "fixture-profile")
    expected = ((2, "fixture-step", "fixture-turn", hashlib.sha256(b"input").hexdigest())
                if case.startswith("reader-") else (1, "step", "turn", "a"*64))
    require((body["revision"], body["step"], first["turn"], first["input_sha256"]) == expected)


def inspect_attempt(parent, entry, held):
    """Keep the original private directory open through the aggregate check."""
    case, attempt, digest = entry
    fd = os.open(attempt, os.O_DIRECTORY | os.O_NOFOLLOW, dir_fd=parent)
    held.callback(os.close, fd)
    info = witness.private(fd)
    require(controller.mount_id(fd) == controller.mount_id(parent))
    require(os.listdir(fd) == ([witness.NAME] if digest else []))
    identity = None
    if digest:
        raw, identity = read_file(fd, witness.NAME)
        check_payload(raw, case, attempt, digest)
        witness.reread(fd, raw, identity)
    return fd, info, attempt, identity, digest


def reserve(minimum):
    """Return the external floor only. The one-shot host option cannot lower it."""
    return desktop_capture.pq01_limits(minimum)[1]


def capacity(volume, required, pending=0, *, host=None):
    """Measure host and checkout separately. Charge pending blocks only to SWARM2."""
    if host is None:
        host = required
    for info in (os.statvfs("/"), os.statvfs(REPO)):
        require(info.f_frsize > 0 and info.f_bavail * info.f_frsize >= host)
    output = os.fstatvfs(volume)
    require(output.f_frsize > 0 and pending >= 0)
    blocks = (pending + output.f_frsize - 1) // output.f_frsize
    require((output.f_bavail - blocks) * output.f_frsize >= required)


@contextmanager
def admission(profile):
    """Hold storage through final checks and supply a pre-publication guard."""
    select_profile(profile)
    source = Path.home() / ".config/swarm/recipe-storage.json"
    policy_bytes = source.read_bytes()
    uuid = "569185ea-9043-4407-a987-83c4bb83ac22"
    minimum = desktop_capture.pq01_policy(policy_bytes, MOUNT, uuid)
    host, external = desktop_capture.pq01_limits(minimum)
    option = os.environ.get(desktop_capture.PQ01_HOST)
    temp = Path(os.environ["TMPDIR"])
    require(all(os.environ[k] == str(temp) for k in controller.TEMP_KEYS))
    storage = controller.Storage(MOUNT, uuid, MOUNT / "tmp", temp,
                                 EVIDENCE, external, pq01_minimum=minimum)
    with ExitStack() as held:
        volume = os.open(MOUNT, os.O_DIRECTORY | os.O_NOFOLLOW)
        held.callback(os.close, volume)
        controller.roots(volume, storage)
        scratch = os.open(temp, os.O_DIRECTORY | os.O_NOFOLLOW)
        held.callback(os.close, scratch)
        original = witness.private(scratch)

        def guard(pending=0):
            """Reject changed identity, policy, environment or insufficient space."""
            select_profile(profile)
            require(source.read_bytes() == policy_bytes)
            require(os.environ.get(desktop_capture.PQ01_HOST) == option)
            controller.roots(volume, storage)
            require(all(os.environ[k] == str(temp) for k in controller.TEMP_KEYS))
            require(controller.mount_id(scratch) == controller.mount_id(volume)
                    and os.path.samestat(original, temp.stat()))
            capacity(volume, storage.reserve_bytes, pending, host=host)

        guard()
        try:
            yield volume, guard
        finally:
            guard()


def validate_result(result, profile):
    """Reject failed, partial or foreign results at both entry points."""
    schedule = cases(profile)
    require(type(result["schema_version"]) is int and result["schema_version"] == 1
            and result["recipe"] == profile and result["status"] == "PASS"
            and result["source_stable"] is True and result["failure"] is None
            and result["fixture_area_proof_required"] is True and result["evidence_failures"] == [])
    require([step["id"] for step in result["steps"]] == list(schedule))
    require(all(type(step[key]) is int and step[key] == 0
                for step in result["steps"] for key in ("exit", "expected_exit")))


def validate_inputs(folder, output, result, profile):
    """Bind the caller's local manifest, runner and current inventory to pinned artifacts."""
    manifest = HERE / "recipes" / (select_profile(profile) + ".json")
    require(manifest.resolve(strict=True) == manifest)
    approved = manifest.read_bytes()
    declared = recipe.load_recipe(approved)
    require(declared["id"] == profile and [s["id"] for s in declared["steps"]] == list(cases(profile)))
    artifacts = result["artifacts"]

    def artifact(name):
        """Only consume recorded bytes matching the independent result pin."""
        raw = read_file(folder, name)[0]
        require(recipe.digest(raw) == artifacts[name])
        return raw

    require(artifact("recipe.original.json") == approved)
    inputs = recipe.snapshot(REPO, declared["inputs"], output, manifest)
    require(inputs[str(manifest.relative_to(REPO))] == recipe.digest(approved))
    require(decode(artifact("inputs.before.json")) == inputs == decode(artifact("inputs.after.json")))
    require(artifacts["runner.py"] == inputs["tools/verification/recipe.py"])
    if profile == MEASURE:
        command = declared["steps"][0]["command"]
        require(command == result["steps"][0]["command"] == [
            "/usr/bin/env", "-u", desktop_capture.PQ01_HOST, "/usr/bin/python3",
            "-IB", "-m", "unittest", "discover", "-s", str(SKILL.relative_to(REPO)),
            "-p", "test_desktop_pipeline.py", "-k", "*.Pipeline.test_host_sources",
            "-k", "*.Pipeline.test_source_requests", "-v"])
        require(desktop_capture.PQ01_HOST not in decode(artifact("environment.json"))["overrides"])
        validate_measure_log(artifact("step-0001.stderr"))
    return inputs


def validate_measure_log(raw):
    """Require the two selected verbose unittest records and their successful count."""
    names = re.findall(rb"^(test_\w+) \(([^)]+)\)", raw, re.MULTILINE)
    require(names == [(name, b"test_desktop_pipeline.Pipeline." + name)
                      for name in (b"test_host_sources", b"test_source_requests")])
    require(re.findall(rb"^Ran (\d+) tests? in ", raw, re.MULTILINE) == [b"2"]
            and raw.count(b" ... ok\n") == 2 and raw.endswith(b"\nOK\n"))


def verify(output, result_sha256, *, profile, progress=None):
    """Check a trusted result pin, official evidence and external originals in place.

    Only completed, source-stable passes on the admitted volume are eligible.
    Raise on uncertainty. Optional progress receives only local phase labels.
    The caller must protect the evidence from other writers.
    """
    with admission(profile) as (volume, _):
        return _verify(volume, output, result_sha256, progress, profile)


def _verify(volume, output, result_sha256, progress, profile):
    """Reconcile the protected result and fixture directories under a held admission."""
    def mark(label):
        """Report a local label without forwarding paths or record values."""
        if progress is not None:
            progress(label)

    mark("storage")
    require(EVIDENCE in output.parents and output.resolve(strict=True) == output)
    require(re.fullmatch("[0-9a-f]{64}", result_sha256))
    with recipe.recipe_storage(REPO, output) as (_, directory), ExitStack() as held:
        parent, folder = directory(EVIDENCE), directory(output)
        witness.private(folder)
        require(controller.mount_id(parent) == controller.mount_id(folder) ==
                controller.mount_id(directory(MOUNT)) == controller.mount_id(volume))
        mark("result pin")
        original, _ = read_file(folder, "result.json")
        require(recipe.digest(original) == result_sha256)
        result = decode(original)
        validate_result(result, profile)
        mark("artifact inventory")
        artifacts = result["artifacts"]
        for name, digest in artifacts.items():
            require(recipe.digest(read_file(folder, name)[0]) == digest)
        mark("current inputs")
        inputs = validate_inputs(folder, output, result, profile)
        env = decode(read_file(folder, "environment.json")[0])["overrides"]
        tmp = Path(env["TMPDIR"])
        require(MOUNT / "tmp" in tmp.parents and ".." not in tmp.parts
                and all(env[key] == str(tmp) for key in controller.TEMP_KEYS))
        mark("official recipe verification")
        require(recipe.verify_evidence(output)["recorded_status"] == "PASS")
        expected = cases(profile)
        seen, pinned = set(), []
        for number, (step, schedule) in enumerate(expected.items(), 1):
            mark(step)
            name = f"step-{number:04}.stdout"
            raw, _ = read_file(folder, name)
            require(recipe.digest(raw) == artifacts[name])
            entries = records(raw, schedule, seen)
            for index in range(1, len(schedule) + 1):
                mark(f"{step} attempt {index}")
                pinned.append(inspect_attempt(parent, next(entries), held))
        for index, (fd, info, attempt, identity, digest) in enumerate(pinned, 1):
            mark(f"final reread {index}")
            current = os.stat(attempt, dir_fd=parent, follow_symlinks=False)
            require(os.path.samestat(info, current) and info.st_ctime_ns == current.st_ctime_ns)
            if identity is not None:
                raw, final = read_file(fd, witness.NAME)
                require(os.path.samestat(identity, final) and identity.st_ctime_ns == final.st_ctime_ns
                        and recipe.digest(raw) == digest)
            else:
                require(not os.listdir(fd))
        mark("final stability")
        require(directory(EVIDENCE) == parent and directory(output) == folder)
        require(read_file(folder, "result.json")[0] == original)
        require(validate_inputs(folder, output, result, profile) == inputs)
        retained = sum(item[-1] is not None for item in pinned)
        require((len(pinned), retained, len(pinned) - retained) == TOTALS[profile])
        return dict(recipe=result["recipe"], attempts=len(pinned), retained=retained,
                    empty=len(pinned)-retained, result_sha256=result_sha256)


def main(args):
    """Use only the launcher's fresh private stdout/stderr files, never create paths.

    Refuse silently with status 2 when output safety or readback is uncertain.
    A phase-only refusal on an admitted stderr returns 1. Success requires 0.
    """
    phases = ["arguments"]
    profile, rest = arguments(args)
    path, pin = rest
    with admission(profile) as (volume, guard), ExitStack() as held:
        output = Path(path)
        require(output.resolve(strict=True) == output and EVIDENCE in output.parents)
        destinations = {}
        for fd in (1, 2):
            target = Path(os.readlink(f"/proc/self/fd/{fd}"))
            require(target.parent.parent == EVIDENCE and target.resolve(strict=True) == target
                    and not target.parent.name.startswith("pq01-")
                    and not output.is_relative_to(target.parent))
            parent = os.open(target.parent, os.O_DIRECTORY | os.O_NOFOLLOW)
            held.callback(os.close, parent)
            witness.private(parent)
            raw, before = read_file(parent, target.name)
            require(not raw and before.st_uid == os.getuid() and stat.S_IMODE(before.st_mode) == 0o600
                    and os.lseek(fd, 0, os.SEEK_CUR) == 0
                    and os.path.samestat(before, os.fstat(fd))
                    and controller.mount_id(fd) == controller.mount_id(volume))
            destinations[fd] = (parent, target)
        require(not os.path.samestat(os.fstat(1), os.fstat(2)))
        require(os.path.samestat(os.fstat(destinations[1][0]), os.fstat(destinations[2][0])))
        require(set(os.listdir(parent)) == {item[1].name for item in destinations.values()})
        try:
            summary = _verify(volume, output, pin, phases.append, profile)
            fd, data = 1, (json.dumps(summary) + "\n").encode()
        except Exception:
            fd, data = 2, (f"PQ01 unconfirmed during {phases[-1]}. Preserve originals.\n").encode()
        parent, target = destinations[fd]
        name = target.name
        guard(len(data))
        require(target.resolve(strict=True) == target
                and os.path.samestat(witness.private(parent), target.parent.stat()))
        raw, current = read_file(parent, name)
        require(not raw and os.path.samestat(current, os.fstat(fd)))
        require(os.write(fd, data) == len(data))
        os.fsync(fd)
        os.fsync(parent)
        reread, final = read_file(parent, name)
        require(reread == data and os.path.samestat(final, current))
        require(target.resolve(strict=True) == target and os.path.samestat(final, target.stat()))
        guard()
        return 0 if fd == 1 else 1


if __name__ == "__main__":
    try:
        sys.exit(main(sys.argv[1:]))
    except Exception:
        sys.exit(2)
