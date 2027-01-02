# Develop Zorki

Start with the [contributor guide](../CONTRIBUTING.md) for the everyday commands.
This page explains how to reproduce each CI check, build an archive and review
the public Rust API.

## Continuous integration

The [CI workflow](../.github/workflows/ci.yml) runs on pushes to `main` and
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

Run the nine [synthetic examples](../examples/README.md) and check the README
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
[GitLab pilot](../examples/gitlab-ci/README.md) with synthetic data.
The JSON check also simulates GitHub Actions and GitLab CI/CD with pipes and a
pseudo-terminal. It compares native project summaries with the adapter on
equivalent Skill selections. The adapter pilot uses a packaged CLI and checks
its counts-only output. Hosted checks run separately.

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

### Trace project input isolation

On Linux with `strace`, run this check as an unprivileged user with a locally
built binary. It compares normal discovery with the explicit project check
and traces input opens, denied access, and consent refusal on synthetic paths.

```sh
cargo build --release --locked --target-dir target/cli -p zorki
python3 crates/zorki/tests/project/filesystem.py target/cli/release/zorki
```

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
[CI installer](../tools/ci/cargo_deny.py) pins the Linux x86-64 digest and
verifies it before writing the executable.

```sh
export RUSTUP_TOOLCHAIN=1.91.0
cargo fetch --locked
cargo deny fetch db
cargo deny --locked --offline check advisories sources
python3 -m unittest discover -s tools/ci
```

The last command tests the CI installer without a network. The download step
reports an unavailable advisory database. Rerun it once the database is
reachable. The offline check can block an unrelated pull
request when RustSec publishes an advisory for a locked version. Inspect
the dependency path and update the affected dependency in a reviewed change.
If an exception is necessary, record its advisory ID, justification and
removal condition in [deny.toml](../deny.toml). The check covers known
vulnerabilities, yanked versions, unapproved sources and RustSec
`unsound` advisories across the locked graph. It blocks unmaintained
dependencies when they are direct workspace dependencies. Release license
notices are collected by [notices.py](../tools/distribution/notices.py).
Dependency checks run during development. Zorki runs offline after installation.

[Dependabot](../.github/dependabot.yml) groups weekly Cargo and GitHub Actions
version updates by ecosystem, with a seven-day cooldown. Security updates
are exempt from the cooldown. Maintainers review update pull requests before
merging. [Dependabot cooldown reference](https://docs.github.com/en/code-security/reference/supply-chain-security/dependabot-options-reference#cooldown)

### All checks passed

The final check depends directly on every required job. A failure, skip
or cancellation in any dependency fails the check.

## Performance measurements

Use the release executable and synthetic workloads for performance
measurements. Record the platform, Rust version, inputs and timing method.

## Build a local archive

Use Python 3.9 or later and a cached Cargo toolchain with Rust documentation
on macOS or Linux (ARM64 or x86-64). The build uses a fresh release target
directory. It writes the archive and SHA-256 file under
`target/dist/<package>/`. The archive contains only the CLI, recipient README,
the project license, third-party notices and the two formatter fixtures from
the existing examples.
The build remaps local source, home, Cargo cache, toolchain and build
paths and checks the executable bytes for those prefixes before packaging.
Its temporary compiler wrapper appends remaps after Cargo selects its flags.
An outer wrapper supplied through `RUSTC_WRAPPER` is chained by this wrapper.
[Rust path remapping](https://doc.rust-lang.org/rustc/remap-source-paths.html)

The build reads the target's locked normal Cargo dependency graph and
includes cached license and attribution text for that graph. The compiler
invocation for the CLI supplies the sysroot for the Rust Standard Library
copyright document and its license texts. Missing license materials stop the
build.
[Cargo metadata reference](https://doc.rust-lang.org/cargo/commands/cargo-metadata.html)

```sh
archive=$(python3 tools/distribution/archive.py build | sed -n 1p)
python3 tools/distribution/archive.py verify "$archive"
```

The build prints the archive path and then the checksum path. Both files stay
in their own generation under `target/dist/.generations/`, and
`target/dist/<package>/` links to the latest one. Copy both files from the
same printed directory.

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
python3 tools/distribution/check.py "$archive" \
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
Run the [examples](../examples/README.md) with that executable as well.

For an offline source installation check, select a new user-owned root.

```sh
install_root=$(mktemp -d)
cargo install --locked --offline --path crates/zorki --root "$install_root"
"$install_root/bin/zorki" --version
cargo uninstall --root "$install_root" zorki
```

Record the source revision, local changes, archive sizes and hashes, target
runtime and test results. Keep artifacts and synthetic reports under
`target/dist/`. See [Install on Linux](installation.md#install-on-linux)
for recipient commands.

## Build and verify a local OCI image

Build the Linux release archives with the [existing archive tooling](#build-a-local-archive)
from one reviewed commit. Keep each archive beside its `.sha256` file.
Use Docker with Buildx, a multi-platform image store and API 1.49 or later
on the client and server. Install Python 3 and GNU `readelf` or `greadelf`
on the build host. The verification runs both Linux architectures, so use
a builder that can execute both or has emulation enabled. See the
[Docker image inspect API requirement](https://docs.docker.com/reference/cli/docker/image/inspect/)
and [Docker Engine API version matrix](https://docs.docker.com/reference/api/engine/).

Review a single input manifest that ties both archive hashes to the full
source commit. For release assets, confirm the archive hashes against the
release manifest and verify the source attestation before approving the
input manifest. The local manifest has this shape.

```json
{
  "version": "0.1.1",
  "sourceCommit": "<full-reviewed-git-sha>",
  "archives": {
    "zorki-0.1.1-linux-amd64.tar.gz": "<reviewed-amd64-sha256>",
    "zorki-0.1.1-linux-arm64.tar.gz": "<reviewed-arm64-sha256>"
  }
}
```

Use the SHA-256 recorded when that manifest was approved.

```sh
version=0.1.1
python3 tools/distribution/oci.py --version "$version" \
  --source-commit "$reviewed_source_sha" --tag zorki:local \
  --manifest /path/to/reviewed-oci-inputs.json \
  --manifest-sha256 "$reviewed_manifest_sha256" \
  --amd64 "path/to/zorki-$version-linux-amd64.tar.gz" \
  --arm64 "path/to/zorki-$version-linux-arm64.tar.gz"
```

The command verifies both archives against the reviewed manifest and checks
their Linux ABI. It stages the verified executables and notices and loads
the image for `linux/amd64` and `linux/arm64` under a temporary tag. It
checks the installed binaries and notices against the archives, compares
CLI output with both extracted binaries, and runs a synthetic job supplied
to `sh` on stdin. After both platforms pass it assigns the requested tag.
Add `--samples 12` to measure startup with the image already loaded.

```sh
docker run --rm --network none --read-only \
  --mount "type=bind,source=$PWD,target=/workspace,readonly" \
  zorki:local zorki check /workspace --ci
```

The image uses a numeric non-root UID and GID of 65532. The mounted checkout
must be readable and its directories searchable by that user. The local
verification includes a restricted mount and checks that it fails safely.
Bind sources must exist on the Docker daemon host. A missing source fails
before the container starts. See [Docker bind mounts](https://docs.docker.com/engine/storage/bind-mounts/#syntax).
BusyBox provides `sh` and `grep`. The two pinned bases supply glibc and
`libgcc_s`. Python and build tools are used on the host only.
See the [GitLab Docker executor requirements](https://docs.gitlab.com/runner/executors/docker/#configure-a-docker-entrypoint).

## Core public API

[The reference](../crates/zorki-core/api/public-api.txt) lists reachable items from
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
