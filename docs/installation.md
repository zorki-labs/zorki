# Install Zorki

## Platform support

| Platform | CLI support |
| --- | --- |
| macOS and Linux | All commands. |
| Windows | Local-drive input and discovery. Links and reparse points have coverage limits. `snapshot` and `changes` require macOS or Linux. |

## Install from a checkout

You need stable Rust 1.91 or later. The first build may download dependencies.
Run from the repository root.

```sh
cargo install --locked --path crates/zorki
zorki --version
```

After installation, Zorki runs offline. To update, pull the new revision and run
the same command. To keep the installation separate, add
`--root "$HOME/.local/opt/zorki"` and run the binary from that directory's
`bin/` subdirectory. Use `--offline` after Cargo has cached the locked
dependencies.
[Cargo install](https://doc.rust-lang.org/cargo/commands/cargo-install.html)

## Uninstall

Saved baselines stay on disk when you remove the program. To delete them, run
the matching command first, with the same `--project` or `--user-only` option
you used to save them.

```sh
zorki snapshot --delete
zorki snapshot --packages --delete
```

Then remove the program. Repeat any `--root` option from the installation.

```sh
cargo uninstall zorki
```

## Verify a pilot archive

Linux archives require glibc 2.34 or later. Choose `linux-amd64` for
x86-64 (Intel or AMD) or `linux-arm64` for ARM64 (AArch64). The macOS
Apple Silicon archive is available only for local pilots.

If you received a pilot archive, get its expected SHA-256 through the same
trusted channel as the published checksum. A match verifies the archive
against that checksum. Run these commands from the directory containing the
archive and its adjacent `.sha256` file. Select the package for your system.
The checksum file must contain one entry naming that exact archive.

```sh
package=zorki-0.1.0-linux-amd64
# For Linux ARM64 use package=zorki-0.1.0-linux-arm64
# For a macOS Apple Silicon pilot use package=zorki-0.1.0-aarch64-apple-darwin
archive="$package.tar.gz"
(
  record=$(LC_ALL=C awk -v archive="$archive" '
    NR == 1 {
      separator = substr($0, 65, 2)
      if ((separator == "  " || separator == " *") && substr($0, 67) == archive)
        entry = $0
    }
    END {
      if (NR != 1 || entry == "") exit 1
      print entry
    }
  ' "$archive.sha256") || {
    printf 'Expected one SHA-256 entry for %s.\n' "$archive" >&2
    exit 1
  }
  case "$(uname -s)" in
    Darwin) printf '%s\n' "$record" | shasum -a 256 -c ;;
    Linux)  printf '%s\n' "$record" | sha256sum --check ;;
    *)      false ;;
  esac && tar -tvzf "$archive"
)
```

Check for one top-level package directory with `zorki`, `README.md`,
`LICENSE`, `THIRD-PARTY-LICENSES`, `RUST-STANDARD-LIBRARY-COPYRIGHT.html`,
`example/report-format/SKILL.md` and `example/report-format/scripts/format.py`.
Proceed after confirming the checksum and listing. The archive has no links,
and only `zorki` is executable.

```sh
mkdir zorki-pilot &&
  tar -xzf "$archive" -C zorki-pilot &&
  cd "zorki-pilot/$package" &&
  ./zorki demo &&
  ./zorki inspect ./example/report-format
```

The packaged CLI runs offline without a developer toolchain. Look for
`CAP-001` at `scripts/format.py:2`. When installing the executable to another
location, keep the license and attribution files with it.
