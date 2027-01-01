#!/usr/bin/env python3
"""Assemble verified release assets and a Homebrew formula for review."""

import argparse
import os
from pathlib import Path
import subprocess
from string import Template
import tarfile
import tempfile
import zlib

from archive import ROOT, TARGETS, read_regular, verify
from assets import (
    BINARY_TARGETS, MANIFEST, STABLE_VERSION, asset_names, checksum_manifest, file_digest,
    payload_paths, require_digest, source_name,
)
from linux_abi import GLIBC_FLOOR, LINUX_LOADERS
from sbom import SBOM_LIMIT, artifact_metadata, decode_sbom, load_validator
from source import export_source


HOMEPAGE = "https://github.com/zorki-labs/zorki"


def formula(version, assets):
    values = {"homepage": HOMEPAGE, "glibc_floor": GLIBC_FLOOR}
    downloads = {"source": source_name(version)}
    for label, machine in (("arm", "aarch64"), ("intel", "x86_64")):
        target = TARGETS[("Linux", machine)]
        downloads[label] = asset_names(version, target)[0]
        values[f"{label}_loader"] = LINUX_LOADERS[target]
    for label, name in downloads.items():
        values[f"{label}_url"] = f"{HOMEPAGE}/releases/download/v{version}/{name}"
        values[f"{label}_sha256"] = file_digest(assets / name)

    template = Template(read_regular(Path(__file__).with_name("zorki.rb.in")).decode("utf-8"))
    if not template.is_valid() or set(template.get_identifiers()) != values.keys():
        raise ValueError("The Homebrew template has invalid or unexpected placeholders.")
    return template.substitute(values)


def stage_target(source, assets, version, target, validator):
    archive_name, checksum_name, sbom_name = asset_names(version, target)
    inputs = {archive_name, checksum_name, sbom_name}
    if source.is_symlink() or {entry.name for entry in source.iterdir()} != inputs:
        raise ValueError(f"Expected exactly the archive, checksum and SBOM for {target}.")

    archive = assets / archive_name
    archive.write_bytes(read_regular(source / archive_name))
    checksum_bytes = read_regular(source / checksum_name, 512)
    (assets / checksum_name).write_bytes(checksum_bytes)
    verify(archive, verify_linux_abi=True)
    digest = checksum_bytes[:64].decode("ascii")
    sbom = read_regular(source / sbom_name, SBOM_LIMIT)
    document = decode_sbom(sbom)
    if not validator.is_valid(document):
        raise ValueError(f"The SBOM for {target} does not conform to CycloneDX 1.6.")
    if (
        document.get("specVersion") != "1.6"
        or document.get("metadata") != artifact_metadata(version, target, digest)
    ):
        raise ValueError(f"The SBOM does not describe the verified archive for {target}.")
    core_components = [
        component for component in document.get("components", [])
        if component["type"] == "library" and component["name"] == "zorki-core"
    ]
    if not core_components:
        raise ValueError(f"The SBOM for {target} lacks the zorki-core component.")
    if any(component.get("version") != version for component in core_components):
        raise ValueError(f"The SBOM for {target} must record zorki-core version {version}.")
    if len(core_components) != 1:
        raise ValueError(f"The SBOM for {target} must record zorki-core exactly once.")
    (assets / sbom_name).write_bytes(sbom)


def assemble(source, output, version, *, validator, repository, commit, reviewed=None):
    if not STABLE_VERSION.fullmatch(version):
        raise ValueError("Use a stable Cargo version such as 0.1.0.")
    if source.is_symlink() or {entry.name for entry in source.iterdir()} != {f"native-{target}" for target in BINARY_TARGETS}:
        raise ValueError("Expected only the native Linux build artifacts for the release.")
    if output.exists() or output.is_symlink():
        raise ValueError("The release staging directory must be new.")

    with tempfile.TemporaryDirectory(prefix=".zorki-release-", dir=output.parent) as temp:
        staged = Path(temp) / "prepared"
        assets = staged / "assets"
        assets.mkdir(parents=True)
        for target in BINARY_TARGETS:
            stage_target(source / f"native-{target}", assets, version, target, validator)
        (assets / source_name(version)).write_bytes(export_source(repository, version, commit))
        (assets / MANIFEST).write_bytes(checksum_manifest(payload_paths(assets, version)))

        tap = staged / "Formula"
        tap.mkdir()
        formula_file = tap / "zorki.rb"
        formula_file.write_text(formula(version, assets), encoding="utf-8")
        digests = {MANIFEST: file_digest(assets / MANIFEST), "zorki.rb": file_digest(formula_file)}
        if reviewed is not None:
            for name, actual in digests.items():
                require_digest(name, actual, reviewed[name])
        staged.rename(output)
    return digests


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--version", required=True)
    parser.add_argument("--inputs", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--schema-dir", type=Path, required=True)
    parser.add_argument("--source-commit", required=True)
    parser.add_argument("--prepare-draft", choices=("true", "false"), default="false")
    parser.add_argument("--reviewed-manifest", default="")
    parser.add_argument("--reviewed-formula", default="")
    parser.add_argument("--summary", type=Path, help="Record the source and artifact digests.")
    args = parser.parse_args()
    try:
        reviewed = {MANIFEST: args.reviewed_manifest, "zorki.rb": args.reviewed_formula}
        digests = assemble(
            args.inputs, args.output, args.version, validator=load_validator(args.schema_dir),
            repository=ROOT, commit=args.source_commit,
            reviewed=reviewed if args.prepare_draft == "true" else None,
        )
        if args.summary is not None:
            run, attempt = os.environ.get("GITHUB_RUN_ID", "local"), os.environ.get("GITHUB_RUN_ATTEMPT", "1")
            with args.summary.open("a", encoding="utf-8") as file:
                file.write(f"Release run `{run}` attempt `{attempt}` for source commit `{args.source_commit}`.\n\n")
                for name, digest in digests.items():
                    file.write(f"- `{name}` SHA-256 `{digest}`\n")
    except (OSError, EOFError, ValueError, subprocess.SubprocessError, tarfile.TarError, zlib.error) as error:
        parser.exit(1, f"zorki release: {error}\n")


if __name__ == "__main__":
    main()
