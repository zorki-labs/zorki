"""Inspect selected packages and print a counts-only CI report."""

import argparse
from collections import Counter
from contextlib import contextmanager
from dataclasses import dataclass, field
import json
import os
from pathlib import Path
import re
import selectors
import signal
import subprocess
import sys
import time
import unicodedata


LIBRARY = Path(__file__).resolve().parent
sys.path.insert(0, str(LIBRARY))

MAX_PACKAGES = 32
MAX_PATH_BYTES = 4096
MAX_SELECTION_BYTES = 64 * 1024
# The largest report that fits the CLI entry and path limits. A CLI test checks it.
MAX_STDOUT = 24 * 1024 * 1024
MAX_STDERR = 16 * 1024
PACKAGE_SECONDS = 10
JOB_SECONDS = 120
CANCELLATION_POLL_SECONDS = 0.1
PARTIAL_EXIT = 42

CLI_ENVIRONMENT = {
    "CI": "true",
    "PATH": "/dev/null",
    "HOME": "/dev/null",
    "CODEX_HOME": "",
    "ZORKI_STATE_DIR": "/dev/null",
    "LC_ALL": "C",
}


class UsageError(Exception):
    """A fixed diagnostic for an invalid invocation."""


class InspectionFailure(Exception):
    """A fixed diagnostic for an unavailable result."""


class Arguments(argparse.ArgumentParser):
    def error(self, message):
        raise UsageError("Select packages with --skill PATH or --selection NAME.")


def selection(bundle, argv):
    parser = Arguments(prog="zorki-ci", description=__doc__, allow_abbrev=False)
    modes = parser.add_mutually_exclusive_group(required=True)
    modes.add_argument(
        "--skill", action="append", metavar="PATH",
        help="Skill directory relative to the checkout; use . for the checkout root",
    )
    modes.add_argument("--selection", metavar="NAME", help="Runner-installed JSON selection")
    args = parser.parse_args(argv)
    paths = args.skill
    if args.selection is not None:
        if not re.fullmatch(r"[a-zA-Z0-9][a-zA-Z0-9_-]{0,63}", args.selection):
            raise UsageError("Invalid trusted selection name.")
        try:
            with (bundle / "selections" / f"{args.selection}.json").open("rb") as file:
                raw = file.read(MAX_SELECTION_BYTES + 1)
            if len(raw) > MAX_SELECTION_BYTES:
                raise InspectionFailure("Trusted selection exceeds the size limit.")
            paths = json.loads(raw.decode("utf-8"))
        except (OSError, ValueError, RecursionError):
            raise InspectionFailure("Trusted selection unavailable or invalid.") from None
        if not isinstance(paths, list):
            raise InspectionFailure("Trusted selection must contain a list of Skill paths.")

    error = UsageError if args.selection is None else InspectionFailure
    unique = {}
    for path in paths:
        if not valid_path(path):
            raise error("Use unambiguous checkout-relative Skill paths.")
        unique[path] = None
        if len(unique) > MAX_PACKAGES:
            raise error(f"Selection exceeds the limit of {MAX_PACKAGES} packages.")
    return tuple(unique)


def valid_path(path):
    if path == ".":
        return True
    return (
        isinstance(path, str)
        and len(path) <= MAX_PATH_BYTES
        and all(part not in ("", ".", "..") for part in path.split("/"))
        and "\\" not in path
        and ":" not in path
        and all(unicodedata.category(char) not in ("Cc", "Cf", "Cs") for char in path)
        and len(path.encode("utf-8")) <= MAX_PATH_BYTES
    )


def remaining(deadline):
    seconds = deadline - time.monotonic()
    if seconds <= 0:
        raise TimeoutError
    return seconds


@contextmanager
def observe_cancellation():
    interrupted = False

    def request_interrupt(_signum, _frame):
        nonlocal interrupted
        interrupted = True

    def check_interrupt():
        if interrupted:
            raise KeyboardInterrupt

    # Keep cancellation cooperative while acquiring or releasing the child.
    previous = {sig: signal.getsignal(sig) for sig in (signal.SIGTERM, signal.SIGINT)}
    try:
        for sig in previous:
            signal.signal(sig, request_interrupt)
        yield check_interrupt
    finally:
        for sig, handler in previous.items():
            signal.signal(sig, handler)
        check_interrupt()


def read_process(process, deadline, check_interrupt):
    stdout, stderr = bytearray(), bytearray()
    with selectors.DefaultSelector() as streams:
        streams.register(process.stdout, selectors.EVENT_READ, (stdout, MAX_STDOUT))
        streams.register(process.stderr, selectors.EVENT_READ, (stderr, MAX_STDERR))
        while streams.get_map():
            check_interrupt()
            ready = streams.select(min(CANCELLATION_POLL_SECONDS, remaining(deadline)))
            for key, _ in ready:
                buffer, limit = key.data
                chunk = os.read(key.fd, min(65536, limit - len(buffer) + 1))
                if not chunk:
                    streams.unregister(key.fileobj)
                elif len(buffer) + len(chunk) > limit:
                    raise InspectionFailure("Inspection output limit exceeded")
                else:
                    buffer.extend(chunk)
    while True:
        check_interrupt()
        try:
            status = process.wait(timeout=min(CANCELLATION_POLL_SECONDS, remaining(deadline)))
        except subprocess.TimeoutExpired:
            continue
        return stdout, stderr, status


