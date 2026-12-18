// Copyright 2026 Contextual, Inc. https://agentrq.com
// This notice may not be modified or removed.

//! What a command is, and what it is given: a client's command table is a
//! list of these, each building the payload its action takes and handing it
//! to the client, so what reaches the server is the same JSON an agent sends.

use std::io::Read;
use std::path::Path;

use serde_json::{Map, Value, json};

use crate::args::{Opt, Parsed};
use crate::attachments::{decode_base64, resolve_output_path, write_file};
use crate::error::{Error, Result};
use crate::http::{Method, Request, Transport};
use crate::mcp::{Client, ToolOutcome};

/// Everything a command may use.
pub struct Ctx<'a> {
    /// The workspace server.
    pub client: &'a Client<'a>,
    /// The parsed command line.
    pub args: &'a Parsed,
    /// Where `-` reads from.
    pub stdin: &'a mut dyn Read,
    /// The working directory, for relative `--out` paths.
    pub cwd: &'a Path,
    /// Where a download goes when no `--out` is given.
    pub temp: &'a Path,
    /// How public links (attachments, Pano files) are downloaded.
    pub downloads: &'a dyn Transport,
}

impl Ctx<'_> {
    /// Positional `index`, required: `name` names it in the error.
    pub fn required(&self, index: usize, name: &str) -> Result<String> {
        self.args
            .positionals
            .get(index)
            .filter(|value| !value.is_empty())
            .cloned()
            .ok_or_else(|| Error::usage(format!("missing required argument <{name}>")))
    }

    /// Positional `index`, if given.
    pub fn positional(&self, index: usize) -> Option<&str> {
        self.args.positionals.get(index).map(String::as_str)
    }

    /// Every positional joined by spaces: a search query, unquoted.
    pub fn query(&self) -> Option<String> {
        (!self.args.positionals.is_empty()).then(|| self.args.positionals.join(" "))
    }

    /// An option's value.
    pub fn value(&self, name: &str) -> Option<&str> {
        self.args.value(name)
    }

    /// Resolve a text argument: inline, `@file` or `-`.
    pub fn text(&mut self, value: Option<&str>, what: &str) -> Result<Option<String>> {
        crate::text::resolve(value, self.stdin, what)
    }

    /// Resolve the text of option `name`.
    pub fn text_option(&mut self, name: &str, what: &str) -> Result<Option<String>> {
        let value = self.args.value(name).map(str::to_owned);
        self.text(value.as_deref(), what)
    }

    /// Fetch a public link's bytes: an attachment's, a Pano file's.
    pub fn download(&self, url: &str) -> Result<Vec<u8>> {
        let response = self
            .downloads
            .send(&Request {
                method: Method::Get,
                url,
                headers: &[],
                body: None,
            })
            .map_err(|err| Error::usage(format!("cannot download {url}: {err}")))?;
        if !response.is_success() {
            return Err(Error::usage(format!(
                "cannot download {url}: HTTP {}",
                response.status
            )));
        }
        Ok(response.body)
    }

    /// Call `action` of `tool`; a server from before action tools gets
    /// `legacy` with the same payload.
    pub fn act(&self, tool: &str, action: &str, payload: Value, legacy: &str) -> Result<Outcome> {
        let payload = object(payload);
        self.client
            .call_action(tool, action, payload.clone(), Some((legacy, payload)))
            .map(Outcome::from)
    }

    /// Call `action` of `tool`, a tool born taking actions: no older form.
    pub fn action(&self, tool: &str, action: &str, payload: Value) -> Result<Outcome> {
        self.client
            .call_action(tool, action, object(payload), None)
            .map(Outcome::from)
    }

    /// The server's own help for an action tool, for one action when named.
    pub fn action_help(&self, tool: &str) -> Result<Outcome> {
        let payload = self
            .positional(0)
            .map(|topic| serde_json::json!({ "topic": topic }));
        self.client
            .call_tool(
                tool,
                object(serde_json::json!({ "action": "help", "payload": payload })),
            )
            .map(Outcome::from)
    }
}

/// What a command prints: its text, and for `--json` its data or the raw
/// result. A note goes to stderr.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Outcome {
    /// What is printed, when not empty.
    pub text: String,
    /// What `--json` prints, before `result`.
    pub data: Option<Value>,
    /// The raw tool result.
    pub result: Option<Value>,
    /// A line for stderr, kept out of the output.
    pub note: Option<String>,
}

impl From<ToolOutcome> for Outcome {
    fn from(outcome: ToolOutcome) -> Self {
        Self {
            text: outcome.text,
            result: Some(outcome.result).filter(|result| !result.is_null()),
            ..Self::default()
        }
    }
}

