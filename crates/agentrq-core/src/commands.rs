// Copyright 2026 Contextual, Inc. https://agentrq.com
// This notice may not be modified or removed.

//! The command table: a command for every action of every tool of the
//! account's server, named as agentrq-ws names its own: a singular noun and
//! the action in kebab-case (`event create-trigger`), `task status` and
//! `task body` for the updates of a task's fields, `reply` on its own,
//! `attachment get`, and `load` for reading a memory or a skill.
//!
//! Each command reads its positional arguments and options into the action's
//! payload, under the server's own field names, and sends it as an agent
//! would. `--payload` carries any field no option names.

use agentrq_cli::args::Opt;
use agentrq_cli::attachments::{
    ATTACH, Attachment, attach_all, json_len, read_attachments, reply_in_groups,
};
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
    /// Strings, repeatable, sent as a list.
    Texts,
    /// Files to attach, repeatable: each path read from disk, and all of them
    /// in the one request.
    Files,
    /// Files to attach to a reply, repeatable: those that do not fit one
    /// request go in a reply each, the text with the first.
    ReplyFiles,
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
        Kind::Texts | Kind::Files | Kind::ReplyFiles => Opt::value(flag, description).many(),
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
        $(optional: [$(($opt_arg:literal, $opt_kind:ident)),* $(,)?],)?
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
                    &[$($(($opt_arg, Kind::$opt_kind)),*)?],
                    &[$(($flag, $key, Kind::$kind)),*],
                )
            },
        }
    };
}

