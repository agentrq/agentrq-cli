// Copyright 2026 Contextual, Inc. https://agentrq.com
// This notice may not be modified or removed.

//! A minimal streamable-HTTP MCP client.
//!
//! Hand-rolled rather than an SDK: a handshake of three POSTs, or none, is
//! simpler to install and to audit than a dependency tree, and this client
//! must start fast, since an agent starts it for every command.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::time::Duration;

use serde_json::{Map, Value, json};

use crate::attachments::Limits;
use crate::error::{Error, Result};
use crate::http::{Method, Request, Transport};

/// The revision to negotiate. The workspace server is stateful, so it never
/// offers 2026-07-28; it advertises 2025-11-25 and 2025-06-18, and 2025-06-18
/// introduced the `MCP-Protocol-Version` header this client sends.
pub const PROTOCOL_VERSION: &str = "2025-06-18";

/// The stateless revision, which the account server serves: no handshake and
/// no session.
pub const STATELESS_PROTOCOL_VERSION: &str = "2026-07-28";

/// How a client talks to its server.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protocol {
    /// A session: `initialize`, the calls, then a DELETE. The workspace
    /// server's, which keeps one for its agent.
    Session,
    /// Revision 2026-07-28: every request stands alone, naming its revision,
    /// client and capabilities in `_meta` and its method and tool in headers.
    /// A command is one POST, and there is nothing to close. The account
    /// server's, which keeps no session.
    Stateless,
}

/// How many sessions a request or a handshake tries before "session not
/// found" fails it.
pub const MAX_SESSION_ATTEMPTS: u32 = 3;

/// How long a command waits out the server's rate limit, in all.
pub const MAX_RATE_LIMIT_WAIT: Duration = Duration::from_secs(60);

/// A tool's answer: its text, and the whole result for `--json`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ToolOutcome {
    /// The result's text blocks, joined by newlines.
    pub text: String,
    /// The raw `tools/call` result.
    pub result: Value,
}

/// A connection to one server.
pub struct Client<'a> {
    url: String,
    headers: Vec<(String, String)>,
    transport: &'a dyn Transport,
    sleep: &'a dyn Fn(Duration),
    name: &'a str,
    version: &'a str,
    protocol: Protocol,
    session: RefCell<Option<String>>,
    initialized: Cell<bool>,
    next_id: Cell<u64>,
    action_tools: RefCell<Option<HashSet<String>>>,
    limits: Cell<Limits>,
}

impl<'a> Client<'a> {
    /// A client for `url`, sending `headers` with every request, that calls
    /// itself `name` at `version` and speaks `protocol`.
    ///
    /// The workspace server takes a call from `agentrq-ws` as the task's own
    /// agent's, since an agent runs it to act for itself, so the name is the
    /// binary's and nothing else.
    pub fn new(
        url: &str,
        headers: Vec<(String, String)>,
        transport: &'a dyn Transport,
        sleep: &'a dyn Fn(Duration),
        name: &'a str,
        version: &'a str,
        protocol: Protocol,
    ) -> Self {
        Self {
            url: url.to_owned(),
            headers,
            transport,
            sleep,
            name,
            version,
            protocol,
            session: RefCell::new(None),
            initialized: Cell::new(false),
            next_id: Cell::new(1),
            action_tools: RefCell::new(None),
            limits: Cell::new(Limits::UNSAID),
        }
    }

    /// The headers of a request carrying `payload`: a stateless request names
    /// its revision, method and tool, which the server checks against the
    /// body.
    fn headers(&self, payload: Option<&Value>) -> Vec<(String, String)> {
        let mut headers = vec![
            ("content-type".to_owned(), "application/json".to_owned()),
            (
                "accept".to_owned(),
                "application/json, text/event-stream".to_owned(),
            ),
        ];
        headers.extend(self.headers.iter().cloned());
        if let Some(session) = self.session.borrow().as_ref() {
            headers.push(("mcp-session-id".to_owned(), session.clone()));
        }
        if self.initialized.get() {
            headers.push((
                "mcp-protocol-version".to_owned(),
                PROTOCOL_VERSION.to_owned(),
            ));
        }
        if let (Protocol::Stateless, Some(payload)) = (self.protocol, payload) {
            headers.push((
                "mcp-protocol-version".to_owned(),
                STATELESS_PROTOCOL_VERSION.to_owned(),
            ));
            let method = payload["method"].as_str().unwrap_or_default();
            headers.push(("mcp-method".to_owned(), method.to_owned()));
            if method == "tools/call" {
                let name = payload["params"]["name"].as_str().unwrap_or_default();
                headers.push(("mcp-name".to_owned(), name.to_owned()));
            }
        }
        headers
    }

