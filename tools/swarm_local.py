"""Linux local server lifecycle with identity-checked process ownership."""
import argparse
import contextlib
import fcntl
import hashlib
from http.client import HTTPException
import io
import json
import math
import os
from pathlib import Path
import signal
import socket
import subprocess
import sys
import time
import urllib.error
import urllib.request
from swarm_version import prepare as prepare_versioned_build, prepare_recorded, require_prepared_not_older, session_request
from swarm_version import delivery_storage_module, retire_superseded

SOURCE = Path(__file__).resolve().parent.parent
LOCAL_STARTUP_TIMEOUT = 30


def identity(pid):
    try:
        stat = Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()
        if stat[0] == "Z":
            return None
        return {"pid": pid, "start": stat[19],
                "exe": str(Path(f"/proc/{pid}/exe").resolve()).removesuffix(" (deleted)"),
                "cmd": Path(f"/proc/{pid}/cmdline").read_bytes().hex()}
    except (OSError, ValueError):
        return None


def owned(state):
    return state and identity(state["pid"]) == state["identity"]


def server_identity(pid, expected):
    """Track the exact native server argv behind an optional mount wrapper.

    Kernel start time/executable/argv prove local ownership only, not confinement.
    Missing/exited process returns None; no process is signalled here.
    """
    actual = identity(pid)
    if actual and bytes.fromhex(actual["cmd"]).split(b"\0")[:-1] == [a.encode() for a in expected]:
        return actual
    try:
        children = Path(f"/proc/{pid}/task/{pid}/children").read_text().split()
    except OSError:
        return None
    for child in children:
        found = server_identity(int(child), expected)
        if found:
            return found
    return None


def stop(state, timeout, address):
    """Drain the owned Rust server with SIGINT; refuse a stale PID or stuck stop.

    Timeout is the caller-selected lifecycle policy, not a mission deadline.
    Never escalate to killing unknown processes or discard their state.
    """
    if not owned(state):
        return
    os.kill(state["pid"], signal.SIGINT)
    end = time.monotonic() + timeout
    while owned(state) and time.monotonic() < end:
        time.sleep(.1)
    if owned(state):
        raise RuntimeError("Le serveur ne s’arrête pas proprement ; aucun autre processus n’a été arrêté.")
    host, port = address.rsplit(":", 1)
    # Kernel socket cleanup can lag the process becoming a zombie. Do not
    # classify that short interval as an unrelated instance during restart.
    while True:
        with socket.socket() as sock:
            sock.settimeout(min(1, timeout))
            listening = sock.connect_ex((host, int(port))) == 0
        if not listening:
            break
        if time.monotonic() >= end:
            raise RuntimeError("Le port reste occupé après l’arrêt ; aucun autre processus n’a été arrêté.")
        time.sleep(.1)


def ready(address, root):
    """Require protected observed-native capabilities, never a public login 200.

    One existing local HTTP probe deadline bounds status latency, not test/work
    execution. Absent/private-key, HTTP, encoding and DTO failures mean unready;
    no credential is printed and no Root data/settings are changed.
    """
    try:
        request=session_request(address,root,'/api/v1/native-capabilities')
        with urllib.request.urlopen(request,timeout=1) as response:
            value=json.load(response)
        return isinstance(value,dict) and value.get('schema_version')==1 and value.get('profile')=='rust-native-http1-observed'
    except (OSError,ValueError,urllib.error.HTTPError):
        return False


def running_version(address,root,pid):
    """Read protected compiled declarations and hash the actual kernel executable.

    Caller verifies process ownership before/after the probe. This is local
    observation, not cryptographic server authentication. HTTP/JSON/IO errors
    refuse instead of returning a fabricated version or hashing a replacement.
    """
    request=session_request(address,root,'/api/v1/native-version')
    with urllib.request.urlopen(request,timeout=1) as response:value=json.load(response)
    if not isinstance(value,dict) or value.get('schema_version')!=1 or not isinstance(value.get('binary'),dict):
        raise ValueError('Native compiled version response invalid')
    with Path(f'/proc/{pid}/exe').open('rb') as stream:sha=hashlib.file_digest(stream,'sha256').hexdigest()
    return value,sha


