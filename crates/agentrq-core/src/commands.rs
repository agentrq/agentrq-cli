// Copyright 2026 Contextual, Inc. https://agentrq.com
// This notice may not be modified or removed.

//! The command table: a command for every action of every tool of the
//! account's server, named `<tool> <action>` with the action in kebab-case,
//! so what the server's help says is what to type.
//!
//! Each command reads its positional arguments and options into the action's
//! payload, under the server's own field names, and sends it as an agent
//! would. `--payload` carries any field no option names.

use agentrq_cli::args::Opt;
use agentrq_cli::command::{Command, Ctx, Outcome, save_attachment, whole};
use agentrq_cli::error::{Error, Result};
use serde_json::{Map, Number, Value, json};

/// How a value on the command line becomes a payload field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A string, as given.
    Text,
    /// A string that may be long: `@path` reads a file and `-` stdin.
    Prose,
    /// A whole number, 0 or more.
    Whole,
    /// Any number.
    Number,
    /// An option given without a value, sent as `true`; left out otherwise.
    Flag,
    /// `true` or `false`, also spelled yes/no, on/off or 1/0.
    Bool,
    /// JSON, inline, `@path` or `-`.
    Json,
}

/// A positional argument: the payload field it fills, and how.
pub type Arg = (&'static str, Kind);

/// An option: its flag, the payload field it fills, and how.
pub type Field = (&'static str, &'static str, Kind);

/// `--payload`, which every action takes: fields no option names.
const PAYLOAD: Opt = Opt::value(
    "payload",
    "More of the payload, as a JSON object (@file or - for stdin); the options win",
);

/// The option for a field: a flag takes no value.
const fn option(flag: &'static str, kind: Kind, description: &'static str) -> Opt {
    match kind {
        Kind::Flag => Opt::flag(flag, description),
        _ => Opt::value(flag, description),
    }
}

/// A command that sends one action: its arguments and options become the
/// payload. Each option is listed once, so its flag, its field and its help
/// cannot drift apart.
macro_rules! action {
    (
        $tool:literal . $action:literal => [$($word:literal),+],
        $summary:literal,
        $usage:literal,
        args: [$(($arg:literal, $arg_kind:ident)),* $(,)?],
        options: [$(($flag:literal, $key:literal, $kind:ident, $help:expr)),* $(,)?] $(,)?
    ) => {
        Command {
            path: &[$($word),+],
            summary: $summary,
            usage: $usage,
            options: &[$(option($flag, Kind::$kind, $help),)* PAYLOAD],
            run: |ctx| {
                send(
                    ctx,
                    $tool,
                    $action,
                    &[$(($arg, Kind::$arg_kind)),*],
                    &[$(($flag, $key, Kind::$kind)),*],
                )
            },
        }
    };
}

/// `<tool> help [action]`: the server's own help for a tool.
macro_rules! tool_help {
    ($tool:literal) => {
        Command {
            path: &[$tool, "help"],
            summary: concat!(
                "The server's help for its ",
                $tool,
                " tool: its actions, or one action's payload"
            ),
            usage: concat!($tool, " help [action]"),
            options: &[],
            run: |ctx| ctx.action_help($tool),
        }
    };
}

const VERBOSE: &str = "Answer with the whole task, its messages and tool calls included";

const WORKSPACE: &[Command] = &[
    action!(
        "workspace"."list" => ["workspace", "list"],
        "List the account's workspaces, and what each one's agent is doing",
        "workspace list [--include-archived] [--include-details]",
        args: [],
        options: [
            ("include-archived", "includeArchived", Flag, "Include archived workspaces"),
            ("include-details", "includeDetails", Flag, "Every field of each workspace, its description and settings included"),
        ],
    ),
    action!(
        "workspace"."create" => ["workspace", "create"],
        "Create a workspace",
        "workspace create <name> [--description TEXT] [--self-learning-loop-note TEXT] [--notification-settings JSON]",
        args: [("name", Text)],
        options: [
            ("description", "description", Prose, "Its mission: what its agent is for (@file or -)"),
            ("self-learning-loop-note", "selfLearningLoopNote", Prose, "A note its agent keeps about what it learned"),
            ("notification-settings", "notificationSettings", Json, "Its notification settings, as the web app stores them"),
        ],
    ),
    action!(
        "workspace"."get" => ["workspace", "get"],
        "Get a workspace, with its mcpUrl and what its agent is doing",
        "workspace get <id>",
        args: [("id", Text)],
        options: [],
    ),
    action!(
        "workspace"."update" => ["workspace", "update"],
        "Update a workspace: only the fields given change",
        "workspace update <id> [--name NAME] [--description TEXT] [--self-learning-loop-note TEXT] [--notification-settings JSON]",
        args: [("id", Text)],
        options: [
            ("name", "name", Text, "A new name, in kebab-case"),
            ("description", "description", Prose, "A new mission (@file or -)"),
            ("self-learning-loop-note", "selfLearningLoopNote", Prose, "A new self-learning note"),
            ("notification-settings", "notificationSettings", Json, "New notification settings, as the web app stores them"),
        ],
    ),
    action!(
        "workspace"."stats" => ["workspace", "stats"],
        "Get a workspace's statistics over 7 or 30 days",
        "workspace stats <id> <range> [--from UNIX] [--to UNIX]",
        args: [("id", Text), ("range", Text)],
        options: [
            ("from", "from", Whole, "From this Unix time"),
            ("to", "to", Whole, "To this Unix time"),
        ],
    ),
    action!(
        "workspace"."fork" => ["workspace", "fork"],
        "Fork a workspace: its own queue and agent, sharing the parent's settings, memory and skills",
        "workspace fork <workspaceId> [--name NAME]",
        args: [("workspaceId", Text)],
        options: [("name", "name", Text, "The fork's name, in kebab-case (default: <parent>-fork)")],
    ),
    action!(
        "workspace"."mergeFork" => ["workspace", "merge-fork"],
        "Merge a fork back into its parent and remove it",
        "workspace merge-fork <workspaceId> [--delete-folder]",
        args: [("workspaceId", Text)],
        options: [("delete-folder", "deleteFolder", Flag, "Also delete the fork's folder on its machine")],
    ),
    tool_help!("workspace"),
];

const TASK: &[Command] = &[
    action!(
        "task"."list" => ["task", "list"],
        "List a workspace's tasks",
        "task list <workspaceId> [--status S] [--filter TEXT] [--created-by WHO] [--created-by-workspace-id ID] [--awaiting-reply] [--limit N] [--offset N] [--include-body]",
        args: [("workspaceId", Text)],
        options: [
            ("status", "status", Text, "Only tasks with this status"),
            ("filter", "filter", Text, "Only tasks whose title or body contains it"),
            ("created-by", "createdBy", Text, "Only tasks created by human or agent"),
            ("created-by-workspace-id", "createdByWorkspaceId", Text, "Only tasks this workspace delegated"),
            ("awaiting-reply", "awaitingReply", Flag, "Only tasks awaiting a reply"),
            ("limit", "limit", Whole, "At most this many (default 5, at most 50)"),
            ("offset", "offset", Whole, "Skip this many"),
            ("include-body", "includeBody", Flag, "Each task whole, its body included"),
        ],
    ),
    action!(
        "task"."listAll" => ["task", "list-all"],
        "List the tasks of every workspace",
        "task list-all [--status S] [--filter TEXT] [--created-by WHO] [--created-by-workspace-id ID] [--awaiting-reply] [--limit N] [--offset N] [--include-body]",
        args: [],
        options: [
            ("status", "status", Text, "Only tasks with this status"),
            ("filter", "filter", Text, "Only tasks whose title or body contains it"),
            ("created-by", "createdBy", Text, "Only tasks created by human or agent"),
            ("created-by-workspace-id", "createdByWorkspaceId", Text, "Only tasks this workspace delegated"),
            ("awaiting-reply", "awaitingReply", Flag, "Only tasks awaiting a reply"),
            ("limit", "limit", Whole, "At most this many (default 5, at most 50)"),
            ("offset", "offset", Whole, "Skip this many"),
            ("include-body", "includeBody", Flag, "Each task whole, its body included"),
        ],
    ),
    action!(
        "task"."create" => ["task", "create"],
        "Create a task in a workspace",
        "task create <workspaceId> <title> [--body TEXT] [--assignee agent|human] [--cron-schedule CRON] [--parent-id ID] [--allow-all-commands] [--verbose]",
        args: [("workspaceId", Text), ("title", Text)],
        options: [
            ("body", "body", Prose, "What is to be done (@file or -)"),
            ("assignee", "assignee", Text, "agent or human"),
            ("cron-schedule", "cronSchedule", Text, "A 5-field cron schedule, at most hourly"),
            ("parent-id", "parentId", Text, "The task this one belongs under"),
            ("allow-all-commands", "allowAllCommands", Flag, "Let its agent run every command without asking"),
            ("verbose", "verbose", Flag, VERBOSE),
        ],
    ),
    action!(
        "task"."get" => ["task", "get"],
        "Get a task, with its messages",
        "task get <workspaceId> <taskId> [--include-tool-calls] [--messages-since TIME]",
        args: [("workspaceId", Text), ("taskId", Text)],
        options: [
            ("include-tool-calls", "includeToolCalls", Flag, "Add the agent's tool calls"),
            ("messages-since", "messagesSince", Text, "Only the messages after this RFC3339 time"),
        ],
    ),
    action!(
        "task"."messages" => ["task", "messages"],
        "Page through a task's messages, newest first",
        "task messages <workspaceId> <taskId> [--since ID|TIME] [--before ID|TIME] [--limit N] [--max-chars N]",
        args: [("workspaceId", Text), ("taskId", Text)],
        options: [
            ("since", "since", Text, "Only the messages after this one: an id or an RFC3339 time"),
            ("before", "before", Text, "Only the messages before this one: an id or an RFC3339 time"),
            ("limit", "limit", Whole, "At most this many (default 5, at most 100)"),
            ("max-chars", "maxChars", Whole, "Cut each message to this many characters"),
        ],
    ),
    action!(
        "task"."changes" => ["task", "changes"],
        "The tasks that changed since a time, to follow them",
        "task changes <since> [--workspace-id ID] [--created-by-workspace-id ID] [--limit N] [--exclude-self]",
        args: [("since", Text)],
        options: [
            ("workspace-id", "workspaceId", Text, "Only this workspace's tasks"),
            ("created-by-workspace-id", "createdByWorkspaceId", Text, "Only the tasks this workspace delegated"),
            ("limit", "limit", Whole, "At most this many (default 20, at most 100)"),
            ("exclude-self", "excludeSelf", Flag, "Leave out what you wrote yourself"),
        ],
    ),
    action!(
        "task"."reply" => ["task", "reply"],
        "Post a message on a task",
        "task reply <workspaceId> <taskId> <text> [--verbose]",
        args: [("workspaceId", Text), ("taskId", Text), ("text", Prose)],
        options: [("verbose", "verbose", Flag, VERBOSE)],
    ),
    action!(
        "task"."followUp" => ["task", "follow-up"],
        "Ask a task's agent for more on it, and reopen it",
        "task follow-up <workspaceId> <taskId> <text> [--verbose]",
        args: [("workspaceId", Text), ("taskId", Text), ("text", Prose)],
        options: [("verbose", "verbose", Flag, VERBOSE)],
    ),
    action!(
        "task"."respond" => ["task", "respond"],
        "Answer a task's pending question or permission request",
        "task respond <workspaceId> <taskId> <allow|allow_all|reject|text> [--text TEXT] [--verbose]",
        args: [("workspaceId", Text), ("taskId", Text), ("action", Text)],
        options: [
            ("text", "text", Prose, "With text, the reply to post (@file or -)"),
            ("verbose", "verbose", Flag, VERBOSE),
        ],
    ),
    action!(
        "task"."updateStatus" => ["task", "update-status"],
        "Set a task's status",
        "task update-status <workspaceId> <taskId> <status> [--verbose]",
        args: [("workspaceId", Text), ("taskId", Text), ("status", Text)],
        options: [("verbose", "verbose", Flag, VERBOSE)],
    ),
    action!(
        "task"."updateSortingOrder" => ["task", "update-sorting-order"],
        "Move a task in its list: lower sorts first",
        "task update-sorting-order <workspaceId> <taskId> <sortOrder> [--verbose]",
        args: [("workspaceId", Text), ("taskId", Text), ("sortOrder", Number)],
        options: [("verbose", "verbose", Flag, VERBOSE)],
    ),
    action!(
        "task"."updateAssignee" => ["task", "update-assignee"],
        "Hand a task to its agent or to the human",
        "task update-assignee <workspaceId> <taskId> <agent|human> [--verbose]",
        args: [("workspaceId", Text), ("taskId", Text), ("assignee", Text)],
        options: [("verbose", "verbose", Flag, VERBOSE)],
    ),
    action!(
        "task"."updateAllowAll" => ["task", "update-allow-all"],
        "Let a task's agent run every command without asking, or not",
        "task update-allow-all <workspaceId> <taskId> <true|false> [--verbose]",
        args: [("workspaceId", Text), ("taskId", Text), ("allowAll", Bool)],
        options: [("verbose", "verbose", Flag, VERBOSE)],
    ),
    action!(
        "task"."updateBody" => ["task", "update-body"],
        "Replace a not-started task's body",
        "task update-body <workspaceId> <taskId> <body> [--verbose]",
        args: [("workspaceId", Text), ("taskId", Text), ("body", Prose)],
        options: [("verbose", "verbose", Flag, VERBOSE)],
    ),
    action!(
        "task"."updateSchedule" => ["task", "update-schedule"],
        "Change a scheduled task's title, body or schedule",
        "task update-schedule <workspaceId> <taskId> [--title TEXT] [--body TEXT] [--cron-schedule CRON] [--verbose]",
        args: [("workspaceId", Text), ("taskId", Text)],
        options: [
            ("title", "title", Text, "A new title"),
            ("body", "body", Prose, "A new body (@file or -)"),
            ("cron-schedule", "cronSchedule", Text, "A new 5-field cron schedule"),
            ("verbose", "verbose", Flag, VERBOSE),
        ],
    ),
    action!(
        "task"."delete" => ["task", "delete"],
        "Delete a task, its messages and attachments",
        "task delete <workspaceId> <taskId>",
        args: [("workspaceId", Text), ("taskId", Text)],
        options: [],
    ),
    Command {
        path: &["task", "get-attachment"],
        summary: "Download a task's attachment to a file (no base64, ever)",
        usage: "task get-attachment <workspaceId> <taskId> <attachmentId> [--out DIR|FILE]",
        options: &[Opt::value(
            "out",
            "Destination directory or file (default: OS temp dir)",
        )
        .short('o')],
        run: get_attachment,
    },
    tool_help!("task"),
];

const MEMORY: &[Command] = &[
    action!(
        "memory"."list" => ["memory", "list"],
        "List a workspace's memories: name, size and when each last changed",
        "memory list <workspaceId>",
        args: [("workspaceId", Text)],
        options: [],
    ),
    action!(
        "memory"."get" => ["memory", "get"],
        "Read one of a workspace's memories in full",
        "memory get <workspaceId> <name>",
        args: [("workspaceId", Text), ("name", Text)],
        options: [],
    ),
    tool_help!("memory"),
];

const SKILLS: &[Command] = &[
    action!(
        "skills"."search" => ["skills", "search"],
        "Find the account's skills as a workspace sees them",
        "skills search <workspaceId> [--q TEXT] [--limit N] [--offset N]",
        args: [("workspaceId", Text)],
        options: [
            ("q", "q", Text, "Text in a skill's name or description, 3 characters or more"),
            ("limit", "limit", Whole, "At most this many (at most 100; default every match)"),
            ("offset", "offset", Whole, "Skip this many"),
        ],
    ),
    action!(
        "skills"."get" => ["skills", "get"],
        "Read one file of a skill; skill://<name> reads its SKILL.md",
        "skills get <workspaceId> <uri>",
        args: [("workspaceId", Text), ("uri", Text)],
        options: [],
    ),
    tool_help!("skills"),
];

const EVENTS: &[Command] = &[
    action!(
        "events"."list" => ["events", "list"],
        "List the account's events",
        "events list",
        args: [],
        options: [],
    ),
    action!(
        "events"."create" => ["events", "create"],
        "Define a named signal that workspaces publish and triggers react to",
        "events create <name> [--payload-guidelines TEXT]",
        args: [("name", Text)],
        options: [("payload-guidelines", "payloadGuidelines", Prose, "What a publisher should put in the payload (@file or -)")],
    ),
    action!(
        "events"."get" => ["events", "get"],
        "Get an event",
        "events get <eventId>",
        args: [("eventId", Text)],
        options: [],
    ),
    action!(
        "events"."update" => ["events", "update"],
        "Replace an event's payload guidelines; its name is fixed",
        "events update <eventId> <payloadGuidelines>",
        args: [("eventId", Text), ("payloadGuidelines", Prose)],
        options: [],
    ),
    action!(
        "events"."delete" => ["events", "delete"],
        "Delete an event; its triggers stop firing",
        "events delete <eventId>",
        args: [("eventId", Text)],
        options: [],
    ),
    action!(
        "events"."listTasks" => ["events", "list-tasks"],
        "List the tasks an event has spawned",
        "events list-tasks <eventId>",
        args: [("eventId", Text)],
        options: [],
    ),
    action!(
        "events"."listTriggers" => ["events", "list-triggers"],
        "List an event's triggers",
        "events list-triggers <eventId>",
        args: [("eventId", Text)],
        options: [],
    ),
    action!(
        "events"."createTrigger" => ["events", "create-trigger"],
        "When an event fires, create a task in a workspace, or an add-on's work in its target",
        "events create-trigger <eventId> --title TEXT [--workspace-id ID] [--body TEXT] [--assignee agent|human] [--cron-schedule CRON] [--allow-all-commands] [--emit-event-id ID] [--target-kind KIND --target-id ID]",
        args: [("eventId", Text)],
        options: [
            ("title", "title", Text, "The task's title; {{EVENT_SUBJECT}} is the event's subject"),
            ("workspace-id", "workspaceId", Text, "The workspace the task is created in"),
            ("body", "body", Prose, "The task's body; {{EVENT_PAYLOAD}} and {{EVENT_FAQ}} are what was published (@file or -)"),
            ("assignee", "assignee", Text, "agent (default) or human"),
            ("cron-schedule", "cronSchedule", Text, "A cron schedule for the task, at most hourly"),
            ("allow-all-commands", "allowAllCommands", Flag, "Let the task run commands without asking"),
            ("emit-event-id", "emitEventId", Text, "The event to publish when the task completes"),
            ("target-kind", "targetKind", Text, "An add-on's target kind, in place of a workspace"),
            ("target-id", "targetId", Text, "The add-on's target"),
        ],
    ),
    action!(
        "events"."getTrigger" => ["events", "get-trigger"],
        "Get an event trigger",
        "events get-trigger <triggerId>",
        args: [("triggerId", Text)],
        options: [],
    ),
    action!(
        "events"."updateTrigger" => ["events", "update-trigger"],
        "Rewrite an event trigger: send the fields to keep as well",
        "events update-trigger <triggerId> --title TEXT [--workspace-id ID] [--body TEXT] [--assignee agent|human] [--cron-schedule CRON] [--allow-all-commands] [--emit-event-id ID] [--target-kind KIND --target-id ID]",
        args: [("triggerId", Text)],
        options: [
            ("title", "title", Text, "The task's title; {{EVENT_SUBJECT}} is the event's subject"),
            ("workspace-id", "workspaceId", Text, "The workspace the task is created in"),
            ("body", "body", Prose, "The task's body; {{EVENT_PAYLOAD}} and {{EVENT_FAQ}} are what was published (@file or -)"),
            ("assignee", "assignee", Text, "agent (default) or human"),
            ("cron-schedule", "cronSchedule", Text, "A cron schedule for the task, at most hourly"),
            ("allow-all-commands", "allowAllCommands", Flag, "Let the task run commands without asking"),
            ("emit-event-id", "emitEventId", Text, "The event to publish when the task completes"),
            ("target-kind", "targetKind", Text, "An add-on's target kind, in place of a workspace"),
            ("target-id", "targetId", Text, "The add-on's target"),
        ],
    ),
    action!(
        "events"."deleteTrigger" => ["events", "delete-trigger"],
        "Delete an event trigger",
        "events delete-trigger <triggerId>",
        args: [("triggerId", Text)],
        options: [],
    ),
    tool_help!("events"),
];

const WORKFLOWS: &[Command] = &[
    action!(
        "workflows"."list" => ["workflows", "list"],
        "List the account's workflows",
        "workflows list",
        args: [],
        options: [],
    ),
    action!(
        "workflows"."create" => ["workflows", "create"],
        "Create a workflow: a graph of events and the workspaces they hand off to",
        "workflows create <name> [--description TEXT] [--start-event-id ID]",
        args: [("name", Text)],
        options: [
            ("description", "description", Prose, "What the workflow is for (@file or -)"),
            ("start-event-id", "startEventId", Text, "The event that starts it"),
        ],
    ),
    action!(
        "workflows"."get" => ["workflows", "get"],
        "Get a workflow, with its steps",
        "workflows get <workflowId>",
        args: [("workflowId", Text)],
        options: [],
    ),
    action!(
        "workflows"."getText" => ["workflows", "get-text"],
        "Get a workflow's graph as an indented document",
        "workflows get-text <workflowId>",
        args: [("workflowId", Text)],
        options: [],
    ),
    action!(
        "workflows"."update" => ["workflows", "update"],
        "Update a workflow: only the fields given change",
        "workflows update <workflowId> [--name NAME] [--description TEXT] [--start-event-id ID] [--layout JSON]",
        args: [("workflowId", Text)],
        options: [
            ("name", "name", Text, "A new name"),
            ("description", "description", Prose, "A new description (@file or -)"),
            ("start-event-id", "startEventId", Text, "A new start event"),
            ("layout", "layout", Prose, "Canvas positions, as the web app stores them"),
        ],
    ),
    action!(
        "workflows"."delete" => ["workflows", "delete"],
        "Delete a workflow",
        "workflows delete <workflowId>",
        args: [("workflowId", Text)],
        options: [],
    ),
    action!(
        "workflows"."replaceFromText" => ["workflows", "replace-from-text"],
        "Replace a workflow's whole graph with an indented document",
        "workflows replace-from-text <workflowId> <text>",
        args: [("workflowId", Text), ("text", Prose)],
        options: [],
    ),
    action!(
        "workflows"."listSteps" => ["workflows", "list-steps"],
        "List a workflow's steps",
        "workflows list-steps <workflowId>",
        args: [("workflowId", Text)],
        options: [],
    ),
    action!(
        "workflows"."createStep" => ["workflows", "create-step"],
        "Add a step: when an event fires, create a task in a workspace",
        "workflows create-step <workflowId> --event-id ID --workspace-id ID --title TEXT [--body TEXT] [--assignee agent|human] [--allow-all-commands] [--emit-event-id ID]",
        args: [("workflowId", Text)],
        options: [
            ("event-id", "eventId", Text, "The event the step reacts to"),
            ("workspace-id", "workspaceId", Text, "The workspace its task is created in"),
            ("title", "title", Text, "The task's title"),
            ("body", "body", Prose, "The task's body (@file or -)"),
            ("assignee", "assignee", Text, "agent (default) or human"),
            ("allow-all-commands", "allowAllCommands", Flag, "Let the task run commands without asking"),
            ("emit-event-id", "emitEventId", Text, "The event to publish when the task completes"),
        ],
    ),
    action!(
        "workflows"."deleteStep" => ["workflows", "delete-step"],
        "Delete a workflow's step",
        "workflows delete-step <workflowId> <stepId>",
        args: [("workflowId", Text), ("stepId", Text)],
        options: [],
    ),
    action!(
        "workflows"."listTasks" => ["workflows", "list-tasks"],
        "List the tasks a workflow has spawned",
        "workflows list-tasks <workflowId>",
        args: [("workflowId", Text)],
        options: [],
    ),
    tool_help!("workflows"),
];

const MACHINES: &[Command] = &[
    action!(
        "machines"."list" => ["machines", "list"],
        "List the machines running agentrqd, and the agents on them",
        "machines list",
        args: [],
        options: [],
    ),
    action!(
        "machines"."createEnrolmentCode" => ["machines", "create-enrolment-code"],
        "Mint a one-time code that enrols a new machine with agentrqd",
        "machines create-enrolment-code",
        args: [],
        options: [],
    ),
    action!(
        "machines"."launchAgent" => ["machines", "launch-agent"],
        "Start an agent for a workspace on one of the account's machines",
        "machines launch-agent <workspaceId> <machineId> <claude-code|acp-gateway> [--model M] [--effort E] [--autocompact W] [--agent A] [--acp-version V]",
        args: [("workspaceId", Text), ("machineId", Text), ("kind", Text)],
        options: [
            ("model", "model", Text, "The model, such as opus (default: the agent's)"),
            ("effort", "effort", Text, "claude-code only: low, medium, high, xhigh or max"),
            ("autocompact", "autocompact", Text, "claude-code only: the auto-compact window, such as 600k"),
            ("agent", "agent", Text, "acp-gateway only: which agent the gateway runs"),
            ("acp-version", "acpVersion", Text, "acp-gateway only: the ACP version (default 1)"),
        ],
    ),
    action!(
        "machines"."stopAgent" => ["machines", "stop-agent"],
        "Stop a workspace's agent, ending whatever it is in the middle of",
        "machines stop-agent <workspaceId>",
        args: [("workspaceId", Text)],
        options: [],
    ),
    tool_help!("machines"),
];

/// Every command, in the order the help lists them.
pub fn all() -> Vec<&'static Command> {
    WORKSPACE
        .iter()
        .chain(TASK)
        .chain(MEMORY)
        .chain(SKILLS)
        .chain(EVENTS)
        .chain(WORKFLOWS)
        .chain(MACHINES)
        .chain(agentrq_cli::pano::COMMANDS)
        .chain(agentrq_cli::tools::COMMANDS)
        .collect()
}

