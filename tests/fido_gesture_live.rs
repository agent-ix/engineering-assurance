// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Hardware tests of the signing gesture with a real FIDO security key
//! (FR-084-AC-8, FR-086-AC-7). Each test is ignored in a normal run; `make
//! fido-integration` runs them with a key plugged in. A key path comes from an
//! environment variable; when it is unset the test fails with "not executed",
//! so a missing device is never counted as a pass.
//!
//! Signing prompts for a touch and, for a verify-required key, a PIN, so each
//! scenario re-runs the test binary as the session leader of a pseudo-terminal
//! made by `script`, wired to the caller's terminal.

use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use ix_trace_rs::trace;
use serde_json::{Value, json};

const CHILD_MARKER: &str = "EA_FIDO_PTY_CHILD";
const PLAIN_KEY: &str = "EA_FIDO_KEY";
const VERIFY_REQUIRED_KEY: &str = "EA_FIDO_VERIFY_REQUIRED_KEY";
const NO_TOUCH_KEY: &str = "EA_FIDO_NO_TOUCH_KEY";
const RECORD_ID: &str = "change-record-17";
const DIGEST: &str = "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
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

/// The pseudo-terminal wrapper `script` offers on this host.
enum Script {
    /// util-linux: `script -q -e -c '<command line>' /dev/null`.
    UtilLinux,
    /// BSD (macOS): `script -q /dev/null <command> <args>...`; the child's exit
    /// status is `script`'s.
    #[cfg(target_os = "macos")]
    Bsd,
}

/// Finds the usable `script`, or fails early with "not executed" when neither
/// util-linux's (`--return`, `--command`) nor the macOS system one is present.
fn require_script() -> Script {
    let help = Command::new("/usr/bin/script")
        .arg("--help")
        .output()
        .expect("not executed: /usr/bin/script missing; this lane needs util-linux `script` (Linux) or the system `script` (macOS)");
    let text = String::from_utf8_lossy(&help.stdout);
    if text.contains("--return") && text.contains("--command") {
        return Script::UtilLinux;
    }
    bsd_script()
}

/// The macOS system `script`.
#[cfg(target_os = "macos")]
fn bsd_script() -> Script {
    Script::Bsd
}

/// No usable `script` off macOS: a loud "not executed", never a pass.
#[cfg(not(target_os = "macos"))]
fn bsd_script() -> Script {
    panic!(
        "not executed: `script` lacks -e/-c; this lane needs util-linux `script` (Linux) or the system `script` (macOS)"
    )
}

/// The `script` invocation that runs `exe --exact name ...` under a
/// pseudo-terminal.
fn pty_command(script: &Script, exe: &Path, name: &str) -> Command {
    const FLAGS: [&str; 3] = ["--include-ignored", "--nocapture", "--test-threads=1"];
    let mut command = Command::new("/usr/bin/script");
    match script {
        Script::UtilLinux => {
            command
                .args(["-q", "-e", "-c"])
                .arg(format!(
                    "'{}' --exact {name} {}",
                    exe.display(),
                    FLAGS.join(" ")
                ))
                .arg("/dev/null");
        }
        #[cfg(target_os = "macos")]
        Script::Bsd => {
            command
                .args(["-q", "/dev/null"])
                .arg(exe)
                .args(["--exact", name])
                .args(FLAGS);
        }
    }
    command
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
    let script = require_script();
    let name = std::thread::current()
        .name()
        .expect("libtest names the test thread")
        .to_owned();
    let work = tempfile::tempdir().expect("sentinel dir");
    let sentinel = work.path().join("done");
    let status = pty_command(
        &script,
        &std::env::current_exe().expect("test binary"),
        &name,
    )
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
    let (code, value) = cli_raw(subcommand, directory, global, request);
    assert_eq!(code, Some(0), "{value}");
    value
}

/// As [`cli`], returning the exit code and the result line, `null` when the
/// output is not JSON, without judging either.
fn cli_raw(
    subcommand: &str,
    directory: &Path,
    global: &Path,
    request: &Value,
) -> (Option<i32>, Value) {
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
    (
        output.status.code(),
        serde_json::from_slice(&output.stdout).unwrap_or(Value::Null),
    )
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

fn approval_with_a_touched_key_is_approved_and_evidenced(key: &Path) {
    let root = tempfile::tempdir().expect("tempdir");
    let (repo, allowed) = repository(root.path(), key);
    let global = root.path().join("gitconfig");
    fs::write(
        &global,
        format!(
            "[user]\n\tname = t\n\temail = t@example.test\n[gpg]\n\tformat = ssh\n[user]\n\tsigningkey = {}\n",
            key.display()
        ),
    )
    .expect("global config");
    let record = root.path().join("record.json");
    fs::write(
        &record,
        json!({
            "schema_version": 2,
            "record_type": "change_assurance",
            "record_id": RECORD_ID,
            "revision": 1,
            "subject": {"repository": "example", "base_revision": "main"},
            "review_workflow": {
                "run_id": "run-1",
                "decision_event_kind": "change_assurance.review_decided",
                "signed_approval": {"required": false},
            },
        })
        .to_string(),
    )
    .expect("record");
    println!("Touch the key when it blinks.");
    let (_, created) = cli_raw(
        "approval-tag",
        &repo,
        &global,
        &json!({
            "protocol": "engineering-assurance.approval-tag-request/v1",
            "repository": repo.display().to_string(),
            "tag": "approve-17",
            "record": record.display().to_string(),
            "record_id": RECORD_ID,
            "record_digest": DIGEST,
            "meaning": "reviewed",
            "gesture": "device_touch",
        }),
    );
    assert!(
        created["status"] == "created",
        "not executed: no FIDO device responded; approval-tag: {created}"
    );
    let approval = cli(
        "approval-verify",
        &repo,
        &global,
        &json!({
            "protocol": "engineering-assurance.approval-verify-request/v1",
            "repository": repo.display().to_string(),
            "tag": "approve-17",
            "record_id": RECORD_ID,
            "record_digest": DIGEST,
            "allowed_signers": allowed.display().to_string(),
        }),
    );
    assert_eq!(approval["status"], "approved", "{approval}");
    assert_eq!(approval["gesture"], json!({"declared": "device_touch"}));
    assert_eq!(
        approval["signature"]["gesture"],
        json!({"evidenced": "device_touch"})
    );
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

#[test]
#[ignore = "needs a FIDO security key and util-linux (Linux) or system (macOS) script; run make fido-integration"]
#[trace("FR-086-AC-7")]
fn an_approval_tag_signed_with_a_touched_fido_key_is_evidenced_as_device_touch() {
    on_live_key(
        PLAIN_KEY,
        approval_with_a_touched_key_is_approved_and_evidenced,
    );
}
