# agentrq-core

The AgentRQ account client: everything a supervisor's agent can do across an
AgentRQ account, from a shell, without spending an agent's tokens to do it.
That means every workspace, the tasks of all of them, events, workflows and
machines. It is one static binary with no runtime to install, and it keeps
itself at the latest release.

It reads the `agentrq` server from the `.mcp.json` in the current directory,
or the nearest one above it. A supervisor workspace's folder has one, so there
is nothing to configure there.

```bash
cd ~/.agentrq/<supervisor-workspace>
agentrq-core workspace list
```

A supervisor's folder also names `agentrq-workspace`, the workspace's own
server, which belongs to [agentrq-ws](../agentrq-ws). agentrq-core never falls
back to it: `--server agentrq-workspace` has to name it.

## Install

With Node.js, `npx -y @agentrq/agentrq-core@latest workspace list` runs the latest release,
and installs it the first time.

Each release attaches a build for Linux, macOS and Windows, on x86-64 and arm64,
to [the release page](https://github.com/agentrq/agentrq-cli/releases/latest).
Download the one for your machine, make it executable and put it on your
`PATH`. From source:

```bash
cargo install --locked --git https://github.com/agentrq/agentrq-cli agentrq-core
```

A build from source has no release key, so it never updates itself.

## Keeping up to date

It updates itself the way [agentrq-ws does](../agentrq-ws#keeping-up-to-date),
from `agentrq-core.json` in the latest release. The checks run at most once an
hour, and every manifest must be signed. Its state is kept in the cache
directory under `agentrq-core`. `AGENTRQ_CORE_NO_UPDATE=1` turns updates off.

## Stateless

The account's server keeps no session, so agentrq-core speaks MCP revision
2026-07-28. There is no handshake and nothing to close: a command is one POST.
That POST names its revision, the client and its capabilities in `_meta`, and
its method and tool in the `Mcp-Protocol-Version`, `Mcp-Method` and `Mcp-Name`
headers.

## Commands

Every action of the account's server is a command. They are named the way
agentrq-ws names its own:
- a singular noun, with the action in kebab-case;
- `task status`, `task body` and `task blockers` for the updates of a task's fields;
- `reply` on its own;
- `attachment get`;
- `load` for reading a memory or a skill.

A command's arguments and options fill in the action's payload. Use
`--payload JSON` to send a field that no option names; the options win over
it. Any long text can be given as `@file`, or as `-` to read it from stdin.

`task create` and `reply` take `--attach PATH`, repeatable, as agentrq-ws's do:
the filename, media type and base64 are worked out for you. A file may be as
large as the server says, 4 MB unless its admin set otherwise; a larger one is
refused before anything is sent: gzip it first. A server from before that
setting takes files up to about 3 MB. A reply's files that fit only on their own
go one `reply` each; a new task's must fit its one request.

```bash
agentrq-core reply 0ZzhYQG2qtl 0kTsk7hQx2M "Build is green — log attached" --attach ./run.log
```

| Command | Action |
| --- | --- |
| `workspace list` | `workspace.list`, with `--include-archived` and `--include-details` |
| `workspace create <name>` | `workspace.create` |
| `workspace get <id>` | `workspace.get` |
| `workspace update <id>` | `workspace.update` |
| `workspace stats <id> <7d\|30d>` | `workspace.stats` |
| `workspace fork <workspaceId>` | `workspace.fork` |
| `workspace merge-fork <workspaceId>` | `workspace.mergeFork` |
| `task list <workspaceId>` | `task.list` |
| `task list-all` | `task.listAll` |
| `task create <workspaceId> <title>` | `task.create`, files with `--attach`, the tasks it waits for with `--blocker-task` |
| `task get <workspaceId> <taskId>` | `task.get` |
| `task messages <workspaceId> <taskId>` | `task.messages` |
| `task changes <since>` | `task.changes` |
| `reply <workspaceId> <taskId> <text>` | `task.reply`, files with `--attach` |
| `task follow-up <workspaceId> <taskId> <text>` | `task.followUp` |
| `task respond <workspaceId> <taskId> <action>` | `task.respond` |
| `task status <workspaceId> <taskId> <status>` | `task.updateStatus` |
| `task body <workspaceId> <taskId> <body>` | `task.updateBody` |
| `task blockers <workspaceId> <taskId>` | `task.updateBlockerTaskIds`, with `--add` and `--remove`, each repeatable |
| `task assignee <workspaceId> <taskId> <agent\|human>` | `task.updateAssignee` |
| `task allow-all <workspaceId> <taskId> <on\|off>` | `task.updateAllowAll` |
| `task schedule <workspaceId> <taskId>` | `task.updateSchedule` |
| `task sort-order <workspaceId> <taskId> <n>` | `task.updateSortingOrder` |
| `task delete <workspaceId> <taskId>` | `task.delete` |
| `attachment get <id> --workspace <workspaceId> --task <taskId>` | `task.getAttachment`, written to a file (`--out`) |
| `memory list <workspaceId>` | `memory.list` |
| `memory load <workspaceId> <name>` | `memory.get` |
| `skill search <workspaceId> [q]` | `skills.search` |
| `skill load <workspaceId> <uri>` | `skills.get` |
| `event list`, `create`, `get`, `update`, `delete`, `list-tasks` | `events.*` |
| `event list-triggers`, `create-trigger`, `get-trigger`, `update-trigger`, `delete-trigger` | `events.*Trigger*` |
| `workflow list`, `create`, `get`, `get-text`, `update`, `delete`, `replace-from-text`, `list-tasks` | `workflows.*` |
| `workflow list-steps`, `create-step`, `delete-step` | `workflows.*Step*` |
| `machine list`, `create-enrolment-code` | `machines.*` |
| `machine launch-agent <workspaceId> <machineId> <claude-code\|acp-gateway>` | `machines.launchAgent` |
| `machine stop-agent <workspaceId>` | `machines.stopAgent` |
| `pano save`, `edit`, `read`, `comment`, `attach`, `delete` | `pano.*`, as in agentrq-ws |
| `<noun> help [action]` | the server's help for that tool, or for one of its actions |
| `tools`, `tools help [tool\|tool.action]`, `call <tool>` | any of the server's tools, directly |

`agentrq-core help <command>` shows a command's options.

## Environment

| Variable | |
| --- | --- |
| `AGENTRQ_CORE_URL` | Use this server URL instead of reading `.mcp.json` |
| `AGENTRQ_CORE_SERVER` | Which server in `.mcp.json` to use |
| `AGENTRQ_CORE_NO_UPDATE` | Set to 1 to never update itself |

## License

[Apache-2.0](../../LICENSE).