/// Send `action` of `tool`, its payload read from the command line.
fn send(
    ctx: &mut Ctx<'_>,
    tool: &str,
    action: &str,
    args: &[Arg],
    fields: &[Field],
) -> Result<Outcome> {
    if let Some(extra) = ctx.args.positionals.get(args.len()) {
        return Err(Error::usage(format!("unexpected argument \"{extra}\"")));
    }
    let mut payload = more_payload(ctx)?;
    for (index, (key, kind)) in args.iter().enumerate() {
        let raw = ctx.required(index, key)?;
        payload.insert((*key).to_owned(), read(ctx, &raw, key, *kind)?);
    }
    for (flag, key, kind) in fields {
        if *kind == Kind::Flag {
            if ctx.args.flag(flag) {
                payload.insert((*key).to_owned(), Value::Bool(true));
            }
        } else if let Some(raw) = ctx.value(flag).map(str::to_owned) {
            let name = format!("--{flag}");
            payload.insert((*key).to_owned(), read(ctx, &raw, &name, *kind)?);
        }
    }
    ctx.action(tool, action, Value::Object(payload))
}

/// `--payload`: an object, or nothing.
fn more_payload(ctx: &mut Ctx<'_>) -> Result<Map<String, Value>> {
    let Some(raw) = ctx.text_option("payload", "the payload")? else {
        return Ok(Map::new());
    };
    match serde_json::from_str(&raw) {
        Ok(Value::Object(map)) => Ok(map),
        Ok(_) => Err(Error::usage("--payload must be a JSON object")),
        Err(err) => Err(Error::usage(format!("--payload is not valid JSON: {err}"))),
    }
}

