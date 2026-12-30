// Copyright 2026 Contextual, Inc. https://agentrq.com
// This notice may not be modified or removed.

//! Running commands without a network: a server in memory that speaks just
//! enough MCP, downloads answered from a list, and a small client of its own.
//!
//! Compiled for this crate's tests and, with the `testing` feature, for the
//! clients' tests; never into a release build.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::Path;

use serde_json::{Value, json};

use crate::App;
use crate::command::{Command, Ctx, Outcome, find};
use crate::error::{Error, Result};
use crate::http::{Method, Request, Response, Transport};
use crate::mcp::Client;

/// One request the fake saw.
#[derive(Debug, Clone)]
pub struct Seen {
    /// How it was sent.
    pub method: Method,
    /// Its headers, in order.
    pub headers: Vec<(String, String)>,
    /// Its JSON body; `null` when there was none.
    pub body: Value,
}

impl Seen {
    /// A header's value, its name in any case.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

/// Answers `initialize`, `server/discover` and `tools/list` itself, and every other request
/// from `replies` in order, or with `default_result`.
pub struct FakeServer {
    /// Every request, in order.
    pub seen: RefCell<Vec<Seen>>,
    /// The answers still to give, in order.
    pub replies: RefCell<VecDeque<std::result::Result<Response, String>>>,
    /// What `tools/list` answers.
    pub tools: Value,
    /// The capabilities it announces.
    pub capabilities: Value,
    /// The result once `replies` runs out.
    pub default_result: Value,
}

impl Default for FakeServer {
    fn default() -> Self {
        Self {
            seen: RefCell::new(Vec::new()),
            replies: RefCell::new(VecDeque::new()),
            tools: json!([]),
            capabilities: json!({}),
            default_result: json!({"content": [{"type": "text", "text": "ok"}]}),
        }
    }
}

impl FakeServer {
    /// A server whose tools are `names`, each taking a payload.
    pub fn with_action_tools(names: &[&str]) -> Self {
        let tools = names
            .iter()
            .map(|name| json!({"name": name, "description": format!("The {name} tool.\nMore."), "inputSchema": {"type": "object", "properties": {"action": {}, "payload": {}}}}))
            .collect();
        Self {
            tools: Value::Array(tools),
            ..Self::default()
        }
    }

    /// Answer the next request with `response`.
    pub fn reply(&self, response: std::result::Result<Response, String>) {
        self.replies.borrow_mut().push_back(response);
    }

    /// Answer the next request with a JSON body.
    pub fn reply_json(&self, status: u16, body: &Value) {
        self.reply(Ok(json_response(status, body)));
    }

