# Release Zorki

For maintainers. A release takes two runs of the same workflow and a manual
publication.

1. [Run a candidate](#1-run-a-candidate) and review its files.
2. [Prepare the draft](#2-prepare-the-draft) from the approved candidate.
3. [Verify the draft](#3-verify-the-draft) from a fresh download.
4. [Publish](#4-publish) the draft.
5. [Update Homebrew](#5-update-homebrew) from the published files.

## How the workflow runs

Run [Prepare Zorki release](../.github/workflows/release.yml) from `main` in
GitHub Actions. Enter the stable Cargo version, such as `0.1.0`. To build an
earlier commit, enter its full SHA in `candidate_sha`. Leave it blank on the
candidate run to build the `main` commit that started the workflow. The selected
commit must be in that revision's Git history. Push CI on `main` must pass for
both the selected source SHA and the workflow SHA. Release assembly and draft
preparation use the tools from the workflow revision. The four GitHub-hosted
runners build the selected sources with Rust 1.91.0.

| Target | Runner |
| --- | --- |
| macOS ARM64 | `macos-15` |
| macOS x86-64 | `macos-15-intel` |
| Linux ARM64 | `ubuntu-22.04-arm` |
| Linux x86-64 | `ubuntu-22.04` |

## 1. Run a candidate

Leave **Attest the assets and create a draft for manual publication**
unchecked for the candidate run. Preflight requires **All checks passed**
in the current successful `main` push CI attempt for each SHA. Record the
candidate run ID, attempt, workflow SHA and full source SHA from the summary.
Confirm that the four native jobs passed and both privileged jobs were
skipped. Download and verify both artifacts from the approved run. Set
`candidate_run` to that run ID and `version` to the Cargo version.

```sh
candidate_dir=$(mktemp -d)
gh run download "$candidate_run" --repo zorki-labs/zorki \
  --name release-assets --dir "$candidate_dir/assets"
gh run download "$candidate_run" --repo zorki-labs/zorki \
  --name homebrew-formula --dir "$candidate_dir/formula"
python3 -B tools/distribution/assets.py --version "$version" "$candidate_dir/assets"
shasum -a 256 "$candidate_dir/assets/SHA256SUMS" "$candidate_dir/formula/zorki.rb"
```

Review the source archive, both SBOMs and the formula with the
[local checks](#repeat-the-checks-locally). Confirm that the two hashes match
the approved attempt's summary and record them with that attempt.

## 2. Prepare the draft

If the approved source changes files under `.github/workflows/` relative to
`main`, push the version tag at the approved `candidate_sha` after reviewing
the candidate and before requesting a draft. GitHub's built-in workflow token
can create the draft for the existing tag. Set `tag` to `v` followed by the
release version, and keep it fixed through publication.
[GitHub Releases API](https://docs.github.com/en/rest/releases/releases#create-a-release)

```sh
git push origin "${candidate_sha}:refs/tags/${tag}" &&
  sh tools/distribution/check_tag.sh "$tag" "$candidate_sha" origin
```

Select **Attest the assets and create a draft for manual publication**.
Enter the approved full source SHA in `candidate_sha`, the recorded
`SHA256SUMS` digest in `manifest_sha256`, and the recorded `zorki.rb`
digest in `formula_sha256`. Assembly compares the new files to both
reviewed digests before attestation. Keep using the explicit source SHA
if `main` advances. If a digest differs or either successful CI attempt changes,
review fresh candidate evidence before preparing another draft. Run preflight
as part of the same release attempt when rerunning draft preparation.

Check the draft's commit, generated notes and nine attachments. The
release includes two Linux archives, their checksum sidecars and
CycloneDX SBOMs, the source archive, `SHA256SUMS` and the provenance
bundle. GitHub generates separate source links. The draft job checks the
current CI attempts immediately before the first write. An existing
release or a tag pointing to another commit stops draft preparation.
After a failed write, inspect the draft and its attachments before
taking further action. [GitHub Releases API](https://docs.github.com/en/rest/releases/releases#create-a-release)

## 3. Verify the draft

Before publishing, download all draft attachments and the formula
artifact from that draft run into new directories. Compare both digests
against the approved candidate, and verify provenance and exact assets.
The [provenance check](#build-provenance) covers the source, the workflow and
the exact draft run.

Run these commands from a checkout with the approved commit available
locally. Set `candidate_sha` to the approved SHA. Take `draft_run` and
`draft_attempt` from the Actions run and attempt that signed the release assets.
Set `manifest_sha256` and `formula_sha256` to the reviewed candidate digests
and `version` to the release version.
[GitHub CLI asset downloads](https://cli.github.com/manual/gh_release_download)

```sh
tag="v$version"
(
  set -eu
  review_dir=$(mktemp -d)
  formula_dir=$(mktemp -d)
  gh release download "$tag" --repo zorki-labs/zorki --dir "$review_dir"
  gh run download "$draft_run" --repo zorki-labs/zorki --name homebrew-formula --dir "$formula_dir"
  printf '%s  %s\n' "$manifest_sha256" "$review_dir/SHA256SUMS" "$formula_sha256" "$formula_dir/zorki.rb" \
    | shasum -a 256 -c
  workflow_sha=$(gh run view "$draft_run" --repo zorki-labs/zorki --attempt "$draft_attempt" --json headSha --jq .headSha)
  python3 -B tools/distribution/provenance.py --version "$version" \
    --source-commit "$candidate_sha" --workflow-commit "$workflow_sha" \
    verify --run-id "$draft_run" --run-attempt "$draft_attempt" \
    --subject "$review_dir/SHA256SUMS" --bundle "$review_dir/zorki-build-provenance.sigstore.jsonl"
  python3 -B tools/distribution/assets.py --version "$version" --with-provenance "$review_dir"
  uv run --offline --no-project --python 3.13 python tools/distribution/source.py \
    --version "$version" --source-commit "$candidate_sha" "$review_dir/zorki-$version-source.tar.gz"
)
```

## 4. Publish

Proceed only if all checks succeed. Keep the verified attachments fixed
through publication. If the remote tag is absent, create it at the
approved SHA with a push without force.

```sh
git push origin "${candidate_sha}:refs/tags/${tag}"
```

Run the tag check immediately before clicking **Publish release** in
GitHub. It requires the remote tag to exist and resolve to the verified
source SHA. Stop if the check fails. Keep the tag fixed through publication
and verify it and the published assets from a fresh download.
[GitHub Releases API](https://docs.github.com/en/rest/releases/releases#create-a-release)

```sh
sh tools/distribution/check_tag.sh "$tag" "$candidate_sha" origin
```

## 5. Update Homebrew

After the release is public, use `homebrew-formula` from the draft run for
`Formula/zorki.rb` in `zorki-labs/homebrew-tap`. Both macOS architectures use
the same source URL and checksum. Homebrew fetches the locked Cargo graph
using its Rust build dependency, then installs with `cargo install --locked`
offline. The macOS installation needs a developer toolchain, downloads and
local compile time. The Linux formula installs the archive for its
architecture and checks system glibc 2.34 or later before copying the binary.
Test against the published assets before merging the formula in the tap.

Both install paths include license notices and the synthetic formatter. The
macOS formula collects notices from the exact Cargo dependencies and Rust
compiler used for the build. The installed README explains how to resolve the
example path. After installation, Zorki runs offline. `brew test` checks the
version and verifies `CAP-001`, `scripts/format.py:2` and complete coverage in
both `zorki demo` and a separate inspection of the packaged example.
[Homebrew tap guide](https://docs.brew.sh/How-to-Create-and-Maintain-a-Tap)

## What the workflow verifies

Each job runs workspace and packaging tests, builds the CLI and exercises
the extracted archive with networking disabled. Assembly requires all four
jobs to pass and accepts only the Linux archive sets. The macOS jobs exercise
the same native packaging checks on their runners. Assembly verifies the
Linux archives, their checksums and their SBOMs against CycloneDX 1.6.
It also verifies the SBOM's archive identity and requires the `zorki-core`
component to record the Cargo workspace release version. For each Linux
archive, GNU `readelf` checks the system loader and the executable's glibc
symbol version requirements against the 2.34 baseline.
[GNU readelf manual](https://sourceware.org/binutils/docs/binutils/readelf.html)

The SBOM describes the target-specific normal Cargo dependency inventory and
records the archive SHA-256. System libraries and the Rust standard library
are outside this Cargo inventory. The archive carries the Rust attribution
notices separately.

Assembly also exports the complete tracked source tree for the selected
commit into `zorki-<version>-source.tar.gz`. The versioned tar root, Git tree,
workspace version and required build files are verified. Tar metadata comes
from the commit, and gzip uses a fixed timestamp and an empty original name.
The formula uses this exact uploaded asset for macOS source builds.
[GitHub automatic archive stability](https://docs.github.com/en/repositories/working-with-files/using-files/downloading-source-code-archives#stability-of-source-code-archives)

## Build provenance

The `.sigstore.jsonl` release bundle must contain exactly two Sigstore attestations.
GitHub generates the standard SLSA build provenance. Zorki's
`https://github.com/zorki-labs/zorki/attestations/release-source/v1` predicate
records `version`, `sourceCommit`, `workflowCommit`, and `invocationId` for
the same subjects, including the checksum manifest and both Linux archives.
The verifier checks both signatures and the workflow ref and SHA, and
requires both Fulcio certificates' `runInvocationURI` to match the draft
run and attempt. It compares the signed source predicate to the expected
version, Git commits, and invocation. The manifest also covers the source
archive, whose Git metadata and contents must match the selected source SHA.
[GitHub attestation modes](https://github.com/actions/attest#examples)
[Fulcio certificate extensions](https://github.com/sigstore/fulcio/blob/main/docs/oid-info.md)

## Repeat the checks locally

To repeat assembly locally, set `workflow_sha` to the workflow commit from the
candidate run, `candidate_sha` to its approved source commit and `version` to
its Cargo release version. Use a checkout of `workflow_sha` for the assembly
scripts and Homebrew template. Set `native_builds` to the absolute path of the
directory containing the two downloaded Linux `native-<target>` directories.
Install GNU Binutils (`readelf` or `greadelf`) and prepare the pinned schemas
and Python validator once. The schema download verifies each file against a
locked SHA-256. Assembly uses the selected source commit from the Git history.

```sh
assembly_checkout=$(mktemp -d)
git worktree add --detach "$assembly_checkout" "$workflow_sha"
(
  set -eu
  cd "$assembly_checkout"
  mkdir -p target/dist
  schema_dir="$PWD/target/dist/cyclonedx-1.6"
  python3 tools/distribution/sbom.py --fetch-schemas "$schema_dir"
  uv run --no-project --python 3.13 --with-requirements integrations/ci/requirements.txt \
    python --version
  ZORKI_CYCLONEDX_SCHEMA_DIR="$schema_dir" \
    uv run --offline --no-project --python 3.13 --with-requirements integrations/ci/requirements.txt \
      python -m unittest discover -s tools/distribution
  uv run --offline --no-project --python 3.13 --with-requirements integrations/ci/requirements.txt \
    python tools/distribution/release.py --version "$version" --schema-dir "$schema_dir" \
      --source-commit "$candidate_sha" --inputs "$native_builds" --output prepared
  shasum -a 256 prepared/assets/SHA256SUMS prepared/Formula/zorki.rb
)
```

To compare the downloaded Linux SBOMs with the approved commit's locked
normal Cargo dependencies, cache dependencies with `cargo fetch --locked`
and point `release_assets` at the downloaded release asset directory. Set
`version` to the release version.

```sh
python3 -B tools/distribution/sbom.py --target aarch64-unknown-linux-gnu \
  --verify-inventory "$release_assets/zorki-$version-linux-arm64.cdx.json"
python3 -B tools/distribution/sbom.py --target x86_64-unknown-linux-gnu \
  --verify-inventory "$release_assets/zorki-$version-linux-amd64.cdx.json"
```

To verify a published archive as a user, follow
[Install on Linux](installation.md#install-on-linux).
