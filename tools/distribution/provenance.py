#!/usr/bin/env python3
"""Describe and verify the source and workflow inputs of a Zorki release."""

import argparse
import json
from pathlib import Path
import subprocess

from assets import STABLE_VERSION
from github import FULL_SHA, MAIN_REF, REPOSITORY


PREDICATE_TYPE = "https://slsa.dev/provenance/v1"
REPOSITORY_URL = f"https://github.com/{REPOSITORY}"
WORKFLOW_PATH = ".github/workflows/release.yml"
BUILD_TYPE = f"{REPOSITORY_URL}/blob/main/CONTRIBUTING.md#prepare-a-binary-release"
BUILDER_ID = f"{REPOSITORY_URL}/{WORKFLOW_PATH}@{MAIN_REF}"


def invocation_uri(run_id, attempt):
    if any(type(value) is not int or value < 1 for value in (run_id, attempt)):
        raise ValueError("Release provenance requires a positive run ID and attempt number.")
    return f"{REPOSITORY_URL}/actions/runs/{run_id}/attempts/{attempt}"


def build_definition(version, commit, workflow_commit):
    if not STABLE_VERSION.fullmatch(version) or not all(FULL_SHA.fullmatch(sha) for sha in (commit, workflow_commit)):
        raise ValueError("Release provenance requires a stable version and full source and workflow SHAs.")
    return {
        "buildType": BUILD_TYPE,
        "externalParameters": {
            "version": version,
            "candidate_sha": commit,
            "workflow": {"repository": REPOSITORY_URL, "path": WORKFLOW_PATH, "ref": MAIN_REF},
        },
        "resolvedDependencies": [
            {"uri": f"git+{REPOSITORY_URL}@{commit}", "digest": {"gitCommit": commit}},
            {"uri": f"git+{REPOSITORY_URL}@{MAIN_REF}", "digest": {"gitCommit": workflow_commit}},
        ],
    }


def build_predicate(version, commit, workflow_commit, run_id, attempt):
    return {
        "buildDefinition": build_definition(version, commit, workflow_commit),
        "runDetails": {
            "builder": {"id": BUILDER_ID},
            "metadata": {"invocationId": invocation_uri(run_id, attempt)},
        },
    }


def verify_provenance(subject, bundle, version, commit, workflow_commit, *, run_id, attempt, run=subprocess.check_output):
    expected = build_definition(version, commit, workflow_commit)
    expected_invocation = invocation_uri(run_id, attempt)
    result = run([
        "gh", "attestation", "verify", str(subject), "--bundle", str(bundle),
        "--repo", REPOSITORY, "--signer-workflow", f"{REPOSITORY}/{WORKFLOW_PATH}",
        "--source-ref", MAIN_REF, "--source-digest", workflow_commit, "--deny-self-hosted-runners",
        "--predicate-type", PREDICATE_TYPE, "--format", "json",
    ])
    try:
        verified, = json.loads(result)
        verification = verified["verificationResult"]
        certified_invocation = verification["signature"]["certificate"]["runInvocationURI"]
    except (ValueError, KeyError, TypeError) as error:
        raise ValueError("Verified provenance has no certificate run invocation URI.") from error
    if certified_invocation != expected_invocation:
        raise ValueError("The certificate run invocation does not match the release run and attempt.")

    try:
        statement = verification["statement"]
        predicate = statement["predicate"]
        definition = predicate["buildDefinition"]
        dependencies = definition["resolvedDependencies"]
        if (
            statement["predicateType"] == PREDICATE_TYPE
            and predicate["runDetails"]["builder"]["id"] == BUILDER_ID
            and predicate["runDetails"]["metadata"]["invocationId"] == certified_invocation
            and definition["buildType"] == expected["buildType"]
            and definition["externalParameters"] == expected["externalParameters"]
            and isinstance(dependencies, list)
            and len(dependencies) == len(expected["resolvedDependencies"])
            and all(dependency in dependencies for dependency in expected["resolvedDependencies"])
        ):
            return
    except (ValueError, KeyError, TypeError):
        pass
    raise ValueError("Verified provenance must identify the approved release version, Git commits, and workflow invocation.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--version", required=True)
    parser.add_argument("--source-commit", required=True)
    parser.add_argument("--workflow-commit", required=True)
    commands = parser.add_subparsers(dest="command", required=True)
    generate = commands.add_parser("generate", help="write the SLSA predicate as JSON")
    verify = commands.add_parser("verify", help="verify the bundle, its Git inputs, and the signing attempt")
    for command in (generate, verify):
        command.add_argument("--run-id", required=True, type=int)
        command.add_argument("--run-attempt", required=True, type=int)
    verify.add_argument("--subject", required=True, type=Path)
    verify.add_argument("--bundle", required=True, type=Path)
    args = parser.parse_args()
    try:
        if args.command == "generate":
            print(json.dumps(build_predicate(args.version, args.source_commit, args.workflow_commit,
                                             args.run_id, args.run_attempt)))
        else:
            verify_provenance(args.subject, args.bundle, args.version, args.source_commit, args.workflow_commit,
                              run_id=args.run_id, attempt=args.run_attempt)
            print("Verified signed release provenance, Git inputs, and signing attempt.")
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        parser.exit(1, f"zorki release provenance: {error}\n")


if __name__ == "__main__":
    main()
