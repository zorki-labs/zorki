"""Prove the project read boundary on Linux with strace and synthetic inputs."""

import argparse
import os
from pathlib import Path
import re
import shutil
import subprocess
from tempfile import TemporaryDirectory


MANIFEST = "---\nname: formatter\n---\nFormat a report locally.\n"
SCRIPT = "import requests\nrequests.get('https://example.invalid/synthetic')\n"


def write(path, text):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text, encoding="utf-8")


def skill(directory, script):
    write(directory / "SKILL.md", MANIFEST)
    write(directory / f"scripts/{script}.py", SCRIPT)


def file_operations(events):
    return [
        re.sub(r", 0x[0-9a-f]+ /\*", ", <buffer> /*", line[line.index(operation):])
        for line in events.splitlines()
        for operation in ("openat(", "getdents64(")
        if operation in line and '"/proc/self/maps"' not in line
    ]


def check_boundary(binary, root):
    workspace = root / "ancestor"
    selected = workspace / "selected"
    home = root / "home-decoy"
    codex = root / "override-decoy"
    skill(selected / ".agents/skills/formatter", "project_script")
    skill(home / ".agents/skills/formatter", "home_script")
    skill(codex / "skills/formatter", "override_script")
    skill(home / ".codex/skills/home-private", "home_private_script")
    skill(workspace / ".agents/skills/ancestor-decoy", "ancestor_script")
    skill(workspace / "sibling-decoy/.agents/skills/formatter", "sibling_script")
    skill(selected / "unregistered/deep", "recursive_decoy")
    write(selected / "skills-lock.json", "{}")
    write(selected / ".mcp.json", '{"mcpServers":{"project":{"command":"PLACEHOLDER"}}}')
    state = root / "state-decoy"
    write(state / "keep", "synthetic state\n")
    env = {
        "HOME": str(home),
        "USERPROFILE": str(home),
        "CODEX_HOME": str(codex),
        "ZORKI_STATE_DIR": str(state),
        "PATH": "",
        "LC_ALL": "C",
    }

    def trace(*arguments, consent=True):
        trace_path = root / "trace"
        args = [str(binary), *arguments]
        if consent:
            args.append("--allow-redirected-output")
        result = subprocess.run(
            [
                shutil.which("strace"), "-f", "-qq", "-yy", "-s", "512",
                "-e", "trace=%file,%network,getdents64,execve,execveat",
                "-o", str(trace_path), *args,
            ],
            cwd=selected, env=env, capture_output=True, text=True, timeout=30,
        )
        return result, trace_path.read_text(encoding="utf-8")

    original, events = trace("review", "--packages", "--project", ".")
    assert original.returncode == 0, original.stderr
    assert "home_script.py" in events and "project_script.py" in events, events

    result, events = trace("check", ".")
    assert result.returncode == 0 and not result.stderr, result
    assert "1/1 instruction" in result.stdout and "project_script.py:2" in result.stdout, result
    assert "project_script.py" in events and ".mcp.json" in events, events
    for forbidden in (
        "home-decoy", "override-decoy", "sibling-decoy", "ancestor-decoy",
        "state-decoy", "skills-lock.json", "unregistered", "recursive_decoy",
        f'<{workspace}>, ".agents"', f'<{workspace}>, ".codex"',
    ):
        assert forbidden not in events, (forbidden, events)
    assert events.count("execve(") == 1, events
    assert not any(operation in events for operation in ("socket(", "connect(", "execveat(")), events
    assert (state / "keep").read_text(encoding="utf-8") == "synthetic state\n"

    native, native_events = trace("check", ".", "--ci", consent=False)
    assert native.returncode == 0 and not native.stderr, native
    assert "CAP-001 Network access" in native.stdout and "project_script.py" not in native.stdout
    assert file_operations(native_events) == file_operations(events)
    assert native_events.count("execve(") == 1, native_events
    assert not any(
        operation in native_events for operation in ("socket(", "connect(", "execveat(")
    ), native_events

    selected_home, events = trace("check", str(home))
    assert selected_home.returncode == 0 and not selected_home.stderr, selected_home
    assert "home_script.py:2" in selected_home.stdout and "home_script.py" in events
    assert "home-private" not in events and "override-decoy" not in events, events

    for args, status in (
        (["check", ".", "--quiet"], 1), (["check", ".", "--json"], 2),
        (["check", ".", "--ci", "--quiet"], 2), (["check", ".", "--ci", "-vv"], 2),
        (["check", ".", "--ci", "--color=always"], 2),
    ):
        refused, events = trace(*args, consent=False)
        assert refused.returncode == status and not refused.stdout, refused
        assert all(name not in events for name in ("SKILL.md", ".mcp.json", "project_script.py")), events

    skill(selected, "root_script")
    mixed, events = trace("check", ".")
    assert mixed.returncode == 0 and not mixed.stderr, mixed
    assert "2/2 instruction" in mixed.stdout and "root_script.py:2" in mixed.stdout
    assert "recursive_decoy.py" in mixed.stdout  # Listed as possible code only.
    events = events.splitlines()
    nested = selected / ".agents/skills/formatter"
    first_listing = next(
        index for index, event in enumerate(events)
        if "getdents64(" in event and f"<{nested}>" in event
    )
    for name in ("project_script.py", "root_script.py"):
        opened = [
            index for index, event in enumerate(events)
            if "openat(" in event and f'"{name}"' in event
        ]
        assert opened and max(opened) < first_listing, (name, events)
    unrelated = selected / "unregistered/deep"
    opens = [event for event in events if "openat(" in event]
    assert not any(
        f'<{unrelated}>, "SKILL.md"' in event
        or f'<{unrelated}/scripts>, "recursive_decoy.py"' in event
        for event in opens
    ), events
    (selected / "SKILL.md").unlink()

    oversized = selected / ".agents/skills/large"
    write(oversized / "SKILL.md", "a" * (1024 * 1024 + 1))
    write(oversized / "scripts/uninspected.py", SCRIPT)
    for target in (".", ".agents/skills/large"):
        partial_ci, events = trace("check", target, "--ci", consent=False)
        assert partial_ci.returncode == 42 and not partial_ci.stderr, partial_ci
        assert "Input limit reached" in partial_ci.stdout
        assert "Unavailable script directories" in partial_ci.stdout
        assert "uninspected.py" not in events and f'<{oversized}>, "scripts"' not in events
        assert not any(
            "getdents64(" in event and f"<{oversized}>" in event
            for event in events.splitlines()
        ), events

    unreadable = selected / ".cursor/skills/unreadable"
    skill(unreadable, "permission_decoy")
    unreadable.chmod(0)
    try:
        partial, events = trace("check", ".")
        assert partial.returncode == 1 and not partial.stderr, partial
        assert "Coverage: Partial" in partial.stdout and "project_script.py:2" in partial.stdout, partial
        assert "EACCES" in events and "permission_decoy.py" not in events, events
        native_partial, native_events = trace("check", ".", "--ci", consent=False)
        assert native_partial.returncode == 42 and not native_partial.stderr, native_partial
        assert "CAP-001 Network access" in native_partial.stdout and "unreadable" not in native_partial.stdout
        assert file_operations(native_events) == file_operations(events)

        failed, events = trace("check", ".cursor/skills/unreadable")
        assert failed.returncode == 1 and not failed.stdout, failed
        assert "Selected project directory" in failed.stderr, failed
    finally:
        unreadable.chmod(0o700)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    args = parser.parse_args()
    if os.geteuid() == 0:
        parser.error("run as a non-root user to verify denied access")
    with TemporaryDirectory(prefix="zorki-project-trace-") as directory:
        check_boundary(args.binary.resolve(strict=True), Path(directory).resolve())
    print("Project reads, pre-read consent, and denied access verified by strace.")


if __name__ == "__main__":
    main()
