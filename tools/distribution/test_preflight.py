"""Verify exact main CI attempts using synthetic GitHub responses."""

import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

sys.dont_write_bytecode = True
from github import MAIN_REF, REPOSITORY, get_json
from preflight import check_inputs, main, main_ci, release_ci


COMMIT = "1" * 40
WORKFLOW_COMMIT = "2" * 40


class PreflightTests(unittest.TestCase):
    def setUp(self):
        self.run = {
            "id": 13, "run_attempt": 2, "head_sha": COMMIT, "head_branch": "main",
            "event": "push", "path": ".github/workflows/ci.yml@main",
            "status": "completed", "conclusion": "success",
        }
        self.job = {
            "name": "All checks passed", "run_id": 13, "head_sha": COMMIT,
            "status": "completed", "conclusion": "success",
        }

    def api(self, *, runs=None, jobs=None, latest=None):
        return mock.Mock(side_effect=[
            [{"total_count": 1, "workflow_runs": [self.run]}] if runs is None else runs,
            [{"total_count": 2, "jobs": [{"name": "Lint"}]}, {"total_count": 2, "jobs": [self.job]}]
            if jobs is None else jobs,
            self.run if latest is None else latest,
        ])

    def test_selects_current_attempt_and_reads_every_page(self):
        read = self.api()
        self.assertEqual(main_ci(COMMIT, read=read), (13, 2))
        runs, jobs, current = read.call_args_list
        self.assertIn(f"branch=main&event=push&head_sha={COMMIT}", runs.args[0])
        self.assertTrue(runs.kwargs["paginate"])
        self.assertTrue(jobs.kwargs["paginate"])
        self.assertIn("/runs/13/attempts/2/jobs", jobs.args[0])
        self.assertTrue(current.args[0].endswith("/runs/13"))

    def test_rejects_mismatched_failed_or_unfinished_runs(self):
        for field, value in (
            ("event", "pull_request"), ("head_branch", "review"),
            ("status", "in_progress"), ("conclusion", "failure"), ("head_sha", "2" * 40),
        ):
            with self.subTest(field=field):
                read = self.api(runs=[{"total_count": 1, "workflow_runs": [{**self.run, field: value}]}])
                with self.assertRaisesRegex(ValueError, "successful CI push"):
                    main_ci(COMMIT, read=read)
                self.assertEqual(read.call_count, 1)

    def test_rejects_missing_ambiguous_and_incomplete_run_lists(self):
        for count, runs in ((0, []), (2, [self.run, self.run]), (3, [self.run])):
            with self.subTest(count=count):
                with self.assertRaises(ValueError):
                    main_ci(COMMIT, read=self.api(runs=[{"total_count": count, "workflow_runs": runs}]))

    def test_rejects_failed_wrong_attempt_or_ambiguous_aggregate_results(self):
        for jobs in (
            [], [self.job, self.job], [{**self.job, "run_attempt": 1}],
            [{**self.job, "conclusion": "failure"}],
        ):
            with self.subTest(jobs=jobs):
                read = self.api(jobs=[{"total_count": len(jobs), "jobs": jobs}])
                with self.assertRaisesRegex(ValueError, "attempt"):
                    main_ci(COMMIT, read=read)

    def test_rejects_an_attempt_superseded_during_lookup(self):
        with self.assertRaisesRegex(ValueError, "changed during review"):
            main_ci(COMMIT, read=self.api(latest={**self.run, "run_attempt": 3, "conclusion": "failure"}))

    def test_api_errors_propagate(self):
        read = mock.Mock(side_effect=subprocess.CalledProcessError(1, ["gh", "api"]))
        with self.assertRaises(subprocess.CalledProcessError):
            main_ci(COMMIT, read=read)
        run = mock.Mock(return_value=b"[[]]")
        self.assertEqual(get_json("repos/test/repo/releases", paginate=True, run=run), [[]])
        run.assert_called_once_with(["gh", "api", "--method", "GET", "--paginate", "--slurp", "repos/test/repo/releases"])

    def test_candidate_inputs_and_draft_approval(self):
        scope = ("0.1.0", REPOSITORY, MAIN_REF, WORKFLOW_COMMIT)
        self.assertEqual(check_inputs(*scope, draft=False, candidate="", manifest="", formula=""), WORKFLOW_COMMIT)
        self.assertEqual(check_inputs(*scope, draft=False, candidate=COMMIT, manifest="", formula=""), COMMIT)
        self.assertEqual(check_inputs(*scope, draft=True, candidate=COMMIT, manifest="2" * 64, formula="3" * 64), COMMIT)
        for approval in (
            {"candidate": "", "manifest": "2" * 64, "formula": "3" * 64},
            {"candidate": COMMIT[:7], "manifest": "2" * 64, "formula": "3" * 64},
            {"candidate": COMMIT, "manifest": "2" * 64, "formula": ""},
        ):
            with self.subTest(approval=approval), self.assertRaises(ValueError):
                check_inputs(*scope, draft=True, **approval)
        with self.assertRaisesRegex(ValueError, "main ref"):
            check_inputs("0.1.0", REPOSITORY, "refs/tags/v0.1.0", WORKFLOW_COMMIT,
                         draft=False, candidate=COMMIT, manifest="", formula="")

    def test_preflight_publishes_the_selected_source_sha_and_ci_attempt(self):
        env = {
            "RELEASE_VERSION": "0.1.0", "GITHUB_SHA": WORKFLOW_COMMIT, "GITHUB_REPOSITORY": REPOSITORY,
            "GITHUB_REF": MAIN_REF, "PREPARE_DRAFT": "false", "CANDIDATE_SHA": COMMIT,
            "GITHUB_RUN_ID": "71", "GITHUB_RUN_ATTEMPT": "2",
        }
        with tempfile.TemporaryDirectory() as temporary, mock.patch.dict(os.environ, env, clear=True):
            output, summary = Path(temporary) / "output", Path(temporary) / "summary"
            argv = ["preflight.py", "--github-output", str(output), "--summary", str(summary)]
            with (
                mock.patch.object(sys, "argv", argv),
                mock.patch("preflight.verify_checkout") as verify,
                mock.patch("preflight.release_ci", return_value=((13, 2), (14, 1))) as review,
                mock.patch("sys.stdout"),
            ):
                main()
            self.assertEqual(output.read_text(), f"source_sha={COMMIT}\nci_evidence=71:2:13:2:14:1\n")
            self.assertIn(WORKFLOW_COMMIT, summary.read_text())
            self.assertIn(COMMIT, summary.read_text())
            self.assertEqual(verify.call_args.args[1:], ("0.1.0", COMMIT))
            self.assertEqual(verify.call_args.kwargs, {"workflow_commit": WORKFLOW_COMMIT})
            review.assert_called_once_with(COMMIT, WORKFLOW_COMMIT)

    def test_release_ci_requires_the_workflow_commit_to_pass_even_if_source_ci_passed(self):
        read = mock.Mock()
        review = mock.Mock(side_effect=[(13, 2), ValueError("All checks passed failed.")])
        with self.assertRaisesRegex(ValueError, "Workflow commit CI did not pass"):
            release_ci(COMMIT, WORKFLOW_COMMIT, read=read, review=review)
        self.assertEqual(review.call_args_list, [mock.call(COMMIT, read=read), mock.call(WORKFLOW_COMMIT, read=read)])

    def test_release_ci_uses_one_lookup_when_workflow_and_source_match(self):
        read = mock.Mock()
        review = mock.Mock(return_value=(13, 2))
        self.assertEqual(release_ci(COMMIT, COMMIT, read=read, review=review), ((13, 2), (13, 2)))
        review.assert_called_once_with(COMMIT, read=read)


if __name__ == "__main__":
    unittest.main()
