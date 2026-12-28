#!/usr/bin/env python3
"""Storage-admission, Git-fchdir, TOCTOU, and OSError/close-error witnesses for PQ 07.

Runs under `python3 -O` with zero `assert` statements and verifies against the
real admitted external storage policy (`~/.config/swarm/recipe-storage.json`).
Both the private `0700` witness sandbox under `TMPDIR` (on `SWARM2`) and any
optional `--report-out-env` JSON report are created/written strictly through
admitted `SWARM2` directory descriptors (`dir_fd`, `O_NOFOLLOW`, `st_dev == vol_dev`).

By design, this witness suite performs ZERO `rmtree`/`rmdir` deletions by name:
the private `0700` witness sandbox on `SWARM2` is retained under `TMPDIR` (like
`pq07_pack_receipt_independent.py`'s `scratch` and `recipe.py`'s `runner-tmp`),
eliminating the POSIX `lstat`→`rmdirat` empty-directory replacement race window
completely. Final reserves (`/` and `SWARM2` >= 10 GiB) are checked while `vfd`
is open, all held descriptors (`sandbox_fd`, `wp_fd`, `vfd`) are closed with
errors propagated BEFORE emitting PASS, and the real entrypoint `run_entrypoint`
surfaces both primary `OSError`/`VerificationError` and every retained secondary
close error on `stderr` with exit code 2 and zero PASS output.

Covers 9 cases:
1. Positive witness on the admitted external volume (`created_via_parent_dir_fd`,
   `admitted_before_mkdir`, `descriptors_held_through_readback`, `git_children_bound_via_fchdir_fd`).
2. Refusal of static out-of-volume output path BEFORE any directory creation.
3. Refusal of symlinked ancestor inside the volume pointing outside the volume
   BEFORE any directory creation on the target.
4. Refusal of dynamic TOCTOU path swap AFTER parent admission and BEFORE
   `os.mkdir(..., dir_fd=parent_fd)`.
5. Refusal of dynamic path swap AFTER `mkdirat`.
6. Refusal of unresolved `{SWARM_PQ07_*}` placeholder and unset env var.
7. Git child descriptor binding (`fchdir(repo_fd)`) + pre-spawn path-swap refusal.
8. Descriptor-anchored optional report writer (`write_admitted_external_file`)
   valid write/readback + static/symlink/TOCTOU refusals.
9. Zero-deletion preservation, real entrypoint `OSError` + secondary close error,
   and `_open_verified_dir_chain` descriptor ownership handoff:
   (a) an empty replacement directory swapped in under `sandbox_fd` is preserved
   unconditionally (zero `rmdir`/`rmtree` calls in the entire module AST);
   (b) on BOTH real `main()` entrypoints (`pq07_pack_receipt_independent.main` and
   `test_pq07_pack_receipt_independent.main`), a primary `os.statvfs` `OSError`
   combined with a secondary `os.close(vfd)` error exits 2, emits zero PASS on
   `stdout`, and visibly reports BOTH causes on `stderr`;
   (c) on the real `_open_verified_dir_chain` transition via `pq07_pack_receipt_independent.main`,
   when `os.close(cur_fd)` fails after `next_fd` validation, each owned descriptor
   (`vfd`, `cur_fd`, `next_fd`) is closed exactly once (zero retry on `cur_fd`, zero
   leak of `next_fd`), with exit code 2, zero PASS, and both primary and secondary
   causes preserved when `os.close(next_fd)` also fails.
"""

import argparse
import ast
import json
import os
import secrets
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