    /// The `tools/call` requests, as (name, arguments).
    pub fn calls(&self) -> Vec<(String, Value)> {
        self.seen
            .borrow()
            .iter()
            .filter(|seen| seen.body["method"] == "tools/call")
            .map(|seen| {
                (
                    seen.body["params"]["name"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned(),
                    seen.body["params"]["arguments"].clone(),
                )
            })
            .collect()
    }

    /// The JSON-RPC method of every request, `DELETE` for a closed session.
    pub fn methods(&self) -> Vec<String> {
        self.seen
            .borrow()
            .iter()
            .map(|seen| match seen.method {
                Method::Delete => "DELETE".to_owned(),
                _ => seen.body["method"].as_str().unwrap_or("?").to_owned(),
            })
            .collect()
    }
}

/// A response carrying `body` as JSON.
pub fn json_response(status: u16, body: &Value) -> Response {
    Response {
        status,
        headers: vec![("content-type".into(), "application/json".into())],
        body: body.to_string().into_bytes(),
    }
}

impl Transport for FakeServer {
    fn send(&self, request: &Request<'_>) -> std::result::Result<Response, String> {
        let body: Value = request.body.map_or(Value::Null, |b| {
            serde_json::from_slice(b).unwrap_or(Value::Null)
        });
        self.seen.borrow_mut().push(Seen {
            method: request.method,
            headers: request.headers.to_vec(),
            body: body.clone(),
        });
        if request.method == Method::Delete {
            return Ok(Response {
                status: 200,
                ..Response::default()
            });
        }
        let id = body.get("id").cloned().unwrap_or(Value::Null);
        match body["method"].as_str() {
            Some("initialize") => {
                let mut response = json_response(
                    200,
                    &json!({"jsonrpc": "2.0", "id": id, "result": {"protocolVersion": "2025-06-18", "capabilities": self.capabilities}}),
                );
                response
                    .headers
                    .push(("mcp-session-id".into(), "sess-1".into()));
                return Ok(response);
            }
            Some("notifications/initialized") => {
                return Ok(Response {
                    status: 202,
                    ..Response::default()
                });
            }
            Some("server/discover") => {
                return Ok(json_response(
                    200,
                    &json!({"jsonrpc": "2.0", "id": id, "result": {"capabilities": self.capabilities}}),
                ));
            }
            Some("tools/list") => {
                return Ok(json_response(
                    200,
                    &json!({"jsonrpc": "2.0", "id": id, "result": {"tools": self.tools}}),
                ));
            }
            _ => {}
        }
        if let Some(reply) = self.replies.borrow_mut().pop_front() {
            return reply;
        }
        Ok(json_response(
            200,
            &json!({"jsonrpc": "2.0", "id": id, "result": self.default_result}),
        ))
    }
}

/// Downloads answered from a list: (url, status, body).
#[derive(Default)]
pub struct FakeDownloads {
    /// What each URL answers.
    pub files: Vec<(String, u16, Vec<u8>)>,
    /// Every URL asked for, in order.
    pub seen: RefCell<Vec<String>>,
}

impl Transport for FakeDownloads {
    fn send(&self, request: &Request<'_>) -> std::result::Result<Response, String> {
        self.seen.borrow_mut().push(request.url.to_owned());
        self.files
            .iter()
            .find(|(url, _, _)| url == request.url)
            .map(|(_, status, body)| Response {
                status: *status,
                headers: Vec::new(),
                body: body.clone(),
            })
            .ok_or_else(|| "connection refused".to_owned())
    }
}

/// Runs `argv`, one of `app`'s commands and its arguments, against `server`.
pub fn run_with(
    app: &App,
    server: &FakeServer,
    downloads: &FakeDownloads,
    cwd: &Path,
    stdin: &str,
    argv: &[&str],
) -> Result<Outcome> {
    let argv: Vec<String> = argv.iter().map(|s| (*s).to_owned()).collect();
    let commands = (app.commands)();
    let (command, rest) = find(&commands, &argv).expect("a command");
    let parsed = crate::args::parse(rest, &command.parsed_options()).map_err(Error::usage)?;
    let client = Client::new(
        "https://ws.test/mcp",
        Vec::new(),
        server,
        &drop,
        app.name,
        "0.0.0",
        app.protocol,
    );
    let mut input = stdin.as_bytes();
    let mut ctx = Ctx {
        client: &client,
        args: &parsed,
        stdin: &mut input,
        cwd,
        temp: cwd,
        downloads,
    };
    (command.run)(&mut ctx)
}

/// Runs `argv` against `server` with no stdin and no downloads.
pub fn run(app: &App, server: &FakeServer, argv: &[&str]) -> Result<Outcome> {
    run_with(
        app,
        server,
        &FakeDownloads::default(),
        Path::new("/"),
        "",
        argv,
    )
}

/// The one tools/call the server saw.
pub fn only_call(server: &FakeServer) -> (String, Value) {
    let calls = server.calls();
    assert_eq!(calls.len(), 1, "{calls:?}");
    calls.into_iter().next().unwrap_or_default()
}

/// A client for the tests, `test-cli`, of `commands`.
pub const fn app(commands: fn() -> Vec<&'static Command>) -> App {
    App {
        name: "test-cli",
        title: "a client for the tests",
        about: "Drives a server for the tests.",
        examples: &["test-cli workspace"],
        server: "test-server",
        other_server: "other-server",
        env: "TEST_CLI",
        protocol: crate::mcp::Protocol::Session,
        manifest_url: "https://m.test/latest.json",
        commands,
    }
}

/// A client of three commands, for this crate's own tests.
pub static APP: App = app(test_commands);

fn test_commands() -> Vec<&'static Command> {
    TEST_COMMANDS.iter().collect()
}

static TEST_COMMANDS: &[Command] = &[
    Command {
        path: &["workspace"],
        summary: "Show the workspace",
        usage: "workspace",
        options: &[],
        run: |ctx| ctx.action("workspace", "get", json!({})),
    },
    Command {
        path: &["memory", "load"],
        summary: "Read a memory",
        usage: "memory load [name]",
        options: &[],
        run: |ctx| {
            let name = ctx.positional(0).map(str::to_owned);
            let mut outcome = ctx.act("memory", "load", json!({ "name": name }), "loadMemory")?;
            outcome.note = Some("read".to_owned());
            Ok(outcome)
        },
    },
    Command {
        path: &["memory", "delete"],
        summary: "Delete a memory",
        usage: "memory delete <name>",
        options: &[],
        run: |ctx| {
            let name = ctx.required(0, "name")?;
            ctx.act("memory", "delete", json!({ "name": name }), "deleteMemory")
        },
    },
];