/// `<noun> help [action]`: the server's own help for a tool.
macro_rules! tool_help {
    ($noun:literal, $tool:literal) => {
        Command {
            path: &[$noun, "help"],
            summary: concat!(
                "The server's help for its ",
                $tool,
                " tool: its actions, or one action's payload"
            ),
            usage: concat!($noun, " help [action]"),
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
    tool_help!("workspace", "workspace"),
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
        "task create <workspaceId> <title> [--body TEXT] [--assignee agent|human] [--cron-schedule CRON] [--parent-id ID] [--blocker-task ID]... [--allow-all-commands] [--attach PATH]... [--verbose]",
        args: [("workspaceId", Text), ("title", Text)],
        options: [
            ("body", "body", Prose, "What is to be done (@file or -)"),
            ("assignee", "assignee", Text, "agent or human"),
            ("cron-schedule", "cronSchedule", Text, "A 5-field cron schedule, at most hourly"),
            ("parent-id", "parentId", Text, "The task this one belongs under"),
            ("blocker-task", "blockerTaskIds", Texts, "A task it waits for, in any workspace: no agent is given it until that one is completed (repeatable)"),
            ("allow-all-commands", "allowAllCommands", Flag, "Let its agent run every command without asking"),
            ("attach", "attachments", Files, ATTACH.description),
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
        "task"."reply" => ["reply"],
        "Post a message on a task, optionally with files attached",
        "reply <workspaceId> <taskId> <text> [--attach PATH]... [--verbose]",
        args: [("workspaceId", Text), ("taskId", Text), ("text", Prose)],
        options: [
            ("attach", "attachments", ReplyFiles, ATTACH.description),
            ("verbose", "verbose", Flag, VERBOSE),
        ],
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
        "task"."updateStatus" => ["task", "status"],
        "Set a task's status",
        "task status <workspaceId> <taskId> <status> [--verbose]",
        args: [("workspaceId", Text), ("taskId", Text), ("status", Text)],
        options: [("verbose", "verbose", Flag, VERBOSE)],
    ),
    action!(
        "task"."updateSortingOrder" => ["task", "sort-order"],
        "Move a task in its list: lower sorts first",
        "task sort-order <workspaceId> <taskId> <sortOrder> [--verbose]",
        args: [("workspaceId", Text), ("taskId", Text), ("sortOrder", Number)],
        options: [("verbose", "verbose", Flag, VERBOSE)],
    ),
    action!(
        "task"."updateAssignee" => ["task", "assignee"],
        "Hand a task to its agent or to the human",
        "task assignee <workspaceId> <taskId> <agent|human> [--verbose]",
        args: [("workspaceId", Text), ("taskId", Text), ("assignee", Text)],
        options: [("verbose", "verbose", Flag, VERBOSE)],
    ),
    action!(
        "task"."updateAllowAll" => ["task", "allow-all"],
        "Let a task's agent run every command without asking, or not",
        "task allow-all <workspaceId> <taskId> <true|false> [--verbose]",
        args: [("workspaceId", Text), ("taskId", Text), ("allowAll", Bool)],
        options: [("verbose", "verbose", Flag, VERBOSE)],
    ),
    action!(
        "task"."updateBody" => ["task", "body"],
        "Replace a not-started task's body",
        "task body <workspaceId> <taskId> <body> [--verbose]",
        args: [("workspaceId", Text), ("taskId", Text), ("body", Prose)],
        options: [("verbose", "verbose", Flag, VERBOSE)],
    ),
    action!(
        "task"."updateBlockerTaskIds" => ["task", "blockers"],
        "Change which tasks a not-started task waits for",
        "task blockers <workspaceId> <taskId> [--add ID]... [--remove ID]... [--verbose]",
        args: [("workspaceId", Text), ("taskId", Text)],
        options: [
            ("add", "addTaskIds", Texts, "A task it must wait for, in any workspace (repeatable)"),
            ("remove", "removeTaskIds", Texts, "A task it no longer waits for (repeatable)"),
            ("verbose", "verbose", Flag, VERBOSE),
        ],
    ),
    action!(
        "task"."updateSchedule" => ["task", "schedule"],
        "Change a scheduled task's title, body or schedule",
        "task schedule <workspaceId> <taskId> [--title TEXT] [--body TEXT] [--cron-schedule CRON] [--verbose]",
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
        path: &["attachment", "get"],
        summary: "Download a task's attachment to a file (no base64, ever)",
        usage: "attachment get <attachmentId> --workspace <workspaceId> --task <taskId> [--out DIR|FILE]",
        options: &[
            Opt::value("workspace", "The task's workspace"),
            Opt::value("task", "The task the attachment is on"),
            Opt::value(
                "out",
                "Destination directory or file (default: OS temp dir)",
            )
            .short('o'),
        ],
        run: get_attachment,
    },
    tool_help!("task", "task"),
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
        "memory"."get" => ["memory", "load"],
        "Read one of a workspace's memories in full",
        "memory load <workspaceId> <name>",
        args: [("workspaceId", Text), ("name", Text)],
        options: [],
    ),
    tool_help!("memory", "memory"),
];

const SKILLS: &[Command] = &[
    action!(
        "skills"."search" => ["skill", "search"],
        "Find the account's skills as a workspace sees them",
        "skill search <workspaceId> [q] [--limit N] [--offset N]",
        args: [("workspaceId", Text)],
        optional: [("q", Text)],
        options: [
            ("limit", "limit", Whole, "At most this many (at most 100; default every match)"),
            ("offset", "offset", Whole, "Skip this many"),
        ],
    ),
    action!(
        "skills"."get" => ["skill", "load"],
        "Read one file of a skill; skill://<name> reads its SKILL.md",
        "skill load <workspaceId> <uri>",
        args: [("workspaceId", Text), ("uri", Text)],
        options: [],
    ),
    tool_help!("skill", "skills"),
];

const EVENTS: &[Command] = &[
    action!(
        "events"."list" => ["event", "list"],
        "List the account's events",
        "event list",
        args: [],
        options: [],
    ),
    action!(
        "events"."create" => ["event", "create"],
        "Define a named signal that workspaces publish and triggers react to",
        "event create <name> [--payload-guidelines TEXT]",
        args: [("name", Text)],
        options: [("payload-guidelines", "payloadGuidelines", Prose, "What a publisher should put in the payload (@file or -)")],
    ),
    action!(
        "events"."get" => ["event", "get"],
        "Get an event",
        "event get <eventId>",
        args: [("eventId", Text)],
        options: [],
    ),
    action!(
        "events"."update" => ["event", "update"],
        "Replace an event's payload guidelines; its name is fixed",
        "event update <eventId> <payloadGuidelines>",
        args: [("eventId", Text), ("payloadGuidelines", Prose)],
        options: [],
    ),
    action!(
        "events"."delete" => ["event", "delete"],
        "Delete an event; its triggers stop firing",
        "event delete <eventId>",
        args: [("eventId", Text)],
        options: [],
    ),
    action!(
        "events"."listTasks" => ["event", "list-tasks"],
        "List the tasks an event has spawned",
        "event list-tasks <eventId>",
        args: [("eventId", Text)],
        options: [],
    ),
    action!(
        "events"."listTriggers" => ["event", "list-triggers"],
        "List an event's triggers",
        "event list-triggers <eventId>",
        args: [("eventId", Text)],
        options: [],
    ),
    action!(
        "events"."createTrigger" => ["event", "create-trigger"],
        "When an event fires, create a task in a workspace, or an add-on's work in its target",
        "event create-trigger <eventId> --title TEXT [--workspace-id ID] [--body TEXT] [--assignee agent|human] [--cron-schedule CRON] [--allow-all-commands] [--emit-event-id ID] [--target-kind KIND --target-id ID]",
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
        "events"."getTrigger" => ["event", "get-trigger"],
        "Get an event trigger",
        "event get-trigger <triggerId>",
        args: [("triggerId", Text)],
        options: [],
    ),
    action!(
        "events"."updateTrigger" => ["event", "update-trigger"],
        "Rewrite an event trigger: send the fields to keep as well",
        "event update-trigger <triggerId> --title TEXT [--workspace-id ID] [--body TEXT] [--assignee agent|human] [--cron-schedule CRON] [--allow-all-commands] [--emit-event-id ID] [--target-kind KIND --target-id ID]",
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
        "events"."deleteTrigger" => ["event", "delete-trigger"],
        "Delete an event trigger",
        "event delete-trigger <triggerId>",
        args: [("triggerId", Text)],
        options: [],
    ),
    tool_help!("event", "events"),
];

const WORKFLOWS: &[Command] = &[
    action!(
        "workflows"."list" => ["workflow", "list"],
        "List the account's workflows",
        "workflow list",
        args: [],
        options: [],
    ),
    action!(
        "workflows"."create" => ["workflow", "create"],
        "Create a workflow: a graph of events and the workspaces they hand off to",
        "workflow create <name> [--description TEXT] [--start-event-id ID]",
        args: [("name", Text)],
        options: [
            ("description", "description", Prose, "What the workflow is for (@file or -)"),
            ("start-event-id", "startEventId", Text, "The event that starts it"),
        ],
    ),
    action!(
        "workflows"."get" => ["workflow", "get"],
        "Get a workflow, with its steps",
        "workflow get <workflowId>",
        args: [("workflowId", Text)],
        options: [],
    ),
    action!(
        "workflows"."getText" => ["workflow", "get-text"],
        "Get a workflow's graph as an indented document",
        "workflow get-text <workflowId>",
        args: [("workflowId", Text)],
        options: [],
    ),
    action!(
        "workflows"."update" => ["workflow", "update"],
        "Update a workflow: only the fields given change",
        "workflow update <workflowId> [--name NAME] [--description TEXT] [--start-event-id ID] [--layout JSON]",
        args: [("workflowId", Text)],
        options: [
            ("name", "name", Text, "A new name"),
            ("description", "description", Prose, "A new description (@file or -)"),
            ("start-event-id", "startEventId", Text, "A new start event"),
            ("layout", "layout", Prose, "Canvas positions, as the web app stores them"),
        ],
    ),
    action!(
        "workflows"."delete" => ["workflow", "delete"],
        "Delete a workflow",
        "workflow delete <workflowId>",
        args: [("workflowId", Text)],
        options: [],
    ),
    action!(
        "workflows"."replaceFromText" => ["workflow", "replace-from-text"],
        "Replace a workflow's whole graph with an indented document",
        "workflow replace-from-text <workflowId> <text>",
        args: [("workflowId", Text), ("text", Prose)],
        options: [],
    ),
    action!(
        "workflows"."listSteps" => ["workflow", "list-steps"],
        "List a workflow's steps",
        "workflow list-steps <workflowId>",
        args: [("workflowId", Text)],
        options: [],
    ),
    action!(
        "workflows"."createStep" => ["workflow", "create-step"],
        "Add a step: when an event fires, create a task in a workspace",
        "workflow create-step <workflowId> --event-id ID --workspace-id ID --title TEXT [--body TEXT] [--assignee agent|human] [--allow-all-commands] [--emit-event-id ID]",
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
        "workflows"."deleteStep" => ["workflow", "delete-step"],
        "Delete a workflow's step",
        "workflow delete-step <workflowId> <stepId>",
        args: [("workflowId", Text), ("stepId", Text)],
        options: [],
    ),
    action!(
        "workflows"."listTasks" => ["workflow", "list-tasks"],
        "List the tasks a workflow has spawned",
        "workflow list-tasks <workflowId>",
        args: [("workflowId", Text)],
        options: [],
    ),
    tool_help!("workflow", "workflows"),
];

const MACHINES: &[Command] = &[
    action!(
        "machines"."list" => ["machine", "list"],
        "List the machines running agentrqd, and the agents on them",
        "machine list",
        args: [],
        options: [],
    ),
    action!(
        "machines"."createEnrolmentCode" => ["machine", "create-enrolment-code"],
        "Mint a one-time code that enrols a new machine with agentrqd",
        "machine create-enrolment-code",
        args: [],
        options: [],
    ),
    action!(
        "machines"."launchAgent" => ["machine", "launch-agent"],
        "Start an agent for a workspace on one of the account's machines",
        "machine launch-agent <workspaceId> <machineId> <claude-code|acp-gateway> [--model M] [--effort E] [--autocompact W] [--agent A] [--acp-version V]",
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
        "machines"."stopAgent" => ["machine", "stop-agent"],
        "Stop a workspace's agent, ending whatever it is in the middle of",
        "machine stop-agent <workspaceId>",
        args: [("workspaceId", Text)],
        options: [],
    ),
    tool_help!("machine", "machines"),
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
    optional: &[Arg],
    fields: &[Field],
) -> Result<Outcome> {
    if let Some(extra) = ctx.args.positionals.get(args.len() + optional.len()) {
        return Err(Error::usage(format!("unexpected argument \"{extra}\"")));
    }
    let mut payload = more_payload(ctx)?;
    for (index, (key, kind)) in args.iter().enumerate() {
        let raw = ctx.required(index, key)?;
        payload.insert((*key).to_owned(), read(ctx, &raw, key, *kind)?);
    }
    for (index, (key, kind)) in optional.iter().enumerate() {
        if let Some(raw) = ctx.args.positionals.get(args.len() + index).cloned() {
            payload.insert((*key).to_owned(), read(ctx, &raw, key, *kind)?);
        }
    }
    let mut files = None;
    for (flag, key, kind) in fields {
        if *kind == Kind::Flag {
            if ctx.args.flag(flag) {
                payload.insert((*key).to_owned(), Value::Bool(true));
            }
        } else if *kind == Kind::Texts {
            let values = ctx.args.values(flag);
            if !values.is_empty() {
                payload.insert((*key).to_owned(), json!(values));
            }
        } else if matches!(kind, Kind::Files | Kind::ReplyFiles) {
            files = read_attachments(ctx.args.values(flag))?.map(|found| (*key, *kind, found));
        } else if let Some(raw) = ctx.value(flag).map(str::to_owned) {
            let name = format!("--{flag}");
            payload.insert((*key).to_owned(), read(ctx, &raw, &name, *kind)?);
        }
    }
    match files {
        None => ctx.action(tool, action, Value::Object(payload)),
        Some((key, Kind::ReplyFiles, found)) => reply(ctx, tool, action, &payload, key, found),
        Some((key, _, found)) => {
            attach_all(&mut payload, key, found, || ctx.client.attachment_limits())?;
            ctx.action(tool, action, Value::Object(payload))
        }
    }
}

/// A reply with files: in as many replies as they take, as agentrq-ws sends
/// them.
fn reply(
    ctx: &Ctx<'_>,
    tool: &str,
    action: &str,
    payload: &Map<String, Value>,
    key: &str,
    files: Vec<Attachment>,
) -> Result<Outcome> {
    let text = payload
        .get("text")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let reserved = json_len(payload);
    let limits = || ctx.client.attachment_limits();
    reply_in_groups(text, files, reserved, false, limits, |text, group| {
        let mut payload = payload.clone();
        payload.insert("text".to_owned(), Value::from(text));
        payload.insert(
            key.to_owned(),
            serde_json::to_value(group).unwrap_or_default(),
        );
        ctx.action(tool, action, Value::Object(payload))
    })
}

/// An option the command cannot do without.
fn required_option(ctx: &Ctx<'_>, flag: &str) -> Result<String> {
    ctx.value(flag)
        .map(str::to_owned)
        .ok_or_else(|| Error::usage(format!("missing required option --{flag}")))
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
        // A flag, a list or files never get here: `send` reads them itself.
        Kind::Text | Kind::Texts | Kind::Flag | Kind::Files | Kind::ReplyFiles => Value::from(raw),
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

/// `attachment get`: the file, written to disk.
fn get_attachment(ctx: &mut Ctx<'_>) -> Result<Outcome> {
    let attachment_id = ctx.required(0, "attachmentId")?;
    let workspace_id = required_option(ctx, "workspace")?;
    let task_id = required_option(ctx, "task")?;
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

    /// Every command, and the action of the server's it sends. The names
    /// follow agentrq-ws's: a singular noun, `task status` and `task body`
    /// for a task's updates, `reply` on its own, `attachment get`, `load` to
    /// read, and every other action in kebab-case.
    const NAMES: &[(&str, &str)] = &[
        ("workspace list", "workspace.list"),
        ("workspace create", "workspace.create"),
        ("workspace get", "workspace.get"),
        ("workspace update", "workspace.update"),
        ("workspace stats", "workspace.stats"),
        ("workspace fork", "workspace.fork"),
        ("workspace merge-fork", "workspace.mergeFork"),
        ("workspace help", "workspace.help"),
        ("task list", "task.list"),
        ("task list-all", "task.listAll"),
        ("task create", "task.create"),
        ("task get", "task.get"),
        ("task messages", "task.messages"),
        ("task changes", "task.changes"),
        ("reply", "task.reply"),
        ("task follow-up", "task.followUp"),
        ("task respond", "task.respond"),
        ("task status", "task.updateStatus"),
        ("task sort-order", "task.updateSortingOrder"),
        ("task assignee", "task.updateAssignee"),
        ("task allow-all", "task.updateAllowAll"),
        ("task body", "task.updateBody"),
        ("task blockers", "task.updateBlockerTaskIds"),
        ("task schedule", "task.updateSchedule"),
        ("task delete", "task.delete"),
        ("attachment get", "task.getAttachment"),
        ("task help", "task.help"),
        ("memory list", "memory.list"),
        ("memory load", "memory.get"),
        ("memory help", "memory.help"),
        ("skill search", "skills.search"),
        ("skill load", "skills.get"),
        ("skill help", "skills.help"),
        ("event list", "events.list"),
        ("event create", "events.create"),
        ("event get", "events.get"),
        ("event update", "events.update"),
        ("event delete", "events.delete"),
        ("event list-tasks", "events.listTasks"),
        ("event list-triggers", "events.listTriggers"),
        ("event create-trigger", "events.createTrigger"),
        ("event get-trigger", "events.getTrigger"),
        ("event update-trigger", "events.updateTrigger"),
        ("event delete-trigger", "events.deleteTrigger"),
        ("event help", "events.help"),
        ("workflow list", "workflows.list"),
        ("workflow create", "workflows.create"),
        ("workflow get", "workflows.get"),
        ("workflow get-text", "workflows.getText"),
        ("workflow update", "workflows.update"),
        ("workflow delete", "workflows.delete"),
        ("workflow replace-from-text", "workflows.replaceFromText"),
        ("workflow list-steps", "workflows.listSteps"),
        ("workflow create-step", "workflows.createStep"),
        ("workflow delete-step", "workflows.deleteStep"),
        ("workflow list-tasks", "workflows.listTasks"),
        ("workflow help", "workflows.help"),
        ("machine list", "machines.list"),
        (
            "machine create-enrolment-code",
            "machines.createEnrolmentCode",
        ),
        ("machine launch-agent", "machines.launchAgent"),
        ("machine stop-agent", "machines.stopAgent"),
        ("machine help", "machines.help"),
        ("pano save", "pano.save"),
        ("pano edit", "pano.edit"),
        ("pano read", "pano.read"),
        ("pano comment", "pano.comment"),
        ("pano attach", "pano.attach"),
        ("pano delete", "pano.delete"),
        ("pano help", "pano.help"),
    ];

    /// The commands that send no single action: `tools` lists, `call` sends
    /// whatever it is given.
    const NO_ACTION: &[&str] = &["tools help", "tools", "call"];

    /// A command line that runs `command`: its path, a value for each
    /// `<argument>` of its usage, and the options it cannot do without.
    fn argv(command: &Command, file: &str) -> Vec<String> {
        let mut argv: Vec<String> = command.path.iter().map(|word| (*word).to_owned()).collect();
        let positionals = command.usage.split_whitespace().skip(command.path.len());
        argv.extend(
            positionals
                .take_while(|word| word.starts_with('<'))
                .map(|_| "1".to_owned()),
        );
        let extra: &[&str] = match command.name().as_str() {
            "attachment get" => &["--workspace", "1", "--task", "1"],
            "pano save" => &["--title", "t", "--markdown", "m"],
            "pano edit" => &["--version", "1", "--append", "x"],
            "pano attach" => &["--file", file],
            _ => &[],
        };
        argv.extend(extra.iter().map(|word| (*word).to_owned()));
        argv
    }

    #[test]
    fn every_action_of_the_server_has_its_command() {
        // SUPERVISOR_ACTIONS in agentrq/agentrq, which a test there keeps
        // equal to the server's: each of them, and nothing else, is sent.
        let server: &[(&str, &[&str])] = &[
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
                    "updateBlockerTaskIds",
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
        let mut want: Vec<String> = server
            .iter()
            .flat_map(|(tool, actions)| {
                actions.iter().map(move |action| format!("{tool}.{action}"))
            })
            .collect();
        let mut sent: Vec<String> = NAMES
            .iter()
            .map(|(_, action)| (*action).to_owned())
            .collect();
        want.sort();
        sent.sort();
        assert_eq!(sent, want);
    }

    #[test]
    fn each_command_sends_its_action() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.txt");
        std::fs::write(&file, "a").unwrap();
        let file = file.display().to_string();
        let mut named = Vec::new();
        for command in all() {
            let name = command.name();
            assert!(command.usage.starts_with(&name), "{}", command.usage);
            for option in command.options {
                assert!(
                    option.name == "payload"
                        || command.usage.contains(&format!("--{}", option.name)),
                    "{name}: --{} is not in its usage",
                    option.name
                );
            }
            if NO_ACTION.contains(&name.as_str()) {
                continue;
            }
            let server = fake();
            let argv = argv(command, &file);
            let argv: Vec<&str> = argv.iter().map(String::as_str).collect();
            // What the answer is does not matter here, only what was sent.
            let _ = run(&server, &argv);
            let (tool, arguments) = server.calls().remove(0);
            let action = arguments["action"].as_str().unwrap_or_default();
            named.push((name, format!("{tool}.{action}")));
        }
        let expected: Vec<(String, String)> = NAMES
            .iter()
            .map(|(name, action)| ((*name).to_owned(), (*action).to_owned()))
            .collect();
        assert_eq!(named, expected);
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
        run(&server, &["task", "sort-order", "0ws", "0t", "2.5"]).unwrap();
        assert_eq!(only_call(&server).1["payload"]["sortOrder"], json!(2.5));

        for (given, sent) in [("yes", true), ("OFF", false), ("1", true), ("false", false)] {
            let server = fake();
            run(&server, &["task", "allow-all", "0ws", "0t", given]).unwrap();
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
            &["reply", "0ws", "0t", "-"],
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
            err(&["task", "sort-order", "0ws", "0t", "first"]),
            "sortOrder must be a number"
        );
        assert_eq!(
            err(&["task", "allow-all", "0ws", "0t", "maybe"]),
            "allowAll must be true or false"
        );
        assert!(
            err(&["workspace", "update", "0ws", "--notification-settings", "{"])
                .starts_with("--notification-settings is not valid JSON: ")
        );
        assert_eq!(
            err(&["event", "list", "--payload", "[1]"]),
            "--payload must be a JSON object"
        );
        assert!(
            err(&["event", "list", "--payload", "{"]).starts_with("--payload is not valid JSON: ")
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
            &[
                "attachment",
                "get",
                "a1",
                "--workspace",
                "0ws",
                "--task",
                "0t",
                "--out",
                ".",
            ],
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
            Kind::Texts,
            Kind::Files,
            Kind::ReplyFiles,
        ] {
            assert_eq!(option("x", kind, "").kind, Takes::Value, "{kind:?}");
            let many = matches!(kind, Kind::Texts | Kind::Files | Kind::ReplyFiles);
            assert_eq!(option("x", kind, "").multiple, many, "{kind:?}");
        }
    }

    #[test]
    fn a_repeatable_id_is_sent_as_a_list_and_only_when_given() {
        let server = fake();
        for line in [
            "task blockers 0ws 0t --add a --add b --remove c",
            "task blockers 0ws 0t --remove c",
            "task create 0ws T --blocker-task a --blocker-task b",
        ] {
            run(&server, &line.split(' ').collect::<Vec<_>>()).unwrap();
        }
        let sent: Vec<_> = server.calls().into_iter().map(|(_, args)| args).collect();
        assert_eq!(
            sent,
            [
                json!({"action": "updateBlockerTaskIds", "payload": {"workspaceId": "0ws", "taskId": "0t", "addTaskIds": ["a", "b"], "removeTaskIds": ["c"]}}),
                json!({"action": "updateBlockerTaskIds", "payload": {"workspaceId": "0ws", "taskId": "0t", "removeTaskIds": ["c"]}}),
                json!({"action": "create", "payload": {"workspaceId": "0ws", "title": "T", "blockerTaskIds": ["a", "b"]}}),
            ]
        );
    }

    #[test]
    fn an_optional_argument_is_sent_only_when_given() {
        let server = fake();
        run(
            &server,
            &["skill", "search", "0ws", "release", "--limit", "5"],
        )
        .unwrap();
        assert_eq!(
            only_call(&server).1["payload"],
            json!({"workspaceId": "0ws", "q": "release", "limit": 5})
        );
        let server = fake();
        run(&server, &["skill", "search", "0ws"]).unwrap();
        assert_eq!(
            only_call(&server).1["payload"],
            json!({"workspaceId": "0ws"})
        );
    }

    #[test]
    fn an_attachment_needs_its_workspace_and_task() {
        let server = fake();
        for (argv, missing) in [
            (
                &["attachment", "get", "a1", "--task", "0t"][..],
                "--workspace",
            ),
            (
                &["attachment", "get", "a1", "--workspace", "0ws"][..],
                "--task",
            ),
        ] {
            assert_eq!(
                run(&server, argv).unwrap_err().to_string(),
                format!("missing required option {missing}")
            );
        }
        assert_eq!(server.calls().len(), 0);
    }

    fn files(dir: &Path, names: &[(&str, usize)]) -> Vec<String> {
        names
            .iter()
            .map(|(name, size)| {
                let path = dir.join(name);
                std::fs::write(&path, vec![b'x'; *size]).unwrap();
                path.display().to_string()
            })
            .collect()
    }

    #[test]
    fn task_create_attaches_files_in_its_one_request() {
        let dir = tempfile::tempdir().unwrap();
        let png = dir.path().join("a.png");
        std::fs::write(&png, [1, 2, 3]).unwrap();
        let png = png.display().to_string();
        let server = fake();
        run(
            &server,
            &[
                "task",
                "create",
                "0ws",
                "Review",
                "--attach",
                &png,
                "--verbose",
            ],
        )
        .unwrap();
        assert_eq!(
            only_call(&server).1,
            json!({"action": "create", "payload": {"workspaceId": "0ws", "title": "Review", "verbose": true,
                   "attachments": [{"id": "upload-a.png", "filename": "a.png", "mimeType": "image/png", "data": "AQID"}]}})
        );

        let big = files(dir.path(), &[("a.bin", 2 << 20), ("b.bin", 2 << 20)]);
        let server = fake();
        let err = |argv: &[&str]| run(&server, argv).unwrap_err().to_string();
        assert_eq!(
            err(&[
                "task", "create", "0ws", "T", "--attach", &big[0], "--attach", &big[1]
            ]),
            "the attachments do not fit one request together: attach fewer here and send the rest with reply"
        );
        assert_eq!(
            err(&["task", "create", "0ws", "T", "--attach", "/no/file"]),
            "cannot attach /no/file: no such file"
        );
        assert_eq!(server.calls().len(), 0);
    }

    #[test]
    fn a_file_may_be_as_large_as_the_server_says() {
        let dir = tempfile::tempdir().unwrap();
        let big = files(dir.path(), &[("a.bin", 5 << 20)]);
        let mut server = fake();
        server.capabilities = json!({"experimental": {"agentrq/attachmentLimits": {"fileBytes": 6 << 20, "requestBytes": 9 << 20}}});
        run(
            &server,
            &["task", "create", "0ws", "T", "--attach", &big[0]],
        )
        .unwrap();
        run(&server, &["reply", "0ws", "0t", "Hi", "--attach", &big[0]]).unwrap();
        assert_eq!(
            server.methods(),
            [
                "server/discover",
                "tools/call",
                "server/discover",
                "tools/call"
            ]
        );
    }

    #[test]
    fn reply_attaches_files_a_reply_per_group_that_fits() {
        let dir = tempfile::tempdir().unwrap();
        let small = files(dir.path(), &[("run.log", 2)]);
        let server = fake();
        run(
            &server,
            &["reply", "0ws", "0t", "Logs", "--attach", &small[0]],
        )
        .unwrap();
        assert_eq!(
            only_call(&server).1,
            json!({"action": "reply", "payload": {"workspaceId": "0ws", "taskId": "0t", "text": "Logs",
                   "attachments": [{"id": "upload-run.log", "filename": "run.log", "mimeType": "text/plain", "data": "eHg="}]}})
        );

        let big = files(
            dir.path(),
            &[("a.bin", 2 << 20), ("b.bin", 2 << 20), ("c.bin", 2 << 20)],
        );
        let server = fake();
        server.reply_json(200, &json!({"jsonrpc": "2.0", "id": 4, "result": {"content": [{"type": "text", "text": "one"}]}}));
        server.reply_json(200, &json!({"jsonrpc": "2.0", "id": 5, "result": {"content": [{"type": "text", "text": "two"}]}}));
        let outcome = run(
            &server,
            &[
                "reply",
                "0ws",
                "0t",
                "Logs",
                "--attach",
                &big[0],
                "--attach",
                &big[1],
                "--attach",
                &big[2],
                "--verbose",
            ],
        )
        .unwrap();
        assert_eq!(outcome.text, "one\ntwo\nok");
        let sent: Vec<_> = server
            .calls()
            .into_iter()
            .map(|(_, call)| {
                let payload = &call["payload"];
                let names: Vec<_> = payload["attachments"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|a| a["filename"].clone())
                    .collect();
                json!([
                    payload["workspaceId"],
                    payload["taskId"],
                    payload["text"],
                    names,
                    payload["verbose"]
                ])
            })
            .collect();
        assert_eq!(
            sent,
            [
                json!(["0ws", "0t", "Logs", ["a.bin"], true]),
                json!(["0ws", "0t", "Attachments 2/3: b.bin", ["b.bin"], true]),
                json!(["0ws", "0t", "Attachments 3/3: c.bin", ["c.bin"], true]),
            ]
        );
    }

    #[test]
    fn a_tool_s_help_is_the_server_s() {
        let server = fake();
        run(&server, &["event", "help", "createTrigger"]).unwrap();
        assert_eq!(
            only_call(&server),
            (
                "events".into(),
                json!({"action": "help", "payload": {"topic": "createTrigger"}})
            )
        );
    }
}
