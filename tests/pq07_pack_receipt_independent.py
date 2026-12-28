#!/usr/bin/env python3
"""Independent Python SHA3-512 verifier for Swarm PQ 07 (PAEA Git pack receipts).

Verifies without reusing any Rust crate and without Python `assert` statements
(all checks remain active under `python3 -O` / `-OO`):
1. Pre-write external storage admission against `~/.config/swarm/recipe-storage.json`
   (mountpoint, ext4, rw, UUID, MAJ:MIN, distinct device from `/`, >= 10 GiB reserve
   on both host `/` and external volume, no symlink traversal). Both the observed
   directory and the output parent directory are opened component-by-component from
   the admitted volume descriptor (`O_RDONLY | O_DIRECTORY | O_NOFOLLOW`) and checked
   against the admitted device BEFORE any filesystem creation. The output directory
   itself is created exclusively via `os.mkdir(leaf, 0o700, dir_fd=parent_fd)` after
   re-verifying that the pathname still binds to the admitted parent `(st_dev, st_ino)`.
   Volume, parent, output, scratch, and observed descriptors stay open through fsync
   and descriptor-anchored final readback, and descriptor close failures propagate.
2. Independent known-answer vectors (empty pack, binary+NUL pack, >128 KiB
   multi-block file streaming vs single-shot vs Rust KAT vector, 1-byte tamper
   sensitivity in block 2, domain separation from raw SHA3-512).
3. Real Git pack streaming for both `sha1` (40-hex OID) and `sha256` (64-hex OID)
   object formats with unchanged `for-each-ref` and `index-pack` refusal on
   1-byte corruption and truncation.
4. Exact cross-check of the CLI (`paea-transfer-result`) and HTTP
   (`paea-git-call-result`, `call="transfer"`, `outcome="prepared"`) JSON receipts
   against the raw `candidate.pack` bytes observed via `observe_fd`.

Invocation contract (compatible with `tools/verification/recipe.py` which only
expands `{root}`):
- Pass either `--observe-dir <ABS_PATH>` or `--observe-dir-env <ENV_NAME>` (never both).
- Pass either `--output <ABS_PATH>` or `--output-env <ENV_NAME>` (never both).
- Missing, empty, ambiguous, non-canonical, or unresolved `{...}` placeholder paths
  refuse with exit code 2 before any filesystem write.
"""

import argparse
import errno
import hashlib
import json
import os
import re
import stat
import subprocess
import sys
from pathlib import Path

DOMAIN_LABEL = "SWARM-PAEA-GIT-PACK-V2"
DOMAIN_PREFIX = b"SWARM-PAEA-GIT-PACK-V2\x00"
VERIFIER_VERSION = "pq07-independent-verifier-v2"
CHUNK_BYTES = 65536
HEX128_RE = re.compile(r"^[0-9a-f]{128}$")
OID_RE = re.compile(r"^(?:[0-9a-f]{40}|[0-9a-f]{64})$")
MULTIBLOCK_LEN = CHUNK_BYTES * 2 + 137
EXPECTED_EMPTY_HEX = (
    "cd79716f8c7c5a76b27faeff763a28daed7afe464daa64644ab5b47f63ea4d37"
    "967b723bcc200ae872beb9e464ab170e87e7e8f05417bb0fc62ca75df13563fe"
)
EXPECTED_SAMPLE_HEX = (
    "b77ab7dee0a40b9d37f6f127c90d46b703a807e7c311dad39767e87179163095"
    "3edbc0efa347132469eb064ac147deffc93d52ae7024673b0842b407b4370aab"
)
EXPECTED_MULTIBLOCK_HEX = (
    "fd307129b5879ab4fece9e9108b629ba02e61b0882af5ebe6cfd4765dadd398a"
    "9f20e03643e178021dfb95f259897a7ce8a5bb5243fbd3aeea947896aba3c1bf"
)
MIN_RESERVE_FLOOR_BYTES = 10 * 1024**3


class VerificationError(RuntimeError):
    """Explicit non-disableable verification failure (unaffected by `python3 -O`).

    Retains optional `secondary_errors` (cleanup/close failures occurring while
    unwinding a primary failure) so neither primary nor secondary causes are lost.
    """

    def __init__(self, message: str, *, secondary_errors: tuple[str, ...] = ()) -> None:
        super().__init__(message)
        self.secondary_errors: tuple[str, ...] = tuple(secondary_errors)

    def __str__(self) -> str:
        base = super().__str__()
        if self.secondary_errors:
            return f"{base} [secondary_errors: {'; '.join(self.secondary_errors)}]"
        return base


def attach_secondary_error(exc: BaseException, detail: str) -> None:
    """Attach a secondary close/cleanup failure onto `exc` without replacing its primary cause."""
    existing = tuple(getattr(exc, "secondary_errors", ()))
    exc.secondary_errors = existing + (detail,)


def format_verification_error(exc: BaseException) -> str:
    """Render primary cause plus any retained secondary close/cleanup errors safely."""
    if isinstance(exc, VerificationError):
        return str(exc)
    secondary = tuple(getattr(exc, "secondary_errors", ()))
    if secondary:
        return f"{exc} [secondary_errors: {'; '.join(secondary)}]"
    return str(exc)


def require(condition: bool, code: str, detail: str = "") -> None:
    """Enforce an invariant unconditionally, even under `python3 -O` / `-OO`."""
    if not condition:
        msg = f"{code}: {detail}" if detail else code
        raise VerificationError(msg)


def _close_fds_safely(fds: list[tuple[str, int]], primary_exc: BaseException | None) -> None:
    """Close owned descriptors explicitly; preserve primary errors AND retain secondary close errors."""
    close_errors: list[str] = []
    for label, fd in reversed(fds):
        try:
            os.close(fd)
        except OSError as exc:
            close_errors.append(f"close({label}):errno={exc.errno}")
    if close_errors:
        if primary_exc is None:
            raise VerificationError(
                "storage-descriptor-close-failed: " + close_errors[0],
                secondary_errors=tuple(close_errors[1:]),
            )
        for item in close_errors:
            attach_secondary_error(primary_exc, item)


