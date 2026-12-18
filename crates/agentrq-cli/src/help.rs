// Copyright 2026 Contextual, Inc. https://agentrq.com
// This notice may not be modified or removed.

//! Help, generated from the command table so it cannot go stale.

use std::fmt::Write as _;

use crate::App;
use crate::args::{Kind, Opt};
use crate::command::{Command, Group};
use crate::version::VERSION;

/// Options every command takes. A command's own option of the same name
/// (`memory save --version`) takes its place.
pub const GLOBAL_OPTIONS: &[Opt] = &[
    Opt::flag("json", "Print the raw JSON result instead of text"),
    Opt::value("server", "Which server in .mcp.json to use"),
    Opt::value(
        "config",
        "Path to an .mcp.json (default: nearest one upwards)",
    ),
    Opt::flag("help", "Show help for a command").short('h'),
    Opt::flag("version", "Print the version").short('V'),
];

fn render_options(options: &[Opt]) -> String {
    let rendered: Vec<(String, &str)> = options
        .iter()
        .map(|opt| {
            let mut flags = format!("--{}", opt.name);
            if let Some(short) = opt.short {
                let _ = write!(flags, ", -{short}");
            }
            if opt.kind == Kind::Value {
                flags.push_str(" <value>");
            }
            (flags, opt.description)
        })
        .collect();
    let width = rendered
        .iter()
        .map(|(flags, _)| flags.len())
        .max()
        .unwrap_or_default();
    rendered
        .iter()
        .map(|(flags, description)| format!("  {flags:<width$}  {description}"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn list<'a>(rows: impl Iterator<Item = (String, &'a str)> + Clone) -> String {
    let width = rows
        .clone()
        .map(|(name, _)| name.len())
        .max()
        .unwrap_or_default();
    rows.map(|(name, summary)| format!("  {name:<width$}  {summary}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// How `command` of `app` is called: `agentrq-ws task get <taskId>`.
pub fn usage(app: &App, command: &Command) -> String {
    format!("{} {}", app.name, command.usage)
}

/// Help for one command.
pub fn command_help(app: &App, command: &Command) -> String {
    let mut lines = vec![
        command.summary.to_owned(),
        String::new(),
        format!("Usage: {}", usage(app, command)),
    ];
    if !command.options.is_empty() {
        lines.extend([
            String::new(),
            "Options:".to_owned(),
            render_options(command.options),
        ]);
    }
    lines.extend([
        String::new(),
        "Global options:".to_owned(),
        render_options(GLOBAL_OPTIONS),
    ]);
    lines.join("\n")
}

/// Help for a family of commands, such as `task` or `memory`.
pub fn group_help(app: &App, group: &Group) -> String {
    let name = group.segments.join(" ");
    let rows = group
        .members
        .iter()
        .map(|command| (command.name(), command.summary));
    format!(
        "Usage: {app} {name} <command>\n\nCommands:\n{}\n\nRun `{app} help {name} <command>` for one of them.",
        list(rows),
        app = app.name
    )
}

/// The top-level help.
pub fn main_help(app: &App) -> String {
    let commands = (app.commands)();
    let rows = commands
        .iter()
        .map(|command| (command.name(), command.summary))
        .chain([
            (
                "update".to_owned(),
                "Update this binary to the latest release now",
            ),
            ("help".to_owned(), "Show this help, or help for a command"),
        ]);
    let environment = [
        (
            app.var("URL"),
            "Use this server URL instead of reading .mcp.json",
        ),
        (app.var("SERVER"), "Which server in .mcp.json to use"),
        (
            app.var(crate::update::NO_UPDATE),
            "Set to 1 to never update itself",
        ),
    ];
    let examples = app
        .examples
        .iter()
        .map(|example| format!("  {example}"))
        .collect::<Vec<_>>()
        .join("\n");
    format!(
        "{name} {VERSION} — {title}

{about}

Usage: {name} <command> [options]

Commands:
{commands}

Global options:
{options}

Text arguments accept @path to read a file and - to read stdin.
Attachments are given as plain file paths; downloads are written to disk and
the path is printed. You never handle base64.

It keeps itself up to date: at most once an hour, before a command, it checks
the latest GitHub release and replaces itself with it when it is newer and its
signature checks out.

Examples:
{examples}

Environment:
{environment}",
        name = app.name,
        title = app.title,
        about = app.about,
        commands = list(rows),
        options = render_options(GLOBAL_OPTIONS),
        environment = list(
            environment
                .iter()
                .map(|(name, description)| (name.clone(), *description))
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::{find, find_group};
    use crate::testing::APP;

    fn strings(words: &[&str]) -> Vec<String> {
        words.iter().map(|s| (*s).to_owned()).collect()
    }

    const OWN: &[Opt] = &[Opt::value("out", "Destination").short('o')];

    #[test]
    fn command_help_lists_its_options_then_the_global_ones() {
        let commands = (APP.commands)();
        let (command, _) = find(&commands, &strings(&["memory", "load"])).unwrap();
        let help = command_help(&APP, command);
        assert!(help.starts_with("Read a memory\n\nUsage: test-cli memory load [name]\n"));
        assert!(!help.contains("\nOptions:"));
        assert!(help.contains(
            "Global options:\n  --json            Print the raw JSON result instead of text\n"
        ));
        assert!(help.contains("  --version, -V     Print the version"));
        let own = Command {
            options: OWN,
            ..*command
        };
        assert!(command_help(&APP, &own).contains("Options:\n  --out, -o <value>  Destination\n"));
    }

    #[test]
    fn group_help_lists_the_family() {
        let commands = (APP.commands)();
        let group = find_group(&commands, &strings(&["memory"])).unwrap();
        assert_eq!(
            group_help(&APP, &group),
            "Usage: test-cli memory <command>\n\nCommands:\n  memory load    Read a memory\n  \
             memory delete  Delete a memory\n\nRun `test-cli help memory <command>` for one of them."
        );
    }

    #[test]
    fn main_help_lists_every_command() {
        let help = main_help(&APP);
        assert!(help.starts_with(&format!(
            "test-cli {VERSION} — a client for the tests\n\nDrives a server for the tests.\n\nUsage: test-cli <command> [options]\n"
        )));
        for command in (APP.commands)() {
            assert!(
                help.contains(&format!("  {} ", command.name())),
                "{}",
                command.name()
            );
        }
        assert!(help.contains("  help "));
        assert!(help.contains("  update "));
        assert!(help.contains("Examples:\n  test-cli workspace\n"));
        assert!(help.ends_with(
            "Environment:\n  TEST_CLI_URL        Use this server URL instead of reading .mcp.json\n  \
             TEST_CLI_SERVER     Which server in .mcp.json to use\n  \
             TEST_CLI_NO_UPDATE  Set to 1 to never update itself"
        ));
        assert_eq!(list(std::iter::empty()), "");
        assert_eq!(render_options(&[]), "");
    }
}
