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
from archive import ROOT, checksum, package_name
from assets import BINARY_TARGETS, LEGACY_PROVENANCE, MANIFEST, PROVENANCE, source_name, verified_assets
from linux_abi import LINUX_LOADERS
from preflight import require_tag_for_changed_workflows, verify_checkout
from release import assemble, formula
from sbom import load_validator, render_sbom
from source import BUILD_INPUTS, export_source, verify_source
from source_paths import PRIVATE_ROOTS, check_index, check_public_path
from test_archive import HEADERS, LINUX, write_fixture_archive


SYNTHETIC_CARGO_FILES = {
    "Cargo.toml": b"""[workspace]
members = ["crates/zorki", "crates/zorki-core"]
resolver = "2"

[workspace.package]
version = "0.1.0"
""",
    "crates/zorki/Cargo.toml": b"""[package]
name = "zorki"
version.workspace = true
edition = "2021"

[dependencies]
zorki-core = { path = "../zorki-core" }
""",
    "crates/zorki-core/Cargo.toml": b"""[package]
name = "zorki-core"
version.workspace = true
edition = "2021"
""",
    "Cargo.lock": b"""version = 4

[[package]]
name = "zorki"
version = "0.1.0"
dependencies = ["zorki-core"]

[[package]]
name = "zorki-core"
version = "0.1.0"
""",
}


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
        self.repository = root / "checkout"
        self.repository.mkdir()
        self.git("init", "--object-format=sha1")
        for name in BUILD_INPUTS:
            path = self.repository / name
            path.parent.mkdir(parents=True, exist_ok=True)
            contents = SYNTHETIC_CARGO_FILES.get(name)
            if contents is None:
                contents = (ROOT / name).read_bytes()
            path.write_bytes(contents)
        self.git("add", ".")
        self.commit = self.commit_source()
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
        for target in BINARY_TARGETS:
            directory = self.incoming / f"native-{target}"
            directory.mkdir(parents=True)
            package = package_name("0.1.0", target)
            archive = directory / f"{package}.tar.gz"
            write_fixture_archive(archive, executable=HEADERS[target])
            digest = hashlib.sha256(archive.read_bytes()).hexdigest()
            (directory / f"{package}.cdx.json").write_bytes(render_sbom(metadata, app, target, digest))
        self.sbom = self.incoming / f"native-{LINUX}/zorki-0.1.0-linux-arm64.cdx.json"

    def assemble(self, *, reviewed=None):
        return assemble(self.incoming, self.output, "0.1.0", validator=self.validator,
                        repository=self.repository, commit=self.commit, reviewed=reviewed)

    def test_preflight_checks_history_and_reads_version_from_the_selected_commit(self):
        verify_checkout(self.repository, "0.1.0", self.commit, workflow_commit=self.commit)
        (self.repository / "Cargo.toml").write_bytes(SYNTHETIC_CARGO_FILES["Cargo.toml"].replace(b"0.1.0", b"0.1.1"))
        self.git("add", "Cargo.toml")
        workflow_commit = self.commit_source()
        verify_checkout(self.repository, "0.1.0", self.commit, workflow_commit=workflow_commit)
        with self.assertRaisesRegex(ValueError, "checked-out commit"):
            verify_checkout(self.repository, "0.1.0", self.commit, workflow_commit=self.commit)
        with self.assertRaisesRegex(ValueError, "workspace version does not match"):
            verify_checkout(self.repository, "0.1.1", self.commit, workflow_commit=workflow_commit)
        self.git("checkout", "--detach", self.commit)
        with self.assertRaisesRegex(ValueError, "outside the main history"):
            verify_checkout(self.repository, "0.1.0", workflow_commit, workflow_commit=self.commit)
        tree = self.git("rev-parse", "HEAD^{tree}")
        with self.assertRaisesRegex(ValueError, "must identify a commit"):
            verify_checkout(self.repository, "0.1.0", tree, workflow_commit=self.commit)

    def test_draft_preflight_requires_the_tag_when_workflow_files_differ(self):
        version = "0.1.0"
        run = mock.Mock(return_value=b"")
        (self.repository / "README.md").write_text("Synthetic documentation update")
        self.git("add", "README.md")
        self.git("update-ref", "refs/remotes/origin/main", self.commit_source())
        require_tag_for_changed_workflows(self.repository, version, self.commit, run=run)
        run.assert_not_called()

        workflow = self.repository / ".github/workflows/release.yml"
        workflow.parent.mkdir(parents=True)
        workflow.write_text("name: Synthetic workflow\n")
        self.git("add", ".github/workflows/release.yml")
        self.git("update-ref", "refs/remotes/origin/main", self.commit_source())
        with self.assertRaisesRegex(ValueError, "Create and verify the remote tag v0.1.0"):
            require_tag_for_changed_workflows(self.repository, version, self.commit, run=run)
        self.assertEqual(run.call_args.args[0][2:5], ["--allow-missing", "v0.1.0", self.commit])
        run.return_value = (self.commit + "\n").encode("ascii")
        require_tag_for_changed_workflows(self.repository, version, self.commit, run=run)

    def test_draft_rebuild_requires_the_reviewed_manifest_and_formula(self):
        digests = self.assemble()
        self.assertEqual(set(digests), {MANIFEST, "zorki.rb"})
        self.output.rename(self.output.with_name("candidate"))
        for filename in digests:
            with self.subTest(filename=filename):
                reviewed = {**digests, filename: "0" * 64}
                with self.assertRaisesRegex(ValueError, f"{filename} SHA-256 does not match"):
                    self.assemble(reviewed=reviewed)
                self.assertFalse(self.output.exists())
        self.assertEqual(self.assemble(reviewed=digests), digests)

    def git(self, *args):
        env = {
            "PATH": os.environ.get("PATH", os.defpath),
            "GIT_CONFIG_GLOBAL": os.devnull,
            "GIT_CONFIG_SYSTEM": os.devnull,
        }
        return subprocess.run(
            ["git", "-C", self.repository, "-c", "core.hooksPath=/dev/null", "-c",
             "user.name=Release Test", "-c", "user.email=release@example.invalid", *args],
            env=env, check=True, capture_output=True, text=True,
        ).stdout.strip()

    def commit_source(self):
        self.git("commit", "-m", "Synthetic release source")
        return self.git("rev-parse", "HEAD")

    def test_source_export_uses_only_the_candidate_and_is_repeatable(self):
        self.assemble()
        source = self.output / "assets" / source_name("0.1.0")
        (self.repository / "untracked-secret.txt").write_text("synthetic")
        (self.repository / "examples/codex/before.toml").write_text("uncommitted edit")
        self.assertEqual(source.read_bytes(), export_source(self.repository, "0.1.0", self.commit))
        verify_source(source, self.repository, "0.1.0", self.commit)

        self.git("add", "examples/codex/before.toml")
        other = self.commit_source()
        with self.assertRaisesRegex(ValueError, "source commit does not match"):
            verify_source(source, self.repository, "0.1.0", other)

    def test_source_rejects_a_mismatched_version_and_missing_demo_input(self):
        with self.assertRaisesRegex(ValueError, "source workspace version does not match"):
            export_source(self.repository, "0.1.1", self.commit)
        self.git("rm", "examples/codex/after.toml")
        self.commit = self.commit_source()
        with self.assertRaisesRegex(ValueError, "required build input: examples/codex/after.toml"):
            self.assemble()
        self.assertFalse(self.output.exists())

    def test_source_guard_rejects_private_roots_in_the_index_and_export(self):
        for root in PRIVATE_ROOTS:
            with self.subTest(root=root), self.assertRaisesRegex(ValueError, "Tracked private root"):
                check_public_path(root)
        path = self.repository / ".idea/local.xml"
        path.parent.mkdir()
        path.write_text("synthetic private data")
        self.git("add", ".idea")
        with self.assertRaisesRegex(ValueError, r"Tracked private root.*\.idea"):
            check_index(self.repository)
        self.commit = self.commit_source()
        with self.assertRaisesRegex(ValueError, r"Tracked private root.*\.idea"):
            self.assemble()
        self.assertFalse(self.output.exists())

    def test_source_guard_preserves_public_docs_and_nested_synthetic_fixtures(self):
        paths = ("docs/installation.md", "examples/.agents/skills/SKILL.md", "examples/skills-lock.json")
        for relative in paths:
            path = self.repository / relative
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text("synthetic public data")
        self.git("add", ".")
        check_index(self.repository)
        self.commit = self.commit_source()
        self.assemble()
        verify_source(self.output / "assets" / source_name("0.1.0"), self.repository, "0.1.0", self.commit)

    def test_assembly_requires_only_the_two_native_linux_artifacts(self):
        darwin = self.incoming / "native-aarch64-apple-darwin"
        darwin.mkdir()
        with self.assertRaisesRegex(ValueError, "only the native Linux build artifacts"):
            self.assemble()
        darwin.rmdir()
        (self.incoming / f"native-{LINUX}").rename(self.incoming.parent / "missing-artifact")
        with self.assertRaisesRegex(ValueError, "only the native Linux build artifacts"):
            self.assemble()
        self.assertFalse(self.output.exists())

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

    def test_assembly_rejects_duplicate_core_components(self):
        document = json.loads(self.sbom.read_bytes())
        document["components"].append({**document["components"][0], "bom-ref": "duplicate-core"})
        self.assertTrue(self.validator.is_valid(document))
        self.sbom.write_text(json.dumps(document))
        with self.assertRaisesRegex(ValueError, "must record zorki-core exactly once"):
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
        self.assertEqual(len(expected), 7)
        self.assertEqual(set((assets / MANIFEST).read_bytes().splitlines()), expected)
        self.assertEqual(set(verified_assets(assets, "0.1.0")), set(assets.iterdir()))

    def test_release_verification_rejects_out_of_manifest_files_even_with_valid_checksums(self):
        self.assemble()
        assets = self.output / "assets"
        original = (assets / MANIFEST).read_bytes()
        for name in ("unreviewed.txt", "zorki-0.1.0-aarch64-apple-darwin.tar.gz"):
            extra = assets / name
            extra.write_bytes(b"synthetic\n")
            with self.assertRaisesRegex(ValueError, "exactly the release payloads"):
                verified_assets(assets, "0.1.0")
            (assets / MANIFEST).write_bytes(original + checksum(extra.name, extra.read_bytes()))
            with self.assertRaisesRegex(ValueError, "exactly the release payloads"):
                verified_assets(assets, "0.1.0")
            extra.unlink()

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
        self.assertEqual(len(tuple(assets.iterdir())), 9)

        legacy = assets / LEGACY_PROVENANCE
        bundle.rename(legacy)
        self.assertIn(legacy, verified_assets(assets, "0.1.0", with_provenance=True))
        bundle.touch()
        with self.assertRaisesRegex(ValueError, "exactly the release payloads"):
            verified_assets(assets, "0.1.0", with_provenance=True)
        legacy.replace(bundle)

        for name in ("zorki-0.1.0-linux-arm64.tar.gz", "zorki-0.1.0-linux-arm64.cdx.json", source_name("0.1.0")):
            attachment = assets / name
            original = attachment.read_bytes()
            with self.subTest(attachment=name, mutation="replacement"):
                attachment.write_bytes(b"synthetic replacement")
                with self.assertRaisesRegex(ValueError, "checksums or manifest entries"):
                    verified_assets(assets, "0.1.0", with_provenance=True)
            with self.subTest(attachment=name, mutation="removal"):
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
        default = formula.split('\n  license "Apache-2.0"', 1)[0]
        linux = formula.split("\n  on_linux do\n", 1)[1].split("\n  end", 1)[0]
        source = assets / source_name("0.1.0")
        digest = hashlib.sha256(source.read_bytes()).hexdigest()
        self.assertEqual([line.strip() for line in default.splitlines() if line.startswith(("  url ", "  sha256 "))], [
            f'url "https://github.com/zorki-labs/zorki/releases/download/v0.1.0/{source.name}"',
            f'sha256 "{digest}"',
        ])
        self.assertEqual(formula.count('depends_on "rust"'), 1)
        self.assertIn('\n  on_macos do\n    depends_on "rust" => :build\n  end\n', formula)
        for arch, platform in (("arm", "linux-arm64"), ("intel", "linux-amd64")):
            with self.subTest(arch=arch):
                arch_block = linux.split(f"    on_{arch} do\n", 1)[1].split("\n    end", 1)[0]
                archive = assets / f"zorki-0.1.0-{platform}.tar.gz"
                digest = hashlib.sha256(archive.read_bytes()).hexdigest()
                self.assertEqual([line.strip() for line in arch_block.splitlines()], [
                    f'url "https://github.com/zorki-labs/zorki/releases/download/v0.1.0/{archive.name}"',
                    f'sha256 "{digest}"',
                ])

    def test_homebrew_checks_system_glibc_before_install_and_asserts_demo_evidence(self):
        self.assemble()
        formula = (self.output / "Formula/zorki.rb").read_text()
        self.assertLess(formula.index("      require_system_glibc\n"), formula.index("bin.install"))
        self.assertIn("system glibc 2.34 or later", formula)
        self.assertIn("unsetenv_others: true", formula)
        test = formula.split("  test do\n", 1)[1].split("\n  end", 1)[0]
        self.assertIn('Utils.safe_popen_read(cli, "--version")', test)
        self.assertIn('Utils.safe_popen_read(cli, "demo")', test)
        self.assertIn(r"\A(?:Zorki · Built-in Skill demo|ZORKI \| Built-in Skill demo)\n", test)
        self.assertIn('(pkgshare/"example/report-format").realpath', test)
        self.assertIn('Utils.safe_popen_read(cli, "inspect", example, "--allow-redirected-output")', test)
        for marker in (
            "CAP-001", "scripts/format.py:2", "No matching direct instruction detected", "Coverage: Complete",
        ):
            self.assertIn(f'assert_match "{marker}", demo', test)
            self.assertIn(f'assert_match "{marker}", report', test)

    def test_homebrew_rejects_an_unresolved_template_placeholder(self):
        self.assemble()
        template = Path(__file__).with_name("zorki.rb.in").read_bytes()
        with mock.patch("release.read_regular", return_value=template + b"${unknown}\n"):
            with self.assertRaisesRegex(ValueError, "unexpected placeholders"):
                formula("0.1.0", self.output / "assets")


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
