#!/usr/bin/env python3
"""Install the pinned Linux x86-64 cargo-deny executable for CI."""

import argparse
import hashlib
import io
from pathlib import Path
import tarfile
from urllib.request import urlopen


VERSION = "0.22.3"
RELEASE = f"cargo-deny-{VERSION}-x86_64-unknown-linux-musl"
URL = f"https://github.com/EmbarkStudios/cargo-deny/releases/download/{VERSION}/{RELEASE}.tar.gz"
SHA256 = "f035cdae94653ba549241b4ef9e442b35649e9f7f5c1ee462381571763a9ff8c"
LIMIT = 32 * 1024 * 1024


def install(destination):
    with urlopen(URL, timeout=30) as response:
        contents = response.read(LIMIT + 1)
    if len(contents) > LIMIT or hashlib.sha256(contents).hexdigest() != SHA256:
        raise ValueError("The pinned cargo-deny download failed its checksum or size check.")
    with tarfile.open(fileobj=io.BytesIO(contents), mode="r:gz") as archive:
        executable = archive.getmember(f"{RELEASE}/cargo-deny")
        if not executable.isfile() or not 0 < executable.size <= LIMIT:
            raise ValueError("The cargo-deny download has an invalid executable member.")
        data = archive.extractfile(executable).read()
    with destination.open("xb") as file:
        file.write(data)
    destination.chmod(0o755)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("destination", type=Path)
    args = parser.parse_args()
    try:
        install(args.destination)
    except (OSError, ValueError, KeyError, tarfile.TarError) as error:
        parser.exit(1, f"zorki cargo-deny setup: {error}\n")
