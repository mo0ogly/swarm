"""Submit one authorized command as a transient user service on a pinned volume."""
import argparse
import contextlib
import json
import os
from pathlib import Path
import subprocess
import sys
import uuid


@contextlib.contextmanager
def volume(args):
    """Hold the mount open while checking placement, permissions and reserves."""
    with contextlib.ExitStack() as stack:
        mount = args.mount.resolve(strict=True)
        fd = os.open(mount, os.O_RDONLY | os.O_DIRECTORY)
        stack.callback(os.close, fd)
        held = Path(f"/proc/self/fd/{fd}")
        raw = subprocess.check_output(
            ["/usr/bin/findmnt", "--noheadings", "--mountpoint", str(mount),
             "--output", "FSTYPE,UUID,OPTIONS"], text=True
        ).split()
        if len(raw) != 3 or raw[:2] != ["ext4", args.uuid] or "rw" not in raw[2].split(","):
            raise ValueError("the designated writable ext4 volume is unavailable")
        evidence = args.evidence.resolve(strict=True)
        relative = evidence.relative_to(mount)
        if not relative.parts:
            raise ValueError("use a dedicated evidence directory")
        destination = held / relative
        stat = destination.stat()
        if stat.st_dev != os.fstat(fd).st_dev or not destination.is_dir():
            raise ValueError("evidence directory is outside the designated volume")
        if stat.st_uid != os.getuid() or stat.st_mode & 0o077:
            raise ValueError("evidence directory must be private and owned by the operator")
        for path in (Path("/"), held):
            disk = os.statvfs(path)
            if disk.f_bavail * disk.f_frsize < args.reserve_bytes:
                raise ValueError("the configured space reserve is unavailable")
        if mount.stat().st_dev != stat.st_dev:
            raise ValueError("the mounted volume changed during admission")
        yield fd, destination


def work(args, command):
    """Execute the authorized command once, preserving its exit status and logs."""
    with volume(args) as (fd, out):
        with (out / "worker-started.json").open("x") as start:
            json.dump({"pid": os.getpid()}, start)
            start.flush()
            os.fsync(start.fileno())
        environment = dict(os.environ, TMPDIR=str(out.resolve(strict=True)))
        with (out / "worker.stdout").open("xb") as stdout, (out / "worker.stderr").open("xb") as stderr:
            result = subprocess.run(
                command, cwd=out, env=environment, pass_fds=(fd,),
                stdin=subprocess.DEVNULL, stdout=stdout, stderr=stderr
            )
            for stream in (stdout, stderr):
                os.fsync(stream.fileno())
        with (out / "worker-result.json").open("x") as receipt:
            json.dump({"returncode": result.returncode}, receipt)
            receipt.flush()
            os.fsync(receipt.fileno())
        directory_fd = os.open(out, os.O_RDONLY | os.O_DIRECTORY)
        try:
            os.fsync(directory_fd)
        finally:
            os.close(directory_fd)
    return result.returncode if result.returncode >= 0 else 128 - result.returncode


def main():
    """Submit or run the private worker, with arguments passed without a shell."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=("submit", "worker"))
    parser.add_argument("--mount", type=Path, required=True)
    parser.add_argument("--uuid", required=True, type=uuid.UUID)
    parser.add_argument("--evidence", type=Path, required=True)
    parser.add_argument("--reserve-bytes", type=int, required=True)
    args, remainder = parser.parse_known_args()
    args.uuid = str(args.uuid)
    if args.reserve_bytes < 0 or len(remainder) < 2 or remainder[0] != "--":
        parser.error("supply a nonnegative reserve and -- followed by an absolute command")
    command = remainder[1:]
    if not Path(command[0]).is_absolute():
        parser.error("command must be absolute")
    os.umask(0o077)
    try:
        if args.mode == "worker":
            return work(args, command)
        with volume(args) as (_, directory):
            if (directory / "worker-started.json").exists():
                raise ValueError("evidence directory already contains a started attempt")
            unit = "reprise-mandat-" + uuid.uuid4().hex
            worker = [sys.executable, "-I", "-B", str(Path(__file__).resolve()), "worker",
                      "--mount", str(args.mount.resolve()), "--uuid", args.uuid,
                      "--evidence", str(directory.resolve()), "--reserve-bytes",
                      str(args.reserve_bytes), "--", *command]
            subprocess.run(
                ["/usr/bin/systemd-run", "--user", "--collect", "--unit", unit,
                 "--property=Type=exec", "--property=UMask=0077", *worker],
                check=True
            )
            print(json.dumps({"unit": unit + ".service", "evidence": str(directory.resolve())}))
            return 0
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        print(f"reprise-mandat: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
