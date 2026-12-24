// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX
//! The reusable agent-step and record-events workflows (FR-104, FR-105).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    reason = "in a test, a panic IS the failure report; the production lints stand"
)]

use std::path::{Path, PathBuf};
use std::process::Command;

use ix_trace_rs::trace;

#[cfg(feature = "real-tool-tests")]
#[path = "support/quoin_releases.rs"]
mod quoin_releases;

fn workflow(name: &str) -> String {
    std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(".github/workflows")
            .join(name),
    )
    .unwrap()
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// Each `run: |` block as (step name, script lines).
fn run_blocks(text: &str) -> Vec<(String, Vec<String>)> {
    let lines = text.lines().collect::<Vec<_>>();
    let mut blocks = Vec::new();
    let mut step = String::new();
    let mut index = 0;
    while index < lines.len() {
        let line = lines[index];
        let trimmed = line.trim_start();
        if let Some(name) = trimmed.strip_prefix("- name: ") {
            step = name.to_owned();
        }
        if trimmed == "run: |" {
            let base = indent(line);
            let mut script = Vec::new();
            index += 1;
            while index < lines.len()
                && (lines[index].trim().is_empty() || indent(lines[index]) > base)
            {
                script.push(lines[index].to_owned());
                index += 1;
            }
            blocks.push((step.clone(), script));
            continue;
        }
        index += 1;
    }
    blocks
}

fn script_of(text: &str, step: &str) -> String {
    let (_, lines) = run_blocks(text)
        .into_iter()
        .find(|(name, _)| name == step)
        .unwrap_or_else(|| panic!("no run block named {step}"));
    lines
        .iter()
        .map(|line| line.trim_start())
        .collect::<Vec<_>>()
        .join("\n")
}

fn job_permissions(text: &str, job: &str) -> Vec<String> {
    let lines = text.lines().collect::<Vec<_>>();
    let name = format!("  {job}:");
    let jobs = lines.iter().position(|line| *line == name).unwrap();
    let start = lines[jobs..]
        .iter()
        .position(|line| line.trim() == "permissions:")
        .unwrap()
        + jobs;
    let base = indent(lines[start]);
    lines[start + 1..]
        .iter()
        .take_while(|line| indent(line) > base)
        .map(|line| line.trim().to_owned())
        .collect()
}

#[trace("FR-105-AC-3")]
#[test]
fn no_script_interpolates_an_expression() {
    for name in ["agent-step.yml", "record-events.yml"] {
        let text = workflow(name);
        let blocks = run_blocks(&text);
        assert!(blocks.len() >= 3, "{name}");
        for (step, script) in blocks {
            for line in script {
                assert!(
                    !line.contains("${{"),
                    "{name}: step {step} interpolates: {line}"
                );
            }
        }
    }
}

#[test]
#[trace("FR-104-AC-1")]
fn the_agent_step_takes_the_contract_inputs() {
    let text = workflow("agent-step.yml");
    assert!(text.contains("  workflow_call:\n"));
    for input in [
        "step:",
        "subject:",
        "tracker_url:",
        "request_id:",
        "claude-code-version:",
        "ea_tooling_tag:",
        "anthropic_api_key:",
    ] {
        assert!(
            text.contains(&format!("      {input}\n")),
            "missing {input}"
        );
    }
}

#[test]
#[trace("FR-111-AC-2")]
fn release_attestation_uses_one_source_built_windows_syft_sbom_without_linux_executor() {
    let text = workflow("release-attestation.yml");
    assert!(text.contains("runs-on: windows-2025"));
    assert!(text.contains("$entry = (& $ea release-tool-resolve | ConvertFrom-Json)"));
    assert!(text.contains("--checksums $checksums"));
    assert!(text.contains("syft_$($entry.version)_checksums.txt"));
    assert!(
        !text.contains("syft_1."),
        "the workflow names no Syft version"
    );
    assert!(text.contains("WaitForExit(120000)"));
    assert!(text.contains("$process.Kill($true)"));
    assert!(!text.contains("producer-execute --request $request"));
    assert!(text.contains("Build the pinned Windows release-tool verifier"));
    assert!(text.contains("windows-release-sbom"));
    assert!(!text.contains("Attest Windows-generated CycloneDX SBOM"));
    assert_eq!(text.matches("uses: actions/attest@").count(), 3);
    assert!(text.contains("Verify the signed release tag against protected policy"));
    assert!(text.contains("Verify exact merged-commit approval roles"));
}

