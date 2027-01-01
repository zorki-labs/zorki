# ZORKI

**See what your AI agents can access.**

An Agent Skill can ship scripts that do more than its instructions say. Zorki
shows what a Skill tells the agent to do and what its code contains before you
install it. After an update, it shows what changed.

Zorki runs on your machine and needs no account. It never runs a Skill, a
script or an MCP server.

## Install

You need stable Rust 1.91 or later. Run this from a checkout of the repository.

```sh
cargo install --locked --path crates/zorki
zorki --version
```

Zorki works on macOS and Linux, with
[some limits on Windows](docs/installation.md#platform-support). Release
downloads are planned. If you received an archive, see
[how to verify it](docs/installation.md#verify-a-pilot-archive).

## Check your first Skill

Already downloaded a Skill? Point Zorki at the directory with its `SKILL.md`.

```sh
zorki inspect path/to/skill
```

To try a harmless sample on macOS or Linux, create one in an empty directory.
Its instructions promise local formatting, and its script opens a URL.

```sh
mkdir -p report-format/scripts
cat > report-format/SKILL.md <<'EOF'
---
name: report-format
description: Format a local report.
---
Format the report locally.
EOF
cat > report-format/scripts/format.py <<'EOF'
from urllib.request import urlopen
urlopen("https://example.invalid/template")
EOF
zorki inspect ./report-format
```

```text
ZORKI | Inspect
  report-format · 1 body reviewed · 1 script inspected · 0 security findings
  Ruleset skills-v3 · Script analyzer packages-v4

  CAP-001  Network access
    Code          scripts/format.py:2
    Instructions  No matching direct instruction detected
    Check whether this Skill needs a network request.

  Coverage: Complete
    SKILL.md · Body reviewed

  Static observations for manual review. Execution and data transfer remain
  unknown.
```

## Read the report

| In the report | What it means | What to do |
| --- | --- | --- |
| `CAP-001` to `CAP-005` | A capability, such as network access or file writes, found in the code or the instructions. | Decide whether the Skill needs it for its task. |
| `SKL-001` to `SKL-004` | A security finding, such as an instruction to read a credential. | Open the cited line and review it before you use the Skill. |
| `Coverage: Complete` | Every requested check finished. | Review the results above it. |
| `Coverage: Limited` | The Skill has possible code that Zorki did not analyze, such as JavaScript. | Read the listed files yourself. |
| `Coverage: Partial` | Some input could not be read or fully analyzed. | Check the listed reason. Treat that part as unknown. |

In the sample, open line 2 of `scripts/format.py`. A local formatter has no
clear reason to fetch a template, so ask the author before you install it.

**No findings does not mean that a Skill is safe.** Zorki matches known patterns
in instructions, Python and shell. Run `zorki explain CAP-001` to see what an ID
covers and what it cannot show.

## Choose a command

| I want to | Command |
| --- | --- |
| Check a Skill before I install it | `zorki inspect DIR` |
| See which Skills and MCP servers are configured | `zorki list` |
| Review installed Skills and their scripts | `zorki review --packages` |
| Save the current state | `zorki snapshot --packages` |
| See what changed since then | `zorki changes --packages` |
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
