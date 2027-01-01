"""Exercise draft creation without a real GitHub writer."""

import hashlib
import io
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest import mock
from urllib.error import HTTPError, URLError
from urllib.request import HTTPSHandler, ProxyHandler, build_opener
from urllib.response import addinfourl
from email.message import Message

sys.dont_write_bytecode = True
from assets import MANIFEST, PROVENANCE, checksum_manifest, payload_paths
from draft import create_draft
from github import MAIN_REF, REPOSITORY, release_writer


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
            "release_run": 71, "release_attempt": 2, "ci_evidence": "71:2:13:2",
        }
        self.draft = {"id": 3, "tag_name": "v0.1.0", "draft": True, "target_commitish": COMMIT}
        self.uploaded = [
            {"name": path.name, "size": path.stat().st_size, "state": "uploaded",
             "digest": "sha256:" + hashlib.sha256(path.read_bytes()).hexdigest()}
            for path in (*self.payloads, manifest, self.bundle)
        ]
        self.run = mock.Mock(return_value=b"")
        self.read = mock.Mock(side_effect=[[[]], [[self.draft]], [self.uploaded]])
        self.write = mock.Mock(side_effect=[self.draft, *self.uploaded])
        self.review_ci = mock.Mock(return_value=(13, 2))

    def create(self, **overrides):
        return create_draft(self.assets, self.bundle, run=self.run, read=self.read, write=self.write,
                            review_ci=self.review_ci,
                            **{**self.options, **overrides})

    def test_creates_one_draft_with_nine_verified_files(self):
        self.assertEqual(self.create(), 3)
        verify, tag, tag_again = [call.args[0] for call in self.run.call_args_list]
        self.assertEqual(verify[:3], ["gh", "attestation", "verify"])
        self.assertIn(f"{REPOSITORY}/.github/workflows/release.yml", verify)
        self.assertIn("--deny-self-hosted-runners", verify)
        self.assertEqual(verify[verify.index("--source-digest") + 1], COMMIT)
        self.assertEqual(verify[verify.index("--source-ref") + 1], MAIN_REF)
        self.assertEqual(tag, tag_again)
        self.assertIn("--allow-missing", tag)
        self.review_ci.assert_called_once_with(COMMIT, read=self.read)
        create, *uploads = [call.args for call in self.write.call_args_list]
        self.assertEqual(create[0], f"https://api.github.com/repos/{REPOSITORY}/releases")
        self.assertTrue(json.loads(create[1])["draft"])
        self.assertEqual(json.loads(create[1])["target_commitish"], COMMIT)
        self.assertEqual(len(uploads), 9)
        for upload, expected in zip(uploads, self.uploaded):
            self.assertEqual(upload[0], f"https://uploads.github.com/repos/{REPOSITORY}/releases/3/assets?name={expected['name']}")
            self.assertEqual("sha256:" + hashlib.sha256(upload[1]).hexdigest(), expected["digest"])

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
        self.write.assert_not_called()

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
                self.write.assert_not_called()

    def test_rejects_existing_draft_on_a_later_page(self):
        self.read = mock.Mock(return_value=[[], [self.draft]])
        with self.assertRaisesRegex(ValueError, "already exists"):
            self.create()
        self.write.assert_not_called()

    def test_rejects_stale_preflight_on_a_release_job_rerun(self):
        with self.assertRaisesRegex(ValueError, "this release attempt"):
            self.create(release_attempt=3)
        self.run.assert_not_called()
        self.write.assert_not_called()

    def test_checks_current_ci_at_the_write_boundary(self):
        for result in ((13, 3), ValueError("the latest CI attempt failed")):
            with self.subTest(result=result):
                self.read = mock.Mock(return_value=[[]])
                self.review_ci = mock.Mock(side_effect=[result])
                with self.assertRaises(ValueError):
                    self.create()
                self.review_ci.assert_called_once_with(COMMIT, read=self.read)
                self.write.assert_not_called()

    def test_reports_partial_or_changed_upload_without_a_second_write(self):
        for uploaded in (
            self.uploaded[:-1],
            [{**self.uploaded[0], "state": "starter"}, *self.uploaded[1:]],
            [{**self.uploaded[0], "digest": "sha256:" + "0" * 64}, *self.uploaded[1:]],
        ):
            with self.subTest(uploaded=uploaded[0]):
                self.run.reset_mock()
                self.write = mock.Mock(side_effect=[self.draft, *self.uploaded])
                self.read = mock.Mock(side_effect=[[[]], [[self.draft]], [uploaded]])
                with self.assertRaisesRegex(ValueError, "Inspect GitHub before retrying"):
                    self.create()
                self.assertEqual(self.write.call_count, 10)

    def test_stops_on_the_first_failed_http_write(self):
        for successful in ([], [self.draft, self.uploaded[0]]):
            with self.subTest(previous_writes=len(successful)):
                self.write = mock.Mock(side_effect=[*successful, URLError("synthetic transport failure")])
                self.read = mock.Mock(return_value=[[]])
                with self.assertRaisesRegex(ValueError, "Inspect GitHub before retrying"):
                    self.create()
                self.assertEqual(self.write.call_count, len(successful) + 1)

    def test_http_transport_never_retries_or_redirects_a_post(self):
        requests = []

        class FakeHTTPS(HTTPSHandler):
            def https_open(self, request):
                requests.append(request)
                if isinstance(result, URLError):
                    raise result
                headers = Message()
                headers["Location"] = "https://uploads.github.com/another"
                response = addinfourl(io.BytesIO(b"{}"), headers, request.full_url, result)
                response.msg = "synthetic failure"
                return response

        for result in (302, 307, 502, URLError("synthetic connection failure")):
            with self.subTest(result=result), mock.patch(
                "github.build_opener",
                side_effect=lambda *handlers: build_opener(ProxyHandler({}), FakeHTTPS(), *handlers),
            ):
                requests.clear()
                post = release_writer("synthetic-token")
                with self.assertRaises(URLError if isinstance(result, URLError) else HTTPError):
                    post("https://example.invalid/test", b"test", "application/octet-stream")
                self.assertEqual(len(requests), 1)
                self.assertEqual(requests[0].get_method(), "POST")


if __name__ == "__main__":
    unittest.main()
