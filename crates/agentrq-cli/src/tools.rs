// Copyright 2026 Contextual, Inc. https://agentrq.com
// This notice may not be modified or removed.

//! The server's tools themselves: what it offers, its own help, and a call
//! to any of them. Every client has these, so a tool added to a server today
//! is reachable before a client grows a command for it.

use serde_json::{Value, json};

use crate::args::Opt;
use crate::command::{Command, Ctx, Outcome, object, read_args};
use crate::error::Result;

/// `--args`: a tool's arguments as JSON.
pub const ARGS: Opt =
    Opt::value("args", "Tool arguments as JSON (@file or - for stdin)").short('a');

/// The `tools` and `call` commands.
pub const COMMANDS: &[Command] = &[
    Command {
        path: &["tools", "help"],
        summary: "The server's help: every tool, one tool's actions, or one action's payload with an example",
        usage: "tools help [tool|tool.action]",
        options: &[],
        run: |ctx| {
            ctx.client
                .call_tool("help", object(json!({ "action": ctx.positional(0) })))
                .map(Outcome::from)
        },
    },
    Command {
        path: &["tools"],
        summary: "List the tools this server offers",
        usage: "tools",
        options: &[],
        run: list_tools,
    },
    Command {
        path: &["call"],
        summary: "Call any of the server's tools directly, with JSON arguments",
        usage: "call <tool> [--args '{\"k\":\"v\"}'|@file|-]",
        options: &[ARGS],
        // An escape hatch, so a tool added to the server tomorrow is reachable
        // today without waiting for this client to grow a verb for it.
        run: |ctx| {
            let name = ctx.required(0, "tool")?;
            let args = read_args(ctx)?;
            ctx.client.call_tool(&name, args).map(Outcome::from)
        },
    },
];

fn list_tools(ctx: &mut Ctx<'_>) -> Result<Outcome> {
    let tools = ctx.client.list_tools()?;
    let text = tools
        .iter()
        .map(|tool| {
            let name = tool.get("name").and_then(Value::as_str).unwrap_or_default();
            let summary = tool
                .get("description")
                .and_then(Value::as_str)
                .and_then(|description| description.split('\n').next())
                .unwrap_or_default();
            format!("{name}\n  {summary}")
        })
        .collect::<Vec<_>>()
        .join("\n");
    Ok(Outcome {
        text,
        data: Some(Value::Array(tools)),
        ..Outcome::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::App;
    use crate::testing::{FakeServer, app, run as run_in};

    static TOOLS: App = app(|| super::COMMANDS.iter().collect());

    fn fake() -> FakeServer {
        FakeServer::with_action_tools(&["task", "memory", "workspace"])
    }

    fn run(server: &FakeServer, argv: &[&str]) -> Result<Outcome> {
        run_in(&TOOLS, server, argv)
    }

    #[test]
    fn tools_lists_and_explains_and_call_reaches_any_tool() {
        let server = fake();
        let listed = run(&server, &["tools"]).unwrap();
        assert!(
            listed
                .text
                .starts_with("task\n  The task tool.\nmemory\n  The memory tool."),
            "{}",
            listed.text
        );
        assert_eq!(listed.data.unwrap().as_array().map(Vec::len), Some(3));
        run(&server, &["tools", "help", "task.reply"]).unwrap();
        run(&server, &["tools", "help"]).unwrap();
        run(
            &server,
            &[
                "call",
                "workspace",
                "--args",
                r#"{"action": "get", "x": null}"#,
            ],
        )
        .unwrap();
        run(&server, &["call", "workspace", "--args", "  "]).unwrap();
        let calls = server.calls();
        assert_eq!(calls[0], ("help".into(), json!({"action": "task.reply"})));
        assert_eq!(calls[1], ("help".into(), json!({})));
        assert_eq!(calls[2], ("workspace".into(), json!({"action": "get"})));
        assert_eq!(calls[3], ("workspace".into(), json!({})));
        let err = |argv: &[&str]| run(&server, argv).unwrap_err().to_string();
        assert_eq!(err(&["call"]), "missing required argument <tool>");
        assert_eq!(
            err(&["call", "x", "--args", "[1]"]),
            "--args must be a JSON object"
        );
        assert!(err(&["call", "x", "--args", "{"]).starts_with("--args is not valid JSON: "));
        let bare = FakeServer {
            tools: json!([{"name": "x"}]),
            ..FakeServer::default()
        };
        assert_eq!(run(&bare, &["tools"]).unwrap().text, "x\n  ");
    }
}
