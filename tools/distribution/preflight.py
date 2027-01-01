#!/usr/bin/env python3
"""Verify that release preparation starts from a checked main commit."""

import argparse
import os
from pathlib import Path
import subprocess

from archive import ROOT
from assets import SHA256, STABLE_VERSION
from github import MAIN_REF, REPOSITORY, get_json, paged_records, require_main_scope


def check_inputs(version, repository, ref, commit, *, draft, approved_commit, manifest, formula):
    require_main_scope(repository, ref, commit)
    if not STABLE_VERSION.fullmatch(version):
        raise ValueError("Use a stable Cargo version such as 0.1.0.")
    if draft:
        if approved_commit != commit:
            raise ValueError("Draft preparation requires the full approved SHA to match this run.")
        if not SHA256.fullmatch(manifest) or not SHA256.fullmatch(formula):
            raise ValueError("Draft preparation requires both reviewed SHA-256 digests.")


def verify_checkout(repository, version, commit):
    from source import check_version, git

    if git(repository, "rev-parse", "HEAD").decode("ascii").strip() != commit:
        raise ValueError("The checked-out commit does not match the release SHA.")
    names = ("Cargo.toml", "Cargo.lock", "crates/zorki/Cargo.toml", "crates/zorki-core/Cargo.toml")
    check_version({name: git(repository, "show", f"{commit}:{name}") for name in names}, version)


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


def ci_evidence_key(release_run, release_attempt, ci_run, ci_attempt):
    numbers = (release_run, release_attempt, ci_run, ci_attempt)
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
        version, commit = env["RELEASE_VERSION"], env["GITHUB_SHA"]
        check_inputs(
            version, env["GITHUB_REPOSITORY"], env["GITHUB_REF"], commit,
            draft=env["PREPARE_DRAFT"] == "true", approved_commit=env.get("CANDIDATE_SHA", ""),
            manifest=env.get("REVIEWED_MANIFEST", ""), formula=env.get("REVIEWED_FORMULA", ""),
        )
        verify_checkout(ROOT, version, commit)
        run_id, attempt = main_ci(commit)
        evidence = f"Main CI run `{run_id}` attempt `{attempt}` passed for `{commit}`.\n"
        print(evidence, end="")
        if args.summary is not None:
            with args.summary.open("a", encoding="utf-8") as file:
                file.write(evidence)
        if args.github_output is not None:
            binding = ci_evidence_key(int(env["GITHUB_RUN_ID"]), int(env["GITHUB_RUN_ATTEMPT"]), run_id, attempt)
            with args.github_output.open("a", encoding="utf-8") as file:
                file.write(f"ci_evidence={binding}\n")
    except (OSError, ValueError, KeyError, TypeError, AttributeError, subprocess.SubprocessError) as error:
        parser.exit(1, f"zorki release preflight: {error}\n")


if __name__ == "__main__":
    main()