def resolve_cli_or_env_path(
    direct: str | None,
    env_name: str | None,
    *,
    role: str,
) -> Path:
    """Resolve one explicit absolute path from either a direct CLI flag or an env var.

    Purpose: allow `tools/verification/recipe.py` (which only substitutes `{root}`)
    to wire operator-admitted external paths via `--observe-dir-env` / `--output-env`
    without hardcoded workstation paths or unresolved `{...}` templates.
    Refuses missing, empty, conflicting, or template-placeholder values before any IO.
    """
    require(
        (direct is not None) ^ (env_name is not None),
        f"{role}-source-invalid",
        "provide exactly one of direct path or env var name",
    )
    if env_name is not None:
        require(
            bool(env_name) and "=" not in env_name and "\x00" not in env_name,
            f"{role}-env-name-invalid",
            env_name,
        )
        raw = os.environ.get(env_name, "")
        require(bool(raw), f"{role}-env-unset", env_name)
    else:
        raw = direct or ""
        require(bool(raw), f"{role}-path-empty")
    require(
        "{" not in raw and "}" not in raw,
        f"{role}-placeholder-unresolved",
        raw,
    )
    require("\x00" not in raw, f"{role}-nul-byte")
    path = Path(raw)
    require(
        path.is_absolute() and raw == os.path.normpath(raw) and not raw.startswith("//"),
        f"storage-{role}-path-noncanonical",
        raw,
    )
    return path


def load_storage_policy(policy_path: Path) -> dict:
    """Load and validate `~/.config/swarm/recipe-storage.json` before any write."""
    require(policy_path.is_file(), "storage-policy-missing", str(policy_path))
    data = json.loads(policy_path.read_text(encoding="utf-8"))
    require(isinstance(data, dict), "storage-policy-invalid")
    require(data.get("schema_version") == 1, "storage-policy-schema")
    mountpoint = data.get("mountpoint")
    uuid = data.get("uuid")
    fstype = data.get("fstype")
    min_free = data.get("minimum_free_bytes")
    require(
        isinstance(mountpoint, str)
        and mountpoint.startswith("/")
        and os.path.normpath(mountpoint) == mountpoint,
        "storage-policy-mountpoint",
    )
    require(isinstance(uuid, str) and len(uuid) >= 8, "storage-policy-uuid")
    require(fstype == "ext4", "storage-policy-fstype", str(fstype))
    require(
        isinstance(min_free, int) and min_free >= MIN_RESERVE_FLOOR_BYTES,
        "storage-policy-reserve",
        str(min_free),
    )
    return data


def _open_admitted_volume(policy_path: Path) -> tuple[int, Path, os.stat_result, dict]:
    """Open the admitted external mountpoint with `O_NOFOLLOW` and verify findmnt/reserves."""
    policy = load_storage_policy(policy_path)
    mount = Path(policy["mountpoint"])
    try:
        vfd = os.open(str(mount), os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW)
    except OSError as exc:
        raise VerificationError(f"storage-mount-unavailable: {mount} (errno={exc.errno})") from exc
    try:
        mnt_line = subprocess.check_output(
            ["findmnt", "-r", "-n", "-o", "TARGET,FSTYPE,OPTIONS,UUID,MAJ:MIN", str(mount)],
            text=True,
        ).strip()
        parts = mnt_line.split()
        require(len(parts) >= 5, "storage-findmnt-invalid", mnt_line)
        mnt_target, mnt_fstype, mnt_opts, mnt_uuid, mnt_maj_min = parts[:5]
        require(mnt_target == str(mount), "storage-mount-target-mismatch", mnt_line)
        require(mnt_fstype == policy["fstype"], "storage-mount-fstype-mismatch", mnt_line)
        require("rw" in mnt_opts.split(","), "storage-mount-not-rw", mnt_line)
        require(mnt_uuid == policy["uuid"], "storage-mount-uuid-mismatch", mnt_line)

        root_stat = os.stat("/")
        vol_stat = os.fstat(vfd)
        require(vol_stat.st_dev != root_stat.st_dev, "storage-volume-same-device-as-root")
        observed_maj_min = f"{os.major(vol_stat.st_dev)}:{os.minor(vol_stat.st_dev)}"
        require(
            observed_maj_min == mnt_maj_min,
            "storage-mount-device-mismatch",
            f"{observed_maj_min} != {mnt_maj_min}",
        )

        st_host = os.statvfs("/")
        st_vol = os.fstatvfs(vfd)
        host_free = st_host.f_bavail * st_host.f_frsize
        vol_free = st_vol.f_bavail * st_vol.f_frsize
        min_free = policy["minimum_free_bytes"]
        require(host_free >= min_free, "storage-host-reserve-insufficient", str(host_free))
        require(vol_free >= min_free, "storage-volume-reserve-insufficient", str(vol_free))

        info = {
            "mountpoint": mnt_target,
            "fstype": mnt_fstype,
            "uuid": mnt_uuid,
            "maj_min": observed_maj_min,
            "rw": True,
            "volume_dev": vol_stat.st_dev,
            "host_free_bytes_before": host_free,
            "volume_free_bytes_before": vol_free,
            "minimum_free_bytes": min_free,
        }
        return vfd, mount, vol_stat, info
    except BaseException as exc:
        _close_fds_safely([("vfd", vfd)], exc)
        raise


