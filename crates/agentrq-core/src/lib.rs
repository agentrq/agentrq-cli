// Copyright 2026 Contextual, Inc. https://agentrq.com
// This notice may not be modified or removed.

//! The AgentRQ account client: every tool of the account's MCP server, the
//! one a supervisor's agent uses, as a command. Workspaces, tasks across all
//! of them, events, workflows and machines, from a shell.
//!
//! It reads the server from the `.mcp.json` in a supervisor's folder, and
//! keeps itself at the latest signed release.

pub mod commands;

use agentrq_cli::App;

/// The account client.
pub static APP: App = App {
    name: "agentrq-core",
    title: "AgentRQ account client",
    about: "Drives the account named by the .mcp.json in the current directory (or the
nearest one above it): its workspaces, the tasks of all of them, events,
workflows and machines, using the same tools a supervisor's agent would,
without spending an agent's tokens to do it.

It uses agentrq, the account's server, which a supervisor's folder names beside
agentrq-workspace, the workspace's own, which is agentrq-ws's. Every command
is a tool's action: `agentrq-core tools help task.create` shows its payload,
and --payload sends fields no option names.",
    examples: &[
        "agentrq-core workspace list",
        "agentrq-core task list-all --awaiting-reply",
        "agentrq-core task status 0ZzhYQG2qtl 0kTsk7hQx2M completed",
        "agentrq-core task create 0ZzhYQG2qtl \"Write the release notes\" --body @notes.md",
        "agentrq-core reply 0ZzhYQG2qtl 0kTsk7hQx2M \"Done — logs attached\" --attach ./run.log",
        "agentrq-core task follow-up 0ZzhYQG2qtl 0kTsk7hQx2M \"Tag the release too\"",
        "agentrq-core attachment get att-42 --workspace 0ZzhYQG2qtl --task 0kTsk7hQx2M --out ~/Downloads",
        "agentrq-core machine launch-agent 0ZzhYQG2qtl 0kMch4rT8uV claude-code --model opus",
        "agentrq-core tools help events.createTrigger",
    ],
    server: "agentrq",
    other_server: "agentrq-workspace",
    env: "AGENTRQ_CORE",
    protocol: agentrq_cli::mcp::Protocol::Stateless,
    manifest_url: "https://github.com/agentrq/agentrq-cli/releases/latest/download/agentrq-core.json",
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
    use agentrq_cli::help::{group_help, main_help};
    use agentrq_cli::version::VERSION;

    #[test]
    fn helps_with_a_family_and_everything() {
        let all = commands::all();
        let group = find_group(&all, &["memory".to_owned()]).unwrap();
        assert_eq!(
            group_help(&APP, &group),
            "Usage: agentrq-core memory <command>\n\nCommands:\n  \
             memory list  List a workspace's memories: name, size and when each last changed\n  \
             memory load  Read one of a workspace's memories in full\n  \
             memory help  The server's help for its memory tool: its actions, or one action's payload\n\n\
             Run `agentrq-core help memory <command>` for one of them."
        );
        let help = main_help(&APP);
        assert!(help.starts_with(&format!(
            "agentrq-core {VERSION} — AgentRQ account client\n\nDrives the account"
        )));
        for command in &all {
            assert!(
                help.contains(&format!("  {} ", command.name())),
                "{}",
                command.name()
            );
        }
        assert!(help.ends_with(
            "Environment:\n  AGENTRQ_CORE_URL        Use this server URL instead of reading .mcp.json\n  \
             AGENTRQ_CORE_SERVER     Which server in .mcp.json to use\n  \
             AGENTRQ_CORE_NO_UPDATE  Set to 1 to never update itself"
        ));
        assert!(find(&all, &["pano".to_owned(), "read".to_owned()]).is_some());
    }

    #[test]
    fn its_releases_are_agentrq_cli_s() {
        assert_eq!(
            APP.manifest_url,
            "https://github.com/agentrq/agentrq-cli/releases/latest/download/agentrq-core.json"
        );
        assert_eq!(APP.var("URL"), "AGENTRQ_CORE_URL");
    }
}
