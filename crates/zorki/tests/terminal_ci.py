"""Exercise the CLI's output contract in isolated CI-like child processes."""

from contextlib import redirect_stdout
import errno
import io
import json
import os
from pathlib import Path
import selectors
import subprocess
import time

from adapter import Summary


def run_terminal(binary, args, cwd, env, *, stdout_tty=True, stderr_tty=True):
    import fcntl
    import pty
    import struct
    import termios
    import tty

    with selectors.DefaultSelector() as selector:
        pairs = [pty.openpty() if terminal else None for terminal in (stdout_tty, stderr_tty)]
        for pair in filter(None, pairs):
            master, slave = pair
            tty.setraw(slave)
            fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 24, 80, 0, 0))
        modes = [pair[1] if pair else subprocess.PIPE for pair in pairs]
        with subprocess.Popen(
            [binary, *args], env=env, cwd=cwd, stdin=subprocess.DEVNULL,
            stdout=modes[0], stderr=modes[1],
        ) as child:
            pipes = (child.stdout, child.stderr)
            for index, pair in enumerate(pairs):
                if pair:
                    os.close(pair[1])
                selector.register(pair[0] if pair else pipes[index].fileno(), selectors.EVENT_READ, index)
            streams = [bytearray(), bytearray()]
            deadline = time.monotonic() + 30
            try:
                while selector.get_map():
                    ready = selector.select(max(0, deadline - time.monotonic()))
                    if not ready:
                        raise TimeoutError("Terminal smoke test timed out.")
                    for key, _ in ready:
                        try:
                            chunk = os.read(key.fd, 8192)
                        except OSError as error:
                            if error.errno != errno.EIO or not pairs[key.data]:
                                raise
                            chunk = b""
                        if chunk:
                            streams[key.data].extend(chunk)
                        else:
                            selector.unregister(key.fd)
                status = child.wait(timeout=5)
            finally:
                for pair in filter(None, pairs):
                    os.close(pair[0])
                if child.poll() is None:
                    child.kill()
    return status, *map(bytes, streams)


def assert_plain(stdout, stderr):
    for stream in (stdout, stderr):
        assert not any(token in stream for token in (
            b"\x1b", b"\r", b"##[", b"Elapsed:",
            b"::warning::", b"section_start:", b"section_end:",
        )), stream


def project_counts(output):
    title, *rows = output.decode().splitlines()
    assert title == "Zorki · Project check", output
    return dict(row.strip().rsplit(maxsplit=1) for row in rows)


