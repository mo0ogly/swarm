#!/usr/bin/env python3
"""Independent Python SHA3-512 verifier for Swarm PQ 07 (PAEA Git pack receipts).

Verifies without reusing any Rust crate:
1. Independent known-answer vectors (empty pack, binary+NUL pack, >64 KiB
   multi-block pack, 1-byte tamper sensitivity, domain separation from raw SHA3-512).
2. Real Git pack streaming for both `sha1` (40-hex OID) and `sha256` (64-hex OID)
   object formats with unchanged `for-each-ref` and `index-pack` refusal on
   1-byte corruption and truncation.
3. Exact cross-check of the CLI (`paea-transfer-result`) and HTTP
   (`paea-git-call-result`, `call="transfer"`, `outcome="prepared"`) JSON receipts
   against the raw `candidate.pack` bytes observed during isolated end-to-end tests.

Preconditions: explicit isolated `--output` directory (0700, non-existing) on the
admitted external volume and `--observe-dir` containing `cli.receipt.json`,
`cli.candidate.pack`, `http.receipt.json`, and `http.candidate.pack` produced by
the exercised candidate tests. Performs no live service mutation, deployment, or
Git reference update on any shared repository.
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


def sha3_512_pack_bytes(data: bytes) -> str:
    """Compute v2 domain-separated, length-prefixed SHA3-512 over raw bytes."""
    h = hashlib.sha3_512()
    h.update(DOMAIN_PREFIX)
    h.update(f"{len(data):020d}\n".encode("ascii"))
    h.update(data)
    return h.hexdigest()


def sha3_512_pack_file(path: Path) -> tuple[int, str]:
    """Stream a pack file in fixed technical chunks and verify length stability."""
    expected_len = path.stat().st_size
    h = hashlib.sha3_512()
    h.update(DOMAIN_PREFIX)
    h.update(f"{expected_len:020d}\n".encode("ascii"))
    total = 0
    with path.open("rb") as stream:
        while True:
            chunk = stream.read(CHUNK_BYTES)
            if not chunk:
                break
            total += len(chunk)
            h.update(chunk)
    assert total == expected_len, f"length mismatch: {total} != {expected_len}"
    assert path.stat().st_size == expected_len, "file length changed during read"
    return total, h.hexdigest()


def sha256_file(path: Path) -> str:
    """Compute SHA-256 of an evidence artifact for manifest traceability."""
    h = hashlib.sha256()
    with path.open("rb") as stream:
        for block in iter(lambda: stream.read(CHUNK_BYTES), b""):
            h.update(block)
    return h.hexdigest()


def verify_vectors() -> dict:
    """Verify deterministic KAT vectors, multi-block streaming, tamper, and domain separation."""
    empty_hex = sha3_512_pack_bytes(b"")
    assert empty_hex == (
        "cd79716f8c7c5a76b27faeff763a28daed7afe464daa64644ab5b47f63ea4d37"
        "967b723bcc200ae872beb9e464ab170e87e7e8f05417bb0fc62ca75df13563fe"
    ), empty_hex

    sample = b"PACK\x00\x00\x00\x02\x00\x00\x00\x01\xff\x00swarm-pq07"
    sample_hex = sha3_512_pack_bytes(sample)
    assert sample_hex == (
        "b77ab7dee0a40b9d37f6f127c90d46b703a807e7c311dad39767e87179163095"
        "3edbc0efa347132469eb064ac147deffc93d52ae7024673b0842b407b4370aab"
    ), sample_hex

    raw_sha3 = hashlib.sha3_512(sample).hexdigest()
    assert sample_hex != raw_sha3, "domain separation failed"

    flipped = bytearray(sample)
    flipped[12] ^= 0x01
    assert sha3_512_pack_bytes(bytes(flipped)) != sample_hex, "tamper sensitivity failed"

    big = bytes(((i * 31 + 7) & 0xFF) for i in range(CHUNK_BYTES * 2 + 137))
    big_hex = sha3_512_pack_bytes(big)
    assert HEX128_RE.match(big_hex)
    return {
        "empty_sha3_512_v2": empty_hex,
        "sample_sha3_512_v2": sample_hex,
        "multiblock_bytes": len(big),
        "multiblock_sha3_512_v2": big_hex,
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
        tree = subprocess.check_output(
            prefix + ["--git-dir", ".", "mktree"], cwd=src, env=env, input=b""
        ).decode().strip()
        oid = subprocess.check_output(
            prefix + ["--git-dir", ".", "commit-tree", tree, "-m", f"pq07-{fmt}"],
            cwd=src,
            env=env,
        ).decode().strip()
        assert len(oid) == expected_oid_len and OID_RE.match(oid)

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
        assert pack_len > 0 and pack_path.read_bytes().startswith(b"PACK")

        # Valid import succeeds and changes zero refs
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
        assert obj_type == b"commit\n"
        refs = subprocess.check_output(
            prefix + ["--git-dir", ".", "for-each-ref"], cwd=dst, env=env
        )
        assert refs == b""

        # Corrupted 1-byte pack and truncated pack must both be refused
        raw = pack_path.read_bytes()
        corrupt = bytearray(raw)
        corrupt[-1] ^= 0x01
        corrupt_path = root / "corrupt.pack"
        corrupt_path.write_bytes(bytes(corrupt))
        _, corrupt_hex = sha3_512_pack_file(corrupt_path)
        assert corrupt_hex != pack_hex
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
        assert r_corrupt.returncode != 0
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
        assert r_trunc.returncode != 0
        assert (
            subprocess.check_output(
                prefix + ["--git-dir", ".", "for-each-ref"], cwd=bad_dst, env=env
            )
            == b""
        )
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
    assert receipt_path.is_file(), f"missing {receipt_path}"
    assert pack_path.is_file(), f"missing {pack_path}"

    receipt = json.loads(receipt_path.read_text(encoding="utf-8"))
    assert receipt.get("schema_version") == 2, receipt
    assert "pack_sha256" not in receipt, receipt
    if surface == "cli":
        assert receipt.get("event") == "paea-transfer-result", receipt
        assert set(receipt.keys()) == {
            "schema_version",
            "event",
            "candidate",
            "pack_bytes",
            "pack_digest",
        }, receipt
    elif surface == "http":
        assert receipt.get("event") == "paea-git-call-result", receipt
        assert receipt.get("call") == "transfer", receipt
        assert receipt.get("outcome") == "prepared", receipt
        assert set(receipt.keys()) == {
            "schema_version",
            "event",
            "call",
            "outcome",
            "candidate",
            "pack_bytes",
            "pack_digest",
        }, receipt
    else:
        raise ValueError(f"unsupported surface: {surface}")

    candidate = receipt["candidate"]
    assert isinstance(candidate, str) and OID_RE.match(candidate), candidate
    digest = receipt["pack_digest"]
    assert isinstance(digest, dict), digest
    assert set(digest.keys()) == {"version", "algorithm", "domain", "hex"}, digest
    assert digest["version"] == 2
    assert digest["algorithm"] == "sha3-512"
    assert digest["domain"] == DOMAIN_LABEL
    assert HEX128_RE.match(digest["hex"])

    pack_len, independent_hex = sha3_512_pack_file(pack_path)
    assert pack_path.read_bytes().startswith(b"PACK")
    assert receipt["pack_bytes"] == pack_len, (receipt["pack_bytes"], pack_len)
    assert digest["hex"] == independent_hex, (digest["hex"], independent_hex)
    assert digest["hex"] != candidate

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
    args = parser.parse_args()

    out = args.output.resolve()
    out.mkdir(mode=0o700, parents=True, exist_ok=False)
    scratch = out / "git-formats"
    scratch.mkdir(mode=0o700)

    vectors = verify_vectors()
    git_formats = verify_git_formats(scratch)
    cli_check = verify_observed_surface(args.observe_dir.resolve(), "cli")
    http_check = verify_observed_surface(args.observe_dir.resolve(), "http")
    assert cli_check["candidate"] == http_check["candidate"], (
        cli_check["candidate"],
        http_check["candidate"],
    )

    report = {
        "schema_version": 1,
        "status": "PASS",
        "lot": "PQ07-r1",
        "preimage_domain": DOMAIN_LABEL,
        "independent_vectors": vectors,
        "git_object_formats": git_formats,
        "observed_cli": cli_check,
        "observed_http": http_check,
        "cli_http_same_candidate": True,
    }
    report_path = out / "independent-verification.json"
    report_path.write_text(json.dumps(report, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    os.chmod(report_path, 0o600)
    print(f"PQ07_INDEPENDENT_VERIFICATION_PASS report={report_path}", flush=True)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
