"""One Linux host-side v1 exchange for an independently admitted Desktop attempt.

No client, identity discovery, stored response or retry. The trusted owner
supplies independent, cancellation-aware capabilities. See references/desktop.md.
"""
from concurrent.futures import ThreadPoolExecutor
from contextlib import ExitStack
import hashlib
import json
import secrets
import select
import socket

import desktop_bridge
import desktop_controller
import desktop_pipeline
import desktop_reader
import desktop_witness as witness
from desktop_witness import require


# desktop_driver.capture checks state on both sides of publication and confirmation.
ORDER = ("state", "observe", "state", "state", "reread", "state", "state")
METHODS = ("read_thread", "observe")
LIMIT = 65536  # The bridge's receive buffer, including the JSON envelope.


def _token(value):
    """Require the lowercase encoding of a 32-byte challenge or request ID."""
    require(type(value) is str and len(value) == 64
            and all(c in "0123456789abcdef" for c in value))
    return value


def _request(wire, role, method, params, used, pending):
    """Validate one v1 packet against the physical endpoint and pinned scalar fields.

    Consume identifiers only after checking types, values and challenge linkage.
    A failed attempt is terminal. Return the ID and nonce, never peer parameters.
    """
    query = desktop_bridge.decode(wire)
    require(type(query) is dict and set(query) ==
            {"version", "role", "method", "id", "nonce", "params"})
    require(type(query["version"]) is int and query["version"] == 1
            and query["role"] == role and query["method"] == method)
    supplied = query["params"]
    require(type(supplied) is dict and set(supplied) == set(params))
    require(all(type(supplied[k]) is type(v) and supplied[k] == v for k, v in params.items()))
    key, nonce = _token(query["id"]), _token(query["nonce"])
    require(key not in used and key != nonce)
    if pending is None:
        require(method == "read_thread" and nonce not in used)
        used.add(nonce)
    else:
        require(method == "observe" and (nonce, supplied["read_id"]) == pending)
    used.add(key)
    return key, nonce


def _finish(monitor, channels):
    """Require clean peer EOF on all six links. Reject late packets or cancellation."""
    remaining = {sock.fileno(): sock for sock in channels.values()}
    for sock in remaining.values():
        # A queued zero-length record must not look like EOF. Discard ancillary
        # data and reject MSG_CTRUNC, as in desktop_controller.receive.
        sock.setsockopt(socket.SOL_SOCKET, socket.SO_PASSCRED, 1)
    while remaining:
        for fd, mask in monitor.poll():
            require(fd in remaining and mask & (select.POLLHUP | select.POLLRDHUP)
                    and not mask & (select.POLLERR | select.POLLNVAL))
            sock = remaining.pop(fd)
            data, _, flags, _ = sock.recvmsg(1, 0, socket.MSG_DONTWAIT)
            require(not data and not flags & (socket.MSG_TRUNC | socket.MSG_CTRUNC))
            monitor.unregister(fd)
    require(not monitor.poll(0))


def _measure(operation, fd, context, pinned):
    """Validate an exact challenge echo and pinned observation before unwrapping.

    Only scalar keywords cross into the provider. Correlation cannot authenticate
    the capability or establish that it actually sampled a live process.
    """
    reply = operation(fd, **context)
    require(type(reply) is dict and set(reply) == {"context", "observation"})
    echo = reply["context"]
    require(type(echo) is dict and set(echo) == set(context)
            and all(type(echo[k]) is str and echo[k] == v for k, v in context.items()))
    observed = reply["observation"]
    require(type(observed) is dict and witness.payload(**observed) == pinned)
    return observed


def _final_context(last, used):
    """Keep the last validated read ID but reject a repeated final challenge outright."""
    nonce = _token(secrets.token_hex(32))
    require(nonce not in used)
    return dict(last, role="final", nonce=nonce)


