// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Process-boundary tests for `release-changes` (FR-102) on real repositories
//! generated inside each test.

use std::{
    ffi::OsStr,
    fs,
    io::Write,
    path::Path,
    process::{Command, Output, Stdio},
};

use ix_trace_rs::trace;
use serde_json::{Value, json};

const RUNS: &str = "spec/evidence/runs";

struct Repo {
    dir: tempfile::TempDir,
}

impl Repo {
    fn new() -> Self {
        let repo = Self {
            dir: tempfile::tempdir().expect("tempdir"),
        };
        repo.git(&["init", "-q", "-b", "main"]);
        repo
    }

    fn new_sha256() -> Self {
        let repo = Self {
            dir: tempfile::tempdir().expect("tempdir"),
        };
        repo.git(&["init", "-q", "-b", "main", "--object-format=sha256"]);
        repo
    }

    fn path(&self) -> &Path {
        self.dir.path()
    }

    fn git(&self, arguments: &[&str]) -> String {
        let output = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
            .args(["-c", "core.autocrlf=false"])
            .args(arguments)
            .current_dir(self.path())
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env_remove("GIT_DIR")
            .output()
            .expect("git must start");
        assert!(output.status.success(), "git {arguments:?}: {output:?}");
        String::from_utf8(output.stdout)
            .expect("utf-8")
            .trim_end()
            .to_owned()
    }

    fn write(&self, path: impl AsRef<Path>, content: &str) {
        let target = self.path().join(path);
        fs::create_dir_all(target.parent().expect("parent")).expect("directories");
        fs::write(target, content).expect("file");
    }

    /// Stages everything in the working tree and commits it.
    fn commit_all(&self) -> String {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "--allow-empty", "-m", "change"]);
        self.git(&["rev-parse", "HEAD"])
    }

    fn commit(&self, files: &[(&str, &str)]) -> String {
        for (path, content) in files {
            self.write(path, content);
        }
        self.commit_all()
    }

    fn tag(&self, name: &str, target: &str) {
        self.git(&["tag", "-a", "-m", "release", name, target]);
    }

    /// A baseline with `files`, and a release commit on its own branch, tagged
    /// `v1`, that adds a record, a snapshot and a change report. `main` stays
    /// at the baseline.
    fn release(&self, files: &[(&str, &str)]) -> (String, String) {
        let baseline = self.commit(files);
        self.git(&["checkout", "-q", "-b", "release-1"]);
        let release = self.commit(&[
            ("release/v1.md", "record of the first release\n"),
            ("release/v1.snapshot.json", "{\"snapshot\":1}\n"),
            ("release/v1.changes.md", "report of the first release\n"),
        ]);
        self.tag("v1", &release);
        self.git(&["checkout", "-q", "main"]);
        (baseline, release)
    }
}

fn request(repo: &Repo, baseline: &str) -> Value {
    json!({
        "protocol": "engineering-assurance.release-changes-request/v1",
        "repository": repo.path().display().to_string(),
        "baseline_commit": baseline,
        "previous_release_tag": "v1",
        "max_paths": 1000,
    })
}

fn run_with_path(request: &Value, path: Option<&Path>) -> Output {
    run_with_home(request, path, None)
}

