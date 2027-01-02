# Use Zorki in CI and other tools

## Check a selected checkout

```sh
zorki check . --ci
```

This mode uses the same [project selection and analysis](usage.md#check-a-project)
as `zorki check .`. It runs with the Zorki binary alone. The flag authorizes
the selected read through pipes and in CI. The summary contains only fixed
labels and counts. Errors use fixed messages on stderr.

| Result | Exit status | Meaning |
| --- | ---: | --- |
| Empty | 0 | Enumeration succeeded and all supported inputs were absent. |
| Complete | 0 | Supported checks finished, including a readable MCP file with zero servers. |
| Limited | 0 | Supported checks finished and possible code stayed outside analysis. |
| Partial | 42 | Some in-scope evidence was unavailable, malformed, skipped, or incompletely analyzed. |
| Failed | 1 | The selected root was unavailable or a technical failure prevented a successful check, including a failed output write. |
| Invalid arguments | 2 | The invocation was rejected before opening the project. |

Security findings alone do not fail a check. `--ci` excludes verbosity,
`--quiet` and `--color always`. Adding `--allow-redirected-output` still
produces the same counts-only summary.

Capability totals count each Skill and category pair once. Instruction and
code evidence counts can overlap. An ambiguous code candidate contributes an
observation only when instruction evidence independently establishes that
category. Coverage gaps include possible code left outside the analysis scope
and incomplete input checks. MCP warnings about extra settings do not count
as gaps. Missing optional sources do not count as gaps.
A regular manifest over the per-file limit counts as one selected Skill
and one input-limit gap. The scripts directory is reported as unavailable
because it could not be inspected. MCP configuration files are counted as
parsed after successful parsing.

For report-only use, GitLab can allow exit 42 specifically. In GitHub Actions,
handle 42 in the calling step if partial coverage should be a warning.
Propagate other failures. See the [GitLab exit-code setting](https://docs.gitlab.com/ci/yaml/#allow_failureexit_codes)
and [GitHub exit-code behavior](https://docs.github.com/en/actions/how-tos/create-and-publish-actions/set-exit-codes).

## Inspect one Skill

```sh
zorki inspect path/to/skill --allow-redirected-output
```

CI needs `--allow-redirected-output`, because the report can contain names from
the repository. The command exits with one of three statuses.

| Status | Meaning |
| ---: | --- |
| 0 | Coverage is complete or limited. The report can contain findings. |
| 1 | The inspection is partial, or the input or output is unavailable. |
| 2 | The arguments are invalid. |

Findings do not fail the job. Zorki has no built-in policy, so use the report
or the JSON document to decide what to block.

## Read the JSON report

```sh
zorki inspect path/to/skill --json --allow-redirected-output > report.json
```

Check the exit status and `coverage.status` before you use the results. A
partial inspection exits with 1 and can still write a valid document. The
[JSON v1 contract](../schemas/README.md) describes every field, and the
[schema](../schemas/inspect-v1.schema.json) validates the document. Relative
paths in the JSON report can contain sensitive identifiers. Restrict access
to saved copies.

## Human output in CI

Use `zorki check . --allow-redirected-output` when the destination may receive
relative paths, Skill names and MCP declaration labels. The human report
returns 1 for partial coverage. `--quiet` retains the same consent gate.

With nonempty `CI`, both stdout and stderr stay plain and timing-free, even
with a pseudo-terminal or `--color always`. Reports go to stdout. Errors and
opt-in phase diagnostics go to stderr. Keep developer reports out of
published logs and CI command files. The GitLab adapter uses JSON and prints
only counts. In CI, a literal `##[` inside a JSON string is written as
`#\u0023[` to prevent legacy GitHub workflow commands. The decoded JSON
value stays the same.

## GitLab pilot

The [GitLab pilot](../examples/gitlab-ci/README.md) checks a list of Skills in
merge requests. It prints counts without names or paths and shows partial
coverage as a warning. It uses `inspect --json` on each explicitly selected
Skill. The native project check can also report same-name findings across
selected Skills and include project MCP and discovery gaps. The two commands
share the observation, finding and coverage definitions for equivalent Skill
selections.
