#!/usr/bin/env python3
"""Verify that release preparation starts from a checked main commit."""

import argparse
import os
from pathlib import Path
import subprocess

from archive import ROOT
from assets import SHA256, STABLE_VERSION
from github import FULL_SHA, MAIN_REF, REPOSITORY, get_json, paged_records, require_main_scope


def check_inputs(version, repository, ref, workflow_commit, *, draft, candidate, manifest, formula):
    require_main_scope(repository, ref, workflow_commit)
    if not STABLE_VERSION.fullmatch(version):
        raise ValueError("Use a stable Cargo version such as 0.1.0.")
    if candidate and not FULL_SHA.fullmatch(candidate):
        raise ValueError("Enter the full SHA of the candidate source commit.")
    if draft:
        if not candidate:
            raise ValueError("Draft preparation requires the full approved source SHA.")
        if not SHA256.fullmatch(manifest) or not SHA256.fullmatch(formula):
            raise ValueError("Draft preparation requires both reviewed SHA-256 digests.")
    return candidate or workflow_commit


def verify_checkout(repository, version, commit, *, workflow_commit):
    from source import check_version, git

    if git(repository, "rev-parse", "HEAD").decode("ascii").strip() != workflow_commit:
        raise ValueError("The checked-out commit does not match the workflow SHA.")
    if git(repository, "cat-file", "-t", commit) != b"commit\n":
        raise ValueError("The source SHA must identify a commit.")
    try:
        git(repository, "merge-base", "--is-ancestor", commit, workflow_commit)
    except subprocess.CalledProcessError as error:
        if error.returncode == 1:
            raise ValueError("The source commit is outside the main history of this workflow run.") from error
        raise
    names = ("Cargo.toml", "Cargo.lock", "crates/zorki/Cargo.toml", "crates/zorki-core/Cargo.toml")
    check_version({name: git(repository, "show", f"{commit}:{name}") for name in names}, version)


def require_tag_for_changed_workflows(repository, version, commit, *, run=subprocess.check_output):
    from source import git

    # GitHub requires workflow-write permission to draft an untagged commit with different workflows.
    if git(repository, "diff", "--name-only", "refs/remotes/origin/main", commit, "--", ".github/workflows/"):
        tag = f"v{version}"
        tagged = run([
            "sh", str(repository / "tools/distribution/check_tag.sh"), "--allow-missing",
            tag, commit, f"https://github.com/{REPOSITORY}.git",
        ]).decode("ascii").strip()
        if tagged != commit:
            raise ValueError(f"Create and verify the remote tag {tag} at {commit} before preparing a draft. "
                             "The selected source has different GitHub Actions workflows from main.")


def is_main_ci_run(run, expected):
    paths = (".github/workflows/ci.yml", ".github/workflows/ci.yml@main", ".github/workflows/ci.yml@refs/heads/main")
    return run.get("path") in paths and all(run.get(key) == value for key, value in expected.items())


def main_ci(commit, *, read=get_json):
    actions = f"repos/{REPOSITORY}/actions"
    runs = paged_records(read(
        f"{actions}/workflows/ci.yml/runs?branch=main&event=push&head_sha={commit}&per_page=100",
        paginate=True,
    ), "workflow_runs")
    wanted = {
        "head_sha": commit,
        "head_branch": MAIN_REF.rsplit("/", 1)[-1],
        "event": "push",
        "status": "completed",
        "conclusion": "success",
    }
    if len(runs) != 1 or not is_main_ci_run(runs[0], wanted):
        raise ValueError("Expected one completed, successful CI push on main for the release SHA.")
    run_id, attempt = runs[0].get("id"), runs[0].get("run_attempt")
    if any(type(number) is not int or number < 1 for number in (run_id, attempt)):
        raise ValueError("The CI run or attempt is invalid.")

    route = f"{actions}/runs/{run_id}"
    jobs = paged_records(read(f"{route}/attempts/{attempt}/jobs?per_page=100", paginate=True), "jobs")
    required = [job for job in jobs if job.get("name") == "All checks passed"]
    expected = {
        "run_id": run_id, "head_sha": commit,
        "status": "completed", "conclusion": "success",
    }
    if len(required) != 1 or any(required[0].get(key) != value for key, value in expected.items()):
        raise ValueError("All checks passed must succeed in the selected main CI attempt.")
    if required[0].get("run_attempt", attempt) != attempt:
        raise ValueError("The aggregate check belongs to another CI attempt.")
    current = read(route)
    if not is_main_ci_run(current, {**wanted, "id": run_id, "run_attempt": attempt}):
        raise ValueError("The main CI run changed during review.")
    return run_id, attempt


def release_ci(commit, workflow_commit, *, read=get_json, review=main_ci):
    source_ci = review(commit, read=read)
    if workflow_commit == commit:
        return source_ci, source_ci
    try:
        workflow_ci = review(workflow_commit, read=read)
    except ValueError as error:
        raise ValueError(f"Workflow commit CI did not pass. {error}") from error
    return source_ci, workflow_ci


def ci_evidence_key(release_run, release_attempt, source_ci, workflow_ci):
    numbers = (release_run, release_attempt, *source_ci, *workflow_ci)
    if any(type(number) is not int or number < 1 for number in numbers):
        raise ValueError("Invalid release or CI run evidence.")
    return ":".join(str(number) for number in numbers)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--summary", type=Path)
    parser.add_argument("--github-output", type=Path)
    args = parser.parse_args()
    try:
        env = os.environ
        version, workflow_commit = env["RELEASE_VERSION"], env["GITHUB_SHA"]
        prepare_draft = env["PREPARE_DRAFT"] == "true"
        commit = check_inputs(
            version, env["GITHUB_REPOSITORY"], env["GITHUB_REF"], workflow_commit,
            draft=prepare_draft, candidate=env.get("CANDIDATE_SHA", ""),
            manifest=env.get("REVIEWED_MANIFEST", ""), formula=env.get("REVIEWED_FORMULA", ""),
        )
        verify_checkout(ROOT, version, commit, workflow_commit=workflow_commit)
        if prepare_draft:
            require_tag_for_changed_workflows(ROOT, version, commit)
        source_ci, workflow_ci = release_ci(commit, workflow_commit)
        evidence = (
            f"Main CI run `{source_ci[0]}` attempt `{source_ci[1]}` passed for source commit `{commit}`.\n"
            f"\nMain CI run `{workflow_ci[0]}` attempt `{workflow_ci[1]}` passed for workflow commit `{workflow_commit}`.\n"
        )
        print(evidence, end="")
        if args.summary is not None:
            with args.summary.open("a", encoding="utf-8") as file:
                file.write(evidence)
        if args.github_output is not None:
            binding = ci_evidence_key(int(env["GITHUB_RUN_ID"]), int(env["GITHUB_RUN_ATTEMPT"]), source_ci, workflow_ci)
            with args.github_output.open("a", encoding="utf-8") as file:
                file.write(f"source_sha={commit}\nci_evidence={binding}\n")
    except (OSError, ValueError, KeyError, TypeError, AttributeError, subprocess.SubprocessError) as error:
        parser.exit(1, f"zorki release preflight: {error}\n")


if __name__ == "__main__":
    main()
