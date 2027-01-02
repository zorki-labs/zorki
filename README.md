![Zorki](docs/assets/zorki-readme-cover.svg)

**See what your AI agents can access.**

An Agent Skill can ship scripts that do more than its instructions say. Zorki
shows what a Skill tells the agent to do and what its code contains before you
install it. After an update, it shows what changed.

Zorki runs on your machine and needs no account. It never runs a Skill, a
script or an MCP server.

## Install

### macOS

Use [Homebrew](https://brew.sh/). It compiles Zorki on your Mac and installs
Rust for the build if needed.

```sh
brew install zorki-labs/tap/zorki
```

### Linux

Use Homebrew to install a prebuilt executable.

```sh
brew install zorki-labs/tap/zorki
```

Without Homebrew, download the archive for your processor from the
[latest release](https://github.com/zorki-labs/zorki/releases/latest). Choose
`linux-amd64` for Intel or AMD and `linux-arm64` for ARM. It needs glibc 2.34
or later. Download the matching `.sha256` file and follow the steps to
[verify and extract the archive](docs/installation.md#verify-and-extract-the-archive).

### Build from source

On Windows, or if you prefer to compile Zorki yourself, use stable Rust 1.91 or
later. Cargo's bin directory (usually `~/.cargo/bin`) must be on `PATH`. The
first build may download dependencies.

```sh
git clone https://github.com/zorki-labs/zorki.git
cd zorki
```

```sh
cargo install --locked --path crates/zorki
```

See [Installation](docs/installation.md) for platform support, checksums,
updates and removal.

## Quick start

Inspect a built-in Skill that promises to format reports locally.
The demo runs offline and needs no installed Skills or MCP servers.

```sh
zorki demo
```

From an unpacked archive, run `./zorki` in place of `zorki`.

```text
Zorki · Built-in Skill demo
  Coverage: Complete
  1 instruction file selected · 1 body reviewed · 1 script inspected
  0 security findings · 1 code capability to review
  report-format promises to format a report locally.

  review[CAP-001] Network access
    Code          scripts/format.py:2
    Instructions  No matching direct instruction detected
    Check whether this Skill needs a network request.
    Help  zorki explain CAP-001
```

### Check your project

Project Check is available in development builds. To try it from this
checkout, [build from source](#build-from-source) and run the following
command from the directory you want to check.

```sh
zorki check .
```

Zorki checks the project's Skills, supported scripts and declared MCP
servers. See the [project check guide](docs/usage.md#check-a-project)
for supported locations and coverage.

For CI logs, use the same check with counts-only output.

```sh
zorki check . --ci
```

See [CI exit statuses](docs/ci.md#check-a-selected-checkout).

### Check your first Skill

Point Zorki at the directory containing the downloaded Skill's `SKILL.md`.

```sh
zorki inspect path/to/skill
```

## Read the report

| In the report | What it means | What to do |
| --- | --- | --- |
| `CAP-001` to `CAP-005` | A capability, such as network access or file writes, found in the code or the instructions. | Decide whether the Skill needs it for its task. |
| `SKL-001` to `SKL-004` | A security finding, such as an instruction to read a credential. | Open the cited line and review it before you use the Skill. |
| `Coverage: Complete` | Every requested check finished. | Review the findings and capabilities below it. |
| `Coverage: Limited` | The Skill has possible code that Zorki did not analyze, such as JavaScript. | Read the listed files yourself. |
| `Coverage: Partial` | Some input could not be read or fully analyzed. | Check the listed reason. Treat that part as unknown. |

Line 2 of the [sample script](crates/zorki/tests/fixtures/packages/network.txt#L2)
fetches a template over the network. Before installing a Skill like this,
ask the author why a local formatter needs network access.

**No findings does not mean that a Skill is safe.** Zorki matches known patterns
in instructions, Python and shell. Run `zorki explain CAP-001` to see what an ID
covers and what it cannot show.

## Choose a command

| I want to | Command |
| --- | --- |
| Try the built-in Skill demo | `zorki demo` |
| Check one checkout | `zorki check .` |
| Check a Skill before I install it | `zorki inspect DIR` |
| See which Skills and MCP servers are configured | `zorki list` |
| Review installed Skills and their scripts | `zorki review --packages` |
| Save the current state | `zorki snapshot --packages` |
| See what changed since then | `zorki changes --packages` |
| Try the built-in MCP comparison | `zorki demo mcp` |
| Compare two MCP configuration files | `zorki diff BEFORE AFTER` |
| Understand an ID from a report | `zorki explain CAP-001` |

Zorki finds Skills and MCP declarations for Codex, Claude Code and Cursor.
Reports can contain the names of people, repositories or internal services, so
review them before you share them.

## Learn more

- [User guide](docs/usage.md) for each task, step by step
- [Installation](docs/installation.md) for platforms, updates and archives
- [CI and JSON](docs/ci.md) for pipelines and other tools
- [Runnable examples](examples/README.md) with synthetic data
- [Security and privacy](SECURITY.md) for what Zorki reads, stores and shows
- [Contributing](CONTRIBUTING.md) for development and verification

## License

Zorki is licensed under the [Apache License, Version 2.0](LICENSE).
Third-party components retain their own licenses and notices.