def _open_verified_dir_chain(
    vfd: int,
    vol_dev: int,
    mount: Path,
    rel_parts: tuple[str, ...],
    *,
    role: str,
) -> tuple[int, os.stat_result]:
    """Walk `rel_parts` strictly via `dir_fd` + `O_NOFOLLOW` from `vfd` and check `st_dev`.

    Refuses symlinks (`ELOOP`), missing directories (`ENOENT`), non-directories (`ENOTDIR`),
    and any mountpoint crossing (`st_dev != vol_dev`) before returning an owned directory fd.
    Ownership of each intermediate descriptor is relinquished before `os.close(prev_fd)` so a
    failed close is never retried and `next_fd` is closed exactly once via `_close_fds_safely`
    with both primary and any secondary close errors preserved.
    """
    cur_fd: int | None = os.dup(vfd)
    try:
        cur_stat = os.fstat(cur_fd)
        require(cur_stat.st_dev == vol_dev, f"storage-{role}-wrong-device", str(mount))
        walked = mount
        for part in rel_parts:
            require(part not in ("", ".", ".."), f"storage-{role}-component-invalid", part)
            walked = walked / part
            try:
                next_fd = os.open(
                    part,
                    os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW,
                    dir_fd=cur_fd,
                )
            except OSError as exc:
                if exc.errno == errno.ELOOP:
                    raise VerificationError(f"storage-{role}-symlink: {walked}") from exc
                if exc.errno == errno.ENOTDIR:
                    try:
                        if stat.S_ISLNK(os.lstat(part, dir_fd=cur_fd).st_mode):
                            raise VerificationError(f"storage-{role}-symlink: {walked}") from exc
                    except OSError:
                        pass
                    raise VerificationError(f"storage-{role}-not-directory: {walked}") from exc
                if exc.errno == errno.ENOENT:
                    raise VerificationError(f"storage-{role}-missing: {walked}") from exc
                raise VerificationError(
                    f"storage-{role}-open-failed: {walked} (errno={exc.errno})"
                ) from exc
            try:
                next_stat = os.fstat(next_fd)
                require(next_stat.st_dev == vol_dev, f"storage-{role}-wrong-device", str(walked))
            except BaseException as exc:
                _close_fds_safely([(f"{role}_next_fd", next_fd)], exc)
                raise
            prev_fd = cur_fd
            cur_fd = None
            try:
                os.close(prev_fd)
            except BaseException as exc:
                _close_fds_safely([(f"{role}_next_fd", next_fd)], exc)
                raise
            cur_fd = next_fd
            cur_stat = next_stat
        return cur_fd, cur_stat
    except BaseException as exc:
        if cur_fd is not None:
            _close_fds_safely([(f"{role}_cur_fd", cur_fd)], exc)
        raise


def _verify_path_still_bound_to_fd(
    vfd: int,
    vol_dev: int,
    mount: Path,
    rel_parts: tuple[str, ...],
    expected_stat: os.stat_result,
    *,
    role: str,
) -> None:
    """Re-walk `rel_parts` from `vfd` and require exact `(st_dev, st_ino)` match with held fd.

    Detects path-swap / rename / symlink replacement occurring after parent admission
    and refuses before any directory creation or file write.
    """
    try:
        probe_fd, probe_stat = _open_verified_dir_chain(
            vfd, vol_dev, mount, rel_parts, role=f"{role}-recheck"
        )
    except VerificationError as exc:
        raise VerificationError(f"storage-{role}-path-changed-before-create: {exc}") from exc
    probe_primary: BaseException | None = None
    try:
        require(
            probe_stat.st_dev == vol_dev
            and probe_stat.st_dev == expected_stat.st_dev
            and probe_stat.st_ino == expected_stat.st_ino,
            f"storage-{role}-path-changed-before-create",
            f"({probe_stat.st_dev},{probe_stat.st_ino}) != ({expected_stat.st_dev},{expected_stat.st_ino})",
        )
    except BaseException as exc:
        probe_primary = exc
        raise
    finally:
        _close_fds_safely([(f"{role}_probe_fd", probe_fd)], probe_primary)


def admit_and_create_external_output(
    out_raw: Path,
    policy_path: Path,
    *,
    before_create_hook=None,
    after_mkdir_hook=None,
) -> tuple[int, int, int, Path, dict]:
    """Admit external volume and parent fd BEFORE creating `out_raw` via `mkdirat(parent_fd)`.

    Purpose: bind output creation strictly to the already-admitted parent directory
    descriptor on `SWARM2` (never path-based `Path.mkdir(..., parents=True)`).
    Preconditions: `out_raw` is an absolute canonical path under the admitted mountpoint
    whose parent directory already exists on the admitted device and whose leaf does not exist.
    Returns `(vfd, parent_fd, out_fd, out_raw, admission_summary)`. Caller MUST keep
    all three descriptors open until final fsync and descriptor-anchored readback.
    Optional hooks (`before_create_hook`, `after_mkdir_hook`) exist strictly for
    deterministic TOCTOU refusal verification in `tests/test_pq07_pack_receipt_independent.py`.
    """
    out_str = str(out_raw)
    require(
        out_raw.is_absolute()
        and out_str == os.path.normpath(out_str)
        and not out_str.startswith("//")
        and "{" not in out_str
        and "}" not in out_str,
        "storage-output-path-noncanonical",
        out_str,
    )

    vfd, mount, vol_stat, vol_info = _open_admitted_volume(policy_path)
    owned: list[tuple[str, int]] = [("vfd", vfd)]
    primary: BaseException | None = None
    try:
        try:
            rel = out_raw.relative_to(mount)
        except ValueError as exc:
            raise VerificationError(f"storage-output-outside-volume: {out_str}") from exc
        require(len(rel.parts) >= 1, "storage-output-equals-mountpoint", out_str)
        parent_parts = rel.parts[:-1]
        leaf_name = rel.parts[-1]
        require(leaf_name not in ("", ".", ".."), "storage-output-leaf-invalid", leaf_name)

        parent_fd, parent_stat = _open_verified_dir_chain(
            vfd, vol_stat.st_dev, mount, parent_parts, role="parent"
        )
        owned.append(("parent_fd", parent_fd))

        # Leaf must not exist under the admitted parent descriptor before creation.
        try:
            os.lstat(leaf_name, dir_fd=parent_fd)
        except FileNotFoundError:
            pass
        else:
            raise VerificationError(f"storage-output-already-exists: {out_str}")

        if before_create_hook is not None:
            before_create_hook(parent_fd, out_raw)

        # Re-verify parent pathname identity and device binding immediately before mkdirat.
        _verify_path_still_bound_to_fd(
            vfd, vol_stat.st_dev, mount, parent_parts, parent_stat, role="parent"
        )
        require(
            os.fstat(parent_fd).st_dev == vol_stat.st_dev,
            "storage-parent-device-changed",
        )

        # Descriptor-anchored creation strictly inside admitted parent_fd (never path mkdir).
        try:
            os.mkdir(leaf_name, mode=0o700, dir_fd=parent_fd)
        except FileExistsError as exc:
            raise VerificationError(f"storage-output-already-exists: {out_str}") from exc
        except OSError as exc:
            raise VerificationError(
                f"storage-output-mkdirat-failed: {out_str} (errno={exc.errno})"
            ) from exc

        try:
            out_fd = os.open(
                leaf_name,
                os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW,
                dir_fd=parent_fd,
            )
        except OSError as exc:
            raise VerificationError(
                f"storage-output-open-after-mkdir-failed: {out_str} (errno={exc.errno})"
            ) from exc
        owned.append(("out_fd", out_fd))

        out_stat = os.fstat(out_fd)
        require(out_stat.st_dev == vol_stat.st_dev, "storage-created-output-wrong-device")

        if after_mkdir_hook is not None:
            after_mkdir_hook(parent_fd, out_fd, out_raw)

        _verify_path_still_bound_to_fd(
            vfd, vol_stat.st_dev, mount, rel.parts, out_stat, role="output"
        )
        os.fsync(parent_fd)

        summary = dict(vol_info)
        summary.update(
            {
                "output_path": out_str,
                "parent_dev": parent_stat.st_dev,
                "parent_ino": parent_stat.st_ino,
                "output_dev": out_stat.st_dev,
                "output_ino": out_stat.st_ino,
                "admitted_before_mkdir": True,
                "created_via_parent_dir_fd": True,
            }
        )
        return vfd, parent_fd, out_fd, out_raw, summary
    except BaseException as exc:
        primary = exc
        _close_fds_safely(owned, primary)
        raise