def _serve(channels, capabilities, cancel_fd, host_id, binding):
    """Service one serial capture on six owned endpoints. Close all on first fault.

    Only the admitted read receives public arguments. The generation capability
    gets the pinned target and correlated read ID, never the public reply.
    Return the last successful context and consumed identifiers only on clean EOF.
    """
    with ExitStack() as stack:
        for sock in channels.values():
            stack.enter_context(sock)
        monitor = select.poll()
        for fd in (cancel_fd, *(sock.fileno() for sock in channels.values())):
            monitor.register(fd, select.POLLIN | select.POLLRDHUP)
        first = binding["observation"]["first"]
        pinned = witness.payload(**binding["observation"])
        public = dict(hostId=host_id, threadId=first["thread"], includeTurns=True,
                      includeOutputs=False, turnLimit=1, itemLimit=desktop_reader.ITEM_LIMIT,
                      maxOutputCharsPerItem=desktop_reader.COMMAND_LIMIT)
        target = dict(hostId=host_id, threadId=first["thread"], turnId=first["turn"],
                      commandId=binding["command_id"])
        used = set()
        for role in ORDER:
            pending = None
            for method in METHODS:
                endpoint = channels[role, method]
                wire = desktop_reader._receive(monitor, endpoint)
                params = public if pending is None else dict(target, read_id=pending[1])
                key, nonce = _request(wire, role, method, params, used, pending)
                require(not monitor.poll(0))
                operation = capabilities[role, method]
                if method == "read_thread":
                    result = operation(cancel_fd, **params)
                    require(type(result) is str and len(result) <= LIMIT)
                    # Keep the original text. A foreign or incomplete page may
                    # never unlock a measure, even if a peer ignores projection.
                    desktop_reader._project(result, host_id, binding)
                    pending = (nonce, key)
                else:
                    context = dict(params, role=role, nonce=nonce,
                                   attempt=binding["observation"]["attempt"],
                                   command_sha256=binding["command_sha256"])
                    result = _measure(operation, cancel_fd, context, pinned)
                response = json.dumps(dict(id=key, request_sha256=hashlib.sha256(wire).hexdigest(),
                                           result=result), allow_nan=False,
                                      separators=(",", ":")).encode()
                del result
                require(len(response) <= LIMIT and not monitor.poll(0))
                require(endpoint.send(response, socket.MSG_DONTWAIT) == len(response))
                del response
        _finish(monitor, channels)
        return context, used


def capture(*, objects, cancel_fd, storage, admission, binding, host_id, sources, observe):
    """Run the actual controller once and return only its confirmed acknowledgement.

    Borrow the controller's objects, storage and persistent cancellation FD.
    Supply a role mapping to distinct (public_read, measure) pairs and a separate
    final observe. Measurements must echo the exact context alongside their
    observation. Every capability must honor cancellation without consuming it.
    Failure raises Unconfirmed without payloads. Preserve any original file.
    """
    phase = "admission"
    try:
        frozen = desktop_bridge.decode(json.dumps(
            dict(admission=admission, binding=binding), allow_nan=False).encode())
        desktop_pipeline.validate_scope(frozen["admission"], frozen["binding"], host_id)
        command = frozen["binding"]["command_id"]
        require(type(command) is str and command.isprintable() and command.strip() == command and command)
        _token(frozen["binding"]["command_sha256"])
        require(type(sources) is dict and set(sources) == set(desktop_pipeline.ROLES))
        capabilities = {}
        for role in desktop_pipeline.ROLES:
            pair = sources[role]
            require(type(pair) is tuple and len(pair) == 2)
            for method, operation in zip(METHODS, pair):
                capabilities[role, method] = operation
        functions = (*capabilities.values(), observe)
        require(all(callable(fn) for fn in functions))
        # Catch obvious aliases, including repeated Python bound methods.
        # Distinct handles cannot establish independence of backing sources.
        require(len({(id(getattr(fn, "__self__", None)), id(getattr(fn, "__func__", fn)))
                     for fn in functions}) == len(functions))
        phase = "channels"
        with ThreadPoolExecutor(max_workers=1) as pool, ExitStack() as peers, ExitStack() as setup:
            channels, providers = {}, []
            for key in capabilities:
                local, peer = socket.socketpair(type=socket.SOCK_SEQPACKET)
                channels[key] = setup.enter_context(local)
                providers.append(peers.enter_context(peer))
            worker = pool.submit(_serve, channels, capabilities, cancel_fd, host_id, frozen["binding"])
            # Only the service closes the monitored ends. On early failure
            # the controller ends close before join, waking the service poll.
            setup.pop_all()

            def final(fd):
                """Gate the host's final measurement on successful source shutdown."""
                nonlocal phase
                phase = "source shutdown"
                last, used = worker.result()
                cancelled = select.poll()
                cancelled.register(fd, select.POLLIN | select.POLLRDHUP)
                require(not cancelled.poll(0))
                phase = "confirmation"
                context = _final_context(last, used)
                pinned = witness.payload(**frozen["binding"]["observation"])
                fresh = _measure(observe, fd, context, pinned)
                require(not cancelled.poll(0))
                require(fresh is not binding["observation"]
                        and fresh["first"] is not binding["observation"]["first"])
                return fresh

            phase = "capture"
            return desktop_controller.capture(
                objects=objects, providers=tuple(providers), cancel_fd=cancel_fd, storage=storage,
                admission=frozen["admission"], binding=frozen["binding"], host_id=host_id,
                observe=final)
    except Exception:
        failure = desktop_controller.Unconfirmed(
            "Desktop sources unconfirmed during " + phase + ". Preserve originals and reconcile.")
    # Leave the exception context before reporting a capability failure.
    raise failure
