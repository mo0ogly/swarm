#!/usr/bin/env python3
"""Storage-admission and TOCTOU refusal witnesses for PQ 07 independent verifier.

Runs under `python3 -O` with zero `assert` statements and verifies against the
real admitted external storage policy (`~/.config/swarm/recipe-storage.json`):
1. Positive witness on the admitted external volume (`created_via_parent_dir_fd`,
   `admitted_before_mkdir`, `descriptors_held_through_readback`, readback matches).
2. Refusal of static out-of-volume output path BEFORE any directory creation.
3. Refusal of symlinked ancestor inside the volume pointing outside the volume
   BEFORE any directory creation on the target.
4. Refusal of dynamic TOCTOU path swap AFTER parent admission and BEFORE
   `os.mkdir(..., dir_fd=parent_fd)` (parent renamed and replaced by a symlink
   pointing outside the volume): refuses with `storage-parent-path-changed-before-create`
   with ZERO writes outside the volume AND zero leaf created inside the renamed parent.
5. Refusal of dynamic path swap AFTER `mkdirat` (even if the path swaps concurrently,
   `mkdirat` never writes outside the volume and post-mkdir verification refuses
   before writing any scratch or report file).
6. Refusal of unresolved `{SWARM_PQ07_*}` placeholder and unset env var.
"""

import argparse
import ast
import json
import os
import secrets
import shutil
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import pq07_pack_receipt_independent as mod


def require(cond: bool, code: str, detail: str = "") -> None:
    """Non-disableable check active under `python3 -O`."""
    if not cond:
        msg = f"{code}: {detail}" if detail else code
        raise mod.VerificationError(msg)