    /// POST one JSON-RPC message, waiting out a 429 for up to a minute in all.
    fn post(&self, payload: &Value) -> Result<Option<Value>> {
        let body = payload.to_string();
        let mut waited = Duration::ZERO;
        let response = loop {
            let headers = self.headers(Some(payload));
            let response = self
                .transport
                .send(&Request {
                    method: Method::Post,
                    url: &self.url,
                    headers: &headers,
                    body: Some(body.as_bytes()),
                })
                .map_err(|err| {
                    Error::server(
                        &format!("cannot reach the server at {}: {err}", self.url),
                        None,
                    )
                })?;
            // The rate limit counts every request the person makes and
            // refuses before the call runs, so sending it again is safe.
            if response.status != 429 {
                break response;
            }
            let wait = retry_after(response.header("retry-after"));
            if waited + wait > MAX_RATE_LIMIT_WAIT {
                break response;
            }
            waited += wait;
            (self.sleep)(wait);
        };

        let text = String::from_utf8_lossy(&response.body);
        if !response.is_success() {
            // Always name the status: a swallowed request otherwise looks
            // exactly like a successful one from here.
            let body = text.trim();
            let detail = if body.is_empty() {
                String::new()
            } else {
                format!(": {}", truncate(body, 300))
            };
            return Err(Error::server(
                &format!("server returned HTTP {}{detail}", response.status),
                Some(response.status),
            ));
        }
        if let Some(session) = response
            .header("mcp-session-id")
            .filter(|s| !s.is_empty() && self.protocol == Protocol::Session)
        {
            *self.session.borrow_mut() = Some(session.to_owned());
        }
        parse_response_body(&text, response.header("content-type").unwrap_or(""))
    }

