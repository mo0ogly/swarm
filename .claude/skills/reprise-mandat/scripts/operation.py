"""One explicitly authorized read-only CLI recovery, owned by its supervisor."""
from dataclasses import dataclass
from enum import Enum
import hashlib
import json
import os
from pathlib import Path
import re
from contextlib import closing
import sqlite3
import subprocess
from uuid import UUID, uuid4

from reprise import pending


class RecoveryError(RuntimeError):
    """The supervisor must reconcile the failed or uncertain attempt."""


def unique_fields(items):
    """Reject duplicate keys at any depth before using evidence or decisions."""
    data = dict(items)
    if len(data) != len(items):
        raise RecoveryError("duplicate record field")
    return data


def read_events(mandate, raw):
    """Decode a dedicated no-tool transcript or require manual reconciliation.

    Apply identical identity and tool checks before recovery and at receipt.
    No client is launched. The trace cannot attest unreported external effects.
    """
    events = [json.loads(line, object_pairs_hook=unique_fields)
              for line in raw.decode("utf-8").split("\n") if line.strip()]
    if not events or any(not isinstance(e, dict) for e in events):
        raise RecoveryError("missing or malformed native events")
    if mandate.client == "codex":
        started = False
        for event in events:
            kind = event.get("type")
            if event.get("thread_id", mandate.session) != mandate.session:
                raise RecoveryError("foreign Codex session")
            if kind == "turn.started":
                if started:
                    raise RecoveryError("ambiguous Codex turn")
                started = True
            elif kind in ("item.started", "item.updated", "item.completed"):
                item = event.get("item")
                if not started or not isinstance(item, dict) or item.get("type") not in (
                        "reasoning", "agent_message"):
                    raise RecoveryError("unapproved item in Codex trace")
            elif kind not in ("thread.started", "turn.completed", "turn.failed", "error"):
                raise RecoveryError("unknown Codex event")
        if not started:
            raise RecoveryError("initial Codex turn is not uniquely started")
    elif mandate.client == "claude":
        for event in events:
            if event.get("session_id", mandate.session) != mandate.session:
                raise RecoveryError("foreign Claude session")
            if event.get("type") in ("assistant", "user"):
                content = event.get("message", {}).get("content")
                if not isinstance(content, list) or any(
                        not isinstance(b, dict) or b.get("type") not in
                        ("text", "thinking", "redacted_thinking") for b in content):
                    raise RecoveryError("unapproved block in Claude trace")
            elif event.get("type") not in ("system", "result", "rate_limit_event"):
                raise RecoveryError("unknown Claude event")
    else:
        raise RecoveryError("unsupported client")
    return events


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
    model: str | None = None
    request: str | None = None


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
        """Return the digest of the started initial turn's checked trace.

        Codex can expose a thread ID before any turn has started. That partial
        trace never admits a recovery claim. The check is necessary, while
        native resume can still refuse an unavailable session.
        """
        return interrupted_trace_digest(self.mandate, self.initial_stdout)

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


def interrupted_trace_digest(mandate, path):
    """Hash a dedicated interrupted trace matching this exact session.

    Reject malformed or terminal events, tools and prior receipts. This
    read-only check does not attest process exit or grant permission to retry.
    """
    try:
        raw = path.read_bytes()
        events = read_events(mandate, raw)
        if mandate.client == "codex":
            sessions = [event["thread_id"] for event in events if event["type"] == "thread.started"]
            messages = [event["item"]["text"] for event in events if event["type"] == "item.completed"
                        and event["item"]["type"] == "agent_message"]
            terminal = any(event["type"] in ("turn.completed", "turn.failed", "error")
                           for event in events)
            if events[0]["type"] != "thread.started":
                raise RecoveryError("initial Codex turn is not uniquely started")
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
    return hashlib.sha256(raw).hexdigest()


def codex_model_args(client, model):
    """Validate a task-scoped Codex model identifier and encode fixed CLI options.

    This checks syntax and client, not model availability or entitlement. No
    arbitrary options or provider overrides can enter via the identifier.
    """
    if client != "codex" or not isinstance(model, str) or not re.fullmatch(
        r"[a-zA-Z0-9][a-zA-Z0-9._-]{0,127}", model
    ):
        raise RecoveryError("invalid explicit Codex model")
    return ["--model", model]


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
    if mandate.request is not None:
        if (not isinstance(mandate.request, str) or not mandate.request.strip()
                or len(mandate.request) > 4096 or "\0" in mandate.request):
            raise RecoveryError("invalid registered read-only request")
        # A thread can be recoverable before its original prompt is persisted.
        # This is the exact read-only request hashed by the approved manifest.
        prompt += "\n\nDemande approuvée enregistrée :\n" + mandate.request
    model_args = codex_model_args(mandate.client, mandate.model) if mandate.model is not None else []
    if mandate.client == "codex":
        return [str(executable), "-s", "read-only", *model_args, "exec",
                "--skip-git-repo-check", "--json", "resume", mandate.session, prompt]
    if mandate.client != "claude":
        raise RecoveryError("unsupported client")
    return [str(executable), "--print", "--verbose", "--output-format", "stream-json",
            "--tools", "", "--strict-mcp-config", "--mcp-config", '{"mcpServers":{}}',
            "--resume", mandate.session, prompt]


