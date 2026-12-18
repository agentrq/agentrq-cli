// Copyright 2026 Contextual, Inc. https://agentrq.com
// This notice may not be modified or removed.

//! The built binary, end to end: real argv, real streams, real HTTP to an
//! account server on localhost that speaks just enough MCP.

#![allow(clippy::unwrap_used, reason = "a panic is the failure report")]

use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;

use serde_json::{Value, json};

const BIN: &str = env!("CARGO_BIN_EXE_agentrq-core");

/// An account server on a free port. Like the real one it keeps no session:
/// it names none, and answers a DELETE with 405. Every tool takes an action
/// and a payload, and a call answers with its own arguments as text.
struct Account {
    url: String,
    calls: Arc<Mutex<Vec<Value>>>,
    headers: Arc<Mutex<Vec<String>>>,
    /// Each request: its HTTP method, then its MCP method and revision as the
    /// headers name them.
    requests: Arc<Mutex<Vec<String>>>,
}

impl Account {
    fn start() -> Self {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let url = format!("http://{}/mcp", server.server_addr().to_ip().unwrap());
        let calls = Arc::new(Mutex::new(Vec::new()));
        let headers = Arc::new(Mutex::new(Vec::new()));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let (seen, auth, log) = (
            Arc::clone(&calls),
            Arc::clone(&headers),
            Arc::clone(&requests),
        );
        thread::spawn(move || {
            for mut request in server.incoming_requests() {
                let mut body = String::new();
                let _ = request.as_reader().read_to_string(&mut body);
                auth.lock().unwrap().extend(
                    request
                        .headers()
                        .iter()
                        .filter(|h| h.field.equiv("authorization"))
                        .map(|h| h.value.to_string()),
                );
                let header = |name: &str| {
                    request
                        .headers()
                        .iter()
                        .find(|h| h.field.to_string().eq_ignore_ascii_case(name))
                        .map(|h| h.value.to_string())
                        .unwrap_or_default()
                };
                log.lock().unwrap().push(format!(
                    "{} {} {}",
                    request.method(),
                    header("mcp-method"),
                    header("mcp-protocol-version")
                ));
                let message: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
                let id = message.get("id").cloned().unwrap_or(Value::Null);
                let answer = |result: Value| {
                    tiny_http::Response::from_string(
                        json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string(),
                    )
                    .with_header(
                        tiny_http::Header::from_bytes("content-type", "application/json").unwrap(),
                    )
                };
                let response = match (request.method(), message["method"].as_str()) {
                    (tiny_http::Method::Delete, _) => {
                        tiny_http::Response::from_string("").with_status_code(405)
                    }
                    (_, Some("initialize")) => answer(json!({"protocolVersion": "2025-06-18"})),
                    (_, Some("notifications/initialized")) => {
                        tiny_http::Response::from_string("").with_status_code(202)
                    }
                    (_, Some("tools/list")) => {
                        let tools = ["workspace", "task", "machines"].map(|name| {
                            json!({
                                "name": name,
                                "description": format!("The {name} tool."),
                                "inputSchema": {"type": "object", "properties": {"action": {}, "payload": {}}}
                            })
                        });
                        answer(json!({ "tools": tools }))
                    }
                    (_, Some("tools/call")) => {
                        let arguments = message["params"]["arguments"].clone();
                        seen.lock().unwrap().push(
                            json!({"name": message["params"]["name"], "arguments": arguments}),
                        );
                        answer(
                            json!({"content": [{"type": "text", "text": arguments.to_string()}]}),
                        )
                    }
                    _ => tiny_http::Response::from_string("not found").with_status_code(404),
                };
                let _ = request.respond(response);
            }
        });
        Self {
            url,
            calls,
            headers,
            requests,
        }
    }

    fn calls(&self) -> Vec<Value> {
        self.calls.lock().unwrap().clone()
    }
}

