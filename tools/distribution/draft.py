#!/usr/bin/env python3
"""Verify reviewed release files and create one GitHub draft."""

import argparse
import hashlib
import os
from pathlib import Path
import subprocess
import tempfile

from archive import ROOT, read_regular
from assets import MANIFEST, PROVENANCE, STABLE_VERSION, file_digest, require_digest, verified_assets
from github import MAIN_REF, REPOSITORY, get_json, paged_records, require_main_scope


def create_draft(directory, bundle, *, version, repository, ref, commit, approved_commit, manifest_digest,
                 run=subprocess.check_output, read=get_json):
    require_main_scope(repository, ref, commit)
    if approved_commit != commit or not STABLE_VERSION.fullmatch(version):
        raise ValueError("Expected the approved commit and stable release version.")
    if bundle.name != PROVENANCE:
        raise ValueError("Expected the release provenance bundle.")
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
        run([
            "gh", "attestation", "verify", str(manifest), "--bundle", str(snapshot / PROVENANCE),
            "--repo", REPOSITORY, "--signer-workflow", f"{REPOSITORY}/.github/workflows/release.yml",
            "--source-ref", MAIN_REF, "--source-digest", commit, "--deny-self-hosted-runners",
        ])

        tag = f"v{version}"
        releases = f"repos/{REPOSITORY}/releases"

        def find_release():
            return [item for item in paged_records(read(f"{releases}?per_page=100", paginate=True))
                    if item["tag_name"] == tag]

        if find_release():
            raise ValueError(f"A release already exists for {tag}. Review it before retrying.")
        tag_check = [
            "sh", str(ROOT / "tools/distribution/check_tag.sh"), "--allow-missing",
            tag, commit, f"https://github.com/{REPOSITORY}.git",
        ]
        run(tag_check)

        try:
            run([
                "gh", "release", "create", tag, *(str(path) for path in attachments),
                "--repo", REPOSITORY, "--draft", "--target", commit,
                "--title", f"ZORKI {tag}", "--generate-notes",
            ])
            tagged = run(tag_check).decode("ascii").strip()
            drafts = find_release()
            if len(drafts) != 1 or drafts[0].get("draft") is not True:
                raise ValueError("GitHub did not return exactly one release draft.")
            draft = drafts[0]
            if tagged != commit and draft.get("target_commitish") != commit:
                raise ValueError("The uploaded draft points to a different source commit.")
            release_id = draft.get("id")
            if type(release_id) is not int or release_id < 1:
                raise ValueError("GitHub returned an invalid draft ID.")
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
            ref=env["GITHUB_REF"], commit=env["GITHUB_SHA"], approved_commit=env["CANDIDATE_SHA"],
            manifest_digest=env["REVIEWED_MANIFEST"],
        )
    except (OSError, ValueError, KeyError, TypeError, AttributeError, subprocess.SubprocessError) as error:
        parser.exit(1, f"zorki release draft: {error}\n")
    print(f"Verified the completed attachment upload for draft {release_id}.")


if __name__ == "__main__":
    main()