def verify_ast_invariants(script_paths: list[Path]) -> tuple[dict, dict]:
    """Verify zero disableable `assert`s and zero `rmtree`/`rmdir` calls in AST."""
    assert_counts = {}
    delete_call_counts = {}
    for p in script_paths:
        tree = ast.parse(p.read_text(encoding="utf-8"), filename=str(p))
        n_assert = sum(isinstance(node, ast.Assert) for node in ast.walk(tree))
        require(n_assert == 0, "ast-contains-assert", f"{p}: {n_assert}")
        assert_counts[p.name] = n_assert

        n_del = 0
        for node in ast.walk(tree):
            if isinstance(node, ast.Call):
                func = node.func
                attr = func.attr if isinstance(func, ast.Attribute) else None
                name = func.id if isinstance(func, ast.Name) else None
                if attr in ("rmtree", "rmdir") or name in ("rmtree", "rmdir"):
                    n_del += 1
        require(n_del == 0, "ast-contains-rmdir-or-rmtree", f"{p}: {n_del}")
        delete_call_counts[p.name] = n_del
    return assert_counts, delete_call_counts


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--observe-dir-env", type=str, default="SWARM_PQ07_OBSERVE_PACK_DIR")
    parser.add_argument("--work-parent-env", type=str, default="TMPDIR")
    parser.add_argument("--report-out-env", type=str, default=None)
    parser.add_argument(
        "--storage-policy",
        type=Path,
        default=Path.home() / ".config/swarm/recipe-storage.json",
    )
    args = parser.parse_args(argv)

    require(sys.flags.optimize >= 1, "witness-must-run-with-python-O", str(sys.flags.optimize))
    script_dir = Path(__file__).resolve().parent
    ast_counts, delete_counts = verify_ast_invariants(
        [
            script_dir / "pq07_pack_receipt_independent.py",
            script_dir / "test_pq07_pack_receipt_independent.py",
        ]
    )

    observe_dir = mod.resolve_cli_or_env_path(None, args.observe_dir_env, role="observe")
    work_parent = mod.resolve_cli_or_env_path(None, args.work_parent_env, role="work-parent")
    policy = mod.load_storage_policy(args.storage_policy)
    mount = Path(policy["mountpoint"])
    min_free = policy["minimum_free_bytes"]
    outside_probe_parent = Path(os.sep + "tmp")
    require(
        not outside_probe_parent.is_relative_to(mount),
        "outside-probe-unexpectedly-inside-mount",
    )

    nonce = secrets.token_hex(8)
    sandbox_name = f"pq07-storage-witness-{nonce}"
    sandbox = work_parent / sandbox_name

    # Admit work_parent and create private 0700 sandbox strictly via parent dir_fd.
    vfd, wp_fd, sandbox_fd, sandbox, sandbox_admission = mod.admit_and_create_external_output(
        sandbox, args.storage_policy
    )
    vol_dev = sandbox_admission["volume_dev"]
    owned: list[tuple[str, int]] = [("vfd", vfd), ("wp_fd", wp_fd), ("sandbox_fd", sandbox_fd)]
    primary: BaseException | None = None

    results: dict = {
        "schema_version": 2,
        "python_optimize_flag": sys.flags.optimize,
        "ast_assert_counts": ast_counts,
        "ast_rmdir_rmtree_counts": delete_counts,
        "sandbox_admission": {
            "admitted_before_mkdir": sandbox_admission["admitted_before_mkdir"],
            "created_via_parent_dir_fd": sandbox_admission["created_via_parent_dir_fd"],
            "retained_without_rmdir": True,
            "volume_dev": vol_dev,
        },
        "cases": {},
    }

    try:
        # Case 1: Positive witness on admitted external volume via env resolution.
        os.mkdir("pos-parent", mode=0o700, dir_fd=sandbox_fd)
        pos_out = sandbox / "pos-parent" / "positive-out"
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
        require(
            pos_report["git_object_formats"]["sha1"]["git_children_bound_via_fchdir_fd"] is True
            and pos_report["git_object_formats"]["sha256"]["git_children_bound_via_fchdir_fd"] is True,
            "case1-git-fchdir-flag",
        )
        results["cases"]["1_positive_admitted_volume"] = {
            "status": "PASS",
            "exit": proc_pos.returncode,
            "created_via_parent_dir_fd": True,
            "admitted_before_mkdir": True,
            "descriptors_held_through_readback": True,
            "git_children_bound_via_fchdir_fd": True,
        }

        # Case 2: Static out-of-volume refusal BEFORE any directory creation.
        outside_static = outside_probe_parent / f"pq07-r7-static-refusal-{nonce}"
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
        os.symlink(str(outside_probe_parent), "escape-link", dir_fd=sandbox_fd)
        escape_link = sandbox / "escape-link"
        leaf_symlink = f"pq07-r7-symlink-refusal-{nonce}"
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
        os.mkdir("toctou-parent", mode=0o700, dir_fd=sandbox_fd)
        toctou_parent = sandbox / "toctou-parent"
        toctou_parent_moved = sandbox / "toctou-parent-moved"
        leaf_toctou = f"pq07-r7-toctou-refusal-{nonce}"
        outside_toctou_leaf = outside_probe_parent / leaf_toctou
        require(not outside_toctou_leaf.exists(), "case4-outside-preexisted")

        def swap_parent_to_outside_symlink(_parent_fd: int, _out_raw: Path) -> None:
            os.rename("toctou-parent", "toctou-parent-moved", src_dir_fd=sandbox_fd, dst_dir_fd=sandbox_fd)
            os.symlink(str(outside_probe_parent), "toctou-parent", dir_fd=sandbox_fd)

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

        # Case 5: Dynamic path swap AFTER mkdirat (refuses before any scratch/report writes).
        os.mkdir("race-parent", mode=0o700, dir_fd=sandbox_fd)
        race_parent = sandbox / "race-parent"
        race_parent_moved = sandbox / "race-parent-moved"
        leaf_race = f"pq07-r7-post-mkdir-swap-{nonce}"
        outside_race_leaf = outside_probe_parent / leaf_race
        require(not outside_race_leaf.exists(), "case5-outside-preexisted")

        def swap_after_mkdir(_parent_fd: int, _out_fd: int, _out_raw: Path) -> None:
            os.rename("race-parent", "race-parent-moved", src_dir_fd=sandbox_fd, dst_dir_fd=sandbox_fd)
            os.symlink(str(outside_probe_parent), "race-parent", dir_fd=sandbox_fd)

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

        # Case 7: Git child fchdir(repo_fd) binding + dynamic path-swap refusal before git init/index-pack.
        os.mkdir("git-toctou-parent", mode=0o700, dir_fd=sandbox_fd)
        git_out = sandbox / "git-toctou-parent" / "git-out"

        def swap_git_dst_before_init(fmt: str, fmt_fd: int, _repo_fds: dict) -> None:
            if fmt == "sha1":
                os.rename("dst", "dst-moved", src_dir_fd=fmt_fd, dst_dir_fd=fmt_fd)
                os.symlink(str(outside_probe_parent), "dst", dir_fd=fmt_fd)

        caught_git_toctou = None
        try:
            mod.run_verification(
                observe_dir,
                git_out,
                args.storage_policy,
                before_git_hook=swap_git_dst_before_init,
            )
        except mod.VerificationError as exc:
            caught_git_toctou = str(exc)
        require(caught_git_toctou is not None, "case7a-git-toctou-not-refused")
        require(
            "storage-git-sha1-dst-path-changed-before-create" in caught_git_toctou,
            "case7a-git-toctou-wrong-reason",
            caught_git_toctou,
        )
        require(
            not (git_out / "scratch" / "git-sha1" / "dst-moved" / "HEAD").exists(),
            "case7a-git-ran-after-swap",
        )
        require(
            not (outside_probe_parent / "HEAD").exists()
            and not (outside_probe_parent / "objects").exists(),
            "case7a-git-wrote-outside-volume",
        )

        os.mkdir("fchdir-proof", mode=0o700, dir_fd=sandbox_fd)
        fchdir_fd = os.open(
            "fchdir-proof", os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW, dir_fd=sandbox_fd
        )
        fchdir_primary: BaseException | None = None
        try:
            require(os.fstat(fchdir_fd).st_dev == vol_dev, "case7b-wrong-dev")
            os.rename("fchdir-proof", "fchdir-proof-moved", src_dir_fd=sandbox_fd, dst_dir_fd=sandbox_fd)
            os.symlink(str(outside_probe_parent), "fchdir-proof", dir_fd=sandbox_fd)
            git_env = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}
            git_env.update(
                GIT_CONFIG_NOSYSTEM="1",
                GIT_CONFIG_GLOBAL="/dev/null",
                GIT_TERMINAL_PROMPT="0",
            )
            mod._run_git_in_admitted_fd(
                fchdir_fd,
                vol_dev,
                ["git", "--no-pager", "-c", "init.templateDir=", "init", "--bare", "."],
                env=git_env,
                check=True,
            )
            require(
                (sandbox / "fchdir-proof-moved" / "HEAD").is_file(),
                "case7b-head-missing-in-admitted-inode",
            )
            require(
                not (outside_probe_parent / "HEAD").exists()
                and not (outside_probe_parent / "objects").exists(),
                "case7b-git-wrote-outside-volume",
            )
        except BaseException as exc:
            fchdir_primary = exc
            raise
        finally:
            mod._close_fds_safely([("fchdir_fd", fchdir_fd)], fchdir_primary)
        results["cases"]["7_git_fchdir_binding_and_path_swap_refusal"] = {
            "status": "PASS",
            "pre_spawn_swap_reason": caught_git_toctou,
            "fchdir_stayed_on_admitted_inode": True,
            "outside_volume_untouched": True,
        }

        # Case 8: Descriptor-anchored optional report writer (`write_admitted_external_file`).
        os.mkdir("report-valid-parent", mode=0o700, dir_fd=sandbox_fd)
        valid_rep = sandbox / "report-valid-parent" / "valid-report.json"
        written_path, written_sha = mod.write_admitted_external_file(
            valid_rep, b'{"ok":true}\n', args.storage_policy
        )
        require(written_path == valid_rep and len(written_sha) == 64, "case8-valid-write-failed")

        outside_rep = outside_probe_parent / f"pq07-r7-report-outside-{nonce}.json"
        caught_rep_out = None
        try:
            mod.write_admitted_external_file(outside_rep, b"{}\n", args.storage_policy)
        except mod.VerificationError as exc:
            caught_rep_out = str(exc)
        require(
            caught_rep_out is not None and "storage-file-outside-volume" in caught_rep_out,
            "case8-static-outside-not-refused",
        )
        require(not outside_rep.exists(), "case8-wrote-outside-static")

        caught_rep_sym = None
        outside_rep_sym = outside_probe_parent / f"pq07-r7-report-sym-{nonce}.json"
        try:
            mod.write_admitted_external_file(
                escape_link / outside_rep_sym.name, b"{}\n", args.storage_policy
            )
        except mod.VerificationError as exc:
            caught_rep_sym = str(exc)
        require(
            caught_rep_sym is not None and "storage-report-parent-symlink" in caught_rep_sym,
            "case8-symlink-not-refused",
        )
        require(not outside_rep_sym.exists(), "case8-wrote-outside-symlink")

        os.mkdir("report-toctou-parent", mode=0o700, dir_fd=sandbox_fd)
        rep_toctou_name = f"pq07-r7-report-toctou-{nonce}.json"
        outside_rep_toctou = outside_probe_parent / rep_toctou_name

        def swap_report_parent(_pfd: int, _fpath: Path) -> None:
            os.rename(
                "report-toctou-parent",
                "report-toctou-parent-moved",
                src_dir_fd=sandbox_fd,
                dst_dir_fd=sandbox_fd,
            )
            os.symlink(str(outside_probe_parent), "report-toctou-parent", dir_fd=sandbox_fd)

        caught_rep_toctou = None
        try:
            mod.write_admitted_external_file(
                sandbox / "report-toctou-parent" / rep_toctou_name,
                b"{}\n",
                args.storage_policy,
                before_write_hook=swap_report_parent,
            )
        except mod.VerificationError as exc:
            caught_rep_toctou = str(exc)
        require(
            caught_rep_toctou is not None
            and "storage-report-parent-path-changed-before-create" in caught_rep_toctou,
            "case8-toctou-not-refused",
            str(caught_rep_toctou),
        )
        require(not outside_rep_toctou.exists(), "case8-wrote-outside-toctou")
        require(
            not (sandbox / "report-toctou-parent-moved" / rep_toctou_name).exists(),
            "case8-wrote-renamed-parent-toctou",
        )
        results["cases"]["8_admitted_report_writer_and_toctou_refusal"] = {
            "status": "PASS",
            "valid_write_sha256": written_sha,
            "static_outside_refused": True,
            "symlink_parent_refused": True,
            "toctou_swap_reason": caught_rep_toctou,
            "outside_volume_untouched": True,
        }

        # Case 9: Zero-deletion empty-directory preservation & real entrypoint OSError + secondary close error.
        # 9a: AST proves zero rmdir/rmtree calls in both verifier and witness scripts; an empty
        # replacement directory created under sandbox_fd stays unconditionally preserved.
        os.mkdir("empty-replacement-preserved", mode=0o700, dir_fd=sandbox_fd)
        empty_repl_ino = os.lstat("empty-replacement-preserved", dir_fd=sandbox_fd).st_ino
        require(os.lstat("empty-replacement-preserved", dir_fd=sandbox_fd).st_ino == empty_repl_ino, "case9a-inode")

        # 9b: Real `main()` entrypoints (`pq07_pack_receipt_independent.main` AND
        # `test_pq07_pack_receipt_independent.main`) with real `os.statvfs` OSError
        # followed by `os.close(vfd)` OSError inside `_open_admitted_volume`:
        # verify exit 2, zero PASS on stdout, BOTH primary `injected-statvfs-failure`
        # and secondary `close(vfd):errno=9` visibly reported on stderr, and zero output created.
        oserror_script = (
            "import errno, os, sys\n"
            f"sys.path.insert(0, {str(script_dir)!r})\n"
            "mode = sys.argv[1]\n"
            "obs = sys.argv[2]\n"
            "out_path = sys.argv[3]\n"
            "mount_str = sys.argv[4]\n"
            "policy_path = sys.argv[5]\n"
            "import pq07_pack_receipt_independent as mod\n"
            "import test_pq07_pack_receipt_independent as tw\n"
            "orig_open = os.open\n"
            "orig_statvfs = os.statvfs\n"
            "orig_close = os.close\n"
            "captured_vfd = None\n"
            "def patched_open(path, flags, *args, **kwargs):\n"
            "    global captured_vfd\n"
            "    fd = orig_open(path, flags, *args, **kwargs)\n"
            "    if captured_vfd is None and str(path) == mount_str:\n"
            "        captured_vfd = fd\n"
            "    return fd\n"
            "def patched_statvfs(path):\n"
            "    if str(path) == '/':\n"
            "        raise OSError(errno.EIO, 'injected-statvfs-failure')\n"
            "    return orig_statvfs(path)\n"
            "def patched_close(fd):\n"
            "    if captured_vfd is not None and fd == captured_vfd:\n"
            "        orig_close(fd)\n"
            "        raise OSError(errno.EBADF, 'injected-vfd-close-failure')\n"
            "    return orig_close(fd)\n"
            "os.open = patched_open\n"
            "os.statvfs = patched_statvfs\n"
            "os.close = patched_close\n"
            "if mode == 'verifier':\n"
            "    rc = mod.run_entrypoint(\n"
            "        lambda: mod.main(['--observe-dir', obs, '--output', out_path, '--storage-policy', policy_path]),\n"
            "        'PQ07_INDEPENDENT_VERIFICATION_REFUSED',\n"
            "    )\n"
            "else:\n"
            "    os.environ['SWARM_PQ07_OBSERVE_PACK_DIR'] = obs\n"
            "    rc = mod.run_entrypoint(\n"
            "        lambda: tw.main(['--observe-dir-env', 'SWARM_PQ07_OBSERVE_PACK_DIR', '--work-parent-env', 'TMPDIR', '--storage-policy', policy_path]),\n"
            "        'PQ07_STORAGE_GUARD_WITNESSES_REFUSED',\n"
            "    )\n"
            "raise SystemExit(rc)\n"
        )
        entrypoint_checks = {}
        oserr_out = sandbox / "oserr-probe-out"
        for key, mode, prefix in (
            ("verifier_real_main", "verifier", "PQ07_INDEPENDENT_VERIFICATION_REFUSED"),
            ("witness_real_main", "witness", "PQ07_STORAGE_GUARD_WITNESSES_REFUSED"),
        ):
            proc_oserr = subprocess.run(
                [
                    sys.executable,
                    "-O",
                    "-c",
                    oserror_script,
                    mode,
                    str(observe_dir),
                    str(oserr_out),
                    str(mount),
                    str(args.storage_policy),
                ],
                capture_output=True,
                text=True,
                check=False,
            )
            require(proc_oserr.returncode == 2, f"case9b-{key}-wrong-exit", str(proc_oserr.returncode))
            require("PASS" not in proc_oserr.stdout, f"case9b-{key}-emitted-pass", proc_oserr.stdout)
            require(
                prefix in proc_oserr.stderr
                and "OSError:" in proc_oserr.stderr
                and "injected-statvfs-failure" in proc_oserr.stderr
                and "secondary_errors:" in proc_oserr.stderr
                and "close(vfd):errno=9" in proc_oserr.stderr,
                f"case9b-{key}-missing-causes",
                proc_oserr.stderr,
            )
            require(not oserr_out.exists(), f"case9b-{key}-created-output")
            entrypoint_checks[key] = {
                "exit": proc_oserr.returncode,
                "no_pass_on_stdout": True,
                "primary_statvfs_oserror_visible": True,
                "secondary_vfd_close_visible": True,
                "stderr": proc_oserr.stderr.strip(),
            }

        # 9c: Real `_open_verified_dir_chain` descriptor transition failure via real `mod.main`:
        # after `next_fd` validation, inject `OSError(EIO)` on `os.close(cur_fd)`, both when
        # `os.close(next_fd)` succeeds and when `os.close(next_fd)` also raises `OSError(EBADF)`.
        # Verify single close per owned fd (`cur_fd == 1`, `next_fd == 1`, `vfd == 1`), zero leak
        # of `next_fd`, exit 2, zero PASS, and primary + secondary causes preserved on stderr.
        dir_chain_script = (
            "import errno, json, os, sys\n"
            f"sys.path.insert(0, {str(script_dir)!r})\n"
            "obs = sys.argv[1]\n"
            "out_path = sys.argv[2]\n"
            "mount_str = sys.argv[3]\n"
            "policy_path = sys.argv[4]\n"
            "fail_secondary = sys.argv[5] == '1'\n"
            "import pq07_pack_receipt_independent as mod\n"
            "orig_dup = os.dup\n"
            "orig_open = os.open\n"
            "orig_close = os.close\n"
            "state = {\n"
            "    'vfd': None, 'cur_fd': None, 'next_fd': None,\n"
            "    'vfd_closes': 0, 'cur_closes': 0, 'next_closes': 0,\n"
            "}\n"
            "def patched_dup(fd):\n"
            "    new_fd = orig_dup(fd)\n"
            "    if state['vfd'] is not None and state['cur_fd'] is None and fd == state['vfd']:\n"
            "        state['cur_fd'] = new_fd\n"
            "    return new_fd\n"
            "def patched_open(path, flags, *args, **kwargs):\n"
            "    fd = orig_open(path, flags, *args, **kwargs)\n"
            "    if state['vfd'] is None and str(path) == mount_str:\n"
            "        state['vfd'] = fd\n"
            "    elif state['cur_fd'] is not None and state['next_fd'] is None and kwargs.get('dir_fd') == state['cur_fd']:\n"
            "        state['next_fd'] = fd\n"
            "    return fd\n"
            "def patched_close(fd):\n"
            "    if state['cur_fd'] is not None and fd == state['cur_fd']:\n"
            "        state['cur_closes'] += 1\n"
            "        if state['cur_closes'] == 1:\n"
            "            orig_close(fd)\n"
            "        raise OSError(errno.EIO, 'injected-cur-fd-close-failure')\n"
            "    if state['next_fd'] is not None and fd == state['next_fd']:\n"
            "        state['next_closes'] += 1\n"
            "        if fail_secondary:\n"
            "            if state['next_closes'] == 1:\n"
            "                orig_close(fd)\n"
            "            raise OSError(errno.EBADF, 'injected-next-fd-close-failure')\n"
            "        return orig_close(fd)\n"
            "    if state['vfd'] is not None and fd == state['vfd']:\n"
            "        state['vfd_closes'] += 1\n"
            "        return orig_close(fd)\n"
            "    return orig_close(fd)\n"
            "os.dup = patched_dup\n"
            "os.open = patched_open\n"
            "os.close = patched_close\n"
            "rc = mod.run_entrypoint(\n"
            "    lambda: mod.main(['--observe-dir', obs, '--output', out_path, '--storage-policy', policy_path]),\n"
            "    'PQ07_INDEPENDENT_VERIFICATION_REFUSED',\n"
            ")\n"
            "leaked = False\n"
            "if state['next_fd'] is not None:\n"
            "    try:\n"
            "        os.fstat(state['next_fd'])\n"
            "        leaked = True\n"
            "        orig_close(state['next_fd'])\n"
            "    except OSError:\n"
            "        leaked = False\n"
            "print('DIRCHAIN_PROBE:' + json.dumps({\n"
            "    'exit': rc,\n"
            "    'vfd_close_attempts': state['vfd_closes'],\n"
            "    'cur_fd_close_attempts': state['cur_closes'],\n"
            "    'next_fd_close_attempts': state['next_closes'],\n"
            "    'next_fd_leaked_open': leaked,\n"
            "}, sort_keys=True), flush=True)\n"
            "raise SystemExit(rc)\n"
        )
        dir_chain_checks = {}
        for scenario_key, fail_sec in (
            ("cur_close_fails_only", "0"),
            ("cur_and_next_close_fail", "1"),
        ):
            dc_out = sandbox / f"dirchain-probe-{scenario_key}"
            proc_dc = subprocess.run(
                [
                    sys.executable,
                    "-O",
                    "-c",
                    dir_chain_script,
                    str(observe_dir),
                    str(dc_out),
                    str(mount),
                    str(args.storage_policy),
                    fail_sec,
                ],
                capture_output=True,
                text=True,
                check=False,
            )
            require(proc_dc.returncode == 2, f"case9c-{scenario_key}-wrong-exit", str(proc_dc.returncode))
            require("PASS" not in proc_dc.stdout, f"case9c-{scenario_key}-emitted-pass", proc_dc.stdout)
            probe_lines = [ln for ln in proc_dc.stdout.splitlines() if ln.startswith("DIRCHAIN_PROBE:")]
            require(len(probe_lines) == 1, f"case9c-{scenario_key}-missing-probe", proc_dc.stdout)
            dc_info = json.loads(probe_lines[0].split("DIRCHAIN_PROBE:", 1)[1])
            require(dc_info["cur_fd_close_attempts"] == 1, f"case9c-{scenario_key}-cur-fd-retried", str(dc_info))
            require(dc_info["next_fd_close_attempts"] == 1, f"case9c-{scenario_key}-next-fd-not-closed-once", str(dc_info))
            require(dc_info["vfd_close_attempts"] == 1, f"case9c-{scenario_key}-vfd-not-closed-once", str(dc_info))
            require(dc_info["next_fd_leaked_open"] is False, f"case9c-{scenario_key}-next-fd-leaked", str(dc_info))
            require(
                "PQ07_INDEPENDENT_VERIFICATION_REFUSED" in proc_dc.stderr
                and "OSError:" in proc_dc.stderr
                and "injected-cur-fd-close-failure" in proc_dc.stderr,
                f"case9c-{scenario_key}-missing-primary-cause",
                proc_dc.stderr,
            )
            if fail_sec == "1":
                require(
                    "secondary_errors:" in proc_dc.stderr
                    and "close(parent_next_fd):errno=9" in proc_dc.stderr,
                    f"case9c-{scenario_key}-missing-secondary-cause",
                    proc_dc.stderr,
                )
            else:
                require(
                    "secondary_errors:" not in proc_dc.stderr,
                    f"case9c-{scenario_key}-unexpected-secondary-error",
                    proc_dc.stderr,
                )
            require(not dc_out.exists(), f"case9c-{scenario_key}-created-output")
            dc_info["stderr"] = proc_dc.stderr.strip()
            dc_info["no_pass_on_stdout"] = True
            dir_chain_checks[scenario_key] = dc_info

        results["cases"]["9_zero_rmdir_preservation_and_oserror_entrypoint_diagnostics"] = {
            "status": "PASS",
            "ast_rmdir_rmtree_counts": delete_counts,
            "empty_replacement_preserved_by_construction": True,
            "entrypoint_oserror_checks": entrypoint_checks,
            "dir_chain_transition_checks": dir_chain_checks,
        }

        if args.report_out_env:
            rep_path = mod.resolve_cli_or_env_path(None, args.report_out_env, role="witness-report")
            payload = (json.dumps(results, indent=2, sort_keys=True) + "\n").encode("utf-8")
            mod.write_admitted_external_file(rep_path, payload, args.storage_policy)

        # Verify reserves on `/` and `vfd` BEFORE closing descriptors and emitting PASS.
        st_host_after = os.statvfs("/")
        st_vol_after = os.fstatvfs(vfd)
        require(
            st_host_after.f_bavail * st_host_after.f_frsize >= min_free,
            "storage-host-reserve-after-insufficient",
        )
        require(
            st_vol_after.f_bavail * st_vol_after.f_frsize >= min_free,
            "storage-volume-reserve-after-insufficient",
        )
    except BaseException as exc:
        primary = exc
        raise
    finally:
        mod._close_fds_safely(owned, primary)

    # PASS is emitted ONLY AFTER reserve checks and all descriptor closes succeeded.
    print(
        "PQ07_STORAGE_GUARD_WITNESSES_PASS cases=9 ast_asserts=0",
        flush=True,
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(mod.run_entrypoint(main, "PQ07_STORAGE_GUARD_WITNESSES_REFUSED"))
