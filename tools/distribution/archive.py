#!/usr/bin/env python3
"""Build or verify a native Zorki CLI archive."""

from __future__ import annotations

import argparse
from dataclasses import dataclass
import gzip
import hashlib
import io
import json
import os
from pathlib import Path
import platform
import re
import shlex
import stat
import subprocess
import sys
import tarfile
import tempfile
import zlib


ROOT = Path(__file__).resolve().parent.parent.parent
TARGETS = {
    ("Darwin", "arm64"): "aarch64-apple-darwin",
    ("Darwin", "x86_64"): "x86_64-apple-darwin",
    ("Linux", "aarch64"): "aarch64-unknown-linux-gnu",
    ("Linux", "x86_64"): "x86_64-unknown-linux-gnu",
}
MACH_CPUS = {
    "aarch64-apple-darwin": b"\x0c\x00\x00\x01",
    "x86_64-apple-darwin": b"\x07\x00\x00\x01",
}
ELF_MACHINES = {
    "aarch64-unknown-linux-gnu": b"\xb7\x00",
    "x86_64-unknown-linux-gnu": b"\x3e\x00",
}
# Only public downloads use short names. Local macOS pilots keep the Rust target.
PACKAGE_PLATFORMS = {
    TARGETS[("Linux", "aarch64")]: "linux-arm64",
    TARGETS[("Linux", "x86_64")]: "linux-amd64",
    **{target: target for target in MACH_CPUS},
}
ARCHIVE_TARGETS = {label: target for target, label in PACKAGE_PLATFORMS.items()}
ARCHIVE_NAME = re.compile(
    r"(?P<package>zorki-(?P<version>[0-9]+\.[0-9]+\.[0-9]+"
    r"(?:[-+][A-Za-z0-9.+-]+)?)-(?P<platform>"
    + "|".join(map(re.escape, ARCHIVE_TARGETS))
    + r"))\.tar\.gz"
)
DIRECTORIES = ("", "example", "example/report-format", "example/report-format/scripts")
PROJECT_LICENSE = "LICENSE"
# Official text from https://www.apache.org/licenses/LICENSE-2.0.txt.
PROJECT_LICENSE_SHA256 = "cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30"
THIRD_PARTY_LICENSES = "THIRD-PARTY-LICENSES"
RUST_COPYRIGHT = "RUST-STANDARD-LIBRARY-COPYRIGHT.html"
RUST_COPYRIGHT_TITLE = b"<title>Copyright notices for The Rust Standard Library</title>"
FILE_MODES = {
    "zorki": 0o755,
    "README.md": 0o644,
    PROJECT_LICENSE: 0o644,
    THIRD_PARTY_LICENSES: 0o644,
    RUST_COPYRIGHT: 0o644,
    "example/report-format/SKILL.md": 0o644,
    "example/report-format/scripts/format.py": 0o644,
}
# The current archive contains only a small CLI and two tiny fixtures.
MAX_BYTES = 32 * 1024 * 1024


@dataclass(frozen=True)
class ArchivePaths:
    archive: Path
    checksum: Path
    sbom: Path | None

    def files(self):
        pair = (self.archive, self.checksum)
        return (*pair, self.sbom) if self.sbom is not None else pair


def read_regular(path, limit=MAX_BYTES, *, single_link=True):
    with os.fdopen(os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK), "rb") as file:
        metadata = os.fstat(file.fileno())
        if not stat.S_ISREG(metadata.st_mode) or (single_link and metadata.st_nlink != 1):
            raise ValueError(f"{path.name} has an unexpected file type or link count.")
        if metadata.st_size > limit:
            raise ValueError(f"{path.name} exceeds its size limit.")
        data = file.read(limit + 1)
    if len(data) > limit:
        raise ValueError(f"{path.name} exceeds its size limit.")
    return data


def checksum(name, data):
    return f"{hashlib.sha256(data).hexdigest()}  {name}\n".encode("ascii")