def admit_external_observe_dir(
    vfd: int,
    vol_dev: int,
    mount: Path,
    observe_raw: Path,
) -> tuple[int, dict]:
    """Admit and open `--observe-dir` strictly under `vfd` via `dir_fd` + `O_NOFOLLOW`."""
    obs_str = str(observe_raw)
    try:
        rel = observe_raw.relative_to(mount)
    except ValueError as exc:
        raise VerificationError(f"storage-observe-outside-volume: {obs_str}") from exc
    require(len(rel.parts) >= 1, "storage-observe-equals-mountpoint", obs_str)
    obs_fd, obs_stat = _open_verified_dir_chain(vfd, vol_dev, mount, rel.parts, role="observe")
    return obs_fd, {
        "observe_path": obs_str,
        "observe_dev": obs_stat.st_dev,
        "observe_ino": obs_stat.st_ino,
        "admitted_on_volume": True,
    }


def sha3_512_pack_bytes(data: bytes) -> str:
    """Compute v2 domain-separated, length-prefixed SHA3-512 over raw bytes."""
    h = hashlib.sha3_512()
    h.update(DOMAIN_PREFIX)
    h.update(f"{len(data):020d}\n".encode("ascii"))
    h.update(data)
    return h.hexdigest()


def sha3_512_pack_fd(dir_fd: int, filename: str, expected_dev: int) -> tuple[int, str, bytes]:
    """Stream one file opened via `dir_fd` + `O_NOFOLLOW` in 64 KiB chunks; check device/inode."""
    try:
        fd = os.open(filename, os.O_RDONLY | os.O_NOFOLLOW, dir_fd=dir_fd)
    except OSError as exc:
        raise VerificationError(f"pack-open-failed: {filename} (errno={exc.errno})") from exc
    with os.fdopen(fd, "rb") as stream:
        st_before = os.fstat(stream.fileno())
        require(st_before.st_dev == expected_dev, "pack-wrong-device", filename)
        expected_len = st_before.st_size
        dev_ino_before = (st_before.st_dev, st_before.st_ino)
        h = hashlib.sha3_512()
        h.update(DOMAIN_PREFIX)
        h.update(f"{expected_len:020d}\n".encode("ascii"))
        total = 0
        head = b""
        while True:
            chunk = stream.read(CHUNK_BYTES)
            if not chunk:
                break
            if len(head) < 4:
                head += chunk[: 4 - len(head)]
            total += len(chunk)
            h.update(chunk)
        st_after = os.fstat(stream.fileno())
        require(total == expected_len, "pack-stream-length-mismatch", f"{total} != {expected_len}")
        require(st_after.st_size == expected_len, "pack-size-changed-during-read")
        require(
            (st_after.st_dev, st_after.st_ino) == dev_ino_before,
            "pack-inode-changed-during-read",
        )
        return total, h.hexdigest(), head


def sha256_fd(dir_fd: int, filename: str, expected_dev: int) -> str:
    """Compute SHA-256 of an artifact opened via `dir_fd` + `O_NOFOLLOW`."""
    try:
        fd = os.open(filename, os.O_RDONLY | os.O_NOFOLLOW, dir_fd=dir_fd)
    except OSError as exc:
        raise VerificationError(f"artifact-open-failed: {filename} (errno={exc.errno})") from exc
    with os.fdopen(fd, "rb") as stream:
        require(os.fstat(stream.fileno()).st_dev == expected_dev, "artifact-wrong-device", filename)
        h = hashlib.sha256()
        for block in iter(lambda: stream.read(CHUNK_BYTES), b""):
            h.update(block)
        return h.hexdigest()


def _write_exclusive_fd(dir_fd: int, filename: str, data: bytes, expected_dev: int) -> None:
    """Write a file exclusively via `dir_fd` + `O_NOFOLLOW`, verify device, and fsync."""
    fd = os.open(
        filename,
        os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW,
        0o600,
        dir_fd=dir_fd,
    )
    with os.fdopen(fd, "wb") as stream:
        require(os.fstat(stream.fileno()).st_dev == expected_dev, "write-wrong-device", filename)
        stream.write(data)
        stream.flush()
        os.fsync(stream.fileno())


