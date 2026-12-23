// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! `agent-step-report` and the workflow steps that use it (FR-104): the shell of
//! `agent-step.yml` runs against a local remote and a stand-in for `gh`.

#![cfg(unix)]

use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::{Path, PathBuf},
    process::{Command, Output},
};

use engineering_assurance::structured_yaml::parse_unambiguous_yaml_json;
use ix_trace_rs::trace;
use serde_json::Value;

const EA: &str = env!("CARGO_BIN_EXE_engineering-assurance");
const RECORD: &str = "spec/anomalies/AN-001-fictional.md";
const OPEN_RECORD: &str = "---\nid: AN-001\ntitle: \"Fictional anomaly\"\ntype: Anomaly\nstatus: open\n---\n# Fictional anomaly\n\nText.\n";
const CLOSED_RECORD: &str = "---\nid: AN-001\ntitle: \"Fictional anomaly\"\ntype: Anomaly\nstatus: closed\napproved_by: J. Reviewer\nsigned_at: 2026-12-22\n---\n# Fictional anomaly\n\nText.\n";

/// The script of one step of `agent-step.yml`.
fn step(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(".github/workflows/agent-step.yml");
    let workflow =
        parse_unambiguous_yaml_json(&fs::read(path).expect("workflow")).expect("workflow YAML");
    workflow["jobs"]["agent-step"]["steps"]
        .as_array()
        .expect("steps")
        .iter()
        .find(|step| step["name"] == name)
        .and_then(|step| step["run"].as_str())
        .unwrap_or_else(|| panic!("no script in step {name}"))
        .to_owned()
}

/// A repository of a caller with a remote, at the base commit.
struct Caller {
    directory: tempfile::TempDir,
    base: String,
}

impl Caller {
    fn new() -> Self {
        let mut caller = Self {
            directory: tempfile::tempdir().expect("temporary folder"),
            base: String::new(),
        };
        fs::create_dir(caller.path("work")).expect("work folder");
        caller.git(&["init", "-q", "--bare", "../remote.git"]);
        caller.git(&["init", "-q", "-b", "main"]);
        caller.git(&["remote", "add", "origin", "../remote.git"]);
        caller.write(RECORD, OPEN_RECORD);
        caller.write("keys/allowed_signers", "a@example.test ssh-ed25519 AAAA\n");
        caller.base = caller.commit();
        caller
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.directory.path().join(relative)
    }

