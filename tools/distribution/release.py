#!/usr/bin/env python3
"""Assemble verified release assets and a Homebrew formula for review."""

import argparse
from pathlib import Path
import tarfile
import tempfile
import zlib

from archive import TARGETS, read_regular, verify
from assets import MANIFEST, STABLE_VERSION, asset_names, checksum_manifest, payload_paths
from linux_abi import GLIBC_FLOOR, LINUX_LOADERS
from sbom import SBOM_LIMIT, artifact_metadata, decode_sbom, load_validator


HOMEPAGE = "https://github.com/zorki-labs/zorki"


def formula(version, archives):
    lines = [
        'require "English"',
        "",
        "class Zorki < Formula",
        '  desc "Inspect Agent Skills, scripts, and MCP configurations"',
        f'  homepage "{HOMEPAGE}"',
        '  license "Apache-2.0"',
    ]
    for selector, system, arm in (("macos", "Darwin", "arm64"), ("linux", "Linux", "aarch64")):
        lines.extend(("", f"  on_{selector} do"))
        for architecture, machine in (("arm", arm), ("intel", "x86_64")):
            name, digest = archives[TARGETS[(system, machine)]]
            lines.extend((
                f"    on_{architecture} do",
                f'      url "{HOMEPAGE}/releases/download/v{version}/{name}"',
                f'      sha256 "{digest}"',
                "    end",
            ))
        lines.append("  end")
    lines.extend((
        "",
        "  def install",
        "    require_system_glibc if OS.linux?",
        '    bin.install "zorki"',
        '    doc.install "README.md", "LICENSE", "THIRD-PARTY-LICENSES", "RUST-STANDARD-LIBRARY-COPYRIGHT.html"',
        '    pkgshare.install "example"',
        "  end",
        "",
        "  test do",
        '    cli = bin/"zorki"',
        '    assert_equal "zorki #{version}", Utils.safe_popen_read(cli, "--version").strip',
        '    example = (pkgshare/"example/report-format").realpath',
        '    report = Utils.safe_popen_read(cli, "inspect", example, "--allow-redirected-output")',
        '    assert_match "CAP-001", report',
        '    assert_match "scripts/format.py:2", report',
        '    assert_match "Coverage: Complete", report',
        "  end",
        "",
        "  private",
        "",
        "  def require_system_glibc",
        "    loader = if Hardware::CPU.arm?",
        f'      "{LINUX_LOADERS["aarch64-unknown-linux-gnu"]}"',
        "    else",
        f'      "{LINUX_LOADERS["x86_64-unknown-linux-gnu"]}"',
        "    end",
        '    getconf = ["/usr/bin/getconf", "/bin/getconf"].find { |path| File.executable?(path) }',
        "    if File.executable?(loader) && getconf",
        "      # Query the system loader with an empty environment to bypass Homebrew's library paths.",
        '      output = IO.popen([loader, getconf, "GNU_LIBC_VERSION"], err: File::NULL, unsetenv_others: true, &:read)',
        "    end",
        '    if output && $CHILD_STATUS.success?',
        r'      version = output.match(/\Aglibc (\d+\.\d+(?:\.\d+)?)\s*\z/)&.[](1)',
        '    end',
        f'    return if version && Version.new(version) >= Version.new("{GLIBC_FLOOR}")',
        "",
        f'    odie "Zorki requires system glibc {GLIBC_FLOOR} or later on Linux '
        '(detected #{version || "unknown"})."',
        "  end",
        "end",
    ))
    return "\n".join(lines) + "\n"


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
    (assets / sbom_name).write_bytes(sbom)
    return archive_name, digest


def assemble(source, output, version, *, validator):
    if not STABLE_VERSION.fullmatch(version):
        raise ValueError("Use a stable Cargo version such as 0.1.0.")
    if {entry.name for entry in source.iterdir()} != {f"native-{target}" for target in TARGETS.values()}:
        raise ValueError("Expected one native build artifact for each release target.")
    if output.exists() or output.is_symlink():
        raise ValueError("The release staging directory must be new.")

    with tempfile.TemporaryDirectory(prefix=".zorki-release-", dir=output.parent) as temp:
        staged = Path(temp) / "prepared"
        assets = staged / "assets"
        assets.mkdir(parents=True)
        archives = {}
        for target in sorted(TARGETS.values()):
            archives[target] = stage_target(source / f"native-{target}", assets, version, target, validator)
        (assets / MANIFEST).write_bytes(checksum_manifest(payload_paths(assets, version)))

        tap = staged / "Formula"
        tap.mkdir()
        (tap / "zorki.rb").write_text(formula(version, archives), encoding="utf-8")
        staged.rename(output)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--version", required=True)
    parser.add_argument("--inputs", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--schema-dir", type=Path, required=True)
    args = parser.parse_args()
    try:
        assemble(args.inputs, args.output, args.version, validator=load_validator(args.schema_dir))
    except (OSError, EOFError, ValueError, tarfile.TarError, zlib.error) as error:
        parser.exit(1, f"zorki release: {error}\n")


if __name__ == "__main__":
    main()
