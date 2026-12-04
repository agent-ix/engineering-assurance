// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Process-boundary tests for `release-setup` and `release` (FR-093, FR-094)
//! against real git, a real `ix-flow` and fictional software ed25519 keys made
//! inside each test.

use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Output},
};

use ix_trace_rs::trace;
use serde_json::Value;

const OWNER: &str = "owner@example.test";
const BASELINE: &str = "baseline.md";
const TAG: &str = "v0.0.1";

struct Fixture {
    root: tempfile::TempDir,
}

impl Fixture {
    fn path(&self, name: &str) -> PathBuf {
        self.root.path().join(name)
    }

    fn repo(&self) -> PathBuf {
        self.path("repo")
    }

    fn key(&self) -> PathBuf {
        self.path("key")
    }
}

fn run(program: &str, directory: &Path, arguments: &[&str]) -> String {
    let output = Command::new(program)
        .args(arguments)
        .current_dir(directory)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .expect("program starts");
    assert!(
        output.status.success(),
        "{program} {arguments:?}: {output:?}"
    );
    String::from_utf8(output.stdout)
        .expect("utf-8")
        .trim()
        .to_owned()
}

fn git(repo: &Path, arguments: &[&str]) -> String {
    run("git", repo, arguments)
}

fn keygen(directory: &Path, name: &str) {
    run(
        "ssh-keygen",
        directory,
        &["-q", "-t", "ed25519", "-N", "", "-f", name],
    );
}

/// A repository with a committed Baseline, a configured identity and a key.
fn fixture(with_email: bool) -> Fixture {
    let root = tempfile::tempdir().expect("tempdir");
    let fixture = Fixture { root };
    keygen(fixture.root.path(), "key");
    let repo = fixture.repo();
    fs::create_dir(&repo).expect("repo");
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["config", "user.name", "Owner"]);
    if with_email {
        git(&repo, &["config", "user.email", OWNER]);
    }
    fs::write(repo.join("a.md"), "item\n").expect("item");
    fs::write(
        repo.join(BASELINE),
        "---\nid: BL-1\ntitle: B\ntype: Baseline\nname: Service\nitems:\n  - path: a.md\n    kind: spec_artifact\n---\n\nBaseline.\n",
    )
    .expect("baseline");
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "baseline"]);
    fixture
}

fn cli(repo: &Path, arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_engineering-assurance"))
        .args(arguments)
        .current_dir(repo)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .expect("command starts")
}

fn json(output: &Output) -> Value {
    serde_json::from_slice(&output.stdout).unwrap_or_else(|_| panic!("JSON line: {output:?}"))
}

fn skill_root() -> String {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("engineering_assurance/skills/assurance-onboarding")
        .canonicalize()
        .expect("skill")
        .display()
        .to_string()
}

fn setup(fixture: &Fixture) {
    let key = fixture.key();
    let output = cli(
        &fixture.repo(),
        &[
            "release-setup",
            "--reuse",
            "--key",
            &key.display().to_string(),
        ],
    );
    assert!(output.status.success(), "{output:?}");
    git(&fixture.repo(), &["add", ".engineering-assurance"]);
    git(
        &fixture.repo(),
        &["commit", "-q", "-m", "trust the release key"],
    );
}

fn release(fixture: &Fixture, extra: &[&str]) -> Output {
    let skill = skill_root();
    let mut arguments = vec![
        "release",
        TAG,
        "--baseline",
        BASELINE,
        "--skill-root",
        &skill,
    ];
    arguments.extend_from_slice(extra);
    cli(&fixture.repo(), &arguments)
}

fn refused(output: &Output, code: &str) {
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert_eq!(json(output)["code"], code, "{output:?}");
}

fn local_tags(repo: &Path) -> String {
    git(repo, &["tag", "--list"])
}

