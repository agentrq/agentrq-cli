# @agentrq/agentrq-ws

The AgentRQ workspace client: everything an agent can do in an AgentRQ
workspace, from a shell, using the workspace's own `.mcp.json`.

```bash
npx -y @agentrq/agentrq-ws@latest workspace
npx -y @agentrq/agentrq-ws@latest task get <taskId>
```

This package is a launcher. The first time it runs, it downloads the
`agentrq-ws` binary for this machine (Linux, macOS or Windows, on x86-64 or
arm64) from the latest release. Before installing the binary in your cache
directory, it checks the release's signed manifest and the file's sha256.
From then on, the binary keeps itself at the latest signed release.

Commands, configuration and updates are in
[agentrq-ws's README](https://github.com/agentrq/agentrq-cli/tree/main/crates/agentrq-ws).

Apache-2.0.
