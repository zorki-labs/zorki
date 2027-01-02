#!/usr/bin/env python3
"""Verify that the pilot tooling rejects unsafe inputs and stale build outputs."""

import io
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import sys
import tarfile
import tempfile
import unittest
from unittest import mock

sys.dont_write_bytecode = True
import archive as pilot
from archive import TARGETS, checksum, entry_layout, verify
from notices import notice_paths, release_dependencies, render_notices


HOST = TARGETS.get((platform.system(), platform.machine()))
LINUX = TARGETS[("Linux", "aarch64")]
PACKAGE = "zorki-0.1.0-linux-arm64"
PROJECT_LICENSE_TEXT = (pilot.ROOT / pilot.PROJECT_LICENSE).read_bytes()
ELF = bytearray(64)
ELF[:7] = b"\x7fELF\x02\x01\x01"
ELF[16:20] = b"\x03\x00\xb7\x00"
MACH = bytearray(32)
MACH[:8] = b"\xcf\xfa\xed\xfe\x0c\x00\x00\x01"
MACH[12:16] = b"\x02\x00\x00\x00"
HEADERS = {
    "aarch64-apple-darwin": MACH,
    "x86_64-apple-darwin": MACH[:4] + b"\x07\x00\x00\x01" + MACH[8:],
    "aarch64-unknown-linux-gnu": ELF,
    "x86_64-unknown-linux-gnu": ELF[:18] + b"\x3e\x00" + ELF[20:],
}


def write_fixture_archive(path, extra=None, edit=None, contents=b"synthetic\n", executable=ELF,
                          project_license=PROJECT_LICENSE_TEXT):
    identity = pilot.ARCHIVE_NAME.fullmatch(path.name)
    package, target = identity["package"], pilot.ARCHIVE_TARGETS[identity["platform"]]
    with tarfile.open(path, "w:gz", format=tarfile.USTAR_FORMAT) as archive:
        for name, (entry_type, mode) in entry_layout(package).items():
            if project_license is None and name == f"{package}/{pilot.PROJECT_LICENSE}":
                continue
            member = tarfile.TarInfo(name)
            member.type = entry_type
            member.mode = mode
            if edit:
                edit(member)
            if member.isfile():
                file = name.rsplit("/", 1)[-1]
                payload = {
                    "zorki": executable,
                    pilot.PROJECT_LICENSE: project_license,
                    pilot.THIRD_PARTY_LICENSES: (
                        pilot.license_header(target)
                        + b"Cargo dependency packages: 1\n\n"
                        + b"## Rust Standard Library\n"
                    ),
                    pilot.RUST_COPYRIGHT: pilot.RUST_COPYRIGHT_TITLE,
                }.get(file, contents)
                member.size = len(payload)
                archive.addfile(member, io.BytesIO(payload))
            else:
                archive.addfile(member)
        if extra:
            archive.addfile(extra)
    path.with_name(path.name + ".sha256").write_bytes(checksum(path.name, path.read_bytes()))


class ArchiveTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory(prefix="Zorki archive test ")
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name).resolve()
        self.archive = self.root / f"{PACKAGE}.tar.gz"
        self.sha_file = self.root / f"{self.archive.name}.sha256"
        self.destination = self.root / "Extraction"

    def write_archive(self, **kwargs):
        write_fixture_archive(self.archive, **kwargs)

    def test_package_names_identify_the_rust_target_unambiguously(self):
        for target in TARGETS.values():
            with self.subTest(target=target):
                package = pilot.package_name("0.1.0", target)
                archive = self.root / f"{package}.tar.gz"
                write_fixture_archive(archive, executable=HEADERS[target])
                self.assertEqual(verify(archive), ("0.1.0", package))
        for label in (LINUX, "linux-x86_64", "linux-arm", "linux-amd64-musl"):
            with self.subTest(label=label), self.assertRaisesRegex(ValueError, "archive filename"):
                verify(self.root / f"zorki-0.1.0-{label}.tar.gz")

    def test_native_writer_preserves_the_archive_contract(self):
        payloads = {
            "zorki": ELF,
            pilot.PROJECT_LICENSE: PROJECT_LICENSE_TEXT,
            pilot.THIRD_PARTY_LICENSES: pilot.license_header(LINUX)
            + b"Cargo dependency packages: 1\n\n## Rust Standard Library\n",
            pilot.RUST_COPYRIGHT: pilot.RUST_COPYRIGHT_TITLE,
        }
        pilot.write_archive(self.archive, PACKAGE, payloads)
        original = self.archive.read_bytes()
        self.sha_file.write_bytes(checksum(self.archive.name, original))
        self.assertEqual(verify(self.archive, self.destination), ("0.1.0", PACKAGE))
        pilot.write_archive(self.archive, PACKAGE, payloads)
        self.assertEqual(self.archive.read_bytes(), original)

    def test_native_headers_are_specific_to_the_target(self):
        for target in TARGETS.values():
            for actual, header in HEADERS.items():
                with self.subTest(target=target, actual=actual):
                    if target == actual:
                        pilot.check_executable(header, target)
                    else:
                        with self.assertRaisesRegex(ValueError, "executable format or architecture"):
                            pilot.check_executable(header, target)

    def test_checksum_is_checked_before_tar_parsing_or_extraction(self):
        self.write_archive()
        self.archive.write_bytes(b"corrupted archive")
        with self.assertRaisesRegex(ValueError, "SHA-256"):
            verify(self.archive, self.destination)
        self.assertFalse(self.destination.exists())

    @unittest.skipUnless(HOST, "A supported pilot platform is required.")
    def test_recipient_instructions_extract_only_the_verified_archive(self):
        guide = (pilot.ROOT / "docs/installation.md").read_text(encoding="utf-8")
        section = guide.partition("### Verify and extract the archive\n")[2]
        self.assertIn("```sh\n", section, "The archive installation section needs a shell example.")
        script = section.split("```sh\n", 1)[1].split("```", 1)[0]
        steps, demo_command = script.rstrip().rsplit("\n", 1)
        self.assertEqual(demo_command.strip(), "./zorki demo")
        # Keep the shell's conditional chain without executing the extracted file.
        extract_script = f"{steps}\n  :\n"
        filename = script.splitlines()[0].removeprefix("archive=")
        identity = pilot.ARCHIVE_NAME.fullmatch(filename)
        self.assertIsNotNone(identity)
        selected = self.root / filename
        other_platform = "linux-amd64" if identity["platform"] == "linux-arm64" else "linux-arm64"
        alternate = self.root / f"zorki-{identity['version']}-{other_platform}.tar.gz"
        write_fixture_archive(selected)
        write_fixture_archive(alternate)
        expected = selected.with_name(selected.name + ".sha256").read_bytes()
        mismatched = alternate.with_name(alternate.name + ".sha256").read_bytes()
        for scenario, record, accepted in (
            ("matching checksum", expected, True),
            ("binary marker", expected.replace(b"  ", b" *", 1), True),
            ("swapped checksum", mismatched, False),
            ("multiple entries", expected + mismatched, False),
            ("wrong digest", mismatched.replace(alternate.name.encode(), selected.name.encode()), False),
        ):
            with self.subTest(scenario=scenario), tempfile.TemporaryDirectory(dir=self.root) as work:
                download = Path(work)
                shutil.copyfile(selected, download / selected.name)
                shutil.copyfile(alternate, download / alternate.name)
                (download / (selected.name + ".sha256")).write_bytes(record)
                result = subprocess.run(
                    ["/bin/sh", "-c", extract_script], cwd=download, capture_output=True,
                )
                self.assertEqual(result.returncode == 0, accepted, result)
                self.assertEqual((download / identity["package"] / "zorki").is_file(), accepted)
                self.assertFalse((download / alternate.name.removesuffix(".tar.gz")).exists())

    def test_only_the_expected_ordinary_members_can_be_extracted(self):
        for invalid in (
            f"{PACKAGE}/._zorki", f"{PACKAGE}/README.md", f"{PACKAGE}/../escape", "/absolute",
        ):
            with self.subTest(path=invalid):
                self.write_archive(extra=tarfile.TarInfo(invalid))
                with self.assertRaises(ValueError):
                    verify(self.archive, self.destination)
                self.assertFalse(self.destination.exists())

        for entry_type in (tarfile.SYMTYPE, tarfile.LNKTYPE, tarfile.FIFOTYPE):
            def edit(member):
                if member.name.endswith("/format.py"):
                    member.type = entry_type
                    member.linkname = "../untrusted"

            with self.subTest(entry_type=entry_type):
                self.write_archive(edit=edit)
                with self.assertRaises(ValueError):
                    verify(self.archive, self.destination)
                self.assertFalse(self.destination.exists())

    def test_refuses_local_owner_metadata_and_executable_example(self):
        for attribute, value in (("uname", "developer"), ("mode", 0o755)):
            def edit(member):
                if member.name.endswith("/format.py"):
                    setattr(member, attribute, value)

            with self.subTest(attribute=attribute):
                self.write_archive(edit=edit)
                with self.assertRaises(ValueError):
                    verify(self.archive, self.destination)
                self.assertFalse(self.destination.exists())

    def test_refuses_a_mismatched_executable_architecture(self):
        self.write_archive()
        other = self.root / "zorki-0.1.0-aarch64-apple-darwin.tar.gz"
        with tarfile.open(self.archive, "r:gz") as source:
            with tarfile.open(other, "w:gz", format=tarfile.USTAR_FORMAT) as destination:
                for member in source:
                    member.name = member.name.replace("linux-arm64", "aarch64-apple-darwin", 1)
                    destination.addfile(member, source.extractfile(member) if member.isfile() else None)
        other.with_name(other.name + ".sha256").write_bytes(checksum(other.name, other.read_bytes()))
        with self.assertRaisesRegex(ValueError, "executable format or architecture"):
            verify(other, self.destination)
        self.assertFalse(self.destination.exists())

    def test_refuses_archive_with_private_build_paths_even_with_a_matching_checksum(self):
        checkout = self.root / "Synthetic checkout"
        with mock.patch.object(pilot, "ROOT", checkout):
            for path in (
                b"/Users/synthetic-account/.cargo/source.rs",
                b"/home/synthetic-account/.rustup/source.rs",
                os.fsencode(checkout / "src/example.rs"),
            ):
                with self.subTest(path=path):
                    self.write_archive(executable=ELF + path)
                    with self.assertRaisesRegex(ValueError, "local build paths"):
                        verify(self.archive, self.destination)
                    self.assertFalse(self.destination.exists())

    def test_refuses_archive_without_third_party_license_material(self):
        def edit(member):
            if member.name.endswith("/" + pilot.THIRD_PARTY_LICENSES):
                member.name = f"{PACKAGE}/unexpected.txt"

        self.write_archive(edit=edit)
        with self.assertRaises(ValueError):
            verify(self.archive, self.destination)
        self.assertFalse(self.destination.exists())

    def test_refuses_missing_or_altered_project_license(self):
        for contents, error in (
            (None, "Missing or trailing archive entries"),
            (b"Apache-2.0\n", "differs from the official Apache-2.0 text"),
        ):
            with self.subTest(error=error):
                self.write_archive(project_license=contents)
                with self.assertRaisesRegex(ValueError, error):
                    verify(self.archive, self.destination)
                self.assertFalse(self.destination.exists())

    def test_allows_expected_layout_and_writes_example_without_execute_permission(self):
        self.write_archive()
        version, name = verify(self.archive, self.destination)
        self.assertEqual((version, name), ("0.1.0", PACKAGE))
        example = self.destination / name / "example/report-format/scripts/format.py"
        self.assertEqual(example.stat().st_mode & 0o777, 0o644)
        license_file = self.destination / name / pilot.PROJECT_LICENSE
        self.assertEqual(license_file.stat().st_mode & 0o777, 0o644)
        self.assertEqual(license_file.read_bytes(), PROJECT_LICENSE_TEXT)

    def stage_pair(self, name):
        output = self.root / "dist"
        work = output / name
        pair = work / "pair"
        pair.mkdir(parents=True)
        self.write_archive(contents=name.encode())
        self.archive.replace(pair / self.archive.name)
        self.sha_file.replace(pair / self.sha_file.name)
        return output, work, PACKAGE, pair

    def test_interrupted_publication_preserves_the_previous_pair(self):
        first = pilot.publish_pair(*self.stage_pair("previous"))
        current = self.root / "dist" / PACKAGE
        self.assertEqual(current.resolve(), first)
        published = (current / self.archive.name).read_bytes()
        published_sha = (current / self.sha_file.name).read_bytes()
        staged = self.stage_pair("next")

        with mock.patch.object(Path, "replace", side_effect=OSError("interrupted")):
            with self.assertRaisesRegex(OSError, "interrupted"):
                pilot.publish_pair(*staged)

        self.assertEqual((current / self.archive.name).read_bytes(), published)
        self.assertEqual((current / self.sha_file.name).read_bytes(), published_sha)
        verify(current / self.archive.name)

    def test_verification_reads_one_generation_across_publication(self):
        first = pilot.publish_pair(*self.stage_pair("previous"))
        current = self.root / "dist" / PACKAGE
        staged = self.stage_pair("next")
        previous = (current / self.archive.name).read_bytes()
        read_regular = pilot.read_regular
        publications = []

        def publish_after_archive_read(path, *args, **kwargs):
            data = read_regular(path, *args, **kwargs)
            if path.name == self.archive.name:
                publications.append(pilot.publish_pair(*staged))
            return data

        with mock.patch.object(pilot, "read_regular", side_effect=publish_after_archive_read):
            verify(current / self.archive.name, self.destination)

        self.assertNotEqual((current / self.archive.name).read_bytes(), previous)
        self.assertEqual((first / self.archive.name).read_bytes(), previous)
        self.assertEqual(publications, [current.resolve()])
        self.assertNotEqual(first, current.resolve())
        self.assertEqual((self.destination / PACKAGE / "README.md").read_bytes(), b"previous")
        verify(current / self.archive.name)