/// Runs the request with `home` as the home and the configuration directory of
/// the user, when given.
fn run_with_home(request: &Value, path: Option<&Path>, home: Option<&Path>) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_engineering-assurance"));
    if let Some(home) = home {
        command.env("HOME", home).env("XDG_CONFIG_HOME", home);
    }
    command
        .args(["release-changes", "--request", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(path) = path {
        command.env("PATH", path);
    }
    let mut child = command.spawn().expect("the Cargo-built CLI must start");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(request.to_string().as_bytes())
        .expect("request");
    child.wait_with_output().expect("output")
}

/// The result of a request that must succeed.
fn listed(output: &Output) -> Value {
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let text = std::str::from_utf8(&output.stdout).expect("utf-8");
    assert!(
        text.ends_with('\n') && text.matches('\n').count() == 1,
        "{text:?}"
    );
    serde_json::from_str(text).expect("json line")
}

fn changes(repo: &Repo, baseline: &str) -> Value {
    listed(&run_with_path(&request(repo, baseline), None))
}

/// The error code of a request that must be refused with exit 2.
fn refused(output: &Output) -> String {
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let value: Value = serde_json::from_slice(&output.stdout).expect("error line");
    assert_eq!(value["protocol"], "engineering-assurance.error/v1");
    value["code"].as_str().expect("code").to_owned()
}

fn added(path: &str) -> Value {
    json!({ "path": path, "change": "added" })
}

fn modified(path: &str) -> Value {
    json!({ "path": path, "change": "modified" })
}

fn deleted(path: &str) -> Value {
    json!({ "path": path, "change": "deleted" })
}

/// Forty distinct lines, so that git can pair a renamed copy.
fn prose(word: &str) -> String {
    use std::fmt::Write as _;

    (0..40).fold(String::new(), |mut text, line| {
        writeln!(text, "{word} line {line}").expect("string write");
        text
    })
}

#[trace("FR-102-AC-1", "FR-049-AC-5")]
#[test]
fn lists_each_change_kind_and_the_run_records_with_only_git_on_the_path() {
    let repo = Repo::new();
    let moved = prose("moved");
    let previous_baseline = repo.commit(&[
        ("changed.txt", "one\n"),
        ("gone.txt", "gone\n"),
        ("kept.txt", "kept\n"),
        ("mode.sh", "true\n"),
        ("old/name.txt", &moved),
        ("type.txt", "a file\n"),
    ]);
    let release = repo.commit(&[("release/v1.md", "record\n")]);
    let key = repo.path().join(".git/key");
    let keygen = Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-f"])
        .arg(&key)
        .output()
        .expect("ssh-keygen must start");
    assert!(keygen.status.success(), "{keygen:?}");
    let signing_key = format!("user.signingkey={}", key.display());
    repo.git(&[
        "-c",
        "gpg.format=ssh",
        "-c",
        &signing_key,
        "tag",
        "-s",
        "-m",
        "release",
        "v1",
        &release,
    ]);

    repo.commit(&[("changed.txt", "two\n"), ("new.txt", "new\n")]);
    fs::create_dir_all(repo.path().join("new")).expect("directory");
    repo.git(&["mv", "old/name.txt", "new/name.txt"]);
    repo.git(&["update-index", "--chmod=+x", "mode.sh"]);
    let target = repo.git(&["rev-parse", "HEAD:kept.txt"]);
    repo.git(&[
        "update-index",
        "--cacheinfo",
        &format!("120000,{target},type.txt"),
    ]);
    let second = format!("{RUNS}/b/2.json");
    repo.write(&second, "{\"run\":2}\n");
    repo.git(&["add", "--", &second]);
    repo.git(&["commit", "-q", "-m", "second"]);
    repo.git(&["reset", "-q", "--hard"]);
    repo.git(&["rm", "-q", "gone.txt"]);
    let first = format!("{RUNS}/a/1.json");
    let baseline = repo.commit(&[(&first, "{\"run\":1}\n")]);

    // Only git is reachable, so no other tool supplies the result.
    let only_git = tempfile::tempdir().expect("directory");
    let git = std::env::split_paths(&std::env::var_os("PATH").expect("PATH"))
        .map(|directory| directory.join("git"))
        .find(|candidate| candidate.is_file())
        .expect("git on PATH");
    std::os::unix::fs::symlink(git, only_git.path().join("git")).expect("link");
    let result = listed(&run_with_path(
        &request(&repo, &baseline),
        Some(only_git.path()),
    ));

    assert_eq!(
        result,
        json!({
            "protocol": "engineering-assurance.release-changes/v1",
            "baseline_commit": baseline,
            "previous_release": { "tag": "v1", "commit": release },
            "previous_baseline_commit": previous_baseline,
            "changed_paths": [
                modified("changed.txt"),
                deleted("gone.txt"),
                modified("mode.sh"),
                added("new.txt"),
                { "path": "new/name.txt", "change": "renamed", "from": "old/name.txt" },
                added("release/v1.md"),
                added(&first),
                added(&second),
                modified("type.txt"),
            ],
            "truncated": false,
            "added_evidence_runs": [first, second],
        })
    );
}

#[trace("FR-102-AC-2")]
#[test]
fn files_of_the_previous_release_commit_follow_the_same_tree_difference() {
    let repo = Repo::new();
    let (_, release) = repo.release(&[("source.txt", "one\n")]);
    let apart = repo.commit(&[("source.txt", "two\n")]);
    assert_eq!(
        changes(&repo, &apart)["changed_paths"],
        json!([modified("source.txt")]),
        "a release commit off the branch contributes nothing"
    );

    repo.git(&["merge", "-q", "--no-ff", "-m", "merge", &release]);
    let merged = repo.git(&["rev-parse", "HEAD"]);
    let with = |release_files: &[&str]| {
        let mut expected: Vec<Value> = release_files.iter().map(|path| added(path)).collect();
        expected.push(modified("source.txt"));
        Value::from(expected)
    };
    let all = with(&[
        "release/v1.changes.md",
        "release/v1.md",
        "release/v1.snapshot.json",
    ]);
    assert_eq!(changes(&repo, &merged)["changed_paths"], all);

    let reused = repo.commit(&[
        ("release/v1.md", "edited record\n"),
        ("release/v1.snapshot.json", "now another document\n"),
    ]);
    assert_eq!(changes(&repo, &reused)["changed_paths"], all);

    repo.git(&["rm", "-q", "release/v1.snapshot.json"]);
    repo.git(&["mv", "release/v1.changes.md", "release/moved.md"]);
    let tidied = repo.commit_all();
    assert_eq!(
        changes(&repo, &tidied)["changed_paths"],
        with(&["release/moved.md", "release/v1.md"])
    );
}

#[trace("FR-102-AC-3")]
#[test]
fn only_runs_added_in_the_range_and_still_present_are_listed() {
    let repo = Repo::new();
    let (before, gone, kept, moved) = (
        format!("{RUNS}/before.json"),
        format!("{RUNS}/gone.json"),
        format!("{RUNS}/kept.json"),
        format!("{RUNS}/side.json"),
    );
    repo.release(&[(&before, "{\"run\":0}\n"), ("base.txt", "base\n")]);
    repo.commit(&[(&gone, "{\"run\":1}\n"), (&kept, "not even json\n")]);
    repo.git(&["rm", "-q", &gone]);
    repo.commit(&[(&before, "{\"run\":\"edited\"}\n")]);
    // A run merged from a side branch, and files that are not under the directory.
    repo.git(&["checkout", "-q", "-b", "side"]);
    repo.commit(&[(&moved, "{\"run\":3}\n")]);
    repo.git(&["checkout", "-q", "main"]);
    repo.commit(&[("spec/evidence/runs-old.json", "{}\n")]);
    repo.git(&["merge", "-q", "--no-ff", "-m", "merge", "side"]);
    let baseline = repo.git(&["rev-parse", "HEAD"]);

    let result = changes(&repo, &baseline);
    assert_eq!(result["added_evidence_runs"], json!([kept, moved]));

    let mut other = request(&repo, &baseline);
    other["evidence_runs_dir"] = json!("spec/");
    assert_eq!(
        listed(&run_with_path(&other, None))["added_evidence_runs"],
        json!(["spec/evidence/runs-old.json", kept, moved])
    );
    other["evidence_runs_dir"] = json!("spec/evidence/runs-old.json");
    assert_eq!(
        listed(&run_with_path(&other, None))["added_evidence_runs"],
        json!([]),
        "a file is not a directory of runs"
    );
}

#[trace("FR-102-AC-4")]
#[test]
fn max_paths_keeps_the_first_paths_in_byte_order() {
    let repo = Repo::new();
    repo.release(&[("base.txt", "base\n")]);
    let baseline = repo.commit(&[
        ("a/b.txt", "1\n"),
        ("a.txt", "2\n"),
        ("Z.txt", "3\n"),
        ("b.txt", "4\n"),
        ("c.txt", "5\n"),
    ]);
    let mut request = request(&repo, &baseline);
    request["max_paths"] = json!(2);
    let result = listed(&run_with_path(&request, None));
    assert_eq!(
        result["changed_paths"],
        json!([added("Z.txt"), added("a.txt")])
    );
    assert_eq!(result["truncated"], true);

    request["max_paths"] = json!(5);
    let result = listed(&run_with_path(&request, None));
    assert_eq!(result["changed_paths"].as_array().map(Vec::len), Some(5));
    assert_eq!(result["truncated"], false);
}

#[trace("FR-102-AC-5")]
#[test]
fn a_first_release_and_malformed_requests_are_refused_before_git() {
    let repo = Repo::new();
    let (baseline, _) = repo.release(&[("base.txt", "base\n")]);
    let nowhere = tempfile::tempdir().expect("empty directory");
    let code = |request: &Value| refused(&run_with_path(request, Some(nowhere.path())));
    let good = request(&repo, &baseline);
    assert_eq!(code(&good), "release_changes_git_failed");

    let mut first = good.clone();
    first["previous_release_tag"] = Value::Null;
    assert_eq!(
        code(&first),
        "release_changes_first_release_has_no_previous"
    );

    for (member, value) in [
        (
            "protocol",
            json!("engineering-assurance.release-changes/v1"),
        ),
        ("repository", json!("relative/repo")),
        ("baseline_commit", json!("main")),
        ("baseline_commit", json!(baseline[..12])),
        ("previous_release_tag", json!("-v1")),
        ("previous_release_tag", json!("v1^{commit}")),
        ("evidence_runs_dir", json!("../runs")),
        ("evidence_runs_dir", json!("/runs")),
        ("evidence_runs_dir", json!("runs/*")),
        ("max_paths", json!(0)),
        ("max_paths", json!(100_001)),
        ("max_paths", json!(-1)),
        ("max_paths", json!("10")),
        ("extra", json!(1)),
    ] {
        let mut bad = good.clone();
        bad[member] = value;
        assert_eq!(code(&bad), "release_changes_request_invalid", "{bad}");
    }
    for member in ["previous_release_tag", "max_paths"] {
        let mut bad = good.clone();
        bad.as_object_mut().expect("object").remove(member);
        assert_eq!(code(&bad), "release_changes_request_invalid", "{bad}");
    }
}

#[trace("FR-102-AC-5")]
#[test]
fn each_unusable_range_has_its_own_code() {
    let repo = Repo::new();
    let (previous_baseline, release) = repo.release(&[("base.txt", "base\n")]);
    let tip = repo.commit(&[("next.txt", "next\n")]);
    let code = |tag: &str, baseline: &str| {
        let mut request = request(&repo, baseline);
        request["previous_release_tag"] = json!(tag);
        refused(&run_with_path(&request, None))
    };

    repo.git(&["branch", "only-a-branch"]);
    for tag in ["missing", "only-a-branch"] {
        assert_eq!(code(tag, &tip), "release_changes_previous_tag_unknown");
    }
    assert_eq!(
        code("v1", &"0".repeat(40)),
        "release_changes_baseline_commit_unknown"
    );
    repo.tag("root", &previous_baseline);
    let blob = repo.git(&["rev-parse", "HEAD:base.txt"]);
    repo.tag("blob", &blob);
    for tag in ["root", "blob"] {
        assert_eq!(
            code(tag, &tip),
            "release_changes_previous_not_a_release_commit"
        );
    }

    repo.git(&["checkout", "-q", "--orphan", "unrelated"]);
    repo.commit(&[("base.txt", "other\n")]);
    let unrelated = repo.commit(&[("other-release.md", "record\n")]);
    repo.tag("unrelated", &unrelated);
    assert_eq!(
        code("unrelated", &tip),
        "release_changes_previous_not_ancestor"
    );

    // The previous baseline is reachable only through the merged side.
    repo.git(&["checkout", "-q", "-f", "main"]);
    repo.git(&["merge", "-q", "--no-ff", "-m", "merge", &release]);
    let merged = repo.git(&["rev-parse", "HEAD"]);
    repo.git(&["checkout", "-q", "-b", "after-release", &release]);
    let after = repo.commit(&[("after.txt", "after\n")]);
    repo.tag("after", &after);
    assert_eq!(
        code("after", &merged),
        "release_changes_previous_not_on_first_parent"
    );

    let holder = tempfile::tempdir().expect("directory");
    let shallow = holder.path().join("shallow");
    repo.git(&[
        "clone",
        "-q",
        "--depth",
        "1",
        &format!("file://{}", repo.path().display()),
        shallow.to_str().expect("utf-8"),
    ]);
    let mut request = request(&repo, &tip);
    request["repository"] = json!(shallow);
    assert_eq!(
        refused(&run_with_path(&request, None)),
        "release_changes_repository_shallow"
    );
}

#[trace("FR-102-AC-6")]
#[test]
fn nothing_is_written_and_neither_the_working_tree_nor_the_configuration_changes_the_result() {
    let repo = Repo::new();
    let unix = prose("moved");
    let nested = repo.commit(&[("nested.txt", "commit of another repository\n")]);
    let link = |commit: &str| {
        repo.git(&[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{commit},vendor"),
        ]);
    };
    link(&nested);
    repo.write("old.txt", &unix);
    repo.git(&["add", "old.txt"]);
    repo.git(&["commit", "-q", "-m", "baseline"]);
    repo.git(&["commit", "-q", "--allow-empty", "-m", "release"]);
    repo.tag("v1", "HEAD");
    repo.write("new.txt", &unix);
    repo.git(&["add", "new.txt"]);
    repo.git(&["rm", "-q", "old.txt"]);
    link(&repo.git(&["rev-parse", "HEAD"]));
    repo.git(&["commit", "-q", "-m", "next"]);
    let baseline = repo.git(&["rev-parse", "HEAD"]);

    let state = || {
        (
            repo.git(&["for-each-ref"]),
            repo.git(&["status", "--porcelain=v2", "--branch"]),
            fs::read(repo.path().join(".git/index")).expect("index"),
        )
    };
    let before = state();
    let first = run_with_path(&request(&repo, &baseline), None);
    assert_eq!(
        listed(&first)["changed_paths"],
        json!([
            { "path": "new.txt", "change": "renamed", "from": "old.txt" },
            modified("vendor"),
        ])
    );
    let second = run_with_path(&request(&repo, &baseline), None);
    assert_eq!(first.stdout, second.stdout);
    assert_eq!(state(), before);

    repo.write(".gitattributes", "*.txt binary\n");
    repo.write(
        ".gitmodules",
        "[submodule \"vendor\"]\n\tpath = vendor\n\turl = ./vendor\n\tignore = all\n",
    );
    repo.write("new.txt", "edited\n");
    for (name, value) in [
        ("diff.renames", "false"),
        ("diff.renameLimit", "1"),
        ("diff.ignoreSubmodules", "all"),
        ("submodule.vendor.ignore", "all"),
        ("diff.noprefix", "true"),
    ] {
        repo.git(&["config", name, value]);
    }
    let edited = run_with_path(&request(&repo, &baseline), None);
    assert_eq!(listed(&edited), listed(&first));
}

/// Forty lines that end in a carriage return, the same text as [`prose`]: git
/// pairs the two files as a rename only when it reads them as text.
fn crlf_prose(word: &str) -> String {
    prose(word).replace('\n', "\r\n")
}

#[trace("FR-102-AC-6")]
#[test]
fn no_gitattributes_of_the_working_tree_the_index_or_the_repository_apply() {
    let repo = Repo::new();
    repo.release(&[("old.txt", &prose("moved"))]);
    repo.git(&["mv", "old.txt", "new.txt"]);
    repo.write("new.txt", &crlf_prose("moved"));
    let baseline = repo.commit_all();
    let renamed = json!([{ "path": "new.txt", "change": "renamed", "from": "old.txt" }]);
    let first = changes(&repo, &baseline);
    assert_eq!(first["changed_paths"], renamed);

    let binary = "*.txt binary\n";
    repo.write(".gitattributes", binary);
    assert_eq!(
        changes(&repo, &baseline)["changed_paths"],
        renamed,
        "an uncommitted .gitattributes"
    );
    repo.git(&["add", ".gitattributes"]);
    assert_eq!(
        changes(&repo, &baseline)["changed_paths"],
        renamed,
        "a staged .gitattributes"
    );
    repo.git(&["rm", "-q", "--cached", ".gitattributes"]);
    fs::remove_file(repo.path().join(".gitattributes")).expect("remove");
    repo.write(".git/info/attributes", binary);
    assert_eq!(
        changes(&repo, &baseline)["changed_paths"],
        renamed,
        "the repository's own attributes"
    );

    // The attributes file of the user.
    fs::remove_file(repo.path().join(".git/info/attributes")).expect("remove");
    let home = tempfile::tempdir().expect("home");
    fs::create_dir_all(home.path().join("git")).expect("directory");
    fs::write(home.path().join("git/attributes"), binary).expect("attributes");
    assert_eq!(
        listed(&run_with_home(
            &request(&repo, &baseline),
            None,
            Some(home.path())
        ))["changed_paths"],
        renamed,
        "the attributes file of the user"
    );
}

#[trace("FR-102-AC-7")]
#[test]
fn a_reported_path_that_is_not_utf8_refuses_the_whole_result() {
    use std::os::unix::ffi::OsStrExt;

    let code = |repo: &Repo, baseline: &str| {
        let output = run_with_path(&request(repo, baseline), None);
        let code = refused(&output);
        assert!(
            !String::from_utf8_lossy(&output.stdout).contains("changed_paths"),
            "{output:?}"
        );
        code
    };
    let name = OsStr::from_bytes(b"z\xff.txt");

    let changed = Repo::new();
    changed.release(&[("base.txt", "base\n")]);
    changed.write(name, "content\n");
    changed.write("a.txt", "content\n");
    let baseline = changed.commit_all();
    assert_eq!(
        code(&changed, &baseline),
        "release_changes_path_unrepresentable"
    );
    let mut bounded = request(&changed, &baseline);
    bounded["max_paths"] = json!(1);
    assert_eq!(
        listed(&run_with_path(&bounded, None))["changed_paths"],
        json!([added("a.txt")]),
        "the path is beyond the reported ones"
    );

    let renamed = Repo::new();
    renamed.write(name, &prose("moved"));
    renamed.release(&[("base.txt", "base\n")]);
    fs::rename(renamed.path().join(name), renamed.path().join("moved.txt")).expect("rename");
    let baseline = renamed.commit_all();
    assert_eq!(
        code(&renamed, &baseline),
        "release_changes_path_unrepresentable"
    );

    // The changed path is beyond the reported ones, the run record is not.
    let run = Repo::new();
    run.release(&[("base.txt", "base\n")]);
    run.write(Path::new(RUNS).join(name), "{}\n");
    run.write("a.txt", "content\n");
    let baseline = run.commit_all();
    let mut bounded = request(&run, &baseline);
    bounded["max_paths"] = json!(1);
    assert_eq!(
        refused(&run_with_path(&bounded, None)),
        "release_changes_path_unrepresentable"
    );
}

#[trace("FR-102-AC-8")]
#[test]
fn replace_refs_and_grafts_change_neither_list() {
    let repo = Repo::new();
    let (previous_baseline, _) = repo.release(&[("base.txt", "base\n")]);
    let run = format!("{RUNS}/run.json");
    let middle = repo.commit(&[(&run, "{}\n")]);
    let baseline = repo.commit(&[("next.txt", "next\n")]);
    let before = run_with_path(&request(&repo, &baseline), None);
    assert_eq!(
        listed(&before)["changed_paths"],
        json!([added("next.txt"), added(&run)])
    );
    assert_eq!(listed(&before)["added_evidence_runs"], json!([run]));

    let tree = repo.git(&["rev-parse", &format!("{previous_baseline}^{{tree}}")]);
    let forged = repo.git(&["commit-tree", &tree, "-p", &middle, "-m", "forged"]);
    repo.git(&["replace", &baseline, &forged]);
    assert_eq!(repo.git(&["rev-parse", "main^{tree}"]), tree);
    fs::create_dir_all(repo.path().join(".git/info")).expect("directory");
    // Honoured, this graft leaves the baseline without a parent, so the
    // previous baseline would not be its ancestor and the request would be refused.
    repo.write(".git/info/grafts", &format!("{baseline}\n"));

    let after = run_with_path(&request(&repo, &baseline), None);
    assert_eq!(listed(&after), listed(&before));
}

#[trace("FR-102-AC-1", "FR-102-AC-6")]
#[test]
fn a_sha256_repository_lists_its_changes_a_rename_and_an_added_run_record() {
    let repo = Repo::new_sha256();
    repo.release(&[("changed.txt", "one\n"), ("old.txt", &prose("moved"))]);
    repo.git(&["mv", "old.txt", "new.txt"]);
    repo.write("changed.txt", "two\n");
    let run = format!("{RUNS}/a/1.json");
    let baseline = repo.commit(&[(&run, "{\"run\":1}\n")]);
    assert_eq!(baseline.len(), 64);
    let result = changes(&repo, &baseline);
    assert_eq!(
        result["changed_paths"],
        json!([
            modified("changed.txt"),
            { "path": "new.txt", "change": "renamed", "from": "old.txt" },
            added(&run),
        ])
    );
    assert_eq!(result["added_evidence_runs"], json!([run]));
}
