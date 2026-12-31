#!/bin/sh
# Verify the commit of a release tag, peeling an annotated tag if needed.
set -eu

allow_missing=false
if [ "${1:-}" = --allow-missing ]; then
    allow_missing=true
    shift
fi
if [ "$#" -ne 3 ]; then
    printf '%s\n' 'Usage: sh tools/distribution/check_tag.sh [--allow-missing] TAG COMMIT REMOTE' >&2
    exit 2
fi

ref="refs/tags/$1"
expected=$2
git check-ref-format "$ref"
if ! printf '%s\n' "$expected" | grep -Eq '^[0-9a-f]{40}$'; then
    printf '%s\n' 'Expected a full candidate commit SHA.' >&2
    exit 2
fi

refs=$(git ls-remote --tags -- "$3" "$ref" "$ref^{}")
actual=$(printf '%s\n' "$refs" | awk -v ref="$ref" '
    $2 == ref { direct = $1 }
    $2 == ref "^{}" { peeled = $1 }
    END { print (peeled ? peeled : direct) }
')
if [ -z "$actual" ] && [ "$allow_missing" = true ]; then
    exit 0
fi
if [ "$actual" != "$expected" ]; then
    printf 'Release tag %s must resolve to %s (found %s).\n' "$1" "$expected" "${actual:-no tag}" >&2
    exit 1
fi
printf '%s\n' "$actual"
