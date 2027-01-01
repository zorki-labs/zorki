#!/usr/bin/env python3
"""Run the frozen detection benchmark and capture its synthetic Markdown report."""

import argparse
from pathlib import Path
import subprocess
import sys


BEGIN = "<<< BEGIN DETECTION QUALITY REPORT >>>"
END = "<<< END DETECTION QUALITY REPORT >>>"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--summary", type=Path, help="Append the report to this file")
    args = parser.parse_args()
    result = subprocess.run(
        [
            "cargo", "test", "--release", "--locked", "--offline",
            "-p", "zorki-core", "--test", "detection_quality", "--",
            "--ignored", "--nocapture", "--test-threads=1",
        ],
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
    )
    print(result.stdout, end="")
    if result.returncode:
        return result.returncode if result.returncode > 0 else 128 - result.returncode

    _, _, marked_report = result.stdout.partition(BEGIN)
    report, end, _ = marked_report.partition(END)
    if result.stdout.count(BEGIN) != 1 or result.stdout.count(END) != 1 or not end or not report.strip():
        print("Detection benchmark did not produce exactly one complete report.", file=sys.stderr)
        return 1
    if args.summary is not None:
        with args.summary.open("a", encoding="utf-8") as summary:
            summary.write(report.strip() + "\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())
