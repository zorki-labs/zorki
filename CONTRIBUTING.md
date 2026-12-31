# Contributing to Zorki

Use stable Rust 1.91 or later with rustfmt and Clippy. Cargo builds the library
and CLI without Node.js. Keep changes and documentation in English. Use
synthetic fixtures. Describe report semantics in the relevant public guide.
Keep core analysis synchronous and deterministic. Keep filesystem access,
platform integration and rendering in the application. Review public Rust
API changes against the [API reference](#core-public-api).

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
cargo check --locked --offline -p zorki --all-targets --no-default-features \
  --target x86_64-pc-windows-gnu --target-dir target/windows-check
```

The cross-check compiles the CLI and Windows tests. Run
`cargo test --locked --offline -p zorki --no-default-features` on Windows
to verify native filesystem and command behavior.

Run the nine [synthetic examples](examples/README.md) and check the README
excerpt using Cargo's test binary on macOS or Linux.

```sh
cargo test --locked --offline -p zorki --test cli examples::
```

Use `cargo lint-complexity` for an optional review of long or complex
functions. Clippy flags candidates for splitting by responsibility.

For the CLI inventory release, build into its own target directory.

```sh
cargo build --release --locked --no-default-features --target-dir target/cli -p zorki
```

Validate the actual inspect JSON output and negative cases with the cached
development validator. Run the command once without `--offline` to prepare
its dependencies if the cache is empty.

```sh
uv run --offline --python 3.13 --script apps/cli/tests/inspect_json_schema.py --cli target/cli/release/zorki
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

For the browser build also run the frontend checks and the application suite
with the `browser` feature enabled.

```sh
npm --prefix apps/web ci
npm --prefix apps/web run lint
npm --prefix apps/web run build
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features
```

Biome formats the frontend and lints the hand-written source. Run
`npm --prefix apps/web run format` to apply the formatter. Use single quotes in
TypeScript imports. When changing the local Protocol Buffers schema, regenerate
and check in the browser client with `npm --prefix apps/web run generate`.

Use the release executable and synthetic workloads for performance
measurements. Record the platform, Rust version, inputs and timing method.
Review [SECURITY.md](SECURITY.md) when a change touches files, report fields
or diagnostics.

## Local pilot archives

Use Python 3.9 or later and the cached Cargo toolchain on macOS Apple Silicon
or Linux ARM64. The build uses a fresh release target directory with default
features disabled. It writes the archive and SHA-256 file under
`target/dist/<package>/`. The archive contains only the CLI, recipient
README, the project license, third-party notices and the two formatter
fixtures from the existing examples.
The build remaps local source, home, Cargo cache, toolchain and build
paths and checks the executable bytes for those prefixes before packaging.
Its temporary compiler wrapper appends remaps after Cargo selects its flags.
An outer wrapper supplied through `RUSTC_WRAPPER` is chained by the pilot wrapper.
[Rust path remapping](https://doc.rust-lang.org/rustc/remap-source-paths.html)

The build reads the target's locked normal Cargo dependency graph without
default features and includes cached license and attribution text for that
graph. The compiler invocation for the CLI supplies the sysroot for the Rust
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
uv run --offline --python 3.13 --script apps/cli/tests/inspect_json_schema.py \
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
cargo install --locked --offline --path apps/cli --no-default-features --root "$install_root"
"$install_root/bin/zorki" --version
cargo uninstall --root "$install_root" zorki
```

Record the source revision, local changes, archive sizes and hashes, target
runtime and test results. Keep artifacts and synthetic reports under
`target/dist/`. See [archive verification in the README](README.md#verify-a-pilot-archive)
for recipient commands.

## Privacy review

Describe the relevant checks in the change description. For documentation
changes, check the links, field names and distinction between shipped behavior
and proposals. For a change to data handling, include the following evidence.

1. **Map the data.** Name each new input, its purpose and the smallest fields
   needed. List where each field appears, including errors, debug output, RPC
   payloads and saved artifacts. Explain when the data disappears. Update
   [SECURITY.md](SECURITY.md) and the affected report guide when behavior changes.
2. **Test disclosure.** Use temporary home and project directories. Put distinct
   synthetic markers in excluded fields, an absolute path, an unsupported
   setting and malformed input. Assert that markers are absent from stdout,
   stderr, debug output and any affected API or UI. Also assert that an
   allowed control value survives. Check default and verbose output where
   supported. Keep real user data out of fixtures and CI logs.
3. **Test scope.** Verify that CI and redirected discovery stop before the
   first read without explicit opt-in. Test skipped links, oversized inputs
   and partial reads. A skipped source must remain visible as a coverage gap.
4. **Test offline operation.** Review new dependencies for network and storage
   defaults. With dependencies already built, run the affected scenarios with
   outbound access blocked. Check attempted connections as well as failures.
   The browser build may use its authenticated loopback session. Check that
   the run leaves no report, cache or snapshot behind by default.
5. **Test conclusions.** Include a counterexample where a declared capability
   is unavailable or unverified. Confirm that the output describes the
   declaration and leaves actual use unknown.

For distribution, test the packaged executable in a clean directory without
network access or developer tools. Record the platform and any limitations.
Fetching build dependencies is separate from running the installed product.

## Core public API

[The reference](packages/core/api/public-api.txt) lists reachable items from
`zorki-core`, including fields, re-exports, methods and implementations.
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
sh packages/core/api/check.sh check
```

After approving an intentional API change, regenerate the reference and
review the resulting Git diff. The script replaces the reference only after
the generator succeeds and emits a nonempty listing.

```sh
sh packages/core/api/check.sh update
git diff -- packages/core/api/public-api.txt
```
