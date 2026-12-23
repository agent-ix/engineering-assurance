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
use serde_json::{Value, json};

const EA: &str = env!("CARGO_BIN_EXE_engineering-assurance");
const RECORD: &str = "spec/anomalies/AN-001-fictional.md";
const OPEN_RECORD: &str = "---\nid: AN-001\ntitle: \"Fictional anomaly\"\ntype: Anomaly\nstatus: open\n---\n# Fictional anomaly\n\nText.\n";
const CLOSED_RECORD: &str = "---\nid: AN-001\ntitle: \"Fictional anomaly\"\ntype: Anomaly\nstatus: closed\napproved_by: J. Reviewer\nsigned_at: 2026-12-22\n---\n# Fictional anomaly\n\nText.\n";

const INSTALL_STEP: &str = "Install the Engineering Assurance tooling";
const AGENT_STEP: &str = "Run the step";
const PATCH_STEP: &str = "Write the change as a patch";
const HAND_OVER_STEP: &str = "Hand over the patch";
const PROPOSE_STEP: &str = "Propose the change as a draft pull request";

/// One job of `agent-step.yml`.
fn job(name: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(".github/workflows/agent-step.yml");
    let workflow =
        parse_unambiguous_yaml_json(&fs::read(path).expect("workflow")).expect("workflow YAML");
    workflow["jobs"][name].clone()
}

fn steps(job_name: &str) -> Vec<Value> {
    let job = job(job_name);
    job["steps"].as_array().expect("steps").clone()
}

fn step(job_name: &str, name: &str) -> Value {
    steps(job_name)
        .into_iter()
        .find(|step| step["name"] == name)
        .unwrap_or_else(|| panic!("no step {name} in {job_name}"))
}