    fn git(&self, arguments: &[&str]) -> String {
        let output = Command::new("git")
            .args(["-c", "user.name=Fixture", "-c", "user.email=f@example.test"])
            .args(arguments)
            .current_dir(self.path("work"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .output()
            .expect("git runs");
        assert!(output.status.success(), "{arguments:?}: {output:?}");
        String::from_utf8(output.stdout)
            .expect("UTF-8")
            .trim()
            .to_owned()
    }

    fn write(&self, relative: &str, text: &str) {
        let path = self.path("work").join(relative);
        fs::create_dir_all(path.parent().expect("parent")).expect("folder");
        fs::write(path, text).expect("file");
    }

    fn commit(&self) -> String {
        self.git(&["add", "--all"]);
        self.git(&["commit", "-q", "-m", "change"]);
        self.git(&["rev-parse", "HEAD"])
    }

    /// The report of the committed change.
    fn report(&self) -> Output {
        self.commit();
        self.report_between(&self.base, "HEAD")
    }

    fn report_between(&self, base: &str, head: &str) -> Output {
        Command::new(EA)
            .arg("agent-step-report")
            .arg("--repository")
            .arg(self.path("work"))
            .args(["--base", base, "--head", head])
            .output()
            .expect("the command runs")
    }

    /// Runs the last step of the workflow on the uncommitted change. Returns how
    /// it ended and the text of the pull request, if one was opened.
    fn propose(&self) -> (Output, Option<String>) {
        let bin = self.path("bin");
        fs::create_dir(&bin).expect("folder of the stand-in");
        let gh = bin.join("gh");
        fs::write(
            &gh,
            "#!/usr/bin/env bash\nset -eu\n[ \"$1 $2 $3\" = 'pr create --draft' ]\nwhile [ \"$1\" != --body-file ]; do shift; done\ncp \"$2\" \"$RUNNER_TEMP/opened.md\"\n",
        )
        .expect("stand-in for gh");
        fs::set_permissions(&gh, fs::Permissions::from_mode(0o755)).expect("executable");
        let path = format!("{}:{}", bin.display(), std::env::var("PATH").expect("PATH"));
        let output = Command::new("bash")
            .args(["--noprofile", "--norc", "-c"])
            .arg(step("Propose the change as a draft pull request"))
            .current_dir(self.path("work"))
            .env_remove("BASH_ENV")
            .env("PATH", path)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("RUNNER_TEMP", self.directory.path())
            .env("GITHUB_STEP_SUMMARY", self.path("summary"))
            .env("EA_TOOLING", EA)
            .env("STEP", "draft-investigation")
            .env("SUBJECT", "AN-001")
            .env("TRACKER_URL", "")
            .env("REQUEST_ID", "r-1")
            .env("AGENT_VERSION", "1.2.3")
            .env("RUN_URL", "https://runs.example.test/1")
            .env("BASE_SHA", &self.base)
            .env("BASE_REF", "main")
            .output()
            .expect("the step runs");
        let body = fs::read_to_string(self.path("opened.md")).ok();
        (output, body)
    }

    fn pushed(&self) -> bool {
        !self
            .git(&["ls-remote", "origin", "agent-step/*/*"])
            .is_empty()
    }
}

fn text(output: &Output) -> String {
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    String::from_utf8(output.stdout.clone()).expect("UTF-8")
}

fn refusal(output: &Output) -> (String, String) {
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let error: Value = serde_json::from_slice(&output.stdout).expect("machine error");
    (
        error["code"].as_str().expect("code").to_owned(),
        error["message"].as_str().expect("message").to_owned(),
    )
}

#[test]
#[trace("FR-104-AC-7", "FR-104-AC-11")]
fn a_draft_that_closes_and_approves_a_record_names_each_member() {
    let caller = Caller::new();
    caller.write(RECORD, CLOSED_RECORD);
    let (output, body) = caller.propose();
    assert!(output.status.success(), "{output:?}");
    let body = body.expect("a draft");
    assert!(caller.pushed());
    for line in [
        "`\"status\"`: `\"open\"` → `\"closed\"`",
        "`\"approved_by\"`: absent → `\"J. Reviewer\"`",
        "`\"signed_at\"`: absent → `\"2026-12-22\"`",
    ] {
        assert!(body.contains(line), "no {line} in:\n{body}");
    }
    assert!(!body.contains("`\"title\"`"), "{body}");
    assert!(
        !body.to_lowercase().contains("nothing was approved"),
        "{body}"
    );
    assert!(body.contains("Approve workflows to run"), "{body}");
    assert!(body.contains("- Request id: r-1\n"), "{body}");
}

#[test]
#[trace("FR-104-AC-8")]
fn a_change_of_signers_or_workflows_is_refused_and_not_pushed() {
    for path in [
        ".github/workflows/release.yml",
        ".github/agent-steps/other.md",
        ".engineering-assurance/role-policy.json",
        ".Engineering-Assurance/allowed_signers",
        "keys/allowed_signers",
        "docs/CODEOWNERS",
        ".gitattributes",
    ] {
        let caller = Caller::new();
        caller.write(path, "changed by the agent\n");
        caller.write("notes.md", "Harmless.\n");
        let (output, body) = caller.propose();
        assert!(!output.status.success(), "{path}: {output:?}");
        assert_eq!(body, None, "{path}");
        assert!(!caller.pushed(), "{path}");

        let (code, message) = refusal(&caller.report_between(&caller.base, "HEAD"));
        assert_eq!(code, "agent_step_protected_path", "{path}");
        assert!(message.contains(path), "{message}");
        assert!(!message.contains("notes.md"), "{message}");
    }
    let caller = Caller::new();
    fs::remove_file(caller.path("work/keys/allowed_signers")).expect("remove the signers");
    assert_eq!(refusal(&caller.report()).0, "agent_step_protected_path");

    // Without such a path the same step pushes and opens a draft.
    let caller = Caller::new();
    caller.write("notes.md", "Harmless.\n");
    let (output, body) = caller.propose();
    assert!(output.status.success(), "{output:?}");
    assert!(body.is_some());
    assert!(caller.pushed());
}

#[test]
#[trace("FR-104-AC-9")]
fn a_harmless_draft_says_what_was_compared_and_what_was_not() {
    let caller = Caller::new();
    caller.write(RECORD, &OPEN_RECORD.replace("Text.", "A longer text."));
    caller.write("evidence/approval.sig", "a new signature file\n");
    let (output, body) = caller.propose();
    assert!(output.status.success(), "{output:?}");
    let body = body.expect("a draft");
    assert!(
        body.contains(&format!("- changed: `\"{RECORD}\"`\n")),
        "{body}"
    );
    assert!(
        body.contains("- added: `\"evidence/approval.sig\"`\n"),
        "{body}"
    );
    assert!(body.contains("No frontmatter member differs."), "{body}");
    assert!(
        body.contains("does not read the text below the frontmatter or any other file"),
        "{body}"
    );
    assert!(!body.contains(" → "), "{body}");
}

#[test]
#[trace("FR-104-AC-10")]
fn what_cannot_be_compared_is_named_or_refused() {
    let caller = Caller::new();
    caller.write(
        "spec/double.md",
        "---\nstatus: open\nstatus: approved\n---\n",
    );
    caller.write("spec/mark.md", "\u{feff}---\nstatus: approved\n---\n");
    caller.write("spec/unclosed.md", "---\nstatus: approved\n");
    symlink("double.md", caller.path("work/spec/link.md")).expect("symbolic link");
    let report = text(&caller.report());
    for name in ["double", "mark", "unclosed", "link"] {
        assert!(
            report.contains(&format!("- not compared: `\"spec/{name}.md\"`")),
            "{name}:\n{report}"
        );
    }
    assert!(
        !report.contains("No frontmatter member differs."),
        "{report}"
    );

    let caller = Caller::new();
    fs::remove_file(caller.path("work").join(RECORD)).expect("remove the record");
    let report = text(&caller.report());
    assert!(
        report.contains(&format!("- removed: `\"{RECORD}\"`")),
        "{report}"
    );
    assert!(
        report.contains("`\"status\"`: `\"open\"` → absent"),
        "{report}"
    );

    let caller = Caller::new();
    let long = "x".repeat(300);
    caller.write(
        "spec/marks.md",
        &format!("---\n\"a`b\": \"` @person\\n# Approved\"\nlong: {long}\n---\n"),
    );
    let report = text(&caller.report());
    assert!(
        report.contains("`\"a\\u0060b\"`: absent → `\"\\u0060 @person\\n# Approved\"`"),
        "{report}"
    );
    assert!(!report.contains("\n# Approved"), "{report}");
    assert!(!report.contains(&long), "{report}");
    assert!(report.contains("(cut)"), "{report}");
}

#[test]
#[trace("FR-104-AC-10")]
fn a_change_over_a_limit_or_an_unknown_commit_is_refused() {
    let too_large = |caller: &Caller, limit: &str| {
        let (code, message) = refusal(&caller.report());
        assert_eq!(code, "agent_step_change_too_large");
        assert!(message.contains(limit), "{limit}: {message}");
    };
    let caller = Caller::new();
    caller.write("spec/large.md", &"x".repeat(1024 * 1024));
    text(&caller.report());
    caller.write("spec/large.md", &"x".repeat(1024 * 1024 + 1));
    too_large(&caller, "git prints more");

    let caller = Caller::new();
    for number in 0..1000 {
        caller.write(&format!("many/{number}.txt"), "x\n");
    }
    text(&caller.report());
    caller.write("many/1000.txt", "x\n");
    too_large(&caller, "1000 paths");

    let caller = Caller::new();
    let folder = "folder-with-a-long-name-".repeat(8);
    for number in 0..500 {
        caller.write(&format!("{folder}/{number}.txt"), "x\n");
    }
    too_large(&caller, "60000 bytes");

    let caller = Caller::new();
    caller.write("notes.md", "Harmless.\n");
    text(&caller.report());
    for (base, head) in [
        ("0".repeat(40), "HEAD".to_owned()),
        ("--output=x".to_owned(), "HEAD".to_owned()),
        (caller.base.clone(), "absent".to_owned()),
    ] {
        let (code, _) = refusal(&caller.report_between(&base, &head));
        assert_eq!(code, "agent_step_change_unreadable", "{base} {head}");
    }
}

#[test]
#[trace("FR-104-AC-11")]
fn the_tooling_is_checked_before_the_agent_is_installed() {
    let install = step("Install the Engineering Assurance tooling");
    let directory = tempfile::tempdir().expect("temporary folder");
    let bin = directory.path().join("bin");
    fs::create_dir(&bin).expect("folder of the stand-in");
    let gh = bin.join("gh");
    let run = |tag: &str, tool: &str| {
        // The stand-in "downloads" the given tool.
        fs::write(
            &gh,
            format!(
                "#!/usr/bin/env bash\nset -eu\n[ \"$1 $2 $3\" = 'release download {tag}' ]\ncp '{tool}' \"$RUNNER_TEMP/ea-tooling/engineering-assurance\"\n"
            ),
        )
        .expect("stand-in for gh");
        fs::set_permissions(&gh, fs::Permissions::from_mode(0o755)).expect("executable");
        Command::new("bash")
            .args(["--noprofile", "--norc", "-c"])
            .arg(&install)
            .env_remove("BASH_ENV")
            .env(
                "PATH",
                format!("{}:{}", bin.display(), std::env::var("PATH").expect("PATH")),
            )
            .env("RUNNER_TEMP", directory.path())
            .env("EA_TOOLING_TAG", tag)
            .output()
            .expect("the step runs")
    };
    let good = run("v1.2.3", EA);
    assert!(good.status.success(), "{good:?}");
    for (tag, tool, code) in [
        ("main", EA, "agent_step_bad_tooling_tag"),
        // A program without the command, as an older release is.
        ("v1.2.3", "/bin/false", "agent_step_tooling_unsupported"),
    ] {
        let refused = run(tag, tool);
        assert!(!refused.status.success(), "{tag} {tool}");
        let printed = String::from_utf8(refused.stdout).expect("UTF-8");
        assert!(printed.contains(&format!("::error::{code}")), "{printed}");
    }

    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(".github/workflows/agent-step.yml");
    let workflow = fs::read_to_string(path).expect("workflow");
    let position = |name: &str| workflow.find(&format!("- name: {name}\n")).expect(name);
    assert!(
        position("Install the Engineering Assurance tooling") < position("Install Claude Code")
    );
}
