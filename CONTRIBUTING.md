# Contributing to Zorki

Bug reports, missed detections and false positives are all useful. Reproduce
them with synthetic data and leave out real configurations, names and paths.
Report suspected vulnerabilities [privately](SECURITY.md#reporting-vulnerabilities).

## Set up

You need Git and stable Rust 1.91 or later with rustfmt and Clippy. Some of the
extra checks also need Python 3.13 and uv.

```sh
git clone https://github.com/zorki-labs/zorki.git
cd zorki
cargo fetch --locked
cargo run -p zorki -- demo
```

`crates/zorki-core` analyzes inputs in memory. `crates/zorki` is the CLI. It
reads files and prints reports.

## Check your change

Run these commands before you open a pull request.

```sh
cargo fmt --all --check
cargo clippy --locked --offline --workspace --all-targets -- -D warnings
cargo test --locked --offline --workspace
```

Some changes need one more check.

| If you change | Also run |
| --- | --- |
| Detection rules or script analysis | [Detection quality](docs/development.md#detection-quality) |
| JSON output, the CI adapter or packaging | [Integration](docs/development.md#integration) |
| The public API of `zorki-core` | [Public API check](docs/development.md#core-public-api) |
| File access on Windows | [Windows cross-check](docs/development.md#checks-linux-macos-windows) |
| Dependencies | [Dependency audit](docs/development.md#dependencies) |
| GitHub Actions workflows | [Lint](docs/development.md#lint) |

## Code and documentation

- Write code, documentation, tests and CLI output in English.
- Keep core analysis synchronous and deterministic. Put filesystem access,
  platform integration and rendering in the application.
- Use synthetic fixtures. Test both successful and failing inputs.
- Never run a discovered script, command, Skill or MCP server.
- Update the relevant guide when behavior changes. Describe report semantics
  in the [user guide](docs/usage.md) or the [JSON contract](schemas/README.md).
  The test suite compares some excerpts with real output.
- Review [SECURITY.md](SECURITY.md) when a change touches file access, report
  fields or diagnostics.

## Commits and pull requests

Follow [Conventional Commits](https://www.conventionalcommits.org/en/v1.0.0/).
Start the summary with an imperative verb.

```text
feat(cli): add a configuration diff command
fix(core): keep evidence after a partial read
```

Use `feat`, `fix`, `perf`, `docs`, `refactor`, `test`, `build`, `ci` or
`chore`. Mark a breaking change with `!` and explain the migration in a
`BREAKING CHANGE:` footer.

Fill in the pull request template. If you could not run a check, say so.

## Continuous integration

Every pull request runs the [CI workflow](.github/workflows/ci.yml) on Linux,
macOS and Windows. `All checks passed` must succeed. To reproduce a failed
check, see [Develop Zorki](docs/development.md#continuous-integration).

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
   Check that the run leaves no report, cache or snapshot behind by default.
5. **Test conclusions.** Include a counterexample where a declared capability
   is unavailable or unverified. Confirm that the output describes the
   declaration and leaves actual use unknown.

For distribution, test the packaged executable in a clean directory without
network access or developer tools. Record the platform and any limitations.
Fetching build dependencies is separate from running the installed product.

## Core public API

Review changes to the public API of `zorki-core` explicitly. The
[reference](crates/zorki-core/api/public-api.txt) lists every public item. See
[how to check and update it](docs/development.md#core-public-api).

## Prepare a binary release

Maintainers follow [Release Zorki](docs/releasing.md). That guide also describes
the [build provenance](docs/releasing.md#build-provenance) recorded for each
release.
