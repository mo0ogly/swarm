"""Serve one admitted Desktop reader channel using read-only Linux observations.

The host binds the work directory, open checkpoint, executable and process
generation independently of the observer. No client, profile or signal access.
"""
from contextlib import ExitStack
import fcntl
import hashlib
import json
import os
import select
import socket
import stat

import desktop_capture as capture
import desktop_witness as witness
import wait_watch


check = witness.require

# Public read_thread v1 request maxima. At either boundary the length alone
# cannot distinguish a complete answer from an unmarked prefix.
ITEM_LIMIT = 100
COMMAND_LIMIT = 20_000


def _project(raw, host_id, binding):
    """Reduce one fresh read_thread v1 JSON text to non-content command evidence.

    Called only by the authorized observer. Never accept caller-supplied
    pagination defaults or a precomputed command hash from the public page.
    """
    check(type(raw) in (str, bytes))
    data = json.loads(raw, object_pairs_hook=capture.unique)
    check(type(data) is dict and set(data) == {"schemaVersion", "page", "thread", "turns"})
    check(type(data["schemaVersion"]) is int and data["schemaVersion"] == 1)
    meta = data["page"]
    check(type(meta) is dict and set(meta) in (
        {"order", "limit", "hasMore"}, {"order", "limit", "hasMore", "nextCursor"}))
    check(meta["order"] == "newest_first" and type(meta["limit"]) is int
          and meta["limit"] == 1 and type(meta["hasMore"]) is bool)
    # This cursor refers to earlier turns, not to missing items in this turn.
    older = meta.get("nextCursor")
    check((meta["hasMore"] and type(older) is str and older.strip())
          or (not meta["hasMore"] and older is None))
    first = binding["observation"]["first"]
    thread = data["thread"]
    check(thread["kind"] == "codex" and thread["hostId"] == host_id
          and thread["id"] == first["thread"] and thread["status"]["type"] == "active")
    check(type(data["turns"]) is list and len(data["turns"]) == 1)
    turn, = data["turns"]
    check(set(turn) <= {"id", "status", "error", "startedAt", "completedAt", "durationMs",
                        "items", "nextItemCursor"})
    check(turn["id"] == first["turn"] and turn["status"] == "inProgress"
          and turn["completedAt"] is None and turn["error"] is None
          and turn.get("durationMs") is None)
    rows = turn["items"]
    check(type(rows) is list and 0 < len(rows) < ITEM_LIMIT
          and turn.get("nextItemCursor") is None)
    items = []
    for row in rows:
        kind, key = row["type"], row["id"]
        check(all(type(s) is str and s.isprintable() and s.strip() == s and s
                  for s in (kind, key)))
        item = dict(type=kind, id=key)
        if kind == "commandExecution":
            check(set(row) <= {"id", "type", "command", "commandTruncated", "cwd",
                               "status", "exitCode", "durationMs"})
            command = row["command"]
            check(type(command) is str and command.strip() and "\0" not in command
                  and len(command) < COMMAND_LIMIT)
            if "commandTruncated" in row:
                check(row["commandTruncated"] is False)
            digest = hashlib.sha256(command.encode("utf-8")).hexdigest()
            item.update(command_sha256=digest, commandTruncated=False)
            if row is rows[-1]:
                check(row["status"] == "inProgress" and row["exitCode"] is None
                      and row["durationMs"] is None)
                item.update(status=row["status"], exitCode=None, durationMs=None)
        items.append(item)
    projected = dict(thread=dict(id=first["thread"]), turns=[
        dict(id=first["turn"], status="inProgress", error=None, completedAt=None,
             nextItemCursor=None, items=items)])
    check(_active(projected, binding))
    return projected


def observer_reply(packet, role, *, host_id, binding, read_thread, observe):
    """Authorized observer only. Return one minimal packet or fail without content.

    read_thread(**request) must perform a new public read and return the raw
    JSON text. observe() must independently attest the authenticated generation
    now. The host owns authentication, single use and closure on error. No
    cursor, saved response, thread text or credentials belong on the socket.
    """
    phase = "challenge"
    try:
        query = json.loads(packet.decode("utf-8"), object_pairs_hook=capture.unique)
        check(type(query) is dict and set(query) == {"role", "nonce"})
        check(role in ("observe", "reread", "state") and query["role"] == role)
        nonce = query["nonce"]
        check(type(nonce) is str and len(nonce) == 64 and all(c in "0123456789abcdef" for c in nonce))
        check(type(host_id) is str and host_id.strip())
        binding = json.loads(json.dumps(binding, allow_nan=False))
        pinned = witness.payload(**binding["observation"])
        phase = "public read"
        raw = read_thread(hostId=host_id, threadId=binding["observation"]["first"]["thread"],
                          includeTurns=True, includeOutputs=False, turnLimit=1,
                          itemLimit=ITEM_LIMIT, maxOutputCharsPerItem=COMMAND_LIMIT)
        phase = "projection"
        page = _project(raw, host_id, binding)
        del raw
        phase = "generation"
        observation = observe()
        check(witness.payload(**observation) == pinned)
        reply = json.dumps(dict(query, page=page, observation=observation),
                           separators=(",", ":"), allow_nan=False).encode()
        check(len(reply) <= 65536)
        return reply
    except Exception:
        # Do not let JSON excerpts or upstream error messages escape this boundary.
        raise ValueError("observer evidence unavailable or inconsistent: " + phase) from None


