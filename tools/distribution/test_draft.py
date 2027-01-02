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
from archive import ROOT
from assets import MANIFEST, PROVENANCE, checksum_manifest, payload_paths, source_name
from draft import create_draft
from github import MAIN_REF, REPOSITORY, release_writer
from provenance import SLSA_PREDICATE_TYPE, SOURCE_PREDICATE_TYPE, source_predicate


VERSION = "0.1.0"
COMMIT = "1" * 40
WORKFLOW_COMMIT = "2" * 40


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
        self.bundle.write_bytes(b'{"bundle":"github-slsa"}\n{"bundle":"zorki-source"}\n')
        self.options = {
            "version": VERSION, "repository": REPOSITORY, "ref": MAIN_REF, "commit": COMMIT,
            "workflow_commit": WORKFLOW_COMMIT,
            "approved_commit": COMMIT, "manifest_digest": hashlib.sha256(manifest.read_bytes()).hexdigest(),
            "release_run": 71, "release_attempt": 2, "ci_evidence": "71:2:13:2:14:1",
        }
        self.draft = {"id": 3, "tag_name": "v0.1.0", "draft": True, "target_commitish": COMMIT}
        self.uploaded = [
            {"name": path.name, "size": path.stat().st_size, "state": "uploaded",
             "digest": "sha256:" + hashlib.sha256(path.read_bytes()).hexdigest()}
            for path in (*self.payloads, manifest, self.bundle)
        ]
        self.statements = {
            SLSA_PREDICATE_TYPE: {
                "predicateType": SLSA_PREDICATE_TYPE,
                "predicate": {"buildDefinition": {"buildType": "https://actions.github.io/buildtypes/workflow/v1"}},
            },
            SOURCE_PREDICATE_TYPE: {
                "predicateType": SOURCE_PREDICATE_TYPE,
                "predicate": source_predicate(VERSION, COMMIT, WORKFLOW_COMMIT, 71, 2),
            },
        }
        self.certificates = {
            predicate_type: {"runInvocationURI": f"https://github.com/{REPOSITORY}/actions/runs/71/attempts/2"}
            for predicate_type in self.statements
        }
        self.run = mock.Mock(side_effect=self.run_command)
        self.read = mock.Mock(side_effect=[[[]], [[self.draft]], [self.uploaded]])
        self.write = mock.Mock(side_effect=[self.draft, *self.uploaded])
        self.review_ci = mock.Mock(side_effect=[(13, 2), (14, 1)])
        verifier = mock.patch("draft.verify_source")
        self.verify_source = verifier.start()
        self.addCleanup(verifier.stop)

    def run_command(self, command):
        if command[0] == "gh":
            return self.verification_result(command[command.index("--predicate-type") + 1])
        return b""

    def verification_result(self, predicate_type):
        return json.dumps([{"verificationResult": {
            "signature": {"certificate": self.certificates[predicate_type]},
            "statement": self.statements[predicate_type],
        }}]).encode()

    def create(self, **overrides):
        return create_draft(self.assets, self.bundle, run=self.run, read=self.read, write=self.write,
                            review_ci=self.review_ci,
                            **{**self.options, **overrides})

    def test_creates_one_draft_with_nine_verified_files(self):
        self.assertEqual(self.create(), 3)
        verify_slsa, verify_source, tag, tag_again = [call.args[0] for call in self.run.call_args_list]
        for verify, predicate_type in ((verify_slsa, SLSA_PREDICATE_TYPE), (verify_source, SOURCE_PREDICATE_TYPE)):
            self.assertEqual(verify[:3], ["gh", "attestation", "verify"])
            self.assertIn(f"{REPOSITORY}/.github/workflows/release.yml", verify)
            self.assertIn("--deny-self-hosted-runners", verify)
            self.assertEqual(verify[verify.index("--source-digest") + 1], WORKFLOW_COMMIT)
            self.assertEqual(verify[verify.index("--source-ref") + 1], MAIN_REF)
            self.assertEqual(verify[verify.index("--format") + 1], "json")
            self.assertEqual(verify[verify.index("--predicate-type") + 1], predicate_type)
        self.assertEqual(verify_slsa[3:6], verify_source[3:6])
        source = Path(verify_source[3]).with_name(source_name(VERSION))
        self.verify_source.assert_called_once_with(source, ROOT, VERSION, COMMIT)
        self.assertEqual(tag, tag_again)
        self.assertIn("--allow-missing", tag)
        self.assertEqual(tag[4], COMMIT)
        self.assertEqual(self.review_ci.call_args_list, [
            mock.call(COMMIT, read=self.read), mock.call(WORKFLOW_COMMIT, read=self.read),
        ])
        create, *uploads = [call.args for call in self.write.call_args_list]
        self.assertEqual(create[0], f"https://api.github.com/repos/{REPOSITORY}/releases")
        self.assertTrue(json.loads(create[1])["draft"])
        self.assertEqual(json.loads(create[1])["target_commitish"], COMMIT)
        self.assertEqual(len(uploads), 9)
        for upload, expected in zip(uploads, self.uploaded):
            self.assertEqual(upload[0], f"https://uploads.github.com/repos/{REPOSITORY}/releases/3/assets?name={expected['name']}")
            self.assertEqual("sha256:" + hashlib.sha256(upload[1]).hexdigest(), expected["digest"])

    def test_uses_the_verified_existing_tag_without_sending_a_target_commitish(self):
        self.draft["target_commitish"] = "main"
        tagged = (COMMIT + "\n").encode("ascii")
        self.run.side_effect = [
            self.verification_result(SLSA_PREDICATE_TYPE), self.verification_result(SOURCE_PREDICATE_TYPE),
            tagged, tagged, tagged,
        ]
        self.assertEqual(self.create(), 3)
        request = json.loads(self.write.call_args_list[0].args[1])
        self.assertNotIn("target_commitish", request)
        before, after_create, after_upload = [call.args[0] for call in self.run.call_args_list[2:]]
        self.assertIn("--allow-missing", before)
        self.assertNotIn("--allow-missing", after_create)
        self.assertEqual(after_create, after_upload)

    def test_stops_before_uploading_if_the_existing_tag_disappears_during_creation(self):
        self.run.side_effect = [
            self.verification_result(SLSA_PREDICATE_TYPE), self.verification_result(SOURCE_PREDICATE_TYPE),
            (COMMIT + "\n").encode("ascii"), subprocess.CalledProcessError(1, ["sh", "check_tag.sh"]),
        ]
        with self.assertRaisesRegex(ValueError, "Inspect GitHub before retrying"):
            self.create()
        self.write.assert_called_once()

    def test_rejects_a_signed_archive_from_a_different_source_commit_before_writing(self):
        self.verify_source.side_effect = ValueError("Source archive root or source commit does not match the candidate.")
        with self.assertRaisesRegex(ValueError, "source commit does not match"):
            self.create()
        self.assertEqual(self.run.call_count, 2)
        self.read.assert_not_called()
        self.write.assert_not_called()

    def test_rejects_provenance_without_the_approved_source_and_workflow_commits(self):
        predicate = self.statements[SOURCE_PREDICATE_TYPE]["predicate"]
        for field, value in (
            ("sourceCommit", WORKFLOW_COMMIT), ("workflowCommit", COMMIT), ("version", "0.1.1"),
        ):
            with self.subTest(field=field), mock.patch.dict(predicate, {field: value}):
                with self.assertRaisesRegex(ValueError, "Verified provenance"):
                    self.create()
        del predicate["sourceCommit"]
        with self.assertRaisesRegex(ValueError, "Verified provenance"):
            self.create()
        self.verify_source.assert_not_called()
        self.read.assert_not_called()
        self.write.assert_not_called()

    def test_requires_the_certificate_to_match_the_release_run_and_attempt(self):
        for predicate_type, certificate in (
            (SLSA_PREDICATE_TYPE, {"runInvocationURI": f"https://github.com/{REPOSITORY}/actions/runs/72/attempts/2"}),
            (SOURCE_PREDICATE_TYPE, {"runInvocationURI": f"https://github.com/{REPOSITORY}/actions/runs/71/attempts/1"}),
            (SOURCE_PREDICATE_TYPE, {}),
        ):
            with self.subTest(certificate=certificate), mock.patch.dict(self.certificates, {predicate_type: certificate}):
                with self.assertRaisesRegex(ValueError, "certificate run invocation"):
                    self.create()
        self.verify_source.assert_not_called()
        self.read.assert_not_called()
        self.write.assert_not_called()

    def test_requires_the_predicate_invocation_to_match_the_certificate(self):
        self.statements[SOURCE_PREDICATE_TYPE]["predicate"]["invocationId"] = (
            f"https://github.com/{REPOSITORY}/actions/runs/71/attempts/1"
        )
        with self.assertRaisesRegex(ValueError, "Verified provenance"):
            self.create()
        self.verify_source.assert_not_called()
        self.write.assert_not_called()

    def test_rejects_two_records_without_the_required_source_attestation(self):
        self.bundle.write_bytes(b'{"bundle":"github-slsa"}\n{"bundle":"unrelated"}\n')
        self.run.side_effect = [self.verification_result(SLSA_PREDICATE_TYPE), b"[]"]
        with self.assertRaisesRegex(ValueError, "certificate run invocation"):
            self.create()
        self.verify_source.assert_not_called()
        self.write.assert_not_called()

    def test_rejects_a_bundle_without_exactly_two_json_object_records(self):
        first, second = self.bundle.read_bytes().splitlines()
        third = b'{"bundle":"unrelated"}'
        for records in ((first,), (first, second, third), (first, second + b" " + third), (first, b"[]")):
            with self.subTest(records=records):
                self.bundle.write_bytes(b"\n".join(records) + b"\n")
                with self.assertRaisesRegex(ValueError, "exactly two JSON object records"):
                    self.create()
        self.run.assert_not_called()
        self.write.assert_not_called()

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
        verified = [self.verification_result(predicate_type) for predicate_type in self.statements]
        for lookup, commands in (
            (mock.Mock(), [subprocess.CalledProcessError(1, ["gh", "attestation"])]),
            (mock.Mock(side_effect=api_error), verified),
            (mock.Mock(return_value=[[]]), [*verified, subprocess.CalledProcessError(1, ["sh"])]),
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
        for attempts, commits in (
            ([(13, 3), (14, 1)], (COMMIT, WORKFLOW_COMMIT)),
            ([(13, 2), (14, 2)], (COMMIT, WORKFLOW_COMMIT)),
            ([(13, 2), ValueError("the latest workflow CI attempt failed")], (COMMIT, WORKFLOW_COMMIT)),
            ([ValueError("the latest source CI attempt failed")], (COMMIT,)),
        ):
            with self.subTest(attempts=attempts):
                self.read = mock.Mock(return_value=[[]])
                self.review_ci = mock.Mock(side_effect=attempts)
                with self.assertRaises(ValueError):
                    self.create()
                self.assertEqual(self.review_ci.call_args_list, [mock.call(sha, read=self.read) for sha in commits])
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
                self.review_ci.reset_mock(side_effect=True)
                self.review_ci.side_effect = [(13, 2), (14, 1)]
                with self.assertRaisesRegex(ValueError, "Inspect GitHub before retrying"):
                    self.create()
                self.assertEqual(self.write.call_count, 10)

    def test_stops_on_the_first_failed_http_write(self):
        for successful in ([], [self.draft, self.uploaded[0]]):
            with self.subTest(previous_writes=len(successful)):
                self.write = mock.Mock(side_effect=[*successful, URLError("synthetic transport failure")])
                self.read = mock.Mock(return_value=[[]])
                self.review_ci.reset_mock(side_effect=True)
                self.review_ci.side_effect = [(13, 2), (14, 1)]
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
