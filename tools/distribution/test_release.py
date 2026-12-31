"""Exercise release assembly with the pinned CycloneDX schema."""

import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

sys.dont_write_bytecode = True
from archive import checksum
from assets import MANIFEST, PROVENANCE, verified_assets
from linux_abi import LINUX_LOADERS
from release import assemble
from sbom import load_validator, render_sbom
from test_archive import HEADERS, LINUX, write_fixture_archive


def elf_report(target, *versions):
    return "\n".join((
        f"    [Requesting program interpreter: {LINUX_LOADERS[target]}]",
        "Version definition section '.gnu.version_d' contains 1 entry:",
        "  0x001c: Rev: 1  Flags: none  Index: 2  Cnt: 1  Name: GLIBC_2.99",
        "Version needs section '.gnu.version_r' contains 1 entry:",
        *(f"  0x0010: Name: {version}  Flags: none  Version: 2" for version in versions),
    ))


class ReleaseTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.validator = load_validator(Path(os.environ["ZORKI_CYCLONEDX_SCHEMA_DIR"]))

    def setUp(self):
        temporary = tempfile.TemporaryDirectory(prefix="Zorki release test ")
        self.addCleanup(temporary.cleanup)
        root = Path(temporary.name)
        self.incoming, self.output = root / "incoming", root / "release"
        self.elf_reports = {
            target: elf_report(target, "GLIBC_2.2.5", "GLIBC_2.34") for target in LINUX_LOADERS
        }
        reader = mock.patch("linux_abi.read_elf", side_effect=lambda _, target: self.elf_reports[target])
        self.addCleanup(reader.stop)
        reader.start()
        app = {"id": "app", "name": "zorki", "version": "0.1.0"}
        metadata = {
            "workspace_members": ["app", "core"],
            "packages": [app, {"id": "core", "name": "zorki-core", "version": "0.1.0"}],
            "resolve": {"nodes": [
                {"id": "app", "deps": [{"pkg": "core", "dep_kinds": [{"kind": None}]}]},
                {"id": "core", "deps": []},
            ]},
        }
        for target, header in HEADERS.items():
            directory = self.incoming / f"native-{target}"
            directory.mkdir(parents=True)
            package = f"zorki-0.1.0-{target}"
            archive = directory / f"{package}.tar.gz"
            write_fixture_archive(archive, executable=header)
            digest = hashlib.sha256(archive.read_bytes()).hexdigest()
            (directory / f"{package}.cdx.json").write_bytes(render_sbom(metadata, app, target, digest))
        self.sbom = self.incoming / f"native-{LINUX}/zorki-0.1.0-{LINUX}.cdx.json"

    def assemble(self):
        assemble(self.incoming, self.output, "0.1.0", validator=self.validator)

    def test_assembly_rejects_linux_archives_above_the_glibc_baseline(self):
        for target in LINUX_LOADERS:
            with self.subTest(target=target), mock.patch.dict(
                self.elf_reports, {target: elf_report(target, "GLIBC_2.34", "GLIBC_2.35")},
            ):
                with self.assertRaisesRegex(ValueError, f"{target} requires glibc 2\\.35"):
                    self.assemble()
                self.assertFalse(self.output.exists())

    def test_assembly_requires_a_verified_system_loader_and_symbol_versions(self):
        for report, message in (
            (elf_report(LINUX).replace(LINUX_LOADERS[LINUX], "/tmp/other-loader"), "Unexpected system loader"),
            (elf_report(LINUX), "No glibc version requirements"),
            (elf_report(LINUX, "GLIBC_ABI_DT_RELR"), "Cannot verify a glibc version requirement"),
        ):
            with self.subTest(message=message):
                self.elf_reports[LINUX] = report
                with self.assertRaisesRegex(ValueError, message):
                    self.assemble()
                self.assertFalse(self.output.exists())

    def test_assembly_rejects_missing_or_mismatched_sbom(self):
        document = json.loads(self.sbom.read_bytes())
        self.sbom.unlink()
        with self.assertRaisesRegex(ValueError, "archive, checksum and SBOM"):
            self.assemble()
        self.assertFalse(self.output.exists())
        document["metadata"]["component"]["hashes"][0]["content"] = "0" * 64
        self.sbom.write_text(json.dumps(document))
        with self.assertRaisesRegex(ValueError, "does not describe the verified archive"):
            self.assemble()
        self.assertFalse(self.output.exists())

    def test_assembly_rejects_components_that_fail_the_official_schema(self):
        document = json.loads(self.sbom.read_bytes())
        for components in ([{}], [{"type": "library", "name": "zorki-core", "license": "MIT"}]):
            with self.subTest(components=components):
                document["components"] = components
                self.sbom.write_text(json.dumps(document))
                with self.assertRaisesRegex(ValueError, "does not conform to CycloneDX 1.6"):
                    self.assemble()
                self.assertFalse(self.output.exists())

    def test_assembly_rejects_valid_sboms_without_zorki_core(self):
        document = json.loads(self.sbom.read_bytes())
        for components in ([], [{"type": "library", "name": "synthetic", "version": "1.0.0"}]):
            with self.subTest(components=components):
                document["components"] = components
                self.assertTrue(self.validator.is_valid(document))
                self.sbom.write_text(json.dumps(document))
                with self.assertRaisesRegex(ValueError, "lacks the zorki-core component"):
                    self.assemble()
                self.assertFalse(self.output.exists())

    def test_assembly_requires_the_release_version_for_zorki_core(self):
        document = json.loads(self.sbom.read_bytes())
        correct = {"type": "library", "name": "zorki-core", "version": "0.1.0"}
        wrong = {**correct, "version": "0.2.0"}
        missing = {"type": "library", "name": "zorki-core"}
        for components in ([wrong], [missing], [correct, wrong]):
            with self.subTest(components=components):
                document["components"] = components
                self.assertTrue(self.validator.is_valid(document))
                self.sbom.write_text(json.dumps(document))
                with self.assertRaisesRegex(ValueError, "must record zorki-core version 0\\.1\\.0"):
                    self.assemble()
                self.assertFalse(self.output.exists())

    def test_assembly_rejects_ambiguous_sbom_keys(self):
        original = self.sbom.read_bytes()
        self.sbom.write_bytes(original.replace(b'"components":', b'"components": [], "components":'))
        with self.assertRaisesRegex(ValueError, "duplicate JSON object keys"):
            self.assemble()
        self.assertFalse(self.output.exists())

    def test_assembly_produces_an_exact_verifiable_release_set(self):
        self.assemble()
        assets = self.output / "assets"
        expected = {
            checksum(path.name, path.read_bytes()).rstrip()
            for path in assets.iterdir() if path.name != MANIFEST
        }
        self.assertEqual(len(expected), 12)
        self.assertEqual(set((assets / MANIFEST).read_bytes().splitlines()), expected)
        self.assertEqual(set(verified_assets(assets, "0.1.0")), set(assets.iterdir()))

    def test_release_verification_rejects_out_of_manifest_files_even_with_valid_checksums(self):
        self.assemble()
        assets = self.output / "assets"
        extra = assets / "unreviewed.txt"
        extra.write_bytes(b"synthetic\n")
        with self.assertRaisesRegex(ValueError, "exactly the release payloads"):
            verified_assets(assets, "0.1.0")
        with (assets / MANIFEST).open("ab") as manifest:
            manifest.write(checksum(extra.name, extra.read_bytes()))
        with self.assertRaisesRegex(ValueError, "exactly the release payloads"):
            verified_assets(assets, "0.1.0")

    def test_release_verification_rejects_missing_or_duplicate_manifest_entries(self):
        self.assemble()
        assets = self.output / "assets"
        manifest = assets / MANIFEST
        lines = manifest.read_bytes().splitlines(keepends=True)
        for altered in (lines[1:], [lines[0], *lines]):
            with self.subTest(entry_count=len(altered)):
                manifest.write_bytes(b"".join(altered))
                with self.assertRaisesRegex(ValueError, "checksums or manifest entries"):
                    verified_assets(assets, "0.1.0")

    def test_draft_verification_checks_all_attachments_against_the_manifest(self):
        self.assemble()
        assets = self.output / "assets"
        bundle = assets / PROVENANCE
        bundle.write_text("synthetic bundle")
        self.assertEqual(
            set(verified_assets(assets, "0.1.0", with_provenance=True)), set(assets.iterdir()),
        )

        for suffix in ("tar.gz", "cdx.json"):
            attachment = assets / f"zorki-0.1.0-{LINUX}.{suffix}"
            original = attachment.read_bytes()
            with self.subTest(suffix=suffix, mutation="replacement"):
                attachment.write_bytes(b"synthetic replacement")
                with self.assertRaisesRegex(ValueError, "checksums or manifest entries"):
                    verified_assets(assets, "0.1.0", with_provenance=True)
            with self.subTest(suffix=suffix, mutation="removal"):
                attachment.unlink()
                with self.assertRaisesRegex(ValueError, "exactly the release payloads"):
                    verified_assets(assets, "0.1.0", with_provenance=True)
            attachment.write_bytes(original)

        extra = assets / "synthetic.txt"
        extra.touch()
        with self.assertRaisesRegex(ValueError, "exactly the release payloads"):
            verified_assets(assets, "0.1.0", with_provenance=True)
        extra.unlink()
        bundle.unlink()
        with self.assertRaisesRegex(ValueError, "provenance bundle"):
            verified_assets(assets, "0.1.0", with_provenance=True)

    def test_homebrew_formula_binds_the_url_and_checksum_within_each_platform_branch(self):
        self.assemble()
        assets = self.output / "assets"
        formula = (self.output / "Formula/zorki.rb").read_text()
        for system, arch, target in (
            ("macos", "arm", "aarch64-apple-darwin"),
            ("macos", "intel", "x86_64-apple-darwin"),
            ("linux", "arm", "aarch64-unknown-linux-gnu"),
            ("linux", "intel", "x86_64-unknown-linux-gnu"),
        ):
            with self.subTest(system=system, arch=arch):
                os_block = formula.split(f"  on_{system} do\n", 1)[1].split("\n  end", 1)[0]
                arch_block = os_block.split(f"    on_{arch} do\n", 1)[1].split("\n    end", 1)[0]
                archive = assets / f"zorki-0.1.0-{target}.tar.gz"
                digest = hashlib.sha256(archive.read_bytes()).hexdigest()
                self.assertEqual([line.strip() for line in arch_block.splitlines()], [
                    f'url "https://github.com/zorki-labs/zorki/releases/download/v0.1.0/{archive.name}"',
                    f'sha256 "{digest}"',
                ])

    def test_homebrew_checks_system_glibc_before_install_and_asserts_demo_evidence(self):
        self.assemble()
        formula = (self.output / "Formula/zorki.rb").read_text()
        self.assertLess(formula.index("require_system_glibc if OS.linux?"), formula.index("bin.install"))
        self.assertIn("system glibc 2.34 or later", formula)
        self.assertIn("unsetenv_others: true", formula)
        test = formula.split("  test do\n", 1)[1].split("\n  end", 1)[0]
        self.assertIn('(pkgshare/"example/report-format").realpath', test)
        for marker in ("CAP-001", "scripts/format.py:2", "Coverage: Complete"):
            self.assertIn(f'assert_match "{marker}", report', test)


