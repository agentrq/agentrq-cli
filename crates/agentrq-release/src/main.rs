// Copyright 2026 Contextual, Inc. https://agentrq.com
// This notice may not be modified or removed.

//! `agentrq-release`: signs a release's manifest, and checks one.

use std::io::Write as _;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut out = std::io::stdout().lock();
    let mut err = std::io::stderr().lock();
    match agentrq_release::run(&args, &|name| std::env::var(name).ok(), &mut out, &mut err) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            let _ = writeln!(err, "agentrq-release: {message}");
            ExitCode::FAILURE
        }
    }
}
