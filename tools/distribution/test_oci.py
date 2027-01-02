"""Verify release archive selection and isolation of the OCI build context."""

import csv
import hashlib
import json
from pathlib import Path
import subprocess
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

import oci
from oci import NOTICES, stage
from test_archive import ELF, HEADERS, LINUX, PACKAGE, write_fixture_archive


class OciStagingTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.archive = self.root / f"{PACKAGE}.tar.gz"
        self.extracted = self.root / "extracted"
        self.context = self.root / "context"

    def stage_arm64(self, digest):
        return stage(
            self.archive, "arm64", "0.1.0", self.extracted, self.context, reviewed_sha256=digest,
        )

    def test_only_verified_executable_and_notices_enter_the_context(self):
        write_fixture_archive(self.archive)
        with patch("linux_abi.check_linux_abi") as abi:
            binary, checksums = self.stage_arm64(sha256(self.archive))
        abi.assert_called_once_with(ELF, LINUX)
        self.assertEqual(binary.read_bytes(), ELF)
        self.assertEqual(
            {path.relative_to(self.context).as_posix()
             for path in self.context.rglob("*") if path.is_file()},
            {"arm64/zorki", *(f"arm64/notices/{name}" for name in NOTICES)},
        )
        self.assertIn(
            f"{hashlib.sha256(ELF).hexdigest()}  /usr/local/bin/zorki\n".encode(), checksums,
        )

    def test_rejects_wrong_platform_or_version_before_creating_context(self):
        for arch, version in (("amd64", "0.1.0"), ("arm64", "0.1.1")):
            with self.subTest(arch=arch, version=version):
                with self.assertRaisesRegex(ValueError, "Expected a zorki-"):
                    stage(
                        self.archive, arch, version, self.extracted, self.context,
                        reviewed_sha256="0" * 64,
                    )
        self.assertFalse(self.context.exists())

    def test_rejects_bad_checksum_before_creating_context(self):
        write_fixture_archive(self.archive)
        digest = sha256(self.archive)
        self.archive.write_bytes(b"corrupted archive")
        with self.assertRaisesRegex(ValueError, "SHA-256"):
            self.stage_arm64(digest)
        self.assertFalse(self.context.exists())

    def test_rejects_different_same_version_archive_with_its_own_valid_checksum(self):
        write_fixture_archive(self.archive)
        digest = sha256(self.archive)
        write_fixture_archive(self.archive, contents=b"synthetic other revision\n")
        with self.assertRaisesRegex(ValueError, "does not match the reviewed manifest"):
            self.stage_arm64(digest)
        self.assertFalse(self.extracted.exists())
        self.assertFalse(self.context.exists())

    def test_rejects_an_amd64_binary_in_a_checksummed_arm64_archive(self):
        write_fixture_archive(self.archive, executable=HEADERS["x86_64-unknown-linux-gnu"])
        with self.assertRaisesRegex(ValueError, "executable format or architecture"):
            self.stage_arm64(sha256(self.archive))
        self.assertFalse(self.context.exists())


