#!/usr/bin/env python3
"""Independent Python SHA3-512 verifier for Swarm PQ 07 (PAEA Git pack receipts).

Verifies without reusing any Rust crate and without Python `assert` statements
(all checks remain active under `python3 -O` / `-OO`):
1. Pre-write external storage admission against `~/.config/swarm/recipe-storage.json`
   (mountpoint, ext4, rw, UUID, distinct device from `/`, >= 10 GiB reserve on both
   host `/` and external volume, no symlink traversal), holding volume and output
   directory descriptors open through fsync and final readback. Any output path
   outside the admitted external volume is refused BEFORE creating any directory.
2. Independent known-answer vectors (empty pack, binary+NUL pack, >128 KiB
   multi-block file streaming vs single-shot vs Rust KAT vector, 1-byte tamper
   sensitivity, domain separation from raw SHA3-512).
3. Real Git pack streaming for both `sha1` (40-hex OID) and `sha256` (64-hex OID)
   object formats with unchanged `for-each-ref` and `index-pack` refusal on
   1-byte corruption and truncation.
4. Exact cross-check of the CLI (`paea-transfer-result`) and HTTP
   (`paea-git-call-result`, `call="transfer"`, `outcome="prepared"`) JSON receipts
   against the raw `candidate.pack` bytes observed during isolated end-to-end tests.

Preconditions: explicit isolated `--output` directory (non-existing) strictly
inside the admitted external volume, and `--observe-dir` containing
`cli.receipt.json`, `cli.candidate.pack`, `http.receipt.json`, and
`http.candidate.pack` produced by the exercised candidate tests. Performs no live
service mutation, deployment, or Git reference update on any shared repository.
"""

import argparse
import hashlib
import json
import os
import re
import subprocess
import sys
from pathlib import Path

DOMAIN_LABEL = "SWARM-PAEA-GIT-PACK-V2"
DOMAIN_PREFIX = b"SWARM-PAEA-GIT-PACK-V2\x00"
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
    """Explicit non-disableable verification failure (unaffected by `python3 -O`)."""


def require(condition: bool, code: str, detail: str = "") -> None:
    """Enforce an invariant unconditionally, even under `python3 -O` / `-OO`."""
    if not condition:
        msg = f"{code}: {detail}" if detail else code
        raise VerificationError(msg)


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