def serve_observer(channel, role, *, host_id, binding, read_thread, observe):
    """Authorized observer endpoint for one reader, with host-owned cancellation.

    Own one dedicated blocking packet socket until reader EOF. On any failure
    close without retry. A clean disconnect is not a publication receipt.
    """
    with channel:
        check(channel.family == socket.AF_UNIX and channel.type == socket.SOCK_SEQPACKET)
        check(channel.getblocking())
        binding = json.loads(json.dumps(binding, allow_nan=False))
        seen = set()
        while True:
            packet, _, flags, _ = channel.recvmsg(65536)
            check(not flags & (socket.MSG_TRUNC | socket.MSG_CTRUNC))
            if not packet:
                check(seen)
                return
            query = json.loads(packet.decode("utf-8"), object_pairs_hook=capture.unique)
            check(query["nonce"] not in seen and (role == "state" or not seen))
            seen.add(query["nonce"])
            reply = observer_reply(packet, role, host_id=host_id, binding=binding,
                                   read_thread=read_thread, observe=observe)
            check(channel.send(reply) == len(reply))


def _absent(work, names):
    """Reject any terminal directory entry, including broken links and partial receipts."""
    for name in names:
        try:
            os.stat(name, dir_fd=work, follow_symlinks=False)
        except FileNotFoundError:
            continue
        raise ValueError("terminal evidence present")


def _checkpoint(work, original, binding):
    """Reopen the admitted single-link record without following links or creating files.

    Compare against a retained read-only descriptor and its admission epoch.
    Preserve I/O failures. Never include the contents in diagnostics.
    """
    name = binding["checkpoint"]
    check(os.fstat(work).st_ctime_ns == binding["work_ctime_ns"])
    _absent(work, binding["terminal"])
    info = os.stat(name, dir_fd=work, follow_symlinks=False)
    check(stat.S_ISREG(info.st_mode) and info.st_nlink == 1
          and info.st_uid == os.getuid() and not info.st_mode & 0o022
          and info.st_ctime_ns == binding["ctime_ns"]
          and os.path.samestat(info, os.fstat(original)))
    flags = os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK | os.O_CLOEXEC
    with os.fdopen(os.open(name, flags, dir_fd=work), "rb") as stream:
        check(os.path.samestat(info, os.fstat(stream.fileno())))
        raw = stream.read(info.st_size + 1)
        check(len(raw) == info.st_size)
        end = os.stat(name, dir_fd=work, follow_symlinks=False)
        check(os.path.samestat(info, end) and end.st_ctime_ns == info.st_ctime_ns)
    _absent(work, binding["terminal"])
    check(os.fstat(work).st_ctime_ns == binding["work_ctime_ns"])
    return json.loads(raw.decode("utf-8"), object_pairs_hook=capture.unique)


def _generation(observation, work, executable):
    """Recheck the admitted host-view PID chain, birth ticks, program and cwd.

    Read no command line, environment or profile. Executable identity alone
    cannot identify an interpreted script. Require the public command binding too.
    """
    check(wait_watch.domain() == observation["domain"])
    chain = observation["first"]["ancestry"]
    for index, (pid, ticks) in enumerate(zip(chain, observation["ticks"])):
        check(wait_watch.producer(pid) == ticks)
        if index + 1 < len(chain):
            with open(f"/proc/{pid}/stat", "rb") as stream:
                fields = stream.read().rpartition(b") ")[2].split()
            check(len(fields) >= 20 and int(fields[19]) == ticks
                  and int(fields[1]) == chain[index + 1])
    worker = chain[0]
    check(os.path.samestat(os.stat(f"/proc/{worker}/exe"), os.fstat(executable))
          and os.path.samestat(os.stat(f"/proc/{worker}/cwd"), os.fstat(work)))


def _active(page, binding):
    """Return whether the uniquely bound command is still running in the public turn.

    The trusted observer projects the latest complete turn without text and
    supplies the admitted command digest. Reject gaps and later events.
    """
    turn, = page["turns"]
    check(turn["nextItemCursor"] is None)
    rows = turn["items"]
    check(type(rows) is list and rows and len({row["id"] for row in rows}) == len(rows))
    for row in rows[:-1]:
        if row["type"] == "commandExecution":
            check(row["commandTruncated"] is False
                  and row["command_sha256"] != binding["command_sha256"])
    command = rows[-1]
    check(command["type"] == "commandExecution" and command["id"] == binding["command_id"]
          and command["command_sha256"] == binding["command_sha256"]
          and command["commandTruncated"] is False)
    return (command["status"] == "inProgress" and command["exitCode"] is None
            and command["durationMs"] is None)


