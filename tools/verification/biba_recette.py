#!/usr/bin/env python3
"""Run the BIBA acceptance (recette) manifest and report one verdict per entry.

The manifest (`biba-recette-61.json`) lists, for each of the 60 R233 entries and
the final milestone 61, the named Rust tests related to it, grouped by Cargo
target. This runner executes each Cargo target once with the union of the
names requested by all entries, then attributes every observed test line back
to the entries.

Usage:
    biba_recette.py --manifest M --out DIR --target-dir rust/Cargo.toml=PATH \
        [--target-dir OTHER/Cargo.toml=PATH] [--only KEY ...] [--include-ignored] [--list]

Preconditions: `TMPDIR` must be set by the caller to a directory outside
`/tmp`; every Cargo manifest of the selection needs a `--target-dir` entry
(the runner refuses to fall back to an in-tree `target/`). The output
directory must not exist.

Outputs: `DIR/<n>-<package>-<target>.log` (original Cargo output),
`DIR/result.json` (per entry: tests passed, failed, ignored, not observed) and
a summary on stdout. Exit code 0 when no test failed and none is missing,
1 otherwise, 2 on a refused precondition.

Limits: a green entry means the named tests passed on the checked-out sources
with the test profile. It proves neither the delivered binary, nor an
operational journey, nor a native acceptance. Ignored tests are reported as
ignored, never as passed. With `--include-ignored` they are executed: the
caller must then provide what each one requires through the environment (for
example a retained source fixture or a delivered binary and its digest); a
missing precondition makes the test fail, which is reported as a failure. There is no global watchdog: Cargo runs to its own
end and its progress is visible in the log files.
"""
import argparse
import json
import os
import re
import subprocess
import sys
from pathlib import Path

# A test may print on stdout between its name and its outcome, so the name is
# searched anywhere in the line and the outcome may arrive on a later line.
LINE = re.compile(r"test (\S+) \.\.\. ?(ok|FAILED|ignored)?")
OUTCOME = re.compile(r"(ok|FAILED|ignored)\s*$")


def refuse(message):
    """Print a precondition refusal and exit with code 2."""
    print(f"refused: {message}", file=sys.stderr)
    sys.exit(2)


def plan(rows):
    """Union the requested test names per Cargo target, keeping who asked."""
    targets = {}
    for row in rows:
        for group in row.get("cargo", []):
            key = (group["manifest"], group["package"], group["target"])
            wanted = targets.setdefault(key, {})
            for name in group["tests"]:
                wanted.setdefault(name, []).append(row["key"])
    return targets


