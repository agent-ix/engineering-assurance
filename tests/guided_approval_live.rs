// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Foreground boundary checks for the shipped guided approval command.

use std::{
    fs::OpenOptions,
    io::IsTerminal,
    process::{Command, Stdio},
};

use ix_trace_rs::trace;

const EA: &str = env!("CARGO_BIN_EXE_engineering-assurance");

#[test]
#[trace("FR-042-AC-16")]
fn the_guided_command_refuses_each_redirected_stream() {
    let home = tempfile::tempdir().expect("isolated settings");
    let tty = OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/ptmx")
        .expect("pseudoterminal device");
    assert!(tty.is_terminal());
    for redirect_input in [false, true] {
        let terminal = Stdio::from(tty.try_clone().expect("terminal descriptor"));
        let (input, output) = if redirect_input {
            (Stdio::null(), terminal)
        } else {
            (terminal, Stdio::piped())
        };
        let result = Command::new(EA)
            .args([
                "approval-tag",
                "--check-device-touch",
                "--verifier-policy-dir",
            ])
            .arg(home.path().join("receiver"))
            .env("HOME", home.path())
            .env("SIGNET_HOME", home.path())
            .env("SIGNET_KEYGEN", home.path().join("no-keygen"))
            .stdin(input)
            .stdout(output)
            .stderr(Stdio::piped())
            .output()
            .expect("shipped guided command");
        let diagnostic = String::from_utf8_lossy(&result.stderr);
        assert_eq!(result.status.code(), Some(2), "{diagnostic}");
        assert!(
            diagnostic.contains("approval_tag_guided_terminal_required")
                && diagnostic.contains("not executed"),
            "{diagnostic}"
        );
    }
}

#[test]
#[ignore = "needs an existing registered Signet touch key, independent verifier directory and foreground terminal"]
#[trace("FR-086-AC-7")]
fn a_registered_touch_approval_matches_the_ordinary_verdict() {
    let receiver = std::env::var_os("EA_SIGNET_VERIFIER_DIR")
        .expect("not executed: set EA_SIGNET_VERIFIER_DIR to an independent verifier directory");
    let status = Command::new(EA)
        .args([
            "approval-tag",
            "--check-device-touch",
            "--verifier-policy-dir",
        ])
        .arg(receiver)
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .status()
        .expect("shipped guided command");
    assert!(
        status.success(),
        "no passing registered hardware approval: {status}"
    );
}
