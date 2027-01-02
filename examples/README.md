# Zorki examples

Start with [the formatter update](#what-changed-in-a-skill-update). Run the
examples from the checkout on macOS or Linux. They use synthetic inputs and
standard shell utilities, with no assistant, MCP server or account. Build the
CLI with Rust 1.91 or later. The first build may fetch dependencies.

```sh
cargo build --release --locked --target-dir target/cli -p zorki
sh examples/demo.sh
```

The runner works offline after the build and removes its temporary project,
home and state on exit. On interruption, it sends SIGTERM to the current
Zorki process and force-stops it if it is still running after one second.
To use another binary, give its path after the example
name, as in `sh examples/demo.sh changes "./builds/zorki local"`. A relative
binary path is resolved from the directory where you invoke the runner.

For a downstream merge request job, see the [GitLab CI pilot](gitlab-ci/README.md).

| What do you want to check? | Run | Zorki commands |
| --- | --- | --- |
| [What changed in a Skill update?](#what-changed-in-a-skill-update) | `sh examples/demo.sh changes` | `snapshot --packages`, `changes --packages` |
| [What evidence does a skipped file leave?](#what-evidence-does-a-skipped-file-leave) | `sh examples/demo.sh partial` | `snapshot --packages`, `changes --packages` |
| [Check a synthetic project](#check-a-synthetic-project) | `sh examples/demo.sh project` | `check .` |
| [Check a synthetic project](#check-a-synthetic-project) | `sh examples/demo.sh project-ci` | `check . --ci` |
| [What can a Skill do before I install it?](#what-can-a-skill-do-before-i-install-it) | `sh examples/demo.sh inspect` | `inspect DIR` |
| [What did script analysis add?](#what-did-script-analysis-add) | `sh examples/demo.sh network` | `review`, `review --packages` |
| [Do the user and project copies agree?](#do-the-user-and-project-copies-agree) | `sh examples/demo.sh copies` | `review` |
| [What can I find with zero MCP servers?](#what-can-i-find-with-zero-mcp-servers) | `sh examples/demo.sh inventory` | `list -v` |
| [Which MCP tool appeared in the allow list?](#which-mcp-tool-appeared-in-the-allow-list) | `sh examples/demo.sh mcp` | `demo mcp` |
| [How do I consume the report in a tool?](#how-do-i-consume-the-report-in-a-tool) | `sh examples/demo.sh json` | `inspect DIR --json --allow-redirected-output` |
| [What does an ID mean?](#what-does-an-id-mean) | `sh examples/demo.sh explain` | `explain CAP-001`, `explain SKL-003` |

## What changed in a Skill update?

The runner snapshots a [local formatter](../crates/zorki/tests/fixtures/packages/),
then replaces its one Python file and compares with the snapshot.

```text
    SKILL.md body · Unchanged
    ~ scripts/format.py · Modified
      + CAP-001 · Code in this file · current line 2
```

The command reports a new network capability in the script. Read line 2 and
ask why local formatting needs to fetch a template. See the
[extended comparison walkthrough](package-changes/README.md) for verbose
output and a coverage gap.

## What evidence does a skipped file leave?

The runner captures the formatter with its [network script](../crates/zorki/tests/fixtures/packages/network.txt).
It moves the file and leaves a symbolic link at its previous path.

```text
  Coverage: Partial · 1 coverage gap
    Project  .agents/skills/report-format/scripts/format.py · Skipped a link
```

The current script and the previous CAP-001 are reported as `Unknown`. Check
the entry type and inspect an authorized regular file to establish what is
present. Zorki returns 1 for the comparison. The runner prints
`Zorki exit status: 1 (expected partial coverage)` and returns 0 after
checking the expected reason. Unexpected failures propagate.

## Check a synthetic project

```sh
sh examples/demo.sh project
```

The runner creates a project with one Skill under `.agents/skills/` and a
Claude Code declaration in `.mcp.json`. Look for one MCP declaration and
`CAP-001` at `scripts/format.py:2` alongside zero security findings. The
formatter's instructions promise local processing. Review whether the script
needs a network request. The MCP count describes a declaration, while the
capability is a separate observation about the script.

```sh
sh examples/demo.sh project-ci
```

This runs the same check and prints the counts-only summary. Expect one
CAP-001 observation with code evidence, one MCP declaration, and exit 0.

## What can a Skill do before I install it?

`inspect` selects one copy of the formatter with its network script. The
[reference report](../crates/zorki/tests/fixtures/inspect/formatter.txt) includes
both `0 security findings` and `review[CAP-001] Network access` at
`scripts/format.py:2`. CAP describes an observed operation. SKL identifies
a review rule match. Check what the script would contact before installing
the package. A static match leaves execution and data transfer unknown.

## What did script analysis add?

Both reviews use the same [formatter and network script](../crates/zorki/tests/fixtures/packages/).
The first reports `companion scripts not analyzed`. The
[package review](../crates/zorki/tests/fixtures/packages/network-report.txt)
adds `review[CAP-001] Network access · report-format` and
`No matching direct instruction detected`. Ask the author to explain the
network operation in the manifest and verify the cited code.

## Do the user and project copies agree?

The [two lint-basics manifests](../crates/zorki/tests/fixtures/review/) share a
name. The [review report](../crates/zorki/tests/fixtures/review/changed.txt) puts
SKL-002 at `.agents/skills/lint-basics/SKILL.md:5` and groups the distinct
bodies under SKL-003. Compare both files and decide which copy you intended
to use. The assistant's selection remains unknown.

## What can I find with zero MCP servers?

`list -v` reads a [project with three Skills and a lock file](../crates/zorki/tests/fixtures/inventory/project/).
Look for these fields in the inventory.

```text
  0 assistant configuration files · 3 skills · 0 MCP servers
      Path: .agents/skills/lint-basics/SKILL.md
      Origin: example-org/skills @ 001122334455 (lock file, lint-basics)
```

Check the manifest and the local lock entry independently. The lock neither
establishes authorship nor verifies the installed files.

## Which MCP tool appeared in the allow list?

`zorki demo mcp` shows `Changes (1)` and
`+ "issues.update" | added to the allow list` for `tracker`. The `docs`
server stays disabled. Compare the same [Codex inputs](codex/README.md)
directly from the checkout.

```sh
./target/cli/release/zorki diff examples/codex/before.toml examples/codex/after.toml
```

Confirm the new declaration was intentional. Check runtime availability and
account permissions separately.

## How do I consume the report in a tool?

`json` inspects the formatter and writes the original `zorki.inspect` v1
document as its entire stdout. In this example `coverage.status` is
`"complete"`. The summary contains `bodies_reviewed: 1`,
`scripts_inspected: 1`, `findings: 0` and `observed_capabilities: 1`.
The code location for CAP-001 is `scripts/format.py` at line 2.

Capture the runner's status, which is the status from `inspect`, and validate
the evidence before using it. The [schema](../schemas/inspect-v1.schema.json)
and [contract](../schemas/README.md) describe partial and fatal results.
The development validator uses uv with its dependencies in the local cache.

```sh
(
  umask 077
  report=$(mktemp) || exit 1
  trap 'rm -f -- "$report"' 0
  inspect_status=0
  sh examples/demo.sh json > "$report" || inspect_status=$?
  uv run --offline --python 3.13 --script crates/zorki/tests/inspect_json_schema.py \
    --report "$report" --exit-status "$inspect_status"
)
```

## What does an ID mean?

The compiled catalog describes `CAP-001 · Network access` as a capability
and `SKL-003 · Same name, different instruction bodies` as a security finding.
Both entries include `What to review` and `Limits`. Use the same command with
an ID from your report to plan a manual check. `explain` reads the built-in
catalog without discovering local inputs.