fn run(cwd: &Path, url: Option<&str>, args: &[&str]) -> Output {
    let mut command = Command::new(BIN);
    command
        .current_dir(cwd)
        .env_remove("AGENTRQ_CORE_URL")
        .env_remove("AGENTRQ_CORE_SERVER")
        .env("XDG_CACHE_HOME", cwd.join("cache"))
        .stdin(Stdio::null());
    if let Some(url) = url {
        command.env("AGENTRQ_CORE_URL", url);
    }
    command.args(args).output().unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[test]
fn prints_its_version_and_help() {
    let dir = tempfile::tempdir().unwrap();
    let version = run(dir.path(), None, &["--version"]);
    assert!(version.status.success());
    assert_eq!(
        text(&version.stdout),
        format!("{}\n", env!("CARGO_PKG_VERSION"))
    );
    let help = run(dir.path(), None, &[]);
    assert!(text(&help.stdout).starts_with("agentrq-core 0.0.0 — AgentRQ account client"));
    let usage = run(dir.path(), None, &["task", "follow-up", "--help"]);
    assert!(
        text(&usage.stdout)
            .contains("Usage: agentrq-core task follow-up <workspaceId> <taskId> <text>")
    );
}

#[test]
fn runs_commands_against_the_account_server_without_a_session() {
    let dir = tempfile::tempdir().unwrap();
    let account = Account::start();
    let url = Some(account.url.as_str());

    let out = run(
        dir.path(),
        url,
        &["workspace", "list", "--include-archived"],
    );
    assert_eq!(text(&out.stderr), "");
    assert_eq!(
        text(&out.stdout),
        "{\"action\":\"list\",\"payload\":{\"includeArchived\":true}}\n"
    );

    let out = run(
        dir.path(),
        url,
        &[
            "machine",
            "launch-agent",
            "0ws",
            "0m",
            "claude-code",
            "--model",
            "opus",
        ],
    );
    assert!(out.status.success(), "{}", text(&out.stderr));

    // Stateless: a command is one POST, with no handshake and nothing to
    // close.
    assert_eq!(
        *account.requests.lock().unwrap(),
        ["POST tools/call 2026-07-28", "POST tools/call 2026-07-28"]
    );
    assert_eq!(
        account.calls(),
        [
            json!({"name": "workspace", "arguments": {"action": "list", "payload": {"includeArchived": true}}}),
            json!({"name": "machines", "arguments": {"action": "launchAgent", "payload": {"workspaceId": "0ws", "machineId": "0m", "kind": "claude-code", "model": "opus"}}}),
        ]
    );
}

#[test]
fn takes_the_account_server_from_a_supervisor_s_folder() {
    let dir = tempfile::tempdir().unwrap();
    let account = Account::start();
    let config = json!({"mcpServers": {
        "agentrq-workspace": {"type": "http", "url": "http://127.0.0.1:9/mcp/workspace"},
        "agentrq": {"type": "http", "url": account.url, "headers": {"Authorization": "Bearer launch"}}
    }});
    std::fs::write(dir.path().join(".mcp.json"), config.to_string()).unwrap();
    let out = run(dir.path(), None, &["task", "list-all", "--awaiting-reply"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(
        account.calls()[0]["arguments"],
        json!({"action": "listAll", "payload": {"awaitingReply": true}})
    );
    assert!(
        account
            .headers
            .lock()
            .unwrap()
            .iter()
            .all(|value| value == "Bearer launch")
    );

    // A workspace's folder names only the workspace's server: not this one's.
    let workspace = tempfile::tempdir().unwrap();
    let only = json!({"mcpServers": {"agentrq-workspace": {"type": "http", "url": account.url}}});
    std::fs::write(workspace.path().join(".mcp.json"), only.to_string()).unwrap();
    let refused = run(workspace.path(), None, &["workspace", "list"]);
    assert_eq!(refused.status.code(), Some(1));
    assert_eq!(
        text(&refused.stderr),
        "agentrq-core: .mcp.json names no server for agentrq-core, only agentrq-workspace; \
         choose it with --server agentrq-workspace if you mean it\n"
    );
}

#[test]
fn a_build_without_a_release_key_never_updates() {
    let dir = tempfile::tempdir().unwrap();
    let out = run(dir.path(), None, &["update"]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(
        text(&out.stderr),
        "agentrq-core: cannot update: this build has no release key and cannot update itself\n"
    );
    assert!(!dir.path().join("cache").exists());
}
