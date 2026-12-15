"""Launch one isolated PQ01 readback. Never execute a recipe or archive."""
from contextlib import ExitStack
import os
from pathlib import Path
import re
import stat
import subprocess
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
try:
    import pq01_readback as review
finally:
    del sys.path[0]

require = review.require
TEMP = review.MOUNT / "tmp"
READER = HERE / "pq01_readback.py"


def completed(folder, pin, profile):
    """Admit only a separately pinned completed pass in the held private folder."""
    review.witness.private(folder)
    raw, _ = review.read_file(folder, "result.json")
    require(review.recipe.digest(raw) == pin)
    result = review.decode(raw)
    review.validate_result(result, profile)
    return result


def summary(code, stdout, stderr, pin, profile):
    """Return only a coherent success, treating missing or contradictory data as uncertain."""
    require(code == 0 and not stderr and stdout.endswith(b"\n") and stdout.count(b"\n") == 1)
    value = review.decode(stdout)
    attempts, retained, empty = review.TOTALS[review.select_profile(profile)]
    require(value == dict(recipe=profile, attempts=attempts, retained=retained,
                          empty=empty, result_sha256=pin))
    require(all(type(value[key]) is int for key in ("attempts", "retained", "empty")))
    return value


def child_environment(scratch, profile):
    """Forward only the admitted PQ01 setting and the reader's isolated environment."""
    review.select_profile(profile)
    env = {key: str(scratch) for key in review.controller.TEMP_KEYS}
    env.update(PATH=os.defpath, HOME=str(Path.home()))
    option = review.desktop_capture.PQ01_HOST
    if profile == review.READERS and option in os.environ:
        env[option] = os.environ[option]
    return env


def launch(path, pin, tag, *, profile):
    """Run the checkout reader once under an already admitted parent environment.

    The owner supplies a unique capture tag, canonical result directory and
    independent SHA-256. Raise on uncertainty and leave all created objects intact.
    """
    output = Path(path)
    require(str(output) == path and output.is_absolute() and review.EVIDENCE in output.parents)
    require(re.fullmatch("[0-9a-f]{64}", pin) and re.fullmatch("[0-9a-f]{32}", tag))
    name = "readback-" + tag
    scratch, capture = TEMP / name, review.EVIDENCE / name
    with review.admission(profile) as (volume, guard), ExitStack() as held:
        require(output.resolve(strict=True) == output and READER.resolve(strict=True) == READER
                and READER.is_file() and os.access(READER, os.R_OK))
        mount = review.controller.mount_id(volume)
        paths = {}

        def hold(directory, parent=None):
            """Pin a canonical non-redirected directory until both streams are reread."""
            require(directory.resolve(strict=True) == directory
                    and review.recipe._ancestor_modes_private(directory))
            fd = os.open(directory if parent is None else directory.name,
                         os.O_DIRECTORY | os.O_NOFOLLOW, dir_fd=parent)
            held.callback(os.close, fd)
            paths[directory] = fd
            require(review.controller.mount_id(fd) == mount
                    and os.path.samestat(os.fstat(fd), directory.stat())
                    and os.access(directory, os.W_OK | os.X_OK, effective_ids=True))
            return fd

        def check(pending=0):
            """Revalidate reserve, mount, paths and result pin without creating anything."""
            guard(pending)
            for directory, fd in paths.items():
                require(directory.resolve(strict=True) == directory
                        and review.recipe._ancestor_modes_private(directory)
                        and os.path.samestat(os.fstat(fd), directory.stat())
                        and review.controller.mount_id(fd) == mount)
                if directory in (scratch, capture):
                    review.witness.private(fd)
            completed(paths[output], pin, profile)

        hold(output)
        result = completed(paths[output], pin, profile)
        review.validate_inputs(paths[output], output, result, profile)
        bases = (hold(TEMP), hold(review.EVIDENCE))
        for base in bases:
            try:
                os.stat(name, dir_fd=base, follow_symlinks=False)
            except FileNotFoundError:
                continue
            raise FileExistsError("readback tag already present")

        # Allow a block each for two directories, two parent directory growths
        # and both small streams. Recheck actual capacity after allocations.
        block = os.fstatvfs(volume).f_frsize
        for count, (base, directory) in enumerate(zip(bases, (scratch, capture))):
            check((6 - 2 * count) * block)
            os.mkdir(name, 0o700, dir_fd=base)
            os.fsync(base)
            child = hold(directory, base)
            review.witness.private(child)
            require(not os.listdir(child))
        folder = paths[capture]
        streams = {}
        for key in ("stdout", "stderr"):
            check(2 * block)
            fd = os.open(key, os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW | os.O_RDWR,
                         0o600, dir_fd=folder)
            held.callback(os.close, fd)
            streams[key] = fd
            info = os.fstat(fd)
            require(stat.S_IMODE(info.st_mode) == 0o600 and info.st_uid == os.getuid()
                    and info.st_nlink == 1 and info.st_size == 0)
        os.fsync(folder)
        env = child_environment(scratch, profile)
        check(2 * block)
        require(not os.listdir(paths[scratch]) and set(os.listdir(folder)) == set(streams))
        for key, fd in streams.items():
            require(os.path.samestat(os.fstat(fd), os.stat(key, dir_fd=folder, follow_symlinks=False))
                    and os.fstat(fd).st_size == 0)
        try:
            result = subprocess.run(
                [sys.executable, "-IB", str(READER), "--profile", profile, path, pin],
                cwd=scratch, env=env,
                stdin=subprocess.DEVNULL, stdout=streams["stdout"], stderr=streams["stderr"],
                shell=False, close_fds=True, check=False)
        finally:
            for fd in streams.values():
                os.fsync(fd)
            for fd in (folder, paths[scratch], *bases):
                os.fsync(fd)
        data = {}
        for key, fd in streams.items():
            raw, info = review.read_file(folder, key)
            require(os.path.samestat(info, os.fstat(fd)) and stat.S_IMODE(info.st_mode) == 0o600)
            data[key] = raw
        require(set(os.listdir(folder)) == set(streams))
        check()
        return summary(result.returncode, data["stdout"], data["stderr"], pin, profile)


def main(args):
    """Report success by exit status only. Keep partial captures for reconciliation."""
    try:
        profile, rest = review.arguments(args)
        path, pin, tag = rest
        launch(path, pin, tag, profile=profile)
    except Exception:
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
