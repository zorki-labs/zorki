# Skill Package Changes demo

From the repository root on macOS or Linux, build the release CLI and run
the synthetic formatter demo. `sh examples/demo.sh changes` shows the
compact comparison and `sh examples/demo.sh partial` isolates the skipped
link case. The extended walkthrough still takes an explicit binary path.

```sh
cargo build --release --locked --no-default-features --target-dir target/cli -p zorki
sh examples/package-changes/demo.sh ./target/cli/release/zorki
```

The demo creates temporary home, Codex, project and state directories.
It captures the formatter's baseline and swaps its script while leaving
the manifest unchanged. The compact and verbose reports show the changed
script and the network capability at line 2. A final step replaces the
script with a link and demonstrates partial coverage and exit status 1.
The runner prints the status after checking the partial report. It cleans
up its own directories. The scripts provide static data for the scanner.
All commands work with zero MCP servers. See the [example catalog](../README.md)
for the other scenarios.

On macOS, use the system sandbox to reproduce the reports with networking
blocked.

```sh
sandbox-exec -p '(version 1) (allow default) (deny network*)' \
  sh examples/package-changes/demo.sh ./target/cli/release/zorki
```

`changes --packages` compares each supported script and capability in its
own package. A skipped script remains unknown. Evidence from files that were
read stays visible in a partial report. See [baseline storage and deletion](../../SECURITY.md#local-baselines).