/// The script of one step.
fn script(job_name: &str, name: &str) -> String {
    let step = step(job_name, name);
    step["run"].as_str().expect("a script").to_owned()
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

    /// The command that runs `script` in the folder `checkout`, with `temp` as the
    /// temporary folder of its runner.
    fn runner(&self, script: &str, checkout: &str, temp: &str) -> Command {
        fs::create_dir_all(self.path(temp)).expect("folder of the runner");
        let mut command = Command::new("bash");
        command
            .args(["--noprofile", "--norc", "-c", script])
            .current_dir(self.path(checkout))
            .env_remove("BASH_ENV")
            .env("RUNNER_TEMP", self.path(temp))
            .env("BASE_SHA", &self.base);
        command
    }

    /// Runs the step of the agent's job that writes the uncommitted change as a
    /// patch, and returns the path of the patch.
    fn write_patch(&self) -> PathBuf {
        let output = self
            .runner(&script("agent-step", PATCH_STEP), "work", "agent-temp")
            .output()
            .expect("the step runs");
        assert!(output.status.success(), "{output:?}");
        self.path("agent-temp/change/change.patch")
    }

    /// Hands the uncommitted change over to the job `propose` and runs its last
    /// step.
    fn propose(&self) -> (Output, Option<String>) {
        let patch = self.write_patch();
        self.propose_patch(|handed_over| {
            fs::copy(patch, handed_over).expect("patch");
        })
    }

    /// Runs the last step of the workflow on the patch that `create` puts at the
    /// given path. Returns how it ended and the text of the pull request, if one
    /// was opened.
    fn propose_patch(&self, create: impl FnOnce(&Path)) -> (Output, Option<String>) {
        self.propose_for("draft-investigation", "AN-001", "", create)
    }

    /// [`Self::propose_patch`] for one step, subject and tracker URL.
    fn propose_for(
        &self,
        step: &str,
        subject: &str,
        tracker_url: &str,
        create: impl FnOnce(&Path),
    ) -> (Output, Option<String>) {
        fs::create_dir_all(self.path("temp/change")).expect("folder of the artifact");
        create(&self.path("temp/change/change.patch"));
        self.git(&["clone", "-q", "--no-local", ".", "../checkout"]);
        let remote = self.path("remote.git");
        let remote = remote.to_str().expect("UTF-8");
        self.git(&["-C", "../checkout", "remote", "set-url", "origin", remote]);
        let bin = self.path("bin");
        fs::create_dir(&bin).expect("folder of the stand-in");
        let gh = bin.join("gh");
        fs::write(
            &gh,
            "#!/usr/bin/env bash\nset -eu\n[ \"$1 $2 $3\" = 'pr create --draft' ]\nwhile [ \"$1\" != --title ]; do shift; done\nprintf %s \"$2\" > \"$RUNNER_TEMP/title\"\nwhile [ \"$1\" != --body-file ]; do shift; done\ncp \"$2\" \"$RUNNER_TEMP/opened.md\"\n",
        )
        .expect("stand-in for gh");
        fs::set_permissions(&gh, fs::Permissions::from_mode(0o755)).expect("executable");
        let path = format!("{}:{}", bin.display(), std::env::var("PATH").expect("PATH"));
        let output = self
            .runner(&script("propose", PROPOSE_STEP), "checkout", "temp")
            .env("PATH", path)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GITHUB_STEP_SUMMARY", self.path("summary"))
            .env("EA_TOOLING", EA)
            .env("STEP", step)
            .env("SUBJECT", subject)
            .env("TRACKER_URL", tracker_url)
            .env("REQUEST_ID", "r-1")
            .env("AGENT_VERSION", "1.2.3")
            .env("RUN_URL", "https://runs.example.test/1")
            .env("BASE_REF", "main")
            .output()
            .expect("the step runs");
        let body = fs::read_to_string(self.path("temp/opened.md")).ok();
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
#[trace("FR-104-AC-17")]
fn a_long_subject_is_shown_as_code_and_the_title_is_cut_to_what_github_accepts() {
    let caller = Caller::new();
    caller.write("notes.md", "Harmless.\n");
    let start = "CTRL demo-dms doc=DOC-0001@3.0 | @fictional *Ü* ";
    let subject = format!("{start}{}", "Ü".repeat(200 - start.chars().count()));
    let url = "https://files.example.test/GetFileById('a1')";
    // A step name of the greatest length makes the title longest.
    let step = "s".repeat(64);
    let patch = caller.write_patch();
    let (output, body) = caller.propose_for(&step, &subject, url, |handed_over| {
        fs::copy(patch, handed_over).expect("patch");
    });
    assert!(output.status.success(), "{output:?}");
    let body = body.expect("a draft");
    assert!(
        body.contains(&format!("- Subject: `{subject}`\n")),
        "{body}"
    );
    assert!(
        body.contains(&format!("- Tracker issue: `{url}`\n")),
        "{body}"
    );
    let title = fs::read_to_string(caller.path("temp/title")).expect("title");
    let whole = format!("Agent step {step}: {subject}");
    assert_eq!(title, whole.chars().take(256).collect::<String>());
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
        "sub/.gitmodules",
    ] {
        let caller = Caller::new();
        caller.write(path, "changed by the agent\n");
        caller.write("notes.md", "Harmless.\n");
        let (output, body) = caller.propose();
        assert!(!output.status.success(), "{path}: {output:?}");
        assert_eq!(body, None, "{path}");
        assert!(!caller.pushed(), "{path}");

        let (code, message) = refusal(&caller.report());
        assert_eq!(code, "agent_step_protected_path", "{path}");
        assert!(message.contains(path), "{message}");
        assert!(!message.contains("notes.md"), "{message}");
    }
    let caller = Caller::new();
    fs::remove_file(caller.path("work/keys/allowed_signers")).expect("remove the signers");
    assert_eq!(refusal(&caller.report()).0, "agent_step_protected_path");

    for folder in [".github", ".engineering-assurance"] {
        let linked = Caller::new();
        symlink("notes", linked.path("work").join(folder)).expect("symbolic link");
        let nested = Caller::new();
        nested.git(&["init", "-q", folder]);
        nested.git(&[
            "-C",
            folder,
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "nested",
        ]);
        for (caller, kind) in [(linked, "symbolic link"), (nested, "submodule")] {
            let (output, body) = caller.propose();
            assert!(!output.status.success(), "{folder} {kind}: {output:?}");
            assert_eq!(body, None, "{folder} {kind}");
            assert!(!caller.pushed(), "{folder} {kind}");
            let (code, message) = refusal(&caller.report());
            assert_eq!(code, "agent_step_protected_path", "{folder} {kind}");
            assert!(message.contains(folder), "{message}");
        }
    }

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
        &format!(
            "---\n\"a`b\": \"` @person\\n# Approved\"\nlong: {long}\nturned: \"a\u{061c}b\u{202e}c\"\n---\n"
        ),
    );
    let report = text(&caller.report());
    assert!(
        report.contains("`\"a\\u0060b\"`: absent → `\"\\u0060 @person\\n# Approved\"`"),
        "{report}"
    );
    assert!(!report.contains("\n# Approved"), "{report}");
    assert!(report.contains("`\"a\\u061cb\\u202ec\"`"), "{report}");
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
    let install = script("agent-step", INSTALL_STEP);
    assert_eq!(install, script("propose", INSTALL_STEP));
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

    let steps = steps("agent-step");
    let position = |name: &str| {
        steps
            .iter()
            .position(|step| step["name"] == name)
            .expect("the step exists")
    };
    assert!(position(INSTALL_STEP) < position("Install Claude Code"));
}