def sha256(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


class OciApprovalTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.manifest = self.root / "approved.json"
        self.commit = "1" * 40
        self.version = "0.1.0"
        self.inputs = {
            "version": self.version, "sourceCommit": self.commit,
            "archives": {f"zorki-0.1.0-linux-{arch}.tar.gz": "2" * 64 for arch in oci.TARGETS},
        }
        self.manifest.write_text(json.dumps(self.inputs))

    def reviewed(self, *, digest=None, source=None):
        return oci.reviewed_archives(
            self.manifest, digest or sha256(self.manifest), self.version, source or self.commit,
        )

    def test_manifest_digest_covers_both_archives_and_the_source_commit(self):
        self.assertEqual(self.reviewed(), self.inputs["archives"])
        reviewed_sha = sha256(self.manifest)
        self.inputs["archives"]["zorki-0.1.0-linux-arm64.tar.gz"] = "3" * 64
        self.manifest.write_text(json.dumps(self.inputs))
        with self.assertRaisesRegex(ValueError, "does not match the reviewed candidate"):
            self.reviewed(digest=reviewed_sha)
        with self.assertRaisesRegex(ValueError, "reviewed version and source commit"):
            self.reviewed(source="4" * 40)

    def test_manifest_requires_both_archives_without_duplicates(self):
        del self.inputs["archives"]["zorki-0.1.0-linux-amd64.tar.gz"]
        self.manifest.write_text(json.dumps(self.inputs))
        with self.assertRaisesRegex(ValueError, "both Linux release archives"):
            self.reviewed()
        self.manifest.write_text(json.dumps(self.inputs).replace(
            '"archives":', '"archives": {}, "archives":',
        ))
        with self.assertRaisesRegex(ValueError, "Repeated field"):
            self.reviewed()

    def test_final_tag_is_set_only_after_verification_and_candidate_is_removed(self):
        args = SimpleNamespace(
            manifest=self.manifest, manifest_sha256=sha256(self.manifest), version=self.version,
            source_commit=self.commit, amd64=self.root / "amd64", arm64=self.root / "arm64",
            tag="zorki:review", samples=0,
        )
        for error in (None, ValueError("synthetic runtime failure")):
            with self.subTest(error=error), tempfile.TemporaryDirectory() as work:
                work = Path(work)
                (work / "context").mkdir()
                calls = []

                def verify_candidate(_, __, candidate, outputs):
                    self.assertEqual(set(outputs), set(oci.TARGETS))
                    calls.append(("verified", candidate))
                    if error is not None:
                        raise error

                def docker(command, **_):
                    calls.append(command)

                with patch("oci.check_docker_api"), patch("oci.stage", return_value=(None, b"")), \
                        patch("oci.test_candidate", side_effect=verify_candidate), \
                        patch("oci.subprocess.run", side_effect=docker):
                    if error is None:
                        oci.build_and_test(args, work)
                    else:
                        with self.assertRaisesRegex(ValueError, "synthetic runtime failure"):
                            oci.build_and_test(args, work)

                build, verification, *remaining = calls
                candidate = build[build.index("--tag") + 1]
                self.assertNotEqual(candidate, args.tag)
                self.assertEqual(verification, ("verified", candidate))
                self.assertEqual(remaining[-1], ["docker", "image", "rm", candidate])
                expected_tags = [["docker", "image", "tag", "--", candidate, args.tag]] if error is None else []
                self.assertEqual(remaining[:-1], expected_tags)


class OciDockerTests(unittest.TestCase):
    def test_requires_platform_inspect_api_on_both_client_and_server(self):
        for client, default, server, accepted in (
            ("1.49", "1.50", "1.50", True),
            ("1.48", "1.50", "1.50", False),
            ("1.49", "1.50", "1.48", False),
            ("1.49", "1.48", "1.50", False),
            ("1.50", "1.50", "unknown", False),
        ):
            version = {"Client": {"ApiVersion": client, "DefaultAPIVersion": default},
                       "Server": {"ApiVersion": server}}
            with self.subTest(client=client, default=default, server=server), patch(
                "oci.subprocess.check_output", return_value=json.dumps(version).encode(),
            ) as docker:
                if accepted:
                    oci.check_docker_api()
                else:
                    with self.assertRaisesRegex(ValueError, "API 1.49"):
                        oci.check_docker_api()
                docker.assert_called_once_with(["docker", "version", "--format", "{{json .}}"])

    def test_run_uses_noncreating_readonly_binds_for_both_mounts(self):
        fixture = Path('/synthetic workspace, "quoted"')
        binary = Path("/synthetic archive/zorki")
        with patch("oci.subprocess.run", return_value=subprocess.CompletedProcess([], 0)) as docker:
            oci.run_image("arm64", "zorki:review", fixture=fixture, binary=binary)
        command = docker.call_args.args[0]
        self.assertNotIn("-v", command)
        self.assertEqual(
            [next(csv.reader([command[index + 1]]))
             for index, option in enumerate(command) if option == "--mount"],
            [["type=bind", f"source={fixture}", "target=/workspace", "readonly"],
             ["type=bind", f"source={binary}", "target=/verified-zorki", "readonly"]],
        )
