// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Hardware tests of the signing gesture with a real FIDO security key
//! (FR-084-AC-8). Each test is ignored in a normal run; `make
//! fido-integration` runs them with a key plugged in. A key path comes from an
//! environment variable; when it is unset the test fails with "not executed",
//! so a missing device is never counted as a pass.
//!
//! Signing prompts for a touch and, for a verify-required key, a PIN, so each
//! scenario re-runs the test binary as the session leader of a pseudo-terminal
//! made by `script`, wired to the caller's terminal.

use std::{
    ffi::OsStr,
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use ix_trace_rs::trace;
use serde_json::{Value, json};

#[path = "support/script.rs"]
mod script;

const CHILD_MARKER: &str = "EA_FIDO_PTY_CHILD";
const PLAIN_KEY: &str = "EA_FIDO_KEY";
const VERIFY_REQUIRED_KEY: &str = "EA_FIDO_VERIFY_REQUIRED_KEY";
const NO_TOUCH_KEY: &str = "EA_FIDO_NO_TOUCH_KEY";
const APPROVER: &str = "alice@example.test";

/// The private key handle named by `variable`, or a loud failure when the
/// variable is unset or names no file.
fn key_from(variable: &str) -> PathBuf {
    let value = std::env::var_os(variable)
        .unwrap_or_else(|| panic!("not executed: {variable} unset; no FIDO key, no pass"));
    let path = PathBuf::from(value);
    assert!(
        path.is_file(),
        "not executed: {variable} names no file ({})",
        path.display()
    );
    path
}

/// Runs `scenario` on the key named by `variable`: directly when this process
/// is the pseudo-terminal child, otherwise by re-running the calling test under
/// `script`. The child writes a sentinel file once its scenario has passed, and
/// the parent fails unless it exists, so a re-run that matches no test cannot
/// pass.
fn on_live_key(variable: &str, scenario: fn(&Path)) {
    let key = key_from(variable);
    if let Some(sentinel) = std::env::var_os(CHILD_MARKER) {
        scenario(&key);
        fs::write(sentinel, "ok").expect("sentinel");
        return;
    }
    let name = std::thread::current()
        .name()
        .expect("libtest names the test thread")
        .to_owned();
    let work = tempfile::tempdir().expect("sentinel dir");
    let sentinel = work.path().join("done");
    let arguments = [
        "--exact",
        &name,
        "--include-ignored",
        "--nocapture",
        "--test-threads=1",
    ]
    .map(OsStr::new);
    let status = script::command(&std::env::current_exe().expect("test binary"), &arguments)
        .env(CHILD_MARKER, &sentinel)
        .env("SHELL", "/bin/sh")
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .status()
        .expect("script must start");
    assert!(status.success(), "{name} failed on {variable}: {status}");
    assert!(sentinel.exists(), "{name} ran no scenario on {variable}");
}

fn run(program: &str, directory: &Path, arguments: &[&str]) -> String {
    let output = Command::new(program)
        .args(arguments)
        .current_dir(directory)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env_remove("GIT_DIR")
        .output()
        .expect("program must start");
    assert!(
        output.status.success(),
        "{program} {arguments:?}: {output:?}"
    );
    String::from_utf8(output.stdout).expect("utf-8")
}

/// A repository with one commit and an allowed-signers file naming the key.
fn repository(root: &Path, key: &Path) -> (PathBuf, PathBuf) {
    let repo = root.join("repo");
    fs::create_dir(&repo).expect("repo dir");
    run("git", &repo, &["init", "-q", "-b", "main"]);
    run(
        "git",
        &repo,
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.test",
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "base",
        ],
    );
    let public = fs::read_to_string(format!("{}.pub", key.display())).expect("public key file");
    let allowed = root.join("allowed_signers");
    fs::write(&allowed, format!("{APPROVER} {public}")).expect("allowed signers");
    (repo, allowed)
}

/// The JSON line `engineering-assurance <subcommand>` prints for `request`.
fn cli(subcommand: &str, directory: &Path, global: &Path, request: &Value) -> Value {
    let mut child = Command::new(env!("CARGO_BIN_EXE_engineering-assurance"))
        .args([subcommand, "--request", "-"])
        .current_dir(directory)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", global)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .expect("the Cargo-built CLI must start");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(request.to_string().as_bytes())
        .expect("request");
    let output = child.wait_with_output().expect("output");
    assert!(output.status.success(), "{output:?}");
    serde_json::from_slice(&output.stdout).expect("result line")
}

/// Signs a tag with `key`, which asks for a touch, then returns the gesture the
/// `signature-verify` verdict evidences.
fn evidenced_gesture(key: &Path) -> Value {
    let root = tempfile::tempdir().expect("tempdir");
    let (repo, allowed) = repository(root.path(), key);
    let output = Command::new("git")
        .current_dir(&repo)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.test",
            "-c",
            "gpg.format=ssh",
            "-c",
        ])
        .arg(format!("user.signingkey={}", key.display()))
        .args(["tag", "-s", "-m", "fido gesture", "touched"])
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .status()
        .expect("git must start");
    assert!(
        output.success(),
        "not executed: no FIDO device responded; git tag -s failed: {output}"
    );
    let verdict = cli(
        "signature-verify",
        &repo,
        Path::new("/dev/null"),
        &json!({
            "protocol": "engineering-assurance.signature-verify-request/v1",
            "repository": repo.display().to_string(),
            "revision": "touched",
            "kind": "tag",
            "allowed_signers": allowed.display().to_string(),
        }),
    );
    assert_eq!(verdict["status"], "signed_valid", "{verdict}");
    verdict["gesture"].clone()
}

fn touched_key_reports_device_touch(key: &Path) {
    println!("Touch the key when it blinks.");
    assert_eq!(evidenced_gesture(key), json!({"evidenced": "device_touch"}));
}

fn verify_required_key_reports_touch_and_pin(key: &Path) {
    println!("Enter the PIN when asked, then touch the key when it blinks.");
    assert_eq!(
        evidenced_gesture(key),
        json!({"evidenced": "device_touch_and_pin"})
    );
}

fn no_touch_required_key_reports_none(key: &Path) {
    assert_eq!(evidenced_gesture(key), json!({"evidenced": "none"}));
}

#[test]
#[ignore = "needs a FIDO security key and util-linux (Linux) or system (macOS) script; run make fido-integration"]
#[trace("FR-084-AC-8")]
fn a_touched_fido_key_reports_device_touch() {
    on_live_key(PLAIN_KEY, touched_key_reports_device_touch);
}

#[test]
#[ignore = "needs a FIDO security key and util-linux (Linux) or system (macOS) script; run make fido-integration"]
#[trace("FR-084-AC-8")]
fn a_verify_required_fido_key_with_its_pin_reports_device_touch_and_pin() {
    on_live_key(
        VERIFY_REQUIRED_KEY,
        verify_required_key_reports_touch_and_pin,
    );
}

#[test]
#[ignore = "needs a FIDO security key and util-linux (Linux) or system (macOS) script; run make fido-integration"]
#[trace("FR-084-AC-8")]
fn a_no_touch_required_fido_key_reports_none() {
    on_live_key(NO_TOUCH_KEY, no_touch_required_key_reports_none);
}