def verify_vectors(scratch_fd: int, vol_dev: int) -> dict:
    """Verify KAT vectors, multi-block file streaming vs single-shot vs Rust KAT, tamper, and domain."""
    empty_hex = sha3_512_pack_bytes(b"")
    require(empty_hex == EXPECTED_EMPTY_HEX, "kat-empty-mismatch", empty_hex)

    sample = b"PACK\x00\x00\x00\x02\x00\x00\x00\x01\xff\x00swarm-pq07"
    sample_hex = sha3_512_pack_bytes(sample)
    require(sample_hex == EXPECTED_SAMPLE_HEX, "kat-sample-mismatch", sample_hex)

    raw_sha3 = hashlib.sha3_512(sample).hexdigest()
    require(sample_hex != raw_sha3, "domain-separation-failed")

    flipped = bytearray(sample)
    flipped[12] ^= 0x01
    require(sha3_512_pack_bytes(bytes(flipped)) != sample_hex, "tamper-sensitivity-failed")

    # Multi-block streaming comparison (> 2 * 64 KiB): file-streamed == single-shot == Rust KAT.
    big = bytes(((i * 31 + 7) & 0xFF) for i in range(MULTIBLOCK_LEN))
    _write_exclusive_fd(scratch_fd, "multiblock.pack", big, vol_dev)
    streamed_len, streamed_hex, _ = sha3_512_pack_fd(scratch_fd, "multiblock.pack", vol_dev)
    single_shot_hex = sha3_512_pack_bytes(big)
    require(streamed_len == MULTIBLOCK_LEN, "multiblock-len-mismatch", str(streamed_len))
    require(bool(HEX128_RE.match(streamed_hex)), "multiblock-hex-format", streamed_hex)
    require(
        streamed_hex == single_shot_hex,
        "multiblock-stream-vs-memory-mismatch",
        f"{streamed_hex} != {single_shot_hex}",
    )
    require(
        streamed_hex == EXPECTED_MULTIBLOCK_HEX,
        "multiblock-rust-kat-mismatch",
        streamed_hex,
    )

    # Flip 1 byte in the second 64 KiB block and verify chunked streaming detects it.
    big_corrupt = bytearray(big)
    big_corrupt[CHUNK_BYTES + 42] ^= 0x01
    _write_exclusive_fd(scratch_fd, "multiblock-corrupt.pack", bytes(big_corrupt), vol_dev)
    _, big_corrupt_hex, _ = sha3_512_pack_fd(scratch_fd, "multiblock-corrupt.pack", vol_dev)
    require(big_corrupt_hex != streamed_hex, "multiblock-second-block-tamper-missed")

    return {
        "empty_sha3_512_v2": empty_hex,
        "sample_sha3_512_v2": sample_hex,
        "multiblock_bytes": MULTIBLOCK_LEN,
        "multiblock_chunks_at_64kib": (MULTIBLOCK_LEN + CHUNK_BYTES - 1) // CHUNK_BYTES,
        "multiblock_streamed_equals_single_shot_equals_rust_kat": True,
        "multiblock_second_block_tamper_detected": True,
        "multiblock_sha3_512_v2": streamed_hex,
        "domain_separated_from_raw_sha3": True,
        "single_bit_flip_detected": True,
    }


def write_admitted_external_file(
    file_raw: Path,
    payload: bytes,
    policy_path: Path,
    *,
    before_write_hook=None,
) -> tuple[Path, str]:
    """Write one new file exclusively under an admitted `SWARM2` parent descriptor.

    Purpose: bind file creation, fsync, and readback strictly to an already-admitted
    parent directory descriptor (`O_NOFOLLOW | O_DIRECTORY`, `st_dev == vol_dev`)
    without relying on lexical path containment alone. Refuses existing targets,
    symlinks, out-of-volume paths, and dynamic parent path swaps before writing.
    """
    file_str = str(file_raw)
    require(
        file_raw.is_absolute()
        and file_str == os.path.normpath(file_str)
        and not file_str.startswith("//")
        and "{" not in file_str
        and "}" not in file_str,
        "storage-file-path-noncanonical",
        file_str,
    )
    vfd, mount, vol_stat, vol_info = _open_admitted_volume(policy_path)
    owned: list[tuple[str, int]] = [("vfd", vfd)]
    primary: BaseException | None = None
    try:
        try:
            rel = file_raw.relative_to(mount)
        except ValueError as exc:
            raise VerificationError(f"storage-file-outside-volume: {file_str}") from exc
        require(len(rel.parts) >= 1, "storage-file-equals-mountpoint", file_str)
        parent_parts = rel.parts[:-1]
        leaf_name = rel.parts[-1]
        require(leaf_name not in ("", ".", ".."), "storage-file-leaf-invalid", leaf_name)

        parent_fd, parent_stat = _open_verified_dir_chain(
            vfd, vol_stat.st_dev, mount, parent_parts, role="report-parent"
        )
        owned.append(("parent_fd", parent_fd))

        try:
            os.lstat(leaf_name, dir_fd=parent_fd)
        except FileNotFoundError:
            pass
        else:
            raise VerificationError(f"storage-file-already-exists: {file_str}")

        if before_write_hook is not None:
            before_write_hook(parent_fd, file_raw)

        _verify_path_still_bound_to_fd(
            vfd, vol_stat.st_dev, mount, parent_parts, parent_stat, role="report-parent"
        )
        require(
            os.fstat(parent_fd).st_dev == vol_stat.st_dev,
            "storage-report-parent-device-changed",
        )

        _write_exclusive_fd(parent_fd, leaf_name, payload, vol_stat.st_dev)
        os.fsync(parent_fd)

        fd_read = os.open(leaf_name, os.O_RDONLY | os.O_NOFOLLOW, dir_fd=parent_fd)
        with os.fdopen(fd_read, "rb") as rf:
            require(
                os.fstat(rf.fileno()).st_dev == vol_stat.st_dev,
                "storage-file-readback-wrong-device",
            )
            readback = rf.read()
        require(readback == payload, "storage-file-readback-mismatch")

        min_free = vol_info["minimum_free_bytes"]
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
        return file_raw, hashlib.sha256(readback).hexdigest()
    except BaseException as exc:
        primary = exc
        raise
    finally:
        _close_fds_safely(owned, primary)


def _run_git_in_admitted_fd(
    repo_fd: int,
    vol_dev: int,
    args: list[str],
    *,
    env: dict[str, str],
    stdin=None,
    stdout=subprocess.PIPE,
    input_bytes: bytes | None = None,
    check: bool = True,
) -> subprocess.CompletedProcess:
    """Spawn a Git child bound directly to an admitted `repo_fd` via `os.fchdir`.

    Purpose: never pass a reconstructed directory pathname as `cwd` to `git init`,
    `pack-objects`, or `index-pack`. Even under concurrent pathname swaps, the child
    changes working directory strictly to the admitted `SWARM2` inode via `fchdir`
    before `execve` and closes `repo_fd` before executing Git.
    """
    require(os.fstat(repo_fd).st_dev == vol_dev, "git-repo-fd-wrong-device")

    def _enter_admitted_dir() -> None:
        os.fchdir(repo_fd)
        os.close(repo_fd)

    return subprocess.run(
        args,
        env=env,
        stdin=stdin,
        stdout=stdout,
        stderr=subprocess.PIPE,
        input=input_bytes,
        check=check,
        pass_fds=(repo_fd,),
        preexec_fn=_enter_admitted_dir,
    )


