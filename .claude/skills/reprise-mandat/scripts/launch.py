"""One registered read-only CLI task under an externally launched supervisor."""
import argparse
from contextlib import contextmanager, closing
from dataclasses import dataclass
import errno
import fcntl
import hashlib
import json
import os
from pathlib import Path
import re
import select
import shutil
import signal
import sqlite3
import subprocess
import sys
import tempfile
from uuid import uuid4

if __name__ == "__main__":
    # Isolated Python deliberately omits the script directory from sys.path.
    sys.path.insert(0, str(Path(__file__).resolve().parent))

from operation import (
    HeldProcess, InitialOutcome, Mandate, RecoveryError, recover, resume_argv, verify_receipt,
)
from reprise import connect, record


FIELDS = {"client", "executable", "binary_sha256", "project", "task", "revision",
          "owner", "requester", "request", "expected_receipt", "scope"}
FORBIDDEN_STATES = {"paused", "withdrawn"}


@dataclass(frozen=True)
class Request:
    """The bounded launch manifest and its canonical digest, for one revision."""
    fields: dict
    digest: str
    raw: bytes

    def mandate(self, session):
        """Bind the registered task to the exact native session observed."""
        data = self.fields
        return Mandate(data["client"], Path(data["executable"]), data["binary_sha256"],
                       Path(data["project"]), session, data["task"], data["revision"],
                       data["owner"], data["requester"], data["expected_receipt"])

    @property
    def key(self):
        scope = [self.fields[k] for k in ("project", "task", "revision")]
        return hashlib.sha256(json.dumps(scope).encode()).hexdigest()


def read_manifest(path):
    """Validate a small UTF-8 manifest without granting rights from its text."""
    with path.open("rb") as source:
        raw = source.read(16385)
    if len(raw) > 16384:
        raise RecoveryError("manifest is too large")
    def unique_fields(items):
        """Reject conflicting duplicate manifest keys before validation."""
        data = dict(items)
        if len(data) != len(items):
            raise RecoveryError("duplicate manifest field")
        return data

    data = json.loads(raw, object_pairs_hook=unique_fields)
    if not isinstance(data, dict) or set(data) != FIELDS:
        raise RecoveryError("manifest fields do not match the contract")
    for key in FIELDS - {"revision"}:
        value = data[key]
        limit = 4096 if key in {"request", "project", "executable"} else 256
        if not isinstance(value, str) or not value.strip() or len(value) > limit or "\0" in value:
            raise RecoveryError(f"invalid manifest field: {key}")
    if data["client"] not in ("codex", "claude") or data["scope"] != "read-only":
        raise RecoveryError("unsupported client or scope")
    if type(data["revision"]) is not int or data["revision"] <= 0 or data["revision"] > 2**63-1:
        raise RecoveryError("invalid revision")
    if not re.fullmatch(r"[a-f0-9]{64}", data["binary_sha256"]):
        raise RecoveryError("invalid executable hash")
    if data["request"].startswith("-") or data["expected_receipt"] != data["expected_receipt"].strip():
        raise RecoveryError("request or receipt is not a literal argument")
    for name in ("project", "executable"):
        path = Path(data[name])
        if not path.is_absolute() or path.resolve(strict=True) != path:
            raise RecoveryError(f"{name} must be an absolute resolved path")
    if not Path(data["project"]).is_dir() or not Path(data["executable"]).is_file():
        raise RecoveryError("project directory or executable is invalid")
    return Request(data, hashlib.sha256(raw).hexdigest(), raw)


def private_dir(path):
    """Resolve a private, same-user directory already provisioned by the caller."""
    path = path.resolve(strict=True)
    metadata = path.stat()
    if not path.is_dir() or metadata.st_uid != os.getuid() or metadata.st_mode & 0o077:
        raise RecoveryError("use a private directory owned by the supervisor")
    return path


def write_json(path, data):
    """Publish a complete durable JSON record, preserving the previous record on failure."""
    with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as out:
        temporary = Path(out.name)
        try:
            out.write((json.dumps(data, ensure_ascii=False, sort_keys=True) + "\n").encode())
            out.flush()
            os.fsync(out.fileno())
            os.replace(temporary, path)
            descriptor = os.open(path.parent, os.O_RDONLY | os.O_DIRECTORY)
            try:
                os.fsync(descriptor)
            finally:
                os.close(descriptor)
        finally:
            temporary.unlink(missing_ok=True)