fn names(steps: &[Value]) -> Vec<&str> {
    steps
        .iter()
        .map(|step| step["name"].as_str().expect("a named step"))
        .collect()
}

#[test]
#[trace("FR-104-AC-12")]
fn after_the_agent_its_job_only_hands_over_files() {
    assert!(job("agent-step").get("env").is_none());
    let steps = steps("agent-step");
    let checkout = &steps[0];
    assert_eq!(checkout["uses"], "actions/checkout@v4");
    assert_eq!(checkout["with"]["persist-credentials"], false, "{checkout}");

    let agent = steps
        .iter()
        .position(|step| step["name"] == AGENT_STEP)
        .expect("the agent runs");
    let after = &steps[agent + 1..];
    assert_eq!(
        names(after),
        [PATCH_STEP, "Keep the transcript", HAND_OVER_STEP]
    );
    assert_eq!(after[0]["env"], json!({"BASE_SHA": "${{ github.sha }}"}));
    for upload in &after[1..] {
        assert_eq!(upload["uses"], "actions/upload-artifact@v4", "{upload}");
        assert!(upload.get("env").is_none(), "{upload}");
    }
    let rendered = Value::from(after.to_vec()).to_string();
    for absent in ["token", "secrets.", "ea-tooling", "EA_TOOLING"] {
        assert!(!rendered.contains(absent), "{absent}: {rendered}");
    }
}

#[test]
#[trace("FR-104-AC-12")]
fn the_patch_does_not_depend_on_the_git_settings_of_the_checkout() {
    let caller = Caller::new();
    let marker = caller.path("marker");
    let program = caller.path("program");
    let text = format!("#!/bin/sh\n: > '{}'\ncat\n", marker.display());
    fs::write(&program, text).expect("program");
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).expect("executable");
    let program = program.to_str().expect("UTF-8");
    caller.git(&["config", "filter.other.clean", program]);
    caller.write(".gitattributes", "* filter=other\n");
    caller.write("notes.md", "Harmless.\n");
    let patch = fs::read_to_string(caller.write_patch()).expect("patch");
    assert!(patch.contains("+Harmless."), "{patch}");
    assert!(!marker.exists(), "a setting of the checkout was used");
    // With its own settings, git runs the program.
    caller.git(&["add", "--all"]);
    assert!(marker.exists());
}

#[test]
#[trace("FR-104-AC-13")]
fn the_job_that_proposes_takes_only_the_patch() {
    let propose = job("propose");
    assert_eq!(propose["needs"], "agent-step");
    assert!(propose.get("if").is_none(), "{propose}");
    let rendered = propose.to_string();
    for absent in ["needs.", "secrets.", "anthropic", "claude -p"] {
        assert!(!rendered.contains(absent), "{absent}: {rendered}");
    }
    let steps = steps("propose");
    assert_eq!(
        names(&steps),
        [
            "Check out the calling repository",
            INSTALL_STEP,
            "Take the patch",
            PROPOSE_STEP
        ]
    );
    let (upload, download) = (step("agent-step", HAND_OVER_STEP), &steps[2]);
    assert_eq!(download["uses"], "actions/download-artifact@v4");
    assert_eq!(download["with"]["name"], upload["with"]["name"]);
    assert_eq!(download["with"]["path"], "${{ runner.temp }}/change");
    assert_eq!(
        upload["with"]["path"],
        "${{ runner.temp }}/change/change.patch"
    );
}

/// A patch that adds the file `path` with one line.
fn adding(path: &str) -> String {
    format!(
        "diff --git a/{path} b/{path}\nnew file mode 100644\n--- /dev/null\n+++ b/{path}\n@@ -0,0 +1 @@\n+text\n"
    )
}

