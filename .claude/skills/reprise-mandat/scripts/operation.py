"""One explicitly authorized read-only CLI recovery, owned by its supervisor."""
from dataclasses import dataclass
from enum import Enum
import hashlib
import json
import os
from pathlib import Path
import sqlite3
import subprocess
from uuid import UUID, uuid4

from reprise import pending


class RecoveryError(RuntimeError):
    """The supervisor must reconcile the failed or uncertain attempt."""


class InitialOutcome(Enum):
    """Supervisor's assessment from the original run and requester receipts."""
    INTERRUPTED_WITHOUT_RECEIPT = "interrupted_without_receipt"
    VOLUNTARY_STOP = "voluntary_stop"
    RECEIPT_FOUND = "receipt_found"
    UNKNOWN = "unknown"


@dataclass(frozen=True)
class Mandate:
    """A specific CLI session, decision, owner and previously approved receipt."""
    client: str
    executable: Path
    binary_sha256: str
    project: Path
    session: str
    task: str
    revision: int
    owner: str
    requester: str
    expected_receipt: str


@dataclass(frozen=True)
class HeldProcess:
    """Bind the parent's child and its dedicated process group to native identity."""
    mandate: Mandate
    child: subprocess.Popen
    initial_stdout: Path

    @classmethod
    def from_initial_event(cls, mandate, child, event, initial_stdout):
        """Enroll a live child and supervisor-owned stdout after native identity appears."""
        session = str(UUID(mandate.session))
        if session != mandate.session or not mandate.project.is_absolute():
            raise RecoveryError("noncanonical session or project")
        if mandate.project.resolve(strict=True) != mandate.project or not mandate.project.is_dir():
            raise RecoveryError("project must be a resolved directory")
        if not (mandate.task and mandate.owner and mandate.requester and
                mandate.expected_receipt and type(mandate.revision) is int and mandate.revision > 0):
            raise RecoveryError("incomplete mandate")
        if mandate.client == "codex":
            matches = event.get("type") == "thread.started" and event.get("thread_id") == session
        elif mandate.client == "claude":
            matches = (event.get("type") == "system" and event.get("subtype") == "init"
                       and event.get("session_id") == session)
        else:
            raise RecoveryError("unsupported client")
        if not isinstance(child.args, (list, tuple)) or not child.args:
            raise RecoveryError("the supervisor must own an argv-launched process")
        if Path(child.args[0]).resolve(strict=True) != mandate.executable:
            raise RecoveryError("initial launcher did not match the mandate")
        if not matches or child.poll() is not None or os.getpgid(child.pid) != child.pid:
            raise RecoveryError("initial session or process-group identity did not match")
        if Path(f"/proc/{child.pid}/cwd").resolve(strict=True) != mandate.project:
            raise RecoveryError("initial process directory did not match the mandate")
        return cls(mandate, child, initial_stdout.resolve(strict=True))

    def verify_initial_receipt_absent(self):
        """Check owned initial stdout after exit. Reject any completed or ambiguous run."""
        mandate = self.mandate
        try:
            events = [json.loads(line) for line in self.initial_stdout.read_text().splitlines() if line.strip()]
            if mandate.client == "codex":
                sessions = [event["thread_id"] for event in events if event["type"] == "thread.started"]
                messages = [event["item"]["text"] for event in events if event["type"] == "item.completed"
                            and event["item"]["type"] == "agent_message"]
                terminal = any(event["type"] in ("turn.completed", "turn.failed", "error")
                               for event in events)
            else:
                sessions = [event["session_id"] for event in events
                            if event["type"] == "system" and event.get("subtype") == "init"]
                messages = [block["text"] for event in events if event["type"] == "assistant"
                            for block in event["message"]["content"] if block["type"] == "text"]
                terminal = any(event["type"] == "result" for event in events)
            found = any(text.strip() == mandate.expected_receipt for text in messages)
        except (OSError, ValueError, KeyError, TypeError, AttributeError) as error:
            raise RecoveryError("initial receipt is indeterminate") from error
        if sessions != [mandate.session] or terminal or found:
            raise RecoveryError("initial session or receipt requires reconciliation")

    def verify_interrupted(self):
        """Require observed abnormal exit of the held child and an empty group."""
        code = self.child.poll()
        if code is None or code == 0:
            raise RecoveryError("held process is live or completed normally")
        try:
            os.killpg(self.child.pid, 0)
        except ProcessLookupError:
            return
        raise RecoveryError("the held process group still exists")


def resume_argv(mandate):
    """Verify the pinned entry executable and use the explicit native resume ID."""
    executable = mandate.executable
    if not executable.is_absolute() or executable.resolve(strict=True) != executable:
        raise RecoveryError("executable must be an absolute resolved path")
    with executable.open("rb") as source:
        if hashlib.file_digest(source, "sha256").hexdigest() != mandate.binary_sha256:
            raise RecoveryError("CLI executable changed")
    prompt = ("Reprends la dernière demande autorisée dans cette session. "
              "Qualification de lecture seule : n’utilise aucun outil et rends uniquement le reçu attendu.")
    if mandate.client == "codex":
        return [str(executable), "-s", "read-only", "exec",
                "--skip-git-repo-check", "--json", "resume", mandate.session, prompt]
    return [str(executable), "--print", "--verbose", "--output-format", "stream-json",
            "--tools", "", "--strict-mcp-config", "--mcp-config", '{"mcpServers":{}}',
            "--resume", mandate.session, prompt]


