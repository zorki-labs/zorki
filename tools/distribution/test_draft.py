"""Exercise draft creation without a real GitHub writer."""

import hashlib
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

sys.dont_write_bytecode = True
from assets import MANIFEST, PROVENANCE, checksum_manifest, payload_paths
from draft import create_draft
from github import MAIN_REF, REPOSITORY


VERSION = "0.1.0"
COMMIT = "1" * 40


class DraftTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        root = Path(temporary.name)
        self.assets = root / "assets"
        self.assets.mkdir()
        self.payloads = payload_paths(self.assets, VERSION)
        for path in self.payloads:
            path.write_text(path.name)
        manifest = self.assets / MANIFEST
        manifest.write_bytes(checksum_manifest(self.payloads))
        self.bundle = root / PROVENANCE
        self.bundle.write_bytes(b"synthetic bundle")
        self.options = {
            "version": VERSION, "repository": REPOSITORY, "ref": MAIN_REF, "commit": COMMIT,
            "approved_commit": COMMIT, "manifest_digest": hashlib.sha256(manifest.read_bytes()).hexdigest(),
        }
        self.draft = {"id": 3, "tag_name": "v0.1.0", "draft": True, "target_commitish": COMMIT}
        self.uploaded = [
            {"name": path.name, "size": path.stat().st_size, "state": "uploaded",
             "digest": "sha256:" + hashlib.sha256(path.read_bytes()).hexdigest()}
            for path in (*self.payloads, manifest, self.bundle)
        ]
        self.run = mock.Mock(return_value=b"")
        self.read = mock.Mock(side_effect=[[[]], [[self.draft]], [self.uploaded]])

    def create(self, **overrides):
        return create_draft(self.assets, self.bundle, run=self.run, read=self.read,
                            **{**self.options, **overrides})

    def writes(self):
        return [call.args[0] for call in self.run.call_args_list if call.args[0][:3] == ["gh", "release", "create"]]

    def test_creates_one_draft_with_nine_verified_files(self):
        self.assertEqual(self.create(), 3)
        verify, tag, upload, tag_again = [call.args[0] for call in self.run.call_args_list]
        self.assertEqual(verify[:3], ["gh", "attestation", "verify"])
        self.assertIn(f"{REPOSITORY}/.github/workflows/release.yml", verify)
        self.assertIn("--deny-self-hosted-runners", verify)
        self.assertEqual(verify[verify.index("--source-digest") + 1], COMMIT)
        self.assertEqual(verify[verify.index("--source-ref") + 1], MAIN_REF)
        self.assertEqual(tag, tag_again)
        self.assertIn("--allow-missing", tag)
        self.assertIn("--draft", upload)
        self.assertEqual(upload[upload.index("--target") + 1], COMMIT)
        self.assertEqual([Path(path).name for path in upload[4:upload.index("--repo")]],
                         [asset["name"] for asset in self.uploaded])
        self.assertEqual(len(self.uploaded), 9)

    def test_rejects_unreviewed_or_unexpected_files_before_writing(self):
        for overrides in ({"approved_commit": "2" * 40}, {"manifest_digest": "0" * 64}):
            with self.subTest(overrides=overrides), self.assertRaises(ValueError):
                self.create(**overrides)
        (self.assets / "extra").write_text("extra")
        with self.assertRaisesRegex(ValueError, "exactly"):
            self.create()
        (self.assets / "extra").unlink()
        self.payloads[0].write_text("changed")
        with self.assertRaisesRegex(ValueError, "checksums"):
            self.create()
        self.assertEqual(self.writes(), [])

    def test_rejects_missing_bundle_failed_attestation_failed_lookup_and_conflicting_tag(self):
        contents = self.bundle.read_bytes()
        self.bundle.unlink()
        with self.assertRaises(FileNotFoundError):
            self.create()
        self.bundle.write_bytes(contents)
        api_error = subprocess.CalledProcessError(1, ["gh", "api"])
        for lookup, commands in (
            (mock.Mock(), [subprocess.CalledProcessError(1, ["gh", "attestation"])]),
            (mock.Mock(side_effect=api_error), [b""]),
            (mock.Mock(return_value=[[]]), [b"", subprocess.CalledProcessError(1, ["sh"])]),
        ):
            with self.subTest(commands=commands):
                self.read = lookup
                self.run = mock.Mock(side_effect=commands)
                with self.assertRaises(subprocess.CalledProcessError):
                    self.create()
                self.assertEqual(self.writes(), [])

    def test_rejects_existing_draft_on_a_later_page(self):
        self.read = mock.Mock(return_value=[[], [self.draft]])
        with self.assertRaisesRegex(ValueError, "already exists"):
            self.create()
        self.assertEqual(self.writes(), [])

    def test_reports_partial_or_changed_upload_without_a_second_write(self):
        for uploaded in (
            self.uploaded[:-1],
            [{**self.uploaded[0], "state": "starter"}, *self.uploaded[1:]],
            [{**self.uploaded[0], "digest": "sha256:" + "0" * 64}, *self.uploaded[1:]],
        ):
            with self.subTest(uploaded=uploaded[0]):
                self.run.reset_mock()
                self.read = mock.Mock(side_effect=[[[]], [[self.draft]], [uploaded]])
                with self.assertRaisesRegex(ValueError, "Inspect GitHub before retrying"):
                    self.create()
                self.assertEqual(len(self.writes()), 1)

    def test_reports_a_failed_create_without_retrying(self):
        self.run = mock.Mock(side_effect=[b"", b"", subprocess.CalledProcessError(1, ["gh", "release", "create"])])
        with self.assertRaisesRegex(ValueError, "Inspect GitHub before retrying"):
            self.create()
        self.assertEqual(len(self.writes()), 1)


if __name__ == "__main__":
    unittest.main()