def verify_git_formats(
    vfd: int,
    mount: Path,
    scratch_fd: int,
    scratch_path: Path,
    vol_dev: int,
    *,
    before_git_hook=None,
) -> dict:
    """Exercise isolated bare Git repos in both sha1 and sha256 object formats via held `dir_fd`s."""
    env = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}
    env.update(
        GIT_CONFIG_NOSYSTEM="1",
        GIT_CONFIG_GLOBAL="/dev/null",
        GIT_TERMINAL_PROMPT="0",
    )
    prefix = [
        "git",
        "--no-pager",
        "-c",
        "core.hooksPath=/dev/null",
        "-c",
        "init.templateDir=",
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=fixture@invalid",
    ]
    scratch_stat = os.fstat(scratch_fd)
    scratch_rel = scratch_path.relative_to(mount).parts
    results = {}
    for fmt, expected_oid_len in (("sha1", 40), ("sha256", 64)):
        _verify_path_still_bound_to_fd(
            vfd, vol_dev, mount, scratch_rel, scratch_stat, role="scratch"
        )
        fmt_dir_name = f"git-{fmt}"
        os.mkdir(fmt_dir_name, mode=0o700, dir_fd=scratch_fd)
        fmt_fd = os.open(
            fmt_dir_name, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW, dir_fd=scratch_fd
        )
        fmt_owned: list[tuple[str, int]] = [("fmt_fd", fmt_fd)]
        fmt_primary: BaseException | None = None
        try:
            fmt_stat = os.fstat(fmt_fd)
            require(fmt_stat.st_dev == vol_dev, "git-scratch-wrong-device", fmt)
            fmt_rel = scratch_rel + (fmt_dir_name,)

            repo_fds: dict[str, tuple[int, os.stat_result, tuple[str, ...]]] = {}
            for name in ("src", "dst", "bad-dst"):
                os.mkdir(name, mode=0o700, dir_fd=fmt_fd)
                rfd = os.open(
                    name, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW, dir_fd=fmt_fd
                )
                fmt_owned.append((f"{fmt}_{name}_fd", rfd))
                rstat = os.fstat(rfd)
                require(rstat.st_dev == vol_dev, "git-repo-wrong-device", f"{fmt}/{name}")
                repo_fds[name] = (rfd, rstat, fmt_rel + (name,))

            if before_git_hook is not None:
                before_git_hook(fmt, fmt_fd, repo_fds)

            # Re-verify path binding before spawning any Git child; children themselves
            # enter each repo strictly via `os.fchdir(repo_fd)` (never `cwd=path`).
            for name in ("src", "dst", "bad-dst"):
                rfd, rstat, rrel = repo_fds[name]
                _verify_path_still_bound_to_fd(
                    vfd, vol_dev, mount, rrel, rstat, role=f"git-{fmt}-{name}"
                )
                _run_git_in_admitted_fd(
                    rfd,
                    vol_dev,
                    prefix + ["init", "--bare", f"--object-format={fmt}", "."],
                    env=env,
                    check=True,
                )

            src_fd, src_stat, src_rel = repo_fds["src"]
            dst_fd, dst_stat, dst_rel = repo_fds["dst"]
            bad_dst_fd, bad_dst_stat, bad_dst_rel = repo_fds["bad-dst"]

            _verify_path_still_bound_to_fd(
                vfd, vol_dev, mount, src_rel, src_stat, role=f"git-{fmt}-src"
            )
            tree = (
                _run_git_in_admitted_fd(
                    src_fd,
                    vol_dev,
                    prefix + ["--git-dir", ".", "mktree"],
                    env=env,
                    input_bytes=b"",
                    check=True,
                )
                .stdout.decode()
                .strip()
            )
            oid = (
                _run_git_in_admitted_fd(
                    src_fd,
                    vol_dev,
                    prefix + ["--git-dir", ".", "commit-tree", tree, "-m", f"pq07-{fmt}"],
                    env=env,
                    check=True,
                )
                .stdout.decode()
                .strip()
            )
            require(len(oid) == expected_oid_len and bool(OID_RE.match(oid)), "git-oid-invalid", oid)

            pack_fd = os.open(
                "candidate.pack",
                os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW,
                0o600,
                dir_fd=fmt_fd,
            )
            with os.fdopen(pack_fd, "wb") as out_f:
                _run_git_in_admitted_fd(
                    src_fd,
                    vol_dev,
                    prefix + ["--git-dir", ".", "pack-objects", "--revs", "--stdout"],
                    env=env,
                    input_bytes=(oid + "\n").encode("ascii"),
                    stdout=out_f,
                    check=True,
                )
                out_f.flush()
                os.fsync(out_f.fileno())

            pack_len, pack_hex, pack_head = sha3_512_pack_fd(fmt_fd, "candidate.pack", vol_dev)
            require(pack_len > 0 and pack_head.startswith(b"PACK"), "git-pack-header")

            _verify_path_still_bound_to_fd(
                vfd, vol_dev, mount, dst_rel, dst_stat, role=f"git-{fmt}-dst"
            )
            in_fd = os.open("candidate.pack", os.O_RDONLY | os.O_NOFOLLOW, dir_fd=fmt_fd)
            with os.fdopen(in_fd, "rb") as in_f:
                _run_git_in_admitted_fd(
                    dst_fd,
                    vol_dev,
                    prefix + ["--git-dir", ".", "index-pack", "--stdin", "--fix-thin"],
                    env=env,
                    stdin=in_f,
                    check=True,
                )
            obj_type = _run_git_in_admitted_fd(
                dst_fd,
                vol_dev,
                prefix + ["--git-dir", ".", "cat-file", "-t", oid],
                env=env,
                check=True,
            ).stdout
            require(obj_type == b"commit\n", "git-cat-file-type", repr(obj_type))
            refs = _run_git_in_admitted_fd(
                dst_fd,
                vol_dev,
                prefix + ["--git-dir", ".", "for-each-ref"],
                env=env,
                check=True,
            ).stdout
            require(refs == b"", "git-refs-mutated", repr(refs))

            raw_fd = os.open("candidate.pack", os.O_RDONLY | os.O_NOFOLLOW, dir_fd=fmt_fd)
            with os.fdopen(raw_fd, "rb") as rf:
                raw = rf.read()
            corrupt = bytearray(raw)
            corrupt[-1] ^= 0x01
            _write_exclusive_fd(fmt_fd, "corrupt.pack", bytes(corrupt), vol_dev)
            _, corrupt_hex, _ = sha3_512_pack_fd(fmt_fd, "corrupt.pack", vol_dev)
            require(corrupt_hex != pack_hex, "git-corrupt-digest-unchanged")

            _verify_path_still_bound_to_fd(
                vfd, vol_dev, mount, bad_dst_rel, bad_dst_stat, role=f"git-{fmt}-bad-dst"
            )
            c_fd = os.open("corrupt.pack", os.O_RDONLY | os.O_NOFOLLOW, dir_fd=fmt_fd)
            with os.fdopen(c_fd, "rb") as in_f:
                r_corrupt = _run_git_in_admitted_fd(
                    bad_dst_fd,
                    vol_dev,
                    prefix + ["--git-dir", ".", "index-pack", "--stdin", "--fix-thin"],
                    env=env,
                    stdin=in_f,
                    check=False,
                )
            require(r_corrupt.returncode != 0, "git-corrupt-pack-accepted")

            _write_exclusive_fd(fmt_fd, "truncated.pack", raw[:-1], vol_dev)
            t_fd = os.open("truncated.pack", os.O_RDONLY | os.O_NOFOLLOW, dir_fd=fmt_fd)
            with os.fdopen(t_fd, "rb") as in_f:
                r_trunc = _run_git_in_admitted_fd(
                    bad_dst_fd,
                    vol_dev,
                    prefix + ["--git-dir", ".", "index-pack", "--stdin", "--fix-thin"],
                    env=env,
                    stdin=in_f,
                    check=False,
                )
            require(r_trunc.returncode != 0, "git-truncated-pack-accepted")
            bad_refs = _run_git_in_admitted_fd(
                bad_dst_fd,
                vol_dev,
                prefix + ["--git-dir", ".", "for-each-ref"],
                env=env,
                check=True,
            ).stdout
            require(bad_refs == b"", "git-bad-dst-refs-mutated", repr(bad_refs))

            results[fmt] = {
                "oid": oid,
                "oid_len": len(oid),
                "pack_bytes": pack_len,
                "pack_digest_v2_hex": pack_hex,
                "git_children_bound_via_fchdir_fd": True,
                "corrupt_refused": True,
                "truncated_refused": True,
                "refs_unchanged": True,
            }
        except BaseException as exc:
            fmt_primary = exc
            raise
        finally:
            _close_fds_safely(fmt_owned, fmt_primary)
    return results


