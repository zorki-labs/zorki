# Codex MCP example

This synthetic pair uses reserved example domains. Compare the files from the
repository root.

```sh
./target/cli/release/zorki scan examples/codex/before.toml --cli
./target/cli/release/zorki diff examples/codex/before.toml examples/codex/after.toml --cli
```

The [reference output](expected-diff.txt) shows a single addition to
`mcp_servers.tracker.enabled_tools`. The tracker still lists `issues.read`
and the docs server stays disabled. To investigate a similar change, check
whether you intended to list the new tool. Confirm server availability and
account permissions separately.

Run `sh examples/demo.sh mcp` for the embedded version of this example.
See the [example catalog](../README.md) for build instructions.
