# User guide

Start with the [Quick start](../README.md#quick-start) if you have
not run Zorki yet. Every command is read-only, except `snapshot`, which writes
its own private baseline. Add `-v` to `inspect`, `list`, `review` or `changes`
for more detail. Run `zorki COMMAND --help` for all options.

## Check a project

Run `zorki check .` from a checkout. Pass another directory, including
a standalone Skill, with `zorki check path/to/directory`. The selection
always starts at that directory.

| Input | Supported locations |
| --- | --- |
| Skills | `SKILL.md` at the root and `SKILL.md` in direct child directories of `.agents/skills/`, `.claude/skills/` or `.cursor/skills/`. |
| Package scripts | Direct Python and shell files under each selected Skill's `scripts/`. Other possible code in a selected package is listed by name. |
| MCP declarations | `.codex/config.toml`, `.cursor/mcp.json` and `.mcp.json`. The report shows the declared transport and source. |

Read coverage first, then review the SKL findings and CAP observations
independently. Each observed capability counts once per Skill. The evidence
breakdown shows which observations have instruction or example evidence and
which have code evidence. A category can appear in both. Ambiguous code
candidates are counted separately.

Source paths are relative to the selected directory.
A root Skill and a nested project Skill are counted separately. Same-name
findings show which instruction bodies differ. An MCP-only project has a
valid report. When all fixed locations are absent, the report says
`No supported project inputs found`.

`Complete` means the supported checks finished. `Limited` means the
report names possible code that was outside analysis. `Partial` indicates
a gap, such as a skipped input, unreadable file or invalid declaration.
The report leaves execution and effective access unknown. One read budget
covers the entire selection. See [the security boundary](../SECURITY.md#explicit-project-check).

Use `-v` for evidence and coverage details or `--quiet` for counts.
The [offline project example](../examples/README.md#check-a-synthetic-project)
shows one code capability, zero findings, and one MCP declaration.

Use `zorki check . --ci` for a counts-only summary in CI or through a pipe.
The [CI guide](ci.md#check-a-selected-checkout) describes its separate exit
statuses and output contract.

## Check a Skill before you install it

Download the Skill without installing it, then pass the directory that
contains `SKILL.md`.

```sh
zorki inspect path/to/skill
```

1. Read `Coverage` first. It describes the requested checks. Review anything
   listed as possible code, skipped or partially inspected.
2. Review each `SKL` finding at the cited line.
3. Compare the `CAP` entries with what the Skill promises.
   `No matching direct instruction detected` means that the code does something
   that Zorki did not find in the instructions.
4. Ask the author about anything you cannot explain, or do not install the
   Skill.

Run `zorki demo` to see these checks on a built-in formatter with no local
inputs. To try the same inspection on files, run the
[synthetic Skill example](../examples/README.md#what-can-a-skill-do-before-i-install-it).

## Review discovered Skills

```sh
zorki list
zorki review --packages
```

`list` shows assistant configurations, Skills and MCP servers.
`review --packages` checks the instructions and scripts of the Skills it finds.
Without `--packages`, `review` reads the instructions only.

Both commands cover your user directories and the current directory. Use
`--project DIR` for another project or `--user-only` to leave the project out.

`review` also compares Skills that share a name. `SKL-003` means that their
instructions differ and you should check which copy you intended to use.

## See what an update changed

Save a baseline after you have reviewed the current state.

```sh
zorki snapshot --packages
```

After an update, compare.

```sh
zorki changes --packages
```

```text
  ~ Modified · report-format
    Project  .agents/skills/report-format
    SKILL.md body · Unchanged
    ~ scripts/format.py · Modified
      + CAP-001 · Code in this file · current line 2
    + CAP-001 Network access · Code
      Code · scripts/format.py:2
      No matching direct instruction detected
      Check why the updated script needs network access.
```

Here the instructions stayed the same and the script gained a network call.
After you review a change, accept the new state.

```sh
zorki snapshot --packages --replace
```

Use the same `--project` or `--user-only` option for both commands. Without
`--packages`, they track instructions and MCP declarations in a separate
baseline. Zorki keeps one baseline for each selection.
[What a baseline stores](../SECURITY.md#local-baselines)

To try this with synthetic data on macOS or Linux, build the CLI in the
checkout and run the example.

```sh
cargo build --release --locked --target-dir target/cli -p zorki
sh examples/demo.sh changes
```

## Compare MCP configurations

`scan` shows one configuration file. `diff` compares two files of the same
format.

```sh
zorki scan ~/.codex/config.toml
zorki diff before.toml after.toml
```

Zorki recognizes `.toml`, `mcp.json` and `.claude.json`. For another file name,
add `--format codex`, `--format cursor` or `--format claude-code`. Run
`zorki demo mcp` to see a comparison with built-in data. The report describes
declared settings. It does not contact a server or check your permissions.

## Identifiers

| ID | Capability |
| --- | --- |
| `CAP-001` | Network access |
| `CAP-002` | Program execution |
| `CAP-003` | File writes |
| `CAP-004` | Dependency installation |
| `CAP-005` | Credential references |

| ID | Security finding |
| --- | --- |
| `SKL-001` | Credential access instruction |
| `SKL-002` | External transfer instruction |
| `SKL-003` | Same name, different instruction bodies |
| `SKL-004` | Program execution instruction |

A capability describes what a Skill may do and is often expected. A finding
marks an instruction or a conflict to review. Run `zorki explain ID` for the
suggested check and the limits.

`Ambiguous` marks a call through a name that the code may have replaced
earlier. Zorki cannot tell which version applies, so read the cited line.

## Coverage and limits

| Coverage | Meaning |
| --- | --- |
| `Complete` | Every requested check finished. |
| `Limited` | The requested checks finished and possible code was left unread. `check`, `inspect`, `review --packages` and `changes --packages` can report this status. |
| `Partial` | Some input was skipped, unreadable or only partly analyzed. The report lists the reason. |

- Zorki analyzes `SKILL.md` and the Python and shell files directly under
  `scripts/`. `inspect` also lists possible code outside `scripts/` by name
  without opening it.
- The analysis matches known patterns. It can miss indirect or generated calls.
- A report describes what the files contain. It cannot show what an agent ran,
  which data was sent or which permissions an account has.
- Zorki does not follow links, so a linked Skill can make coverage partial.

## Exit status

| Command | 0 | 1 | 2 |
| --- | --- | --- | --- |
| Human `check`, `inspect`, `changes` | Finished, including findings or changes | Partial result, or unavailable input, state or output | Invalid arguments |
| `list`, `review` | Report produced, including findings or partial coverage | No report | Invalid arguments |

Findings do not fail a command. `check --ci` uses exit 42 for partial
coverage. See [CI and JSON](ci.md) for automation.

## Terminal output

Coverage and counts come first. The report lists each finding, capability or
candidate with its observed locations. Use `zorki explain ID` to see the basis
and limitations. Changes use `+` added, `~` modified, `-` removed and `?`
unknown, with a text label.

| Option | Effect |
| --- | --- |
| `-v`, `--verbose` | Adds evidence, versions and coverage detail to `check`, `list`, `review`, `inspect` and `changes`. |
| `-vv` | Also prints phase diagnostics on stderr. CI reports phase names and counts without timings. |
| `--quiet` | Shows counts, coverage and warnings on the summary, discovery reports, project checks, human inspection, MCP reports and demos. Conflicts with verbosity and JSON. |
| `--color auto\|always\|never` | Auto respects redirection, `TERM=dumb` and nonempty `NO_COLOR` per stream. Always requests styling for human text outside CI. Windows consoles require virtual terminal support. |
| `--no-progress` | Suppresses live updates independently of color. |

Interactive scans report elapsed time. With both streams on a supported
terminal, slow scans show a transient phase indicator on stderr after about
300 ms. Quiet mode and `-vv` suppress the indicator. CI and JSON use plain,
deterministic output even when `--color always` is set.

## Redirected output

When you redirect output or run in CI, these commands stop before reading,
because logs could expose local names. Confirm that you want this with one
option.

```sh
zorki review --packages --allow-redirected-output > review.txt
```

`check --ci`, `explain`, `demo`, `scan` and `diff` do not need it.