def verify_observed_surface(observe_fd: int, vol_dev: int, surface: str) -> dict:
    """Compare one observed CLI or HTTP JSON receipt with its raw exported candidate.pack via `observe_fd`."""
    receipt_name = f"{surface}.receipt.json"
    pack_name = f"{surface}.candidate.pack"
    try:
        r_fd = os.open(receipt_name, os.O_RDONLY | os.O_NOFOLLOW, dir_fd=observe_fd)
    except OSError as exc:
        raise VerificationError(f"observed-receipt-missing: {receipt_name} (errno={exc.errno})") from exc
    with os.fdopen(r_fd, "rb") as rf:
        require(os.fstat(rf.fileno()).st_dev == vol_dev, "observed-receipt-wrong-device", receipt_name)
        raw_receipt = rf.read()

    receipt = json.loads(raw_receipt.decode("utf-8"))
    require(isinstance(receipt, dict), "observed-receipt-not-object")
    require(receipt.get("schema_version") == 2, "observed-schema-version", str(receipt))
    require("pack_sha256" not in receipt, "observed-unexpected-legacy-field", str(receipt))
    if surface == "cli":
        require(receipt.get("event") == "paea-transfer-result", "observed-cli-event")
        require(
            set(receipt.keys())
            == {"schema_version", "event", "candidate", "pack_bytes", "pack_digest"},
            "observed-cli-keys",
            str(sorted(receipt.keys())),
        )
    elif surface == "http":
        require(receipt.get("event") == "paea-git-call-result", "observed-http-event")
        require(receipt.get("call") == "transfer", "observed-http-call")
        require(receipt.get("outcome") == "prepared", "observed-http-outcome")
        require(
            set(receipt.keys())
            == {
                "schema_version",
                "event",
                "call",
                "outcome",
                "candidate",
                "pack_bytes",
                "pack_digest",
            },
            "observed-http-keys",
            str(sorted(receipt.keys())),
        )
    else:
        raise VerificationError(f"unsupported-surface: {surface}")

    candidate = receipt["candidate"]
    require(isinstance(candidate, str) and bool(OID_RE.match(candidate)), "observed-oid-invalid")
    digest = receipt["pack_digest"]
    require(isinstance(digest, dict), "observed-digest-not-object")
    require(
        set(digest.keys()) == {"version", "algorithm", "domain", "hex"},
        "observed-digest-keys",
        str(sorted(digest.keys())),
    )
    require(digest["version"] == 2, "observed-digest-version")
    require(digest["algorithm"] == "sha3-512", "observed-digest-algorithm")
    require(digest["domain"] == DOMAIN_LABEL, "observed-digest-domain")
    require(
        isinstance(digest["hex"], str) and bool(HEX128_RE.match(digest["hex"])),
        "observed-digest-hex",
    )

    pack_len, independent_hex, pack_head = sha3_512_pack_fd(observe_fd, pack_name, vol_dev)
    require(pack_head.startswith(b"PACK"), "observed-pack-magic")
    require(
        receipt["pack_bytes"] == pack_len,
        "observed-pack-bytes-mismatch",
        f"{receipt['pack_bytes']} != {pack_len}",
    )
    require(
        digest["hex"] == independent_hex,
        "observed-pack-digest-mismatch",
        f"{digest['hex']} != {independent_hex}",
    )
    require(digest["hex"] != candidate, "observed-digest-equals-oid")

    return {
        "surface": surface,
        "schema_version": 2,
        "candidate": candidate,
        "pack_bytes": pack_len,
        "pack_digest_v2_hex": independent_hex,
        "receipt_sha256": hashlib.sha256(raw_receipt).hexdigest(),
        "pack_sha256_artifact": sha256_fd(observe_fd, pack_name, vol_dev),
        "matches_independent_hashlib_sha3_512": True,
    }


