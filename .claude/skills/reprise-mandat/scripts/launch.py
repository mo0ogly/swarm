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
from uuid import UUID, uuid4

if __name__ == "__main__":
    # Isolated Python deliberately omits the script directory from sys.path.
    sys.path.insert(0, str(Path(__file__).resolve().parent))

from operation import (
    read_events, HeldProcess, InitialOutcome, Mandate, RecoveryError, codex_model_args, recover, resume_argv,
    interrupted_trace_digest, receipt_stream_digest, unique_fields, verify_receipt,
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
                       data["owner"], data["requester"], data["expected_receipt"],
                       data.get("model"), data["request"])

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
    data = json.loads(raw, object_pairs_hook=unique_fields)
    if not isinstance(data, dict) or not FIELDS <= data.keys() <= FIELDS | {"model", "recovery"}:
        raise RecoveryError("manifest fields do not match the contract")
    for key in FIELDS - {"revision"}:
        value = data[key]
        limit = 4096 if key in {"request", "project", "executable"} else 256
        if not isinstance(value, str) or not value.strip() or len(value) > limit or "\0" in value:
            raise RecoveryError(f"invalid manifest field: {key}")
    if data["client"] not in ("codex", "claude") or data["scope"] != "read-only":
        raise RecoveryError("unsupported client or scope")
    if "recovery" in data and data["recovery"] != "kernel-crash-v1":
        raise RecoveryError("unsupported recovery policy")
    if "model" in data:
        codex_model_args(data["client"], data["model"])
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
    """Read a decision for this exact registration. Invalid records refuse."""
    try:
        decision = json.loads((job / "control.json").read_text(), object_pairs_hook=unique_fields)
    except (OSError, ValueError) as error:
        raise RecoveryError("operator control could not be read") from error
    if not isinstance(decision, dict):
        raise RecoveryError("operator control is not an object")
    if decision.get("manifest_sha256") != req.digest or job.name != req.key:
        raise RecoveryError("registered manifest identity does not match")
    state = decision.get("state")
    fields = {"state", "manifest_sha256"}
    if state == "confirmed":
        fields.update(("initial_sha256", "reference"))
        digest = decision.get("initial_sha256")
        reference = decision.get("reference")
        if (not isinstance(digest, str) or not re.fullmatch(r"[a-f0-9]{64}", digest)
                or not isinstance(reference, str) or not reference.strip() or len(reference) > 256):
            raise RecoveryError("operator confirmation is invalid")
    elif state not in ("approved", "paused", "withdrawn"):
        raise RecoveryError("operator control state is invalid")
    if set(decision) != fields:
        raise RecoveryError("operator control fields do not match the state")
    return decision


def read_status(path):
    """Read one unambiguous status object or refuse without changing the job."""
    try:
        status = json.loads(path.read_text(), object_pairs_hook=unique_fields)
    except (OSError, ValueError) as error:
        raise RecoveryError("worker status could not be read") from error
    if not isinstance(status, dict):
        raise RecoveryError("worker status is not an object")
    return status


def delivery_state(job, req, status, decision):
    """Recheck a stored result under the operator lock, without starting a client.

    The historical exit status is implicit in result. Verify the retained bytes
    and, for resumed work, the confirmed interruption and exact journal entry.
    A recorded acknowledgement is neither user approval nor live transport proof.
    """
    resumed = status.get("resumed")
    session = status.get("session")
    fields = {"phase", "session", "resumed", "receipt_sha256"}
    if type(resumed) is not bool or set(status) != fields | ({"claim"} if resumed else set()):
        raise RecoveryError("inconsistent result fields")
    try:
        for value in [session] + ([status["claim"]] if resumed else []):
            if not isinstance(value, str) or str(UUID(value)) != value:
                raise RecoveryError("invalid result identity")
        trace = job / status["claim"] / "stdout.jsonl" if resumed else job / "initial.jsonl"
        if trace.resolve(strict=True) != trace or not trace.is_file():
            raise RecoveryError("invalid result stream path")
        mandate = req.mandate(session)
        digest = receipt_stream_digest(mandate, trace)
        if digest != status["receipt_sha256"]:
            raise RecoveryError("stored receipt digest mismatch")
        journal = job / "attempts.sqlite"
        if not resumed:
            if decision["state"] == "confirmed":
                raise RecoveryError("initial result conflicts with an interruption confirmation")
            if journal.exists() or journal.is_symlink():
                raise RecoveryError("initial result conflicts with recovery journal")
            return "local"
        if decision["state"] != "confirmed":
            raise RecoveryError("initial confirmation unavailable for resumed result")
        check_initial_trace(job, req, session, decision["initial_sha256"])
        if journal.is_symlink() or not journal.is_file():
            raise RecoveryError("missing or invalid recovery journal")
        with closing(sqlite3.connect(journal.as_uri() + "?mode=ro", uri=True)) as db:
            rows = db.execute(
                "SELECT state, acknowledgement FROM attempts WHERE project=? AND session=? "
                "AND task=? AND revision=? AND token=? AND receipt=?",
                (str(mandate.project), session, mandate.task, mandate.revision,
                 status["claim"], digest),
            ).fetchall()
    except (OSError, ValueError, sqlite3.Error) as error:
        raise RecoveryError("cannot reconcile stored receipt") from error
    if rows == [("received", None)]:
        return "received"
    if len(rows) == 1:
        state, reference = rows[0]
        if state == "delivered" and isinstance(reference, str) and reference.strip():
            return "delivered"
    raise RecoveryError("receipt and recovery journal disagree")