    fn request(&self, method: &str, params: &Value) -> Result<Value> {
        let params = self.with_meta(params);
        let params = &params;
        let mut attempt = 1;
        let message = loop {
            let id = self.next_id.get();
            self.next_id.set(id + 1);
            match self
                .post(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))
            {
                Ok(message) => break message,
                // A session the server no longer holds is 404 before the call
                // runs, so any request of a command can meet it and resend.
                Err(err)
                    if method != "initialize"
                        && attempt < MAX_SESSION_ATTEMPTS
                        && err.is_lost_session() =>
                {
                    attempt += 1;
                    *self.session.borrow_mut() = None;
                    self.initialized.set(false);
                    self.connect()?;
                }
                Err(err) => return Err(err),
            }
        };
        let Some(message) = message else {
            return Err(Error::server(
                &format!("the server sent no response to {method}"),
                None,
            ));
        };
        if let Some(error) = message.get("error").filter(|error| !error.is_null()) {
            let code = error
                .get("code")
                .map(|code| format!(" ({code})"))
                .unwrap_or_default();
            let text = error
                .get("message")
                .and_then(Value::as_str)
                .filter(|text| !text.is_empty())
                .unwrap_or("unknown error");
            return Err(Error::server(
                &format!("{method} failed{code}: {text}"),
                None,
            ));
        }
        Ok(message.get("result").cloned().unwrap_or(Value::Null))
    }

    /// `params`, with what a stateless request says of itself in `_meta`.
    fn with_meta(&self, params: &Value) -> Value {
        let mut params = params.clone();
        if let (Protocol::Stateless, Value::Object(map)) = (self.protocol, &mut params) {
            map.insert(
                "_meta".to_owned(),
                json!({
                    "io.modelcontextprotocol/protocolVersion": STATELESS_PROTOCOL_VERSION,
                    "io.modelcontextprotocol/clientInfo": {"name": self.name, "version": self.version},
                    "io.modelcontextprotocol/clientCapabilities": {},
                }),
            );
        }
        params
    }

    /// End the session rather than let the server hold it until it decides
    /// the client is gone. Failing here is never interesting: the command
    /// already did its work.
    pub fn close(&self) {
        if self.session.borrow().is_none() {
            return;
        }
        let headers = self.headers(None);
        *self.session.borrow_mut() = None;
        self.initialized.set(false);
        // The session expires on its own if this does not arrive.
        let _ = self.transport.send(&Request {
            method: Method::Delete,
            url: &self.url,
            headers: &headers,
            body: None,
        });
    }

    fn connect(&self) -> Result<()> {
        if self.initialized.get() || self.protocol == Protocol::Stateless {
            return Ok(());
        }
        let mut attempt = 1;
        loop {
            *self.session.borrow_mut() = None;
            let answer = self.request(
                "initialize",
                &json!({
                    "protocolVersion": PROTOCOL_VERSION,
                    "capabilities": {},
                    "clientInfo": {"name": self.name, "version": self.version},
                }),
            )?;
            self.limits.set(announced_limits(&answer));
            self.initialized.set(true);
            match self.post(
                &json!({"jsonrpc": "2.0", "method": "notifications/initialized", "params": {}}),
            ) {
                Ok(_) => return Ok(()),
                // The session can be dropped between the two steps.
                Err(err) if attempt < MAX_SESSION_ATTEMPTS && err.is_lost_session() => {
                    self.initialized.set(false);
                    attempt += 1;
                }
                Err(err) => {
                    self.initialized.set(false);
                    return Err(err);
                }
            }
        }
    }

    /// What the server takes of files, as its handshake says, or its answer to
    /// `server/discover` where there is none.
    pub fn attachment_limits(&self) -> Result<Limits> {
        match self.protocol {
            Protocol::Session => {
                self.connect()?;
                Ok(self.limits.get())
            }
            Protocol::Stateless => self
                .request("server/discover", &json!({}))
                .map(|answer| announced_limits(&answer)),
        }
    }

    /// The tools the server offers.
    pub fn list_tools(&self) -> Result<Vec<Value>> {
        self.connect()?;
        let result = self.request("tools/list", &json!({}))?;
        Ok(result
            .get("tools")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default())
    }

    /// Call one action of an action tool (`task`, `pano`), which takes the
    /// action and its payload. A server from before those tools gets the call
    /// it knew instead: `legacy` is that tool and its arguments.
    pub fn call_action(
        &self,
        tool: &str,
        action: &str,
        payload: Map<String, Value>,
        legacy: Option<(&str, Map<String, Value>)>,
    ) -> Result<ToolOutcome> {
        match legacy {
            Some((name, args)) if !self.takes_payload(tool)? => self.call_tool(name, args),
            _ => {
                let mut args = Map::new();
                args.insert("action".to_owned(), Value::from(action));
                args.insert("payload".to_owned(), Value::Object(prune(payload)));
                self.call_tool(tool, args)
            }
        }
    }

    /// Whether the server's `tool` takes a payload: asked once per client.
    fn takes_payload(&self, tool: &str) -> Result<bool> {
        if self.action_tools.borrow().is_none() {
            let tools = self.list_tools()?;
            let names = tools
                .iter()
                .filter(|tool| tool.pointer("/inputSchema/properties/payload").is_some())
                .filter_map(|tool| tool.get("name").and_then(Value::as_str).map(str::to_owned))
                .collect();
            *self.action_tools.borrow_mut() = Some(names);
        }
        Ok(self
            .action_tools
            .borrow()
            .as_ref()
            .is_some_and(|names| names.contains(tool)))
    }

    /// Call a tool and return its text.
    ///
    /// A result with `isError` is a refusal by the workspace (a bad status, a
    /// memory name of the wrong shape), not a transport failure: it still
    /// fails the command, in the server's own words.
    pub fn call_tool(&self, name: &str, args: Map<String, Value>) -> Result<ToolOutcome> {
        self.connect()?;
        let result = self.request(
            "tools/call",
            &json!({"name": name, "arguments": prune(args)}),
        )?;
        let text = content_to_text(&result);
        if result
            .get("isError")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            let message = if text.is_empty() {
                format!("{name} failed")
            } else {
                text
            };
            return Err(Error::server(&message, None));
        }
        Ok(ToolOutcome { text, result })
    }
}

