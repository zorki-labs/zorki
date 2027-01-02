#!/usr/bin/env python3
"""Verify reviewed release files and create one GitHub draft."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tarfile
import tempfile
from urllib.parse import urlencode
import zlib

from archive import ROOT, read_regular
from assets import MANIFEST, PROVENANCE, STABLE_VERSION, file_digest, require_digest, source_name, verified_assets
from github import FULL_SHA, REPOSITORY, get_json, paged_records, release_writer, require_main_scope
from preflight import ci_evidence_key, main_ci, release_ci
from provenance import verify_provenance
from source import verify_source


def create_draft(directory, bundle, *, version, repository, ref, workflow_commit, commit, approved_commit, manifest_digest,
                 release_run, release_attempt, ci_evidence, write, run=subprocess.check_output, read=get_json,
                 review_ci=main_ci):
    require_main_scope(repository, ref, workflow_commit)
    if not FULL_SHA.fullmatch(commit) or approved_commit != commit or not STABLE_VERSION.fullmatch(version):
        raise ValueError("Expected the approved commit and stable release version.")
    if bundle.name != PROVENANCE:
        raise ValueError("Expected the release provenance bundle.")
    evidence = ci_evidence.split(":")
    if len(evidence) != 6 or evidence[:2] != [str(release_run), str(release_attempt)]:
        raise ValueError("Run preflight again in this release attempt before creating a draft.")
    assets = verified_assets(directory, version)

    with tempfile.TemporaryDirectory(prefix="zorki-draft-") as work:
        snapshot = Path(work)
        expected = {}
        for path in (*assets, bundle):
            contents = read_regular(path)
            (snapshot / path.name).write_bytes(contents)
            expected[path.name] = (len(contents), f"sha256:{hashlib.sha256(contents).hexdigest()}", "uploaded")
        attachments = verified_assets(snapshot, version, with_provenance=True)
        manifest = snapshot / MANIFEST
        require_digest(MANIFEST, file_digest(manifest), manifest_digest)
        verify_provenance(manifest, snapshot / PROVENANCE, version, commit, workflow_commit,
                          run_id=release_run, attempt=release_attempt, run=run)
        verify_source(snapshot / source_name(version), ROOT, version, commit)

        tag = f"v{version}"
        releases = f"repos/{REPOSITORY}/releases"

        def find_release():
            return [item for item in paged_records(read(f"{releases}?per_page=100", paginate=True))
                    if item["tag_name"] == tag]

        if find_release():
            raise ValueError(f"A release already exists for {tag}. Review it before retrying.")
        def checked_tag(*, required=False):
            mode = [] if required else ["--allow-missing"]
            return run([
                "sh", str(ROOT / "tools/distribution/check_tag.sh"), *mode,
                tag, commit, f"https://github.com/{REPOSITORY}.git",
            ]).decode("ascii").strip()

        tagged_before = checked_tag() == commit
        current_ci = release_ci(commit, workflow_commit, read=read, review=review_ci)
        if ci_evidence_key(release_run, release_attempt, *current_ci) != ci_evidence:
            raise ValueError("Main CI changed after preflight. Review the current attempt before creating a draft.")

        try:
            request = {
                "tag_name": tag, "draft": True,
                "name": f"ZORKI {tag}", "generate_release_notes": True,
            }
            if not tagged_before:
                request["target_commitish"] = commit
            draft = write(f"https://api.github.com/{releases}", json.dumps(request).encode("utf-8"), "application/json")
            release_id = draft.get("id")
            if type(release_id) is not int or release_id < 1 or draft.get("draft") is not True:
                raise ValueError("GitHub did not return a newly created draft.")
            if draft.get("tag_name") != tag or (not tagged_before and draft.get("target_commitish") != commit):
                raise ValueError("The newly created draft does not match the reviewed tag and SHA.")
            if tagged_before:
                checked_tag(required=True)
            upload_url = f"https://uploads.github.com/{releases}/{release_id}/assets"
            for path in attachments:
                uploaded = write(f"{upload_url}?{urlencode({'name': path.name})}",
                                 read_regular(path), "application/octet-stream")
                if uploaded.get("name") != path.name or uploaded.get("state") != "uploaded":
                    raise ValueError(f"GitHub did not confirm the upload of {path.name}.")

            tagged = checked_tag(required=tagged_before)
            drafts = find_release()
            if len(drafts) != 1 or drafts[0].get("draft") is not True or drafts[0].get("id") != release_id:
                raise ValueError("GitHub did not return the same release draft after upload.")
            draft = drafts[0]
            if tagged != commit and draft.get("target_commitish") != commit:
                raise ValueError("The uploaded draft points to a different source commit.")
            uploaded = paged_records(read(f"{releases}/{release_id}/assets?per_page=100", paginate=True))
            actual = {item["name"]: (item["size"], item["digest"], item["state"]) for item in uploaded}
            if len(uploaded) != len(expected) or actual != expected:
                raise ValueError("The draft attachments are incomplete or differ from the verified files.")
        except (OSError, ValueError, KeyError, TypeError, AttributeError, subprocess.SubprocessError) as error:
            raise ValueError(f"Draft creation or verification failed. Inspect GitHub before retrying. {error}") from error
    return release_id


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--assets", required=True, type=Path)
    parser.add_argument("--bundle", required=True, type=Path)
    args = parser.parse_args()
    try:
        env = os.environ
        if env.get("PREPARE_DRAFT") != "true":
            raise ValueError("Draft creation requires explicit approval.")
        release_id = create_draft(
            args.assets, args.bundle, version=env["RELEASE_VERSION"], repository=env["GITHUB_REPOSITORY"],
            ref=env["GITHUB_REF"], workflow_commit=env["GITHUB_SHA"], commit=env["SOURCE_SHA"],
            approved_commit=env["CANDIDATE_SHA"],
            manifest_digest=env["REVIEWED_MANIFEST"], release_run=int(env["GITHUB_RUN_ID"]),
            release_attempt=int(env["GITHUB_RUN_ATTEMPT"]), ci_evidence=env["CI_EVIDENCE"],
            write=release_writer(env["GH_TOKEN"]),
        )
    except (OSError, EOFError, ValueError, KeyError, TypeError, AttributeError,
            subprocess.SubprocessError, tarfile.TarError, zlib.error) as error:
        parser.exit(1, f"zorki release draft: {error}\n")
    print(f"Verified the completed attachment upload for draft {release_id}.")


if __name__ == "__main__":
    main()
