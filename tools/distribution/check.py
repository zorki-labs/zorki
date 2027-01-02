#!/usr/bin/env python3
"""Verify a pilot archive and exercise its CLI in a clean temporary directory."""

import argparse
import json
from pathlib import Path
import subprocess
import sys
import tempfile

sys.dont_write_bytecode = True
from archive import PROJECT_LICENSE, RUST_COPYRIGHT, THIRD_PARTY_LICENSES, verify


CONSENT = "--allow-redirected-output"
SAMPLE = "./example/report-format"


def require(condition, reason):
    if not condition:
        raise ValueError(reason)


def tree_stamp(root):
    entries = {}
    for path in root.rglob("*"):
        info = path.lstat()
        entries[path.relative_to(root)] = (info.st_mode, info.st_size, info.st_mtime_ns)
    return entries


def inspect_example(run, version):
    require("Usage: zorki" in run("--help").decode(), "Unexpected CLI help.")
    require(run("--version") == f"zorki {version}\n".encode(), "Unexpected CLI version.")
    mcp = run("demo", "mcp")
    require(b"Changes (1)" in mcp and b'"issues.update" | added to the allow list' in mcp,
            "Unexpected embedded MCP demo.")
    require(b"CAP-001" in run("explain", "CAP-001"), "Capability help is unavailable.")

    demo = run("demo")
    headings = ("Zorki · Built-in Skill demo\n".encode(), b"ZORKI | Built-in Skill demo\n")
    require(demo.startswith(headings), "Unexpected embedded Skill demo.")
    plain = run("inspect", SAMPLE, CONSENT)
    for marker in (
        b"report-format", b"0 security findings", b"CAP-001", b"scripts/format.py:2",
        b"No matching direct instruction detected", b"Coverage: Complete",
    ):
        require(marker in demo, f"Missing built-in Skill demo evidence: {marker!r}.")
        require(marker in plain, f"Missing plain report evidence: {marker!r}.")

    raw = run("inspect", SAMPLE, "--json", CONSENT)
    report = json.loads(raw)
    require(
        report["schema_version"] == 1 and not report["findings"]
        and report["coverage"] == {
            "status": "complete", "body": "reviewed", "code": "complete", "gaps": [],
        }
        and report["capabilities"] == [{
            "id": "CAP-001", "text": {"state": "absent"},
            "code": {"state": "observed", "locations": [
                {"path": "scripts/format.py", "first_line": 2, "additional_lines": 0},
            ]},
        }],
        "Unexpected JSON v1 evidence.",
    )
    return plain, raw


def check_installation(package, root, env, run, version):
    prefix = root / "Home" / ".local/opt"
    slot = prefix / package.name
    notices = (PROJECT_LICENSE, THIRD_PARTY_LICENSES, RUST_COPYRIGHT)
    script = (
        'mkdir -p "$1" && mkdir "$2" && install -m 0644 "$4" "$5" "$6" "$2"'
        ' && install -m 0755 "$3" "$2/zorki"'
    )

    def install(destination, status):
        result = subprocess.run(
            [
                "/bin/sh", "-c", script, "install-pilot", prefix, destination,
                package / "zorki", *(package / name for name in notices),
            ],
            env={"PATH": "/usr/bin:/bin", "LC_ALL": "C"},
            cwd=root, capture_output=True, timeout=10,
        )
        require((result.returncode == 0) == status, "Unexpected installation status.")

    install(slot, True)
    executable = slot / "zorki"
    before = executable.read_bytes(), executable.stat().st_mtime_ns
    install(slot, False)
    require(
        (executable.read_bytes(), executable.stat().st_mtime_ns) == before,
        "Reinstallation clobbered an existing executable.",
    )
    # A new slot leaves the prior installation available for rollback.
    newer = slot.with_name(slot.name + "-next")
    install(newer, True)
    for binary in (executable, newer / "zorki"):
        require(run("--version", binary=binary) == f"zorki {version}\n".encode(),
                "The installed executable has the wrong version.")
        for name in notices:
            require(
                (binary.parent / name).read_bytes() == (package / name).read_bytes(),
                "The installed license material differs from the archive.",
            )

    run("snapshot", "--packages", "--user-only", CONSENT, binary=executable)
    state = Path(env["ZORKI_STATE_DIR"])
    baseline = list(state.glob("*.json"))
    require(len(baseline) == 1, "The synthetic baseline was not saved.")
    saved = baseline[0].read_bytes(), baseline[0].stat().st_mtime_ns
    for destination in (slot, newer):
        for name in ("zorki", *notices):
            (destination / name).unlink()
        destination.rmdir()
    require(
        (baseline[0].read_bytes(), baseline[0].stat().st_mtime_ns) == saved,
        "Removing the executable changed the baseline.",
    )


def check(archive, reports):
    with tempfile.TemporaryDirectory(prefix="Zorki pilot ") as temporary:
        root = Path(temporary).resolve()
        unpacked = root / "Unpacked archive"
        version, name = verify(archive, unpacked)
        package = unpacked / name
        home, tmp = root / "Home", root / "Temporary files"
        home.mkdir()
        tmp.mkdir()
        env = {
            "HOME": str(home), "PATH": "", "LC_ALL": "C", "TMPDIR": str(tmp),
            "ZORKI_STATE_DIR": str(root / "Baseline state"),
        }
        private_path = str(root).encode()

        def run(*args, binary=package / "zorki", status=0):
            output = subprocess.run(
                [binary, *args], env=env, cwd=package, capture_output=True, timeout=10,
            )
            require(output.returncode == status, f"Unexpected exit status for {args[0]}.")
            return output

        def success(*args, **kwargs):
            output = run(*args, **kwargs)
            require(not output.stderr, f"Unexpected stderr for {args[0]}.")
            require(private_path not in output.stdout, f"Private path in {args[0]} output.")
            return output.stdout

        example = package / "example"
        directories = [example]
        for path in example.rglob("*"):
            if path.is_dir():
                directories.append(path)
            else:
                path.chmod(0o444)
        for directory in directories:
            directory.chmod(0o555)

        try:
            before = tree_stamp(root)
            refused = run("inspect", SAMPLE, status=1)
            require(
                not refused.stdout and CONSENT.encode() in refused.stderr
                and private_path not in refused.stderr,
                "Redirected inspection did not stop at the consent gate.",
            )
            env["CI"] = "true"
            plain, raw = inspect_example(success, version)
            require(tree_stamp(root) == before, "Read-only commands changed the temporary tree.")
            check_installation(package, root, env, success, version)
        finally:
            for directory in directories:
                directory.chmod(0o755)
    if reports:
        reports.mkdir(parents=True, exist_ok=True)
        (reports / "inspect.txt").write_bytes(plain)
        (reports / "inspect.json").write_bytes(raw)
    print(plain.decode(), end="")
    print(f"Verified {name}: exit status, read-only operation and installation checks passed.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    parser.add_argument("--reports-to", type=Path, help="Save the two synthetic inspection reports.")
    options = parser.parse_args()
    try:
        check(options.archive, options.reports_to)
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        parser.exit(1, f"zorki pilot check: {error}\n")
