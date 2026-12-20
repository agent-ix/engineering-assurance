// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Foreground boundary checks for the shipped guided approval command.

use std::{
    env,
    ffi::OsStr,
    fs::{self, File},
    io::{IsTerminal, stdin, stdout},
    os::unix::fs::symlink,
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

use ix_trace_rs::trace;
use nix::unistd::{getpgrp, tcgetpgrp};
use serde_json::{Value, json};

#[path = "support/script.rs"]
mod script;

const EA: &str = env!("CARGO_BIN_EXE_engineering-assurance");
const CHILD_HOME: &str = "EA_GUIDED_FOREGROUND_TEST_HOME";

#[test]
#[trace("FR-042-AC-16")]
fn the_guided_command_checks_preflight_in_a_foreground_session() {
    if let Some(directory) = env::var_os(CHILD_HOME) {
        let home = Path::new(&directory);
        foreground_refusals(home);
        fs::write(home.join("complete"), "").expect("child finished");
        return;
    }
    let home = tempfile::tempdir().expect("isolated settings");
    let output = home.path().join("pty-output");
    let arguments = [
        "--exact",
        "the_guided_command_checks_preflight_in_a_foreground_session",
        "--nocapture",
    ]
    .map(OsStr::new);
    let mut child = script::command(&env::current_exe().expect("test binary"), &arguments)
        .env(CHILD_HOME, home.path())
        .env("SHELL", "/bin/sh")
        .stdin(Stdio::piped())
        .stdout(File::create(&output).expect("PTY transcript"))
        .stderr(Stdio::null())
        .spawn()
        .expect("start foreground fixture");
    let deadline = Instant::now() + Duration::from_secs(30);
    let status = loop {
        if let Some(status) = child.try_wait().expect("foreground fixture status") {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("foreground fixture timed out");
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    assert!(
        status.success() && home.path().join("complete").exists(),
        "{}",
        fs::read_to_string(output).expect("PTY transcript")
    );
}

fn foreground_refusals(home: &Path) {
    assert!(stdin().is_terminal() && stdout().is_terminal());
    let tty = File::open("/dev/tty").expect("controlling terminal");
    assert_eq!(tcgetpgrp(tty).expect("foreground process group"), getpgrp());

    let receiver = home.join("receiver");
    fs::create_dir(&receiver).expect("empty receiver directory");
    fs::create_dir(home.join(".signet")).expect("relative fallback directory");
    let tool = env::current_exe().expect("absolute inert executable path");
    symlink(&tool, home.join("relative-keygen")).expect("relative executable");

    let command = |directory: &Path| {
        let mut command = Command::new(EA);
        command
            .args(["approval-tag", "--verifier-policy-dir"])
            .arg(directory)
            .current_dir(home)
            .env_clear()
            .env("HOME", home)
            .env("SIGNET_HOME", home)
            .env("SIGNET_KEYGEN", &tool)
            .stdin(Stdio::inherit())
            .stdout(Stdio::inherit());
        command
    };

    // The foreground control gets past the terminal check to receiver
    // validation. Redirecting just one stream must fail at the earlier check.
    let missing_receiver = home.join("absent");
    refused(
        command(&missing_receiver).arg("--check-device-touch"),
        "independently provisioned Signet verifier enrollment directory",
    );
    let redirected = refused(
        command(&missing_receiver)
            .arg("--check-device-touch")
            .stdout(Stdio::piped()),
        "not executed to completion. Run the guided approval directly in a foreground terminal",
    );
    let error: Value = serde_json::from_slice(&redirected).expect("machine error");
    assert_eq!(error["code"], "approval_tag_guided_terminal_required");
    refused(
        command(&missing_receiver)
            .arg("--check-device-touch")
            .stdin(Stdio::null()),
        "not executed to completion. Run the guided approval directly in a foreground terminal",
    );

    refused(
        command(&receiver)
            .arg("--check-device-touch")
            .env("HOME", "relative")
            .env_remove("SIGNET_HOME"),
        "existing Signet home by absolute path with --signet-home",
    );
    refused(
        command(&receiver)
            .arg("--check-device-touch")
            .env("SIGNET_HOME", home.join("absent-home")),
        "existing Signet home by absolute path with --signet-home",
    );
    refused(
        command(&receiver)
            .arg("--check-device-touch")
            .env("SIGNET_KEYGEN", "./relative-keygen"),
        "OpenSSH executable by absolute path with --signet-keygen",
    );
    refused(
        command(Path::new("receiver")).arg("--check-device-touch"),
        "verifier enrollment directory by absolute path with --verifier-policy-dir",
    );

    let request = home.join("request.json");
    let mut body = json!({
        "protocol": "engineering-assurance.approval-tag-request/v1",
        "repository": home,
        "tag": "approval",
        "record": home.join("unused-record.json"),
        "record_id": "fictional-record",
        "record_digest": format!("sha256:{}", "0".repeat(64)),
        "meaning": "Preflight fixture",
        "gesture": "agent_confirm",
    });
    for gesture in ["agent_confirm", "device_touch"] {
        body["gesture"] = json!(gesture);
        if gesture == "device_touch" {
            body["second_signature_key"] = json!(home.join("unused-key"));
        }
        fs::write(&request, body.to_string()).expect("ineligible request file");
        refused(
            command(&receiver).arg("--request").arg(&request),
            "Supply --request with a readable request file and gesture device_touch",
        );
    }
}

fn refused(command: &mut Command, expected: &str) -> Vec<u8> {
    let result = command
        .stderr(Stdio::piped())
        .output()
        .expect("shipped guided command");
    let diagnostic = String::from_utf8_lossy(&result.stderr);
    assert_eq!(result.status.code(), Some(2), "{diagnostic}");
    assert!(diagnostic.contains(expected), "{diagnostic}");
    result.stdout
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