def admit_external_output_prewrite(out_raw: Path, policy_path: Path) -> tuple[int, Path, dict]:
    """Verify admitted external volume, path containment, and reserves BEFORE creating `out`.

    Returns `(volume_fd, canonical_out, admission_summary)`. Caller MUST keep
    `volume_fd` open until final fsync and readback, then close it explicitly.
    Raises `VerificationError` before any filesystem mutation on refusal.
    """
    policy = load_storage_policy(policy_path)
    mount = Path(policy["mountpoint"])
    require(not mount.is_symlink() and mount.is_dir(), "storage-mount-unavailable", str(mount))

    # Reject non-absolute, relative-normalized, or symlinked output paths before creation.
    out_str = str(out_raw)
    require(
        out_raw.is_absolute() and out_str == os.path.normpath(out_str) and not out_str.startswith("//"),
        "storage-output-path-noncanonical",
        out_str,
    )
    require(not out_raw.exists() and not out_raw.is_symlink(), "storage-output-already-exists", out_str)

    # Check lexical containment and no symlink on any existing ancestor.
    try:
        rel = out_raw.relative_to(mount)
    except ValueError as exc:
        raise VerificationError(f"storage-output-outside-volume: {out_str}") from exc
    require(len(rel.parts) >= 1, "storage-output-equals-mountpoint", out_str)

    cur = mount
    for part in rel.parts[:-1]:
        cur = cur / part
        if cur.exists() or cur.is_symlink():
            require(not cur.is_symlink() and cur.is_dir(), "storage-ancestor-invalid", str(cur))

    # Open volume descriptor and validate real mount table + device identity + free reserve.
    vfd = os.open(str(mount), os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW)
    try:
        mnt_line = subprocess.check_output(
            ["findmnt", "-r", "-n", "-o", "TARGET,FSTYPE,OPTIONS,UUID", str(mount)],
            text=True,
        ).strip()
        parts = mnt_line.split()
        require(len(parts) >= 4, "storage-findmnt-invalid", mnt_line)
        mnt_target, mnt_fstype, mnt_opts, mnt_uuid = parts[0], parts[1], parts[2], parts[3]
        require(mnt_target == str(mount), "storage-mount-target-mismatch", mnt_line)
        require(mnt_fstype == policy["fstype"], "storage-mount-fstype-mismatch", mnt_line)
        require("rw" in mnt_opts.split(","), "storage-mount-not-rw", mnt_line)
        require(mnt_uuid == policy["uuid"], "storage-mount-uuid-mismatch", mnt_line)

        root_stat = os.stat("/")
        vol_stat = os.fstat(vfd)
        require(vol_stat.st_dev != root_stat.st_dev, "storage-volume-same-device-as-root")

        # Existing parent (if any) must already reside on the admitted volume device.
        parent = out_raw.parent
        while not parent.exists():
            parent = parent.parent
        require(
            os.stat(str(parent)).st_dev == vol_stat.st_dev,
            "storage-parent-wrong-device",
            str(parent),
        )

        st_host = os.statvfs("/")
        st_vol = os.fstatvfs(vfd)
        host_free = st_host.f_bavail * st_host.f_frsize
        vol_free = st_vol.f_bavail * st_vol.f_frsize
        min_free = policy["minimum_free_bytes"]
        require(host_free >= min_free, "storage-host-reserve-insufficient", str(host_free))
        require(vol_free >= min_free, "storage-volume-reserve-insufficient", str(vol_free))

        summary = {
            "mountpoint": mnt_target,
            "fstype": mnt_fstype,
            "uuid": mnt_uuid,
            "rw": True,
            "volume_dev": vol_stat.st_dev,
            "host_free_bytes_before": host_free,
            "volume_free_bytes_before": vol_free,
            "minimum_free_bytes": min_free,
            "admitted_before_mkdir": True,
        }
        return vfd, out_raw, summary
    except BaseException:
        os.close(vfd)
        raise


def sha3_512_pack_bytes(data: bytes) -> str:
    """Compute v2 domain-separated, length-prefixed SHA3-512 over raw bytes."""
    h = hashlib.sha3_512()
    h.update(DOMAIN_PREFIX)
    h.update(f"{len(data):020d}\n".encode("ascii"))
    h.update(data)
    return h.hexdigest()


def sha3_512_pack_file(path: Path) -> tuple[int, str]:
    """Stream a pack file in fixed 64 KiB chunks and verify length stability."""
    st_before = path.stat()
    expected_len = st_before.st_size
    dev_ino_before = (st_before.st_dev, st_before.st_ino)
    h = hashlib.sha3_512()
    h.update(DOMAIN_PREFIX)
    h.update(f"{expected_len:020d}\n".encode("ascii"))
    total = 0
    chunks_read = 0
    with path.open("rb") as stream:
        while True:
            chunk = stream.read(CHUNK_BYTES)
            if not chunk:
                break
            total += len(chunk)
            chunks_read += 1
            h.update(chunk)
    st_after = path.stat()
    require(total == expected_len, "pack-stream-length-mismatch", f"{total} != {expected_len}")
    require(st_after.st_size == expected_len, "pack-size-changed-during-read")
    require((st_after.st_dev, st_after.st_ino) == dev_ino_before, "pack-inode-changed-during-read")
    return total, h.hexdigest()


def sha256_file(path: Path) -> str:
    """Compute SHA-256 of an evidence artifact for manifest traceability."""
    h = hashlib.sha256()
    with path.open("rb") as stream:
        for block in iter(lambda: stream.read(CHUNK_BYTES), b""):
            h.update(block)
    return h.hexdigest()


