// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! A repository with keys and signed tags for the tests of `approval-verify`
//! (FR-041). It uses no library code and no source path, so a shipped test can
//! use it (FR-118).

#![allow(dead_code, reason = "each test target uses the part it needs")]

use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

use serde_json::{Value, json};

#[path = "installed_program.rs"]
pub mod installed_program;
#[path = "producer_shape.rs"]
#[allow(
    clippy::duplicate_mod,
    reason = "a test target may also use producer_identity, which reads the same file"
)]
mod producer_shape;

pub const RECORD_ID: &str = "change-record-17";
pub const DIGEST: &str = "sha256:0123456789abcdef";
pub const REQUEST_PROTOCOL: &str = "engineering-assurance.approval-verify-request/v1";
pub const RESULT_PROTOCOL: &str = "engineering-assurance.approval-verify-result/v1";
pub const ALICE: &str = "alice@example.test";

pub struct Fixture {
    dir: tempfile::TempDir,
}

impl Fixture {
    pub fn root(&self) -> &Path {
        self.dir.path()
    }

    pub fn repo(&self) -> PathBuf {
        self.root().join("repo")
    }

    pub fn allowed(&self) -> PathBuf {
        self.root().join("allowed_signers")
    }

    pub fn public(&self, key: &str) -> PathBuf {
        self.root().join(format!("{key}.pub"))
    }
}

pub fn run_program(
    program: &str,
    directory: &Path,
    arguments: &[&str],
    input: Option<&[u8]>,
) -> Vec<u8> {
    let mut child = Command::new(program)
        .args(arguments)
        .current_dir(directory)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env_remove("GIT_DIR")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("program must start");
    let mut stdin = child.stdin.take().expect("stdin");
    if let Some(input) = input {
        stdin.write_all(input).expect("input");
    }
    drop(stdin);
    let output = child.wait_with_output().expect("output");
    assert!(
        output.status.success(),
        "{program} {arguments:?}: {output:?}"
    );
    output.stdout
}

pub fn git(repo: &Path, key: Option<&str>, arguments: &[&str]) -> String {
    let mut all: Vec<String> = ["-c", "user.name=t", "-c", "user.email=t@example.invalid"]
        .map(str::to_owned)
        .to_vec();
    if let Some(key) = key {
        all.extend([
            "-c".to_owned(),
            "gpg.format=ssh".to_owned(),
            "-c".to_owned(),
            format!("user.signingkey={key}"),
        ]);
    }
    all.extend(arguments.iter().map(|a| (*a).to_owned()));
    let refs: Vec<&str> = all.iter().map(String::as_str).collect();
    String::from_utf8(run_program("git", repo, &refs, None)).expect("utf-8")
}

/// A repository with one commit, keys `a`, `b` and `m`, and an allowed-signers
/// file mapping `a` to alice and `m` to mallory (key `b` is unlisted).
pub fn fixture() -> Fixture {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    for key in ["a", "b", "m"] {
        let path = root.join(key);
        run_program(
            "ssh-keygen",
            root,
            &[
                "-q",
                "-t",
                "ed25519",
                "-N",
                "",
                "-C",
                key,
                "-f",
                path.to_str().expect("utf-8"),
            ],
            None,
        );
    }
    let public = |key: &str| fs::read_to_string(root.join(format!("{key}.pub"))).expect("key");
    fs::write(
        root.join("allowed_signers"),
        format!(
            "{ALICE} {}mallory@example.test {}",
            public("a"),
            public("m")
        ),
    )
    .expect("allowed signers");
    let repo = root.join("repo");
    fs::create_dir(&repo).expect("repo dir");
    git(&repo, None, &["init", "-q", "-b", "main"]);
    git(
        &repo,
        None,
        &["commit", "-q", "--allow-empty", "-m", "base"],
    );
    Fixture { dir }
}

/// The message of an approval: a subject, then the given trailer lines.
pub fn approval(trailers: &[&str]) -> String {
    format!("Approve the change\n\n{}", trailers.join("\n"))
}

pub fn full_trailers() -> Vec<String> {
    vec![
        format!("Approved-Record-Id: {RECORD_ID}"),
        format!("Approved-Record-Digest: {DIGEST}"),
        "Signed-off-meaning: reviewed".to_owned(),
    ]
}

pub fn good_message() -> String {
    let lines = full_trailers();
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    approval(&refs)
}

pub fn signed_tag(fixture: &Fixture, key: &str, name: &str, message: &str) {
    let public = fixture.public(key);
    git(
        &fixture.repo(),
        Some(public.to_str().expect("utf-8")),
        &["tag", "-s", "-m", message, name],
    );
}

pub fn request(fixture: &Fixture, tag: &str) -> Value {
    json!({
        "protocol": REQUEST_PROTOCOL,
        "repository": fixture.repo().display().to_string(),
        "tag": tag,
        "record_id": RECORD_ID,
        "record_digest": DIGEST,
        "allowed_signers": fixture.allowed().display().to_string(),
    })
}

pub fn run_command(subcommand: &str, body: &[u8], path: Option<&Path>) -> Output {
    let mut command = Command::new(installed_program::path());
    command
        .args([subcommand, "--request", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(path) = path {
        command.env("PATH", path);
    }
    let mut child = command.spawn().expect("the program under test must start");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(body)
        .expect("request");
    child.wait_with_output().expect("output")
}

/// The result of a request: exit 0, one JSON line, the result protocol.
pub fn result_on(request: &Value, path: Option<&Path>) -> Value {
    let output = run_command("approval-verify", request.to_string().as_bytes(), path);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let text = std::str::from_utf8(&output.stdout).expect("utf-8");
    assert!(
        text.ends_with('\n') && text.matches('\n').count() == 1,
        "{text:?}"
    );
    let value: Value = serde_json::from_str(text).expect("json line");
    assert_eq!(value["protocol"], RESULT_PROTOCOL);
    producer_shape::assert_producer_shape(&value);
    for member in [
        "ea_version",
        "ea_source_revision",
        "generated_at",
        "generated_at_source",
    ] {
        assert!(
            value["signature"].get(member).is_none(),
            "{member}: {value}"
        );
    }
    value
}

pub fn result(request: &Value) -> Value {
    result_on(request, None)
}

pub fn status(fixture: &Fixture, tag: &str) -> Value {
    result(&request(fixture, tag))
}

/// Rewrites a tag object's bytes with `edit` and points the tag name at it.
pub fn rewrite_tag(fixture: &Fixture, name: &str, edit: impl Fn(&str) -> String) {
    let repo = fixture.repo();
    let object = git(&repo, None, &["cat-file", "tag", name]);
    let id = run_program(
        "git",
        &repo,
        &["hash-object", "-t", "tag", "-w", "--stdin"],
        Some(edit(&object).as_bytes()),
    );
    let id = String::from_utf8(id).expect("utf-8");
    git(
        &repo,
        None,
        &["update-ref", &format!("refs/tags/{name}"), id.trim()],
    );
}
