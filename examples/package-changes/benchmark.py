#!/usr/bin/env python3
"""Measure release CLI comparisons using isolated synthetic Skills on macOS."""

import argparse
import json
import os
from pathlib import Path
import re
import statistics
import subprocess
import tempfile
import time


FIXTURES = Path(__file__).resolve().parents[2] / "crates/zorki/tests/fixtures/packages"
MANIFEST = (FIXTURES / "report-format.md").read_bytes()
NEUTRAL = (FIXTURES / "neutral.txt").read_bytes()
NETWORK = (FIXTURES / "network.txt").read_bytes()
RSS = re.compile(rb"^\s*(\d+)\s+maximum resident set size\s*$", re.MULTILINE)


def build_workload(root, skills, scripts):
    root.mkdir()
    for folder in ("home", "codex", "work"):
        (root / folder).mkdir()
    for index in range(skills):
        name = f"formatter-{index:02}"
        package = root / "work/.agents/skills" / name
        (package / "scripts").mkdir(parents=True)
        (package / "SKILL.md").write_bytes(MANIFEST.replace(b"report-format", name.encode()))
        for script in range(scripts):
            (package / f"scripts/format-{script:02}.py").write_bytes(NEUTRAL)
    return root / "work/.agents/skills/formatter-00/scripts/format-00.py"


def measure(binary, mode, root, state, operation, *, capture=False, status=0):
    env = {
        "HOME": str(root / "home"),
        "CODEX_HOME": str(root / "codex"),
        "ZORKI_STATE_DIR": str(state),
        "LC_ALL": "C",
    }
    results = subprocess.PIPE if capture else subprocess.DEVNULL
    command = ["/usr/bin/time", "-l", binary, operation, "--allow-redirected-output"]
    if mode == "packages":
        command.append("--packages")
    start = time.perf_counter_ns()
    observed = subprocess.run(command, env=env, cwd=root / "work",
                              stdout=results, stderr=subprocess.PIPE)
    milliseconds = (time.perf_counter_ns() - start) / 1e6
    if observed.returncode != status:
        raise subprocess.CalledProcessError(observed.returncode, command, observed.stdout,
                                           observed.stderr)
    peak = RSS.search(observed.stderr)
    if peak is None:
        raise ValueError("The timer did not report peak RSS.")
    return milliseconds, int(peak.group(1)), observed.stdout


