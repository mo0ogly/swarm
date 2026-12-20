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
visible in the log files.

Attribution: a test is credited from a line where its full name and its
outcome are adjacent (`test NAME ... ok`), or from the libtest `failures:`
list. No other line can produce an outcome. When foreign output separates a
name from its outcome, the test is credited as passed only by reconciliation:
the Cargo process exited 0 and its `test result:` totals account for exactly
the requested names. Such tests are listed in `reconciled` in the receipt;
without that reconciliation they are reported as not observed.

Source identity: the runner refuses to start when a tracked file is modified
or an untracked Rust or Cargo file exists. Failed Git observations refuse.
The runner records HEAD, its tree, the
manifest base and whether that base is an ancestor of HEAD. The same state is
read again after the last Cargo process; a difference fails the run
(`sources.stable` false) because the verdicts can no longer be bound to the
recorded commit. Ignored files (build outputs) are outside this control.
"""
import argparse
import json
import os
import re
import subprocess
import sys
from pathlib import Path

# An outcome counts only when adjacent to the full test name on one line.
# libtest appends the ignore reason after the outcome: `... ignored, <reason>`.
STRICT = re.compile(r"test (\S+) \.\.\. (?:(ok|FAILED|ignored)\s*$|(ignored), )")
ANNOUNCED = re.compile(r"test (\S+) \.\.\. ")
TOTALS = re.compile(r"^test result: \w+\. (\d+) passed; (\d+) failed; (\d+) ignored;")
SOURCE_SUFFIXES = (".rs", ".toml", ".lock")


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
    if target.startswith("example:"):
        selector = ["--example", target.split(":", 1)[1]]
    else:
        selector = {"lib": ["--lib"], "bins": ["--bins"]}.get(target, ["--test", target])
    return ["cargo", "test", "--offline", "--locked", "--manifest-path", manifest, "-p", package, *selector,
            "--", "--exact", *(["--include-ignored"] if include_ignored else []),
            *(["--test-threads=1"] if serial else []), *sorted(names)]


def parse_log(text, names, exit_code):
    """Return ({full test name: outcome}, reconciled names) for one Cargo log.

    A requested name is credited from a line where name and outcome are
    adjacent, or as FAILED from the `failures:` list. A name announced without
    an adjacent outcome is credited `ok` only when `exit_code` is 0 and the
    `test result:` totals equal the requested set exactly; it is then also
    returned in the reconciled set. A failure wins over a pass.
    """
    seen, announced, in_failures, totals = {}, set(), False, [0, 0, 0]
    rank = {"FAILED": 2, "ok": 1, "ignored": 0}
    for line in text.splitlines():
        if (t := TOTALS.match(line)):
            totals = [a + int(b) for a, b in zip(totals, t.groups())]
            in_failures = False
            continue
        if line.strip() == "failures:":
            in_failures = True
            continue
        name, outcome = None, None
        if (m := STRICT.search(line)):
            name, outcome = m.group(1), m.group(2) or m.group(3)
        elif in_failures and line.startswith("    ") and line.strip() in names:
            name, outcome = line.strip(), "FAILED"
        elif (m := ANNOUNCED.search(line)) and m.group(1) in names:
            announced.add(m.group(1))
        if name in names and rank[outcome] >= rank.get(seen.get(name, "ignored"), 0):
            seen[name] = outcome
    unresolved = announced - set(seen)
    passed, failed, ignored = totals
    accounted = (exit_code == 0 and failed == 0 and passed + ignored == len(names)
                 and passed == sum(1 for o in seen.values() if o == "ok") + len(unresolved))
    reconciled = unresolved if accounted else set()
    for name in reconciled:
        seen[name] = "ok"
    return seen, reconciled


def run_target(index, key, names, target_dirs, out, repo, include_ignored=False, serial=False):
    """Run one Cargo target; return {test name: outcome}, reconciled names, exit code."""
    command = command_for(key, names, include_ignored, serial)
    log_target = key[2].replace(":", "-", 1)
    log = out / f"{index:02d}-{key[1]}-{log_target}.log"
    env = dict(os.environ, CARGO_TARGET_DIR=target_dirs[key[0]])
    with log.open("w") as handle:
        handle.write("$ " + " ".join(command) + "\n")
        handle.flush()
        code = subprocess.run(command, cwd=repo, env=env, stdout=handle, stderr=subprocess.STDOUT).returncode
    seen, reconciled = parse_log(log.read_text(errors="replace"), set(names), code)
    return seen, reconciled, code


def source_changes(porcelain):
    """Read NUL-delimited Git status without guessing the quoted path format.

    Tracked changes and untracked Rust/Cargo files block attribution. Rename
    records carry a second path. A malformed status refuses the observation.
    """
    if porcelain and not porcelain.endswith(bytes(1)):
        refuse("unterminated Git source status")
    entries = iter(porcelain.split(bytes(1))[:-1])
    blocking, other = [], []
    for record in entries:
        if len(record) < 4 or record[2:3] != b" ":
            refuse("malformed Git source status")
        state = record[:2]
        path = record[3:].decode("utf-8", errors="backslashreplace")
        if state == b"??" and not path.endswith(SOURCE_SUFFIXES):
            other.append(path)
            continue
        description = f"{state.decode('ascii')} {path}"
        if b"R" in state or b"C" in state:
            previous = next(entries, None)
            if not previous:
                refuse("Git source status misses a rename origin")
            description += " <- " + previous.decode("utf-8", errors="backslashreplace")
        blocking.append(description)
    return blocking, sorted(other)


def source_state(repo, base):
    """Read the commit, tree, base relation and dirty paths or refuse the run.

    Git failures are never interpreted as an empty status. Exit 1 from the
    ancestry query alone means a verified non-ancestor rather than an error.
    """
    def git(*args, expected=(0,)):
        result = subprocess.run(["git", *args], capture_output=True, cwd=repo)
        if result.returncode not in expected:
            refuse(f"cannot read Git source state ({args[0]}, exit {result.returncode})")
        return result

    status = git("status", "--porcelain=v1", "-z", "--untracked-files=all").stdout
    blocking, other = source_changes(status)
    head = git("rev-parse", "--verify", "HEAD").stdout.decode("ascii").strip()
    tree = git("rev-parse", "--verify", "HEAD^{tree}").stdout.decode("ascii").strip()
    ancestor = bool(base) and git("merge-base", "--is-ancestor", base, head, expected=(0, 1)).returncode == 0
    return {"head": head, "tree": tree, "base": base, "base_is_ancestor": ancestor,
            "blocking_changes": blocking, "untracked_other": other}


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
    repo = subprocess.run(["git", "rev-parse", "--show-toplevel"], capture_output=True, text=True, check=True).stdout.strip()
    before = source_state(repo, data.get("ref"))
    if before["blocking_changes"]:
        refuse("sources differ from HEAD: " + "; ".join(before["blocking_changes"][:5]))
    out.mkdir(parents=True)

    observed, exits, reconciled = {}, {}, []
    for index, (key, names) in enumerate(sorted(targets.items()), 1):
        print(f"[{index}/{len(targets)}] {key[1]} {key[2]} ({len(names)} tests)", flush=True)
        seen, credited, code = run_target(index, key, names, target_dirs, out, repo, args.include_ignored, "/".join(key) in serial)
        reconciled += [f"{key[1]}/{key[2]}::{name}" for name in sorted(credited)]
        exits[key] = code
        for name, outcome in seen.items():
            observed[(key, name)] = outcome

    after = source_state(repo, data.get("ref"))
    stable = after == before
    report, bad = verdicts(rows, observed, exits)
    bad = bad or not stable
    for entry in report:
        print(f"{entry['position']:>2} {entry['key']:<14} {entry['verdict']:<20} ok={len(entry['passed'])} "
              f"failed={len(entry['failed'])} ignored={len(entry['ignored'])} missing={len(entry['not_observed'])}")
    for key, code in sorted(exits.items()):
        if code != 0:
            print(f"cargo exit {code}: {'/'.join(key)}")
    if not stable:
        print("sources changed during the run: verdicts are not bound to the recorded commit")
    (out / "result.json").write_text(json.dumps(
        {"schema_version": 3, "head": before["head"], "sources": dict(before, stable=stable, after=None if stable else after),
         "reconciled": reconciled, "manifest_ref": data.get("ref"), "include_ignored": args.include_ignored,
         "serial_targets": sorted(serial & {"/".join(k) for k in targets}),
         "cargo_exit": {"/".join(k): c for k, c in exits.items()}, "entries": report},
        ensure_ascii=False, indent=1) + "\n")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
