# Zorki inspect JSON v1

`zorki inspect DIR --json` writes one compact UTF-8 object and a trailing
LF to stdout. This is the machine format for one explicitly selected Skill.
`--json` conflicts with `-v` and `--verbose`. Use `scan --format` or
`diff --format` to select an input configuration adapter for those commands.

| Result | stdout | Exit status |
|---|---|---:|
| Complete inspection, including findings | Document with `coverage.status: "complete"` | 0 |
| Limited inspection, including findings | Document with `coverage.status: "limited"` | 0 |
| Partial inspection, including zero findings | Document with `coverage.status: "partial"` | 1 |
| Consent refused, directory unavailable or mandatory manifest unreadable | Empty | 1 |
| Write or flush failure | Can contain an incomplete stream | 1 |
| Invalid arguments or conflicting options | Empty | 2 |

Complete, limited and partial reports leave stderr empty. Fatal input, consent,
argument and write errors use safe diagnostics on stderr. A closed pipe
preserves the original analysis status. A consumer must check the complete
document and its process status. Reject an empty stream, invalid JSON,
unknown schema version or inconsistent coverage. In particular, exit 1 can
carry useful partial evidence or indicate that no report is available.

On nonempty `CI`, the producer encodes a literal `##[` inside a JSON string
as `#\u0023[`. This is the only difference in serialization for the same
report and preserves the decoded value. The escape prevents legacy GitHub
workflow commands from being read out of a CI log.

## Validate and consume

The [closed JSON Schema](inspect-v1.schema.json) uses Draft
2020-12. Its identifier is `urn:zorki:schema:inspect:v1`. Every record
has an allowlist of properties and enums. Validate the report against this
local schema and check the semantic relationships below. Zorki need not
be installed with a schema validator.