def compare_workload(root, skills, scripts, before, after, runs, warmup):
    changed_script = build_workload(root, skills, scripts)
    variants = [
        ("before/default", before, "environment", root / "before-state"),
        ("after/default", after, "environment", root / "after-state"),
        ("after/packages", after, "packages", root / "package-state"),
    ]
    for _, _, _, state in variants:
        state.mkdir(mode=0o700)
    # Read a real schema 1 baseline emitted by the base binary with the new binary.
    _, old, profile, state = variants[0]
    measure(old, profile, root, state, "snapshot")
    (old_file,) = state.glob("*.json")
    old_bytes = old_file.read_bytes()
    _, _, output = measure(after, profile, root, state, "changes", capture=True)
    assert b"No changes in the supported evidence." in output
    assert old_file.read_bytes() == old_bytes

    for workload, operation in [
        ("snapshot", "snapshot"), ("unchanged", "changes"), ("one script changed", "changes")
    ]:
        samples = {label: [] for label, *_ in variants}
        if workload == "one script changed":
            changed_script.write_bytes(NETWORK)
        for index in range(runs + warmup):
            # Rotate and reverse order so each variant runs early and late.
            order = variants if index % 2 == 0 else variants[::-1]
            offset = (index // 2) % len(order)
            for label, binary, mode, state in order[offset:] + order[:offset]:
                if operation == "snapshot":
                    for file in state.glob("*.json"):
                        file.unlink()
                elapsed, rss, _ = measure(binary, mode, root, state, operation)
                if index >= warmup:
                    samples[label].append((elapsed, rss))
        for label, _, _, state in variants:
            elapsed, rss = zip(*samples[label])
            (file,) = state.glob("*.json")
            print(f"| {skills} × {scripts} | {workload} | {label} | "
                  f"{statistics.median(elapsed):.2f} | {max(rss) / 2**20:.2f} | {file.stat().st_size} |")


def compare_scope_coverage(root, before, after, runs, warmup):
    changed_script = build_workload(root, 64, 8)
    extra_source = root / "work/.cursor/skills"
    extra_source.mkdir(parents=True)
    state = root / "state"
    state.mkdir(mode=0o700)
    profiles = {}
    for mode, schema in [("environment", 1), ("packages", 2)]:
        previous = set(state.glob("*.json"))
        measure(before, mode, root, state, "snapshot")
        (path,) = set(state.glob("*.json")) - previous
        saved = path.read_bytes()
        assert json.loads(saved)["schema"] == schema
        modified = path.stat().st_mtime_ns
        _, _, output = measure(after, mode, root, state, "changes", capture=True)
        assert b"No changes in the supported evidence." in output
        assert path.read_bytes() == saved and path.stat().st_mtime_ns == modified
        profiles[mode] = (path, saved)

    changed_script.write_bytes(NETWORK)
    added = extra_source / "scope-example"
    (added / "scripts").mkdir(parents=True)
    (added / "SKILL.md").write_bytes(MANIFEST.replace(b"report-format", b"scope-example"))
    (added / "scripts/check.py").write_bytes(NETWORK)
    cursor = {"scope": "Project", "kind": "Cursor"}
    for expanded in [False, True]:
        for mode, (path, saved) in profiles.items():
            if expanded:
                document = json.loads(saved)
                locations = document["projection"]["locations"]
                (empty,) = [row for row in locations if row["source"] == cursor]
                assert empty["presence"] == "Present"
                assert all(row["id"]["source"] != cursor for row in document["projection"]["skills"])
                locations.remove(empty)
                saved = json.dumps(document, separators=(",", ":"), ensure_ascii=False).encode()
                path.write_bytes(saved)
            modified = path.stat().st_mtime_ns
            _, _, output = measure(after, mode, root, state, "changes",
                                   capture=True, status=int(expanded))
            assert (b"Source was not checked in the baseline" in output) == expanded
            samples = [[], []]
            for index in range(runs + warmup):
                order = (0, 1) if index % 2 == 0 else (1, 0)
                for version in order:
                    binary = (before, after)[version]
                    elapsed, rss, _ = measure(binary, mode, root, state, "changes",
                                              status=int(expanded and version == 1))
                    if index >= warmup:
                        samples[version].append((elapsed, rss))
            for version, observations in zip(("before", "after"), samples):
                elapsed, rss = zip(*observations)
                scope = "expanded" if expanded else "known"
                print(f"| 65 / 513 | {mode}, {scope} | {version} | "
                      f"{statistics.median(elapsed):.2f} | {max(rss) / 2**20:.2f} | {len(saved)} |")
            assert path.read_bytes() == saved and path.stat().st_mtime_ns == modified


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--before", required=True, type=Path)
    parser.add_argument("--after", required=True, type=Path)
    parser.add_argument("--runs", default=21, type=int)
    parser.add_argument("--warmup", default=3, type=int)
    parser.add_argument("--scope-coverage", action="store_true",
                        help="compare both profiles with known and expanded baseline coverage")
    args = parser.parse_args()
    if os.uname().sysname != "Darwin" or args.runs < 1 or args.warmup < 0:
        parser.error("Use macOS, a positive run count and a nonnegative warmup.")
    size = "Skills / scripts" if args.scope_coverage else "Skills × scripts"
    print(f"| {size} | Operation | Variant | Median ms | Peak RSS MiB | Baseline bytes |")
    print("|---|---|---|---:|---:|---:|")
    with tempfile.TemporaryDirectory(prefix="zorki-package-benchmark-") as directory:
        root = Path(directory).resolve()
        before, after = args.before.resolve(), args.after.resolve()
        if args.scope_coverage:
            compare_scope_coverage(root / "coverage", before, after, args.runs, args.warmup)
        else:
            for skills, scripts in [(1, 1), (64, 8)]:
                compare_workload(root / f"{skills}-skills", skills, scripts, before,
                                 after, args.runs, args.warmup)


if __name__ == "__main__":
    main()