def run_target(index, key, names, target_dirs, out, repo, include_ignored=False):
    """Run one Cargo target; return {test name: outcome} and the exit code."""
    manifest, package, target = key
    selector = {"lib": ["--lib"], "bins": ["--bins"]}.get(target, ["--test", target])
    command = ["cargo", "test", "--offline", "--locked", "--manifest-path", manifest,
               "-p", package, *selector, "--", *(["--include-ignored"] if include_ignored else []), *sorted(names)]
    log = out / f"{index:02d}-{package}-{target}.log"
    env = dict(os.environ, CARGO_TARGET_DIR=target_dirs[manifest])
    with log.open("w") as handle:
        handle.write("$ " + " ".join(command) + "\n")
        handle.flush()
        code = subprocess.run(command, cwd=repo, env=env, stdout=handle, stderr=subprocess.STDOUT).returncode
    seen, pending = {}, None
    rank = {"FAILED": 2, "ok": 1, "ignored": 0}
    for line in log.read_text(errors="replace").splitlines():
        m = LINE.search(line)
        if m:
            name, outcome = m.group(1).split("::")[-1], m.group(2)
            pending = None if outcome else name
        elif pending and (o := OUTCOME.search(line)):
            name, outcome, pending = pending, o.group(1), None
        else:
            continue
        # A name can match in several modules: one failure wins over a pass.
        if outcome and name in names and rank[outcome] >= rank.get(seen.get(name, "ignored"), 0):
            seen[name] = outcome
    return seen, code


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--manifest", required=True)
    parser.add_argument("--out")
    parser.add_argument("--target-dir", action="append", default=[], metavar="CARGO_MANIFEST=PATH")
    parser.add_argument("--only", action="append", default=[], metavar="KEY")
    parser.add_argument("--include-ignored", action="store_true",
                        help="also run ignored tests; the caller provides the fixtures and binaries they require")
    parser.add_argument("--list", action="store_true", help="print the plan without running")
    args = parser.parse_args()

    data = json.loads(Path(args.manifest).read_text())
    rows = [r for r in data["rows"] if not args.only or r["key"] in args.only]
    if args.only and len(rows) != len(set(args.only)):
        refuse("an --only key matches no manifest entry")
    targets = plan(rows)
    if args.list:
        for (manifest, package, target), names in sorted(targets.items()):
            print(f"{manifest} -p {package} {target}: {len(names)} tests")
        print(f"{len(rows)} entries, {len(targets)} cargo targets, "
              f"{sum(1 for r in rows if not r.get('cargo'))} entries without a cargo test")
        return 0

    if not args.out:
        refuse("--out is required")
    tmp = os.environ.get("TMPDIR", "")
    if not tmp or Path(tmp).resolve().is_relative_to("/tmp"):
        refuse("TMPDIR must be set to a directory outside /tmp")
    target_dirs = dict(item.split("=", 1) for item in args.target_dir)
    missing = sorted({m for m, _, _ in targets} - set(target_dirs))
    if missing:
        refuse("no --target-dir for " + ", ".join(missing))
    out = Path(args.out)
    if out.exists():
        refuse(f"output directory already exists: {out}")
    out.mkdir(parents=True)
    repo = subprocess.run(["git", "rev-parse", "--show-toplevel"], capture_output=True, text=True, check=True).stdout.strip()
    head = subprocess.run(["git", "rev-parse", "HEAD"], capture_output=True, text=True, check=True, cwd=repo).stdout.strip()

    observed, exits = {}, {}
    for index, (key, names) in enumerate(sorted(targets.items()), 1):
        print(f"[{index}/{len(targets)}] {key[1]} {key[2]} ({len(names)} tests)", flush=True)
        seen, code = run_target(index, key, names, target_dirs, out, repo, args.include_ignored)
        exits["/".join(key)] = code
        for name, outcome in seen.items():
            observed[(key, name)] = outcome

    report, bad = [], 0
    for row in rows:
        entry = {"position": row["position"], "key": row["key"], "id": row["id"],
                 "passed": [], "failed": [], "ignored": [], "not_observed": []}
        for group in row.get("cargo", []):
            key = (group["manifest"], group["package"], group["target"])
            for name in group["tests"]:
                outcome = observed.get((key, name))
                bucket = {"ok": "passed", "FAILED": "failed", "ignored": "ignored", None: "not_observed"}[outcome]
                entry[bucket].append(f"{group['package']}/{group['target']}::{name}")
        if not row.get("cargo"):
            entry["verdict"] = "no-cargo-test"
        elif entry["failed"] or entry["not_observed"]:
            entry["verdict"] = "failed"
            bad += 1
        elif entry["passed"]:
            entry["verdict"] = "passed" if not entry["ignored"] else "passed-with-ignored"
        else:
            entry["verdict"] = "ignored-only"
        report.append(entry)
        print(f"{entry['position']:>2} {entry['key']:<14} {entry['verdict']:<20} ok={len(entry['passed'])} "
              f"failed={len(entry['failed'])} ignored={len(entry['ignored'])} missing={len(entry['not_observed'])}")
    (out / "result.json").write_text(json.dumps(
        {"schema_version": 1, "head": head, "manifest_ref": data.get("ref"), "cargo_exit": exits, "entries": report},
        ensure_ascii=False, indent=1) + "\n")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