def verify_vectors(work_dir: Path) -> dict:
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
    big_file = work_dir / "multiblock.pack"
    big_file.write_bytes(big)
    os.chmod(big_file, 0o600)
    streamed_len, streamed_hex = sha3_512_pack_file(big_file)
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
    big_corrupt_file = work_dir / "multiblock-corrupt.pack"
    big_corrupt_file.write_bytes(bytes(big_corrupt))
    os.chmod(big_corrupt_file, 0o600)
    _, big_corrupt_hex = sha3_512_pack_file(big_corrupt_file)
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


def verify_git_formats(work_dir: Path) -> dict:
    """Exercise isolated bare Git repos in both sha1 and sha256 object formats."""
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
    results = {}
    for fmt, expected_oid_len in (("sha1", 40), ("sha256", 64)):
        root = work_dir / f"git-{fmt}"
        src = root / "src"
        dst = root / "dst"
        src.mkdir(mode=0o700, parents=True)
        dst.mkdir(mode=0o700, parents=True)
        for repo in (src, dst):
            subprocess.run(
                prefix + ["init", "--bare", f"--object-format={fmt}", "."],
                cwd=repo,
                env=env,
                check=True,
                capture_output=True,
            )
        tree = (
            subprocess.check_output(
                prefix + ["--git-dir", ".", "mktree"], cwd=src, env=env, input=b""
            )
            .decode()
            .strip()
        )
        oid = (
            subprocess.check_output(
                prefix + ["--git-dir", ".", "commit-tree", tree, "-m", f"pq07-{fmt}"],
                cwd=src,
                env=env,
            )
            .decode()
            .strip()
        )
        require(len(oid) == expected_oid_len and bool(OID_RE.match(oid)), "git-oid-invalid", oid)

        pack_path = root / "candidate.pack"
        with pack_path.open("wb") as out_f:
            subprocess.run(
                prefix + ["--git-dir", ".", "pack-objects", "--revs", "--stdout"],
                cwd=src,
                env=env,
                input=(oid + "\n").encode("ascii"),
                stdout=out_f,
                stderr=subprocess.PIPE,
                check=True,
            )
        pack_len, pack_hex = sha3_512_pack_file(pack_path)
        require(pack_len > 0 and pack_path.read_bytes().startswith(b"PACK"), "git-pack-header")

        with pack_path.open("rb") as in_f:
            subprocess.run(
                prefix + ["--git-dir", ".", "index-pack", "--stdin", "--fix-thin"],
                cwd=dst,
                env=env,
                stdin=in_f,
                check=True,
                capture_output=True,
            )
        obj_type = subprocess.check_output(
            prefix + ["--git-dir", ".", "cat-file", "-t", oid], cwd=dst, env=env
        )
        require(obj_type == b"commit\n", "git-cat-file-type", repr(obj_type))
        refs = subprocess.check_output(
            prefix + ["--git-dir", ".", "for-each-ref"], cwd=dst, env=env
        )
        require(refs == b"", "git-refs-mutated", repr(refs))

        raw = pack_path.read_bytes()
        corrupt = bytearray(raw)
        corrupt[-1] ^= 0x01
        corrupt_path = root / "corrupt.pack"
        corrupt_path.write_bytes(bytes(corrupt))
        _, corrupt_hex = sha3_512_pack_file(corrupt_path)
        require(corrupt_hex != pack_hex, "git-corrupt-digest-unchanged")
        bad_dst = root / "bad-dst"
        bad_dst.mkdir(mode=0o700)
        subprocess.run(
            prefix + ["init", "--bare", f"--object-format={fmt}", "."],
            cwd=bad_dst,
            env=env,
            check=True,
            capture_output=True,
        )
        with corrupt_path.open("rb") as in_f:
            r_corrupt = subprocess.run(
                prefix + ["--git-dir", ".", "index-pack", "--stdin", "--fix-thin"],
                cwd=bad_dst,
                env=env,
                stdin=in_f,
                capture_output=True,
            )
        require(r_corrupt.returncode != 0, "git-corrupt-pack-accepted")

        trunc_path = root / "truncated.pack"
        trunc_path.write_bytes(raw[:-1])
        with trunc_path.open("rb") as in_f:
            r_trunc = subprocess.run(
                prefix + ["--git-dir", ".", "index-pack", "--stdin", "--fix-thin"],
                cwd=bad_dst,
                env=env,
                stdin=in_f,
                capture_output=True,
            )
        require(r_trunc.returncode != 0, "git-truncated-pack-accepted")
        bad_refs = subprocess.check_output(
            prefix + ["--git-dir", ".", "for-each-ref"], cwd=bad_dst, env=env
        )
        require(bad_refs == b"", "git-bad-dst-refs-mutated", repr(bad_refs))

        results[fmt] = {
            "oid": oid,
            "oid_len": len(oid),
            "pack_bytes": pack_len,
            "pack_digest_v2_hex": pack_hex,
            "corrupt_refused": True,
            "truncated_refused": True,
            "refs_unchanged": True,
        }
    return results


