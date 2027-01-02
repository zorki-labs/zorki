# Contributing to Zorki

Use stable Rust 1.91 or later with rustfmt and Clippy. Cargo builds the library
and CLI. Keep changes and documentation in English. Use
synthetic fixtures. Describe report semantics in the relevant public guide.
Keep core analysis synchronous and deterministic. Keep filesystem access,
platform integration and rendering in the application. Review public Rust
API changes against the [API reference](#core-public-api).

## Continuous integration

The [CI workflow](.github/workflows/ci.yml) runs on pushes to `main` and
pull requests targeting `main`. Its eight checks cover workflow and Rust
formatting, three platform checks, integration, detection quality,
dependencies, and the aggregate `All checks passed`. CI restores Cargo
caches and saves them only on pushes to `main`. Every job can run with an
empty cache. The release workflow and the integration archive build use
fresh build directories.

Run the following sequences from the repository root. CI uses Rust 1.91.0,
uv 0.11.19 and Python 3.13 for the validators.

### Lint

Install the CI versions of actionlint and zizmor, with Go and uv available.
If ShellCheck is installed, actionlint also checks embedded shell scripts.

```sh
rustup toolchain install 1.91.0 --profile minimal --no-self-update --component rustfmt
lint_bin=$(mktemp -d)
GOBIN="$lint_bin" go install github.com/rhysd/actionlint/cmd/actionlint@v1.7.12
uvx --from zizmor==1.34.0 zizmor --version
cargo +1.91.0 fmt --all --check
"$lint_bin/actionlint"
uvx --offline --from zizmor==1.34.0 zizmor --offline --pedantic .github/
```

### Checks (Linux, macOS, Windows)

Run on each platform. Windows CI runs Clippy and workspace tests in the test
profile. Release-mode CLI builds run in Linux integration and on the four native
release targets.

```sh
export RUSTUP_TOOLCHAIN=1.91.0
rustup toolchain install "$RUSTUP_TOOLCHAIN" --profile minimal --no-self-update --component clippy
cargo fetch --locked
cargo clippy --locked --offline --workspace --all-targets -- -D warnings
cargo test --locked --offline --workspace
```

For core changes, also run the library checks.

```sh
cargo test --locked --offline -p zorki-core
cargo tree --locked --offline -p zorki-core
RUSTDOCFLAGS='-D warnings' cargo doc --locked --offline -p zorki-core --no-deps
```

For a Windows GNU cross-check, install the standard library for that target
and cache its dependencies explicitly. Ordinary builds use the host target.

```sh
rustup target add x86_64-pc-windows-gnu
cargo fetch --locked --target x86_64-pc-windows-gnu
cargo check --locked --offline -p zorki --all-targets \
  --target x86_64-pc-windows-gnu --target-dir target/windows-check
```

The cross-check compiles the CLI and Windows tests. Run
`cargo test --locked --offline -p zorki` on Windows
to verify native filesystem and command behavior.

Run the nine [synthetic examples](examples/README.md) and check the README
and user guide excerpts using Cargo's test binary on macOS or Linux.

```sh
cargo test --locked --offline -p zorki --test cli examples::
```

Use `cargo lint-complexity` for an optional review of long or complex
functions. Clippy flags candidates for splitting by responsibility.

### Integration

Use Linux with a Bash shell and permission to create a network namespace
with non-interactive `sudo unshare`. The first block prepares the toolchain,
locked dependencies and pinned schemas.

```sh
export RUSTUP_TOOLCHAIN=1.91.0 PYTHONDONTWRITEBYTECODE=1
ci_tmp=$(mktemp -d)
rustup toolchain install "$RUSTUP_TOOLCHAIN" --profile minimal --no-self-update --component rust-docs
cargo fetch --locked
uv run --python 3.13 --script crates/zorki/tests/inspect_json_schema.py --help
uv run --python 3.13 --script examples/gitlab-ci/check.py --help
uv run --no-project --python 3.13 --with-requirements integrations/ci/requirements.txt python --version
python3 tools/distribution/sbom.py --fetch-schemas "$ci_tmp/cyclonedx-1.6"
```

The second block runs the distribution suites, smoke-tests a fresh
archive, validates the extracted CLI's JSON v1 output, and exercises the
[GitLab pilot](examples/gitlab-ci/README.md) with synthetic data.

```sh
export ZORKI_CYCLONEDX_SCHEMA_DIR="$ci_tmp/cyclonedx-1.6"
uv run --offline --no-project --python 3.13 --with-requirements integrations/ci/requirements.txt \
  python -m unittest discover -s tools/distribution
python3 tools/distribution/source_paths.py
python3 tools/distribution/native.py --extract "$ci_tmp/zorki-extracted" --github-output "$ci_tmp/native"
archive=$(sed -n 's/^archive=//p' "$ci_tmp/native")
cli=$(sed -n 's/^cli=//p' "$ci_tmp/native")
uv run --offline --python 3.13 --script crates/zorki/tests/inspect_json_schema.py --cli "$cli"
uv run --offline --python 3.13 --script examples/gitlab-ci/check.py --archive "$archive"
```

Run `python3 tools/distribution/source_paths.py` after staging changes to
check the index for private roots. The same root policy applies to source
export. Public docs and nested synthetic fixtures are permitted.

### Detection quality

The runner preserves the benchmark's exit status and checks for a complete
report. The benchmark checks the versioned capability and code/text contract
after printing its synthetic report. CI appends a passing run's report to the
job summary. Use the optional `--summary PATH` argument to save the same
Markdown locally.

```sh
export RUSTUP_TOOLCHAIN=1.91.0
cargo fetch --locked
python3 tools/ci/detection_quality.py
```

### Dependencies

Install cargo-deny 0.22.3 from its
[pinned release](https://github.com/EmbarkStudios/cargo-deny/releases/tag/0.22.3)
and verify the archive digest for your platform. The
[CI installer](tools/ci/cargo_deny.py) pins the Linux x86-64 digest and
verifies it before writing the executable.

```sh
export RUSTUP_TOOLCHAIN=1.91.0
cargo fetch --locked
cargo deny fetch db
cargo deny --locked --offline check advisories sources
```

The download step reports an unavailable advisory database. Rerun it once
the database is reachable. The offline check can block an unrelated pull
request when RustSec publishes an advisory for a locked version. Inspect
the dependency path and update the affected dependency in a reviewed change.
If an exception is necessary, record its advisory ID, justification and
removal condition in [deny.toml](deny.toml). The check covers known
vulnerabilities, yanked versions, unapproved sources and RustSec
`unsound` advisories across the locked graph. It blocks unmaintained
dependencies when they are direct workspace dependencies. Release license
notices are collected by [notices.py](tools/distribution/notices.py).
Dependency checks run during development. Zorki runs offline after installation.

[Dependabot](.github/dependabot.yml) groups weekly Cargo and GitHub Actions
version updates by ecosystem, with a seven-day cooldown. Security updates
are exempt from the cooldown. Maintainers review update pull requests before
merging. [Dependabot cooldown reference](https://docs.github.com/en/code-security/reference/supply-chain-security/dependabot-options-reference#cooldown)

### All checks passed

The final check depends directly on every required job. A failure, skip
or cancellation in any dependency fails the check. To exercise the
predicate locally, pass a synthetic result and replace `success` with
`failure`, `skipped` or `cancelled`. An empty object also fails.

```sh
printf '%s\n' '{"lint":{"result":"success"},"checks":{"result":"success"},"integration":{"result":"success"},"detection-quality":{"result":"success"},"dependencies":{"result":"success"}}' \
  | jq -e 'length > 0 and all(.[]; .result == "success")'
```

Use the release executable and synthetic workloads for performance
measurements. Record the platform, Rust version, inputs and timing method.
Review [SECURITY.md](SECURITY.md) when a change touches files, report fields
or diagnostics.

## Local pilot archives

Use Python 3.9 or later and a cached Cargo toolchain with Rust documentation
on macOS or Linux (ARM64 or x86-64). The build uses a fresh release target
directory. It writes the archive and SHA-256 file under
`target/dist/<package>/`. The archive contains only the CLI, recipient README,
the project license, third-party notices and the two formatter fixtures from
the existing examples.
The build remaps local source, home, Cargo cache, toolchain and build
paths and checks the executable bytes for those prefixes before packaging.
Its temporary compiler wrapper appends remaps after Cargo selects its flags.
An outer wrapper supplied through `RUSTC_WRAPPER` is chained by the pilot wrapper.
[Rust path remapping](https://doc.rust-lang.org/rustc/remap-source-paths.html)

The build reads the target's locked normal Cargo dependency graph and
includes cached license and attribution text for that graph. The compiler invocation for the CLI supplies the sysroot for the Rust
Standard Library copyright document and its license texts. Missing license
materials stop the build.
[Cargo metadata reference](https://doc.rust-lang.org/cargo/commands/cargo-metadata.html)

```sh
python3 tools/distribution/archive.py build
package=zorki-0.1.0-aarch64-apple-darwin
python3 tools/distribution/archive.py verify "target/dist/$package/$package.tar.gz"
```

Use the printed package name for your build. A single directory link
publishes each verified archive and checksum together. Prior generations
stay under `target/dist/.generations/`. The build prints both paths in its
own generation. Verification resolves the directory
once before reading the pair. For a manual copy, enter the published
directory using `cd -P` and copy both files from that directory.

Verification checks the checksum before decompressing, then checks the
exact member paths, types, permissions, executable architecture, home paths
and the expected project license and third-party notices.
Pass `--extract-to DIR` to write the verified files into a new directory.
The verification command does not start the executable.

Run the packaging negative controls and archive smoke check. Block network
access for the smoke check. Use a disposable macOS environment with restricted
network access or a Linux runtime container with `--network none` and an
unprivileged user. The smoke check uses only the archive contents, a temporary
directory with spaces, a fresh home and an empty executable search path.

```sh
python3 tools/distribution/test_archive.py
python3 tools/distribution/check.py "target/dist/$package/$package.tar.gz" \
  --reports-to /tmp/zorki-pilot-reports
uv run --offline --python 3.13 --script crates/zorki/tests/inspect_json_schema.py \
  --report /tmp/zorki-pilot-reports/inspect.json --exit-status 0
```

The check verifies the output consent gate, the read-only example, the
versioned installation slots and baseline retention on binary removal.
On Linux, use a runtime image without a compiler, Cargo, Rust or Node.js.
Mount the archive and checksum plus copies of `archive.py` and `check.py`.
Keep the checkout outside the runtime mount. For the plain and JSON
comparison from the checkout, invoke `sh examples/demo.sh inspect BINARY`
and `sh examples/demo.sh json BINARY` with the extracted executable.
Run the nine [examples](examples/README.md) with that executable as well.

For an offline source installation check, select a new user-owned root.

```sh
install_root=$(mktemp -d)
cargo install --locked --offline --path crates/zorki --root "$install_root"
"$install_root/bin/zorki" --version
cargo uninstall --root "$install_root" zorki
```

Record the source revision, local changes, archive sizes and hashes, target
runtime and test results. Keep artifacts and synthetic reports under
`target/dist/`. See [archive verification](docs/installation.md#verify-a-pilot-archive)
for recipient commands.

## Prepare a binary release

Run [Prepare Zorki release](.github/workflows/release.yml) from `main` in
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

1. Leave **Attest the assets and create a draft for manual publication**
   unchecked for the candidate run. Preflight requires **All checks passed**
   in the current successful `main` push CI attempt for each SHA. Record the
   candidate run ID, attempt, workflow SHA and full source SHA from the summary.
   Confirm that the four native jobs passed and both privileged jobs were
   skipped. Download and verify both artifacts from the approved run. Set
   `candidate_run` to that run ID.

   ```sh
   candidate_dir=$(mktemp -d)
   gh run download "$candidate_run" --repo zorki-labs/zorki \
     --name release-assets --dir "$candidate_dir/assets"
   gh run download "$candidate_run" --repo zorki-labs/zorki \
     --name homebrew-formula --dir "$candidate_dir/formula"
   python3 -B tools/distribution/assets.py --version 0.1.0 "$candidate_dir/assets"
   shasum -a 256 "$candidate_dir/assets/SHA256SUMS" "$candidate_dir/formula/zorki.rb"
   ```

   Review the source archive, both SBOMs and the formula with the local
   checks below. Confirm that the two hashes match the approved attempt's
   summary and record them with that attempt.

2. Select **Attest the assets and create a draft for manual publication**.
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

3. Before publishing, download all draft attachments and the formula
   artifact from that draft run into new directories. Compare both digests
   against the approved candidate, and verify provenance and exact assets.
   GitHub authenticates the workflow revision for the signed manifest. The
   SLSA build definition records the Cargo `version` and `candidate_sha` and
   lists both Git inputs in `resolvedDependencies`. The verifier checks the
   workflow ref and SHA and compares both signed Git inputs to the expected
   commits. It compares the verified Fulcio certificate's `runInvocationURI`
   to the exact draft run and attempt and checks that the signed predicate
   identifies the same invocation. The manifest also covers the source archive,
   whose Git metadata and contents must match the selected source SHA.
   [Fulcio certificate extensions](https://github.com/sigstore/fulcio/blob/main/docs/oid-info.md)
   Run these commands from a checkout with the approved commit available
   locally. Set `candidate_sha` to the approved SHA. Take `draft_run` and
   `draft_attempt` from the Actions run and attempt that created the draft.
   Set `manifest_sha256` and `formula_sha256` to the reviewed candidate digests
   and `tag` to the draft version.
   [GitHub CLI asset downloads](https://cli.github.com/manual/gh_release_download)

   ```sh
   tag=v0.1.0
   (
     set -eu
     review_dir=$(mktemp -d)
     formula_dir=$(mktemp -d)
     gh release download "$tag" --repo zorki-labs/zorki --dir "$review_dir"
     gh run download "$draft_run" --repo zorki-labs/zorki --name homebrew-formula --dir "$formula_dir"
     printf '%s  %s\n' "$manifest_sha256" "$review_dir/SHA256SUMS" "$formula_sha256" "$formula_dir/zorki.rb" \
       | shasum -a 256 -c
     workflow_sha=$(gh run view "$draft_run" --repo zorki-labs/zorki --attempt "$draft_attempt" --json headSha --jq .headSha)
     python3 -B tools/distribution/provenance.py --version "${tag#v}" \
       --source-commit "$candidate_sha" --workflow-commit "$workflow_sha" \
       verify --run-id "$draft_run" --run-attempt "$draft_attempt" \
       --subject "$review_dir/SHA256SUMS" --bundle "$review_dir/zorki-build-provenance.sigstore.json"
     python3 -B tools/distribution/assets.py --version "${tag#v}" --with-provenance "$review_dir"
     uv run --offline --no-project --python 3.13 python tools/distribution/source.py \
       --version "${tag#v}" --source-commit "$candidate_sha" "$review_dir/zorki-${tag#v}-source.tar.gz"
   )
   ```

   Proceed only if all checks succeed. Keep the verified attachments fixed
   through publication. If the remote tag is absent, create it at the
   approved SHA with a push without force.

   ```sh
   git push origin "$candidate_sha:refs/tags/$tag"
   ```

   Run the tag check immediately before clicking **Publish release** in
   GitHub. It requires the remote tag to exist and resolve to the verified
   source SHA. Stop if the check fails. Keep the tag fixed through publication
   and verify it and the published assets from a fresh download.
   [GitHub Releases API](https://docs.github.com/en/rest/releases/releases#create-a-release)

   ```sh
   sh tools/distribution/check_tag.sh "$tag" "$candidate_sha" origin
   ```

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
and point `release_assets` at the downloaded release asset directory.

```sh
version=0.1.0
python3 -B tools/distribution/sbom.py --target aarch64-unknown-linux-gnu \
  --verify-inventory "$release_assets/zorki-$version-linux-arm64.cdx.json"
python3 -B tools/distribution/sbom.py --target x86_64-unknown-linux-gnu \
  --verify-inventory "$release_assets/zorki-$version-linux-amd64.cdx.json"
```

To verify a published archive, download it and its `.sha256` file. On macOS
use `shasum -a 256 -c` in place of `sha256sum --check`.

```sh
archive=zorki-0.1.0-linux-amd64.tar.gz
sha256sum --check "$archive.sha256"
gh attestation verify "$archive" --repo zorki-labs/zorki \
  --signer-workflow zorki-labs/zorki/.github/workflows/release.yml \
  --deny-self-hosted-runners
```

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

## Privacy review

Describe the relevant checks in the change description. For documentation
changes, check the links, field names and distinction between shipped behavior
and proposals. For a change to data handling, include the following evidence.

1. **Map the data.** Name each new input, its purpose and the smallest fields
   needed. List where each field appears, including errors, debug output
   and saved artifacts. Explain when the data disappears. Update
   [SECURITY.md](SECURITY.md) and the affected report guide when behavior changes.
2. **Test disclosure.** Use temporary home and project directories. Put distinct
   synthetic markers in excluded fields, an absolute path, an unsupported
   setting and malformed input. Assert that markers are absent from stdout,
   stderr, debug output and any affected API. Also assert that an
   allowed control value survives. Check default and verbose output where
   supported. Keep real user data out of fixtures and CI logs.
3. **Test scope.** Verify that CI and redirected discovery stop before the
   first read without explicit opt-in. Test skipped links, oversized inputs
   and partial reads. A skipped source must remain visible as a coverage gap.
4. **Test offline operation.** Review new dependencies for network and storage
   defaults. With dependencies already built, run the affected scenarios with
   outbound access blocked. Check attempted connections as well as failures.
   Check that
   the run leaves no report, cache or snapshot behind by default.
5. **Test conclusions.** Include a counterexample where a declared capability
   is unavailable or unverified. Confirm that the output describes the
   declaration and leaves actual use unknown.

For distribution, test the packaged executable in a clean directory without
network access or developer tools. Record the platform and any limitations.
Fetching build dependencies is separate from running the installed product.

## Core public API

[The reference](crates/zorki-core/api/public-api.txt) lists reachable items from
`zorki-core`, including fields, re-exports, methods and implementations.
MCP callers can handle repeated keys through `zorki_core::mcp::ErrorKind::DuplicateJsonKey`.
The inventory uses `cargo-public-api` 0.53.0, `nightly-2026-12-01` and
`aarch64-apple-darwin` with the crate's default features. It omits blanket
implementations and retains auto-trait implementations such as `Send`,
`Sync`, `Unpin` and `UnwindSafe`. Generation uses `target/core-public-api`
and locally cached dependencies. Ordinary Cargo checks use stable Rust.

Prepare the optional development tools explicitly.

```sh
cargo install --locked --version 0.53.0 cargo-public-api
rustup toolchain install nightly-2026-12-01 --profile minimal
rustup target add aarch64-apple-darwin --toolchain nightly-2026-12-01
```

Check the reference and review any reported diff.

```sh
sh crates/zorki-core/api/check.sh check
```

After approving an intentional API change, regenerate the reference and
review the resulting Git diff. The script replaces the reference only after
the generator succeeds and emits a nonempty listing.

```sh
sh crates/zorki-core/api/check.sh update
git diff -- crates/zorki-core/api/public-api.txt
```