def check_executable(data, target):
    if target in MACH_CPUS:
        # Little-endian Mach-O 64-bit, native CPU, MH_EXECUTE.
        valid = (
            len(data) >= 32
            and data[:8] == b"\xcf\xfa\xed\xfe" + MACH_CPUS[target]
            and data[12:16] == b"\x02\x00\x00\x00"
        )
    else:
        # Little-endian ELF64, executable or PIE, native machine.
        valid = (
            len(data) >= 64
            and data[:7] == b"\x7fELF\x02\x01\x01"
            and data[16:18] in (b"\x02\x00", b"\x03\x00")
            and data[18:20] == ELF_MACHINES.get(target)
        )
    if not valid:
        raise ValueError(f"Unexpected executable format or architecture for {target}.")


def entry_layout(package):
    layout = {
        package + (f"/{directory}" if directory else ""): (tarfile.DIRTYPE, 0o755)
        for directory in DIRECTORIES
    }
    layout.update(
        (f"{package}/{file}", (tarfile.REGTYPE, mode))
        for file, mode in FILE_MODES.items()
    )
    return layout


def inspect_archive(data, package):
    with gzip.GzipFile(fileobj=io.BytesIO(data)) as compressed:
        blocks = compressed.read(MAX_BYTES + 1)
        if len(blocks) > MAX_BYTES:
            raise ValueError("Uncompressed archive exceeds its size limit.")

    layout = entry_layout(package)
    contents = {}
    offset = 0
    with tarfile.open(fileobj=io.BytesIO(blocks), mode="r:") as archive:
        for member in archive:
            expected = layout.pop(member.name, None)
            if expected != (member.type, member.mode):
                raise ValueError("Unexpected archive path, type or permission.")
            if (
                member.offset != offset
                or member.offset_data != offset + tarfile.BLOCKSIZE
                or member.size < 0
                or member.pax_headers
                or member.uid or member.gid or member.uname or member.gname or member.mtime
                or member.linkname
                or member.isdir() and member.size != 0
            ):
                raise ValueError("Unexpected archive metadata.")
            offset = member.offset_data + (
                (member.size + tarfile.BLOCKSIZE - 1) // tarfile.BLOCKSIZE
            ) * tarfile.BLOCKSIZE
            if offset > len(blocks):
                raise ValueError("Truncated archive member.")
            if member.isfile():
                contents[member.name] = blocks[member.offset_data:member.offset_data + member.size]

    if layout or len(blocks) < offset + 2 * tarfile.BLOCKSIZE or any(blocks[offset:]):
        raise ValueError("Missing or trailing archive entries.")
    return contents


def license_header(target):
    return f"Zorki CLI third-party licenses\nTarget: {target}\n\n".encode("ascii")


def check_project_license(data):
    if hashlib.sha256(data).hexdigest() != PROJECT_LICENSE_SHA256:
        raise ValueError("The project LICENSE differs from the official Apache-2.0 text.")


def package_name(version, target):
    return f"zorki-{version}-{PACKAGE_PLATFORMS[target]}"


