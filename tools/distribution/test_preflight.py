"""Verify exact main CI attempts using synthetic GitHub responses."""

import subprocess
import sys
import unittest
from unittest import mock

sys.dont_write_bytecode = True
from github import MAIN_REF, REPOSITORY, get_json
from preflight import check_inputs, main_ci


COMMIT = "1" * 40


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
        candidate = ("0.1.0", REPOSITORY, MAIN_REF, COMMIT)
        check_inputs(*candidate, draft=False, approved_commit="", manifest="", formula="")
        check_inputs(*candidate, draft=True, approved_commit=COMMIT, manifest="2" * 64, formula="3" * 64)
        for approval in (
            {"approved_commit": "2" * 40, "manifest": "2" * 64, "formula": "3" * 64},
            {"approved_commit": COMMIT, "manifest": "2" * 64, "formula": ""},
        ):
            with self.subTest(approval=approval), self.assertRaises(ValueError):
                check_inputs(*candidate, draft=True, **approval)


if __name__ == "__main__":
    unittest.main()