def verify_receipt(mandate, stdout, returncode):
    """Require native success, the exact resumed ID and the expected final result."""
    if returncode != 0:
        raise RecoveryError("resumed CLI did not exit successfully")
    try:
        events = [json.loads(line) for line in stdout.read_text().splitlines() if line.strip()]
        if not events or any(not isinstance(event, dict) for event in events):
            raise ValueError("non-object event")
        if mandate.client == "codex":
            sessions = [event.get("thread_id") for event in events if event["type"] == "thread.started"]
            endings = [event["type"] for event in events
                       if event["type"] in ("turn.completed", "turn.failed", "error")]
            items = [event["item"] for event in events
                     if event["type"] in ("item.started", "item.updated", "item.completed")]
            messages = [event["item"]["text"] for event in events if event["type"] == "item.completed"
                        and event["item"]["type"] == "agent_message"]
            matched = (events[0]["type"] == "thread.started"
                       and events[-1]["type"] == "turn.completed"
                       and sessions == [mandate.session] and endings == ["turn.completed"]
                       and messages and messages[-1].strip() == mandate.expected_receipt
                       and all(item["type"] in ("reasoning", "agent_message") for item in items))
        else:
            results = [event for event in events if event["type"] == "result"]
            sessions = [event.get("session_id") for event in events
                        if event["type"] == "system" and event.get("subtype") == "init"]
            tool_used = any(block.get("type") in ("tool_use", "tool_result")
                            for event in events if event["type"] in ("assistant", "user")
                            for block in event.get("message", {}).get("content", [])
                            if isinstance(block, dict))
            matched = (events[-1]["type"] == "result" and sessions == [mandate.session]
                       and len(results) == 1 and not tool_used
                       and results[0]["session_id"] == mandate.session
                       and results[0]["subtype"] == "success" and not results[0].get("is_error")
                       and results[0]["result"].strip() == mandate.expected_receipt)
    except (ValueError, KeyError, TypeError, AttributeError) as error:
        raise RecoveryError("invalid native receipt stream") from error
    if not matched:
        raise RecoveryError("native session, tool restriction or receipt did not match")
    with stdout.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest()


def claim(journal, mandate):
    """Commit one attempt per decision and exclude a second claimant per session."""
    token = str(uuid4())
    try:
        with sqlite3.connect(journal) as db:
            db.execute("CREATE TABLE IF NOT EXISTS attempts (project TEXT, session TEXT, task TEXT, "
                       "revision INTEGER, token TEXT UNIQUE, state TEXT, receipt TEXT, acknowledgement TEXT, "
                       "PRIMARY KEY(project,session,task,revision))")
            db.execute("CREATE UNIQUE INDEX IF NOT EXISTS active_recovery ON attempts(project,session) "
                       "WHERE state != 'delivered'")
            db.execute("INSERT INTO attempts VALUES (?,?,?,?,?,'claimed',NULL,NULL)",
                       (str(mandate.project), mandate.session, mandate.task, mandate.revision, token))
    except sqlite3.IntegrityError as error:
        raise RecoveryError("decision already claimed or session has an unresolved attempt") from error
    return token


def recover(held, ledger, journal, evidence_dir, admission, *, launcher=subprocess.Popen):
    """Recover one held session. Leave an unresolved claim on any later failure.

    The caller supplies a trusted admission context bound to the exact mandate.
    It must enforce fresh pause, rights, owner, requester, budget and exclusive
    session ownership through child creation, raising on denial. Its yielded
    InitialOutcome must attest an involuntary interruption without a receipt. Its lifetime
    ends before waiting for the child. No retries or approval bypass.
    """
    mandate = held.mandate
    if journal.resolve() == ledger.resolve() or (journal.exists() and ledger.exists()
                                                 and journal.samefile(ledger)):
        raise RecoveryError("claims journal must be separate from the task register")
    held.verify_interrupted()
    with admission(mandate) as outcome:
        if outcome is not InitialOutcome.INTERRUPTED_WITHOUT_RECEIPT:
            raise RecoveryError("initial run is not confirmed as interrupted without receipt")
        argv = resume_argv(mandate)
        held.verify_interrupted()
        held.verify_initial_receipt_absent()
        decisions = pending(ledger, str(mandate.project), mandate.session)
        if not any(row["task"] == mandate.task and row["revision"] == mandate.revision
                   for row in decisions["ready"]):
            raise RecoveryError("exact mandate revision is no longer ready")
        token = claim(journal, mandate)
        attempt = evidence_dir / token
        attempt.mkdir(mode=0o700)
        stdout = attempt / "stdout.jsonl"
        with stdout.open("xb") as out, (attempt / "stderr.log").open("xb") as err:
            child = launcher(argv, cwd=mandate.project, stdin=subprocess.DEVNULL,
                             stdout=out, stderr=err, start_new_session=True)
    returncode = child.wait()
    for path in (stdout, attempt / "stderr.log"):
        with path.open("rb") as stream:
            os.fsync(stream.fileno())
    digest = verify_receipt(mandate, stdout, returncode)
    with sqlite3.connect(journal) as db:
        updated = db.execute(
            "UPDATE attempts SET state='received', receipt=? WHERE token=? AND state='claimed'",
            (digest, token),
        )
        if updated.rowcount != 1:
            raise RecoveryError("claim lost before storing native receipt")
    return token, digest


def acknowledge(journal, token, digest, requester_receipt):
    """Record an independently checked requester receipt and release the scope."""
    if not requester_receipt.strip():
        raise RecoveryError("requester receipt is required")
    with sqlite3.connect(journal) as db:
        updated = db.execute(
            "UPDATE attempts SET state='delivered', acknowledgement=? "
            "WHERE token=? AND receipt=? AND state='received'",
            (requester_receipt, token, digest),
        )
        if updated.rowcount != 1:
            raise RecoveryError("no matching unacknowledged native receipt")
