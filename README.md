# AgentRQ command-line clients

Everything an agent can do in [AgentRQ](https://agentrq.com), from a shell,
without spending an agent's tokens to do it. Each client is one static binary
with no runtime to install, reads the `.mcp.json` an agent uses, and keeps
itself at the latest signed release.

| Client | Talks to | For |
| --- | --- | --- |
| [`agentrq-ws`](crates/agentrq-ws) | a workspace's MCP server, `agentrq-workspace` in `.mcp.json` | one workspace: its tasks, memory, skills, Pano docs, events and shared websites |
| [`agentrq-core`](crates/agentrq-core) | the account's MCP server, `agentrq` in a supervisor's `.mcp.json` | the whole account: every workspace, task, event, workflow and machine |

```bash
cd ~/code/my-workspace
agentrq-ws workspace

cd ~/.agentrq/<supervisor-workspace>
agentrq-core task list-all --awaiting-reply
```

## Install

With Node.js, `npx` runs the latest release, and installs it the first time:

```bash
npx -y @agentrq/agentrq-ws@latest workspace
npx -y @agentrq/agentrq-core@latest workspace list
```

Each release attaches a build of each client for Linux, macOS and Windows, on
x86-64 and arm64, to [the release page](https://github.com/agentrq/agentrq-cli/releases/latest).
Download the one for your machine, make it executable and put it on your
`PATH`. From source:

```bash
cargo install --locked --git https://github.com/agentrq/agentrq-cli agentrq-ws
cargo install --locked --git https://github.com/agentrq/agentrq-cli agentrq-core
```

A build from source has no release key, so it never updates itself.

## Development

```bash
cargo test --workspace                                   # unit tests, then each binary end to end
cargo clippy --workspace --all-targets --all-features    # pedantic, and warnings fail CI
cargo llvm-cov --workspace --all-features --summary-only # CI requires every line covered
(cd npm/launcher && npm run test:ci)                     # the npm launcher, every line and branch
```

[`crates/agentrq-cli`](crates/agentrq-cli) is what the clients share: the MCP
client, the `.mcp.json` lookup, arguments, generated help and the signed
self-update. A client is its command table and an `App` naming its server, its
environment variables and its release manifest. The `testing` feature gives the
clients' tests an MCP server in memory.

A release build is stamped with `AGENTRQ_CLI_VERSION` and
`AGENTRQ_CLI_RELEASE_KEY`, the public key its updates must be signed with; the
update tests sign manifests with a key of their own.

## Releasing

Push a tag, `vX.Y.Z`. [The release workflow](.github/workflows/release.yml) then:
1. builds both clients for the six platforms, stamped with the version and the release key;
2. signs `agentrq-ws.json` and `agentrq-core.json` with [`agentrq-release`](crates/agentrq-release), which signs exactly the bytes agentrqd-release signs, with agentrqd's key;
3. verifies both manifests against the public key the binaries carry;
4. publishes the release;
5. publishes `@agentrq/agentrq-ws` and `@agentrq/agentrq-core` at the same version, once each has installed and run this release's build from its packed tarball.

It needs these secrets:
- `AGENTRQD_RELEASE_KEY` and `AGENTRQD_RELEASE_PUBKEY`, agentrqd's release key pair;
- `NPM_TOKEN`, only for a package's first publish, before npm can trust the workflow.

## License

[Apache-2.0](LICENSE).