#[trace("FR-093-AC-1")]
#[test]
fn release_setup_reuses_a_key_lists_it_and_configures_git_idempotently() {
    let fixture = fixture(true);
    let key = fixture.key().display().to_string();
    let public = fs::read_to_string(fixture.path("key.pub")).expect("public key");
    let mut fields = public.split_whitespace();
    let expected = format!(
        "{OWNER} {} {}\n",
        fields.next().expect("type"),
        fields.next().expect("body")
    );

    let first = cli(
        &fixture.repo(),
        &["release-setup", "--reuse", "--key", &key],
    );
    assert!(first.status.success(), "{first:?}");
    let result = json(&first);
    assert_eq!(result["allowed_signers_change"], "added");
    assert_eq!(result["key_generated"], false);
    let signers = fixture
        .repo()
        .join(".engineering-assurance/allowed_signers");
    assert_eq!(fs::read_to_string(&signers).expect("signers"), expected);
    assert_eq!(
        git(&fixture.repo(), &["config", "--local", "gpg.format"]),
        "ssh"
    );
    assert_eq!(
        git(&fixture.repo(), &["config", "--local", "user.signingkey"]),
        key
    );

    let second = cli(
        &fixture.repo(),
        &["release-setup", "--reuse", "--key", &key],
    );
    assert!(second.status.success(), "{second:?}");
    assert_eq!(json(&second)["allowed_signers_change"], "present");
    assert_eq!(fs::read_to_string(&signers).expect("signers"), expected);
}

