#!/bin/sh
set -eu

repo=$(CDPATH='' cd -- "$(dirname -- "$0")/../.." && pwd -P)
# shellcheck source=examples/demo-support.sh
. "$repo/examples/demo-support.sh"
resolve_binary "${1-}"
prepare_workspace
package="$project/.agents/skills/report-format"

create_formatter "$package" neutral
zorki_with_consent snapshot --packages
copy_formatter_script "$package" network
printf '\nCompact report\n'
zorki_with_consent changes --packages
printf '\nVerbose report\n'
zorki_with_consent changes --packages -v

printf '\nPartial coverage after replacing the script with a link\n'
show_partial_formatter "$package"
