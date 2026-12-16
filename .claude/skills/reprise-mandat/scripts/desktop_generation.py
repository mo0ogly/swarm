"""Measure an admitted Linux command generation. Never discover an account or launch a client."""
from contextlib import ExitStack
import os
from pathlib import Path
import select
import stat

import desktop_controller
import desktop_pipeline
import desktop_reader
import desktop_sources
import desktop_witness
from desktop_witness import require
import wait_watch


ENDPOINTS = ("client", "server", "worker")
FACTS = {"task", "revision", "step", "profile", "authenticated", "start", "input_sha256",
         *ENDPOINTS}


def _pid(handle):
    """Read the process number in the host procfs view. Reject dead or unrelated handles."""
    require(os.readlink(f"/proc/self/fd/{handle}") == "anon_inode:[pidfd]")
    lines = Path(f"/proc/self/fdinfo/{handle}").read_bytes().splitlines()
    value, = [line.split(b":", 1)[1].strip() for line in lines if line.startswith(b"Pid:")]
    require(value.isdigit() and int(value) > 0)
    return int(value)


def _parent(pid, ticks):
    """Read PPID only from the same birth, allowing parentheses and newlines in comm."""
    raw = Path(f"/proc/{pid}/stat").read_bytes()
    fields = raw.rpartition(b") ")[2].split()
    require(raw.startswith(f"{pid} (".encode()) and len(fields) >= 20
            and int(fields[19]) == ticks and int(fields[1]) > 0)
    return int(fields[1])


def _walk(ids, handles, stack, monitor):
    """Follow actual parents. Keep every discovered pidfd until capture has unwound."""
    chain, ticks = [], []
    pid = ids["worker"]
    while True:
        require(pid not in chain and not monitor.poll(0))
        if pid not in handles:
            handle = os.pidfd_open(pid)
            stack.callback(os.close, handle)
            handles[pid] = handle
            monitor.register(handle, select.POLLIN)
        require(_pid(handles[pid]) == pid)
        birth = wait_watch.producer(pid)
        chain.append(pid)
        ticks.append(birth)
        if pid == ids["client"]:
            break
        pid = _parent(pid, birth)
    require(ids["server"] in chain[1:-1] and not monitor.poll(0))
    return chain, ticks


def _identity(ids, programs, work):
    """Compare live executable objects and worker cwd to independently pinned host objects."""
    for name in ENDPOINTS:
        require(os.path.samestat(os.stat(f"/proc/{ids[name]}/exe"), os.fstat(programs[name])))
    require(os.path.samestat(os.stat(f"/proc/{ids['worker']}/cwd"), os.fstat(work)))


def _correlate(echo, context):
    """Compare every field of a service-issued challenge before using any host facts."""
    require(type(echo) is dict and set(echo) == set(context)
            and all(type(echo[k]) is str and echo[k] == v for k, v in context.items()))


def _facts(reply, context, ids):
    """Require the independent authority's exact challenge and command-to-process binding."""
    require(type(reply) is dict and set(reply) == {"context", "facts"})
    _correlate(reply["context"], context)
    facts = reply["facts"]
    require(type(facts) is dict and set(facts) == FACTS)
    facts = facts.copy()
    require(facts["authenticated"] is True and all(
        type(facts[k]) is int and facts[k] == ids[k] for k in ENDPOINTS))
    return facts


def capture(*, objects, cancel_fd, storage, admission, binding, host_id, readers,
            attestors, pidfds, client_exe, server_exe):
    """Invoke desktop_sources once with fresh OS measurements including final confirmation.

    Borrow stable host objects, three independently pinned pidfds, two executable
    FDs, three public readers and four distinct trusted attestors (see desktop.md).
    Callbacks must honor persistent cancellation. Return the confirmed receipt or
    raise Unconfirmed. No retry or cleanup of potentially published evidence.
    """
    try:
        roles = set(desktop_pipeline.ROLES)
        require(type(readers) is dict and set(readers) == roles
                and type(attestors) is dict and set(attestors) == roles | {"final"}
                and type(pidfds) is dict and set(pidfds) == set(ENDPOINTS))
        readers, attestors, pidfds = readers.copy(), attestors.copy(), pidfds.copy()
        operations = (*readers.values(), *attestors.values())
        require(all(callable(fn) for fn in operations))
        require(len({(id(getattr(fn, "__self__", None)), id(getattr(fn, "__func__", fn)))
                     for fn in operations}) == len(operations))
        objects = tuple(objects)
        _, _, work, _, worker_exe = objects
        programs = dict(client=client_exe, server=server_exe, worker=worker_exe)
        descriptors = (*objects, cancel_fd, *pidfds.values(), client_exe, server_exe)
        require(all(type(fd) is int and fd > 2 for fd in descriptors)
                and len(set(descriptors)) == len(descriptors))
        for fd in descriptors:
            os.fstat(fd)
        require(all(stat.S_ISREG(os.fstat(fd).st_mode) for fd in programs.values()))
        monitor = select.poll()
        monitor.register(cancel_fd, select.POLLIN | select.POLLRDHUP)
        for fd in pidfds.values():
            monitor.register(fd, select.POLLIN)
        require(not monitor.poll(0) and os.readlink("/proc/self") == str(os.getpid()))
        ids = {key: _pid(fd) for key, fd in pidfds.items()}
        require(len(set(ids.values())) == len(ENDPOINTS))
        handles = {pid: pidfds[key] for key, pid in ids.items()}
        with ExitStack() as stack:
            def provider(role):
                """Bind a single role to its own attestor before handing it to the service."""
                def measure(fd, **context):
                    """Collect facts anew for the service-issued challenge, then sample and recheck."""
                    require(fd == cancel_fd and context["role"] == role and not monitor.poll(0))
                    reply = attestors[role](fd, **context)
                    facts = _facts(reply, context, ids)
                    require(not monitor.poll(0))
                    domain = wait_watch.domain()
                    _identity(ids, programs, work)
                    chain, ticks = _walk(ids, handles, stack, monitor)
                    first = dict(thread=context["threadId"], turn=context["turnId"], ancestry=chain,
                                 **{k: facts[k] for k in ("profile", "authenticated", "start",
                                                          "input_sha256")}, **ids)
                    observed = dict(task=facts["task"], revision=facts["revision"], first=first,
                                    attempt=context["attempt"], step=facts["step"],
                                    domain=domain, ticks=ticks)
                    desktop_witness.payload(**observed)
                    desktop_reader._generation(observed, work, worker_exe)
                    _identity(ids, programs, work)
                    require(not monitor.poll(0))
                    return dict(context=context, observation=observed)
                return measure

            sources = {role: (readers[role], provider(role)) for role in roles}
            receipt = desktop_sources.capture(
                objects=objects, cancel_fd=cancel_fd, storage=storage, admission=admission,
                binding=binding, host_id=host_id, sources=sources, observe=provider("final"))
            require(not monitor.poll(0))
            return receipt
    except desktop_controller.Unconfirmed:
        raise
    except Exception:
        failure = desktop_controller.Unconfirmed(
            "Linux generation unconfirmed. Preserve originals and reconcile.")
    raise failure