/// A stand-in `ssh-keygen` that records its arguments and writes a key pair.
const KEYGEN_STAND_IN: &str = r#"#!/bin/sh
d=${0%/*}
printf '%s\n' "$@" > "$d/argv"
echo run >> "$d/runs"
prev=
for a in "$@"; do
  [ "$prev" = "-f" ] && f=$a
  prev=$a
done
: > "$f"
echo "ssh-ed25519 AAAAFIXTUREKEY comment" > "$f.pub"
"#;

#[trace("FR-093-AC-2", "FR-093-CON-1")]
#[test]
fn release_setup_passes_any_key_type_to_ssh_keygen_unchanged() {
    let fixture = fixture(true);
    let bin = fixture.path("bin");
    fs::create_dir(&bin).expect("bin");
    let script = bin.join("ssh-keygen");
    fs::write(&script, KEYGEN_STAND_IN).expect("stand-in");
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).expect("mode");
    let path = std::env::join_paths(std::iter::once(bin.clone()).chain(std::env::split_paths(
        &std::env::var_os("PATH").expect("PATH"),
    )))
    .expect("PATH");
    let key = fixture.path("generated").display().to_string();
    let untouched = fixture.path("existing");
    fs::write(&untouched, "private key bytes\n").expect("existing key");
    let stamp = |path: &Path| {
        let metadata = fs::metadata(path).expect("metadata");
        (
            fs::read(path).expect("bytes"),
            metadata.modified().expect("mtime"),
        )
    };
    let before = stamp(&untouched);

    let output = Command::new(env!("CARGO_BIN_EXE_engineering-assurance"))
        .args(["release-setup", "--key-type", "pq-future-sk", "--key", &key])
        .current_dir(fixture.repo())
        .env("PATH", &path)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .expect("command starts");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(json(&output)["key_generated"], true);
    assert_eq!(
        fs::read_to_string(bin.join("argv")).expect("argv"),
        format!("-t\npq-future-sk\n-O\nresident\n-O\nverify-required\n-f\n{key}\n")
    );

    let again = Command::new(env!("CARGO_BIN_EXE_engineering-assurance"))
        .args(["release-setup", "--key-type", "pq-future-sk", "--key", &key])
        .current_dir(fixture.repo())
        .env("PATH", &path)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .expect("command starts");
    refused(&again, "release_setup_key_exists");
    let existing = untouched.display().to_string();
    let kept = Command::new(env!("CARGO_BIN_EXE_engineering-assurance"))
        .args([
            "release-setup",
            "--key-type",
            "pq-future-sk",
            "--key",
            &existing,
        ])
        .current_dir(fixture.repo())
        .env("PATH", &path)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .expect("command starts");
    refused(&kept, "release_setup_key_exists");
    assert_eq!(stamp(&untouched), before);
    assert_eq!(
        fs::read_to_string(bin.join("runs"))
            .expect("runs")
            .lines()
            .count(),
        1
    );
}

#[trace("FR-093-AC-3")]
#[test]
fn release_setup_refusals_change_nothing() {
    let fixture = fixture(true);
    let repo = fixture.repo();
    let missing = fixture.path("absent").display().to_string();
    refused(
        &cli(&repo, &["release-setup", "--reuse", "--key", &missing]),
        "release_setup_key_missing",
    );
    let key = fixture.key().display().to_string();
    refused(
        &cli(
            &repo,
            &[
                "release-setup",
                "--reuse",
                "--key",
                &key,
                "--principal",
                "a b",
            ],
        ),
        "release_setup_principal_invalid",
    );
    let bare = self::fixture(false);
    refused(
        &cli(
            &bare.repo(),
            &[
                "release-setup",
                "--reuse",
                "--key",
                &bare.key().display().to_string(),
            ],
        ),
        "release_setup_principal_missing",
    );
    for checked in [&repo, &bare.repo()] {
        assert!(!checked.join(".engineering-assurance").exists());
        let configured = Command::new("git")
            .args(["config", "--local", "gpg.format"])
            .current_dir(checked)
            .output()
            .expect("git");
        assert!(!configured.status.success());
    }
}

#[trace("FR-094-AC-1")]
#[test]
fn release_builds_a_one_parent_commit_and_a_verified_tag_without_moving_the_branch() {
    let fixture = fixture(true);
    setup(&fixture);
    let repo = fixture.repo();
    let head = git(&repo, &["rev-parse", "HEAD"]);

    let output = release(&fixture, &["--no-push"]);
    assert!(output.status.success(), "{output:?}");
    let result = json(&output);
    assert_eq!(result["status"], "released");
    assert_eq!(result["pushed"], false);
    assert_eq!(result["baseline_commit"], head);

    let release_commit = git(&repo, &["rev-parse", &format!("{TAG}^{{commit}}")]);
    assert_eq!(result["release_commit"], release_commit);
    assert_eq!(
        git(
            &repo,
            &["rev-list", "--parents", "-n", "1", &release_commit]
        ),
        format!("{release_commit} {head}")
    );
    assert_eq!(
        git(&repo, &["diff", "--name-status", &head, &release_commit]),
        format!("A\trelease/{TAG}.md\nA\trelease/{TAG}.snapshot.json")
    );
    assert_eq!(git(&repo, &["rev-parse", "HEAD"]), head);
    assert_eq!(git(&repo, &["rev-parse", "main"]), head);
    assert_eq!(git(&repo, &["status", "--porcelain"]), "");
    assert_eq!(git(&repo, &["cat-file", "-t", TAG]), "tag");
}

#[trace("FR-094-AC-2")]
#[test]
fn release_pushes_only_the_verified_tag() {
    let fixture = fixture(true);
    setup(&fixture);
    let repo = fixture.repo();
    let remote = fixture.path("remote.git");
    run(
        "git",
        fixture.root.path(),
        &["init", "-q", "--bare", "remote.git"],
    );
    git(
        &repo,
        &["remote", "add", "origin", &remote.display().to_string()],
    );
    // The person's own configuration must not widen the push.
    git(&repo, &["config", "push.followTags", "true"]);
    git(
        &repo,
        &["tag", "-a", "older", "-m", "an unpushed annotated tag"],
    );

    let output = release(&fixture, &[]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(json(&output)["pushed"], true);
    let refs = run("git", &remote, &["for-each-ref", "--format=%(refname)"]);
    assert_eq!(refs, format!("refs/tags/{TAG}"));
}

#[trace("FR-094-AC-3")]
#[test]
fn release_refuses_a_dirty_tree_an_existing_tag_and_an_unlisted_signer() {
    let fixture = fixture(true);
    setup(&fixture);
    let repo = fixture.repo();
    let remote = fixture.path("remote.git");
    run(
        "git",
        fixture.root.path(),
        &["init", "-q", "--bare", "remote.git"],
    );
    git(
        &repo,
        &["remote", "add", "origin", &remote.display().to_string()],
    );

    fs::write(repo.join("scratch.txt"), "untracked\n").expect("scratch");
    refused(
        &release(&fixture, &["--no-push"]),
        "release_working_tree_dirty",
    );
    fs::remove_file(repo.join("scratch.txt")).expect("remove");

    refused(
        &release(
            &fixture,
            &["--no-push", "--decision-owner", "other@example.test"],
        ),
        "release_signer_not_listed",
    );
    keygen(fixture.root.path(), "stranger");
    git(
        &repo,
        &[
            "config",
            "user.signingkey",
            &fixture.path("stranger").display().to_string(),
        ],
    );
    refused(
        &release(&fixture, &["--no-push"]),
        "release_signer_not_listed",
    );
    git(
        &repo,
        &[
            "config",
            "user.signingkey",
            &fixture.key().display().to_string(),
        ],
    );

    git(
        &repo,
        &["push", "-q", "origin", &format!("HEAD:refs/tags/{TAG}")],
    );
    refused(&release(&fixture, &[]), "release_tag_exists");
    assert_eq!(local_tags(&repo), "");
    git(&repo, &["tag", TAG]);
    refused(&release(&fixture, &["--no-push"]), "release_tag_exists");
    assert_eq!(
        run("git", &remote, &["for-each-ref", "--format=%(refname)"]),
        format!("refs/tags/{TAG}")
    );
}

#[trace("FR-094-AC-4")]
#[test]
fn release_removes_a_tag_that_does_not_verify_and_pushes_nothing() {
    let fixture = fixture(true);
    let repo = fixture.repo();
    let remote = fixture.path("remote.git");
    run(
        "git",
        fixture.root.path(),
        &["init", "-q", "--bare", "remote.git"],
    );
    git(
        &repo,
        &["remote", "add", "origin", &remote.display().to_string()],
    );
    let public = fs::read_to_string(fixture.path("key.pub")).expect("public key");
    let mut fields = public.split_whitespace();
    let line = format!(
        "{OWNER} namespaces=\"other\" {} {}\n",
        fields.next().expect("type"),
        fields.next().expect("body")
    );
    fs::create_dir_all(repo.join(".engineering-assurance")).expect("directory");
    fs::write(repo.join(".engineering-assurance/allowed_signers"), line).expect("signers");
    git(&repo, &["config", "gpg.format", "ssh"]);
    git(
        &repo,
        &[
            "config",
            "user.signingkey",
            &fixture.key().display().to_string(),
        ],
    );
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "restrict the key"]);

    refused(&release(&fixture, &[]), "release_not_verified");
    assert_eq!(local_tags(&repo), "");
    assert_eq!(
        run("git", &remote, &["for-each-ref", "--format=%(refname)"]),
        ""
    );
}

#[trace("FR-094-AC-5")]
#[test]
fn release_refuses_a_bad_tag_name_and_a_missing_baseline() {
    let fixture = fixture(true);
    setup(&fixture);
    let skill = skill_root();
    for name in ["a/b", "bad name", ".hidden"] {
        let output = cli(
            &fixture.repo(),
            &[
                "release",
                name,
                "--baseline",
                BASELINE,
                "--skill-root",
                &skill,
                "--no-push",
            ],
        );
        refused(&output, "release_tag_invalid");
    }
    let output = cli(
        &fixture.repo(),
        &[
            "release",
            TAG,
            "--baseline",
            "nope.md",
            "--skill-root",
            &skill,
            "--no-push",
        ],
    );
    let dashed = cli(
        &fixture.repo(),
        &[
            "release",
            "--baseline",
            BASELINE,
            "--skill-root",
            &skill,
            "--no-push",
            "--",
            "-v1",
        ],
    );
    refused(&dashed, "release_tag_invalid");
    refused(&output, "baseline_file_absent");
    assert_eq!(local_tags(&fixture.repo()), "");
}