def check_streams(binary, root, env, validate_stdout, cases, make_package):
    base = dict(env, TERM="xterm-256color", ZORKI_STATE_DIR=str(root / "terminal-state"))
    base.pop("CI", None)
    sentinels = {}
    for key in ("GITHUB_OUTPUT", "GITHUB_ENV", "GITHUB_PATH", "GITHUB_STATE", "GITHUB_STEP_SUMMARY"):
        path = root / key
        path.write_bytes(b"synthetic sentinel\n")
        sentinels[key] = str(path)
    providers = {
        "GitLab CI/CD": dict(base, CI="true", GITLAB_CI="true",
                             CI_PIPELINE_SOURCE="merge_request_event"),
        "GitHub Actions": dict(base, CI="true", GITHUB_ACTIONS="true",
                               GITHUB_EVENT_NAME="pull_request", **sentinels),
        "CI only": dict(base, CI="synthetic"),
    }
    work = root / "work"

    def pipe(env, args):
        result = subprocess.run(
            [binary, *args], env=env, cwd=work, capture_output=True, timeout=30
        )
        return result.returncode, result.stdout, result.stderr

    def compare_ci(args):
        observed = [pipe(environment, args) for environment in providers.values()]
        assert observed[0] == observed[1] == observed[2], args
        assert_plain(*observed[0][1:])
        return observed[0]

    def native_ci(args):
        args = ["check", *args, "--ci"]
        result = compare_ci(args)
        assert result == pipe(dict(base, PATH=""), args)
        assert result == pipe(base, [*args, "--allow-redirected-output"])
        for marker in (b"PRIVATE_", b"SYNTHETIC_ANNOTATION", b"SYNTHETIC_TERMINAL", b"example.invalid"):
            assert marker not in result[1] + result[2], (marker, result)
        return result

    options = ["--allow-redirected-output", "--color", "always"]
    for package, status, coverage in cases:
        for mode in ([], ["--json"]):
            args = ["inspect", package, *mode, *options]
            code, out, err = compare_ci(args)
            assert code == status and out and not err, (package, code, err)
            if mode:
                expected = pipe(base, args)
                assert (code, out, err) == expected
                assert validate_stdout(out, code)["coverage"]["status"] == coverage
                assert out.endswith(b"\n") and out.count(b"\n") == 1
            else:
                assert f"Coverage: {coverage.capitalize()}".encode() in out

    full = cases[0][0]
    _, capability_report, _ = compare_ci(["inspect", full, *options])
    assert b"0 security findings" in capability_report and b"review[CAP-001]" in capability_report
    _, finding_report, _ = compare_ci(["inspect", cases[1][0], *options])
    assert finding_report.index(b"finding[SKL-002]") < finding_report.index(b"review[CAP-001]")
    _, ambiguous_report, _ = compare_ci(["inspect", cases[-1][0], *options])
    assert b"candidate[CAP-001]" in ambiguous_report and b"0 code capabilities" in ambiguous_report
    missing = root / "PRIVATE_missing"
    for args, status in (
        (["inspect", missing, "--json", *options], 1),
        (["inspect", missing, "--json", "--quiet", *options], 2),
        (["inspect", missing, "--json", "-vv", *options], 2),
        (["inspect", missing, "--quiet", "--color", "always"], 1),
        (["review", "-vvv", "--color", "always"], 2),
    ):
        code, out, err = compare_ci(args)
        assert code == status and not out and err and b"PRIVATE_" not in err, args

    for directory, status, coverage in cases:
        args = ["check", directory, *options]
        code, out, err = compare_ci(args)
        assert code == status and not err, (directory, code, err)
        assert f"Coverage: {coverage.capitalize()}".encode() in out
        native_status, native_output, native_error = native_ci([directory])
        report_status, report_output, report_error = compare_ci(
            ["inspect", directory, "--json", *options]
        )
        assert not native_error and not report_error
        document = validate_stdout(report_output, report_status)
        pilot = Summary(1)
        pilot.record(document)
        with redirect_stdout(io.StringIO()) as pilot_output:
            assert native_status == pilot.finish() == (42 if status == 1 else status)
        native_values = project_counts(native_output)
        pilot_values = dict(row.strip().rsplit(maxsplit=1)
                            for row in pilot_output.getvalue().splitlines()[1:])
        for label in ("Security findings", "Capability observations", "Ambiguous candidates",
                      "Coverage gaps", "Result"):
            assert native_values[label] == pilot_values[label], (directory, label)
        for label, key in (("Instruction files reviewed", "bodies_reviewed"),
                           ("Scripts inspected", "scripts_inspected")):
            assert int(native_values[label]) == document["summary"][key], (directory, label)
    for args, expected_status in (
        (["check"], 2),
        (["check", missing, "-v", "--quiet"], 2),
        (["check", missing, "--quiet"], 1),
        (["check", missing, *options], 1),
    ):
        code, out, err = compare_ci(args)
        assert code == expected_status and not out and err and b"PRIVATE_" not in err

    code, out, err = native_ci([missing])
    assert code == 1 and project_counts(out) == {"Result": "Failed"}
    assert err == b"zorki: selected project directory unavailable.\n"
    for conflicting in (["-v"], ["-vv"], ["--quiet"], ["--color", "always"], ["--json"]):
        code, out, err = native_ci([missing, *conflicting])
        assert code == 2 and not out and err, (conflicting, code, out, err)
    mcp_only = root / "mcp-only"
    mcp_only.mkdir()
    code, out, err = native_ci([mcp_only])
    assert code == 0 and not err and project_counts(out)["Result"] == "Empty"
    (mcp_only / ".mcp.json").write_text('{"mcpServers":{"PRIVATE_MALFORMED')
    code, out, err = native_ci([mcp_only])
    assert code == 42 and not err and project_counts(out)["Coverage gaps"] == "1"

    verbose = compare_ci(["inspect", full, "-v", *options])
    diagnostics = compare_ci(["inspect", full, "-vv", *options])
    assert verbose[:2] == diagnostics[:2] and not verbose[2]
    assert diagnostics[2].splitlines() == [
        "zorki: Review instructions · 1 item".encode(),
        "zorki: Inspect package files · 1 item".encode(),
    ]
    assert compare_ci(["demo", "--color", "always"])[0] == 0

    if os.name == "posix":
        import shutil

        package = work / ".agents/skills/formatter"
        shutil.copytree(full, package)
        saved = pipe(base, ["snapshot", "--packages", *options])
        assert saved[0] == 0 and not saved[2], saved
        (package / "scripts/unavailable.py").symlink_to("PRIVATE_unavailable")
        for command, expected_code in (("review", 0), ("changes", 1)):
            code, out, err = compare_ci([command, "--packages", *options])
            assert code == expected_code and b"Coverage: Partial" in out and not err
            assert b"PRIVATE_unavailable" not in out
        command_file = make_package(
            "command-markers", {"##[warning]SYNTHETIC_ANNOTATION.py": (full / "scripts/format.py").read_bytes(),
                                "lines\n\x1b[2K\x1b]SYNTHETIC_TERMINAL.py": b"pass\n"}
        )
        for mode in ([], ["--json"]):
            args = ["inspect", command_file, *mode, *options]
            code, out, err = compare_ci(args)
            assert code == 0 and not err
            if mode:
                expected = pipe(base, args)
                assert expected[0] == code and not expected[2]
                assert validate_stdout(out, code) == json.loads(expected[1])
            else:
                assert b"SYNTHETIC_ANNOTATION" in out

        manifest = command_file / "SKILL.md"
        manifest.write_bytes(manifest.read_bytes().replace(b"report-format", b"PRIVATE_SKILL")
                             + b"\nPRIVATE_BODY\n")
        (command_file / "scripts/PRIVATE_KEY.py").write_bytes(
            b"import os\nos.environ['PRIVATE_CREDENTIAL']\n"
        )
        (command_file / ".mcp.json").write_text(json.dumps({
            "mcpServers": {"##[warning]::warning::section_start:demo": {
                "type": "http",
                "url": "https://example.invalid/PRIVATE_URL_${SYNTHETIC_ENV}",
            }, "PRIVATE_DECLARATION": {
                "command": "PRIVATE_COMMAND", "args": ["PRIVATE_ARGUMENT"],
            }},
        }))
        code, out, err = compare_ci(["check", command_file, "-vv", *options])
        assert code == 0 and b"SYNTHETIC_ANNOTATION" in out and err
        assert b"PRIVATE_URL_" not in out + err and b"SYNTHETIC_ENV" not in out + err
        code, out, err = native_ci([command_file])
        assert code == 0 and not err and project_counts(out)["MCP declarations"] == "2"
        assert "SKILL.md" not in out.decode() and "scripts/" not in out.decode()
        for environment in (base, *providers.values()):
            args = ["check", command_file, "--ci"]
            for stdout_tty, stderr_tty in ((True, True), (True, False), (False, True)):
                assert run_terminal(
                    binary, args, work, environment, stdout_tty=stdout_tty, stderr_tty=stderr_tty,
                ) == (code, out, err)

        # A partial report would exit 42 if delivered. With no pipe reader
        # flushing stdout must produce a technical failure instead.
        read_end, write_end = os.pipe()
        os.close(read_end)
        with os.fdopen(write_end, "wb") as broken_stdout:
            failed = subprocess.run(
                [binary, "check", mcp_only, "--ci"], env=providers["GitHub Actions"], cwd=work,
                stdout=broken_stdout, stderr=subprocess.PIPE, timeout=30,
            )
        assert failed.returncode == 1
        assert failed.stderr == b"zorki: could not write project check summary.\n", failed

        hostile = root / "PRIVATE_\n\x1b##[warning]::warning::section_start:123:marker.toml"
        hostile.write_text("[mcp_servers.tool]\ncommand = 'placeholder'\n")
        code, out, err = compare_ci(["scan", hostile, "--color", "always"])
        assert code == 0 and out and not err
        hostile.write_text("invalid = 'PRIVATE_BODY")
        code, out, err = compare_ci(["scan", hostile, "--color", "always"])
        assert code == 1 and not out and b"PRIVATE_" not in err

        for name, environment in providers.items():
            for args, status in (
                (["inspect", full, "--color", "always"], 1),
                (["inspect", full, "--quiet", "--color", "always"], 1),
                (["inspect", full, "--json", "--quiet", "--color", "always"], 2),
                (["inspect", full, "-vv", *options], 0),
                (["inspect", full, "--json", *options], 0),
                (["check", full, "--quiet", "--color", "always"], 1),
                (["check", full, "-vv", *options], 0),
                (["check", command_file, "--no-progress", *options], 0),
                (["demo", "--color", "always"], 0),
            ):
                pty_result = run_terminal(binary, args, work, environment)
                assert pty_result == pipe(environment, args), (name, args, pty_result)
                assert pty_result[0] == status
                assert_plain(*pty_result[1:])
        for stdout_tty, stderr_tty in ((True, True), (True, False), (False, True)):
            status, out, err = run_terminal(
                binary, ["inspect", full, "--allow-redirected-output"], work, base,
                stdout_tty=stdout_tty, stderr_tty=stderr_tty,
            )
            assert status == 0 and not err and (b"\x1b[" in out) == stdout_tty
            assert (b"Elapsed:" in out) == stdout_tty
        status, out, err = run_terminal(binary, ["check", full, "--no-progress"], work, base)
        assert status == 0 and not err and b"\x1b[" in out and b"Elapsed:" in out
        status, out, err = run_terminal(
            binary, ["inspect", full, "--color", "always", "--json"], work, base
        )
        assert status == 0 and not err
        assert_plain(out, err)
        validate_stdout(out, status)

    for name in sentinels.values():
        assert Path(name).read_bytes() == b"synthetic sentinel\n"
    print("Local GitLab CI/CD, GitHub Actions, CI-only and terminal stream checks passed.")
    print("Native project summaries match the GitLab pilot on equivalent Skill selections.")