class BuildTests(unittest.TestCase):
    def test_build_paths_are_remapped_and_rejected_without_disclosing_them(self):
        with tempfile.TemporaryDirectory(prefix="Zorki remap paths ") as directory:
            root = Path(directory).resolve()
            checkout, home, cache, alias = (
                root / name for name in ("checkout", "home", "cargo cache", "cargo alias")
            )
            cache.mkdir()
            alias.symlink_to(cache, target_is_directory=True)
            work = checkout / "target/pilot"
            work.mkdir(parents=True)
            with mock.patch.object(pilot, "ROOT", checkout):
                with mock.patch.object(Path, "home", return_value=home):
                    with mock.patch.dict(
                        os.environ, {"CARGO_HOME": str(alias), "RUSTFLAGS": "--cfg user_flag"},
                        clear=True,
                    ):
                        env, prefixes = pilot.build_environment(work)

            self.assertEqual(env["RUSTFLAGS"], "--cfg user_flag")
            self.assertNotIn("CARGO_ENCODED_RUSTFLAGS", env)
            flags = json.loads(env["ZORKI_PILOT_PATH_REMAPS"])
            for path in (home, checkout, cache, alias):
                with self.subTest(path=path.name):
                    self.assertIn(str(path), prefixes)
                    self.assertTrue(any(flag.startswith(f"{path}=") for flag in flags))
                    with self.assertRaisesRegex(ValueError, "^The executable still contains local build paths\\.$"):
                        pilot.check_build_paths(ELF + os.fsencode(path / "source.rs"), prefixes)
            pilot.check_build_paths(ELF + b"/__zorki_cargo__/registry/src/example", prefixes)
            pilot.check_build_paths(ELF + b"/__zorki_cargo__/renderer/source_map.rs", ("/source",))
            pilot.check_build_paths(ELF + b"/__zorki_cargo__/registry/src/example", ("/src",))
            with self.assertRaisesRegex(ValueError, "local build paths"):
                pilot.check_build_paths(ELF + b"\x00/source\x00", ("/source",))
            with self.assertRaisesRegex(ValueError, "local build paths"):
                pilot.check_build_paths(ELF + b"\x00/src/example.rs", ("/src",))

    @unittest.skipUnless(HOST and shutil.which("cargo"), "A native Cargo toolchain is required.")
    def test_build_and_target_rustflags_reach_the_compiler(self):
        with tempfile.TemporaryDirectory(prefix="Zorki Cargo flags ") as directory:
            root = Path(directory).resolve()
            (root / "src").mkdir()
            (root / ".cargo").mkdir()
            cargo_home = root / "Cargo home"
            cargo_home.mkdir()
            (root / "Cargo.toml").write_text(
                '[package]\nname = "pilot-flags"\nversion = "0.1.0"\nedition = "2024"\n',
                encoding="ascii",
            )
            (root / "src/main.rs").write_text(
                '#[cfg(not(pilot_cargo_flag))]\ncompile_error!("Missing Cargo rustflag");\n'
                'fn main() {}\n',
                encoding="ascii",
            )
            for section in ("build", f"target.{HOST}"):
                with self.subTest(section=section):
                    (root / ".cargo/config.toml").write_text(
                        f'[{section}]\nrustflags = ["--cfg", "pilot_cargo_flag"]\n',
                        encoding="ascii",
                    )
                    work = root / section
                    work.mkdir()
                    with mock.patch.object(pilot, "ROOT", root):
                        with mock.patch.dict(os.environ, {"CARGO_HOME": str(cargo_home)}):
                            env, _ = pilot.build_environment(work)
                    for key in ("RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS", "CARGO_BUILD_RUSTFLAGS",
                                f"CARGO_TARGET_{HOST.upper().replace('-', '_')}_RUSTFLAGS"):
                        env.pop(key, None)
                    result = subprocess.run(
                        ["cargo", "build", "--offline", "--target", HOST, "--target-dir", work / "cargo"],
                        cwd=root, env=env, capture_output=True, timeout=30,
                    )
                    self.assertEqual(result.returncode, 0, result.stderr.decode(errors="replace"))

    @unittest.skipUnless(HOST and shutil.which("cargo") and shutil.which("rustc"),
                         "A native Cargo toolchain is required.")
    def test_build_records_the_sysroot_from_cargos_selected_compiler(self):
        with tempfile.TemporaryDirectory(prefix="Zorki Cargo compiler ") as directory:
            root = Path(directory).resolve()
            (root / "src").mkdir()
            (root / ".cargo").mkdir()
            (root / "Cargo.toml").write_text(
                '[package]\nname = "zorki"\nversion = "0.1.0"\nedition = "2024"\n',
                encoding="ascii",
            )
            (root / "src/main.rs").write_text("fn main() {}\n", encoding="ascii")
            compiler = root / "custom rustc"
            compiler.write_text(
                '#!/bin/sh\n'
                'for arg do last=$arg; done\n'
                'if [ "$last" = --print=sysroot ]; then\n'
                '  printf "%s\\n" "$PILOT_TEST_SYSROOT"\n'
                '  exit 0\n'
                'fi\n'
                'exec "$PILOT_TEST_RUSTC" "$@"\n',
                encoding="ascii",
            )
            compiler.chmod(0o755)
            config = root / ".cargo/config.toml"
            for selection in ("config", "environment"):
                with self.subTest(selection=selection):
                    config.write_text(
                        f"[build]\nrustc = {json.dumps(str(compiler))}\n"
                        if selection == "config" else "",
                        encoding="ascii",
                    )
                    work = root / selection
                    work.mkdir()
                    with mock.patch.object(pilot, "ROOT", root):
                        env, _ = pilot.build_environment(work)
                    for key in ("RUSTC", "CARGO_BUILD_RUSTC", "RUSTC_WORKSPACE_WRAPPER",
                                "CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER", "ZORKI_PILOT_RUSTC_WRAPPER"):
                        env.pop(key, None)
                    if selection == "environment":
                        env["CARGO_BUILD_RUSTC"] = str(compiler)
                    expected = root / f"{selection} sysroot"
                    env.update(CARGO_HOME=str(root / "Cargo home"),
                               PILOT_TEST_SYSROOT=str(expected), PILOT_TEST_RUSTC=shutil.which("rustc"))
                    result = subprocess.run(
                        ["cargo", "build", "--offline", "--target", HOST, "--target-dir", work / "cargo"],
                        cwd=root, env=env, capture_output=True, timeout=30,
                    )
                    self.assertEqual(result.returncode, 0, result.stderr.decode(errors="replace"))
                self.assertEqual(pilot.build_sysroot((work / "rustc-sysroot").read_bytes()), expected)

    def test_wrong_target_is_rejected_before_cargo(self):
        other = next(target for target in TARGETS.values() if target != HOST)
        result = subprocess.run(
            [sys.executable, Path(__file__).with_name("archive.py"), "build", "--target", other],
            env={"PATH": ""}, capture_output=True, timeout=10,
        )
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(b"Build on the matching", result.stderr)

    @unittest.skipUnless(HOST, "A native pilot build target is required.")
    def test_stale_binary_and_archive_survive_both_failed_and_missing_build_output(self):
        with tempfile.TemporaryDirectory(prefix="Zorki stale build ") as directory:
            root = Path(directory).resolve()
            tool = root / "tools/distribution/archive.py"
            tool.parent.mkdir(parents=True)
            shutil.copyfile(Path(__file__).with_name("archive.py"), tool)
            (root / pilot.PROJECT_LICENSE).write_bytes(PROJECT_LICENSE_TEXT)
            bin_dir = root / "bin"
            bin_dir.mkdir()
            cargo = bin_dir / "cargo"
            cargo.write_text(
                '#!/bin/sh\n'
                'case "$1" in\n'
                '  metadata) printf "%s\\n" "$PILOT_TEST_METADATA" ;;\n'
                '  build) exit "$PILOT_TEST_BUILD_STATUS" ;;\n'
                'esac\n',
                encoding="ascii",
            )
            cargo.chmod(0o755)
            old_binary = root / f"target/{HOST}/release/zorki"
            old_binary.parent.mkdir(parents=True)
            old_binary.write_bytes(b"stale executable")
            old_binary.chmod(0o755)
            output = root / "target/dist"
            output.mkdir()
            archive = output / f"{pilot.package_name('0.1.0', HOST)}.tar.gz"
            sha = archive.with_name(archive.name + ".sha256")
            archive.write_bytes(b"previous archive")
            sha.write_bytes(checksum(archive.name, archive.read_bytes()))
            original = sha.read_bytes()
            metadata = json.dumps({"packages": [{
                "version": "0.1.0", "manifest_path": str(root / "crates/zorki/Cargo.toml"),
            }]})
            home = root / "Home"
            home.mkdir()

            for build_status, diagnostic in (("73", b"non-zero exit status 73"), ("0", b"zorki")):
                with self.subTest(build_status=build_status):
                    result = subprocess.run(
                        [sys.executable, tool, "build"],
                        env={"PATH": str(bin_dir), "HOME": str(home), "PILOT_TEST_METADATA": metadata,
                             "PILOT_TEST_BUILD_STATUS": build_status},
                        capture_output=True, timeout=10,
                    )
                    self.assertNotEqual(result.returncode, 0)
                    self.assertFalse(result.stdout)
                    self.assertIn(diagnostic, result.stderr)
                    self.assertEqual(old_binary.read_bytes(), b"stale executable")
                    self.assertEqual(archive.read_bytes(), b"previous archive")
                    self.assertEqual(sha.read_bytes(), original)
                    self.assertEqual(set(output.iterdir()), {archive, sha})


