#!/usr/bin/env python3
"""Run the BIBA acceptance (recette) manifest and report one verdict per entry.

The manifest (`biba-recette-61.json`) lists, for each of the 60 R233 entries and
the final milestone 61, the Rust tests related to it, grouped by Cargo target
and named by their full libtest path. This runner executes each Cargo target
once with the union of the names requested by all entries, selected with
`--exact`, then attributes every observed test line back to the entries by
that full path: a test of the same function name in another module is neither
run nor credited.

Usage:
    biba_recette.py --manifest M --out DIR --target-dir rust/Cargo.toml=PATH \
        [--target-dir OTHER/Cargo.toml=PATH] [--only KEY ...] [--include-ignored] [--list]

Preconditions: `TMPDIR` must be set by the caller to a directory outside
`/tmp`; every Cargo manifest of the selection needs a `--target-dir` entry
(the runner refuses to fall back to an in-tree `target/`). The output
directory must not exist.

Outputs: `DIR/<n>-<package>-<target>.log` (original Cargo output),
`DIR/result.json` (per entry: tests passed, failed, ignored, not observed) and
a summary on stdout. Exit code 0 only when every Cargo process exited 0, no
test failed and none is missing; 1 otherwise; 2 on a refused precondition.
A Cargo process that exits non-zero without a named failed test (build error,
panic outside a test) marks every entry using that target `target-error`.

Serial targets: the manifest lists in `serial_targets` the targets whose tests
share one retained fixture. They always run with `--test-threads=1`; the
command line written at the top of each log shows it.

Limits: a green entry means the named tests passed on the checked-out sources
with the test profile. It proves neither the delivered binary, nor an
operational journey, nor a native acceptance. Ignored tests are reported as
ignored, never as passed. With `--include-ignored` they are executed: the
caller must then provide what each one requires through the environment (for
example a retained source fixture or a delivered binary and its digest); a
missing precondition makes the test fail, which is reported as a failure.
There is no global watchdog: Cargo runs to its own end and its progress is
visible in the log files. A test that prints on stdout while another test of
the same process reports its outcome can lose its own outcome line; it is then
reported as not observed, never as passed.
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


def command_for(key, names, include_ignored, serial):
    """Cargo command of one target: exact selection, optional serial execution."""
    manifest, package, target = key
    selector = {"lib": ["--lib"], "bins": ["--bins"]}.get(target, ["--test", target])
    return ["cargo", "test", "--offline", "--locked", "--manifest-path", manifest, "-p", package, *selector,
            "--", "--exact", *(["--include-ignored"] if include_ignored else []),
            *(["--test-threads=1"] if serial else []), *sorted(names)]


def parse_log(text, names):
    """Return {full test name: outcome} for the requested names found in a log.

    Only a full libtest path equal to a requested name is credited. When a
    name is reported several times, a failure wins over a pass.
    """
    seen, pending = {}, None
    rank = {"FAILED": 2, "ok": 1, "ignored": 0}
    for line in text.splitlines():
        m = LINE.search(line)
        if m:
            name, outcome = m.group(1), m.group(2)
            if not outcome and (o := OUTCOME.search(line[m.end():])):
                outcome = o.group(1)  # foreign output sits between the name and the outcome
            pending = None if outcome else name
        elif pending and (o := OUTCOME.search(line)):
            name, outcome, pending = pending, o.group(1), None
        else:
            continue
        if outcome and name in names and rank[outcome] >= rank.get(seen.get(name, "ignored"), 0):
            seen[name] = outcome
    return seen


def run_target(index, key, names, target_dirs, out, repo, include_ignored=False, serial=False):
    """Run one Cargo target; return {test name: outcome} and the exit code."""
    command = command_for(key, names, include_ignored, serial)
    log = out / f"{index:02d}-{key[1]}-{key[2]}.log"
    env = dict(os.environ, CARGO_TARGET_DIR=target_dirs[key[0]])
    with log.open("w") as handle:
        handle.write("$ " + " ".join(command) + "\n")
        handle.flush()
        code = subprocess.run(command, cwd=repo, env=env, stdout=handle, stderr=subprocess.STDOUT).returncode
    return parse_log(log.read_text(errors="replace"), names), code


def verdicts(rows, observed, exits):
    """Build the per-entry report; return (report, overall failure flag).

    `observed` maps (target key, full test name) to an outcome, `exits` maps a
    target key to its Cargo exit code. A non-zero exit that no named failed
    test explains is a target error for every entry using that target.
    """
    explained = {key for (key, _), outcome in observed.items() if outcome == "FAILED"}
    broken = {key for key, code in exits.items() if code != 0 and key not in explained}
    report, bad = [], any(code != 0 for code in exits.values())
    for row in rows:
        entry = {"position": row["position"], "key": row["key"], "id": row["id"],
                 "passed": [], "failed": [], "ignored": [], "not_observed": [], "target_errors": []}
        for group in row.get("cargo", []):
            key = (group["manifest"], group["package"], group["target"])
            if key in broken:
                entry["target_errors"].append("/".join(key))
            for name in group["tests"]:
                outcome = observed.get((key, name))
                bucket = {"ok": "passed", "FAILED": "failed", "ignored": "ignored", None: "not_observed"}[outcome]
                entry[bucket].append(f"{group['package']}/{group['target']}::{name}")
        if not row.get("cargo"):
            entry["verdict"] = "no-cargo-test"
        elif entry["target_errors"]:
            entry["verdict"] = "target-error"
        elif entry["failed"] or entry["not_observed"]:
            entry["verdict"] = "failed"
        elif entry["passed"]:
            entry["verdict"] = "passed" if not entry["ignored"] else "passed-with-ignored"
        else:
            entry["verdict"] = "ignored-only"
        bad = bad or entry["verdict"] in ("target-error", "failed")
        report.append(entry)
    return report, bad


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
    if data.get("schema_version") != 2:
        refuse("manifest schema_version 2 (full test paths) is required")
    serial = set(data.get("serial_targets", []))
    rows = [r for r in data["rows"] if not args.only or r["key"] in args.only]
    if args.only and len(rows) != len(set(args.only)):
        refuse("an --only key matches no manifest entry")
    targets = plan(rows)
    if args.list:
        for (manifest, package, target), names in sorted(targets.items()):
            mode = " (serial)" if "/".join((manifest, package, target)) in serial else ""
            print(f"{manifest} -p {package} {target}: {len(names)} tests{mode}")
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
        seen, code = run_target(index, key, names, target_dirs, out, repo, args.include_ignored, "/".join(key) in serial)
        exits[key] = code
        for name, outcome in seen.items():
            observed[(key, name)] = outcome

    report, bad = verdicts(rows, observed, exits)
    for entry in report:
        print(f"{entry['position']:>2} {entry['key']:<14} {entry['verdict']:<20} ok={len(entry['passed'])} "
              f"failed={len(entry['failed'])} ignored={len(entry['ignored'])} missing={len(entry['not_observed'])}")
    for key, code in sorted(exits.items()):
        if code != 0:
            print(f"cargo exit {code}: {'/'.join(key)}")
    (out / "result.json").write_text(json.dumps(
        {"schema_version": 2, "head": head, "manifest_ref": data.get("ref"), "include_ignored": args.include_ignored,
         "serial_targets": sorted(serial & {"/".join(k) for k in targets}),
         "cargo_exit": {"/".join(k): c for k, c in exits.items()}, "entries": report},
        ensure_ascii=False, indent=1) + "\n")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
