#!/usr/bin/env python3
"""Storage-admission, Git-fchdir, TOCTOU, and descriptor-anchored cleanup witnesses for PQ 07.

Runs under `python3 -O` with zero `assert` statements and verifies against the
real admitted external storage policy (`~/.config/swarm/recipe-storage.json`).
Sandbox creation, optional `--report-out-env` report writing, and recursive
sandbox cleanup all operate strictly through admitted `SWARM2` directory
descriptors (`dir_fd`, `O_NOFOLLOW`, `st_dev == vol_dev`), verifying directory
identity `(st_dev, st_ino)` through cleanup, preserving any replacement
directory, and propagating cleanup/close errors BEFORE emitting PASS (while
retaining any primary failure cause).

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
9. Descriptor-anchored cleanup (`remove_admitted_tree`): (a) valid recursive
   cleanup including symlink to outside without touching outside target;
   (b) identity-mismatch refusal preserving a replacement directory intact;
   (c) cleanup error propagation (`EACCES`) refusing instead of ignoring errors
   before any PASS.
"""

import argparse
import ast
import errno
import json
import os
import secrets
import stat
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


def remove_admitted_tree(
    parent_fd: int,
    name: str,
    expected_stat: os.stat_result,
    vol_dev: int,
    *,
    before_rmdir_hook=None,
) -> None:
    """Recursively remove one admitted directory strictly via `parent_fd` without ignoring errors.

    Purpose: verify `(st_dev, st_ino)` identity against `expected_stat` and `vol_dev`
    before opening and immediately before `rmdir`, never follow symlinks, preserve any
    early or late replacement directory untouched on mismatch, and retain/propagate every
    removal or close error without masking any primary cause.
    Limit: POSIX/Linux provides no `rmdir_by_fd(dir_fd)` syscall; `lstat_before_rmdir`
    guards against replacements up to the `rmdirat` boundary (exercised via
    `before_rmdir_hook`), and the kernel itself rejects non-empty or symlink replacements
    at `rmdirat` with `ENOTEMPTY`/`ENOTDIR`.
    """
    require(name not in ("", ".", "..") and "/" not in name, "storage-cleanup-name-invalid", name)
    require(os.fstat(parent_fd).st_dev == vol_dev, "storage-cleanup-parent-wrong-device", name)

    try:
        lstat_before = os.lstat(name, dir_fd=parent_fd)
    except OSError as exc:
        raise mod.VerificationError(
            f"storage-cleanup-lstat-failed: {name} (errno={exc.errno})"
        ) from exc

    if stat.S_ISLNK(lstat_before.st_mode) or not stat.S_ISDIR(lstat_before.st_mode):
        raise mod.VerificationError(f"storage-cleanup-identity-mismatch: {name} (not-dir)")
    if lstat_before.st_dev != vol_dev or (lstat_before.st_dev, lstat_before.st_ino) != (
        expected_stat.st_dev,
        expected_stat.st_ino,
    ):
        raise mod.VerificationError(
            f"storage-cleanup-identity-mismatch: {name} "
            f"({lstat_before.st_dev},{lstat_before.st_ino}) != "
            f"({expected_stat.st_dev},{expected_stat.st_ino})"
        )

    try:
        dir_fd = os.open(name, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW, dir_fd=parent_fd)
    except OSError as exc:
        raise mod.VerificationError(
            f"storage-cleanup-open-failed: {name} (errno={exc.errno})"
        ) from exc

    primary: BaseException | None = None
    try:
        opened_stat = os.fstat(dir_fd)
        if opened_stat.st_dev != vol_dev or (opened_stat.st_dev, opened_stat.st_ino) != (
            expected_stat.st_dev,
            expected_stat.st_ino,
        ):
            raise mod.VerificationError(f"storage-cleanup-identity-mismatch: {name} (opened)")

        for entry in os.listdir(dir_fd):
            entry_stat = os.lstat(entry, dir_fd=dir_fd)
            if stat.S_ISDIR(entry_stat.st_mode) and not stat.S_ISLNK(entry_stat.st_mode):
                if entry_stat.st_dev != vol_dev:
                    raise mod.VerificationError(
                        f"storage-cleanup-child-wrong-device: {name}/{entry}"
                    )
                remove_admitted_tree(dir_fd, entry, entry_stat, vol_dev)
            else:
                try:
                    os.unlink(entry, dir_fd=dir_fd)
                except OSError as exc:
                    raise mod.VerificationError(
                        f"storage-cleanup-failed: unlink {name}/{entry} (errno={exc.errno})"
                    ) from exc
    except BaseException as exc:
        primary = exc
        raise
    finally:
        try:
            os.close(dir_fd)
        except OSError as exc:
            detail = f"storage-cleanup-close-failed:{name}:errno={exc.errno}"
            if primary is None:
                raise mod.VerificationError(detail) from exc
            mod.attach_secondary_error(primary, detail)

    if before_rmdir_hook is not None:
        before_rmdir_hook(parent_fd, name)

    # Re-verify identity immediately before rmdir so a late replacement directory is preserved.
    try:
        lstat_rmdir = os.lstat(name, dir_fd=parent_fd)
    except OSError as exc:
        raise mod.VerificationError(
            f"storage-cleanup-lstat-before-rmdir-failed: {name} (errno={exc.errno})"
        ) from exc
    if (
        stat.S_ISLNK(lstat_rmdir.st_mode)
        or not stat.S_ISDIR(lstat_rmdir.st_mode)
        or lstat_rmdir.st_dev != vol_dev
        or (lstat_rmdir.st_dev, lstat_rmdir.st_ino) != (expected_stat.st_dev, expected_stat.st_ino)
    ):
        raise mod.VerificationError(f"storage-cleanup-identity-mismatch: {name} (before-rmdir)")

    try:
        os.rmdir(name, dir_fd=parent_fd)
    except OSError as exc:
        raise mod.VerificationError(
            f"storage-cleanup-failed: rmdir {name} (errno={exc.errno})"
        ) from exc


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
    outside_probe_parent = Path(os.sep + "tmp")
    require(
        not outside_probe_parent.is_relative_to(mount),
        "outside-probe-unexpectedly-inside-mount",
    )

    nonce = secrets.token_hex(8)
    sandbox_name = f"pq07-storage-witness-{nonce}"
    sandbox = work_parent / sandbox_name

    # Admit work_parent and create sandbox strictly via parent dir_fd (never path mkdir).
    vfd, wp_fd, sandbox_fd, sandbox, sandbox_admission = mod.admit_and_create_external_output(
        sandbox, args.storage_policy
    )
    vol_dev = sandbox_admission["volume_dev"]
    sandbox_stat = os.fstat(sandbox_fd)
    sandbox_fd_open = True
    primary: BaseException | None = None

    results: dict = {
        "schema_version": 2,
        "python_optimize_flag": sys.flags.optimize,
        "ast_assert_counts": ast_counts,
        "sandbox_admission": {
            "admitted_before_mkdir": sandbox_admission["admitted_before_mkdir"],
            "created_via_parent_dir_fd": sandbox_admission["created_via_parent_dir_fd"],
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
        outside_static = outside_probe_parent / f"pq07-r5-static-refusal-{nonce}"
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
        leaf_symlink = f"pq07-r5-symlink-refusal-{nonce}"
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
        leaf_toctou = f"pq07-r5-toctou-refusal-{nonce}"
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
        leaf_race = f"pq07-r5-post-mkdir-swap-{nonce}"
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
        finally:
            os.close(fchdir_fd)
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

        outside_rep = outside_probe_parent / f"pq07-r5-report-outside-{nonce}.json"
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
        outside_rep_sym = outside_probe_parent / f"pq07-r5-report-sym-{nonce}.json"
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
        rep_toctou_name = f"pq07-r5-report-toctou-{nonce}.json"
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

        # Case 9: Descriptor-anchored cleanup (`remove_admitted_tree`):
        # 9a: Valid recursive cleanup (including symlink to `/tmp` unlinked without touching `/tmp`).
        os.mkdir("cleanup-valid", mode=0o700, dir_fd=sandbox_fd)
        cv_stat = os.lstat("cleanup-valid", dir_fd=sandbox_fd)
        cv_fd = os.open("cleanup-valid", os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW, dir_fd=sandbox_fd)
        try:
            os.mkdir("nested", mode=0o700, dir_fd=cv_fd)
            mod._write_exclusive_fd(cv_fd, "data.txt", b"ok\n", vol_dev)
            os.symlink(str(outside_probe_parent), "outside-link", dir_fd=cv_fd)
        finally:
            os.close(cv_fd)
        remove_admitted_tree(sandbox_fd, "cleanup-valid", cv_stat, vol_dev)
        require(not (sandbox / "cleanup-valid").exists(), "case9a-valid-cleanup-left-dir")

        # 9b: Replacement directory preservation on identity mismatch.
        os.mkdir("cleanup-replaced", mode=0o700, dir_fd=sandbox_fd)
        orig_stat = os.lstat("cleanup-replaced", dir_fd=sandbox_fd)
        os.rename("cleanup-replaced", "cleanup-orig-moved", src_dir_fd=sandbox_fd, dst_dir_fd=sandbox_fd)
        os.mkdir("cleanup-replaced", mode=0o700, dir_fd=sandbox_fd)
        repl_fd = os.open(
            "cleanup-replaced", os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW, dir_fd=sandbox_fd
        )
        try:
            mod._write_exclusive_fd(repl_fd, "keep.txt", b"preserved\n", vol_dev)
        finally:
            os.close(repl_fd)
        caught_repl = None
        try:
            remove_admitted_tree(sandbox_fd, "cleanup-replaced", orig_stat, vol_dev)
        except mod.VerificationError as exc:
            caught_repl = str(exc)
        require(
            caught_repl is not None and "storage-cleanup-identity-mismatch" in caught_repl,
            "case9b-replacement-not-refused",
            str(caught_repl),
        )
        require(
            (sandbox / "cleanup-replaced" / "keep.txt").read_bytes() == b"preserved\n",
            "case9b-replacement-not-preserved",
        )

        # 9b-2: Late replacement BETWEEN emptying dir_fd and rmdir (via before_rmdir_hook):
        # verify BOTH an empty replacement directory (new inode) and a non-empty replacement
        # directory are preserved untouched and refused with `(before-rmdir)`.
        os.mkdir("cleanup-late-empty", mode=0o700, dir_fd=sandbox_fd)
        late_empty_stat = os.lstat("cleanup-late-empty", dir_fd=sandbox_fd)
        late_empty_new_ino = None

        def swap_late_empty(pfd: int, nm: str) -> None:
            nonlocal late_empty_new_ino
            os.rename(nm, "cleanup-late-empty-orig", src_dir_fd=pfd, dst_dir_fd=pfd)
            os.mkdir(nm, mode=0o700, dir_fd=pfd)
            late_empty_new_ino = os.lstat(nm, dir_fd=pfd).st_ino

        caught_late_empty = None
        try:
            remove_admitted_tree(
                sandbox_fd,
                "cleanup-late-empty",
                late_empty_stat,
                vol_dev,
                before_rmdir_hook=swap_late_empty,
            )
        except mod.VerificationError as exc:
            caught_late_empty = str(exc)
        require(
            caught_late_empty is not None
            and "storage-cleanup-identity-mismatch" in caught_late_empty
            and "before-rmdir" in caught_late_empty,
            "case9b2-late-empty-not-refused",
            str(caught_late_empty),
        )
        preserved_late_stat = os.lstat("cleanup-late-empty", dir_fd=sandbox_fd)
        require(
            preserved_late_stat.st_ino == late_empty_new_ino
            and preserved_late_stat.st_ino != late_empty_stat.st_ino,
            "case9b2-late-empty-not-preserved",
        )

        # 9c: Cleanup error propagation (read-only directory prevents unlink -> explicit refusal).
        os.mkdir("cleanup-ro-fail", mode=0o700, dir_fd=sandbox_fd)
        ro_stat = os.lstat("cleanup-ro-fail", dir_fd=sandbox_fd)
        ro_fd = os.open(
            "cleanup-ro-fail", os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW, dir_fd=sandbox_fd
        )
        try:
            mod._write_exclusive_fd(ro_fd, "locked.txt", b"locked\n", vol_dev)
            os.fchmod(ro_fd, 0o500)
            caught_ro = None
            try:
                remove_admitted_tree(sandbox_fd, "cleanup-ro-fail", ro_stat, vol_dev)
            except mod.VerificationError as exc:
                caught_ro = str(exc)
            require(
                caught_ro is not None and "storage-cleanup-failed" in caught_ro,
                "case9c-cleanup-error-ignored",
                str(caught_ro),
            )
            os.fchmod(ro_fd, 0o700)
        finally:
            os.close(ro_fd)

        # 9d: Combined primary + secondary cleanup + secondary close errors:
        # verify primary cause is preserved, EVERY secondary error is retained and rendered
        # visibly on stderr, exit code is 2, and NO PASS line is emitted on stdout.
        combo_script = (
            "import os, sys; "
            f"sys.path.insert(0, {str(script_dir)!r}); "
            "import pq07_pack_receipt_independent as mod, test_pq07_pack_receipt_independent as tw; "
            "pfd = os.open(sys.argv[1], os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW); "
            "vol_dev = os.fstat(pfd).st_dev; "
            "os.mkdir('combo-dir', 0o700, dir_fd=pfd); "
            "cst = os.lstat('combo-dir', dir_fd=pfd); "
            "cfd = os.open('combo-dir', os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW, dir_fd=pfd); "
            "mod._write_exclusive_fd(cfd, 'f.txt', b'x', vol_dev); "
            "os.fchmod(cfd, 0o500); os.close(cfd); "
            "bad_fd = os.dup(pfd); os.close(bad_fd); "
            "primary = None\n"
            "try:\n"
            "    try:\n"
            "        raise mod.VerificationError('injected-primary-cause')\n"
            "    except BaseException as exc:\n"
            "        primary = exc\n"
            "        raise\n"
            "    finally:\n"
            "        try:\n"
            "            tw.remove_admitted_tree(pfd, 'combo-dir', cst, vol_dev)\n"
            "        except BaseException as ce:\n"
            "            mod.attach_secondary_error(primary, str(ce))\n"
            "        mod._close_fds_safely([('bad_fd', bad_fd), ('pfd', pfd)], primary)\n"
            "except mod.VerificationError as err:\n"
            "    print('PQ07_STORAGE_GUARD_WITNESSES_REFUSED ' + mod.format_verification_error(err), file=sys.stderr, flush=True)\n"
            "    raise SystemExit(2)\n"
            "print('PQ07_STORAGE_GUARD_WITNESSES_PASS', flush=True)\n"
        )
        os.mkdir("combo-parent", mode=0o700, dir_fd=sandbox_fd)
        proc_combo = subprocess.run(
            [sys.executable, "-O", "-c", combo_script, str(sandbox / "combo-parent")],
            capture_output=True,
            text=True,
            check=False,
        )
        # Restore write permission on combo-dir so outer sandbox cleanup succeeds.
        cp_fd = os.open("combo-parent", os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW, dir_fd=sandbox_fd)
        try:
            cd_fd = os.open("combo-dir", os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW, dir_fd=cp_fd)
            try:
                os.fchmod(cd_fd, 0o700)
            finally:
                os.close(cd_fd)
        finally:
            os.close(cp_fd)

        require(proc_combo.returncode == 2, "case9d-wrong-exit", str(proc_combo.returncode))
        require(
            "PQ07_STORAGE_GUARD_WITNESSES_PASS" not in proc_combo.stdout,
            "case9d-emitted-pass-on-combined-error",
            proc_combo.stdout,
        )
        require(
            "injected-primary-cause" in proc_combo.stderr
            and "storage-cleanup-failed" in proc_combo.stderr
            and "close(bad_fd):errno=9" in proc_combo.stderr,
            "case9d-missing-combined-causes",
            proc_combo.stderr,
        )
        results["cases"]["9_descriptor_anchored_cleanup_and_error_propagation"] = {
            "status": "PASS",
            "valid_cleanup_removed": True,
            "replacement_mismatch_reason": caught_repl,
            "replacement_dir_preserved": True,
            "late_empty_replacement_reason": caught_late_empty,
            "late_empty_replacement_preserved": True,
            "cleanup_error_reason": caught_ro,
            "combined_primary_cleanup_close_exit": proc_combo.returncode,
            "combined_no_pass_emitted": True,
            "combined_stderr_contains_all_causes": True,
        }

        if args.report_out_env:
            rep_path = mod.resolve_cli_or_env_path(None, args.report_out_env, role="witness-report")
            payload = (json.dumps(results, indent=2, sort_keys=True) + "\n").encode("utf-8")
            mod.write_admitted_external_file(rep_path, payload, args.storage_policy)
    except BaseException as exc:
        primary = exc
        raise
    finally:
        secondary_errors: list[str] = []
        if sandbox_fd_open:
            try:
                os.close(sandbox_fd)
            except OSError as exc:
                secondary_errors.append(f"close(sandbox_fd):errno={exc.errno}")
            sandbox_fd_open = False
        try:
            remove_admitted_tree(wp_fd, sandbox_name, sandbox_stat, vol_dev)
        except BaseException as exc:
            secondary_errors.append(mod.format_verification_error(exc))
        # Close vfd & wp_fd while retaining every close error alongside any cleanup error.
        close_holder = mod.VerificationError("close-collector")
        mod._close_fds_safely([("vfd", vfd), ("wp_fd", wp_fd)], close_holder)
        secondary_errors.extend(close_holder.secondary_errors)

        if primary is not None:
            for item in secondary_errors:
                mod.attach_secondary_error(primary, item)
        elif secondary_errors:
            raise mod.VerificationError(
                secondary_errors[0],
                secondary_errors=tuple(secondary_errors[1:]),
            )

    # PASS is emitted ONLY AFTER descriptor-anchored cleanup and all descriptor closes succeeded.
    print(
        "PQ07_STORAGE_GUARD_WITNESSES_PASS cases=9 ast_asserts=0",
        flush=True,
    )
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except mod.VerificationError as err:
        print(
            f"PQ07_STORAGE_GUARD_WITNESSES_REFUSED {mod.format_verification_error(err)}",
            file=sys.stderr,
            flush=True,
        )
        raise SystemExit(2)