/// Asserts that the patch `create` makes is refused with `code`.
fn assert_patch_refused(create: impl FnOnce(&Path), code: &str, label: &str) {
    let caller = Caller::new();
    let (output, body) = caller.propose_patch(create);
    assert!(!output.status.success(), "{label}: {output:?}");
    let printed = String::from_utf8_lossy(&output.stdout);
    assert!(
        printed.contains(&format!("::error::{code}: ")),
        "{label}: {printed}"
    );
    assert_eq!(body, None, "{label}");
    assert!(!caller.pushed(), "{label}");
    assert!(!caller.path("outside").exists(), "{label}");
    assert!(!caller.path("checkout/.git/added").exists(), "{label}");
}

#[test]
#[trace("FR-104-AC-14")]
fn a_patch_that_cannot_be_applied_is_refused_and_nothing_is_pushed() {
    let missing = "agent_step_change_missing";
    assert_patch_refused(|_| {}, missing, "missing");
    let linked = |path: &Path| {
        let target = path.with_file_name("other");
        fs::write(&target, adding("notes.md")).expect("patch");
        symlink(target, path).expect("symbolic link");
    };
    assert_patch_refused(linked, missing, "symbolic link");
    let mut cut = adding("notes.md");
    cut.truncate(cut.len() - "+text\n".len());
    for (label, patch) in [
        ("no patch", "text\n".to_owned()),
        ("cut", cut),
        ("outside", adding("../outside")),
        ("inside .git", adding(".git/added")),
        ("file that exists", adding(RECORD)),
    ] {
        assert_patch_refused(
            |path| fs::write(path, patch).expect("patch"),
            "agent_step_change_not_applicable",
            label,
        );
    }

    // The same kind of patch with a plain path becomes a draft.
    let caller = Caller::new();
    let (output, body) = caller.propose_patch(|path| {
        fs::write(path, adding("notes.md")).expect("patch");
    });
    assert!(output.status.success(), "{output:?}");
    assert!(body.expect("a draft").contains("- added: `\"notes.md\"`"));
    assert!(caller.pushed());
}

#[test]
#[trace("FR-104-AC-14")]
fn a_link_in_the_patch_is_named_and_no_file_is_written() {
    let caller = Caller::new();
    symlink("../outside", caller.path("work/link")).expect("symbolic link");
    let (output, body) = caller.propose();
    assert!(output.status.success(), "{output:?}");
    let body = body.expect("a draft");
    assert!(
        body.contains("- not compared: `\"link\"` (symbolic link)"),
        "{body}"
    );
    assert!(fs::symlink_metadata(caller.path("checkout/link")).is_err());
}

#[test]
#[trace("FR-104-AC-14")]
fn the_change_of_the_agent_arrives_as_it_was() {
    let caller = Caller::new();
    fs::write(caller.path("work/figure.bin"), [0_u8, 255, 10, 13, 0]).expect("binary file");
    caller.write("line ends.txt", "one\r\ntwo");
    caller.write("run.sh", "#!/bin/sh\n");
    let executable = fs::Permissions::from_mode(0o755);
    fs::set_permissions(caller.path("work/run.sh"), executable).expect("executable");
    fs::remove_file(caller.path("work").join(RECORD)).expect("remove the record");
    let (output, body) = caller.propose();
    assert!(output.status.success(), "{output:?}");
    assert!(body.is_some());
    caller.commit();
    let branch = "refs/heads/agent-step/draft-investigation/r-1";
    caller.git(&["fetch", "-q", "origin", branch]);
    assert_eq!(
        caller.git(&["rev-parse", "FETCH_HEAD^{tree}"]),
        caller.git(&["rev-parse", "HEAD^{tree}"])
    );
}

#[test]
#[trace("FR-104-AC-14")]
fn no_change_opens_no_draft() {
    let caller = Caller::new();
    let (output, body) = caller.propose();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(body, None);
    assert!(!caller.pushed());
    let summary = fs::read_to_string(caller.path("summary")).expect("summary");
    assert!(summary.contains("changed no file"), "{summary}");
}

#[test]
#[trace("FR-104-AC-15")]
fn a_long_path_is_named_whole() {
    let caller = Caller::new();
    let path = format!("{}/approval.sig", "long".repeat(60));
    caller.write(&path, "a new signature file\n");
    caller.write(
        "spec/name.md",
        &format!("---\n{}: 1\n---\n", "m".repeat(210)),
    );
    let report = text(&caller.report());
    assert!(
        report.contains(&format!("- added: `\"{path}\"`\n")),
        "{report}"
    );
    assert!(report.contains(&"m".repeat(210)), "{report}");
}
