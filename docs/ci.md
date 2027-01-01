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

## GitLab CI

The [GitLab pilot](../examples/gitlab-ci/README.md) checks a list of Skills in
merge requests. It prints counts without names or paths and shows partial
coverage as a warning.