def check_interruption(job, req, status):
    """Reconcile a waiting status with one retained trace under the job lock.

    Refuse inconsistent exit, session or bytes before confirming or reporting
    the next step. This does not claim work or establish supervisor liveness.
    """
    session = status.get("session")
    if (set(status) != {"phase", "session", "initial_sha256", "initial_exit"}
            or status["phase"] != "awaiting_reconciliation"
            or type(status["initial_exit"]) is not int or status["initial_exit"] == 0):
        raise RecoveryError("inconsistent interruption status")
    check_initial_trace(job, req, session, status["initial_sha256"])


def check_initial_trace(job, req, session, digest):
    """Verify one canonical session and its uninterrupted evidence chain.

    Read only the original file under the private job lock. Refuse missing,
    redirected, inconsistent or altered bytes without launching a client.
    """
    trace = job / "initial.jsonl"
    try:
        if not isinstance(session, str) or str(UUID(session)) != session:
            raise RecoveryError("invalid interruption identity")
        if trace.resolve(strict=True) != trace or not trace.is_file():
            raise RecoveryError("invalid initial stream path")
        if interrupted_trace_digest(req.mandate(session), trace) != digest:
            raise RecoveryError("interrupted trace digest mismatch")
    except (OSError, ValueError) as error:
        raise RecoveryError("cannot reconcile interrupted trace") from error


def inspect(job):
    """Report the stored phase and the next check without launching or claiming.

    Phase is a durable observation, never process liveness or requester delivery.
    Read under the operator lock and reject ambiguous or mismatched records.
    """
    job = private_dir(job)
    req = read_manifest(job / "manifest.json")
    with locked(job):
        current = snapshot(job, req)
        decision = current["state"]
        status = read_status(job / "status.json")
        phase = status.get("phase")
        actions = {
            "registered": "check_initial_launch_eligibility",
            "starting": "check_supervisor",
            "running": "check_supervisor",
            "awaiting_reconciliation": "reconcile_initial_trace",
            "resuming": "check_claim_and_receipt",
            "result": "verify_requester_receipt",
            "blocked": "reconcile_blocked_attempt",
        }
        if not isinstance(phase, str) or phase not in actions:
            raise RecoveryError("worker phase is invalid")
        if phase == "registered" and status.get("manifest_sha256") != req.digest:
            raise RecoveryError("registered status does not match the manifest")
        if phase in ("awaiting_reconciliation", "result"):
            key = "initial_sha256" if phase == "awaiting_reconciliation" else "receipt_sha256"
            digest = status.get(key)
            if not isinstance(digest, str) or not re.fullmatch(r"[a-f0-9]{64}", digest):
                raise RecoveryError("worker status digest is invalid")
        next_check = actions[phase]
        extra = {}
        if phase == "awaiting_reconciliation":
            check_interruption(job, req, status)
            if decision == "confirmed":
                if current["initial_sha256"] != status["initial_sha256"]:
                    raise RecoveryError("confirmation and interrupted trace disagree")
                next_check = "check_supervisor"
        if phase == "result":
            extra["delivery"] = delivery_state(job, req, status, current)
            if extra["delivery"] == "delivered":
                next_check = "review_remaining_criteria"
        if decision in FORBIDDEN_STATES and phase in ("registered", "awaiting_reconciliation"):
            next_check = "respect_operator_decision"
        return {"task": req.fields["task"], "revision": req.fields["revision"],
                "phase": phase, "decision": decision, "next_check": next_check, **extra}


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
            status = read_status(job / "status.json")
            if (decision["state"] != "approved" or status.get("phase") != "awaiting_reconciliation"
                    or not isinstance(trace_sha256, str) or not re.fullmatch(r"[a-f0-9]{64}", trace_sha256)
                    or trace_sha256 != status.get("initial_sha256")
                    or not isinstance(reference, str) or not reference.strip() or len(reference) > 256):
                raise RecoveryError("cannot confirm this interruption")
            check_interruption(job, req, status)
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


