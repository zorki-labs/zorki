# Zorki CLI

## From an unpacked archive

Open a terminal in this directory after verifying the archive against the
expected SHA-256 checksum obtained from your distribution channel.

```sh
./zorki demo
./zorki --version
./zorki inspect ./example/report-format
./zorki explain CAP-001
```

## After installing through the Zorki Labs Homebrew tap

Homebrew builds Zorki from source on macOS and installs a prebuilt executable
on Linux. The Linux executable requires system glibc 2.34 or later.

```sh
prefix=$(cd "$(brew --prefix zorki-labs/tap/zorki)" && pwd -P)
"$prefix/bin/zorki" demo
"$prefix/bin/zorki" --version
"$prefix/bin/zorki" inspect "$prefix/share/zorki/example/report-format"
"$prefix/bin/zorki" explain CAP-001
```

In the demo and the packaged-file inspection, look for `CAP-001` at
`scripts/format.py:2` and `No matching direct instruction detected`. The report
shows evidence of a network request in the script, complete coverage and zero
security findings. The inspection exits 0. Execution and data transfer remain
unknown.

The bundled Skill is synthetic and intended for static inspection. Leave it
in this directory and run only the Zorki commands above. You can run them
offline without a developer toolchain, AI assistant, MCP server or account.

See `LICENSE` for the Apache License, Version 2.0, `THIRD-PARTY-LICENSES`
for dependency licenses and `RUST-STANDARD-LIBRARY-COPYRIGHT.html` for Rust
library attribution.