/// One value, as `kind` says; `name` names it in an error.
fn read(ctx: &mut Ctx<'_>, raw: &str, name: &str, kind: Kind) -> Result<Value> {
    let flag = name.trim_start_matches('-');
    Ok(match kind {
        Kind::Text | Kind::Flag => Value::from(raw),
        Kind::Prose => Value::from(ctx.text(Some(raw), name)?.unwrap_or_default()),
        Kind::Whole => Value::from(whole(raw, flag, 0)?),
        Kind::Number => raw
            .trim()
            .parse::<f64>()
            .ok()
            .and_then(Number::from_f64)
            .map(Value::Number)
            .ok_or_else(|| Error::usage(format!("{name} must be a number")))?,
        Kind::Bool => match raw.to_ascii_lowercase().as_str() {
            "true" | "yes" | "on" | "1" => Value::Bool(true),
            "false" | "no" | "off" | "0" => Value::Bool(false),
            _ => return Err(Error::usage(format!("{name} must be true or false"))),
        },
        Kind::Json => {
            let text = ctx.text(Some(raw), name)?.unwrap_or_default();
            serde_json::from_str(&text)
                .map_err(|err| Error::usage(format!("{name} is not valid JSON: {err}")))?
        }
    })
}

/// `task get-attachment`: the file, written to disk.
fn get_attachment(ctx: &mut Ctx<'_>) -> Result<Outcome> {
    let workspace_id = ctx.required(0, "workspaceId")?;
    let task_id = ctx.required(1, "taskId")?;
    let attachment_id = ctx.required(2, "attachmentId")?;
    let answer = ctx.client.call_action(
        "task",
        "getAttachment",
        agentrq_cli::command::object(json!({
            "workspaceId": workspace_id,
            "taskId": task_id,
            "attachmentId": attachment_id,
        })),
        None,
    )?;
    save_attachment(ctx, &answer.text, &attachment_id, &task_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use agentrq_cli::testing::{FakeDownloads, FakeServer, only_call};
    use std::path::Path;

    fn fake() -> FakeServer {
        FakeServer::with_action_tools(&[
            "workspace",
            "task",
            "memory",
            "skills",
            "events",
            "workflows",
            "machines",
            "pano",
        ])
    }

    fn run(server: &FakeServer, argv: &[&str]) -> Result<Outcome> {
        agentrq_cli::testing::run(&crate::APP, server, argv)
    }

    fn run_with(server: &FakeServer, cwd: &Path, stdin: &str, argv: &[&str]) -> Result<Outcome> {
        agentrq_cli::testing::run_with(
            &crate::APP,
            server,
            &FakeDownloads::default(),
            cwd,
            stdin,
            argv,
        )
    }

    /// The camelCase action a command's last word names: `update-status`
    /// is `updateStatus`.
    fn camel(kebab: &str) -> String {
        let mut words = kebab.split('-');
        let first = words.next().unwrap_or_default().to_owned();
        words.fold(first, |mut out, word| {
            let mut chars = word.chars();
            out.extend(chars.next().map(|c| c.to_ascii_uppercase()));
            out.push_str(chars.as_str());
            out
        })
    }

    /// `<name>` arguments in a usage line, as values to run it with.
    fn positionals(usage: &str) -> Vec<&'static str> {
        usage
            .split_whitespace()
            .filter(|word| word.starts_with('<'))
            .map(|_| "1")
            .collect()
    }

    #[test]
    fn every_action_of_the_server_has_its_command() {
        // The actions of SUPERVISOR_ACTIONS in agentrq/agentrq, which a test
        // there keeps equal to the server's: every one must be reached.
        let expected: &[(&str, &[&str])] = &[
            (
                "workspace",
                &[
                    "list",
                    "create",
                    "get",
                    "update",
                    "stats",
                    "fork",
                    "mergeFork",
                    "help",
                ],
            ),
            (
                "task",
                &[
                    "list",
                    "listAll",
                    "create",
                    "get",
                    "messages",
                    "changes",
                    "reply",
                    "followUp",
                    "respond",
                    "updateStatus",
                    "updateSortingOrder",
                    "updateAssignee",
                    "updateAllowAll",
                    "updateBody",
                    "updateSchedule",
                    "delete",
                    "getAttachment",
                    "help",
                ],
            ),
            ("memory", &["list", "get", "help"]),
            ("skills", &["search", "get", "help"]),
            (
                "events",
                &[
                    "list",
                    "create",
                    "get",
                    "update",
                    "delete",
                    "listTasks",
                    "listTriggers",
                    "createTrigger",
                    "getTrigger",
                    "updateTrigger",
                    "deleteTrigger",
                    "help",
                ],
            ),
            (
                "workflows",
                &[
                    "list",
                    "create",
                    "get",
                    "getText",
                    "update",
                    "delete",
                    "replaceFromText",
                    "listSteps",
                    "createStep",
                    "deleteStep",
                    "listTasks",
                    "help",
                ],
            ),
            (
                "machines",
                &[
                    "list",
                    "createEnrolmentCode",
                    "launchAgent",
                    "stopAgent",
                    "help",
                ],
            ),
            (
                "pano",
                &[
                    "save", "edit", "read", "comment", "attach", "delete", "help",
                ],
            ),
        ];
        let mut want = std::collections::BTreeSet::new();
        for (tool, actions) in expected {
            want.extend(actions.iter().map(|action| format!("{tool}.{action}")));
        }
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.txt");
        std::fs::write(&file, "a").unwrap();
        let file = file.display().to_string();
        let mut reached = std::collections::BTreeSet::new();
        for command in all() {
            let server = fake();
            let mut argv: Vec<&str> = command.path.to_vec();
            argv.extend(positionals(command.usage));
            // What the Pano's writes need beyond their arguments.
            argv.extend(match command.name().as_str() {
                "pano save" => vec!["--title", "t", "--markdown", "m"],
                "pano edit" => vec!["--version", "1", "--append", "x"],
                "pano attach" => vec!["--file", file.as_str()],
                _ => vec![],
            });
            let _ = run(&server, &argv);
            reached.extend(server.calls().into_iter().map(|(tool, arguments)| {
                format!("{tool}.{}", arguments["action"].as_str().unwrap_or("?"))
            }));
        }
        reached.remove("help.?");
        reached.retain(|name| !name.ends_with(".?"));
        let missing: Vec<_> = want.difference(&reached).collect();
        assert!(missing.is_empty(), "no command for {missing:?}");
        let unknown: Vec<_> = reached.difference(&want).collect();
        assert!(
            unknown.is_empty(),
            "commands for actions the server lacks: {unknown:?}"
        );
    }

    #[test]
    fn a_command_is_its_tool_and_its_action_in_kebab_case() {
        for command in all() {
            assert!(
                command.usage.starts_with(&command.name()),
                "{}",
                command.usage
            );
            let server = fake();
            let mut argv: Vec<&str> = command.path.to_vec();
            argv.extend(positionals(command.usage));
            let _ = run(&server, &argv);
            let Some((tool, arguments)) = server.calls().into_iter().next() else {
                continue;
            };
            if tool == "help" || command.path.len() < 2 || command.path[0] == "pano" {
                continue;
            }
            assert_eq!(tool, command.path[0], "{}", command.name());
            assert_eq!(
                arguments["action"].as_str(),
                Some(camel(command.path[1]).as_str()),
                "{}",
                command.name()
            );
            // Every option is a field in kebab-case, and named in the usage.
            for option in command.options {
                if option.name != "payload" && option.name != "out" {
                    assert!(
                        command.usage.contains(&format!("--{}", option.name)),
                        "{} --{}",
                        command.name(),
                        option.name
                    );
                }
            }
        }
    }

    #[test]
    fn arguments_and_options_fill_the_payload_by_kind() {
        let server = fake();
        run(
            &server,
            &[
                "task",
                "list",
                "0ws",
                "--status",
                "ongoing",
                "--limit",
                "3",
                "--awaiting-reply",
            ],
        )
        .unwrap();
        assert_eq!(
            only_call(&server),
            (
                "task".into(),
                json!({"action": "list", "payload": {"workspaceId": "0ws", "status": "ongoing", "awaitingReply": true, "limit": 3}})
            )
        );

        let server = fake();
        run(
            &server,
            &["task", "update-sorting-order", "0ws", "0t", "2.5"],
        )
        .unwrap();
        assert_eq!(only_call(&server).1["payload"]["sortOrder"], json!(2.5));

        for (given, sent) in [("yes", true), ("OFF", false), ("1", true), ("false", false)] {
            let server = fake();
            run(&server, &["task", "update-allow-all", "0ws", "0t", given]).unwrap();
            assert_eq!(only_call(&server).1["payload"]["allowAll"], json!(sent));
        }

        let server = fake();
        run(
            &server,
            &[
                "workspace",
                "update",
                "0ws",
                "--notification-settings",
                r#"{"email": false}"#,
                "--payload",
                r#"{"name": "from-payload", "description": "kept"}"#,
                "--name",
                "from-flag",
            ],
        )
        .unwrap();
        assert_eq!(
            only_call(&server).1["payload"],
            json!({"description": "kept", "name": "from-flag", "id": "0ws", "notificationSettings": {"email": false}})
        );
    }

    #[test]
    fn long_text_comes_from_a_file_or_stdin() {
        let dir = tempfile::tempdir().unwrap();
        let notes = dir.path().join("notes.md");
        std::fs::write(&notes, "# Notes").unwrap();
        let body = format!("@{}", notes.display());
        let server = fake();
        run_with(
            &server,
            dir.path(),
            "",
            &["task", "create", "0ws", "Notes", "--body", &body],
        )
        .unwrap();
        assert_eq!(only_call(&server).1["payload"]["body"], "# Notes");
        let server = fake();
        run_with(
            &server,
            dir.path(),
            "from stdin",
            &["task", "reply", "0ws", "0t", "-"],
        )
        .unwrap();
        assert_eq!(only_call(&server).1["payload"]["text"], "from stdin");
    }

    #[test]
    fn refuses_what_it_cannot_send() {
        let server = fake();
        let err = |argv: &[&str]| run(&server, argv).unwrap_err().to_string();
        assert_eq!(
            err(&["task", "get", "0ws"]),
            "missing required argument <taskId>"
        );
        assert_eq!(
            err(&["workspace", "get", "0ws", "extra"]),
            "unexpected argument \"extra\""
        );
        assert_eq!(
            err(&["task", "list", "0ws", "--limit=-1"]),
            "--limit must be a whole number, 0 or more"
        );
        assert_eq!(
            err(&["task", "update-sorting-order", "0ws", "0t", "first"]),
            "sortOrder must be a number"
        );
        assert_eq!(
            err(&["task", "update-allow-all", "0ws", "0t", "maybe"]),
            "allowAll must be true or false"
        );
        assert!(
            err(&["workspace", "update", "0ws", "--notification-settings", "{"])
                .starts_with("--notification-settings is not valid JSON: ")
        );
        assert_eq!(
            err(&["events", "list", "--payload", "[1]"]),
            "--payload must be a JSON object"
        );
        assert!(
            err(&["events", "list", "--payload", "{"]).starts_with("--payload is not valid JSON: ")
        );
        assert_eq!(server.calls().len(), 0);
    }

    #[test]
    fn get_attachment_writes_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let server = fake();
        server.reply_json(200, &json!({"jsonrpc": "2.0", "id": 4, "result": {"content": [{"type": "text", "text": "{\"filename\": \"notes.txt\", \"data\": \"aGk=\"}"}]}}));
        let outcome = run_with(
            &server,
            dir.path(),
            "",
            &["task", "get-attachment", "0ws", "0t", "a1", "--out", "."],
        )
        .unwrap();
        assert_eq!(std::fs::read(dir.path().join("notes.txt")).unwrap(), b"hi");
        assert_eq!(
            outcome.text,
            dir.path().join("notes.txt").display().to_string()
        );
        assert_eq!(
            server.calls()[0].1,
            json!({"action": "getAttachment", "payload": {"workspaceId": "0ws", "taskId": "0t", "attachmentId": "a1"}})
        );
    }

    #[test]
    fn only_a_flag_takes_no_value() {
        use agentrq_cli::args::Kind as Takes;
        assert_eq!(option("verbose", Kind::Flag, "").kind, Takes::Flag);
        for kind in [
            Kind::Text,
            Kind::Prose,
            Kind::Whole,
            Kind::Number,
            Kind::Bool,
            Kind::Json,
        ] {
            assert_eq!(option("x", kind, "").kind, Takes::Value, "{kind:?}");
        }
    }

    #[test]
    fn a_tool_s_help_is_the_server_s() {
        let server = fake();
        run(&server, &["events", "help", "createTrigger"]).unwrap();
        assert_eq!(
            only_call(&server),
            (
                "events".into(),
                json!({"action": "help", "payload": {"topic": "createTrigger"}})
            )
        );
    }
}
