// Copyright 2026 Contextual, Inc. https://agentrq.com
// This notice may not be modified or removed.

//! The built binary: its usage, and a failure as one line and exit code 1.

#![allow(clippy::unwrap_used, reason = "a panic is the failure report")]

use std::process::Command;

const BIN: &str = env!("CARGO_BIN_EXE_agentrq-release");

#[test]
fn prints_its_usage_and_fails_in_one_line() {
    let usage = Command::new(BIN).output().unwrap();
    assert!(usage.status.success());
    assert_eq!(
        String::from_utf8(usage.stdout).unwrap(),
        agentrq_release::USAGE
    );

    let failed = Command::new(BIN)
        .args(["verify", "--name", "agentrq-ws", "--version", "1.0.0", "."])
        .env_remove(agentrq_release::PUBKEY_ENV)
        .output()
        .unwrap();
    assert_eq!(failed.status.code(), Some(1));
    assert_eq!(
        String::from_utf8(failed.stderr).unwrap(),
        "agentrq-release: AGENTRQD_RELEASE_PUBKEY is not set: it is the key built into the binaries\n"
    );
}
