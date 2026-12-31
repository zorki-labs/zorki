# ZORKI

**See what your AI agents can access.**

Zorki is a local, read-only tool for inspecting Agent Skills, their scripts,
and MCP declarations. Review what the files say and compare what changed
between local snapshots or two MCP configurations.

## Try a synthetic Skill update

Try a synthetic formatter update from the checkout on macOS or Linux.
You need Rust 1.91 or later. The first build may download dependencies.

```sh
cargo build --release --locked --no-default-features --target-dir target/cli -p zorki
sh examples/demo.sh changes
```

```text
  Modified · report-format
    Project  .agents/skills/report-format
    SKILL.md body · Unchanged
    scripts/format.py · Modified
      + CAP-001 · Code in this file · current line 2
    + CAP-001 Network access · Code
      Code · scripts/format.py:2
      No matching direct instruction detected
      Check why the updated script needs network access.
```

The report points to the network call added in the script. Execution and
data transfer remain unknown.

The demo uses temporary data and runs offline after the build. It needs no
assistant, MCP server or account. [Browse the runnable examples](examples/README.md).

## Install from a checkout

With stable Rust 1.91 or later, run from the repository root.

```sh
cargo install --locked --path apps/cli --no-default-features
zorki --version
```

Use `--offline` after caching the locked dependencies. To keep the
installation separate, add `--root "$HOME/.local/opt/zorki"` and run the
binary from that directory's `bin/` subdirectory. [Cargo install](https://doc.rust-lang.org/cargo/commands/cargo-install.html)

### Platform support

| Platform | CLI support |
| --- | --- |
| macOS and Linux | Local discovery, Skill analysis and both baseline profiles. |
| Windows | Local-drive input and discovery. Links and reparse points have coverage limits. Baseline storage requires macOS or Linux. |

Local CLI pilot archives target macOS Apple Silicon and Linux ARM64. The
Linux archive requires glibc 2.34 or later. See [Contributing](CONTRIBUTING.md)
for build and verification commands. Public release downloads are planned.

### Verify a pilot archive

If you received a pilot archive, get its expected SHA-256 through the same
trusted channel as the published checksum. A match verifies the archive
against that checksum. Run these commands from the directory containing the
archive and its adjacent `.sha256` file. Select the package for your system.

```sh
package=zorki-0.1.0-aarch64-apple-darwin
# For Linux ARM64 use package=zorki-0.1.0-aarch64-unknown-linux-gnu
archive="$package.tar.gz"
expected=$(cat "$archive.sha256") &&
  case "$(uname -s)" in
    Darwin) actual=$(shasum -a 256 "$archive") ;;
    Linux)  actual=$(sha256sum "$archive") ;;
    *)      false ;;
  esac &&
  test "$actual" = "$expected" && tar -tvzf "$archive"
```

Check for one top-level package directory with `zorki`, `README.md`,
`LICENSE`, `THIRD-PARTY-LICENSES`, `RUST-STANDARD-LIBRARY-COPYRIGHT.html`,
`example/report-format/SKILL.md` and `example/report-format/scripts/format.py`.
Proceed after confirming the checksum and listing. The archive has no links,
and only `zorki` is executable.

```sh
mkdir zorki-pilot &&
  tar -xzf "$archive" -C zorki-pilot &&
  cd "zorki-pilot/$package" &&
  ./zorki inspect ./example/report-format
```

The packaged CLI runs offline without a developer toolchain. Look for
`CAP-001` at `scripts/format.py:2`. When installing the executable to another
location, keep the license and attribution files with it.

## Try a configuration comparison

Compare the bundled synthetic Codex files from the checkout.

```sh
./target/cli/release/zorki scan examples/codex/before.toml --cli
./target/cli/release/zorki diff examples/codex/before.toml examples/codex/after.toml --cli
```

The tracker gains one allow-list entry for `issues.update`. The docs server
stays disabled. If you have an installed binary, `zorki demo --cli` shows
the same comparison using embedded data.

## Check your own environment

From the checkout, these commands read your user locations and the current
project. To inspect another project, pass `--project DIR` to `list` or
`review`.

```sh
./target/cli/release/zorki list -v
./target/cli/release/zorki review --packages
```

`list -v` shows discovered Skills even with zero MCP servers. The report
separates manifest paths from local lock evidence. `review --packages` adds
static analysis of supported direct Python and shell scripts. Use `review`
for manifest-only analysis and `inspect DIR` to assess one explicitly selected
Skill before installation. Use `explain CAP-001` or `explain SKL-003` for the
built-in reference.

Use `snapshot --packages` to explicitly save a local package baseline and
`changes --packages` to compare against it. Select the same scope on both
commands. The ordinary `snapshot` and `changes` profile covers Skill
manifests and supported MCP declarations. See [local state handling](SECURITY.md#local-baselines).

`inspect DIR --json` writes one versioned machine report. Use
`--allow-redirected-output` when you intend to export local identifiers or
run discovery or inspection in CI. `Coverage: Limited` names possible code
that Zorki did not analyze, such as JavaScript or a script outside
`scripts/`. Zorki lists those files by name without opening them. A partial
inspection can return exit 1 with useful evidence. `review --packages` and
`changes --packages` cover only `SKILL.md` and direct `scripts/` entries, and
their reports state this scope. See the [JSON v1 contract](schemas/README.md)
and [schema](schemas/inspect-v1.schema.json).

### What the report shows

Zorki discovers user-level MCP declarations and supported user and project
Skill directories for Codex, Claude Code and Cursor. Reports distinguish
settings and observed evidence from runtime availability, account
permissions, Skill selection and execution.

## Browser build

From the checkout, build the embedded interface with npm and a supported
Node.js version (22.12 or later in the 22.x series, or 24 and later).

```sh
npm --prefix apps/web ci
npm --prefix apps/web run build
cargo build --release --locked --features browser
./target/release/zorki
```

In an interactive graphical session, the browser opens Explorer with the
local MCP report. Use **Open files** for explicit configuration files or
`./target/release/zorki --cli` for the terminal summary. Press Ctrl+C to
end the browser session. The embedded interface uses an authenticated local
connection. See [browser session security](SECURITY.md#browser-session).

## Privacy

Zorki analyzes local inputs without an external analysis service. Reports
can expose names of people, repositories or internal services. Review the
[data handling rules](SECURITY.md#local-processing-and-sharing) before sharing
output. Static findings identify what the selected files contain. They
leave execution, actual permissions and data transfer unknown.

## Development

See [Contributing](CONTRIBUTING.md) for development and verification.
`zorki-core` returns typed evidence and coverage synchronously. The CLI owns
file access and output. The browser API projects the same core results.

## License

Zorki is licensed under the [Apache License, Version 2.0](LICENSE).
Third-party components retain their own licenses and notices.
