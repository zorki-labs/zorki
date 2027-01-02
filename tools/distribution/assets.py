#!/usr/bin/env python3
"""Check the exact set of release assets against its checksum manifest."""

import argparse
import hashlib
from pathlib import Path
import re

from archive import TARGETS, checksum, package_name, read_regular


STABLE_VERSION = re.compile(r"(?:0|[1-9][0-9]*)(?:\.(?:0|[1-9][0-9]*)){2}")
SHA256 = re.compile(r"[0-9a-f]{64}")
MANIFEST = "SHA256SUMS"
PROVENANCE = "zorki-build-provenance.sigstore.jsonl"
LEGACY_PROVENANCE = "zorki-build-provenance.sigstore.json"
BINARY_TARGETS = tuple(sorted(target for (system, _), target in TARGETS.items() if system == "Linux"))


def asset_names(version, target):
    package = package_name(version, target)
    archive = f"{package}.tar.gz"
    return archive, f"{archive}.sha256", f"{package}.cdx.json"


def source_name(version):
    return f"zorki-{version}-source.tar.gz"


def payload_paths(directory, version):
    if not STABLE_VERSION.fullmatch(version):
        raise ValueError("Use a stable Cargo version such as 0.1.0.")
    binaries = tuple(
        directory / name
        for target in BINARY_TARGETS
        for name in asset_names(version, target)
    )
    return (*binaries, directory / source_name(version))


def checksum_manifest(payloads):
    return b"".join(checksum(path.name, read_regular(path)) for path in payloads)


def file_digest(path):
    return hashlib.sha256(read_regular(path)).hexdigest()


def require_digest(name, actual, reviewed):
    if not SHA256.fullmatch(reviewed) or actual != reviewed:
        raise ValueError(f"{name} SHA-256 does not match the reviewed candidate.")


def verified_assets(directory, version, *, with_provenance=False):
    payloads = payload_paths(directory, version)
    manifest = directory / MANIFEST
    entries = set() if directory.is_symlink() else set(directory.iterdir())
    legacy = directory / LEGACY_PROVENANCE
    provenance = legacy if legacy in entries else directory / PROVENANCE
    assets = (*payloads, manifest, provenance) if with_provenance else (*payloads, manifest)
    if entries != set(assets):
        expected = "release payloads and checksum manifest"
        if with_provenance:
            expected += " and provenance bundle"
        raise ValueError(f"Expected exactly the {expected}.")
    if with_provenance and (provenance.is_symlink() or not provenance.is_file()):
        raise ValueError("Expected a regular release provenance bundle.")
    # Rebuild the canonical manifest so extra, duplicate, or missing entries fail.
    if read_regular(manifest, 4096) != checksum_manifest(payloads):
        raise ValueError("Release checksums or manifest entries do not match the payloads.")
    return assets


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--version", required=True)
    parser.add_argument("--with-provenance", action="store_true", help="require the draft's provenance bundle")
    parser.add_argument("--manifest-sha256", help="require the reviewed checksum manifest digest")
    parser.add_argument("--github-output", type=Path, help="write the attestation subjects as step output")
    parser.add_argument("directory", type=Path)
    args = parser.parse_args()
    try:
        paths = verified_assets(args.directory, args.version, with_provenance=args.with_provenance)
        if args.manifest_sha256 is not None:
            require_digest(MANIFEST, file_digest(args.directory / MANIFEST), args.manifest_sha256)
        if args.github_output is not None:
            names = [str(path) for path in paths]
            if any("\r" in name or "\n" in name for name in names):
                raise ValueError("An attestation subject path contains a newline.")
            with args.github_output.open("a", encoding="utf-8") as file:
                file.write("paths<<EOF\n" + "\n".join(names) + "\nEOF\n")
    except (OSError, ValueError) as error:
        parser.exit(1, f"zorki release: {error}\n")
    for path in paths:
        print(path)