After building the CLI, run the [synthetic JSON example](../examples/README.md#how-do-i-consume-the-report-in-a-tool)
from the checkout. For your own package use `zorki inspect DIR --json --allow-redirected-output`
with its directory.

```sh
(
  umask 077
  report="$(mktemp)" || exit 1
  trap 'rm -f -- "$report"' 0
  inspect_status=0
  sh examples/demo.sh json > "$report" || inspect_status=$?
  uv run --offline --python 3.13 --script crates/zorki/tests/inspect_json_schema.py \
    --report "$report" --exit-status "$inspect_status"
)
```

The shell creates the file and removes it when the subshell exits.
The block returns the validator's status. The validator accepts a
well-formed partial report with exit 1 and rejects failures without a usable
document. A caller can use the coverage state after validation. It should
preserve `partial` as a distinct result when making downstream decisions.
Prepare the pinned development validator once with the same `uv run` command
without `--offline` if it is missing from the cache. Validation uses local
schemas and performs no network lookups.

The [GitLab CI pilot](../examples/gitlab-ci/README.md) uses the same validator
in a trusted bundle and retains only a counts summary for the job log.

The CI and redirected-output consent gate applies before collection.
`--allow-redirected-output` grants consent for that invocation. Keep
relative paths private when they contain local identifiers. The caller
controls file permissions, destination, sharing, retention and deletion.
Inspection creates no state or report files. See [local sharing guidance](../SECURITY.md#local-processing-and-sharing).

## Field semantics

- `schema_version` is the integer `1`. `kind` is `zorki.inspect` and
  `scope` is `selected_package`. `producer.version`, `producer.ruleset`
  and `producer.script_analyzer` identify the binary and the two detectors
  independently. A detector version change alone leaves the schema at v1.
  New rule and capability IDs may appear within the published
  `SKL-[0-9]{3,}` and `CAP-[0-9]{3,}` forms. New fields or incompatible values
  require a new contract version.
- `coverage.status` is `complete`, `limited` or `partial`. `limited` means
  that the requested checks finished and possible code was left unread. The
  process returns 0 for `complete` and `limited`. A selected package has
  one required manifest. Its body coverage is `reviewed` after a successful
  assessment, including a zero-byte manifest, or `unavailable` with a
  manifest gap. The semantic validator rejects `empty` for this scope.
  Core inventory reviews can have an empty scope. Code coverage is `complete`, `limited`,
  `partial` or `no_supported_scripts`. A failed or incomplete check takes
  precedence over `limited`. Missing or empty optional `scripts/` can yield
  complete coverage. An unreadable manifest prevents the inspection from
  starting. A readable manifest with an unusable body can coexist with
  complete script coverage.
- `summary` carries body, script and directory counts, plus the length of
  `findings`. `observed_capabilities` counts the entries of `capabilities`
  with text evidence or observed code. Entries whose only evidence is an
  ambiguous code candidate are listed and not counted. `scripts_incomplete`
  is included in `scripts_inspected`. `scripts_skipped` counts script inputs
  that supplied no analysis result. `unanalyzed_code` counts direct files that can
  contain code and have no analyzer. `nested_directories` counts unread
  directories. `unsupported_entries` counts other resource files, which do
  not limit coverage. `code_outside_scripts` counts entries outside
  `scripts/` that can contain code. `absent_directories`, `empty_directories` and
  `unavailable_inputs` distinguish mutually exclusive outcomes for the
  selected package's `scripts/` directory. Each outcome requires zero
  reported entry counts.
- `findings` carries SKL IDs, priority, confidence and one instruction
  reference per finding. Findings require a reviewed manifest body.
  `capabilities` carries each category with an observation or an ambiguous
  candidate once. Code can contribute separate file locations to one category.
  Same-name Skill comparisons and metadata warnings stay outside this format.
- `text.state` distinguishes `unknown`, `absent`, `example_only`,
  `direct` and `direct_and_example`. An unknown state carries the
  corresponding manifest reason. Direct and example locations are separate.
  Both require a reviewed manifest body and `summary.bodies_reviewed` of 1.
  `code.state` is `observed`, `ambiguous`, `absent`, `no_supported_scripts`
  or `unknown`. `ambiguous` means that a call matched through a tracked name
  that may have been reassigned before it, for example by an `except` block.
  It confirms neither the operation nor its absence. An observation of the
  same capability anywhere in the inspected scripts takes precedence, and
  only its locations are listed. Incomplete analysis alone never yields
  `ambiguous`. Limited or partial coverage without a match is `unknown`.
  Only `observed` and `ambiguous` carry code locations. A match found during
  partial analysis keeps its coordinates. A category missing from
  the array provides no evidence about whether that operation was possible.
- A location has a one-based `first_line` and `additional_lines`, the
  count of other matching physical lines. Locations have no columns or
  source excerpts. Arrays follow core order. Key order is stable, and the
  stream contains no time, random ID or timing.

### Coverage gaps and paths

| Gap scope | Location | Reason codes |
|---|---|---|
| `manifest` | `SKILL.md` | Input codes below, `unclosed_frontmatter`, `invalid_utf8`, `not_reviewed`, `manifest_capabilities_not_checked` |
| `scripts_directory` | The package's optional direct-script directory | Input codes below, `manifest_unavailable` |
| `package` | Safe package-relative path outside `scripts/`, null for a withheld label, or no path for an unfinished listing | `outside_scripts`, `link`, `not_listed`, or an input code below |
| `script` | Safe direct-script label or null | Determined by the state, as listed below |

Input codes are `not_checked`, `missing`, `link`, `unsafe_entry`,
`unreadable`, `unavailable`, `file_limit`, `byte_limit` and `entry_limit`.
A directory gap does not carry a file path. The state of a script gap
determines its possible reasons.

| Script gap state | Reason | Meaning |
|---|---|---|
| `skipped` | Input code | The file was not read completely |
| `skipped` | `unsupported_encoding`, `binary` | The file is not supported text |
| `skipped` | `analyzer_timeout` | Reserved for an emergency time limit. Evidence from the file is discarded |
| `incomplete` | `malformed_syntax` | The text cannot be complete, valid source, for example because a string is not closed |
| `incomplete` | `unsupported_syntax` | Analysis stopped at a construct the analyzer does not interpret. The rest of the file was not checked for errors |
| `incomplete` | `analyzer_limit` | Analysis stopped at a fixed token or nesting limit |
| `out_of_scope` | `no_analyzer`, `nested_directory` | An unread entry that limits coverage and never makes it partial |

An `incomplete` script keeps the evidence found before analysis stopped. A
`skipped` script supplies none. The current analyzers use only fixed limits
that give the same result on every machine, so no released producer emits
`analyzer_timeout`. Consumers should accept it as a skipped script.

A `package` gap with the state `out_of_scope` identifies possible code by
name. Zorki did not open it. `outside_scripts` is a file, `link` is an entry
whose target was not followed, and `not_listed` is a version-control or
dependency directory whose files were not listed. These entries limit
coverage. One `package` gap with the state `incomplete` and no path means
that the listing did not finish. Coverage is then partial. Its reason can
also be `depth_limit` or `path_limit`. The listed paths total at most 1 MiB,
so these gaps add less than 3 MiB to a report. A script path repeats for
each matched capability. A complete report stays below 24 MiB, which is the
limit of the CI adapter. An open path appears in at most one gap. An unread or
skipped path never carries code evidence. The current CLI assesses manifest capabilities.
The export also projects `manifest_capabilities_not_checked` when given a
typed inspection with text assessment disabled.

Paths are `SKILL.md`, `scripts/<name>` or a package-relative path outside
`scripts/`. The same label rules apply to each path segment. Excluded script labels include
absolute paths, traversal, extra segments, backslashes, colons, control and
bidi characters, and the collector's unavailable-name placeholder. For these
labels the report emits `"path": null, "path_withheld": true`. Each
observation remains separate and keeps its line and count. The projection
reads and retains no source bytes. It omits names and descriptions of Skills,
endpoints, command arguments, credentials, parser messages and fingerprints.

## Synthetic reports

Build and generate the complete and partial documents locally.

```sh
cargo build --release --locked --offline --target-dir target/cli -p zorki
uv run --offline --python 3.13 --script crates/zorki/tests/inspect_json_schema.py \
  --cli target/cli/release/zorki --examples-dir target/inspect-json/examples
```

`complete.json` reports CAP-001 in `scripts/format.py` at line 2. The
formatter body is reviewed, no direct instruction matches, and the process
returns 0. `partial.json` has the same code evidence, a manifest gap of
`invalid_utf8`, unknown instruction evidence and exit 1. The acceptance
suite checks the actual CLI output, relocation and determinism, unsupported
and skipped inputs, and rejected schema examples. It also checks
`scan` and `diff` with their existing input format options.

The scope is limited to the root manifest and supported regular Python
and shell files directly under `scripts/`. Other possible code is listed by
name. The 1 MiB per-file,
16 MiB per-run and 4,096-entry limits apply. Zorki evaluates static
patterns. The report cannot establish code execution, access, permission,
an actual connection or data transfer.