@contextmanager
def locked(job):
    """Order operator controls and process creation for this registered mandate."""
    with (job / "control.lock").open("rb") as handle:
        fcntl.flock(handle, fcntl.LOCK_EX)
        yield


def verified_launcher(req):
    """Match the pinned path to the named client in the trusted service profile."""
    candidate = req.mandate(str(uuid4()))
    configured = shutil.which(candidate.client)
    if configured is None or Path(configured).resolve(strict=True) != candidate.executable:
        raise RecoveryError("executable is not the selected CLI in this environment")
    return candidate, resume_argv(candidate)


def register(spool, manifest):
    """Reserve one directory for the explicit project/task/revision; start nothing."""
    req = read_manifest(manifest)
    verified_launcher(req)
    job = private_dir(spool) / req.key
    job.mkdir(mode=0o700)
    (job / "control.lock").touch(mode=0o600, exist_ok=False)
    os.mkfifo(job / "notify", 0o600)
    with (job / "manifest.json").open("xb") as out:
        out.write(req.raw)
        out.flush()
        os.fsync(out.fileno())
    write_json(job / "control.json", {"state": "approved", "manifest_sha256": req.digest})
    write_json(job / "status.json", {"phase": "registered", "manifest_sha256": req.digest})
    descriptor = os.open(job.parent, os.O_RDONLY | os.O_DIRECTORY)
    try:
        os.fsync(descriptor)
    finally:
        os.close(descriptor)
    return job


def snapshot(job, req):
    """Read the operator control and reject a different registered manifest."""
    decision = json.loads((job / "control.json").read_text())
    if decision.get("manifest_sha256") != req.digest or job.name != req.key:
        raise RecoveryError("registered manifest identity does not match")
    return decision


def control(job, action, trace_sha256=None, reference=None):
    """Persist a pause, withdrawal or explicit interruption reconciliation."""
    job = private_dir(job)
    req = read_manifest(job / "manifest.json")
    with locked(job):
        decision = snapshot(job, req)
        if decision["state"] == "withdrawn":
            raise RecoveryError("withdrawal is final for this revision")
        if action in FORBIDDEN_STATES:
            decision = {"state": action, "manifest_sha256": req.digest}
        elif action == "confirm":
            status = json.loads((job / "status.json").read_text())
            if (decision["state"] != "approved" or status.get("phase") != "awaiting_reconciliation"
                    or trace_sha256 != status.get("initial_sha256")
                    or not reference or not reference.strip() or len(reference) > 256):
                raise RecoveryError("cannot confirm this interruption")
            decision = {"state": "confirmed", "manifest_sha256": req.digest,
                        "initial_sha256": trace_sha256, "reference": reference}
        else:
            raise RecoveryError("unknown control")
        write_json(job / "control.json", decision)
        try:
            fd = os.open(job / "notify", os.O_WRONLY | os.O_NONBLOCK)
        except OSError as error:
            if error.errno != errno.ENXIO:
                raise
        else:
            try:
                os.write(fd, b"1")
            except BlockingIOError:
                # A full pipe already has a pending wake; SQLite is not polled.
                pass
            finally:
                os.close(fd)