def run_verification(
    observe_raw: Path,
    output_raw: Path,
    policy_path: Path,
    *,
    before_create_hook=None,
    after_mkdir_hook=None,
    before_git_hook=None,
) -> tuple[Path, str, dict]:
    """Execute full PQ07 independent verification anchored on admitted `SWARM2` descriptors."""
    vfd, parent_fd, out_fd, out, admission = admit_and_create_external_output(
        output_raw,
        policy_path,
        before_create_hook=before_create_hook,
        after_mkdir_hook=after_mkdir_hook,
    )
    owned: list[tuple[str, int]] = [("vfd", vfd), ("parent_fd", parent_fd), ("out_fd", out_fd)]
    primary: BaseException | None = None
    try:
        mount = Path(admission["mountpoint"])
        vol_dev = admission["volume_dev"]

        observe_fd, obs_admission = admit_external_observe_dir(vfd, vol_dev, mount, observe_raw)
        owned.append(("observe_fd", observe_fd))
        admission["observe_admission"] = obs_admission

        os.mkdir("scratch", mode=0o700, dir_fd=out_fd)
        scratch_fd = os.open(
            "scratch", os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW, dir_fd=out_fd
        )
        owned.append(("scratch_fd", scratch_fd))
        require(os.fstat(scratch_fd).st_dev == vol_dev, "storage-scratch-wrong-device")

        vectors = verify_vectors(scratch_fd, vol_dev)
        git_formats = verify_git_formats(
            vfd,
            mount,
            scratch_fd,
            out / "scratch",
            vol_dev,
            before_git_hook=before_git_hook,
        )
        cli_check = verify_observed_surface(observe_fd, vol_dev, "cli")
        http_check = verify_observed_surface(observe_fd, vol_dev, "http")
        require(
            cli_check["candidate"] == http_check["candidate"],
            "cli-http-candidate-mismatch",
            f"{cli_check['candidate']} != {http_check['candidate']}",
        )

        st_host_after = os.statvfs("/")
        st_vol_after = os.fstatvfs(vfd)
        host_free_after = st_host_after.f_bavail * st_host_after.f_frsize
        vol_free_after = st_vol_after.f_bavail * st_vol_after.f_frsize
        min_free = admission["minimum_free_bytes"]
        require(host_free_after >= min_free, "storage-host-reserve-after-insufficient")
        require(vol_free_after >= min_free, "storage-volume-reserve-after-insufficient")

        admission["host_free_bytes_after"] = host_free_after
        admission["volume_free_bytes_after"] = vol_free_after
        admission["descriptors_held_through_readback"] = True

        repo_root = Path(__file__).resolve().parent.parent
        git_commit = subprocess.check_output(
            ["git", "-C", str(repo_root), "rev-parse", "HEAD"], text=True
        ).strip()
        git_tree = subprocess.check_output(
            ["git", "-C", str(repo_root), "rev-parse", "HEAD^{tree}"], text=True
        ).strip()
        verifier_sha256 = hashlib.sha256(Path(__file__).resolve().read_bytes()).hexdigest()

        report = {
            "schema_version": 2,
            "status": "PASS",
            "lot": "PQ07",
            "verifier_version": VERIFIER_VERSION,
            "verifier_sha256": verifier_sha256,
            "verified_git_commit": git_commit,
            "verified_git_tree": git_tree,
            "python_optimize_flag": sys.flags.optimize,
            "preimage_domain": DOMAIN_LABEL,
            "storage_admission": admission,
            "independent_vectors": vectors,
            "git_object_formats": git_formats,
            "observed_cli": cli_check,
            "observed_http": http_check,
            "cli_http_same_candidate": True,
        }
        payload = (json.dumps(report, indent=2, sort_keys=True) + "\n").encode("utf-8")
        report_name = "independent-verification.json"
        _write_exclusive_fd(out_fd, report_name, payload, vol_dev)
        os.fsync(out_fd)

        # Final descriptor-anchored readback BEFORE closing any held descriptor.
        fd_read = os.open(report_name, os.O_RDONLY | os.O_NOFOLLOW, dir_fd=out_fd)
        with os.fdopen(fd_read, "rb") as f:
            require(os.fstat(f.fileno()).st_dev == vol_dev, "report-readback-wrong-device")
            readback = f.read()
        require(readback == payload, "report-readback-mismatch")

        # Re-verify reserves after final fsync & readback while vfd is still open.
        st_host_final = os.statvfs("/")
        st_vol_final = os.fstatvfs(vfd)
        require(
            st_host_final.f_bavail * st_host_final.f_frsize >= min_free,
            "storage-host-reserve-final-insufficient",
        )
        require(
            st_vol_final.f_bavail * st_vol_final.f_frsize >= min_free,
            "storage-volume-reserve-final-insufficient",
        )
        report_sha256 = hashlib.sha256(readback).hexdigest()
        return out / report_name, report_sha256, report
    except BaseException as exc:
        primary = exc
        raise
    finally:
        _close_fds_safely(owned, primary)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--observe-dir", type=str, default=None)
    parser.add_argument("--observe-dir-env", type=str, default=None)
    parser.add_argument("--output", type=str, default=None)
    parser.add_argument("--output-env", type=str, default=None)
    parser.add_argument(
        "--storage-policy",
        type=Path,
        default=Path.home() / ".config/swarm/recipe-storage.json",
    )
    args = parser.parse_args(argv)

    observe_path = resolve_cli_or_env_path(args.observe_dir, args.observe_dir_env, role="observe")
    output_path = resolve_cli_or_env_path(args.output, args.output_env, role="output")
    report_path, report_sha256, _ = run_verification(
        observe_path, output_path, args.storage_policy
    )
    print(
        f"PQ07_INDEPENDENT_VERIFICATION_PASS report={report_path} sha256={report_sha256}",
        flush=True,
    )
    return 0


def run_entrypoint(entry_fn, refused_prefix: str) -> int:
    """Run a CLI entrypoint and render primary + secondary errors for VerificationError AND OSError.

    Ensures an initial `OSError` (or any unexpected exception) whose unwinding attached
    secondary close errors still surfaces every primary and secondary cause on stderr,
    exits with code 2, and never emits PASS.
    """
    try:
        return entry_fn()
    except (VerificationError, OSError) as err:
        print(
            f"{refused_prefix} {type(err).__name__}: {format_verification_error(err)}",
            file=sys.stderr,
            flush=True,
        )
        return 2
    except Exception as err:
        print(
            f"{refused_prefix} {type(err).__name__}: {format_verification_error(err)}",
            file=sys.stderr,
            flush=True,
        )
        return 2


if __name__ == "__main__":
    raise SystemExit(run_entrypoint(main, "PQ07_INDEPENDENT_VERIFICATION_REFUSED"))
