# Install Zorki

## Platform support

| Platform | CLI support |
| --- | --- |
| macOS and Linux | All commands. |
| Windows | Local-drive input and discovery. Links and reparse points have coverage limits. `snapshot` and `changes` require macOS or Linux. |

On macOS, [use Homebrew](#install-on-macos). On Linux,
[use Homebrew or an archive](#install-on-linux). On Windows,
[build from source](#build-from-source).

## Install on macOS

```sh
brew install zorki-labs/tap/zorki
zorki demo
```

[Homebrew](https://brew.sh/) compiles Zorki on your Mac. It installs Rust for
the build if needed and requires Apple's Command Line Tools. The build downloads
dependencies. After installation, Zorki runs offline.

To update, refresh the tap and upgrade Zorki.

```sh
brew update
brew upgrade zorki-labs/tap/zorki
```

## Install on Linux

You need glibc 2.34 or later. With Homebrew, install the prebuilt executable
for ARM64 or x86-64. Update it with the same commands as
[on macOS](#install-on-macos).

```sh
brew install zorki-labs/tap/zorki
```

To install without Homebrew, use a release archive. From the
[latest release](https://github.com/zorki-labs/zorki/releases/latest), download
the archive for your processor and the `.sha256` file with the same name.

| Processor | Archive |
| --- | --- |
| Intel or AMD (x86-64) | `zorki-VERSION-linux-amd64.tar.gz` |
| ARM64 (AArch64) | `zorki-VERSION-linux-arm64.tar.gz` |

### Verify and extract the archive

Run this block in the download directory. Set `archive` to the exact name of
the archive you downloaded. Its `.sha256` file must name that archive in a
single entry.

```sh
archive=zorki-0.1.0-linux-amd64.tar.gz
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
  ' < "$archive.sha256") || {
    printf 'Expected one SHA-256 entry for %s.\n' "$archive" >&2
    exit 1
  }
  case "$(uname -s)" in
    Linux)  printf '%s\n' "$record" | sha256sum --check ;;
    Darwin) printf '%s\n' "$record" | shasum -a 256 -c ;;
    *)      exit 1 ;;
  esac
) &&
  tar -xzf "$archive" &&
  cd "${archive%.tar.gz}" &&
  ./zorki demo
```

The checksum command prints the selected archive's name followed by `OK`
before extraction. If verification fails, download the archive and its
matching checksum again.

The archive also contains a sample Skill. Inspect it and look for `CAP-001` at
`scripts/format.py:2`.

```sh
./zorki inspect ./example/report-format
```

Zorki runs offline and needs no developer tools. You can move the unpacked
directory anywhere. Keep the license and attribution files with the
executable. To update, unpack the new archive into its own directory.

### Verify where the archive was built

A checksum shows that the download is intact. To check that GitHub Actions
built the archive from the Zorki repository, use the
[GitHub CLI](https://cli.github.com/manual/gh_attestation_verify). Run it in
the download directory with `archive` set as above.

```sh
gh attestation verify "$archive" --repo zorki-labs/zorki \
  --signer-workflow zorki-labs/zorki/.github/workflows/release.yml \
  --deny-self-hosted-runners
```

## Build from source

You need Git and stable Rust 1.91 or later. The first build may download
dependencies.

```sh
git clone https://github.com/zorki-labs/zorki.git
cd zorki
cargo install --locked --path crates/zorki
zorki --version
```

After installation, Zorki runs offline. To update, run `git pull` and repeat
the `cargo install` command. To keep the installation separate, add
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

Then remove the program the way you installed it. For an archive, delete the
unpacked directory. For Homebrew, run this command.

```sh
brew uninstall zorki-labs/tap/zorki
```

For a source build, use Cargo and repeat any `--root` option from the
installation.

```sh
cargo uninstall zorki
```
