#!/bin/sh
set -eu

if [ "$#" -lt 2 ] || [ "$#" -gt 3 ]; then
    printf '%s\n' 'Usage: sh integrations/ci/install.sh ABSOLUTE_BUNDLE ZORKI_BINARY [WHEELHOUSE]' >&2
    exit 2
fi

bundle=$1
binary=$2
case "$bundle" in
    /*) ;;
    *) printf '%s\n' 'Use an absolute bundle path.' >&2; exit 2 ;;
esac
source_dir=$(CDPATH='' cd -P -- "$(dirname -- "$binary")" && pwd -P)
binary="$source_dir/${binary##*/}"
if [ ! -f "$binary" ] || [ ! -x "$binary" ] || [ -L "$binary" ]; then
    printf '%s\n' 'Provide a trusted regular Zorki CLI executable.' >&2
    exit 2
fi
for notice in THIRD-PARTY-LICENSES RUST-STANDARD-LIBRARY-COPYRIGHT.html; do
    file="$source_dir/$notice"
    if [ ! -f "$file" ] || [ ! -r "$file" ] || [ ! -s "$file" ] || [ -L "$file" ]; then
        printf 'The trusted CLI must be accompanied by %s.\n' "$notice" >&2
        exit 2
    fi
done

repo=$(CDPATH='' cd -- "$(dirname -- "$0")/../.." && pwd -P)
umask 022
mkdir -- "$bundle"
mkdir -- "$bundle/bin" "$bundle/lib" "$bundle/selections"

uv --no-config venv --offline --no-python-downloads --python 3.13 "$bundle/venv"
if [ "$#" -eq 3 ]; then
    set -- --no-index --find-links "$3"
else
    set --
fi
uv --no-config pip sync --offline --only-binary :all: --python "$bundle/venv/bin/python" \
    "$@" "$repo/integrations/ci/requirements.txt"

install -m 755 -- "$binary" "$bundle/bin/zorki"
install -m 755 -- "$repo/integrations/ci/zorki-ci" "$bundle/bin/zorki-ci"
install -m 644 -- "$repo/LICENSE" "$source_dir/THIRD-PARTY-LICENSES" \
    "$source_dir/RUST-STANDARD-LIBRARY-COPYRIGHT.html" "$bundle/"
install -m 644 -- "$repo/integrations/ci/adapter.py" "$repo/integrations/ci/inspect_v1.py" \
    "$repo/integrations/ci/requirements.txt" "$repo/schemas/inspect-v1.schema.json" "$bundle/lib/"
"$bundle/bin/zorki" --version
