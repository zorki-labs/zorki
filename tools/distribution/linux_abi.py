"""Check the Linux ABI contract of a release executable with GNU readelf."""

import os
import re
import shutil
import subprocess
import tempfile


GLIBC_FLOOR = "2.34"
LINUX_LOADERS = {
    "aarch64-unknown-linux-gnu": "/lib/ld-linux-aarch64.so.1",
    "x86_64-unknown-linux-gnu": "/lib64/ld-linux-x86-64.so.2",
}
VERSION_NAME = re.compile(r"\bName:\s+(GLIBC_\S+)")
GLIBC_VERSION = re.compile(r"GLIBC_(\d+)\.(\d+)(?:\.(\d+))?")


def read_elf(executable, target):
    readelf = shutil.which("readelf") or shutil.which("greadelf")
    if readelf is None:
        raise ValueError("GNU readelf is required to verify the Linux release ABI.")
    with tempfile.NamedTemporaryFile(prefix="zorki-elf-") as binary:
        binary.write(executable)
        binary.flush()
        try:
            result = subprocess.run(
                [readelf, "--wide", "--program-headers", "--version-info", binary.name],
                env={**os.environ, "LC_ALL": "C"}, capture_output=True, timeout=10,
            )
        except subprocess.TimeoutExpired as error:
            raise ValueError(f"GNU readelf timed out verifying the Linux executable for {target}.") from error
    if result.returncode or result.stderr:
        raise ValueError(f"GNU readelf could not verify the Linux executable for {target}.")
    return result.stdout.decode("utf-8", errors="replace")


def check_linux_abi(executable, target):
    report = read_elf(executable, target)
    interpreters = re.findall(r"\[Requesting program interpreter: ([^\]\n]+)\]", report)
    if interpreters != [LINUX_LOADERS[target]]:
        raise ValueError(f"Unexpected system loader for {target}.")

    versions = []
    reading_needs = False
    for line in report.splitlines():
        if line.startswith("Version "):
            reading_needs = line.startswith("Version needs section ")
        if reading_needs and (label := VERSION_NAME.search(line)):
            version = GLIBC_VERSION.fullmatch(label[1])
            if version is None:
                raise ValueError(f"Cannot verify a glibc version requirement for {target}.")
            versions.append(tuple(int(part or 0) for part in version.groups()))

    if not versions:
        raise ValueError(f"No glibc version requirements found for {target}.")
    ceiling = (*map(int, GLIBC_FLOOR.split(".")), 0)
    required = max(versions)
    if required > ceiling:
        formatted = ".".join(map(str, required if required[2] else required[:2]))
        raise ValueError(f"{target} requires glibc {formatted}, above the release baseline {GLIBC_FLOOR}.")
