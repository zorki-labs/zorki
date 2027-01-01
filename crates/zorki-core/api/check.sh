#!/bin/sh
set -eu

case "${1-}" in
    check|update) mode=$1 ;;
    *) printf '%s\n' 'Usage: sh crates/zorki-core/api/check.sh check|update' >&2; exit 2 ;;
esac

api_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd -P)
root=$(CDPATH='' cd -- "$api_dir/../../.." && pwd -P)
toolchain=nightly-2026-12-01
target=aarch64-apple-darwin
version='cargo-public-api 0.53.0'
reference=$api_dir/public-api.txt

rustup run "$toolchain" rustc --version >/dev/null
actual=$(cargo "+$toolchain" public-api --version)
if [ "$actual" != "$version" ]; then
    printf 'Expected %s.\n' "$version" >&2
    exit 2
fi

cd "$root"
export CARGO_NET_OFFLINE=true
export CARGO_TARGET_DIR="$root/target/core-public-api"
cargo "+$toolchain" metadata --locked --offline --filter-platform "$target" --format-version 1 >/dev/null

candidate=$(mktemp "$api_dir/.public-api.XXXXXX")
trap 'rm -f -- "$candidate"' 0
trap 'exit 1' HUP INT TERM
cargo "+$toolchain" public-api -p zorki-core --target "$target" \
    --omit blanket-impls --color never >"$candidate"
if [ ! -s "$candidate" ]; then
    printf '%s\n' 'The public API generator returned empty output.' >&2
    exit 1
fi

case "$mode" in
    check) diff -u "$reference" "$candidate" ;;
    update) chmod 644 "$candidate"; mv -f -- "$candidate" "$reference" ;;
esac
