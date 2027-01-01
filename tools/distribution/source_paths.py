#!/usr/bin/env python3
"""Reject tracked private roots before release export or product review."""

import argparse
from pathlib import Path
import subprocess


PRIVATE_ROOTS = {
    ".agents", ".idea", "AGENTS.md", "ARCHITECTURE.md", "PLAN.md", "SPEC.md",
    "design", "skills-lock.json", "target", "tasks", "zorki-internal",
}


def check_public_path(name):
    root = name.split("/", 1)[0]
    if root in PRIVATE_ROOTS:
        raise ValueError(f"Tracked private root in release source: {root}.")


def check_index(repository):
    listing = subprocess.check_output(["git", "-C", repository, "ls-files", "-z", "--cached"])
    for path in listing.split(b"\0")[:-1]:
        check_public_path(path.decode("utf-8"))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.parse_args()
    try:
        check_index(Path(__file__).resolve().parents[2])
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        parser.exit(1, f"zorki source paths: {error}\n")
