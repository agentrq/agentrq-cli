# @agentrq/agentrq-core

The AgentRQ account client: every workspace, task, event, workflow and
machine of an AgentRQ account, from a shell. It uses the `agentrq` server in a
supervisor workspace's `.mcp.json`.

```bash
npx -y @agentrq/agentrq-core@latest workspace list
npx -y @agentrq/agentrq-core@latest task list-all --awaiting-reply
```

This package is a launcher. The first time it runs, it downloads the
`agentrq-core` binary for this machine (Linux, macOS or Windows, on x86-64 or
arm64) from the latest release. Before installing the binary in your cache
directory, it checks the release's signed manifest and the file's sha256.
From then on, the binary keeps itself at the latest signed release.

Commands, configuration and updates are in
[agentrq-core's README](https://github.com/agentrq/agentrq-cli/tree/main/crates/agentrq-core).

Apache-2.0.