def verify(path, destination=None, *, verify_linux_abi=False, reviewed_sha256=None):
    identity = ARCHIVE_NAME.fullmatch(path.name)
    if identity is None:
        raise ValueError("Expected a Zorki CLI archive filename.")
    # Pin both reads to one generation if the publication link is switched.
    path = path.parent.resolve(strict=True) / path.name
    data = read_regular(path)
    # Validate exactly the bytes that the parser will consume.
    if read_regular(path.with_name(path.name + ".sha256"), 512) != checksum(path.name, data):
        raise ValueError("SHA-256 checksum or checksum filename mismatch.")
    if reviewed_sha256 is not None and hashlib.sha256(data).hexdigest() != reviewed_sha256:
        raise ValueError("Archive SHA-256 does not match the reviewed manifest.")

    package = identity["package"]
    target = ARCHIVE_TARGETS[identity["platform"]]
    contents = inspect_archive(data, package)
    executable = contents[f"{package}/zorki"]
    check_executable(executable, target)
    if verify_linux_abi and target.endswith("-linux-gnu"):
        # The standalone archive verifier also runs without release tooling.
        from linux_abi import check_linux_abi

        check_linux_abi(executable, target)
    check_build_paths(executable, (ROOT,) if ROOT != ROOT.parent else ())
    check_project_license(contents[f"{package}/{PROJECT_LICENSE}"])
    licenses = contents[f"{package}/{THIRD_PARTY_LICENSES}"]
    if (
        not licenses.startswith(license_header(target) + b"Cargo dependency packages: ")
        or b"## Rust Standard Library\n" not in licenses
        or RUST_COPYRIGHT_TITLE not in contents[f"{package}/{RUST_COPYRIGHT}"]
    ):
        raise ValueError("The archive contains invalid third-party notices.")
    if destination is not None:
        # Write only the checked members under a new directory.
        destination.mkdir(mode=0o700)
        for directory in DIRECTORIES:
            (destination / package / directory).mkdir()
        for file, mode in FILE_MODES.items():
            extracted = destination / package / file
            extracted.write_bytes(contents[f"{package}/{file}"])
            extracted.chmod(mode)
    return identity["version"], package


def build_environment(work):
    env = os.environ.copy()
    try:
        home = Path.home()
    except RuntimeError:
        home = None
    cargo_home = env.get("CARGO_HOME") or (home / ".cargo" if home else None)
    rustup_home = env.get("RUSTUP_HOME") or (home / ".rustup" if home else None)
    roots = [
        (home, "/__zorki_home__"),
        (ROOT, "/__zorki_checkout__"),
        (cargo_home, "/__zorki_cargo__"),
        (rustup_home, "/__zorki_rustup__"),
        (work, "/__zorki_output__"),
    ]
    if cargo_home:
        roots.extend((
            (Path(cargo_home) / "registry/src", "/__zorki_cargo__/registry/src"),
            (Path(cargo_home) / "git/checkouts", "/__zorki_cargo__/git/checkouts"),
        ))
    remaps = {}
    for path, replacement in roots:
        if path is None:
            continue
        absolute = Path(os.path.abspath(ROOT / path))
        for prefix in (absolute, absolute.resolve()):
            if prefix != prefix.parent:
                remaps[str(prefix)] = replacement

    flags = []
    # rustc applies the last matching flag. Put specific roots after their parent.
    for prefix in sorted(remaps, key=len):
        flags.extend(("--remap-path-prefix", f"{prefix}={remaps[prefix]}"))

    # The wrapper appends remaps after Cargo has chosen target or build rustflags.
    wrapper = work / "rustc-wrapper"
    script = Path(__file__).resolve().with_name("remap_rustc.py")
    command = shlex.join((sys.executable, str(script)))
    wrapper.write_text(f'#!/bin/sh\nexec {command} "$@"\n', encoding="utf-8")
    wrapper.chmod(0o700)
    env["ZORKI_PILOT_RUSTC_WRAPPER"] = env.get(
        "RUSTC_WRAPPER", env.get("CARGO_BUILD_RUSTC_WRAPPER", ""),
    )
    env["ZORKI_PILOT_PATH_REMAPS"] = json.dumps(flags)
    env["ZORKI_PILOT_SYSROOT_FILE"] = str(work / "rustc-sysroot")
    env["RUSTC_WRAPPER"] = str(wrapper)
    return env, remaps.keys()


def check_build_paths(executable, prefixes):
    if b"/Users/" in executable or b"/home/" in executable:
        raise ValueError("The executable still contains local build paths.")
    for prefix in prefixes:
        path = os.fsencode(prefix)
        if path not in executable:
            continue
        # A local root must start an absolute path, including when it stands alone.
        start = rb"""(?:^|[\x00-\x20\x7f"'=(:,\[])"""
        end = rb"""(?=$|[/\x00-\x20\x7f"':),\]])"""
        if re.search(start + re.escape(path) + end, executable):
            raise ValueError("The executable still contains local build paths.")