/// The limits among the capabilities `answer` announces.
fn announced_limits(answer: &Value) -> Limits {
    let said = |name: &str| {
        answer
            .pointer("/capabilities/experimental/agentrq~1attachmentLimits")?
            .get(name)?
            .as_u64()
            .and_then(|bytes| usize::try_from(bytes).ok())
    };
    Limits {
        file: said("fileBytes").unwrap_or(Limits::UNSAID.file),
        request: said("requestBytes").unwrap_or(Limits::UNSAID.request),
    }
}

/// Drop the keys left unset (`null`), so optional arguments stay absent.
pub fn prune(map: Map<String, Value>) -> Map<String, Value> {
    map.into_iter()
        .filter(|(_, value)| !value.is_null())
        .collect()
}

/// The wait a 429's `Retry-After` asks for: whole seconds, one when missing
/// or unreadable.
pub fn retry_after(value: Option<&str>) -> Duration {
    value
        .and_then(|v| v.trim().parse::<f64>().ok())
        .filter(|seconds| seconds.is_finite() && *seconds > 0.0)
        .map_or(Duration::from_secs(1), |seconds| {
            Duration::from_secs_f64(seconds.ceil())
        })
}

fn truncate(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_owned(),
    }
}

/// Pull the JSON-RPC message out of a response body.
///
/// Streamable HTTP may answer a POST with a bare JSON object or an SSE stream
/// carrying it in a `data:` frame, and the workspace server uses the SSE form.
/// The last frame with a `result` or `error` is the answer; earlier ones may
/// be progress notifications.
pub fn parse_response_body(body: &str, content_type: &str) -> Result<Option<Value>> {
    let text = body.trim();
    if text.is_empty() {
        return Ok(None);
    }
    if content_type.contains("text/event-stream")
        || text.starts_with("event:")
        || text.starts_with("data:")
    {
        let frames: Vec<Value> = text
            .lines()
            .filter_map(|line| line.strip_prefix("data:"))
            .map(str::trim)
            .filter(|chunk| !chunk.is_empty() && *chunk != "[DONE]")
            .filter_map(|chunk| serde_json::from_str(chunk).ok())
            .collect();
        let answer = frames
            .iter()
            .rev()
            .find(|frame| frame.get("result").is_some() || frame.get("error").is_some())
            .or_else(|| frames.last());
        return Ok(answer.cloned());
    }
    serde_json::from_str(text).map(Some).map_err(|_| {
        Error::server(
            &format!("server sent a non-JSON response: {}", truncate(text, 200)),
            None,
        )
    })
}

