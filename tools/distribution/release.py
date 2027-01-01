#!/usr/bin/env python3
"""Assemble verified release assets and a Homebrew formula for review."""

import argparse
import os
from pathlib import Path
import subprocess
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
    def download(name, indent):
        digest = file_digest(assets / name)
        return (
            f'{indent}url "{HOMEPAGE}/releases/download/v{version}/{name}"',
            f'{indent}sha256 "{digest}"',
        )

    lines = [
        'require "English"',
        "",
        "class Zorki < Formula",
        '  desc "Inspect Agent Skills, scripts, and MCP configurations"',
        f'  homepage "{HOMEPAGE}"',
        *download(source_name(version), "  "),
        '  license "Apache-2.0"',
        "",
        "  on_macos do",
        '    depends_on "rust" => :build',
        "  end",
        "",
        "  on_linux do",
    ]
    for architecture, machine in (("arm", "aarch64"), ("intel", "x86_64")):
        name, _, _ = asset_names(version, TARGETS[("Linux", machine)])
        lines.extend((f"    on_{architecture} do", *download(name, "      "), "    end"))
    lines.extend((
        "  end",
        "",
        "  deny_network_access!",
        "",
        "  def fetch",
        '    system "cargo", "fetch", *std_cargo_fetch_args if OS.mac?',
        "  end",
        "",
        "  def install",
        "    if OS.mac?",
        '      ENV["RUSTC"] = (formula_opt_bin("rust")/"rustc").to_s',
        '      system "cargo", "install", *std_cargo_args(path: "crates/zorki")',
        '      system "/usr/bin/python3", "tools/distribution/archive.py", "homebrew-notices", "zorki-notices"',
        '      doc.install "tools/distribution/pilot-readme.md" => "README.md"',
        '      doc.install "LICENSE", "zorki-notices/THIRD-PARTY-LICENSES",',
        '                  "zorki-notices/RUST-STANDARD-LIBRARY-COPYRIGHT.html"',
        "",
        '      fixtures = buildpath/"crates/zorki/tests/fixtures/packages"',
        '      example = pkgshare/"example/report-format"',
        '      example.install fixtures/"report-format.md" => "SKILL.md"',
        '      (example/"scripts").install fixtures/"network.txt" => "format.py"',
        "    else",
        "      require_system_glibc",
        '      bin.install "zorki"',
        '      doc.install "README.md", "LICENSE", "THIRD-PARTY-LICENSES", "RUST-STANDARD-LIBRARY-COPYRIGHT.html"',
        '      pkgshare.install "example"',
        "    end",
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
        '    version ||= "unknown"',
        f'    odie "Zorki requires system glibc {GLIBC_FLOOR} or later on Linux (detected #{{version}})."',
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
