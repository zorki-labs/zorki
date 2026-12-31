"""Remap compiler paths and record the sysroot used for the pilot binary."""

import json
import os
import sys


if __name__ == "__main__":
    command = sys.argv[1:]
    existing = os.environ.get("ZORKI_PILOT_RUSTC_WRAPPER")
    if existing:
        command.insert(0, existing)
    command.extend(json.loads(os.environ["ZORKI_PILOT_PATH_REMAPS"]))
    if (
        os.environ.get("CARGO_PRIMARY_PACKAGE") == "1"
        and ("--crate-name", "zorki") in zip(command, command[1:])
    ):
        import subprocess

        # Probe the same compiler, wrappers and flags Cargo chose for the CLI.
        with open(os.environ["ZORKI_PILOT_SYSROOT_FILE"], "wb") as sysroot:
            # Preserve the jobserver descriptors Cargo passed to the wrapper.
            result = subprocess.run(
                [*command, "--print=sysroot"], stdout=sysroot, check=False, close_fds=False,
            )
        if result.returncode:
            sys.exit("Could not read the sysroot of the pilot build compiler.")
    os.execvp(command[0], command)
