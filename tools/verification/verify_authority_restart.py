#!/usr/bin/env python3
"""Verify the restarted local Swarm authority without changing service state."""

import argparse
import http.client
import math
import re
import subprocess
import sys
import time


def wait_for_login(port, timeout):
    """Wait for HTTP 200 on the loopback login page within the supplied budget.

    Connection failures and HTTP 503 can occur during startup. Any other HTTP
    status fails immediately, and redirects are never followed.
    """
    deadline = time.monotonic() + timeout
    last_failure = None
    while (remaining := deadline - time.monotonic()) > 0:
        connection = http.client.HTTPConnection("127.0.0.1", port, timeout=remaining)
        try:
            connection.request("GET", "/login")
            status = connection.getresponse().status
            if status == 200:
                return
            if status != 503:
                raise RuntimeError(f"authority login returned HTTP {status}")
            last_failure = RuntimeError("HTTP 503")
        except OSError as error:
            last_failure = error
        finally:
            connection.close()
        # Polling cadence limits local requests during startup. The operator
        # supplies the overall startup budget.
        time.sleep(max(0, min(0.2, deadline - time.monotonic())))
    raise RuntimeError(f"authority login did not become ready: {last_failure}")


def main_pid():
    """Return systemd's current authority MainPID, or propagate a query failure."""
    return int(subprocess.check_output(
        ["systemctl", "show", "swarm-authority.service", "--property=MainPID", "--value"],
        text=True,
    ).strip())


def verify_restart(previous_pid, expected_sha, port, timeout):
    """Return the new stable PID after HTTP readiness and executable verification.

    The caller must have restarted the unit and cached sudo authentication for
    reading /proc/PID/exe. HTTP, PID, and digest failures stop verification.
    """
    wait_for_login(port, timeout)
    pid = main_pid()
    if pid <= 0 or pid == previous_pid:
        raise RuntimeError(f"authority MainPID {pid} did not change from {previous_pid}")
    output = subprocess.check_output(
        ["sudo", "-n", "--", "/usr/bin/sha256sum", f"/proc/{pid}/exe"], text=True,
    )
    if main_pid() != pid:
        raise RuntimeError(f"authority MainPID changed while verifying PID {pid}")
    actual_sha = output.split(maxsplit=1)[0] if output.strip() else ""
    if actual_sha != expected_sha:
        raise RuntimeError(f"authority PID {pid} executable SHA-256 {actual_sha!r}, expected {expected_sha}")
    return pid


def main():
    """Validate operator inputs, report verified identity or exit with a diagnostic."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--previous-pid", required=True, type=int)
    parser.add_argument("--expected-sha256", required=True)
    parser.add_argument("--port", required=True, type=int, help="bound IPv4 loopback port")
    parser.add_argument("--startup-seconds", required=True, type=float,
                        help="maximum wait for the local login page")
    args = parser.parse_args()
    if args.previous_pid <= 0 or not 1 <= args.port <= 65535:
        parser.error("provide a positive previous PID and a port from 1 to 65535")
    if not re.fullmatch(r"[0-9a-f]{64}", args.expected_sha256):
        parser.error("expected SHA-256 must contain 64 lowercase hexadecimal digits")
    if not math.isfinite(args.startup_seconds) or args.startup_seconds <= 0:
        parser.error("startup seconds must be positive and finite")
    try:
        pid = verify_restart(args.previous_pid, args.expected_sha256, args.port, args.startup_seconds)
    except (OSError, ValueError, RuntimeError, http.client.HTTPException, subprocess.CalledProcessError) as error:
        print(f"Authority restart verification failed: {error}", file=sys.stderr)
        return 1
    print(f"Authority PID {pid} ready; executable SHA-256 {args.expected_sha256}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