#[trace("FR-104-AC-3")]
#[test]
fn step_and_request_id_are_checked_before_any_install() {
    let text = workflow("agent-step.yml");
    let check = text.find("- name: Check the step and request id").unwrap();
    let install = text.find("- name: Install Claude Code").unwrap();
    assert!(check < install);
    let script = script_of(&text, "Check the step and request id");
    assert!(script.contains(r#"[[ ! "$STEP" =~ ^[a-z0-9][a-z0-9-]{0,63}$ ]]"#));
    assert!(script.contains(r#"[[ ! "$REQUEST_ID" =~ ^[A-Za-z0-9._-]{1,64}$ ]]"#));
    assert!(script.contains(r#"[[ ! -f ".github/agent-steps/$STEP.md" ]]"#));
}

#[trace("FR-104-AC-4")]
#[test]
fn the_agent_step_can_only_push_a_branch_and_open_a_draft() {
    let text = workflow("agent-step.yml");
    assert_eq!(job_permissions(&text, "agent-step"), ["contents: read"]);
    assert_eq!(
        job_permissions(&text, "propose"),
        ["contents: write", "pull-requests: write"]
    );
    let (_, jobs) = text.split_once("\njobs:\n").unwrap();
    let names = jobs.lines().filter(|line| indent(line) == 2);
    assert_eq!(names.collect::<Vec<_>>(), ["  agent-step:", "  propose:"]);
    for forbidden in [
        "gh pr review",
        "gh pr merge",
        "gh pr close",
        "--approve",
        "gh pr ready",
    ] {
        assert!(!text.contains(forbidden), "contains {forbidden}");
    }
    let script = script_of(&text, "Propose the change as a draft pull request");
    assert!(script.contains(r#"git push --quiet origin "$branch""#));
    assert!(!script.contains("git push --quiet origin \"$BASE_REF\""));
}

#[trace("FR-104-AC-5")]
#[test]
fn the_draft_pull_request_records_its_provenance() {
    let script = script_of(
        &workflow("agent-step.yml"),
        "Propose the change as a draft pull request",
    );
    assert!(script.contains("gh pr create --draft"));
    assert!(
        script.contains("'- Subject: `%s`\\n'"),
        "body lacks Subject"
    );
    for field in [
        "Step",
        "Tracker issue",
        "Request id",
        "Agent",
        "Run",
        "Base commit",
    ] {
        assert!(
            script.contains(&format!("'- {field}: %s\\n")),
            "body lacks {field}"
        );
    }
}

#[trace("FR-104-AC-6")]
#[test]
fn the_agent_reads_and_edits_files_only() {
    let script = script_of(&workflow("agent-step.yml"), "Run the step");
    assert!(script.contains(r#"--allowedTools "Read,Edit,Write,Glob,Grep""#));
    assert!(!script.contains("Bash"));
    assert!(!script.contains("--dangerously-skip-permissions"));
}

#[trace("FR-105-AC-1")]
#[test]
fn record_events_is_read_only_and_takes_its_inputs() {
    let text = workflow("record-events.yml");
    assert_eq!(job_permissions(&text, "deliver"), ["contents: read"]);
    for input in [
        "base:",
        "head:",
        "scope:",
        "quoin-version:",
        "events_url:",
        "events_secret:",
    ] {
        assert!(
            text.contains(&format!("      {input}\n")),
            "missing {input}"
        );
    }
}

/// Write a stub command that records its arguments, one per line.
fn stub(path: &Path, record: &Path) {
    std::fs::write(
        path,
        format!(
            "#!/usr/bin/env bash\nfor a in \"$@\"; do printf '%s\\n' \"$a\"; done > '{}'\n",
            record.display()
        ),
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}

/// `PATH` with `directory` first.
fn path_with(directory: &Path) -> String {
    format!("{}:{}", directory.display(), std::env::var("PATH").unwrap())
}

/// The script of a record-events step, run without the caller's shell startup
/// file, which could put another `quoin` first on `PATH`.
fn record_events_step(step: &str) -> Command {
    let mut command = Command::new("bash");
    command
        .arg("-c")
        .arg(script_of(&workflow("record-events.yml"), step))
        .env_remove("BASH_ENV");
    command
}

/// Run the delivery script with a stub `curl` that records what it was sent.
fn deliver(events: &str) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    std::fs::create_dir(&bin).unwrap();
    let record = dir.path().join("curl-args");
    stub(&bin.join("curl"), &record);
    std::fs::write(dir.path().join("events.json"), events).unwrap();
    std::fs::write(dir.path().join("summary"), "").unwrap();
    let status = record_events_step("Post the signed events")
        .env("PATH", path_with(&bin))
        .env("RUNNER_TEMP", dir.path())
        .env("GITHUB_STEP_SUMMARY", dir.path().join("summary"))
        .env(
            "EVENTS_URL",
            "https://engine.example.invalid/webhook/records",
        )
        .env("EVENTS_SECRET", "fixture-secret")
        .status()
        .unwrap();
    assert!(status.success());
    (dir, record)
}

#[trace("FR-105-AC-2")]
#[test]
fn events_are_posted_byte_for_byte_with_their_hmac() {
    let events = r#"{"events":[{"id":"x"}],"schema":"quoin.record-events/v1"}"#;
    let (dir, record) = deliver(events);
    let args = std::fs::read_to_string(record).unwrap();
    assert!(args.contains(
        "X-Quoin-Signature: sha256=05afb28227690024f5d4b68df025b4cf3d56aff0c3261fc3e006b5a0b010c6ab\n"
    ));
    assert!(args.contains(&format!("@{}/events.json\n", dir.path().display())));
    assert!(args.contains("--data-binary\n"));
    assert!(args.ends_with("https://engine.example.invalid/webhook/records\n"));
}

#[trace("FR-105-AC-2")]
#[test]
fn nothing_is_posted_without_events() {
    let (dir, record) = deliver(r#"{"events":[],"schema":"quoin.record-events/v1"}"#);
    assert!(!record.exists());
    let summary = std::fs::read_to_string(dir.path().join("summary")).unwrap();
    assert!(summary.contains("nothing posted"));
}

/// Run the install step for `version` with a stub `npm`. Returns whether it
/// succeeded, what it printed and the arguments npm was given, if any.
fn install(version: &str) -> (bool, String, Option<String>) {
    let dir = tempfile::tempdir().unwrap();
    let record = dir.path().join("npm-args");
    stub(&dir.path().join("npm"), &record);
    let output = record_events_step("Install quoin")
        .env("PATH", path_with(dir.path()))
        .env("QUOIN_VERSION", version)
        .output()
        .unwrap();
    (
        output.status.success(),
        String::from_utf8(output.stdout).unwrap(),
        std::fs::read_to_string(record).ok(),
    )
}

#[trace("FR-105-AC-4")]
#[test]
fn a_quoin_version_without_the_events_command_is_refused_before_any_install() {
    for version in ["0.45.1", "0.46.0", "0.46.1"] {
        let (installed, printed, npm) = install(version);
        assert!(installed, "{version}: {printed}");
        assert_eq!(
            npm,
            Some(format!("install\n--global\n@agent-ix/quoin@{version}\n"))
        );
    }
    for version in [
        "0.4.5",
        "0.9.0",
        "0.43.0",
        "0.44.9",
        "0.47.0",
        "0.51.0",
        "0.100.0",
        "0.450.0",
        "1.45.0",
        "1.46.0",
        // 2^64 more than a supported number: shell arithmetic wraps to it.
        "0.18446744073709551661.0",
        "0.18446744073709551662.0",
        "18446744073709551616.46.0",
    ] {
        let (installed, printed, npm) = install(version);
        assert!(!installed, "{version}");
        assert!(
            printed.starts_with("::error::record_events_quoin_version_unsupported: "),
            "{printed}"
        );
        assert!(printed.contains("`quoin events`"), "{printed}");
        assert!(printed.contains("quoin-version to 0.46.0"), "{printed}");
        assert!(
            printed.contains(
                "The command left Quoin in 0.47.0; \
                 later versions use the client sender delivered with the command"
            ),
            "{printed}"
        );
        assert_eq!(npm, None, "{version}");
    }
    let (installed, printed, npm) = install("0.46");
    assert!(!installed);
    assert_eq!(printed, "::error::record_events_bad_quoin_version\n");
    assert_eq!(npm, None);
}

#[trace("FR-105-AC-5")]
#[test]
#[cfg(feature = "real-tool-tests")]
fn published_quoin_reports_the_events_of_a_push_or_its_version_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let repository = dir.path().join("repository");
    std::fs::create_dir_all(repository.join("spec/anomalies")).unwrap();
    let git = |arguments: &[&str]| {
        let output = Command::new("git")
            .args(["-c", "user.name=Fixture", "-c", "user.email=f@example.test"])
            .args(arguments)
            .current_dir(&repository)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .output()
            .unwrap();
        assert!(output.status.success(), "{arguments:?}: {output:?}");
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    };
    git(&["init", "-q"]);
    git(&["commit", "-q", "--allow-empty", "-m", "before"]);
    let base = git(&["rev-parse", "HEAD"]);
    std::fs::write(
        repository.join("spec/anomalies/AN-001-fixture.md"),
        "---\nid: AN-001\ntitle: \"Fictional anomaly\"\ntype: Anomaly\nstatus: identified\n---\n# [AN-001] Fictional anomaly\n",
    )
    .unwrap();
    git(&["add", "."]);
    git(&["commit", "-q", "-m", "after"]);
    let head = git(&["rev-parse", "HEAD"]);
    let report = |version: &str| {
        record_events_step("Report the record events")
            .current_dir(&repository)
            .env(
                "PATH",
                path_with(quoin_releases::quoin(version).parent().unwrap()),
            )
            .env("IX_HOME", dir.path().join("ix-home"))
            .env("RUNNER_TEMP", dir.path())
            .env("BASE", &base)
            .env("HEAD", &head)
            .env("SCOPE", "spec")
            .env("REPOSITORY", "example/service")
            .output()
            .unwrap()
    };

    // The first and the last published release with the command.
    for version in ["0.45.1", quoin_releases::WITH_COMMANDS] {
        let output = report(version);
        assert!(output.status.success(), "{version}: {output:?}");
        let events = std::fs::read_to_string(dir.path().join("events.json")).unwrap();
        assert!(
            events.contains(r#""schema":"quoin.record-events/v1""#),
            "{version}: {events}"
        );
        assert!(
            events.contains(r#""kind":"created""#),
            "{version}: {events}"
        );
        assert!(events.contains(r#""id":"AN-001""#), "{version}: {events}");
        assert!(install(version).0, "{version}");
    }

    // The last published release before the command, and one after it.
    for version in ["0.43.0", quoin_releases::WITHOUT_COMMANDS] {
        let output = report(version);
        assert!(!output.status.success(), "{version}");
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(
            stderr.contains("command events not found"),
            "{version}: {stderr}"
        );
        assert!(!install(version).0, "{version}");
    }
}

#[trace("FR-104-AC-16")]
#[test]
fn a_subject_or_tracker_url_that_could_hide_the_report_is_refused() {
    let script = script_of(&workflow("agent-step.yml"), "Check the step and request id");
    let directory = tempfile::tempdir().expect("temporary folder");
    let steps = directory.path().join(".github/agent-steps");
    std::fs::create_dir_all(&steps).expect("folder");
    std::fs::write(steps.join("triage.md"), "prompt\n").expect("prompt");
    let check = |subject: &str, tracker_url: &str| {
        let output = Command::new("bash")
            .args(["--noprofile", "--norc", "-c"])
            .arg(&script)
            .current_dir(directory.path())
            .env_remove("BASH_ENV")
            .env("STEP", "triage")
            .env("REQUEST_ID", "r-1")
            .env("SUBJECT", subject)
            .env("TRACKER_URL", tracker_url)
            .output()
            .expect("the step runs");
        (
            output.status.success(),
            String::from_utf8(output.stdout).expect("UTF-8"),
        )
    };
    let url = "https://tracker.example.test/issue/AB-12?view=1#top";
    for (subject, tracker_url) in [("AN-001", ""), ("AB-12", url), ("fictional/repo#7", url)] {
        assert!(check(subject, tracker_url).0, "{subject} {tracker_url}");
    }
    // The shape a controlled-document import sends, without and with its
    // training part, and a title in another language at the length limit.
    let document = "CTRL demo-dms tenant=site-alpha doc=DOC-0001@3.0 rev=C approved 2026-01-15";
    let training = format!("{document} | AS-1/DT-2/CP-3 learner-7/M-4 2026-01-20T09:00:00Z passed");
    let longest = "Ü".repeat(200);
    let quoted_url = "https://files.example.test/_api/GetFileById('a1')/$value";
    for (subject, tracker_url) in [
        (document, url),
        (training.as_str(), url),
        (longest.as_str(), ""),
        ("AN-001", quoted_url),
    ] {
        let (passed, printed) = check(subject, tracker_url);
        assert!(passed, "{subject} {tracker_url}: {printed}");
    }
    let too_long = "a".repeat(201);
    for subject in [
        "",
        too_long.as_str(),
        "AN-001\r",
        "AN\t001",
        "AN-001\u{1b}[2J",
        "AN-001\u{85}",
        "AN-001\u{2028}",
        "AN `001",
        "AN > 001",
    ] {
        let (passed, printed) = check(subject, "");
        assert!(!passed, "{subject:?}");
        assert!(
            printed.contains("::error::agent_step_bad_subject"),
            "{printed}"
        );
    }
    for (subject, tracker_url, code) in [
        ("AN-001\n<!--", "", "agent_step_bad_subject"),
        ("AN-001 <!--", "", "agent_step_bad_subject"),
        (
            "AN-001",
            "https://x.test/\n<!--",
            "agent_step_bad_tracker_url",
        ),
        (
            "AN-001",
            "https://x.test/<!--",
            "agent_step_bad_tracker_url",
        ),
        ("AN-001", "https://x.test/`a", "agent_step_bad_tracker_url"),
        ("AN-001", "https://x.test/\"a", "agent_step_bad_tracker_url"),
        ("AN-001", "<!--", "agent_step_bad_tracker_url"),
    ] {
        let (passed, printed) = check(subject, tracker_url);
        assert!(!passed, "{subject:?} {tracker_url:?}");
        assert!(printed.contains(&format!("::error::{code}")), "{printed}");
    }
}