def main():
    """Manage one configured local Rust service through locked public operations.

    Build and isolated qualification precede any owned stop. Existing Roots are
    opened by Rust without implicit init; new Roots use public init. Failures keep
    data/history and never select Go. Status takes a nonblocking shared lock;
    a concurrent mutation returns exit 2 with unknown availability/version without
    reading partial state or probing the server. Mutations retain exclusive locking.
    Browser hand-off uses native sign-in: an owner-key single-use ticket or
    Authority login, without printing credentials. Source binaries are built;
    external binaries stay external. Managed means exactly SOURCE/bin/swarm or
    SOURCE/bin/swarm-local; external means any other resolved path taken from
    --binary, SWARM_BINARY or persisted settings, and start, restart and
    configure keep such a binary as-is without rebuilding it. `build` with an
    external binary is refused before any Root/runtime creation, locking,
    owned observation, candidate/destination write or stop; this is an
    application-level selection gate, not an OS-confinement claim, and adds
    no timeout, retry, cap or operator knob. For an active managed
    build/start/restart, a fresh preparation receives the owned image/version
    captured before the producer, then refuses a version/hash drift at the
    second capture. Explicitly selected candidates retain one post capture.
    Every active path passes the observed version/identity gate before any
    stop; build never stops the service. Without a running server the producer
    keeps its legacy call without an installed observation. Unreadable, older or unorderable versions
    refuse; labels order local deliveries, not source authenticity. Refusal
    cleanup preserves the installed binary and retains primary/cleanup causes.
    """
    config_path = SOURCE / "deploy" / "local-web.json"
    settings = json.loads(config_path.read_text()) if config_path.exists() else {}
    parser = argparse.ArgumentParser(description="Swarm local : start, stop, restart, status, logs, open, build, rotate")
    parser.add_argument("action", nargs="?", default="start",
                        choices=["start", "stop", "restart", "status", "logs", "open", "build", "configure", "adopt", "rotate"])
    parser.add_argument("--root", default=os.environ.get("SWARM_PROJECT_ROOT", settings.get("root", str(SOURCE))))
    parser.add_argument("--address", default=os.environ.get("SWARM_WEB_ADDRESS", settings.get("address", "127.0.0.1:18792")))
    parser.add_argument("--binary", default=os.environ.get("SWARM_BINARY", settings.get("binary", "")))
    parser.add_argument("--prepared-build", help="SHA256 exact du dernier candidat source qualifié à installer sans reconstruire les sources courantes")
    parser.add_argument("--startup-timeout", type=float, default=LOCAL_STARTUP_TIMEOUT)
    parser.add_argument("--stop-timeout", type=float, default=15)
    parser.add_argument("--no-open", action="store_true")
    parser.add_argument("--mask-cifs", action="store_true", default=settings.get("mask_cifs",False), help="Masquer /cifs dans un espace de montages privé (bwrap requis)")
    parser.add_argument("--no-mask-cifs", dest="mask_cifs", action="store_false")
    parser.add_argument("--pid", type=int, help="PID exact de l’ancien serveur à adopter")
    args = parser.parse_args()
    if args.prepared_build and args.action not in ("start","restart"):parser.error("--prepared-build exige start ou restart")
    root = Path(args.root).resolve()
    host, sep, port = args.address.rpartition(":")
    if not sep or host != "127.0.0.1" or not port.isdigit() or not 0 < int(port) < 65536:
        parser.error("--address : 127.0.0.1 et port fixe 1..65535 requis")
    if args.startup_timeout <= 0 or args.stop_timeout <= 0:
        parser.error("Délais strictement positifs requis")
    # External binaries stay external: classify before any Root/runtime
    # creation, locking or owned observation so `build` on a nonmanaged
    # resolved path refuses before those lifecycle/build side effects. Settings
    # and path metadata may already have been read; this is not OS confinement.
    binary = Path(args.binary).resolve() if args.binary else SOURCE / "bin" / "swarm-local"
    source_binary = binary in (SOURCE / "bin/swarm", SOURCE / "bin/swarm-local")
    if args.action == "build" and not source_binary:
        parser.error("Construction refusée : un binaire externe reste externe ; pour construire, sélectionnez explicitement un chemin source géré (bin/swarm ou bin/swarm-local) via --binary, SWARM_BINARY ou la configuration locale.")
    os.umask(0o077)
    root.mkdir(parents=True, exist_ok=True)
    runtime = root / ".swarm" / "local-web" / hashlib.sha256(args.address.encode()).hexdigest()[:16]
    runtime.mkdir(parents=True, exist_ok=True)
    state_path = runtime / "server.json"
    log_path = runtime / "server.log"
    with contextlib.ExitStack() as stack, (runtime / "lifecycle.lock").open("a") as lock:
        if args.action == "status":
            try:
                fcntl.flock(lock, fcntl.LOCK_SH | fcntl.LOCK_NB)
            except BlockingIOError:
                print(json.dumps({"status": "concurrent-operation", "running": None,
                                  "pid": None, "root": str(root), "url": f"http://{args.address}/",
                                  "ready": None, "engine": "rust", "binary": None,
                                  "binary_sha256": None}))
                return 2
        else:
            fcntl.flock(lock, fcntl.LOCK_EX)
        state = json.loads(state_path.read_text()) if state_path.exists() else None
        running = owned(state)
        if args.action == "configure":
            config_path.parent.mkdir(parents=True, exist_ok=True)
            temporary = config_path.with_suffix(".tmp")
            temporary.write_text(json.dumps({**settings, "root":str(root), "address":args.address, "mask_cifs":args.mask_cifs,
                                             "binary":str(binary) if args.binary else ""}))
            temporary.replace(config_path)
            print("Configuration locale enregistrée (projet et adresse stables).")
            return 0
        if args.action == "adopt":
            expected = [str(binary), "--root", str(root), "web", args.address]
            actual = identity(args.pid) if args.pid and args.pid > 1 else None
            if running or not actual or bytes.fromhex(actual["cmd"]).split(b"\0")[:-1] != [a.encode() for a in expected]:
                raise RuntimeError("Adoption refusée : PID, binaire, projet et adresse doivent correspondre exactement.")
            state_path.write_text(json.dumps({"pid":args.pid, "identity":actual}))
            print("Ancienne instance identifiée et adoptée ; aucune donnée modifiée.")
            return 0
        if args.action == "status":
            version,sha=running_version(args.address,root,state['pid']) if running else (None,None)
            available = ready(args.address, root) if running else False
            if running and not owned(state):raise RuntimeError('Server identity changed during status observation')
            print(json.dumps({"running": bool(running), "pid": state["pid"] if running else None,
                              "root": str(root), "url": f"http://{args.address}/", "ready": available,
                              "engine":"rust", "binary":version['binary'] if version else None,"binary_sha256":sha}))
            return 0 if running else 1
        if args.action == "logs":
            # The underlying server prints a bearer URL. Never expose that credential.
            for line in log_path.read_text().splitlines()[-80:] if log_path.exists() else []:
                print(line.split("/session/")[0] + "/session/[private]" if "/session/" in line else line)
            return 0
        if args.prepared_build and not source_binary:parser.error("--prepared-build exige le chemin binaire source géré")
        prepared = None
        if args.action == "build" or source_binary and (args.action == "restart" or args.action == "start" and (not running or args.prepared_build)):
            (SOURCE / "deploy").mkdir(parents=True, exist_ok=True)
            build_lock = stack.enter_context((SOURCE / "deploy/.local-build.lock").open("a"))
            fcntl.flock(build_lock, fcntl.LOCK_EX)
            pre = pre_sha = None
            if args.prepared_build:
                prepared,selected = prepare_recorded(SOURCE,binary,args.prepared_build)
            elif running:
                # Active fresh build: capture the owned image before the producer
                # so the candidate is pinned to that exact observed floor.
                pre,pre_sha = owned_running_version(state,args.address,root)
                prepared,selected = prepare_versioned_build(SOURCE,binary,installed={'version':pre['binary']['version'],'binary_sha256':pre_sha})
            else:
                prepared,selected = prepare_versioned_build(SOURCE, binary)
            try:
                if running and args.action in ('build','start','restart'):
                    live,live_sha=owned_running_version(state,args.address,root)
                    if not owned(state):raise RuntimeError('Server identity changed during managed candidate selection')
                    if pre is not None and (live['binary']['version'],live_sha)!=(pre['binary']['version'],pre_sha):
                        raise RuntimeError('Active engine image changed during the managed build: candidate refused, active server untouched.')
                    require_prepared_not_older(live['binary']['version'],selected['version'],live_sha,selected['binary_sha256'])
                    if args.prepared_build and args.action=="start":
                        if live_sha!=args.prepared_build:raise RuntimeError('Prepared start requires restart to replace an active server')
                        if prepared != binary:prepared.unlink()
                        prepared=None
            except BaseException as primary:
                try:
                    # A published or reused candidate is named by the delivery
                    # record: refusing to install it must not break that record.
                    if prepared is not None and prepared != binary:delivery_storage_module().discard_candidate(SOURCE,prepared)
                except BaseException as cleanup:raise BaseExceptionGroup('Managed candidate refusal and cleanup failed',[primary,cleanup])
                raise
        if prepared is not None and prepared != binary:
            stack.push(discard_on_refusal(prepared))
        # Pair guard: before stopping anything, refuse an engine replacement
        # that would desynchronize the authority assertion pair (2026-10-31
        # incident prevention). The currently running engine image, not the
        # candidate, is the one whose settings decide — `candidate` only
        # carries bytes the live server has not loaded yet. While the recorded
        # server was owned, the guard revalidates and reads that process through
        # /proc (identity and image inode rechecked around the query), never
        # the selected pathname, which may be missing or already replaced; a
        # foreign or vanished process is never adopted.
        if args.action in ("restart", "start"):
            pair_candidate = str(prepared) if prepared is not None else str(binary)
            require_matching_assertion_pair(str(binary), pair_candidate, str(root),
                                            running=state if running else None)
        if args.action in ("stop", "restart"):
            stop(state, args.stop_timeout, args.address)
            state_path.unlink(missing_ok=True)
            if args.action == "stop":
                print("Serveur arrêté. Missions, données et agents conservés.")
                return 0
            running = False
        if args.action == "rotate":
            # Owner key rotation: the server keeps its key in memory, so stop the
            # owned server, replace the key with the native command (it refuses
            # if anything still listens), then start again below without a build.
            if running:
                stop(state, args.stop_timeout, args.address)
                state_path.unlink(missing_ok=True)
                running = False
            subprocess.run([str(binary), "--root", str(root), "web-rotate", args.address, "--json"],
                           cwd=SOURCE, check=True, stdout=subprocess.DEVNULL)
            print("Clé locale du cockpit remplacée : anciens cookies et liens de connexion refusés.")
        if args.action == "build":
            if not running and prepared != binary:
                prepared.replace(binary)
            elif running:
                print("Candidat prêt ; restart l’installera après arrêt du seul serveur géré.")
            retire_accepted(binary, selected)
            return 0
        if args.action == "open" and not running:
            raise RuntimeError("Serveur absent : ./swarm.sh start")
        if not running:
            # Never kill an unrelated listener, even when its name contains swarm.
            with socket.socket() as sock:
                sock.settimeout(1)
                # Bind probes can reject TIME_WAIT sockets after a clean stop.
                # A live listener is refused here; the real server's bind remains
                # authoritative and also rejects a listener appearing afterwards.
                if sock.connect_ex((host, int(port))) == 0:
                    raise RuntimeError("Port occupé par une instance non gérée ; aucun processus arrêté. Utilisez --address ou arrêtez explicitement cette instance.")
            if prepared and prepared != binary:
                prepared.replace(binary)
            if not (root / ".swarm/state.db").exists():
                subprocess.run([str(binary), "--root", str(root), "init"], cwd=SOURCE,
                               check=True, stdout=subprocess.DEVNULL)
            server_command = [str(binary), "--root", str(root), "web", args.address]
            command = server_command
            if args.mask_cifs:
                command = ["bwrap", "--bind", "/", "/", "--tmpfs", "/cifs",
                           "--dev-bind", "/dev", "/dev", "--proc", "/proc", "--", *command]
            with log_path.open("ab") as log:
                process = subprocess.Popen(command, cwd=root, stdin=subprocess.DEVNULL,
                                           stdout=log, stderr=log, start_new_session=True)
            end = time.monotonic() + args.startup_timeout
            while time.monotonic() < end:
                if process.poll() is not None:
                    raise RuntimeError("Démarrage refusé ; ./swarm.sh logs pour le diagnostic sans clé privée.")
                if ready(args.address, root):
                    break
                time.sleep(.1)
            else:
                actual = server_identity(process.pid, server_command)
                if actual:
                    os.kill(actual["pid"], signal.SIGINT)
                process.send_signal(signal.SIGINT)
                process.wait(timeout=args.stop_timeout)
                raise RuntimeError("Délai de démarrage dépassé.")
            actual = server_identity(process.pid, server_command)
            if not actual:
                process.send_signal(signal.SIGINT)
                raise RuntimeError("Identité du serveur indisponible ; démarrage non adopté.")
            try:
                version,sha=running_version(args.address,root,actual['pid'])
                with binary.open('rb') as stream:expected_sha=hashlib.file_digest(stream,'sha256').hexdigest()
                if sha!=expected_sha or identity(actual['pid'])!=actual:
                    raise RuntimeError('Started native executable differs from the prepared candidate')
            except BaseException:
                # Signal only the process still matching our exact owned identity.
                if identity(actual['pid'])==actual:os.kill(actual['pid'],signal.SIGINT)
                raise
            state = {"pid": actual["pid"], "identity": actual,"binary_sha256":sha,"version":version['binary']}
            temporary = state_path.with_suffix(".tmp")
            temporary.write_text(json.dumps(state))
            temporary.replace(state_path)
        if prepared is not None:
            retire_accepted(binary, selected)
        try:
            front = authority_front(binary, root)
        except RuntimeError as error:
            # The server itself is up; only the browser hand-off is impossible.
            if not args.no_open:
                raise
            print("Avertissement : " + str(error), file=sys.stderr)
            front = None
        print(f"Swarm : http://{front or args.address}/" + (" (démon d’autorité ; moteur interne " + args.address + ")" if front else ""))
        if not args.no_open:
            opener = os.environ.get("SWARM_BROWSER", "xdg-open")
            url = f"http://{front}/login" if front else sign_in_url(binary, root, args.address)
            subprocess.run([opener, url], check=True,
                           stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    return 0


def refusal_text(error):
    """Describe a refusal, or every cause of a grouped one, for the operator.

    Never include a subprocess command line: an opener argument is a credential.
    """
    if isinstance(error, BaseExceptionGroup):
        return " ; ".join(refusal_text(cause) for cause in error.exceptions)
    if isinstance(error, subprocess.TimeoutExpired):
        return "commande externe sans réponse dans le délai"
    if isinstance(error, subprocess.SubprocessError):
        return "commande externe en échec"
    return str(error) or type(error).__name__


def discard_on_refusal(prepared):
    """Build the exit handler that removes a temporary copy after a refusal.

    It covers every failure between the selection and the replacement: assertion
    pair, stop, occupied port. The candidate named by the delivery record stays.
    After the replacement the staged path no longer exists: the handler then does
    nothing, not even reading the record. Both causes survive when the cleanup
    fails as well.
    """
    def handler(_kind, primary, _trace):
        """Run before the build lock is released; never hide the refusal."""
        if primary is not None and os.path.lexists(prepared):
            try:
                delivery_storage_module().discard_candidate(SOURCE, prepared)
            except BaseException as cleanup:
                raise BaseExceptionGroup('Managed candidate refusal and cleanup failed', [primary, cleanup])
        return False
    return handler


def retire_accepted(binary, selected):
    """Retire superseded candidates after acceptance, never failing the delivery.

    The new candidate is already installed or ready at this point, and cleanup
    only concerns extra local files. Whatever goes wrong is therefore reported on
    stderr, with what really happened to the file, instead of being raised.
    """
    try:
        outcomes = retire_superseded(SOURCE, binary, selected)
    except Exception as error:
        print(f"Avertissement : Retrait de l’ancien candidat interrompu ({type(error).__name__} : {error}).", file=sys.stderr)
        return
    for row in outcomes:
        if row["status"] == "retained":
            print(f"Avertissement : Ancien candidat conservé : {row['candidate']} ({row['reason']}).", file=sys.stderr)
        elif row["status"] != "retired":
            print(f"Avertissement : Ancien candidat retiré, durabilité non confirmée : {row['candidate']} ({row['reason']}).", file=sys.stderr)
        if "receipt_error" in row:
            fate = "conservé" if row["status"] == "retained" else "retiré"
            print(f"Avertissement : Ancien candidat {fate}, reçu final non écrit ({row['receipt_error']}).", file=sys.stderr)


def authority_front(binary, root):
    """Return the authority daemon listen address when the Root is in
    `authority` access mode, else None (owner-key mode, pre-v52 Root).

    In authority mode the engine refuses the owner cookie on every route
    except the launcher probes, so `open` must send the browser to the daemon
    sign-in page instead of an owner ticket. The daemon address has one
    source of truth: the `--listen` argument of the installed systemd unit
    written by `deploy/authority/install.sh` (path overridable with
    SWARM_AUTHORITY_UNIT for isolated tests). Errors: RuntimeError when the
    settings cannot be read or the unit is absent/unreadable/malformed; the
    owner fallback is never used silently in authority mode. No state change.
    """
    shown = subprocess.run([str(binary), "--root", str(root), "engine-settings", "show", "--json"],
                           cwd=SOURCE, capture_output=True, text=True)
    if shown.returncode != 0:
        raise RuntimeError("Réglages du moteur illisibles ; mode d’accès inconnu.")
    try:
        mode = json.loads(shown.stdout)["values"].get("web_access_mode", "owner-key")
    except (ValueError, KeyError, TypeError, AttributeError):
        raise RuntimeError("Réglages du moteur illisibles ; mode d’accès inconnu.") from None
    if mode != "authority":
        return None
    unit = Path(os.environ.get("SWARM_AUTHORITY_UNIT", "/etc/systemd/system/swarm-authority.service"))
    try:
        lines = unit.read_text().splitlines()
    except OSError:
        raise RuntimeError(f"Mode authority sans démon installé ({unit}) : sudo deploy/authority/install.sh") from None
    for line in lines:
        if line.startswith("ExecStart="):
            words = line.split()
            if "--listen" in words[:-1]:
                listen = words[words.index("--listen") + 1]
                host, _, port = listen.partition(":")
                if host == "127.0.0.1" and port.isdigit():
                    return listen
    raise RuntimeError(f"Adresse d’écoute du démon introuvable dans {unit}.")


def sign_in_url(binary, root, address):
    """Return the browser URL for `open`: a single-use ticket link when the
    native `web-ticket` command issues one, else the plain login page.

    The ticket URL is a short-lived secret (saved v50 lifetime, consumed on
    first use): it is passed only to the opener, never printed or logged.
    A refusal (older binary, Root that has not adopted the v50 setting, read
    failure) is reported on stderr with its stable code and falls back to the
    key form, which keeps working; no state is changed by the fallback.
    """
    plain = f"http://{address}/login?next=/live.html"
    result = subprocess.run([str(binary), "--root", str(root), "web-ticket", address, "/live.html", "--json"],
                            cwd=SOURCE, capture_output=True, text=True)
    if result.returncode == 0:
        try:
            url = json.loads(result.stdout)["url"]
        except (ValueError, KeyError, TypeError):
            url = ""
        if isinstance(url, str) and url.startswith(f"http://{address}/login?ticket="):
            return url
        print("Lien de connexion à usage unique illisible ; page de connexion classique ouverte.", file=sys.stderr)
        return plain
    try:
        code = json.loads(result.stderr or "{}").get("failure", {}).get("code", "inconnu")
    except (ValueError, AttributeError):
        code = "inconnu"
    hint = " Enregistrez une fois les réglages dans Admin pour adopter la durée du ticket (v50)." if code == "web-ticket-settings" else ""
    print(f"Lien de connexion à usage unique indisponible ({code}) ; page de connexion classique ouverte.{hint}", file=sys.stderr)
    return plain


AUTHORITY_ETC = Path(os.environ.get("SWARM_AUTHORITY_ETC", "/etc/swarm-authority"))
AUTHORITY_INSTALLED = Path(os.environ.get("SWARM_AUTHORITY_INSTALLED", "/usr/local/lib/swarm-authority/swarm-authority"))

# Assertion protocols the launcher can recognize in a binary. Each protocol era
# hardcodes exactly one domain byte string (`rust/crates/swarm-authority/src/
# assertion.rs` signs and verifies with it), so byte presence is the observable
# that tells which protocol a daemon or engine speaks. Newest first: verify()
# refuses every other claim version, so a binary carrying several markers
# speaks the newest. v3 is the hybrid Ed25519 and ML-DSA-65 signature; v2 and
# v1 were Ed25519 only and are refused by a v3 engine.
ASSERTION_PROTOCOL_DOMAINS = (
    ("v3", b"swarm-authority-assertion-v3\0"),
    ("v2", b"swarm-authority-assertion-v2\0"),
    ("v1", b"swarm-authority-assertion-v1\0"),
)


def assertion_protocol(path):
    """Return the assertion protocol a binary speaks, from its embedded domain
    marker ("v3"/"v2"/"v1"), or None when the file is missing/unreadable or carries
    no known marker. The 2026-10-31 incident (engine v2 running against an
    installed v1 daemon) refused every relayed request with `assertion-format`;
    this byte-presence observable was verified on the installed daemon, the
    release build and the engine. Reads the file whole (the launcher already
    hashes binaries whole); executes nothing, changes nothing.
    """
    try:
        data = Path(path).read_bytes()
    except OSError:
        return None
    return next((name for name, marker in ASSERTION_PROTOCOL_DOMAINS if marker in data), None)


def _engine_settings_mode(shown):
    """Extract `web_access_mode` from a completed `engine-settings show --json`
    run, refusing instead of guessing.

    A missing run, a nonzero exit or an unparseable/malformed payload raises
    RuntimeError ("Réglages du moteur illisibles ; ...") so an unknowable mode
    is never silently treated as the owner-key default; a present-but-unset
    key keeps the historical owner-key fallback, unchanged in width. Returns
    the mode value; reads the completed-process object only, does no IO.
    A failed child's return code is retained in the safe diagnostic; its private
    stdout/stderr are not copied into the public error.
    Missing-mode fallback and accepted mode values retain the existing policy;
    this parser alone does not establish a stronger settings schema.
    """
    if shown is None:
        raise RuntimeError("Réglages du moteur illisibles ; compatibilité d’assertion inconnaissable, moteur non arrêté.")
    if shown.returncode != 0:
        raise RuntimeError(
            f"Réglages du moteur illisibles (code {shown.returncode}) ; "
            "compatibilité d’assertion inconnaissable, moteur non arrêté.")
    try:
        return json.loads(shown.stdout)["values"].get("web_access_mode", "owner-key")
    except (ValueError, KeyError, TypeError, AttributeError) as error:
        raise RuntimeError("Réglages du moteur illisibles ; compatibilité d’assertion inconnaissable, moteur non arrêté.") from error

def _require_owned_image(state, descriptor=None):
    """Refuse unless `state` still names the running process and `descriptor`
    still refers to that process's current kernel image when supplied.

    descriptor=None performs only the pre-open process check. The caller must
    retain the lifecycle lock and recheck the opened image around its query.

    `owned` rechecks the full recorded identity (pid, kernel start time,
    executable name, cmdline) against /proc; a matching pathname or file
    owner alone is never accepted. The opened descriptor's (st_dev, st_ino)
    must equal a fresh stat of /proc/<pid>/exe, so a differing process or image observed at either check is refused even
    when the old path still exists. A temporary change between observations
    can remain unseen; this is not a continuous process lease. Errors: RuntimeError naming the identity or inode
    mismatch; OSError from the stat calls propagates unchanged for the caller
    to wrap with its cause. Limits: Linux /proc only; narrows but does not
    eliminate image-swap windows (no full TOCTOU claim). Read-only generic
    image observation shared by every owned reader; it decides nothing about
    settings, versions or any other caller outcome by itself.
    """
    if not owned(state):
        raise RuntimeError(
            f"Identité du moteur en cours (pid {state['pid']}) changée pendant l’observation de l’image ; "
            "observation refusée, moteur non arrêté.")
    if descriptor is None:
        return
    opened = os.fstat(descriptor)
    current = os.stat(f"/proc/{state['pid']}/exe")
    if (opened.st_dev, opened.st_ino) != (current.st_dev, current.st_ino):
        raise RuntimeError(
            f"Image du moteur en cours (pid {state['pid']}) remplacée pendant l’observation de l’image ; "
            "observation refusée, moteur non arrêté.")

def owned_running_version(state, address, root):
    """Read the protected native-version DTO and hash the held owned image.

    Caller preconditions: loopback address, lifecycle lock held, build locks
    held when called from the managed build block, and `state` recording the
    owned server. Opens /proc/<recorded pid>/exe once with
    O_RDONLY|O_CLOEXEC after the pre-open identity check, revalidates the
    full recorded identity and the descriptor's (st_dev, st_ino) against a
    fresh /proc/<pid>/exe stat after the open and again after the protected
    query and hashing, then closes the descriptor and only then returns the
    (DTO, sha256) pair, like running_version. The hash always covers the
    bytes of the held descriptor — never the selected pathname and never an
    independently reopened /proc/<pid>/exe — read straight to EOF through
    os.read with the stdlib buffer only: no size cap, deadline, retry or
    child process here. session_request plus urlopen(timeout=1) reuse the
    existing individual-probe deadline, no new global watchdog; the body
    must be a dict with schema_version 1, a binary object and a nonempty
    string binary.version — canonical form and version ordering stay the
    producer's job. This is local observation of the running image, not
    cryptographic server authentication: a swap completing between the
    bracketing checks can remain unseen, and no continuous process lease is
    claimed. Errors: RuntimeError with the original OSError attached as
    __cause__ when the descriptor cannot be opened or the protected read
    fails on OSError; ValueError for an unusable body; RuntimeError naming
    the identity or inode change from the guard; BaseExceptionGroup with the
    primary original cause first when a body failure strikes while the
    descriptor also cannot be closed; and a close failure after an
    otherwise successful read refuses instead of returning a version,
    never claiming the descriptor is definitely closed. No Root write,
    settings change, provider call or native child; raw HTTP bodies and
    private credentials are never printed.
    """
    _require_owned_image(state)
    try:
        descriptor = os.open(f"/proc/{state['pid']}/exe", os.O_RDONLY | os.O_CLOEXEC)
    except OSError as error:
        raise RuntimeError(
            f"Descripteur de l’image du moteur en cours (pid {state['pid']}) indisponible ; "
            "version courante inconnaissable, moteur non arrêté.") from error
    try:
        _require_owned_image(state, descriptor)
        request = session_request(address, root, '/api/v1/native-version')
        with urllib.request.urlopen(request, timeout=1) as response:
            value = json.load(response)
        if not isinstance(value,dict) or value.get('schema_version')!=1 or not isinstance(value.get('binary'),dict) or not isinstance(value['binary'].get('version'),str) or not value['binary']['version']:
            raise ValueError('Native compiled version response invalid')
        digest = hashlib.sha256()
        while True:
            chunk = os.read(descriptor, io.DEFAULT_BUFFER_SIZE)
            if not chunk:
                break
            digest.update(chunk)
        sha = digest.hexdigest()
        _require_owned_image(state, descriptor)
    except BaseException as primary:
        try:
            os.close(descriptor)
        except BaseException as cleanup:
            raise BaseExceptionGroup(
                "Lecture de la version du moteur en cours refusée et fermeture du descripteur échouée",
                [primary, cleanup])
        if isinstance(primary, OSError):
            raise RuntimeError(
                f"Lecture de la version sur l’image du moteur en cours (pid {state['pid']}) impossible ; "
                "version courante inconnaissable, moteur non arrêté.") from primary
        raise
    try:
        os.close(descriptor)
    except OSError as error:
        raise RuntimeError(
            f"Descripteur de l’image du moteur en cours (pid {state['pid']}) non refermé ; "
            "moteur non arrêté.") from error
    return value, sha


@contextlib.contextmanager
def owned_engine_mode(state, root):
    """Read `web_access_mode` from the exact owned running engine image.

    Opens the process kernel image once through /proc/<pid>/exe, requires the
    full recorded identity and the opened descriptor's (st_dev, st_ino) to
    match a fresh /proc/<pid>/exe stat, runs the public read-only
    `engine-settings show --json` query with the child inheriting the
    descriptor via pass_fds and exec'ing /proc/self/fd/<fd> — the child thus
    runs the exact loaded image, not a pathname another writer could have
    replaced — revalidates identity and inode after the child exits, parses
    the mode, and only then closes the descriptor before yielding. The
    descriptor is not returned; only the parsed mode leaves this helper.
    Closing it does not confine the OS or forbid other image references. Yields
    the `web_access_mode` value. Errors: RuntimeError when the descriptor
    cannot be opened (original OSError attached as __cause__), when the
    process identity or the image inode changed between the bracketing
    checks, when the settings child cannot be started (original OSError
    attached) or its output is unusable, or when the descriptor cannot be
    closed; a failure striking while an earlier refusal already propagates
    raises BaseExceptionGroup with the primary cause first, never dropping
    it. Limits: Linux /proc only (elsewhere the open fails and the guard
    refuses closed); identity plus dev/ino narrows but does not eliminate
    image-swap windows; a deleted-but-running image stays observable and
    executable through the held descriptor; the child sees /proc/self/fd/<fd>
    as its argv[0]. Reads only; mutates nothing on the Root and starts
    nothing but the settings-query child.
    """
    _require_owned_image(state)
    try:
        descriptor = os.open(f"/proc/{state['pid']}/exe", os.O_RDONLY | os.O_CLOEXEC)
    except OSError as error:
        raise RuntimeError(
            f"Descripteur de l’image du moteur en cours (pid {state['pid']}) indisponible ; "
            "réglages inconnaissables, moteur non arrêté.") from error
    try:
        _require_owned_image(state, descriptor)
        shown = subprocess.run(
            [f"/proc/self/fd/{descriptor}", "--root", str(root),
             "engine-settings", "show", "--json"],
            cwd=SOURCE, capture_output=True, text=True, pass_fds=(descriptor,))
        _require_owned_image(state, descriptor)
        mode = _engine_settings_mode(shown)
    except BaseException as primary:
        try:
            os.close(descriptor)
        except BaseException as cleanup:
            raise BaseExceptionGroup(
                "Lecture des réglages du moteur en cours refusée et fermeture du descripteur échouée",
                [primary, cleanup])
        if isinstance(primary, OSError):
            raise RuntimeError(
                f"Lecture des réglages sur l’image du moteur en cours (pid {state['pid']}) impossible ; "
                "réglages inconnaissables, moteur non arrêté.") from primary
        raise
    try:
        os.close(descriptor)
    except OSError as error:
        raise RuntimeError(
            f"Descripteur de l’image du moteur en cours (pid {state['pid']}) non refermé ; "
            "moteur non arrêté.") from error
    yield mode

def require_matching_assertion_pair(current, candidate, root, *, running=None):
    """Refuse an engine replacement that would desynchronize the authority pair,
    before the launcher stops anything.

    The saved access mode is read from the engine that will actually be
    replaced. When `running` carries the launcher's owned server record (pid
    plus identity from server.json, still matching /proc), the mode comes from
    that exact process's kernel image through `owned_engine_mode`: a held
    /proc/<pid>/exe descriptor, identity and image inode rechecked before and
    after the public read-only settings query, the child exec'ing
    /proc/self/fd/<fd> inherited via pass_fds. The selected install pathname
    (`current`) is then irrelevant — it may be missing or already differ from
    the loaded image. With no owned server (`running=None`), the mode is read
    by executing the installed engine at `current`; on an initialized Root
    (.swarm/state.db present) a missing `current` is refused, because the
    saved mode is then unknowable and guessing would risk the 2026-10-31
    desynchronization; restoring a current engine requires the supported
    delivery route and its own qualification); a never-initialized Root keeps the historical
    skip, since nothing was ever switchable there.

    On a Root whose saved access mode is `authority` (read through the public
    read-only `engine-settings show`), the installed daemon
    (SWARM_AUTHORITY_INSTALLED, default
    /usr/local/lib/swarm-authority/swarm-authority) and the candidate engine
    binary must speak the same assertion protocol. Errors: RuntimeError naming
    both binaries, their protocols and the supported recovery (`./swarm.sh
    authority install`) on protocol mismatch or on an installed daemon file
    that carries no recognized protocol marker; a mode that cannot be read
    from an initialized Root — including through the owned running engine — is
    also refused (never silently treated as owner-key). Passes: owner-key
    Roots, a Root never initialized (no .swarm/state.db — the saved mode is
    then the owner-key default, nothing was ever switchable), and an absent
    daemon file (nothing on disk to desynchronize with; refusing would lock
    the operator out of a Root whose daemon was uninstalled, and the start
    path already warns about the missing front). Limits: the guard observes
    AUTHORITY_INSTALLED only — a daemon served from another path is out of its
    sight, and a copied authority Root whose daemon is elsewhere still fails
    closed at runtime with `assertion-format` on every relayed request;
    `authority install` replaces the daemon before the engine restart this
    guard observes, so the supported recovery stays a same-tree rebuild of
    both sides. Reads settings and binary bytes; starts, stops and
    reconfigures nothing; the owned-process observation is read-only and the
    descriptor never outlives the settings query. The three positional
    arguments keep their meaning for direct callers: `current` decides only
    when no owned server is running.
    """
    if not (Path(root) / ".swarm" / "state.db").is_file():
        return
    if running is not None:
        # The descriptor is already closed here; only the parsed mode escapes.
        with owned_engine_mode(running, root) as mode:
            pass
    else:
        if not Path(current).is_file():
            raise RuntimeError(
                f"Binaire courant absent ({current}) sur un Root initialisé ; "
                "compatibilité d’assertion inconnaissable, opération non engagée.")
        try:
            shown = subprocess.run([str(current), "--root", str(root), "engine-settings", "show", "--json"],
                                   cwd=SOURCE, capture_output=True, text=True)
        except OSError as error:
            raise RuntimeError("Réglages du moteur illisibles ; compatibilité d’assertion inconnaissable, moteur non arrêté.") from error
        mode = _engine_settings_mode(shown)
    if mode != "authority":
        return
    installed_path = Path(AUTHORITY_INSTALLED)
    if not installed_path.is_file():
        return
    installed = assertion_protocol(installed_path)
    candidate_protocol = assertion_protocol(candidate)
    if installed is not None and installed == candidate_protocol:
        return
    def label(protocol, path):
        if protocol is not None:
            return protocol
        return "absent" if not Path(path).is_file() else "sans-protocole-reconnu"
    raise RuntimeError(
        f"Paire d’assertion incompatible : démon installé ({installed_path})={label(installed, installed_path)}, "
        f"moteur candidat ({candidate})={label(candidate_protocol, candidate)}. Moteur non arrêté ; "
        f"rétablissez la paire avec ./swarm.sh authority install puis relancez le redémarrage.")


def unit_addresses():
    """Return (listen, engine) from the installed daemon unit `ExecStart`
    (single source of truth written by install.sh). RuntimeError when the
    unit is missing or lacks either address."""
    unit = Path(os.environ.get("SWARM_AUTHORITY_UNIT", "/etc/systemd/system/swarm-authority.service"))
    try:
        words = next(l for l in unit.read_text().splitlines() if l.startswith("ExecStart=")).split()
    except (OSError, StopIteration):
        raise RuntimeError(f"Démon d’autorité non installé ({unit}) : ./swarm.sh authority install --admin LOGIN --display NOM") from None
    found = {}
    for flag in ("--listen", "--engine"):
        if flag in words[:-1]:
            found[flag] = words[words.index(flag) + 1]
    if set(found) != {"--listen", "--engine"}:
        raise RuntimeError(f"Adresses du démon introuvables dans {unit}.")
    return found["--listen"], found["--engine"]


def set_access_mode(binary, root, mode, key):
    """Switch the Root's saved `web_access_mode` (and daemon public key) with
    the public engine-settings preview → apply flow; no-op when already set.
    A Root saved under an older document version is adopted to the current
    one (`describe` defaults fill the newer fields, saved values win), as the
    Admin save does; the change envelope must carry that version.
    Takes effect at the next engine start. Errors: RuntimeError with the
    engine's refusal code."""
    def cli(*args):
        r = subprocess.run([str(binary), "--root", str(root), *args], cwd=SOURCE, capture_output=True, text=True)
        if r.returncode != 0:
            try:
                code = json.loads(r.stderr)["failure"]["code"]
            except (ValueError, KeyError, TypeError):
                code = "inconnu"
            raise RuntimeError(f"Réglages du moteur refusés ({code}).")
        return json.loads(r.stdout)
    shown = cli("engine-settings", "show", "--json")
    values = dict(shown["values"])
    if values.get("web_access_mode") == mode and (key is None or values.get("web_authority_public_key") == key):
        return False
    schema = shown["schema_version"]
    described = cli("engine-settings", "describe", "--json")
    if schema < described["document_schema_version"]:
        # Older Root (e.g. v49): adopt the current document like the Admin
        # does — saved values kept, newer fields from the versioned defaults.
        values = {**described["defaults"], **values}
        schema = described["document_schema_version"]
        print(f"  (réglages adoptés en v{schema} : nouveaux champs aux valeurs d’installation)", flush=True)
    values["web_access_mode"] = mode
    if key is not None:
        values["web_authority_public_key"] = key
    change = {"schema_version": schema, "event_id": "swarm-sh-authority-" + str(int(time.time())),
              "expected_revision": shown["revision"], "values": values,
              "reason": f"./swarm.sh authority : mode d’accès {mode}", "preview_token": ""}
    request = root / ".swarm" / "local-web" / "access-mode-change.json"
    request.parent.mkdir(parents=True, exist_ok=True)
    try:
        request.write_text(json.dumps(change))
        change["preview_token"] = cli("engine-settings", "preview", "--input", str(request), "--json")["preview_token"]
        request.write_text(json.dumps(change))
        cli("engine-settings", "apply", "--input", str(request), "--json")
    finally:
        request.unlink(missing_ok=True)
    return True


def restart_authority(startup_timeout):
    """Restart a running local authority and verify its new executable.

    Read the endpoint from the installed unit and pin the installed file's
    digest before restart. Refuse a stopped service or invalid endpoint.
    If the restart succeeds but HTTP or identity verification fails, report
    that the restart was requested and leave the resulting state for inspection.
    This operation only targets the authority unit and requires sudo.
    """
    from verification.verify_authority_restart import main_pid, verify_restart

    listen, _ = unit_addresses()
    host, _, port_text = listen.rpartition(":")
    if host != "127.0.0.1" or not port_text.isascii() or not port_text.isdecimal():
        raise RuntimeError("Adresse IPv4 locale du démon invalide.")
    port = int(port_text)
    if not 1 <= port <= 65535:
        raise RuntimeError("Port du démon d’autorité invalide.")

    subprocess.run(["sudo", "-v"], check=True)
    previous_pid = main_pid()
    if previous_pid <= 0:
        raise RuntimeError("Démon d’autorité arrêté ; utilisez ./swarm.sh authority enable.")
    with AUTHORITY_INSTALLED.open("rb") as executable:
        expected_sha = hashlib.file_digest(executable, "sha256").hexdigest()

    print("→ Redémarrage du démon d’autorité (sudo)", flush=True)
    subprocess.run(["sudo", "-n", "--", "systemctl", "restart", "swarm-authority.service"], check=True)
    try:
        pid = verify_restart(previous_pid, expected_sha, port, startup_timeout)
    except (OSError, ValueError, RuntimeError, HTTPException, subprocess.CalledProcessError) as error:
        raise RuntimeError(
            f"Redémarrage demandé ; disponibilité ou identité du démon non confirmée : {error}"
        ) from error
    print(f"Démon d’autorité prêt · PID {pid} · SHA-256 {expected_sha}")


def authority(argv):
    """`./swarm.sh authority install|enable|disable|restart|status`: the one entry
    point for the cockpit authority daemon (phase B).

    - install [--admin LOGIN --display NOM] : build the release daemon, then run
      `sudo deploy/authority/install.sh` (sudo password and the first user's
      password are asked on this terminal; idempotent, restarts a running
      service). Names are required for a first installation only; refresh of an
      initialized installation preserves accounts without inventing an identity.
      Failures after installation preserve that known effect and original cause;
      they never claim that an unreadable mode means a successful owner fallback.
    - enable : stop the engine, save `authority` mode + the installed daemon
      key, move the engine to the unit's internal `--engine` address, start
      it, `sudo systemctl enable --now swarm-authority`, open the sign-in page.
      Refuses while the installed daemon differs from the last release build
      (an outdated daemon would be activated).
    - disable : `sudo systemctl disable --now`, back to `owner-key` mode, the
      engine on the daemon's former public address.
    - restart : restart the running daemon only, then verify its HTTP response
      and executable digest. It neither restarts the engine nor opens a browser.
    - status : unit, service, engine mode and whether the installed daemon
      equals the *last* release build (read only: it does not rebuild, so a
      stale build can hide newer sources; `enable` rebuilds before comparing).
    - accept-restore : after a deliberate restore of the daemon state (the
      engine then refuses assertions with `web-assertion-rollback`/`-fork`),
      stop the engine, reset the Root rollback witness (recorded in the
      Root attribution ledger) and start it again.
    - reset-password LOGIN : break-glass password reset through sudo, as the
      daemon account (`swarm-authority set-password`); the new password is
      asked twice on this terminal. For when no administrator can sign in;
      otherwise an administrator resets it from the Admin.
    Every step prints what it does; a failure stops at that step (rerun after
    fixing: completed steps are no-ops). Uses only public commands.
    """
    parser = argparse.ArgumentParser(prog="swarm.sh authority", description="Démon d’autorité du cockpit (comptes, connexion)")
    parser.add_argument("step", choices=["install", "enable", "disable", "restart", "status", "reset-password", "accept-restore"])
    parser.add_argument("login", nargs="?", help="compte (reset-password)")
    parser.add_argument("--admin")
    parser.add_argument("--display")
    parser.add_argument("--no-open", action="store_true")
    parser.add_argument("--startup-timeout", type=float,
                        help=f"attente HTTP du démon après restart en secondes (défaut : {LOCAL_STARTUP_TIMEOUT})")
    args = parser.parse_args(argv)
    if args.startup_timeout is not None and args.step != "restart":
        parser.error("--startup-timeout est réservé à authority restart")
    if args.step == "restart":
        timeout = LOCAL_STARTUP_TIMEOUT if args.startup_timeout is None else args.startup_timeout
        if not math.isfinite(timeout) or timeout <= 0:
            parser.error("--startup-timeout doit être positif et fini")
        restart_authority(timeout)
        return 0
    me = [sys.executable, str(Path(__file__).resolve())]
    built = SOURCE / "rust" / "target" / "release" / "swarm-authority"
    sha = lambda p: hashlib.sha256(p.read_bytes()).hexdigest() if p.exists() else None
    def step(text):
        print("→ " + text, flush=True)
    if args.step == "install":
        if bool(args.admin) != bool(args.display):
            parser.error("install exige --admin LOGIN et --display NOM ensemble")
        if not args.admin and not Path("/etc/swarm-authority/initialized").is_file():
            parser.error("première installation : --admin LOGIN --display NOM requis")
        step("Compilation du démon (release)")
        subprocess.run(["cargo", "build", "--release", "-p", "swarm-authority"], cwd=SOURCE / "rust", check=True)
        step("Installation système (sudo)")
        install_args = ["--admin", args.admin, "--display", args.display] if args.admin else []
        subprocess.run(["sudo", str(SOURCE / "deploy/authority/install.sh"), *install_args], check=True)
        try:
            settings = json.loads((SOURCE / "deploy" / "local-web.json").read_text()) if (SOURCE / "deploy" / "local-web.json").exists() else {}
            root = Path(os.environ.get("SWARM_PROJECT_ROOT", settings.get("root", str(SOURCE)))).resolve()
            binary = Path(settings["binary"]).resolve() if settings.get("binary") else SOURCE / "bin" / "swarm-local"
            shown = subprocess.run([str(binary), "--root", str(root), "engine-settings", "show", "--json"], cwd=SOURCE, capture_output=True, text=True, check=True)
            mode = json.loads(shown.stdout)["values"]["web_access_mode"]
            if mode not in ("authority", "owner-key"):
                raise ValueError("engine-access-mode-invalid")
        except (OSError, ValueError, KeyError, TypeError, AttributeError, RuntimeError, subprocess.CalledProcessError) as error:
            raise RuntimeError("Démon installé ; configuration ou réglages moteur illisibles, suite non effectuée.") from error
        if mode == "authority":
            # Daemon and engine share the assertion format: refresh both.
            step("Reconstruction et redémarrage du moteur (même format d’assertion que le démon)")
            try:
                subprocess.run([*me, "restart", "--no-open"], check=True)
            except (OSError, subprocess.CalledProcessError) as error:
                raise RuntimeError("Démon installé ; redémarrage moteur non confirmé, paire à vérifier.") from error
            print("Démon et moteur à jour.")
        else:
            print("Démon installé. Suite : ./swarm.sh authority enable")
        return 0
    settings = json.loads((SOURCE / "deploy" / "local-web.json").read_text()) if (SOURCE / "deploy" / "local-web.json").exists() else {}
    root = Path(os.environ.get("SWARM_PROJECT_ROOT", settings.get("root", str(SOURCE)))).resolve()
    binary = Path(settings["binary"]).resolve() if settings.get("binary") else SOURCE / "bin" / "swarm-local"
    service = lambda: subprocess.run(["systemctl", "is-active", "swarm-authority"], capture_output=True, text=True).stdout.strip()
    if args.step == "status":
        try:
            listen, engine = unit_addresses()
        except RuntimeError:
            listen = engine = None
        mode = None
        if binary.exists():
            shown = subprocess.run([str(binary), "--root", str(root), "engine-settings", "show", "--json"], cwd=SOURCE, capture_output=True, text=True)
            with contextlib.suppress(ValueError, KeyError):
                mode = json.loads(shown.stdout)["values"].get("web_access_mode", "owner-key")
        print(json.dumps({"installed": listen is not None, "service": service(), "listen": listen, "engine": engine,
                          "engine_mode": mode, "engine_address": settings.get("address"),
                          "installed_matches_build": sha(AUTHORITY_INSTALLED) is not None and sha(AUTHORITY_INSTALLED) == sha(built)}, indent=1))
        return 0
    if args.step == "accept-restore":
        step("Arrêt du moteur")
        subprocess.run([*me, "stop"], check=True)
        step("Témoin de retour arrière remis à zéro (noté dans le registre d’attribution)")
        try:
            subprocess.run([str(binary), "--root", str(root), "web-authority-witness", "reset", "--json"], cwd=SOURCE, check=True)
        finally:
            subprocess.run([*me, "start"] + (["--no-open"] if args.no_open else []), check=True)
        print("Restauration acceptée : le prochain accès rétablit le témoin.")
        return 0
    listen, engine = unit_addresses()
    if args.step == "reset-password":
        if not args.login:
            parser.error("reset-password exige LOGIN")
        unit = Path(os.environ.get("SWARM_AUTHORITY_UNIT", "/etc/systemd/system/swarm-authority.service"))
        words = next(l for l in unit.read_text().splitlines() if l.startswith("ExecStart=")).split()
        declaration, pin = words[words.index("--declaration") + 1], words[words.index("--pin") + 1]
        step(f"Nouveau mot de passe pour « {args.login} » (sudo)")
        subprocess.run(["sudo", "runuser", "-u", "swarm-authority", "--", str(AUTHORITY_INSTALLED), "set-password", args.login,
                        "--declaration", declaration, "--pin", pin, "--json"], check=True)
        print("Mot de passe remplacé ; les sessions ouvertes de ce compte prennent fin.")
        return 0
    if args.step == "enable":
        # Compare with the current sources, not a stale earlier build.
        step("Compilation du démon (release) pour comparer avec le démon installé")
        subprocess.run(["cargo", "build", "--release", "-p", "swarm-authority"], cwd=SOURCE / "rust", check=True)
        if sha(AUTHORITY_INSTALLED) != sha(built):
            raise RuntimeError("Le démon installé diffère du dernier build : ./swarm.sh authority install --admin LOGIN --display NOM")
        try:
            # The engine pins the hybrid assertion key; `public_key` is the
            # Ed25519 journal pin and is refused by the engine setting.
            key = (AUTHORITY_ETC / "assertion_public_key").read_text().strip()
        except OSError:
            raise RuntimeError(
                f"Clé d’assertion hybride du démon illisible ({AUTHORITY_ETC}/assertion_public_key). "
                "Réinstallez le démon : ./swarm.sh authority install --admin LOGIN --display NOM") from None
        step("Arrêt du moteur")
        subprocess.run([*me, "stop"], check=True)
        step("Réglage : mode d’accès authority + clé du démon")
        try:
            set_access_mode(binary, root, "authority", key)
        except RuntimeError:
            # Nothing switched: give the engine back where it was.
            subprocess.run([*me, "start", "--no-open"], check=False)
            raise
        step(f"Moteur déplacé sur l’adresse interne {engine}")
        subprocess.run([*me, "configure", "--address", engine], check=True)
        subprocess.run([*me, "start", "--no-open"], check=True)
        step("Démarrage du démon (sudo)")
        subprocess.run(["sudo", "systemctl", "enable", "--now", "swarm-authority"], check=True)
        print(f"Bascule faite. Connexion : http://{listen}/login")
        if not args.no_open:
            subprocess.run([os.environ.get("SWARM_BROWSER", "xdg-open"), f"http://{listen}/login"], check=True,
                           stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        return 0
    # disable
    step("Arrêt du démon (sudo)")
    subprocess.run(["sudo", "systemctl", "disable", "--now", "swarm-authority"], check=True)
    step("Arrêt du moteur")
    subprocess.run([*me, "stop"], check=True)
    step("Réglage : mode d’accès owner-key")
    try:
        set_access_mode(binary, root, "owner-key", "")  # owner-key requires an empty key
    except RuntimeError:
        subprocess.run([*me, "start", "--no-open"], check=False)
        raise
    step(f"Moteur remis sur l’adresse publique {listen}")
    subprocess.run([*me, "configure", "--address", listen], check=True)
    subprocess.run([*me, "start"] + (["--no-open"] if args.no_open else []), check=True)
    print("Retour au mode clé locale fait.")
    return 0


if __name__ == "__main__":
    try:
        if sys.argv[1:2] == ["authority"]:
            sys.exit(authority(sys.argv[2:]))
        sys.exit(main())
    except (OSError, ValueError, RuntimeError, subprocess.SubprocessError, BaseExceptionGroup) as error:
        print("Opération refusée : " + refusal_text(error), file=sys.stderr)
        sys.exit(2)
