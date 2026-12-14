"""Read one retained Rust libtest recipe without running Cargo or claiming authority.

Use only operator-selected, quiescent evidence from a trusted local runner.
Matching declared inputs is not build equivalence, provenance or acceptance.
"""
import argparse
import json
from pathlib import Path
import re
import shutil
import sys
import tarfile

import recipe


def check_tests(step, output):
    """Match one filtered libtest summary and every named success, never substrings.

    Only recipes declaring a single test count, a zero-failure summary and
    distinct test names are supported. Refuse missing or ambiguous matches.
    """
    required = step["required_stdout"]
    if len(required) < 3 or step["expected_exit"] != 0:
        raise ValueError("unsupported-test-contract")
    count, summary, *names = required
    n = len(names)
    if (count != f"running {n} tests" or summary != f"{n} passed; 0 failed"
            or len(set(names)) != n or any(not re.fullmatch(r"[\w:]+", x) for x in names)):
        raise ValueError("invalid-test-contract")
    lines = output.decode("utf-8").splitlines()
    summaries = [line for line in lines if line.startswith("test result:")]
    passed = [line.removeprefix("test ").removesuffix(" ... ok") for line in lines if line.startswith("test ") and line.endswith(" ... ok")]
    if (lines.count(count) != 1 or len(summaries) != 1
            or not summaries[0].startswith(f"test result: ok. {summary};")
            or len(set(passed)) != n or len(passed) != n):
        raise ValueError("test-summary-mismatch")
    for name in names:
        matches = [test for test in passed if test == name or test.endswith("::" + name)]
        if len(matches) != 1:
            raise ValueError("test-name-mismatch")
        passed.remove(matches[0])
    return n


def inspect(root, manifest, evidence):
    """Compare local recipe bytes, runner, argv, input inventory and named results.

    Read only. An absent path, interrupted run, recorded failure and drift
    remain distinct. Invalid artifacts propagate to the CLI as a refusal.
    """
    root = root.resolve(strict=True)
    manifest = manifest.resolve(strict=True)
    if not manifest.is_relative_to(root / "tools/verification/recipes"):
        raise ValueError("recipe-outside-root")
    raw = manifest.read_bytes()
    contract = recipe.load_recipe(raw)
    if len(contract["steps"]) != 1 or contract["environment"]:
        raise ValueError("single-step-required")
    step = contract["steps"][0]
    if step["command"][:6] != ["python3", "-B", "tools/verification/build_storage.py",
                               "external-run", "--", "test"] or "--lib" not in step["command"]:
        raise ValueError("unsupported-rust-command")
    try:
        evidence.lstat()
    except FileNotFoundError:
        return {"state": "ABSENT"}
    if not evidence.is_dir() or evidence.is_symlink():
        raise ValueError("invalid-evidence-root")
    evidence = evidence.resolve(strict=True)
    if evidence.is_relative_to(root):
        raise ValueError("external-evidence-required")
    try:
        (evidence / "result.json").lstat()
    except FileNotFoundError:
        return {"state": "INCOMPLETE"}
    result = (evidence / "result.json").read_bytes()
    verified = recipe.verify_evidence(evidence)
    if verified["recipe"] != contract["id"] or (evidence / "recipe.original.json").read_bytes() != raw:
        return {"state": "OTHER_RECIPE"}
    if verified["recorded_status"] != "PASS":
        return {"state": "RECORDED_FAILURE"}
    recorded = json.loads(result)
    if (recorded["recipe"] != contract["id"] or verified["integrity"] != "VERIFIED"
            or recorded.get("fixture_area_proof_required") is not True
            or recorded.get("source_stable") is not True
            or recorded.get("status") != "PASS" or recorded.get("evidence_failures") != []):
        raise ValueError("inconsistent-receipt")
    runner = root / "tools/verification/recipe.py"
    if runner.read_bytes() != (evidence / "runner.py").read_bytes():
        return {"state": "RUNNER_CHANGED"}
    inputs = recipe.snapshot(root, contract["inputs"], evidence, manifest)
    old = json.loads((evidence / "inputs.before.json").read_bytes())
    if old != inputs:
        return {"state": "INPUTS_CHANGED", "differences": sum(
            old.get(k) != inputs.get(k) for k in old.keys() | inputs.keys())}
    argv = [arg.replace("{root}", str(root)) for arg in step["command"]]
    actual = recorded["steps"][0]
    command = actual["command"]
    launcher = shutil.which(argv[0])
    if not launcher or Path(launcher).name != argv[0]:
        raise ValueError("unsupported-launcher")
    if (command != [str(Path(launcher).absolute()), *argv[1:]]
            or actual["executable"] != str(Path(launcher).resolve(strict=True))
            or actual["launcher_sha256"] != recipe.digest(Path(launcher).read_bytes())
            or actual["expected_exit"] != step["expected_exit"]):
        raise ValueError("invocation-mismatch")
    n = check_tests(step, (evidence / "step-0001.stdout").read_bytes())
    if (evidence / "result.json").read_bytes() != result or manifest.read_bytes() != raw:
        raise ValueError("changed-during-readback")
    return {"state": "DECLARED_MATCH", "named_tests": n, "files": len(inputs),
            "recipe": contract["id"], "receipt_sha256": recipe.digest(result)}


def main():
    """Emit one bounded JSON observation. Only a declared match exits zero."""
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ("root", "recipe", "evidence"):
        parser.add_argument("--" + key, type=Path, required=True)
    args = parser.parse_args()
    try:
        observation = inspect(args.root, args.recipe, args.evidence)
    except (OSError, ValueError, LookupError, TypeError, AttributeError, tarfile.TarError, EOFError) as error:
        observation = {"state": "INVALID", "cause": type(error).__name__}
        if isinstance(error, OSError):
            observation["errno"] = error.errno
        elif type(error) is ValueError and re.fullmatch("[a-z0-9-]+", str(error)):
            observation["reason"] = str(error)
    print(json.dumps(dict(observation, execution_authorized=False)), flush=True)
    return 0 if observation["state"] == "DECLARED_MATCH" else 1


if __name__ == "__main__":
    sys.exit(main())
