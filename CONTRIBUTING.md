# Contributing to Zorki

Use stable Rust 1.91 or later with rustfmt and Clippy. Cargo builds the library
and CLI. Keep changes and documentation in English. Use
synthetic fixtures. Describe report semantics in the relevant public guide.
Keep core analysis synchronous and deterministic. Keep filesystem access,
platform integration and rendering in the application. Review public Rust
API changes against the [API reference](#core-public-api).

The [CI workflow](.github/workflows/ci.yml) checks formatting, runs Clippy
and workspace tests, and builds in release mode on Linux, macOS, and Windows.
It runs on pushes to `main` and pull requests targeting `main`.

Run from the repository root.

```sh
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo test -p zorki-core
cargo tree -p zorki-core
RUSTDOCFLAGS='-D warnings' cargo doc --locked --offline -p zorki-core --no-deps
cargo test --release --locked --offline -p zorki-core --test detection_quality \
  -- --ignored --nocapture --test-threads=1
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

For the CLI inventory release, build into its own target directory.

```sh
cargo build --release --locked --target-dir target/cli -p zorki
```

Validate the actual inspect JSON output and negative cases with the cached
development validator. Run the command once without `--offline` to prepare
its dependencies if the cache is empty.

```sh
uv run --offline --python 3.13 --script crates/zorki/tests/inspect_json_schema.py --cli target/cli/release/zorki
```

With the native [pilot archive](#local-pilot-archives) built and Python
dependencies cached, check the [GitLab pilot](examples/gitlab-ci/README.md)
using the installed adapter against a temporary synthetic checkout. Use the
package name for your build.

```sh
package=zorki-0.1.0-aarch64-apple-darwin
uv run --offline --python 3.13 --script examples/gitlab-ci/check.py \
  --archive "target/dist/$package/$package.tar.gz"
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
GitHub Actions. Enter the stable Cargo version, such as `0.1.0`. The workflow
builds the selected commit with Rust 1.91.0 on four GitHub-hosted runners.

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

1. For a candidate run, leave **Attest the assets and create a draft for manual
   publication** unchecked. Review the `release-assets` and `homebrew-formula`
   artifacts. Record the full source commit SHA from the run summary.
2. Select that option and enter the full SHA of the approved candidate in
   `candidate_sha`. The draft run must resolve `main` to that SHA. If `main`
   advanced, run and review a new candidate before preparing a draft.
   Check the draft's commit, generated notes, and assets. The release includes
   two Linux archives, their `.sha256` and `.cdx.json` files, the source
   archive, `SHA256SUMS` and `zorki-build-provenance.sigstore.json`. This gives
   seven payloads, eight attestation subjects and nine uploaded attachments.
   GitHub's automatic source links are separate. The workflow checks
   that the asset directory matches the signed manifest exactly and uploads
   the verified files and provenance bundle. An existing release or a tag
   pointing to another commit stops draft preparation. If an upload stops
   partway, inspect the existing draft before retrying.
   [GitHub CLI release creation](https://cli.github.com/manual/gh_release_create)
3. Before publishing, download all draft attachments into a new directory.
   Verify `SHA256SUMS` against the approved full `candidate_sha` using the
   downloaded bundle, then check the exact attachment set and file checksums.
   Run these commands from a checkout whose `origin` points to
   `zorki-labs/zorki`, with `candidate_sha` set and the approved commit
   available locally. Set `tag` to the draft version.
   [GitHub CLI asset downloads](https://cli.github.com/manual/gh_release_download)

   ```sh
   tag=v0.1.0
   (
     set -eu
     review_dir=$(mktemp -d)
     gh release download "$tag" --repo zorki-labs/zorki --dir "$review_dir"
     gh attestation verify "$review_dir/SHA256SUMS" --repo zorki-labs/zorki \
       --bundle "$review_dir/zorki-build-provenance.sigstore.json" \
       --signer-workflow zorki-labs/zorki/.github/workflows/release.yml \
       --source-ref refs/heads/main --source-digest "$candidate_sha" --deny-self-hosted-runners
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
   GitHub. It requires the remote tag to exist and resolve to the attested
   SHA. Stop if the check fails. Keep the tag fixed through publication and
   verify it and the published assets from a fresh download.
   [GitHub Releases API](https://docs.github.com/en/rest/releases/releases#create-a-release)

   ```sh
   sh tools/distribution/check_tag.sh "$tag" "$candidate_sha" origin
   ```

To repeat assembly locally, install GNU Binutils (`readelf` or `greadelf`)
and prepare the pinned schema and Python validator once. The schema download
verifies each file against a locked SHA-256. With those inputs cached,
assemble the two downloaded Linux `native-<target>` directories offline with
the candidate commit checked out.

```sh
mkdir -p target/dist
schema_dir="$PWD/target/dist/cyclonedx-1.6"
python3 tools/distribution/sbom.py --fetch-schemas "$schema_dir"
uv run --no-project --python 3.13 --with-requirements integrations/ci/requirements.txt \
  python -c 'import jsonschema'
ZORKI_CYCLONEDX_SCHEMA_DIR="$schema_dir" \
  uv run --offline --no-project --python 3.13 --with-requirements integrations/ci/requirements.txt \
    python tools/distribution/test_release.py
uv run --offline --no-project --python 3.13 --with-requirements integrations/ci/requirements.txt \
  python tools/distribution/release.py --version 0.1.0 --schema-dir "$schema_dir" \
    --source-commit "$(git rev-parse HEAD)" --inputs native-builds --output prepared
```

To verify a published archive, download it and its `.sha256` file. On macOS
use `shasum -a 256 -c` in place of `sha256sum --check`.

```sh
archive=zorki-0.1.0-x86_64-unknown-linux-gnu.tar.gz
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
example path. After installation, Zorki runs offline. `brew test` checks
`CAP-001`, `scripts/format.py:2` and complete coverage.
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
