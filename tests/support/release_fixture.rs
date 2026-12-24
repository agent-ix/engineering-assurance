// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! A repository with a release record and signed release tags for the tests of
//! `release-verify` (FR-047). It uses no library code and no source path, so a
//! shipped test can use it (FR-118).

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

pub const REQUEST_PROTOCOL: &str = "engineering-assurance.release-verify-request/v1";

pub const RESULT_PROTOCOL: &str = "engineering-assurance.release-verify-result/v1";

pub const ALICE: &str = "alice@example.test";

pub const RECORD_PATH: &str = "release/REL-1.md";

pub const SNAPSHOT_PATH: &str = "release/snapshot.json";

pub const FILES: [(&str, &str); 3] = [
    ("spec/a.md", "spec a\n"),
    ("soup/s.md", "soup s\n"),
    ("evidence/e.txt", "evidence e\n"),
];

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
    String::from_utf8(run_program("git", repo, &refs, None))
        .expect("utf-8")
        .trim_end()
        .to_owned()
}

/// An empty repository, keys `a`, `b` and `m`, and an allowed-signers file
/// mapping `a` to alice and `m` to mallory (key `b` is unlisted).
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
    Fixture { dir }
}

/// Writes `files` into the working tree, stages exactly those paths and
/// commits them on the current branch. Returns the new commit.
pub fn commit_files(fixture: &Fixture, files: &[(&str, &str)], message: &str) -> String {
    let repo = fixture.repo();
    for (path, content) in files {
        let target = repo.join(path);
        fs::create_dir_all(target.parent().expect("parent")).expect("directories");
        fs::write(target, content).expect("file");
        git(&repo, None, &["add", "--", path]);
    }
    git(&repo, None, &["commit", "-q", "-m", message]);
    head(fixture)
}

pub fn head(fixture: &Fixture) -> String {
    git(&fixture.repo(), None, &["rev-parse", "HEAD"])
}

/// Commits three files and the `extra` ones; returns the baseline commit.
pub fn commit_baseline(fixture: &Fixture, extra: &[(&str, &str)]) -> String {
    let mut files: Vec<(&str, &str)> = FILES.to_vec();
    files.extend_from_slice(extra);
    commit_files(fixture, &files, "baseline")
}

pub fn record_text(baseline_commit: &str, snapshot_path: &str, owner: &str) -> String {
    format!(
        "---\nid: REL-1\ntitle: Release one\ntype: Release\nname: Release one\n\
         baseline_commit: \"{baseline_commit}\"\n\
         snapshot_path: {snapshot_path}\ndecision_owner: {owner}\n\
         accepted_anomalies:\n  - minor cosmetic defect\n---\n\nThe release record.\n"
    )
}

/// What a release commit holds.
pub struct Release {
    pub record: String,
    pub snapshot_path: String,
    pub snapshot: Option<String>,
    pub extra: Vec<(String, String)>,
}

impl Release {
    pub fn standard(baseline: &str) -> Self {
        Self {
            record: record_text(baseline, SNAPSHOT_PATH, ALICE),
            snapshot_path: SNAPSHOT_PATH.to_owned(),
            snapshot: Some("{\"evidence\":\"snapshot\"}\n".to_owned()),
            extra: Vec::new(),
        }
    }

    pub fn declare_sbom(&mut self, artifact: &Value) {
        self.record = self.record.replacen(
            "accepted_anomalies:",
            &format!("sbom_artifact: {artifact}\naccepted_anomalies:"),
            1,
        );
    }

    /// Commits the release on the current branch; returns the commit.
    pub fn commit(&self, fixture: &Fixture) -> String {
        let mut files: Vec<(&str, &str)> = vec![(RECORD_PATH, self.record.as_str())];
        if let Some(snapshot) = &self.snapshot {
            files.push((self.snapshot_path.as_str(), snapshot.as_str()));
        }
        for (path, content) in &self.extra {
            files.push((path.as_str(), content.as_str()));
        }
        commit_files(fixture, &files, "release")
    }
}

/// The `git-blob:` digest of the record at `commit`.
pub fn digest_at(fixture: &Fixture, commit: &str) -> String {
    let id = git(
        &fixture.repo(),
        None,
        &["rev-parse", &format!("{commit}:{RECORD_PATH}")],
    );
    format!("git-blob:{id}")
}

pub fn message(digest: &str) -> String {
    format!(
        "Release one\n\nApproved-Record-Id: REL-1\nApproved-Record-Digest: {digest}\n\
         Signed-off-meaning: approved for release"
    )
}

pub fn sign(fixture: &Fixture, key: &str, name: &str, commit: &str, message: &str) {
    let public = fixture.public(key);
    git(
        &fixture.repo(),
        Some(public.to_str().expect("utf-8")),
        &["tag", "-s", "-m", message, name, commit],
    );
}

/// Baseline, release commit and a tag signed by alice: the valid release.
pub fn standard(fixture: &Fixture) -> (String, String) {
    let baseline = commit_baseline(fixture, &[]);
    let release = Release::standard(&baseline).commit(fixture);
    let digest = digest_at(fixture, &release);
    sign(fixture, "a", "v1", &release, &message(&digest));
    (baseline, release)
}

pub fn request(fixture: &Fixture, tag: &str) -> Value {
    json!({
        "protocol": REQUEST_PROTOCOL,
        "repository": fixture.repo().display().to_string(),
        "tag": tag,
        "record_path": RECORD_PATH,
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
    let output = run_command("release-verify", request.to_string().as_bytes(), path);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let text = std::str::from_utf8(&output.stdout).expect("utf-8");
    assert!(
        text.ends_with('\n') && text.matches('\n').count() == 1,
        "{text:?}"
    );
    let value: Value = serde_json::from_str(text).expect("json line");
    assert_eq!(value["protocol"], RESULT_PROTOCOL);
    producer_shape::assert_producer_shape(&value);
    if let Some(approval) = value.get("approval") {
        for member in [
            "ea_version",
            "ea_source_revision",
            "generated_at",
            "generated_at_source",
        ] {
            assert_eq!(approval[member], value[member], "{member}: {value}");
        }
    }
    value
}

pub fn reasons(result: &Value) -> Vec<String> {
    result["reasons"]
        .as_array()
        .expect("reasons")
        .iter()
        .map(|reason| reason.as_str().expect("reason text").to_owned())
        .collect()
}

/// Asserts `not_released` with exactly the listed reasons.
pub fn assert_not_released(result: &Value, expected: &[&str]) {
    assert_eq!(result["status"], "not_released", "{result}");
    assert_eq!(reasons(result), expected, "{result}");
    for member in [
        "release",
        "release_commit",
        "baseline_commit",
        "approver",
        "meaning",
        "signed_at",
    ] {
        assert!(result.get(member).is_none(), "{member}: {result}");
    }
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

pub fn verdict(fixture: &Fixture, tag: &str) -> Value {
    result_on(&request(fixture, tag), None)
}