def inspect(binary, package, deadline):
    path = "." if package == "." else f"./{package}"
    args = [binary, "inspect", path, "--json", "--allow-redirected-output"]
    with observe_cancellation() as check_interrupt:
        try:
            check_interrupt()
            process = subprocess.Popen(
                args, env=CLI_ENVIRONMENT, stdin=subprocess.DEVNULL,
                stdout=subprocess.PIPE, stderr=subprocess.PIPE, start_new_session=True,
            )
        except OSError:
            raise InspectionFailure("Zorki CLI could not start") from None

        with process:
            try:
                stdout, stderr, exit_status = read_process(process, deadline, check_interrupt)
            except BaseException:
                # A child or a descendant can still hold the pipes on timeout.
                try:
                    os.killpg(process.pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass
                process.wait()
                raise

    if exit_status == 1 and not stdout:
        raise InspectionFailure("Inspection unavailable")
    if exit_status not in (0, 1) or stderr:
        raise InspectionFailure("Unexpected Zorki process result")
    return stdout, exit_status


def expire(_signum, _frame):
    raise TimeoutError


def interrupt(_signum, _frame):
    raise KeyboardInterrupt


def validate(raw, status, validator, deadline):
    from inspect_v1 import validate_stdout
    from jsonschema import ValidationError

    previous = signal.signal(signal.SIGALRM, expire)
    try:
        signal.setitimer(signal.ITIMER_REAL, remaining(deadline))
        return validate_stdout(raw, status, validator=validator)
    except (ValueError, ValidationError, RecursionError, OverflowError):
        raise InspectionFailure("Invalid inspection report") from None
    finally:
        signal.setitimer(signal.ITIMER_REAL, 0)
        signal.signal(signal.SIGALRM, previous)


@dataclass
class Summary:
    selected: int
    complete: int = 0
    limited: int = 0
    partial: int = 0
    findings: int = 0
    capabilities: int = 0
    ambiguous: int = 0
    gaps: int = 0
    failures: Counter[str] = field(default_factory=Counter)

    def record(self, report):
        status = report["coverage"]["status"]
        self.complete += status == "complete"
        self.limited += status == "limited"
        self.partial += status == "partial"
        self.findings += report["summary"]["findings"]
        self.capabilities += report["summary"]["observed_capabilities"]
        self.ambiguous += sum(
            item["code"]["state"] == "ambiguous" for item in report["capabilities"]
        )
        self.gaps += len(report["coverage"]["gaps"])

    def finish(self):
        failed = sum(self.failures.values())
        if failed:
            result, status = "Failed", 1
        elif self.partial:
            result, status = "Partial", PARTIAL_EXIT
        elif self.limited:
            result, status = "Limited", 0
        else:
            result, status = "Complete", 0
        print("ZORKI | Skill inspection")
        for label, value in [
            ("Selected packages", self.selected),
            ("Complete", self.complete),
            ("Limited", self.limited),
            ("Partial", self.partial),
            ("Failed", failed),
            ("Security findings", self.findings),
            ("Capability observations", self.capabilities),
            ("Ambiguous candidates", self.ambiguous),
            ("Coverage gaps", self.gaps),
            ("Result", result),
        ]:
            print(f"  {label:<25}{value}")
        for reason, count in sorted(self.failures.items()):
            print(f"  {reason} ({count})")
        return status


def run(bundle, paths, validator):
    summary = Summary(len(paths))
    overall_deadline = time.monotonic() + JOB_SECONDS
    for index, package in enumerate(paths):
        now = time.monotonic()
        if now >= overall_deadline:
            summary.failures["Inspection time budget exhausted"] += len(paths) - index
            break
        deadline = min(now + PACKAGE_SECONDS, overall_deadline)
        try:
            raw, status = inspect(bundle / "bin/zorki", package, deadline)
            summary.record(validate(raw, status, validator, deadline))
        except (TimeoutError, subprocess.TimeoutExpired):
            summary.failures["Inspection timed out"] += 1
        except InspectionFailure as failure:
            summary.failures[str(failure)] += 1
        except OSError:
            summary.failures["Could not collect inspection output"] += 1
    return summary.finish()


def main(argv=None):
    bundle = LIBRARY.parent
    try:
        paths = selection(bundle, argv)
    except UsageError as error:
        print(error, file=sys.stderr)
        return 2
    except InspectionFailure as error:
        print(error, file=sys.stderr)
        return 1
    if not paths:
        print("ZORKI | Skill inspection\n  No packages selected")
        return 0

    from inspect_v1 import load_validator

    return run(bundle, paths, load_validator(LIBRARY / "inspect-v1.schema.json"))


if __name__ == "__main__":
    signal.signal(signal.SIGTERM, interrupt)
    try:
        sys.exit(main())
    except KeyboardInterrupt:
        sys.exit("Zorki CI inspection interrupted.")
    except Exception:
        # Diagnostics from untrusted input or the runtime can contain sensitive data.
        sys.exit("Zorki CI could not complete the inspection.")
