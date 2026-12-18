// Copyright 2026 Contextual, Inc. https://agentrq.com
// This notice may not be modified or removed.

//! The command table: a verb for every action of every workspace tool.
//!
//! Each command builds the payload its action takes and hands it to the
//! client, so what reaches the server is the same JSON an agent would send.

mod files;
mod knowledge;
mod tasks;
mod team;
mod tools;

pub(crate) use agentrq_cli::command::{
    Command, Ctx, Outcome, json_option, object, read_args, required_version, save_attachment,
    whole, whole_flag, with_paging,
};

/// Every command, in the order the help lists them.
pub fn all() -> Vec<&'static Command> {
    tasks::COMMANDS
        .iter()
        .chain(files::COMMANDS)
        .chain(knowledge::COMMANDS)
        .chain(agentrq_cli::pano::COMMANDS)
        .chain(tools::COMMANDS)
        .chain(agentrq_cli::tools::COMMANDS)
        .chain(team::COMMANDS)
        .collect()
}

#[cfg(test)]
pub(crate) mod testing {
    //! Running a workspace command against the fake server.

    use std::path::Path;

    pub use agentrq_cli::testing::{FakeDownloads, FakeServer, only_call};

    use crate::APP;
    use crate::error::Result;

    use super::Outcome;

    /// Runs `argv` (a command and its arguments) against `server`.
    pub fn run_with(
        server: &FakeServer,
        downloads: &FakeDownloads,
        cwd: &Path,
        stdin: &str,
        argv: &[&str],
    ) -> Result<Outcome> {
        agentrq_cli::testing::run_with(&APP, server, downloads, cwd, stdin, argv)
    }

    /// Runs `argv` against `server` with no stdin and no downloads.
    pub fn run(server: &FakeServer, argv: &[&str]) -> Result<Outcome> {
        agentrq_cli::testing::run(&APP, server, argv)
    }

    /// An action-tool server: every workspace tool takes a payload.
    pub fn fake() -> FakeServer {
        FakeServer::with_action_tools(&[
            "task",
            "memory",
            "skills",
            "workspace",
            "pano",
            "siteTools",
            "issue",
            "project",
        ])
    }

    /// A server from before action tools.
    pub fn legacy_server() -> FakeServer {
        FakeServer::default()
    }
}

#[cfg(test)]
mod tests {
    use super::testing::*;
    use super::*;

    #[test]
    fn the_cli_covers_every_tool_the_workspace_server_offers() {
        // Run each command against a server that records the tools called;
        // every tool of the server must be reached by at least one verb.
        let expected = [
            "help",
            "issue",
            "memory",
            "pano",
            "project",
            "siteTools",
            "skills",
            "task",
            "workspace",
        ];
        let mut reached = std::collections::BTreeSet::new();
        for command in all() {
            let server = fake();
            let _ = run(&server, command.path);
            reached.extend(server.calls().into_iter().map(|(name, _)| name));
        }
        assert_eq!(reached.into_iter().collect::<Vec<_>>(), expected);
    }
}