/// One command.
pub struct Command {
    /// The words that name it: `["task", "get"]`.
    pub path: &'static [&'static str],
    /// One line for the lists.
    pub summary: &'static str,
    /// How it is called, after the binary's name: `task get <taskId>`. Kept
    /// without the name, so a command can serve every client that has it.
    pub usage: &'static str,
    /// Its own options, beside the global ones.
    pub options: &'static [Opt],
    /// What it does.
    pub run: fn(&mut Ctx<'_>) -> Result<Outcome>,
}

impl Command {
    /// Its name: the path's words.
    pub fn name(&self) -> String {
        self.path.join(" ")
    }

    /// The options it parses: the global ones, then its own, which replace a
    /// global one of the same name (`memory save --version`).
    pub fn parsed_options(&self) -> Vec<Opt> {
        crate::help::GLOBAL_OPTIONS
            .iter()
            .filter(|global| !self.options.iter().any(|own| own.name == global.name))
            .chain(self.options)
            .copied()
            .collect()
    }
}

/// The command of `commands` that `argv` names, longest path first, and the
/// arguments after it.
pub fn find<'a>(
    commands: &[&'static Command],
    argv: &'a [String],
) -> Option<(&'static Command, &'a [String])> {
    let mut commands = commands.to_vec();
    commands.sort_by_key(|command| std::cmp::Reverse(command.path.len()));
    commands
        .into_iter()
        .find(|command| {
            command.path.len() <= argv.len()
                && command
                    .path
                    .iter()
                    .zip(argv)
                    .all(|(segment, arg)| segment == arg)
        })
        .map(|command| (command, &argv[command.path.len()..]))
}

/// A family of commands, such as `task`: the leading words and what they hold.
pub struct Group {
    /// The words given.
    pub segments: Vec<String>,
    /// The commands under them.
    pub members: Vec<&'static Command>,
}

/// The family `argv` names, so `task` on its own lists its commands rather
/// than saying "unknown command", which is a dead end for somebody exploring.
pub fn find_group(commands: &[&'static Command], argv: &[String]) -> Option<Group> {
    let segments: Vec<String> = argv
        .iter()
        .take_while(|arg| !arg.starts_with('-'))
        .cloned()
        .collect();
    if segments.is_empty() {
        return None;
    }
    let members: Vec<&Command> = commands
        .iter()
        .copied()
        .filter(|command| {
            command.path.len() > segments.len()
                && segments
                    .iter()
                    .zip(command.path)
                    .all(|(segment, word)| segment == word)
        })
        .collect();
    (!members.is_empty()).then_some(Group { segments, members })
}

/// Write the attachment a `getAttachment` answered with, `text`, to a file,
/// and answer with its path: from its link, or from its content as base64 when
/// it was saved before links. `--out` names a directory or a file; without it
/// the file goes to the temp directory under its own name.
pub fn save_attachment(
    ctx: &Ctx<'_>,
    text: &str,
    attachment_id: &str,
    task_id: &str,
) -> Result<Outcome> {
    let attachment: Value = serde_json::from_str(text).map_err(|_| {
        Error::usage(format!(
            "unexpected answer for attachment {attachment_id}: {text}"
        ))
    })?;
    // A link is the default; an attachment saved before links answers with
    // its content as base64. The file arrives either way.
    let content = match attachment
        .get("url")
        .and_then(Value::as_str)
        .filter(|url| !url.is_empty())
    {
        Some(url) => ctx.download(url)?,
        None => decode_base64(
            attachment
                .get("data")
                .and_then(Value::as_str)
                .unwrap_or_default(),
        ),
    };
    if content.is_empty() {
        return Err(Error::usage(format!(
            "attachment {attachment_id} is empty or was not found on task {task_id}"
        )));
    }
    let name = attachment
        .get("filename")
        .and_then(Value::as_str)
        .filter(|name| !name.is_empty())
        .unwrap_or(attachment_id);
    let path = resolve_output_path(name, ctx.value("out"), ctx.cwd, ctx.temp);
    let bytes = write_file(&path, &content)?;
    let shown = path.display().to_string();
    Ok(Outcome {
        data: Some(json!({ "path": shown, "bytes": bytes })),
        text: shown,
        ..Outcome::default()
    })
}

/// A JSON object from a `json!` literal; anything else is an empty object.
pub fn object(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(map) => map,
        _ => Map::new(),
    }
}

/// A whole number at least `min`, from a flag's text.
pub fn whole(value: &str, flag: &str, min: u64) -> Result<u64> {
    let refuse = || {
        let floor = if min == 0 { "0 or more" } else { "1 or more" };
        Error::usage(format!("--{flag} must be a whole number, {floor}"))
    };
    let number: f64 = value.trim().parse().map_err(|_| refuse())?;
    let in_range = number.fract() == 0.0 && (0.0..9_007_199_254_740_992.0).contains(&number);
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "checked whole and in range above"
    )]
    let whole = number as u64;
    if !in_range || whole < min {
        return Err(refuse());
    }
    Ok(whole)
}