def write_archive(path, package, payloads):
    fixtures = ROOT / "crates/zorki/tests/fixtures/packages"
    sources = {
        "README.md": ROOT / "tools/distribution/pilot-readme.md",
        "example/report-format/SKILL.md": fixtures / "report-format.md",
        "example/report-format/scripts/format.py": fixtures / "network.txt",
    }
    contents = {**payloads, **{file: read_regular(source) for file, source in sources.items()}}

    with path.open("wb") as file, gzip.GzipFile(
        filename="", mode="wb", fileobj=file, mtime=0,
    ) as compressed:
        with tarfile.open(fileobj=compressed, mode="w", format=tarfile.USTAR_FORMAT) as archive:
            for name, (entry_type, mode) in entry_layout(package).items():
                # Set metadata explicitly instead of archiving the host filesystem's metadata.
                member = tarfile.TarInfo(name)
                member.type = entry_type
                member.mode = mode
                if member.isfile():
                    payload = contents[name.removeprefix(f"{package}/")]
                    member.size = len(payload)
                    archive.addfile(member, io.BytesIO(payload))
                else:
                    archive.addfile(member)


def publish_pair(output, work, package, pair):
    generations = output / ".generations"
    if generations.resolve() != generations:
        raise ValueError("Artifact generations must stay inside the distribution directory.")
    generations.mkdir(exist_ok=True)
    generation = generations / work.name
    pair.rename(generation)
    pending = work / "published"
    pending.symlink_to(generation.relative_to(output), target_is_directory=True)
    # Existing readers keep their generation. The only visible update is the link rename.
    current = output / package
    pending.replace(current)
    return generation


def release_metadata(target):
    metadata = json.loads(subprocess.check_output(
        [
            "cargo", "metadata", "--locked", "--offline", "--format-version", "1",
            "--filter-platform", target,
        ],
        cwd=ROOT,
    ))
    for package in metadata["packages"]:
        if package["manifest_path"] == str(ROOT / "crates/zorki/Cargo.toml"):
            return metadata, package
    raise ValueError("Cargo metadata did not include the Zorki application.")


def build_sysroot(raw):
    path = raw.removesuffix(b"\n")
    if b"\n" in path or b"\x00" in path or not os.path.isabs(path):
        raise ValueError("The build compiler did not report one absolute sysroot path.")
    return Path(os.fsdecode(path))


def release_notices(metadata, application, target, rust_docs):
    from notices import render_notices

    return {
        THIRD_PARTY_LICENSES:
            license_header(target) + render_notices(metadata, application, rust_docs, read_regular),
        RUST_COPYRIGHT: read_regular(rust_docs / "COPYRIGHT-library.html"),
    }


def homebrew_notices(destination):
    target = TARGETS.get((platform.system(), platform.machine()))
    if target is None or platform.system() != "Darwin":
        raise ValueError("Homebrew source build notices require macOS.")
    rustc = os.environ.get("RUSTC", "rustc")
    sysroot = build_sysroot(subprocess.check_output([rustc, "--print", "sysroot"]))
    metadata, application = release_metadata(target)
    files = release_notices(metadata, application["id"], target, sysroot / "share/doc/rustc")
    if RUST_COPYRIGHT_TITLE not in files[RUST_COPYRIGHT]:
        raise ValueError("The Homebrew compiler did not supply the expected Rust attribution.")
    destination.mkdir()
    for name, contents in files.items():
        (destination / name).write_bytes(contents)


def native_target(requested_target=None):
    target = TARGETS.get((platform.system(), platform.machine()))
    if target is None or requested_target not in (None, target):
        raise ValueError("Build on the matching ARM64 or x86-64 macOS or Linux host.")
    return target