/// Flatten a tool result's content blocks into text.
pub fn content_to_text(result: &Value) -> String {
    let Some(blocks) = result.get("content").and_then(Value::as_array) else {
        return String::new();
    };
    blocks
        .iter()
        .filter_map(|block| {
            block.get("text").and_then(Value::as_str).or_else(|| {
                match block.get("type").and_then(Value::as_str) {
                    Some("resource") => block.pointer("/resource/text").and_then(Value::as_str),
                    _ => None,
                }
            })
        })
        .filter(|text| !text.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::Response;
    use crate::testing::{FakeServer, json_response};

    fn client(server: &FakeServer) -> Client<'_> {
        Client::new(
            "https://ws.test/mcp/workspace?token=secret",
            vec![("Authorization".into(), "Bearer t".into())],
            server,
            &drop,
            "agentrq-ws",
            "1.2.3",
            Protocol::Session,
        )
    }

    fn sse(body: &str) -> Response {
        Response {
            status: 200,
            headers: vec![("content-type".into(), "text/event-stream".into())],
            body: body.as_bytes().to_vec(),
        }
    }

    #[test]
    fn reads_what_the_server_takes_of_files_however_it_is_spoken_to() {
        let said = json!({"experimental": {"agentrq/attachmentLimits": {"fileBytes": 7, "requestBytes": 9}}});
        for (capabilities, want) in [
            (
                said,
                Limits {
                    file: 7,
                    request: 9,
                },
            ),
            (json!({}), Limits::UNSAID),
            (
                json!({"experimental": {"agentrq/attachmentLimits": {"fileBytes": "many"}}}),
                Limits::UNSAID,
            ),
        ] {
            let server = FakeServer {
                capabilities,
                ..FakeServer::default()
            };
            let mut client = client(&server);
            assert_eq!(client.attachment_limits().unwrap(), want);
            client.protocol = Protocol::Stateless;
            assert_eq!(client.attachment_limits().unwrap(), want);
        }
    }

    #[test]
    fn a_stateless_client_sends_each_request_alone() {
        let server = FakeServer::with_action_tools(&["task"]);
        let client = Client::new(
            "https://core.test/mcp",
            vec![("Authorization".into(), "Bearer t".into())],
            &server,
            &drop,
            "agentrq-core",
            "1.2.3",
            Protocol::Stateless,
        );
        // A session id it is handed anyway is not one to send back.
        let mut answer = json_response(
            200,
            &json!({"jsonrpc": "2.0", "id": 1, "result": {"content": [{"type": "text", "text": "ok"}]}}),
        );
        answer
            .headers
            .push(("mcp-session-id".into(), "sess-9".into()));
        server.reply(Ok(answer));
        let mut payload = Map::new();
        payload.insert("taskId".into(), json!("t1"));
        let outcome = client.call_action("task", "get", payload, None).unwrap();
        assert_eq!(outcome.text, "ok");
        assert_eq!(client.list_tools().unwrap().len(), 1);
        client.close();

        // No handshake before, and nothing to close after.
        assert_eq!(server.methods(), ["tools/call", "tools/list"]);
        let seen = server.seen.borrow();
        assert_eq!(seen.len(), 2);
        let meta = json!({
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientInfo": {"name": "agentrq-core", "version": "1.2.3"},
            "io.modelcontextprotocol/clientCapabilities": {},
        });
        assert_eq!(
            seen[0].body["params"],
            json!({"name": "task", "arguments": {"action": "get", "payload": {"taskId": "t1"}}, "_meta": meta})
        );
        assert_eq!(seen[1].body["params"], json!({"_meta": meta}));
        for (request, method, name) in [
            (&seen[0], "tools/call", Some("task")),
            (&seen[1], "tools/list", None),
        ] {
            assert_eq!(request.header("mcp-protocol-version"), Some("2026-07-28"));
            assert_eq!(request.header("mcp-method"), Some(method));
            assert_eq!(request.header("mcp-name"), name);
            assert_eq!(request.header("mcp-session-id"), None);
            assert_eq!(request.header("authorization"), Some("Bearer t"));
        }
    }

    #[test]
    fn handshakes_once_then_calls_with_the_session_and_protocol_headers() {
        let server = FakeServer::default();
        let client = client(&server);
        let outcome = client.call_tool("help", Map::new()).unwrap();
        assert_eq!(outcome.text, "ok");
        client.call_tool("help", Map::new()).unwrap();
        assert_eq!(
            server.methods(),
            [
                "initialize",
                "notifications/initialized",
                "tools/call",
                "tools/call"
            ]
        );
        let seen = server.seen.borrow();
        assert_eq!(seen[0].header("mcp-session-id"), None);
        assert_eq!(
            seen[0].body["params"]["clientInfo"],
            json!({"name": "agentrq-ws", "version": "1.2.3"})
        );
        assert_eq!(seen[2].header("mcp-session-id"), Some("sess-1"));
        assert_eq!(
            seen[2].header("mcp-protocol-version"),
            Some(PROTOCOL_VERSION)
        );
        assert_eq!(seen[2].header("authorization"), Some("Bearer t"));
        assert_eq!(
            seen[2].header("accept"),
            Some("application/json, text/event-stream")
        );
    }

    #[test]
    fn close_ends_the_session_once_and_only_when_there_is_one() {
        let server = FakeServer::default();
        let client = client(&server);
        client.close();
        assert_eq!(server.methods(), [] as [String; 0]);
        client.call_tool("help", Map::new()).unwrap();
        client.close();
        client.close();
        assert_eq!(server.methods().last().map(String::as_str), Some("DELETE"));
        assert_eq!(
            server.methods().iter().filter(|m| *m == "DELETE").count(),
            1
        );
    }

    #[test]
    fn a_tool_refusal_fails_in_the_servers_words() {
        let server = FakeServer::default();
        server.reply_json(200, &json!({"jsonrpc": "2.0", "id": 3, "result": {"isError": true, "content": [{"type": "text", "text": "bad status"}]}}));
        server.reply_json(
            200,
            &json!({"jsonrpc": "2.0", "id": 4, "result": {"isError": true}}),
        );
        let client = client(&server);
        assert_eq!(
            client
                .call_tool("task", Map::new())
                .unwrap_err()
                .to_string(),
            "bad status"
        );
        assert_eq!(
            client
                .call_tool("task", Map::new())
                .unwrap_err()
                .to_string(),
            "task failed"
        );
    }

    #[test]
    fn json_rpc_errors_and_empty_answers_are_reported() {
        let server = FakeServer::default();
        server.reply_json(200, &json!({"jsonrpc": "2.0", "id": 3, "error": {"code": -32602, "message": "no such tool"}}));
        server.reply_json(200, &json!({"jsonrpc": "2.0", "id": 4, "error": {}}));
        server.reply(Ok(Response {
            status: 200,
            ..Response::default()
        }));
        let client = client(&server);
        assert_eq!(
            client.call_tool("x", Map::new()).unwrap_err().to_string(),
            "tools/call failed (-32602): no such tool"
        );
        assert_eq!(
            client.call_tool("x", Map::new()).unwrap_err().to_string(),
            "tools/call failed: unknown error"
        );
        assert_eq!(
            client.call_tool("x", Map::new()).unwrap_err().to_string(),
            "the server sent no response to tools/call"
        );
    }

    #[test]
    fn http_failures_name_the_status_and_hide_the_token() {
        let server = FakeServer::default();
        server.reply(Ok(Response {
            status: 500,
            body: b"  boom ?token=abc  ".to_vec(),
            ..Response::default()
        }));
        server.reply(Ok(Response {
            status: 503,
            ..Response::default()
        }));
        server.reply(Err("connection refused".into()));
        let client = client(&server);
        assert_eq!(
            client.call_tool("x", Map::new()).unwrap_err(),
            Error::Server {
                message: "server returned HTTP 500: boom ?token=REDACTED".into(),
                status: Some(500)
            }
        );
        assert_eq!(
            client.call_tool("x", Map::new()).unwrap_err().to_string(),
            "server returned HTTP 503"
        );
        assert_eq!(
            client.call_tool("x", Map::new()).unwrap_err().to_string(),
            // As agentrq-ws does, the value runs to whitespace, so the colon goes.
            "cannot reach the server at https://ws.test/mcp/workspace?token=REDACTED connection refused"
        );
    }

    #[test]
    fn a_lost_session_reconnects_and_resends_up_to_three_times() {
        let lost = || {
            Ok(Response {
                status: 404,
                body: b"session not found".to_vec(),
                ..Response::default()
            })
        };
        let server = FakeServer::default();
        server.reply(lost());
        assert_eq!(
            client(&server).call_tool("x", Map::new()).unwrap().text,
            "ok"
        );
        assert_eq!(
            server.methods(),
            [
                "initialize",
                "notifications/initialized",
                "tools/call",
                "initialize",
                "notifications/initialized",
                "tools/call"
            ]
        );

        let server = FakeServer::default();
        for _ in 0..3 {
            server.reply(lost());
        }
        assert!(
            client(&server)
                .call_tool("x", Map::new())
                .unwrap_err()
                .is_lost_session()
        );
    }

    #[test]
    fn a_session_lost_during_the_handshake_starts_it_again() {
        struct Flaky {
            inner: FakeServer,
            drops: Cell<u32>,
        }
        impl Transport for Flaky {
            fn send(&self, request: &Request<'_>) -> std::result::Result<Response, String> {
                let is_notification = request.body.is_some_and(|b| {
                    String::from_utf8_lossy(b).contains("notifications/initialized")
                });
                if is_notification && self.drops.get() > 0 {
                    self.drops.set(self.drops.get() - 1);
                    return Ok(Response {
                        status: 404,
                        body: b"session not found".to_vec(),
                        ..Response::default()
                    });
                }
                self.inner.send(request)
            }
        }
        struct Broken<'a>(&'a FakeServer);
        impl Transport for Broken<'_> {
            fn send(&self, request: &Request<'_>) -> std::result::Result<Response, String> {
                if request.body.is_some_and(|b| {
                    String::from_utf8_lossy(b).contains("notifications/initialized")
                }) {
                    return Ok(Response {
                        status: 500,
                        ..Response::default()
                    });
                }
                self.0.send(request)
            }
        }
        let flaky = Flaky {
            inner: FakeServer::default(),
            drops: Cell::new(1),
        };
        let client = Client::new(
            "https://x",
            Vec::new(),
            &flaky,
            &drop,
            "test-cli",
            "1",
            Protocol::Session,
        );
        assert_eq!(client.call_tool("x", Map::new()).unwrap().text, "ok");

        let gone = Flaky {
            inner: FakeServer::default(),
            drops: Cell::new(3),
        };
        let client = Client::new(
            "https://x",
            Vec::new(),
            &gone,
            &drop,
            "test-cli",
            "1",
            Protocol::Session,
        );
        assert!(
            client
                .call_tool("x", Map::new())
                .unwrap_err()
                .is_lost_session()
        );

        let server = FakeServer::default();
        let broken = Broken(&server);
        let client = Client::new(
            "https://x",
            Vec::new(),
            &broken,
            &drop,
            "test-cli",
            "1",
            Protocol::Session,
        );
        assert_eq!(
            client.call_tool("x", Map::new()).unwrap_err().to_string(),
            "server returned HTTP 500"
        );
    }

    #[test]
    fn a_rate_limit_is_waited_out_within_a_minute() {
        let waits = RefCell::new(Vec::new());
        let sleep = |d: Duration| waits.borrow_mut().push(d.as_secs());
        let limited = |after: &str| {
            Ok(Response {
                status: 429,
                headers: vec![("retry-after".into(), after.into())],
                ..Response::default()
            })
        };
        let server = FakeServer::default();
        server.reply(limited("2"));
        server.reply(limited("x"));
        let client = Client::new(
            "https://x",
            Vec::new(),
            &server,
            &sleep,
            "test-cli",
            "1",
            Protocol::Session,
        );
        assert_eq!(client.call_tool("x", Map::new()).unwrap().text, "ok");
        assert_eq!(*waits.borrow(), [2, 1]);

        let server = FakeServer::default();
        server.reply(limited("59"));
        server.reply(limited("5"));
        let client = Client::new(
            "https://x",
            Vec::new(),
            &server,
            &sleep,
            "test-cli",
            "1",
            Protocol::Session,
        );
        assert_eq!(
            client.call_tool("x", Map::new()).unwrap_err().to_string(),
            "server returned HTTP 429"
        );
    }

    #[test]
    fn call_action_sends_action_and_pruned_payload_or_the_legacy_call() {
        let server = FakeServer::with_action_tools(&["task"]);
        let client = client(&server);
        let mut payload = Map::new();
        payload.insert("taskId".into(), json!("t1"));
        payload.insert("cursor".into(), Value::Null);
        client
            .call_action(
                "task",
                "get",
                payload.clone(),
                Some(("getTask", payload.clone())),
            )
            .unwrap();
        client
            .call_action(
                "pano",
                "read",
                payload.clone(),
                Some(("pano", payload.clone())),
            )
            .unwrap();
        client.call_action("issue", "get", payload, None).unwrap();
        assert_eq!(
            server.calls(),
            [
                (
                    "task".to_owned(),
                    json!({"action": "get", "payload": {"taskId": "t1"}})
                ),
                ("pano".to_owned(), json!({"taskId": "t1"})),
                (
                    "issue".to_owned(),
                    json!({"action": "get", "payload": {"taskId": "t1"}})
                ),
            ]
        );
        // tools/list is asked once per client.
        assert_eq!(
            server
                .methods()
                .iter()
                .filter(|m| *m == "tools/list")
                .count(),
            1
        );
    }

    #[test]
    fn list_tools_reads_the_tools_or_nothing() {
        let server = FakeServer::with_action_tools(&["task", "pano"]);
        assert_eq!(client(&server).list_tools().unwrap().len(), 2);
        let empty = FakeServer {
            tools: Value::Null,
            ..FakeServer::default()
        };
        assert_eq!(client(&empty).list_tools().unwrap(), [] as [Value; 0]);
    }

    #[test]
    fn parses_sse_and_json_bodies() {
        let frames = "event: message\ndata: {\"jsonrpc\":\"2.0\",\"method\":\"notifications/progress\"}\n\ndata: not json\ndata:\ndata: [DONE]\ndata: {\"id\":1,\"result\":{\"ok\":true}}\n";
        assert_eq!(
            parse_response_body(frames, "").unwrap(),
            Some(json!({"id": 1, "result": {"ok": true}}))
        );
        let progress_only = "data: {\"method\":\"p\"}";
        assert_eq!(
            parse_response_body(progress_only, "text/event-stream").unwrap(),
            Some(json!({"method": "p"}))
        );
        assert_eq!(
            parse_response_body(": keepalive", "text/event-stream").unwrap(),
            None
        );
        assert_eq!(parse_response_body("  ", "application/json").unwrap(), None);
        assert_eq!(
            parse_response_body("{\"a\":1}", "application/json").unwrap(),
            Some(json!({"a": 1}))
        );
        let long = "x".repeat(250);
        let err = parse_response_body(&long, "text/html")
            .unwrap_err()
            .to_string();
        assert_eq!(
            err,
            format!("server sent a non-JSON response: {}…", "x".repeat(200))
        );
    }

    #[test]
    fn an_sse_answer_from_the_server_is_read() {
        let server = FakeServer::default();
        server.reply(Ok(sse("data: {\"jsonrpc\":\"2.0\",\"id\":3,\"result\":{\"content\":[{\"type\":\"text\",\"text\":\"framed\"}]}}\n\n")));
        assert_eq!(
            client(&server).call_tool("x", Map::new()).unwrap().text,
            "framed"
        );
        let _ = json_response(200, &json!({}));
    }

    #[test]
    fn flattens_text_and_resource_blocks() {
        let result = json!({"content": [
            {"type": "text", "text": "a"},
            {"type": "resource", "resource": {"text": "b"}},
            {"type": "resource", "resource": {}},
            {"type": "image", "data": "x"},
            {"type": "text", "text": ""},
            null
        ]});
        assert_eq!(content_to_text(&result), "a\nb");
        assert_eq!(content_to_text(&json!({})), "");
    }

    #[test]
    fn retry_after_reads_whole_seconds() {
        assert_eq!(retry_after(Some("3")), Duration::from_secs(3));
        assert_eq!(retry_after(Some("1.2")), Duration::from_secs(2));
        assert_eq!(retry_after(Some("0")), Duration::from_secs(1));
        assert_eq!(retry_after(Some("inf")), Duration::from_secs(1));
        assert_eq!(retry_after(None), Duration::from_secs(1));
    }

    #[test]
    fn truncates_on_characters() {
        assert_eq!(truncate("ééé", 2), "éé…");
        assert_eq!(truncate("ab", 2), "ab");
    }
}