def verify_zero_asserts_in_ast(script_paths: list[Path]) -> dict:
    """Verify neither verifier nor witness suite uses disableable Python `assert`."""
    counts = {}
    for p in script_paths:
        tree = ast.parse(p.read_text(encoding="utf-8"), filename=str(p))
        n = sum(isinstance(node, ast.Assert) for node in ast.walk(tree))
        require(n == 0, "ast-contains-assert", f"{p}: {n}")
        counts[p.name] = n
    return counts


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--observe-dir-env", type=str, default="SWARM_PQ07_OBSERVE_PACK_DIR")
    parser.add_argument("--work-parent-env", type=str, default="TMPDIR")
    parser.add_argument("--report-out-env", type=str, default=None)
    parser.add_argument(
        "--storage-policy",
        type=Path,
        default=Path.home() / ".config/swarm/recipe-storage.json",
    )
    args = parser.parse_args()

    require(sys.flags.optimize >= 1, "witness-must-run-with-python-O", str(sys.flags.optimize))
    script_dir = Path(__file__).resolve().parent
    ast_counts = verify_zero_asserts_in_ast(
        [
            script_dir / "pq07_pack_receipt_independent.py",
            script_dir / "test_pq07_pack_receipt_independent.py",
        ]
    )

    observe_dir = mod.resolve_cli_or_env_path(None, args.observe_dir_env, role="observe")
    work_parent = mod.resolve_cli_or_env_path(None, args.work_parent_env, role="work-parent")
    policy = mod.load_storage_policy(args.storage_policy)
    mount = Path(policy["mountpoint"])
    require(
        work_parent.is_dir() and work_parent.is_relative_to(mount),
        "witness-work-parent-outside-volume",
        str(work_parent),
    )

    nonce = secrets.token_hex(8)
    sandbox = work_parent / f"pq07-storage-witness-{nonce}"
    sandbox.mkdir(mode=0o700, exist_ok=False)
    outside_probe_parent = Path(os.sep + "tmp")
    require(
        not outside_probe_parent.is_relative_to(mount),
        "outside-probe-unexpectedly-inside-mount",
    )

    results: dict = {
        "schema_version": 1,
        "python_optimize_flag": sys.flags.optimize,
        "ast_assert_counts": ast_counts,
        "cases": {},
    }

    try:
        # Case 1: Positive witness on admitted external volume via env resolution.
        pos_parent = sandbox / "pos-parent"
        pos_parent.mkdir(mode=0o700)
        pos_out = pos_parent / "positive-out"
        env_pos = dict(os.environ)
        env_pos["SWARM_PQ07_OBSERVE_PACK_DIR"] = str(observe_dir)
        env_pos["SWARM_PQ07_TEST_POS_OUT"] = str(pos_out)
        proc_pos = subprocess.run(
            [
                sys.executable,
                "-O",
                str(script_dir / "pq07_pack_receipt_independent.py"),
                "--observe-dir-env",
                "SWARM_PQ07_OBSERVE_PACK_DIR",
                "--output-env",
                "SWARM_PQ07_TEST_POS_OUT",
                "--storage-policy",
                str(args.storage_policy),
            ],
            env=env_pos,
            capture_output=True,
            text=True,
            check=False,
        )
        require(proc_pos.returncode == 0, "case1-positive-failed", proc_pos.stderr)
        require("PQ07_INDEPENDENT_VERIFICATION_PASS" in proc_pos.stdout, "case1-missing-pass-token")
        pos_report = json.loads((pos_out / "independent-verification.json").read_text(encoding="utf-8"))
        require(pos_report["storage_admission"]["admitted_before_mkdir"] is True, "case1-admitted-flag")
        require(
            pos_report["storage_admission"]["created_via_parent_dir_fd"] is True,
            "case1-parent-dir-fd-flag",
        )
        require(
            pos_report["storage_admission"]["descriptors_held_through_readback"] is True,
            "case1-held-fds-flag",
        )
        results["cases"]["1_positive_admitted_volume"] = {
            "status": "PASS",
            "exit": proc_pos.returncode,
            "created_via_parent_dir_fd": True,
            "admitted_before_mkdir": True,
            "descriptors_held_through_readback": True,
        }

        # Case 2: Static out-of-volume refusal BEFORE any directory creation.
        outside_static = outside_probe_parent / f"pq07-r3-static-refusal-{nonce}"
        require(not outside_static.exists(), "case2-outside-preexisted")
        proc_static = subprocess.run(
            [
                sys.executable,
                "-O",
                str(script_dir / "pq07_pack_receipt_independent.py"),
                "--observe-dir",
                str(observe_dir),
                "--output",
                str(outside_static),
                "--storage-policy",
                str(args.storage_policy),
            ],
            capture_output=True,
            text=True,
            check=False,
        )
        require(proc_static.returncode == 2, "case2-wrong-exit", str(proc_static.returncode))
        require(
            "storage-output-outside-volume" in proc_static.stderr,
            "case2-wrong-reason",
            proc_static.stderr,
        )
        require(not outside_static.exists() and not outside_static.is_symlink(), "case2-created-outside")
        results["cases"]["2_static_outside_volume_refusal"] = {
            "status": "PASS",
            "exit": proc_static.returncode,
            "reason": "storage-output-outside-volume",
            "target_created": False,
        }

        # Case 3: Symlink ancestor inside SWARM2 pointing outside SWARM2 refused before mkdir.
        escape_link = sandbox / "escape-link"
        os.symlink(str(outside_probe_parent), str(escape_link))
        leaf_symlink = f"pq07-r3-symlink-refusal-{nonce}"
        outside_via_link = outside_probe_parent / leaf_symlink
        require(not outside_via_link.exists(), "case3-outside-preexisted")
        proc_sym = subprocess.run(
            [
                sys.executable,
                "-O",
                str(script_dir / "pq07_pack_receipt_independent.py"),
                "--observe-dir",
                str(observe_dir),
                "--output",
                str(escape_link / leaf_symlink),
                "--storage-policy",
                str(args.storage_policy),
            ],
            capture_output=True,
            text=True,
            check=False,
        )
        require(proc_sym.returncode == 2, "case3-wrong-exit", str(proc_sym.returncode))
        require("storage-parent-symlink" in proc_sym.stderr, "case3-wrong-reason", proc_sym.stderr)
        require(not outside_via_link.exists(), "case3-created-outside-via-symlink")
        results["cases"]["3_symlink_ancestor_escape_refusal"] = {
            "status": "PASS",
            "exit": proc_sym.returncode,
            "reason": "storage-parent-symlink",
            "outside_target_created": False,
        }

        # Case 4: Dynamic TOCTOU path swap AFTER parent_fd admission and BEFORE mkdirat.
        toctou_parent = sandbox / "toctou-parent"
        toctou_parent_moved = sandbox / "toctou-parent-moved"
        toctou_parent.mkdir(mode=0o700)
        leaf_toctou = f"pq07-r3-toctou-refusal-{nonce}"
        outside_toctou_leaf = outside_probe_parent / leaf_toctou
        require(not outside_toctou_leaf.exists(), "case4-outside-preexisted")

        def swap_parent_to_outside_symlink(_parent_fd: int, _out_raw: Path) -> None:
            os.rename(str(toctou_parent), str(toctou_parent_moved))
            os.symlink(str(outside_probe_parent), str(toctou_parent))

        caught_toctou = None
        try:
            mod.run_verification(
                observe_dir,
                toctou_parent / leaf_toctou,
                args.storage_policy,
                before_create_hook=swap_parent_to_outside_symlink,
            )
        except mod.VerificationError as exc:
            caught_toctou = str(exc)
        require(caught_toctou is not None, "case4-toctou-not-refused")
        require(
            "storage-parent-path-changed-before-create" in caught_toctou,
            "case4-toctou-wrong-reason",
            caught_toctou,
        )
        require(not outside_toctou_leaf.exists(), "case4-wrote-outside-volume")
        require(
            not (toctou_parent_moved / leaf_toctou).exists(),
            "case4-created-leaf-in-renamed-parent",
        )
        results["cases"]["4_dynamic_toctou_path_swap_before_mkdirat"] = {
            "status": "PASS",
            "reason": caught_toctou,
            "outside_target_created": False,
            "renamed_parent_leaf_created": False,
        }

        # Case 5: Dynamic path swap AFTER mkdirat (proves mkdirat stayed on SWARM2 and
        # post-mkdir recheck refuses before any scratch/report writes).
        race_parent = sandbox / "race-parent"
        race_parent_moved = sandbox / "race-parent-moved"
        race_parent.mkdir(mode=0o700)
        leaf_race = f"pq07-r3-post-mkdir-swap-{nonce}"
        outside_race_leaf = outside_probe_parent / leaf_race
        require(not outside_race_leaf.exists(), "case5-outside-preexisted")

        def swap_after_mkdir(_parent_fd: int, _out_fd: int, _out_raw: Path) -> None:
            os.rename(str(race_parent), str(race_parent_moved))
            os.symlink(str(outside_probe_parent), str(race_parent))

        caught_race = None
        try:
            mod.run_verification(
                observe_dir,
                race_parent / leaf_race,
                args.storage_policy,
                after_mkdir_hook=swap_after_mkdir,
            )
        except mod.VerificationError as exc:
            caught_race = str(exc)
        require(caught_race is not None, "case5-post-mkdir-swap-not-refused")
        require(
            "storage-output-path-changed-before-create" in caught_race,
            "case5-wrong-reason",
            caught_race,
        )
        require(not outside_race_leaf.exists(), "case5-wrote-outside-volume")
        require(
            not (race_parent_moved / leaf_race / "independent-verification.json").exists(),
            "case5-wrote-report-after-swap",
        )
        results["cases"]["5_dynamic_path_swap_after_mkdirat"] = {
            "status": "PASS",
            "reason": caught_race,
            "outside_target_created": False,
            "report_written": False,
        }

        # Case 6: Unresolved `{SWARM_PQ07_*}` placeholder & unset env var refused before IO.
        proc_ph = subprocess.run(
            [
                sys.executable,
                "-O",
                str(script_dir / "pq07_pack_receipt_independent.py"),
                "--observe-dir",
                "{SWARM_PQ07_OBSERVE_PACK_DIR}",
                "--output",
                "{SWARM_PQ07_INDEPENDENT_OUT}",
                "--storage-policy",
                str(args.storage_policy),
            ],
            capture_output=True,
            text=True,
            check=False,
        )
        require(proc_ph.returncode == 2, "case6-placeholder-wrong-exit", str(proc_ph.returncode))
        require("placeholder-unresolved" in proc_ph.stderr, "case6-placeholder-wrong-reason", proc_ph.stderr)

        env_unset = {k: v for k, v in os.environ.items() if k != "SWARM_PQ07_UNSET_TEST_VAR"}
        proc_unset = subprocess.run(
            [
                sys.executable,
                "-O",
                str(script_dir / "pq07_pack_receipt_independent.py"),
                "--observe-dir-env",
                "SWARM_PQ07_OBSERVE_PACK_DIR",
                "--output-env",
                "SWARM_PQ07_UNSET_TEST_VAR",
                "--storage-policy",
                str(args.storage_policy),
            ],
            env=env_unset,
            capture_output=True,
            text=True,
            check=False,
        )
        require(proc_unset.returncode == 2, "case6-unset-wrong-exit", str(proc_unset.returncode))
        require("output-env-unset" in proc_unset.stderr, "case6-unset-wrong-reason", proc_unset.stderr)
        results["cases"]["6_unresolved_placeholder_and_unset_env_refusal"] = {
            "status": "PASS",
            "placeholder_exit": proc_ph.returncode,
            "unset_env_exit": proc_unset.returncode,
        }

        if args.report_out_env:
            rep_path = mod.resolve_cli_or_env_path(None, args.report_out_env, role="witness-report")
            require(rep_path.is_relative_to(mount), "witness-report-outside-volume", str(rep_path))
            rep_path.write_text(json.dumps(results, indent=2, sort_keys=True) + "\n", encoding="utf-8")

        print(
            "PQ07_STORAGE_GUARD_WITNESSES_PASS cases=6 ast_asserts=0",
            flush=True,
        )
        return 0
    finally:
        shutil.rmtree(sandbox, ignore_errors=True)


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except mod.VerificationError as err:
        print(f"PQ07_STORAGE_GUARD_WITNESSES_REFUSED {err}", file=sys.stderr, flush=True)
        raise SystemExit(2)
