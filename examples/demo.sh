#!/bin/sh
set -eu

usage() {
    cat <<'HELP'
Usage: sh examples/demo.sh NAME [ZORKI_BINARY]

  changes    Compare a formatter before and after a script update
  inspect    Inspect a Skill before installation
  project    Check an isolated project with a Skill and an MCP declaration
  project-ci Print the counts-only check of the same isolated project
  network    Compare manifest review with script analysis
  copies     Find different instruction bodies with the same Skill name
  inventory  Discover Skills and local lock evidence with zero MCP servers
  mcp        Compare two synthetic MCP configurations
  partial    See what a skipped script leaves unknown
  json       Print the raw inspect JSON v1 report
  explain    Read the built-in CAP-001 and SKL-003 reference
HELP
}

if [ "$#" -eq 0 ] || { [ "$#" -eq 1 ] && [ "$1" = --help ]; }; then
    usage
    exit 0
fi

case "$1" in
    changes|inspect|project|project-ci|network|copies|inventory|mcp|partial|json|explain) ;;
    *)
        printf '%s\n' 'Unknown example. Run sh examples/demo.sh --help for the list.' >&2
        exit 2
        ;;
esac
if [ "$#" -gt 2 ]; then
    usage >&2
    exit 2
fi

repo=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd -P)
# shellcheck source=examples/demo-support.sh
. "$repo/examples/demo-support.sh"
resolve_binary "${2-}"
prepare_workspace
formatter="$project/.agents/skills/report-format"

case "$1" in
    changes)
        create_formatter "$formatter" neutral
        zorki_with_consent snapshot --packages > /dev/null
        copy_formatter_script "$formatter" network
        zorki_with_consent changes --packages
        ;;
    inspect)
        create_formatter "$project/report-format" network
        zorki_with_consent inspect ./report-format
        ;;
    project|project-ci)
        create_formatter "$formatter" network
        cat > "$project/.mcp.json" <<'JSON'
{"mcpServers":{"sample-docs":{"type":"http","url":"https://example.invalid/mcp"}}}
JSON
        if [ "$1" = project-ci ]; then
            zorki check . --ci
        else
            zorki_with_consent check .
        fi
        ;;
    network)
        create_formatter "$formatter" network
        zorki_with_consent review
        printf '\nWith script analysis\n\n'
        zorki_with_consent review --packages
        ;;
    copies)
        user="$temporary/home/.agents/skills/lint-basics"
        local_copy="$project/.agents/skills/lint-basics"
        mkdir -p "$user" "$local_copy"
        cp "$fixtures/review/original.md" "$user/SKILL.md"
        cp "$fixtures/review/changed.md" "$local_copy/SKILL.md"
        zorki_with_consent review
        ;;
    inventory)
        cp -R "$fixtures/inventory/project/." "$project"
        zorki_with_consent list -v
        ;;
    mcp)
        zorki demo mcp
        ;;
    partial)
        create_formatter "$formatter" network
        zorki_with_consent snapshot --packages > /dev/null
        show_partial_formatter "$formatter"
        ;;
    json)
        create_formatter "$project/report-format" network
        zorki_with_consent inspect ./report-format --json
        ;;
    explain)
        zorki explain CAP-001
        printf '\n'
        zorki explain SKL-003
        ;;
esac