def run(job, *, launcher=subprocess.Popen):
    """Hold the new native child; reconcile and resume at most once if approved.

    Durable status and receipts survive the invoking terminal. No existing
    session is requested at initial launch. Errors never permit a second run.
    The launcher injection is used only by the isolated fixture.
    """
    job = private_dir(job)
    req = read_manifest(job / "manifest.json")
    status = job / "status.json"
    initial = job / "initial.jsonl"
    ledger = job / "ledger.sqlite"
    attempts = job / "attempts.sqlite"
    notify = os.open(job / "notify", os.O_RDWR | os.O_NONBLOCK)
    phase = "registered"
    child = None
    try:
        with locked(job):
            if snapshot(job, req)["state"] != "approved":
                raise RecoveryError("initial launch is not authorized")
            if json.loads(status.read_text()).get("phase") != "registered":
                raise RecoveryError("this registered job has already started")
            candidate, resume_command = verified_launcher(req)
            # Both adapters place the explicit resume flag, ID and prompt at the end.
            argv = resume_command[:-3]
            if candidate.client == "claude":
                argv += ["--session-id", candidate.session]
            argv += [req.fields["request"]]
            phase = "starting"
            write_json(status, {"phase": phase})
            with (job / "initial.stderr").open("xb") as err:
                child = launcher(argv, cwd=candidate.project, stdin=subprocess.DEVNULL,
                                 stdout=subprocess.PIPE, stderr=err, start_new_session=True)
        held = None
        session = None
        with initial.open("xb") as out:
            with child.stdout as stream:
                for raw in stream:
                    out.write(raw)
                    out.flush()
                    try:
                        event = json.loads(raw)
                    except (ValueError, UnicodeError):
                        continue
                    if not isinstance(event, dict):
                        continue
                    if candidate.client == "codex" and event.get("type") == "thread.started":
                        native = event.get("thread_id")
                    elif candidate.client == "claude" and event.get("type") == "system" and event.get("subtype") == "init":
                        native = event.get("session_id")
                        if native != candidate.session:
                            continue
                    else:
                        continue
                    if session is not None or not isinstance(native, str):
                        continue
                    session = native
                    mandate = req.mandate(session)
                    if child.poll() is None:
                        held = HeldProcess.from_initial_event(mandate, child, event, initial)
                    with closing(connect(ledger)) as db:
                        record(db, str(mandate.project), session, mandate.task, mandate.revision,
                               "ready", "registered mandate " + req.digest)
                    write_json(status, {"phase": "running", "session": session, "pid": child.pid})
            os.fsync(out.fileno())
        code = child.wait()
        if session is None:
            raise RecoveryError("initial native session was not identified")
        if code == 0:
            digest = verify_receipt(mandate, initial, code)
            write_json(status, {"phase": "result", "session": session, "resumed": False,
                                "receipt_sha256": digest})
            return
        if held is None:
            raise RecoveryError("no live process enrollment; recovery is unsafe")
        held.verify_interrupted()
        held.verify_initial_receipt_absent()
        with initial.open("rb") as source:
            initial_digest = hashlib.file_digest(source, "sha256").hexdigest()
        with locked(job):
            if snapshot(job, req)["state"] != "approved":
                raise RecoveryError("task is paused or withdrawn")
            write_json(status, {"phase": "awaiting_reconciliation", "session": session,
                                "initial_sha256": initial_digest, "initial_exit": code})
        while True:
            decision = snapshot(job, req)
            if decision["state"] in FORBIDDEN_STATES:
                raise RecoveryError("task is paused or withdrawn")
            if decision["state"] == "confirmed":
                break
            select.select([notify], [], [])
            os.read(notify, 4096)

        @contextmanager
        def admitted(exact):
            """Revalidate the exclusive, trace-bound operator decision through launch."""
            with locked(job):
                current = snapshot(job, req)
                if (exact != mandate or current["state"] != "confirmed"
                        or current.get("initial_sha256") != initial_digest):
                    raise RecoveryError("recovery authorization changed")
                with initial.open("rb") as source:
                    if hashlib.file_digest(source, "sha256").hexdigest() != initial_digest:
                        raise RecoveryError("initial trace changed")
                write_json(status, {"phase": "resuming", "session": session})
                yield InitialOutcome.INTERRUPTED_WITHOUT_RECEIPT

        token, digest = recover(held, ledger, attempts, job, admitted, launcher=launcher)
        write_json(status, {"phase": "result", "session": session, "resumed": True,
                            "claim": token, "receipt_sha256": digest})
    except (OSError, ValueError, sqlite3.Error, RecoveryError) as error:
        if child is not None and child.poll() is None:
            try:
                if os.getpgid(child.pid) == child.pid:
                    os.killpg(child.pid, signal.SIGTERM)
            except ProcessLookupError:
                pass
        if phase != "registered":
            last = json.loads(status.read_text())
            write_json(status, {**last, "previous_phase": last["phase"],
                                "phase": "blocked", "diagnostic": str(error)})
        raise
    finally:
        os.close(notify)


def main():
    """Expose registration, worker and operator control without managing services."""
    os.umask(0o077)
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    inscription = commands.add_parser("register")
    inscription.add_argument("spool", type=Path)
    inscription.add_argument("manifest", type=Path)
    worker = commands.add_parser("run")
    worker.add_argument("job", type=Path)
    operator = commands.add_parser("control")
    operator.add_argument("job", type=Path)
    operator.add_argument("action", choices=("paused", "withdrawn", "confirm"))
    operator.add_argument("--trace-sha256")
    operator.add_argument("--reference")
    args = parser.parse_args()
    try:
        if args.command == "register":
            print(register(args.spool, args.manifest))
        elif args.command == "run":
            run(args.job)
        else:
            control(args.job, args.action, args.trace_sha256, args.reference)
    except (OSError, ValueError, sqlite3.Error, RecoveryError) as error:
        parser.exit(1, f"cont-launch: {error}\n")


if __name__ == "__main__":
    main()