def kernel_crash(pid):
    """Observe a held child's kernel core-dump status before reaping it.

    Leave exit collection to Popen. Only synchronous fault classes are eligible.
    This does not read core contents, identify a sender or prove a root cause.
    """
    info = os.waitid(os.P_PID, pid, os.WEXITED | os.WNOWAIT)
    faults = (signal.SIGSEGV, signal.SIGBUS, signal.SIGILL, signal.SIGFPE)
    if info.si_pid == pid and info.si_code == os.CLD_DUMPED and info.si_status in faults:
        return int(info.si_status)
    return None


def clean_start(mandate, trace):
    """Require a persisted Claude prompt or a started Codex turn before auto recovery.

    Use only the registered session. No readable output, tool, duplicate prompt
    or uncertain schema qualifies. Failure leaves explicit reconciliation in place.
    """
    try:
        events = read_events(mandate, trace.read_bytes())
        if mandate.client == "codex":
            return [e["type"] for e in events] == ["thread.started", "turn.started"]
        if any(e.get("type") != "system" or e.get("subtype") not in
               ("init", "commands_changed", "thinking_tokens") for e in events):
            return False
        config = Path(os.environ.get("CLAUDE_CONFIG_DIR") or Path.home() / ".claude")
        paths = list((config / "projects").glob("*/" + mandate.session + ".jsonl"))
        if len(paths) != 1 or paths[0].resolve(strict=True) != paths[0]:
            return False
        prompts = []
        with paths[0].open(encoding="utf-8") as source:
            for line in source:
                item = json.loads(line, object_pairs_hook=unique_fields)
                if not isinstance(item, dict):
                    return False
                if item.get("type") == "user":
                    if (item.get("sessionId") != mandate.session or item.get("isMeta")
                            or item.get("cwd") != str(mandate.project)):
                        return False
                    prompts.append(item["message"]["content"])
                elif item.get("type") not in ("session-owner", "queue-operation", "attachment",
                                               "data-flow-records", "atis-latch"):
                    return False
        return prompts == [mandate.request]
    except (OSError, KeyError, TypeError, ValueError, RecoveryError):
        return False


def run(job, *, launcher=subprocess.Popen):
    """Hold the new native child; reconcile and resume at most once if approved.

    Durable status and receipts survive the invoking terminal. No existing
    session is requested at initial launch. Errors never permit a second run.
    Only an explicitly enrolled crash policy can reconcile a pre-output
    kernel fault automatically. Ambiguous interruptions require confirmation.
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
            if read_status(status) != {"phase": "registered", "manifest_sha256": req.digest}:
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
        fault = None
        if held is not None and req.fields.get("recovery") == "kernel-crash-v1":
            fault = kernel_crash(child.pid)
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
        initial_digest = held.verify_initial_receipt_absent()
        with locked(job):
            if snapshot(job, req)["state"] != "approved":
                raise RecoveryError("task is paused or withdrawn")
            write_json(status, {"phase": "awaiting_reconciliation", "session": session,
                                "initial_sha256": initial_digest, "initial_exit": code})
        if fault is not None and code == -fault and clean_start(mandate, initial):
            # The normal control transaction rechecks the approved revision,
            # status and digest. A concurrent pause or withdrawal wins.
            control(job, "confirm", initial_digest,
                    "kernel-crash-v1 CLD_DUMPED signal=" + str(fault))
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
                write_json(status, {"phase": "resuming", "session": session})
                yield InitialOutcome.INTERRUPTED_WITHOUT_RECEIPT

        token, digest = recover(
            held, ledger, attempts, job, admitted,
            confirmed_initial_sha256=initial_digest, launcher=launcher,
        )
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
            try:
                last = read_status(status)
                write_json(status, {**last, "previous_phase": last["phase"],
                                    "phase": "blocked", "diagnostic": str(error)})
            except (OSError, ValueError, KeyError, TypeError, RecoveryError) as reporting_error:
                error.add_note(f"Could not persist blocked status: {reporting_error}")
        raise
    finally:
        os.close(notify)


def main():
    """Expose registration, read-only inspection, worker and operator control."""
    os.umask(0o077)
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    inscription = commands.add_parser("register")
    inscription.add_argument("spool", type=Path)
    inscription.add_argument("manifest", type=Path)
    worker = commands.add_parser("run")
    worker.add_argument("job", type=Path)
    inspection = commands.add_parser("inspect")
    inspection.add_argument("job", type=Path)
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
        elif args.command == "inspect":
            print(json.dumps(inspect(args.job)))
        else:
            control(args.job, args.action, args.trace_sha256, args.reference)
    except (OSError, ValueError, sqlite3.Error, RecoveryError) as error:
        parser.exit(1, f"cont-launch: {error}\n")


if __name__ == "__main__":
    main()
