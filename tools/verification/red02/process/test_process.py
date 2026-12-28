"""Exercise the actual Rust and reconciliation CLIs, retaining both processes' journals."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time

CHECKER = Path(__file__).with_name("check.py")
CARGO = ["cargo", "run", "--quiet", "--offline", "--locked", "--manifest-path",
         "rust/Cargo.toml", "-p", "swarm-engine", "--example", "red02_b_process", "--"]


def invoke(argv, prefix, expected, stdin=None):
    """Keep arguments, raw outputs, elapsed time and observed return code even on failure."""
    started = time.monotonic()
    with prefix.with_suffix(".stdout").open("xb") as out, prefix.with_suffix(".stderr").open("xb") as err:
        proc = subprocess.run(argv, input=stdin, stdin=subprocess.DEVNULL if stdin is None else None,
                              stdout=out, stderr=err)
    prefix.with_suffix(".json").write_text(json.dumps({
        "argv": list(map(str, argv)), "exit": proc.returncode, "expected": expected,
        "elapsed_seconds": time.monotonic() - started,
    }) + "\n")
    if proc.returncode != expected:
        raise AssertionError(f"{prefix}: expected {expected}, observed {proc.returncode}")
    return prefix.with_suffix(".stdout").read_bytes()


def verify(run, mode, evidence, verdict, code, name, detail=None):
    """Use only the two on-disk journals when asking the checker for a verdict."""
    raw = invoke([sys.executable, CHECKER, run, mode], evidence / (name + "-check"), code)
    result = json.loads(raw)
    if result["verdict"] != verdict or (detail is not None and result.get("detail") != detail):
        raise AssertionError(f"{name}: {result}")
    print("PASS", name, flush=True)


def main():
    """Run a positive control before applying each of the named fixture variations."""
    output = os.environ.get("RED02_B_EVIDENCE")
    if output:
        evidence = Path(output).resolve()
        evidence.mkdir(mode=0o700)
    else:
        evidence = Path(tempfile.mkdtemp(prefix="red02-b-"))
    print(f"Evidence {evidence}", flush=True)
    legacy = invoke([*CARGO[:-2], "red02_copy_receipt"], evidence / "legacy-cargo", 0)
    if hashlib.sha256(legacy).hexdigest() != "8ae0148de2695e35f529f5ab0ecbce4dde452f0d59bb7fab4a1f40d0845f0627":
        raise AssertionError("legacy fixture output differs from RED02 candidate")
    cli = invoke(["node", "tools/verification/red02/check.cjs", "--check"],
                 evidence / "legacy-node", 0, stdin=legacy)
    if json.loads(cli) != {"scope": "offline-fixture-only", "state": "fixture-exact"}:
        raise AssertionError("legacy Rust to Node verdict differs")
    print("PASS legacy_cargo_to_node", flush=True)

    for mode, name, verdict, code in [
        ("exact", "authorized_bytes_read_by_B", "exact", 0),
        ("refused", "different_copy_refused_before_write", "refused-before-send", 0),
        ("refused-ed", "foreign_ed25519_half_refused_before_write", "refused-before-send", 0),
        ("refused-ml", "foreign_mldsa65_half_refused_before_write", "refused-before-send", 0),
        ("ack-loss", "lost_ack_retry_refused_while_B_still_observes", "ack-lost-no-replay", 0),
        ("incomplete", "two_byte_prefix_stays_incomplete", "observation-incomplete", 2),
    ]:
        run = evidence / mode
        invoke([*CARGO, mode, run], evidence / (mode + "-cargo"), 0)
        detail = "b.jsonl: observed two-byte prefix" if mode == "incomplete" else None
        verify(run, mode, evidence, verdict, code, name, detail)

    # Reuse the valid control. The original source journals stay untouched.
    original = evidence / "exact"
    for mutation, code, verdict in [("missing_B_despite_stdout_claim", 2, "observation-incomplete"),
                                    ("truncated_B", 2, "observation-incomplete"),
                                    ("wrong_B_digest", 1, "invalid"),
                                    ("foreign_B_pid", 1, "invalid")]:
        run = evidence / mutation
        run.mkdir(mode=0o700)
        shutil.copyfile(original / "a.jsonl", run / "a.jsonl")
        rows = (original / "b.jsonl").read_bytes().splitlines(keepends=True)
        if mutation == "missing_B_despite_stdout_claim":
            # A convincing stdout claim cannot replace B's absent on-disk journal.
            (run / "a.stdout").write_text('{"received":true,"bytes_hex":"415a5552"}\n')
        elif mutation == "truncated_B":
            (run / "b.jsonl").write_bytes(b"".join(rows[:-1]) + rows[-1][:3])
        elif mutation in ("wrong_B_digest", "foreign_B_pid"):
            records = [json.loads(row) for row in rows]
            if mutation == "wrong_B_digest":
                records[1]["sha256"] = hashlib.sha256(b"BETA").hexdigest()
            else:
                records[0]["pid"] += 1
            (run / "b.jsonl").write_text("".join(json.dumps(row) + "\n" for row in records))
        verify(run, "exact", evidence, verdict, code, mutation)


if __name__ == "__main__":
    main()
