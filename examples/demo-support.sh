#!/bin/sh

resolve_binary() {
    binary=${1:-"$repo/target/cli/release/zorki"}
    case "$binary" in
        /*) ;;
        *) binary="$(pwd -P)/$binary" ;;
    esac
    if [ ! -f "$binary" ] || [ ! -x "$binary" ]; then
        printf '%s\n' 'Zorki executable unavailable. Build it from the checkout:' \
            '  cargo build --release --locked --no-default-features --target-dir target/cli -p zorki' >&2
        exit 2
    fi
}

prepare_workspace() {
    fixtures="$repo/apps/cli/tests/fixtures"
    umask 077
    temporary_parent=$(CDPATH='' cd -- "${TMPDIR:-/tmp}" && pwd -P)
    temporary=$(mktemp -d "$temporary_parent/zorki-demo.XXXXXXXX")
    cli_pid=
    starting_cli=no
    pending_exit=
    trap 'rm -rf -- "$temporary"' 0
    trap 'stop_demo 129' HUP
    trap 'stop_demo 130' INT
    trap 'stop_demo 143' TERM
    project="$temporary/project"
    mkdir "$temporary/home" "$temporary/codex" "$project"
    cd -- "$project" || exit 1
}

stop_demo() {
    # A trap can run before the launcher has recorded the new child PID.
    if [ "$starting_cli" = yes ]; then
        pending_exit=$1
        return
    fi
    trap '' HUP INT TERM
    if [ -n "$cli_pid" ]; then
        # An asynchronous command can inherit an ignored SIGINT from the shell.
        kill -s TERM "$cli_pid" 2>/dev/null || :
        checks_left=10
        while [ "$checks_left" -gt 0 ] && kill -0 "$cli_pid" 2>/dev/null; do
            sleep 0.1 || break
            checks_left=$((checks_left - 1))
        done
        if kill -0 "$cli_pid" 2>/dev/null; then
            kill -s KILL "$cli_pid" 2>/dev/null || :
        fi
        wait "$cli_pid" 2>/dev/null || :
    fi
    exit "$1"
}

zorki() {
    starting_cli=yes
    env -i HOME="$temporary/home" CODEX_HOME="$temporary/codex" \
        ZORKI_STATE_DIR="$temporary/state" TMPDIR="$temporary" LC_ALL=C \
        "$binary" "$@" <&3 3<&- &
    cli_pid=$!
    starting_cli=no
    if [ -n "$pending_exit" ]; then
        stop_demo "$pending_exit"
    fi
    cli_status=0
    wait "$cli_pid" || cli_status=$?
    cli_pid=
    return "$cli_status"
} 3<&0

zorki_with_consent() {
    zorki "$@" --allow-redirected-output
}

create_formatter() {
    mkdir -p "$1/scripts"
    cp "$fixtures/packages/report-format.md" "$1/SKILL.md"
    copy_formatter_script "$1" "$2"
}

copy_formatter_script() {
    cp "$fixtures/packages/$2.txt" "$1/scripts/format.py"
}

show_partial_formatter() {
    mv "$1/scripts/format.py" "$temporary/moved.py"
    ln -s "$temporary/moved.py" "$1/scripts/format.py"

    report="$temporary/changes.txt"
    errors="$temporary/changes.stderr"
    status=0
    zorki_with_consent changes --packages > "$report" 2> "$errors" || status=$?
    cat "$report"
    if [ "$status" -eq 1 ] && [ ! -s "$errors" ] \
        && grep -Fq 'Coverage: Partial' "$report" \
        && grep -Fq 'scripts/format.py · Skipped a link' "$report" \
        && grep -Fq 'scripts/format.py · Unknown' "$report"; then
        printf '\nZorki exit status: %s (expected partial coverage)\n' "$status"
        return 0
    fi
    cat "$errors" >&2
    printf '%s\n' 'The linked-script comparison did not produce the expected partial result.' >&2
    if [ "$status" -eq 0 ]; then
        return 1
    fi
    return "$status"
}
