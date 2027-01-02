# Use Zorki in CI and other tools

## Run one check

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

## Check a selected checkout

```sh
zorki check . --allow-redirected-output
```

This produces a human report of the [supported project inputs](usage.md#check-a-project).
Only use explicit consent when the destination may receive relative paths,
Skill names and MCP declaration labels. Keep the report out of public job logs.
The same status table applies. Partial coverage can leave useful evidence in
the report. `--quiet` keeps counts and the status, with the same pre-read gate.
For a machine-readable report on one Skill, use `inspect --json`.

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

With nonempty `CI`, both stdout and stderr stay plain and timing-free, even
with a pseudo-terminal or `--color always`. Reports go to stdout. Errors and
opt-in phase diagnostics go to stderr. Keep developer reports out of
published logs and CI command files. The GitLab adapter uses JSON and prints
only counts. In CI, a literal `##[` inside a JSON string is written as
`#\u0023[` to prevent legacy GitHub workflow commands. The decoded JSON
value stays the same.

## GitLab CI

The [GitLab pilot](../examples/gitlab-ci/README.md) checks a list of Skills in
merge requests. It prints counts without names or paths and shows partial
coverage as a warning.