/// An optional whole-number flag.
pub fn whole_flag(ctx: &Ctx<'_>, flag: &str, min: u64) -> Result<Option<u64>> {
    ctx.value(flag)
        .filter(|value| !value.is_empty())
        .map(|value| whole(value, flag, min))
        .transpose()
}

/// A `--version`, required to change something that exists.
pub fn required_version(ctx: &Ctx<'_>, why: &str) -> Result<u64> {
    let value = ctx
        .value("version")
        .ok_or_else(|| Error::usage(why.to_owned()))?;
    whole(value, "version", 1)
}

/// JSON given inline, `@file` or `-`, for `flag`.
pub fn json_option(ctx: &mut Ctx<'_>, flag: &str, what: &str) -> Result<Option<Value>> {
    let Some(raw) = ctx.text_option(flag, what)? else {
        return Ok(None);
    };
    serde_json::from_str(&raw)
        .map(Some)
        .map_err(|err| Error::usage(format!("--{flag} is not valid JSON: {err}")))
}

/// Tool arguments from `--args`; nothing given is `{}`.
pub fn read_args(ctx: &mut Ctx<'_>) -> Result<Map<String, Value>> {
    let raw = ctx
        .text_option("args", "the arguments")?
        .unwrap_or_default();
    if raw.trim().is_empty() {
        return Ok(Map::new());
    }
    match serde_json::from_str(&raw) {
        Ok(Value::Object(map)) => Ok(map),
        Ok(_) => Err(Error::usage("--args must be a JSON object")),
        Err(err) => Err(Error::usage(format!("--args is not valid JSON: {err}"))),
    }
}

/// Adds `--limit` and `--offset` to a search, as whole numbers.
pub fn with_paging(ctx: &Ctx<'_>, mut payload: Value) -> Result<Value> {
    for key in ["limit", "offset"] {
        if let Some(n) = ctx.value(key) {
            payload[key] = Value::from(whole(n, key, 0)?);
        }
    }
    Ok(payload)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{APP, FakeServer, only_call, run};
    use serde_json::json;

    fn strings(words: &[&str]) -> Vec<String> {
        words.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn finds_the_longest_command_and_its_arguments() {
        let commands = (APP.commands)();
        let argv = strings(&["memory", "load", "notes.md"]);
        let (command, rest) = find(&commands, &argv).unwrap();
        assert_eq!(command.name(), "memory load");
        assert_eq!(rest, ["notes.md"]);
        assert_eq!(
            find(&commands, &strings(&["workspace"])).unwrap().0.name(),
            "workspace"
        );
        assert!(find(&commands, &strings(&["memory"])).is_none());
        assert!(find(&commands, &strings(&["nope"])).is_none());
    }

    #[test]
    fn finds_a_family_only_for_a_real_prefix() {
        let commands = (APP.commands)();
        let group = find_group(&commands, &strings(&["memory", "--help"])).unwrap();
        assert_eq!(group.segments, ["memory"]);
        assert!(group.members.iter().all(|c| c.path[0] == "memory"));
        assert!(find_group(&commands, &strings(&["--help"])).is_none());
        assert!(find_group(&commands, &strings(&["memory", "load"])).is_none());
        assert!(find_group(&commands, &strings(&["nope"])).is_none());
    }

    #[test]
    fn a_command_calls_its_action_with_the_payload() {
        let server = FakeServer::with_action_tools(&["memory"]);
        run(&APP, &server, &["memory", "load", "notes.md"]).unwrap();
        assert_eq!(
            only_call(&server),
            (
                "memory".to_owned(),
                json!({"action": "load", "payload": {"name": "notes.md"}})
            )
        );
    }

    #[test]
    fn whole_numbers_are_checked() {
        assert_eq!(whole("3", "limit", 0).unwrap(), 3);
        assert_eq!(whole(" 2.0 ", "limit", 0).unwrap(), 2);
        assert_eq!(whole("0", "limit", 0).unwrap(), 0);
        assert_eq!(
            whole("0", "version", 1).unwrap_err().to_string(),
            "--version must be a whole number, 1 or more"
        );
        assert_eq!(
            whole("1.5", "limit", 0).unwrap_err().to_string(),
            "--limit must be a whole number, 0 or more"
        );
        assert!(whole("-1", "limit", 0).is_err());
        assert!(whole("x", "limit", 0).is_err());
        assert!(whole("1e300", "limit", 0).is_err());
    }

    #[test]
    fn object_takes_only_objects() {
        assert!(object(json!([1])).is_empty());
        assert_eq!(object(json!({"a": 1}))["a"], 1);
    }
}
