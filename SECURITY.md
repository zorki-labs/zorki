# Security

Zorki reads known user configurations and explicitly selected files locally. The CLI has no network
client, configuration execution, telemetry, environment interpolation, or plugin
loading. It treats every configuration and stored baseline as untrusted.

## Local processing and sharing

The installed tool must work without an account, API key, external model,
telemetry or background checks for updates. Dependency downloads during builds
and development tooling are separate from this runtime boundary.

The following rules apply to new sources and output modes as well.

| Surface | Handling rule |
|---|---|
| Configuration and Skill files | Use bounded, read-only inputs. Treat instructions as untrusted text. Never resolve credentials, run helpers or contact a declared service. |
| Names and descriptions | A name may identify a person, customer or private repository. Prefer counts for shared summaries. Keep free text out of diagnostics and omit unnecessary excerpts. |
| Source locations | Use basenames or bounded home-relative or project-relative labels. Do not expose absolute personal paths or link targets. |
| Terminal and CI | Apply an explicit field allowlist before rendering. Keep the same exclusions in verbose output, errors and debug representations. |
| Reports and snapshots | Keep reports in memory. Persist projected baselines only via explicit [`snapshot`](#local-baselines). |

Even a filtered report can identify people or reveal internal systems.
Review identifiers before sharing. Terminal scrollback, shell redirection,
screenshots and CI artifacts can outlive a session. The discovery export flag
allows a particular invocation to print identifiers. It does not establish a
legal basis for processing personal data or authorize further distribution.
Use synthetic demo output when reporting issues.

For a suspected disclosure, stop sharing the artifact, restrict access to
existing copies and notify the responsible security or privacy contact.
Describe the affected output channel and version using a synthetic example.
Follow the deployment owner's incident procedure for any required notices.

## Input and disclosure

- Read explicit regular files, using read-only file handles and checking the
  opened handle. On Unix, open with nonblocking mode so a path replaced by a
  FIFO cannot stall the open. Bound each read and each core input to 1 MiB.
- Select the adapter from an allowlisted format ID or a recognized basename
  or extension. Keep filenames and format selection separate from file
  contents. Display labels
  are sanitized separately.
- Validate UTF-8 and TOML or JSON. Reject malformed supported settings and
  repeated keys in the JSON root, the `mcpServers` object, or a server object.
  The duplicate-key diagnostic omits the repeated name and its values.
  Abort a diff if either snapshot fails.
- Project server and tool identifiers, bounded source metadata, setting
  identities, booleans, transport categories, and structured warnings.
  Unknown setting names are omitted. Raw configuration, commands, arguments,
  URLs, headers, credential values, and environment values stay out of reports,
  errors, and debug representations. Syntax errors carry a safe code and
  position instead of the parser's diagnostic text.
- The CLI uses basenames and escapes labels and identifiers for terminal
  output, including Unicode bidirectional controls. Argument parsing errors report the reason without echoing argument
  values. Callers must provide a short display label. Server names, tool names,
  and source labels are displayable metadata and must not be used to store
  credentials. The scanner cannot classify arbitrary secrets placed in
  identifiers. Review identifiers before sharing a report.
- Buffers and reports are session data. Zorki makes no guarantees about
  OS swap, crash dumps, or memory zeroization.
- Runtime tool catalogs, account scopes, calls, and effective permissions
  remain unverified.

The analyzer registry describes compiled checks and their bounded inputs.
The core selects work from typed inputs and runs it synchronously. Analyzer
descriptors carry fixed metadata and no collected source values.

## Local Discovery

- Check a fixed list of user locations once during startup. An explicit
  `CODEX_HOME` replaces the default Codex directory. Report fixed,
  home-relative display labels. Skip symlinks, hard-linked files, and
  non-regular files. Walk directories using handles without following links.
  On Windows, skip reparse points, device paths, and UNC paths.
- Use a separate input limit and safe diagnostic per source. JSON projection
  reads declarations from `mcpServers`; excluded values are discarded.
  Authentication files, histories, keychains, `.env` files, and nested project
  configurations are outside discovery.
- Require `--allow-redirected-output` before discovery, package inspection or
  baseline access when stdout is redirected or `CI` is nonempty. Consent
  applies to the current invocation and preserves the command's input and
  write boundaries. Help, version and `explain` use static text. Both `demo`
  scenarios analyze only their embedded fixtures in memory and work with
  redirected output. The Skill demo shares the packaged example's inputs.
  Explicit file commands keep their own input scope.
- Select known sources and budget limits before opening candidate paths.
  The discovery plan is invocation-local. Absolute roots and override values
  are used for application control and are excluded from report and baseline
  fields. A planned location provides no evidence of presence or access.
- Perform discovery in the application process.

## Skills Inventory

- Inspect the fixed user and selected project directories with no-follow
  directory handles. Require regular, singly linked manifests and lock
  files. Report skipped links without resolving their targets. Companion
  directories are checked by type and script counts stop at direct children.
- Bound reads to 1 MiB per file, 16 MiB total per inventory, and 4,096
  enumerated directory entries. A separately parsed lock file has a
  maximum of 4,096 entries. Stop before parsing the value of the next
  lock entry. Report partial coverage when a limit prevents
  inspection. Bound YAML parsing events and depth, with aliases, anchors,
  includes, and property expansion outside the supported metadata.
- Discard instruction bodies in ordinary inventory. Discard unrecognized metadata, unsupported lock
  fields, and parser diagnostics. Display bounded plain-text descriptions.
  The conservative filter can omit descriptions containing URL or path
  syntax, credential markers, or token-like text. Arbitrary text cannot be
  reliably classified as public. Names and relative path components are
  untrusted labels and are escaped in terminal output.
- Only allowlisted repository identifiers and hexadecimal commit prefixes
  are copied from lock evidence. Reject structurally invalid lock entries
  and withhold individual origin associations when identity coverage
  is incomplete. No Skill, script, command, package
  manager, or external service is invoked. The redirected-output and CI
  consent guard covers all inventory modes before files are opened.
- Drop manifest and lock bytes after projection. The in-memory inventory
  keeps the projected names, descriptions, relative paths, resource counts,
  lock evidence, and typed diagnostics for the CLI invocation. The inventory is transient.
- Inspection records keep bounded identities, operation types and safe
  reasons in memory. Coverage totals count known work, with incomplete or
  excluded checks kept distinct. The ledger contains no source bytes,
  parser diagnostics, or filesystem handles and is never persisted.

## Skills Security Review

- Review and explicit environment baseline commands analyze Skill bodies. Review uses the same fixed locations,
  no-follow checks, manifest buffers, frontmatter boundaries and input budgets
  as the inventory. Ordinary review skips MCP configuration reads and companion directory
  inspection. An incomplete manifest read or an unusable body remains visible
  as a coverage gap. The CI and redirected discovery gate applies before
  collection.
- Process each body in memory, then release its input buffer. During one
  invocation, keep the first matched line and count per text rule and per
  capability evidence kind. Keep a temporary keyed fingerprint for comparing bodies. The private
  fingerprints disappear before the report is returned. They are never
  written, displayed, or used to authenticate content. Matching fingerprints
  are subject to collisions.
- The review projects bounded local path labels, metadata and coverage
  categories, allowlisted lock evidence, rule IDs and version, fixed
  explanations, and line counts and positions. CLI findings, errors and
  debug representations omit instruction excerpts, command strings,
  arguments, URLs, credentials, link targets, and parser messages. Relative
  labels may still contain sensitive identifiers and are escaped for the
  terminal. Review output is available in the terminal.
- Unix review and environment capture can read the text of one direct Skill
  directory link per enumerated candidate, relative to its already opened parent. The read uses
  a buffer of up to 4,096 bytes, charged to the same 16 MiB budget. A full
  buffer is treated as potentially truncated. The application compares exact
  path components to independently read directories in scope, then discards
  the target text. It never follows, resolves, or stats a link target. Only
  the link's relative label and verification status are projected. Unverified
  links remain coverage gaps. Inventory and lock matching use independent
  observations. Environment comparison keeps verified links in memory to
  check coverage for prior Skill identities. Baseline storage excludes
  link observations.
- Treat all directives as data. Never follow paths named in instructions,
  read referenced credentials or environment values, execute a program,
  or contact a service. Rules are built into the
  binary. Reports carry observations for manual review and can miss indirect
  or unsupported instructions. A match does not establish that a directive
  was selected, executed, or caused a transfer.
- Shell examples are recognized as bounded text from the manifest body. A
  supported curl example shares script operand recognition and contributes
  example evidence only. Capability observations are transient and are
  excluded from stored baselines.

## Skill package review

`review --packages` explicitly allows the additional bounded reads.
The CI and redirected-output gate runs before source discovery or script
access. Package analysis runs without external runtimes, network traffic,
execution, or persistence. It uses the manifest, entry and byte budgets
already enforced by discovery.

| Input | Purpose | Allowed result fields | Lifetime and exclusions |
| --- | --- | --- | --- |
| Independently read `SKILL.md` | Establish Skill identity, text capabilities and coverage | Existing relative identifiers, category, evidence kind, line and count | Bytes are dropped after the normal manifest projection. Package mode adds no text fields. |
| Direct `scripts/` directory entries | Select supported inputs and account for skips | Relative labels, coverage states and safe reasons | Opened handles and file identities are transient. Links, special files, nested directories and unsupported extensions yield no content read. Filenames alone classify possible code without an analyzer. |
| Supported `.py`, `.sh` and `.bash` bytes | Extract static operation indicators | Capability category, script-relative path, first physical line, bounded count and coverage reason | Bytes, tokens and alias names live only through the individual inspection. No code, URLs, credential names or values, arguments or parser diagnostics enter the projection. |
| Projected observations | Compare code and reviewed text within the same Skill | Typed evidence and fixed explanations | Results live in memory and terminal output for the invocation. No cache, baseline field, report file or upload is created. |

The collector checks opened descriptors and rejects a replaced or unavailable
Skill directory before examining its scripts. Relative labels may still carry
sensitive identifiers and are escaped for the terminal. Reports include
the scope and relative manifest path when Skill names are shared. A network
indicator and a credential reference are separate observations. They provide
no evidence of an actual transfer, recipient, country, embedded secret or
legal violation. Incomplete script coverage leaves an absent code match unknown.

The core owns the projected package coverage, counts and evidence joins.
Logical artifact keys contain the existing Skill identity and its relative
file path. Ambiguous labels carry evidence without a key. The keys remain
in memory during review and inspection.
The plain formatter borrows those results and needs neither source bytes
nor open directory handles. It does not expose internal file positions,
fingerprints or transient file identities. Rendering again or changing
verbosity does not read the inputs again.

## Explicit package inspection

`inspect DIR` checks consent before opening the selected directory in CI
or with redirected stdout. It opens the path through no-follow directory
handles and reads `SKILL.md` and eligible direct `scripts/` files relative
to the selected handle. It can check path components while opening the
directory. User and project configuration, lock files, plugins, companion
content and baseline state are outside this command's input scope.

After the script scan, the command lists the rest of the selected package to
name possible code. This step reads directory entries and file types only.
It never opens a file, reads a link target or follows a link.

| Aspect | Handling |
| --- | --- |
| Purpose | Show code that `scripts/` analysis does not cover, so that coverage is not reported as complete |
| Selection | Known code extensions and names without an extension. Conventional settings and prose names such as `.gitignore` and `LICENSE` are ignored. Every link is named because its target is unknown. |
| Bounds | The entries left from the shared 4,096-entry budget after the script scan, 16 nested directories and 1 MiB of listed paths. To choose names for a directory above the entry budget, the command examines the names and file types of up to 65,536 entries in memory. |
| Not listed inside | `.git`, `.hg`, `.svn`, `.venv`, `venv` and `node_modules`, in any letter case, are reported as one directory name each. |
| Disclosure | Escaped package-relative paths in text and debug data. JSON withholds unsafe labels. File and directory names can themselves be sensitive, so treat this list like other local identifiers. |
| Unfinished listing | An exhausted bound, unreadable directory or unrepresentable name makes coverage partial. Names listed before that point stay in the report. A directory above the entry budget contributes the names that fit. Files, links and unlisted directories that the report would name come first. The selection never depends on filesystem order. A directory with more than 65,536 names contributes none. |
| Lifetime | Memory and the requested output only. Names outside `scripts/` never enter a baseline. |

The manifest and scripts share the Package Review budgets and regular-file
checks. Reusing the selected directory handle prevents a later pathname
replacement from redirecting the script scan. Unchecked or skipped supported
inputs remain explicit in the report.

The report and its debug data contain the validated manifest name or a
fixed fallback, escaped package-relative paths, typed coverage, capability
and rule IDs, and line summaries. The selected path and manifest description
are discarded. Opening errors use fixed reasons. Results stay in memory
through rendering. Execution, persistence and network access are outside the
command's scope.

The JSON v1 export omits the selected path, Skill name, description,
fingerprints and unrelated inventory. It projects the relative path from
an eligible script key and from possible code outside `scripts/`. Missing keys, controls and bidi controls produce a null
path and a fixed withheld indicator. JSON v1 also withholds the unavailable
label when a named entry has that spelling. Relative script labels can still
disclose local identifiers.
A caller controls access, retention and deletion of reports written by
redirection. See the [JSON v1 contract](schemas/README.md).

## Explicit project check

`check DIR` validates arguments and human-output consent before opening the
selected directory. `check DIR --ci` explicitly authorizes that same selection
for a counts-only report. Runner environment variables do not authorize reads.
Both modes use no-follow directory handles and support the same local paths as
explicit package inspection.

| Surface | Boundary |
| --- | --- |
| Selection | The selected directory is authoritative, including when it is the user's home. Discovery has no separate home, override, ancestor, sibling, plugin, installer or baseline sources. |
| Content reads | The root `SKILL.md`, the manifests in direct child directories under the three registered project Skill groups, supported direct package scripts, and `.codex/config.toml`, `.cursor/mcp.json` and `.mcp.json`. Lock metadata stays outside the read set. |
| Names | Each selected Skill receives the bounded listing of possible code outside `scripts/`. When the project root is a Skill, a nested selected package owns its own listing. Names outside the analysis scope are evidence of possible code only. |
| Limits | The invocation shares one 4,096-entry and 16 MiB read budget. Each file has a 1 MiB limit. Fixed input and script reads take priority over name-only listings. Skipped and unverified inputs remain visible. Missing optional locations do not create gaps. |
| Disclosure | Human reports may contain names, escaped relative paths, matching line numbers, declaration labels and transport categories. Quiet human output uses counts and requires the same consent. The CI renderer receives only aggregate counts, fixed categories and the result. It emits fixed diagnostics, with no names, paths, input values, raw errors, timing or runner commands on either stream. |
| Effects | Reports stay in memory and go to stdout. The check performs no writes to project or runner command files, network requests, variable expansion or subprocess execution. |

The project report retains MCP declaration names, transport categories and
warnings. Tool filters and their names are discarded after parsing.
A confirmed regular manifest over the per-file limit remains selected.
Its scripts and auxiliary names stay uninspected because its manifest was
unavailable. The CI summary counts the size limit once.
A declaration reports only the settings observed in its source. It gives no
evidence of effective enablement, tool availability, execution or data transfer.
Read errors use fixed reasons. See the [user guide](docs/usage.md#check-a-project)
and [CI output guidance](docs/ci.md#check-a-selected-checkout).

## Downstream CI pilot

Install the CLI, adapter, JSON Schema and validator from a trusted pinned
checkout outside the repository being inspected. Expose that bundle and
any named selection files read-only to jobs. The isolated Python launcher
loads trusted modules and gives the CLI a fixed environment with no runner
credentials. An explicit checkout-relative package path reaches the CLI's
existing no-follow directory reader. A single dot selects the checkout root.
The adapter never runs inventory, opens snapshot state or executes package
contents. On cancellation or timeout it terminates the CLI process group
and reaps the child.

The adapter holds bounded stdout and stderr separately in memory. It
validates stdout and the process status together before reporting only
aggregate counts and fixed reasons. It discards raw reports and diagnostics,
and creates no cache, artifacts or MR comments. The GitLab log can retain
the counts and the job's command line. Use a runner-installed selection
when the paths are sensitive. Run MR-controlled YAML on a restricted
runner with no job secrets. See the [pilot setup](examples/gitlab-ci/README.md).

## Local baselines

- The export gate applies before reading state or collecting evidence.
  `changes` reads the existing baseline and current inputs. It does not create
  directories, accept changes, or update the baseline. Ordinary
  reports do not consult the store.
- Use a private, versioned baseline per selected scope and profile with a retention period
  controlled by `snapshot --replace` and `snapshot --delete`. State uses
  owner-only POSIX access and rejects filesystem links and non-regular
  baseline files. A writer stages the update under a directory lock and
  publishes it atomically. Partial input, bad state and storage failures
  before publication preserve the previous baseline.
- Read at most 8 MiB and decode at most 4,096 Skill source records per
  baseline. Validate scope, versions, bounded relative paths and unique
  identities before comparing. The projection includes supported settings,
  relative identifiers and salted body fingerprints. Excluded raw
  inputs have no storage field. Fingerprints and salts are not printed.
  Anyone who obtains a baseline can test guesses about a known body and see
  its allowlisted identifiers. Keep the baseline in private local state.
  Current-ruleset findings must resolve to registered rules, allowed
  evidence sources and identifiers in the saved projection. An `SKL-003`
  group requires at least two distinct saved body fingerprints. Findings
  from other ruleset versions are retained as incomparable records.
- A source instance anchor carries only a path relative to the selected
  adapter root. Absolute roots, display labels and filesystem identities
  stay in the application. Comparison can use stored anchors to identify
  unobserved sources. The application opens only paths selected by the
  current adapters. Body evidence is tied to the accepted manifest
  observation within that review, including when a rejected entry
  claimed the same identity. Package capture also associates script
  evidence with the Skill and the session that produced it. These
  associations exist only in memory.
  A previously recorded project source omitted from the current scan
  prevents confirmation of current project lock associations.
  A newly checked project Skill can also leave a matching origin delta
  unknown. Coverage comparison uses saved source states and current
  allowlisted evidence. Rendering the resulting scope exceptions uses the
  plan's captured override selection and escaped relative labels.
- Baselines are supported on macOS and Linux. The defaults are
  `~/Library/Application Support/Zorki/` on macOS and `$XDG_STATE_HOME/zorki/`
  or `~/.local/state/zorki/` on Linux. `ZORKI_STATE_DIR` can select an
  absolute private directory outside the project. Interrupted writes can
  leave a private pending file. The next capture can remove it while holding
  the state lock. To delete a saved baseline, use `zorki snapshot --delete`
  with the original scope. Add `--packages` to delete the package profile.
  Removing the executable leaves snapshots in place.
- `--packages` also stores relative identifiers of supported direct scripts,
  domain-separated fingerprints of original bytes under the baseline salt,
  analyzer versions and observed CAP IDs by evidence source. CAP IDs of
  ambiguous code candidates are stored separately. Current line
  coordinates are transient. Source contents, debug dumps and parser
  diagnostics have no storage field. Stored identities do not open files.
- Each Skill in a package baseline records whether possible code under
  `scripts/` was left unread. The names of those files are not stored.
- A package script's fingerprint and static evidence come from one bounded
  buffer. Compare size, timestamps and link count of the open file around the
  read. Detected inconsistencies leave coverage gaps and prevent publication.
  Metadata and a sequential walk cannot establish a stable filesystem
  point in time. State files and backups permit guesses about known contents.

## Terminal and CI streams

Reports use stdout. Errors and optional phase diagnostics use stderr without
paths, names or raw parser messages. Interactive progress is transient and
shares only phase names and counts. JSON and CI runs suppress progress,
styling and timings. In CI, text and JSON serialization neutralize supported
runner command markers in input-derived output. Keep direct reports private
when they contain local display paths. The GitLab adapter emits only
aggregate results. [CI guide](docs/ci.md)

## Supported versions

Security fixes go into the [latest release](https://github.com/zorki-labs/zorki/releases/latest).
Earlier releases do not receive separate fixes. Before you report a problem,
check whether it still occurs in the latest release.

## Reporting vulnerabilities

Email [pimenov.o@gmail.com](mailto:pimenov.o@gmail.com) to report suspected
vulnerabilities privately. Keep suspected vulnerabilities out of public
issues and pull requests.

Include the affected version, a reproduction using synthetic inputs, the
observed impact, and any safe workaround. Keep configuration files,
credentials, snapshots, and personal paths out of the report.