def _receive(monitor, expected, *, idle=False):
    """Allow clean driver EOF only between completed exchanges, never mid-read."""
    events = monitor.poll()
    if idle and len(events) == 1 and events[0][0] == expected.fileno():
        mask = events[0][1]
        if mask & (select.POLLHUP | select.POLLRDHUP) and not mask & (
                select.POLLERR | select.POLLNVAL):
            check(expected.recv(1) == b"")
            return None
    if events != [(expected.fileno(), select.POLLIN)]:
        raise EOFError("reader endpoint or generation unavailable")
    data, _, flags, _ = expected.recvmsg(65536)
    if not data:
        raise EOFError("reader channel closed")
    check(not flags & (socket.MSG_TRUNC | socket.MSG_CTRUNC))
    return data


def serve(peer, observer, role, *, binding, work_fd, checkpoint_fd, executable_fd):
    """Consume two dedicated Unix packet sockets for one admitted capture.

    Borrow three independently pinned FDs for the entire call. The trusted
    observer must answer each nonce with a fresh authenticated observation and
    public turn projection. Return on driver disconnect after serving a request.
    Disconnect on every failure, propagate errors, and never retry or publish.
    Socket completion does not attest delivery. See references/desktop.md.
    """
    with peer, observer, ExitStack() as held:
        check(role in ("observe", "reread", "state"))
        check(not os.path.samestat(os.fstat(peer.fileno()), os.fstat(observer.fileno())))
        monitor = select.poll()
        for channel in (peer, observer):
            check(channel.family == socket.AF_UNIX and channel.type == socket.SOCK_SEQPACKET)
            channel.setblocking(False)
            monitor.register(channel, select.POLLIN | select.POLLRDHUP)
        binding = json.loads(json.dumps(binding, allow_nan=False))
        pinned = binding["observation"]
        expected = witness.payload(**pinned)
        names = binding["terminal"]
        check(type(names) is list and names and binding["checkpoint"] not in names)
        check(all(type(n) is str and n and n not in (".", "..") and "/" not in n
                  for n in [binding["checkpoint"], *names]))
        check(type(binding["command_id"]) is str and binding["command_id"].strip())
        digest = binding["command_sha256"]
        check(type(digest) is str and len(digest) == 64
              and all(c in "0123456789abcdef" for c in digest))
        flags = fcntl.fcntl(checkpoint_fd, fcntl.F_GETFL)
        check(stat.S_ISDIR(os.fstat(work_fd).st_mode)
              and (flags & (os.O_ACCMODE | os.O_PATH)) == os.O_RDONLY)
        check(type(binding["ctime_ns"]) is int and type(binding["work_ctime_ns"]) is int)
        for pid in pinned["first"]["ancestry"]:
            handle = os.pidfd_open(pid)
            held.callback(os.close, handle)
            monitor.register(handle, select.POLLIN)
        seen = set()
        record = dict(thread=pinned["first"]["thread"], task=pinned["task"],
                      revision=pinned["revision"], input=pinned["first"]["input_sha256"])

        def verify_local():
            """Bracket the external observation with independent local evidence."""
            _generation(pinned, work_fd, executable_fd)
            current = _checkpoint(work_fd, checkpoint_fd, binding)
            check(type(current) is dict and type(current.get("revision")) is int
                  and current == record)
            return current

        def sample():
            """Forward only a validated challenge. Never accept a remote activity flag."""
            check(query["nonce"] not in seen and (role == "state" or not seen))
            seen.add(query["nonce"])
            verify_local()
            check(not monitor.poll(0))
            check(observer.send(packet) == len(packet))
            reply = json.loads(_receive(monitor, observer).decode("utf-8"),
                               object_pairs_hook=capture.unique)
            check(type(reply) is dict and set(reply) == {"nonce", "role", "observation", "page"})
            check(reply["role"] == role and reply["nonce"] == query["nonce"])
            observation = reply["observation"]
            check(witness.payload(**observation) == expected)
            active = _active(reply["page"], binding)
            current = verify_local()
            return observation, active, reply["page"], current

        while True:
            packet = _receive(monitor, peer, idle=bool(seen))
            if packet is None:
                return
            query = json.loads(packet.decode("utf-8"), object_pairs_hook=capture.unique)
            response = capture.reader_reply(packet, role, sample)
            verify_local()
            check(not monitor.poll(0))
            check(peer.send(response) == len(response))
