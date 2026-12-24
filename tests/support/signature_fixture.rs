// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! A signed repository for the tests of `signature-verify` (FR-036). It uses no
//! library code and no source path, so a shipped test can use it (FR-118).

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

    /// Fingerprint of `key` as `ssh-keygen` prints it.
    pub fn fingerprint(&self, key: &str) -> String {
        let output = Command::new("ssh-keygen")
            .arg("-lf")
            .arg(self.public(key))
            .output()
            .expect("ssh-keygen must start");
        let text = String::from_utf8(output.stdout).expect("utf-8");
        text.split_whitespace()
            .nth(1)
            .expect("fingerprint")
            .to_owned()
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

/// A repository, keys `a` and `b`, and an allowed-signers file naming only `a`.
pub fn fixture() -> Fixture {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    for key in ["a", "b"] {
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
    let public = fs::read_to_string(root.join("a.pub")).expect("public key");
    fs::write(
        root.join("allowed_signers"),
        format!("signer@example.invalid {public}"),
    )
    .expect("allowed signers");
    let repo = root.join("repo");
    fs::create_dir(&repo).expect("repo dir");
    git(&repo, None, &["init", "-q", "-b", "main"]);
    fs::write(repo.join("file"), "content\n").expect("file");
    git(&repo, None, &["add", "file"]);
    Fixture { dir }
}

pub fn signed_commit(fixture: &Fixture, key: &str, message: &str) -> String {
    let public = fixture.public(key);
    let repo = fixture.repo();
    git(
        &repo,
        Some(public.to_str().expect("utf-8")),
        &["commit", "-q", "-S", "--allow-empty", "-m", message],
    );
    git(&repo, None, &["rev-parse", "HEAD"]).trim().to_owned()
}

pub fn plain_commit(fixture: &Fixture, message: &str) -> String {
    let repo = fixture.repo();
    git(
        &repo,
        None,
        &["commit", "-q", "--allow-empty", "-m", message],
    );
    git(&repo, None, &["rev-parse", "HEAD"]).trim().to_owned()
}

pub fn signed_tag(fixture: &Fixture, key: &str, name: &str) {
    let public = fixture.public(key);
    git(
        &fixture.repo(),
        Some(public.to_str().expect("utf-8")),
        &["tag", "-s", "-m", "tag message", name],
    );
}

/// Rewrites an object's bytes with `edit` and stores the result. A rewritten
/// tag gets a separate ref so the original fixture remains available as a control.
pub fn rewrite(
    fixture: &Fixture,
    kind: &str,
    revision: &str,
    edit: impl Fn(&str) -> String,
) -> String {
    let repo = fixture.repo();
    let object = git(&repo, None, &["cat-file", kind, revision]);
    let edited = edit(&object);
    let id = run_program(
        "git",
        &repo,
        &["hash-object", "--literally", "-t", kind, "-w", "--stdin"],
        Some(edited.as_bytes()),
    );
    let id = String::from_utf8(id).expect("utf-8").trim().to_owned();
    if kind == "tag" {
        let ref_name = revision.strip_prefix("refs/tags/").unwrap_or(revision);
        let rewritten_ref = format!("refs/tags/{ref_name}-rewritten");
        git(&repo, None, &["update-ref", &rewritten_ref, &id]);
        rewritten_ref
    } else {
        id
    }
}

pub fn request(fixture: &Fixture, revision: &str, kind: &str) -> Value {
    json!({
        "protocol": "engineering-assurance.signature-verify-request/v1",
        "repository": fixture.repo().display().to_string(),
        "revision": revision,
        "kind": kind,
        "allowed_signers": fixture.allowed().display().to_string(),
    })
}

pub fn run_with(body: &[u8], path: Option<&Path>) -> Output {
    run_with_temp(body, path, None)
}

pub fn run_with_temp(body: &[u8], path: Option<&Path>, temp: Option<&Path>) -> Output {
    let mut command = Command::new(installed_program::path());
    command
        .args(["signature-verify", "--request", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(path) = path {
        command.env("PATH", path);
    }
    if let Some(temp) = temp {
        command.env("TMPDIR", temp);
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
pub fn verdict_with(request: &Value, path: Option<&Path>) -> Value {
    let output = run_with(request.to_string().as_bytes(), path);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let text = std::str::from_utf8(&output.stdout).expect("utf-8");
    assert!(
        text.ends_with('\n') && text.matches('\n').count() == 1,
        "{text:?}"
    );
    let value: Value = serde_json::from_str(text).expect("json line");
    assert_eq!(
        value["protocol"],
        "engineering-assurance.signature-verify-result/v1"
    );
    producer_shape::assert_producer_shape(&value);
    value
}

pub fn status(fixture: &Fixture, revision: &str, kind: &str) -> Value {
    verdict_with(&request(fixture, revision, kind), None)
}