class ReleaseTagTests(unittest.TestCase):
    def test_remote_tag_must_match_the_candidate_before_publication(self):
        with tempfile.TemporaryDirectory(prefix="Zorki tag test ") as directory:
            env = {
                "PATH": os.environ.get("PATH", os.defpath),
                "GIT_CONFIG_GLOBAL": os.devnull,
                "GIT_CONFIG_SYSTEM": os.devnull,
            }

            def git(*args):
                return subprocess.run(
                    ["git", "-C", directory, "-c", "core.hooksPath=/dev/null", "-c",
                     "user.name=Release Test", "-c", "user.email=release@example.invalid", *args],
                    env=env, check=True, capture_output=True, text=True,
                ).stdout.strip()

            def check(*args):
                return subprocess.run(
                    ["sh", Path(__file__).with_name("check_tag.sh").resolve(),
                     *args, "v0.1.0", candidate, str(remote)],
                    cwd=directory, env=env, capture_output=True, text=True,
                )

            remote = Path(directory) / "remote.git"
            git("init", "--object-format=sha1")
            git("init", "--bare", "--object-format=sha1", str(remote))
            git("commit", "--allow-empty", "-m", "Approved candidate")
            candidate = git("rev-parse", "HEAD")
            git("commit", "--allow-empty", "-m", "Other commit")
            self.assertEqual(check("--allow-missing").returncode, 0)
            self.assertNotEqual(check().returncode, 0)

            git("push", str(remote), "HEAD:refs/tags/v0.1.0")
            mismatch = check("--allow-missing")
            self.assertNotEqual(mismatch.returncode, 0)
            self.assertIn(git("rev-parse", "HEAD"), mismatch.stderr)

            git("push", str(remote), ":refs/tags/v0.1.0")
            git("push", str(remote), f"{candidate}:refs/tags/v0.1.0")
            self.assertEqual(check().stdout.strip(), candidate)

            git("tag", "-a", "v0.1.0", candidate, "-m", "Approved tag")
            git("push", "--force", str(remote), "refs/tags/v0.1.0")
            self.assertEqual(check().stdout.strip(), candidate)


if __name__ == "__main__":
    unittest.main()
