# Zorki CLI pilot

Open a terminal in this directory after verifying the archive against the
checksum provided by the pilot organizer.

```sh
./zorki --version
./zorki inspect ./example/report-format
./zorki explain CAP-001
```

In the inspection, look for `CAP-001` at `scripts/format.py:2` and
`No matching direct instruction detected`. The report shows a network request
in the script, complete coverage and zero security findings. The inspection
exits 0. Execution and data transfer remain unknown.

The bundled Skill is synthetic and intended for static inspection. Leave it
in this directory and run only the Zorki commands above. You can run them
offline without a developer toolchain, AI assistant, MCP server or account.

See `LICENSE` for the Apache License, Version 2.0, `THIRD-PARTY-LICENSES`
for dependency licenses and `RUST-STANDARD-LIBRARY-COPYRIGHT.html` for Rust
library attribution.