class LicenseTests(unittest.TestCase):
    def test_normal_dependencies_include_transitive_attributions(self):
        with tempfile.TemporaryDirectory(prefix="Zorki license test ") as directory:
            root = Path(directory).resolve()
            crate = root / "synthetic-crate"
            crate.mkdir()
            (crate / ".licenses").mkdir()
            (crate / "LICENSE").write_bytes(b"License index.\n")
            (crate / "NOTICE").write_bytes(b"Synthetic attribution.\n")
            (crate / ".licenses/Example-MIT").write_bytes(b"Synthetic inherited grant.\n")
            library = root / "rust"
            (library / "licenses").mkdir(parents=True)
            for name in ("Apache-2.0.txt", "MIT.txt"):
                (library / "licenses" / name).write_bytes(b"Synthetic Rust license.\n")

            synthetic = {
                "id": "crate", "name": "synthetic-crate", "version": "0.1.0", "license": "MIT",
                "license_file": None, "manifest_path": str(crate / "Cargo.toml"),
            }
            metadata = {
                "workspace_members": ["app", "core"],
                "packages": [synthetic],
                "resolve": {"nodes": [
                    {"id": "app", "deps": [
                        {"pkg": "core", "dep_kinds": [{"kind": None}]},
                        {"pkg": "dev", "dep_kinds": [{"kind": "dev"}]},
                    ]},
                    {"id": "core", "deps": [
                        {"pkg": "crate", "dep_kinds": [{"kind": None}]},
                        {"pkg": "build", "dep_kinds": [{"kind": "build"}]},
                    ]},
                    {"id": "crate", "deps": [
                        {"pkg": "core", "dep_kinds": [{"kind": None}]},
                    ]},
                ]},
            }
            self.assertEqual(release_dependencies(metadata, "app"), [synthetic])
            report = render_notices(metadata, "app", library, pilot.read_regular)
            self.assertIn(b"Cargo dependency packages: 1", report)
            self.assertIn(b"synthetic-crate 0.1.0", report)
            self.assertIn(b"Synthetic attribution.", report)
            self.assertIn(b"--- .licenses/Example-MIT ---\nSynthetic inherited grant.", report)
            self.assertIn(b"## Rust Standard Library", report)
            self.assertNotIn(os.fsencode(root), report)

            (crate / ".licenses/Example-MIT").unlink()
            (crate / "LICENSE").unlink()
            with self.assertRaisesRegex(ValueError, "no cached license text"):
                list(notice_paths(synthetic))


if __name__ == "__main__":
    unittest.main()
