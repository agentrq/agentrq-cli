// Copyright 2026 Contextual, Inc. https://agentrq.com
// This notice may not be modified or removed.

//! The AgentRQ workspace client: every tool of a workspace's MCP server as a
//! command, so a person or a script can do what an agent does without
//! spending an agent's tokens on it.
//!
//! It reads the server from the `.mcp.json` an agent uses, and keeps itself at
//! the latest signed release.

pub mod commands;

pub(crate) use agentrq_cli::{args, attachments, error, http, mcp, text};

use agentrq_cli::App;

/// The workspace client.
pub static APP: App = App {
    name: "agentrq-ws",
    title: "AgentRQ workspace client",
    about: "Drives the workspace named by the .mcp.json in the current directory (or the
nearest one above it), using the same tools an agent would, without spending an
agent's tokens to do it.

A supervisor's folder also names the account's server, agentrq, which is
agentrq-core's: commands use agentrq-workspace there unless you pass
--server agentrq.",
    examples: &[
        "agentrq-ws workspace",
        "agentrq-ws task next",
        "agentrq-ws task create \"Ship the CLI\" --body @notes.md --attach ./diagram.png",
        "agentrq-ws reply 0isnjTCkpW5 \"Done — logs attached\" --attach ./run.log",
        "agentrq-ws attachment get att-42 --task 0isnjTCkpW5 --out ~/Downloads",
        "agentrq-ws memory load",
        "echo \"the full note\" | agentrq-ws memory save release-notes.md --content -",
    ],
    server: "agentrq-workspace",
    other_server: "agentrq",
    env: "AGENTRQ_WS",
    manifest_url: "https://github.com/agentrq/agentrq-cli/releases/latest/download/agentrq-ws.json",
    commands: commands::all,
};

/// Run the process: update first when one is due, then the command.
pub fn main_entry(args: &[String]) -> u8 {
    agentrq_cli::main_entry(&APP, args)
}

#[cfg(test)]
mod tests {
    use super::*;
    use agentrq_cli::command::{find, find_group};
    use agentrq_cli::help::{command_help, group_help, main_help};
    use agentrq_cli::version::VERSION;

    fn strings(words: &[&str]) -> Vec<String> {
        words.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn every_command_has_a_unique_name_usage_and_summary() {
        let all = commands::all();
        let names: Vec<String> = all.iter().map(|c| c.name()).collect();
        let unique: std::collections::HashSet<&String> = names.iter().collect();
        assert_eq!(unique.len(), names.len(), "{names:?}");
        for command in all {
            assert!(
                command
                    .usage
                    .starts_with(&format!("agentrq-ws {}", command.name())),
                "{}",
                command.usage
            );
            assert_ne!(command.summary, "");
        }
    }

    #[test]
    fn finds_the_longest_command_and_a_family() {
        let all = commands::all();
        let argv = strings(&["tools", "help", "task"]);
        let (command, rest) = find(&all, &argv).unwrap();
        assert_eq!(command.name(), "tools help");
        assert_eq!(rest, ["task"]);
        assert_eq!(find(&all, &strings(&["tools"])).unwrap().0.name(), "tools");
        assert!(find(&all, &strings(&["task"])).is_none());
        let group = find_group(&all, &strings(&["task", "--help"])).unwrap();
        assert!(group.members.iter().all(|c| c.path[0] == "task"));
        assert!(find_group(&all, &strings(&["tools"])).is_some());
    }

    #[test]
    fn helps_with_a_command_a_family_and_everything() {
        let all = commands::all();
        let (command, _) = find(&all, &strings(&["attachment", "get"])).unwrap();
        let help = command_help(command);
        assert!(help.starts_with(
            "Download an attachment to a file (no base64, ever)\n\nUsage: agentrq-ws attachment get"
        ));
        assert!(help.contains("Options:\n  --task, -t <value>  The task holding the attachment (required)\n  --out, -o <value>   Destination"));

        let group = find_group(&all, &strings(&["memory"])).unwrap();
        assert_eq!(
            group_help(&APP, &group),
            "Usage: agentrq-ws memory <command>\n\nCommands:\n  memory load    Read a workspace memory (defaults to the index); its version goes to stderr\n  \
             memory save    Replace a workspace memory; when shared with a team, name your index <workspaceId>/memory.md\n  \
             memory delete  Delete a workspace memory\n\nRun `agentrq-ws help memory <command>` for one of them."
        );

        let help = main_help(&APP);
        assert!(help.starts_with(&format!(
            "agentrq-ws {VERSION} — AgentRQ workspace client\n\nDrives the workspace"
        )));
        for command in commands::all() {
            assert!(
                help.contains(&format!("  {} ", command.name())),
                "{}",
                command.name()
            );
        }
        assert!(help.contains("Examples:\n  agentrq-ws workspace\n  agentrq-ws task next\n"));
        assert!(help.ends_with(
            "Environment:\n  AGENTRQ_WS_URL        Use this server URL instead of reading .mcp.json\n  \
             AGENTRQ_WS_SERVER     Which server in .mcp.json to use\n  \
             AGENTRQ_WS_NO_UPDATE  Set to 1 to never update itself"
        ));
    }

    #[test]
    fn its_releases_are_agentrq_cli_s() {
        assert_eq!(
            APP.manifest_url,
            "https://github.com/agentrq/agentrq-cli/releases/latest/download/agentrq-ws.json"
        );
        assert_eq!(APP.var("NO_UPDATE"), "AGENTRQ_WS_NO_UPDATE");
    }
}