def build(requested_target, *, sbom=False):
    target = native_target(requested_target)
    project_license = read_regular(ROOT / PROJECT_LICENSE)
    check_project_license(project_license)
    metadata, application = release_metadata(target)
    version = application["version"]
    package = package_name(version, target)
    archive_name = f"{package}.tar.gz"
    if not ARCHIVE_NAME.fullmatch(archive_name):
        raise ValueError("Cargo returned an unsupported archive version.")

    output = ROOT / "target/dist"
    if output.resolve() != output:
        raise ValueError("The distribution directory must stay inside the checkout.")
    output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix=".pilot-", dir=output) as temp:
        work = Path(temp)
        target_dir = work / "cargo"
        env, private_prefixes = build_environment(work)
        subprocess.run(
            [
                "cargo", "build", "--release", "--locked", "--offline",
                "-p", "zorki", "--target", target,
                "--target-dir", str(target_dir),
            ],
            cwd=ROOT,
            env=env,
            check=True,
        )
        binary = target_dir / target / "release/zorki"
        # Cargo can hard-link artifacts inside its fresh build directory.
        executable = read_regular(binary, single_link=False)
        check_executable(executable, target)
        check_build_paths(executable, private_prefixes)
        reported = subprocess.run(
            [binary, "--version"], env={"HOME": temp, "PATH": "", "LC_ALL": "C"},
            cwd=work, capture_output=True, timeout=10, check=True,
        )
        if reported.stdout != f"zorki {version}\n".encode("ascii") or reported.stderr:
            raise ValueError("The executable version differs from Cargo metadata.")

        pair = work / "pair"
        pair.mkdir()
        archive = pair / archive_name
        sha_file = pair / f"{archive_name}.sha256"
        sysroot = build_sysroot(read_regular(work / "rustc-sysroot", 16 * 1024))
        payloads = release_notices(metadata, application["id"], target, sysroot / "share/doc/rust")
        payloads[PROJECT_LICENSE] = project_license
        payloads["zorki"] = executable
        write_archive(archive, package, payloads)
        data = read_regular(archive)
        sha_file.write_bytes(checksum(archive_name, data))
        verify(archive)
        if sbom:
            from sbom import SBOM_LIMIT, decode_sbom, render_sbom, verify_inventory

            inventory = pair / f"{package}.cdx.json"
            inventory.write_bytes(render_sbom(metadata, application, target, hashlib.sha256(data).hexdigest()))
            verify_inventory(decode_sbom(read_regular(inventory, SBOM_LIMIT)), metadata, application, target)
        published = publish_pair(output, work, package, pair)
    return ArchivePaths(
        published / archive_name,
        published / sha_file.name,
        published / f"{package}.cdx.json" if sbom else None,
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    package = commands.add_parser("build", help="Build and package the native CLI.")
    package.add_argument("--target", choices=TARGETS.values())
    package.add_argument(
        "--sbom", action="store_true", help="Write a CycloneDX SBOM alongside the archive.",
    )
    check = commands.add_parser("verify", help="Check the checksum and archive members.")
    check.add_argument("archive", type=Path)
    check.add_argument("--extract-to", type=Path, help="Extract to a new directory after validation.")
    notices = commands.add_parser("homebrew-notices", help="Write notices for the Homebrew Rust build.")
    notices.add_argument("destination", type=Path)
    args = parser.parse_args()
    try:
        if args.command == "build":
            for path in build(args.target, sbom=args.sbom).files():
                print(path)
        elif args.command == "homebrew-notices":
            homebrew_notices(args.destination)
        else:
            _, package = verify(args.archive, args.extract_to)
            print(f"Verified {package}: SHA-256, archive contents and architecture.")
    except (OSError, ValueError, EOFError, tarfile.TarError, zlib.error, subprocess.SubprocessError) as error:
        parser.exit(1, f"zorki pilot: {error}\n")


if __name__ == "__main__":
    main()
