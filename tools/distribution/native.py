#!/usr/bin/env python3
"""Build a native archive, smoke-test it offline and expose the verified generation."""

import argparse
import os
from pathlib import Path
import platform
import shutil
import subprocess
import sys
import tarfile
import zlib

sys.dont_write_bytecode = True
from archive import ROOT, TARGETS, build, native_target, verify
from assets import BINARY_TARGETS


def smoke(archive):
    script = ROOT / "tools/distribution/check.py"
    if platform.system() == "Linux":
        command = [
            "sudo", "-n", "unshare", "--net", "--setgid", str(os.getgid()),
            "--setuid", str(os.getuid()), "--", "/usr/bin/python3",
        ]
    else:
        command = ["sandbox-exec", "-p", "(version 1) (allow default) (deny network*)", sys.executable]
    subprocess.run([*command, script, archive], check=True)


def package(target, *, stage=None, extract=None):
    target = native_target(target)
    if stage is not None:
        compiler = subprocess.check_output(["rustc", "-vV"], text=True)
        if f"host: {target}" not in compiler.splitlines():
            raise ValueError("The Rust compiler host does not match the release runner.")
    upload = stage is not None and target in BINARY_TARGETS
    paths = build(target, sbom=upload)
    smoke(paths.archive)

    outputs = {"archive": str(paths.archive), "upload": "yes" if upload else "no"}
    if extract is not None:
        _, package_name = verify(paths.archive, extract)
        outputs["cli"] = str(extract / package_name / "zorki")
    if upload:
        stage.mkdir()
        for path in paths.files():
            shutil.copyfile(path, stage / path.name)
    return outputs


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--target", choices=TARGETS.values())
    parser.add_argument("--stage", type=Path, help="Stage the three public Linux files in a new directory.")
    parser.add_argument("--extract", type=Path, help="Extract the verified archive into a new directory.")
    parser.add_argument("--github-output", type=Path, help="Write workflow step outputs.")
    args = parser.parse_args()
    try:
        outputs = package(args.target, stage=args.stage, extract=args.extract)
        if any("\n" in value or "\r" in value for value in outputs.values()):
            raise ValueError("A native package output contains a newline.")
        lines = "".join(f"{key}={value}\n" for key, value in outputs.items())
        if args.github_output is not None:
            with args.github_output.open("a", encoding="utf-8") as file:
                file.write(lines)
        else:
            print(lines, end="")
    except (OSError, EOFError, ValueError, tarfile.TarError, zlib.error, subprocess.SubprocessError) as error:
        parser.exit(1, f"zorki native package: {error}\n")


if __name__ == "__main__":
    main()