def verify_observed_surface(observe_dir: Path, surface: str) -> dict:
    """Compare one observed CLI or HTTP JSON receipt with its raw exported candidate.pack."""
    receipt_path = observe_dir / f"{surface}.receipt.json"
    pack_path = observe_dir / f"{surface}.candidate.pack"
    require(receipt_path.is_file(), "observed-receipt-missing", str(receipt_path))
    require(pack_path.is_file(), "observed-pack-missing", str(pack_path))

    receipt = json.loads(receipt_path.read_text(encoding="utf-8"))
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
    require(isinstance(digest["hex"], str) and bool(HEX128_RE.match(digest["hex"])), "observed-digest-hex")

    pack_len, independent_hex = sha3_512_pack_file(pack_path)
    require(pack_path.read_bytes().startswith(b"PACK"), "observed-pack-magic")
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
        "receipt_sha256": sha256_file(receipt_path),
        "pack_sha256_artifact": sha256_file(pack_path),
        "matches_independent_hashlib_sha3_512": True,
    }


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--observe-dir", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument(
        "--storage-policy",
        type=Path,
        default=Path.home() / ".config/swarm/recipe-storage.json",
    )
    args = parser.parse_args()

    vfd, out, admission = admit_external_output_prewrite(args.output, args.storage_policy)
    out_fd = None
    try:
        out.mkdir(mode=0o700, parents=True, exist_ok=False)
        out_fd = os.open(str(out), os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW)
        require(
            os.fstat(out_fd).st_dev == admission["volume_dev"],
            "storage-created-output-wrong-device",
        )
        scratch = out / "scratch"
        scratch.mkdir(mode=0o700)

        vectors = verify_vectors(scratch)
        git_formats = verify_git_formats(scratch)
        cli_check = verify_observed_surface(args.observe_dir.resolve(), "cli")
        http_check = verify_observed_surface(args.observe_dir.resolve(), "http")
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

        report = {
            "schema_version": 2,
            "status": "PASS",
            "lot": "PQ07-r2",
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
        fd_rep = os.open(
            report_name,
            os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW,
            0o600,
            dir_fd=out_fd,
        )
        try:
            with os.fdopen(fd_rep, "wb") as f:
                f.write(payload)
                f.flush()
                os.fsync(f.fileno())
        except BaseException:
            raise
        os.fsync(out_fd)

        # Final descriptor-anchored readback BEFORE closing out_fd and vfd.
        fd_read = os.open(report_name, os.O_RDONLY | os.O_NOFOLLOW, dir_fd=out_fd)
        with os.fdopen(fd_read, "rb") as f:
            readback = f.read()
        require(readback == payload, "report-readback-mismatch")
        report_sha256 = hashlib.sha256(readback).hexdigest()
        print(
            f"PQ07_INDEPENDENT_VERIFICATION_PASS report={out / report_name} sha256={report_sha256}",
            flush=True,
        )
        return 0
    finally:
        if out_fd is not None:
            os.close(out_fd)
        os.close(vfd)


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except VerificationError as err:
        print(f"PQ07_INDEPENDENT_VERIFICATION_REFUSED {err}", file=sys.stderr, flush=True)
        raise SystemExit(2)