def verify_receipt(mandate, stdout, returncode):
    """Require native success, the exact resumed ID and the expected final result."""
    if returncode != 0:
        raise RecoveryError(f"CLI did not exit successfully (code {returncode})")
    return receipt_stream_digest(mandate, stdout)


def receipt_stream_digest(mandate, stdout):
    """Hash a dedicated receipt-only stream after checking the whole transcript.

    Repeated identical completed assistant texts are valid for one terminal
    event. Reject contradictory or malformed evidence with RecoveryError. No
    writes, exit-code inference, acknowledgement or permission to resubmit.
    """
    try:
        raw = stdout.read_bytes()
        events = read_events(mandate, raw)
        if mandate.client == "codex":
            sessions = [event.get("thread_id") for event in events if event["type"] == "thread.started"]
            endings = [event["type"] for event in events
                       if event["type"] in ("turn.completed", "turn.failed", "error")]
            messages = [event["item"]["text"] for event in events if event["type"] == "item.completed"
                        and event["item"]["type"] == "agent_message"]
            matched = (events[0]["type"] == "thread.started"
                       and events[-1]["type"] == "turn.completed"
                       and sessions == [mandate.session] and endings == ["turn.completed"])
        else:
            messages = []
            initialized = False
            for event in events:
                if event["type"] == "system" and event.get("subtype") == "init":
                    if initialized or event.get("session_id") != mandate.session:
                        raise RecoveryError("ambiguous Claude initialization; reconcile the attempt")
                    initialized = True
                elif event["type"] == "assistant":
                    if not initialized:
                        raise RecoveryError("Claude response before initialization; reconcile the attempt")
                    messages.extend(block["text"] for block in event["message"]["content"]
                                    if block["type"] == "text")
            result = events[-1]
            matched = (initialized and result["type"] == "result"
                       and sum(event["type"] == "result" for event in events) == 1
                       and result.get("session_id") == mandate.session
                       and result.get("subtype") == "success" and result.get("is_error", False) is False)
            messages.append(result.get("result"))
    except (OSError, ValueError, KeyError, TypeError, AttributeError) as error:
        raise RecoveryError("invalid native receipt stream; reconcile the attempt") from error
    if not matched or not messages or not all(
            isinstance(text, str) and text.strip() == mandate.expected_receipt for text in messages):
        raise RecoveryError("inconsistent native receipt; reconcile the attempt without resubmitting")
    return hashlib.sha256(raw).hexdigest()


def claim(journal, mandate):
    """Commit one attempt per decision and exclude a second claimant per session."""
    token = str(uuid4())
    try:
        with closing(sqlite3.connect(journal)) as db, db:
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


def recover(held, ledger, journal, evidence_dir, admission, *,
            confirmed_initial_sha256=None, launcher=subprocess.Popen):
    """Recover one held session. Leave an unresolved claim on any later failure.

    The caller supplies a trusted admission context bound to the exact mandate.
    It must enforce fresh pause, rights, owner, requester, budget and exclusive
    session ownership through child creation, raising on denial. Its yielded
    InitialOutcome must attest an involuntary interruption without a receipt. Its lifetime
    ends before waiting for the child. When an operator confirmed a specific
    trace digest, the same bytes must pass receipt-absence validation before
    claiming the attempt. No retries or approval bypass.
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
        checked_initial_sha256 = held.verify_initial_receipt_absent()
        if (confirmed_initial_sha256 is not None
                and checked_initial_sha256 != confirmed_initial_sha256):
            raise RecoveryError("initial trace changed")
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
    with closing(sqlite3.connect(journal)) as db, db:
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
    with closing(sqlite3.connect(journal)) as db, db:
        updated = db.execute(
            "UPDATE attempts SET state='delivered', acknowledgement=? "
            "WHERE token=? AND receipt=? AND state='received'",
            (requester_receipt, token, digest),
        )
        if updated.rowcount != 1:
            raise RecoveryError("no matching unacknowledged native receipt")
