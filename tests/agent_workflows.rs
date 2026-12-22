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

fn job_permissions(text: &str) -> Vec<String> {
    let lines = text.lines().collect::<Vec<_>>();
    let jobs = lines.iter().position(|line| *line == "jobs:").unwrap();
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

#[trace("FR-104-AC-2", "FR-105-AC-3")]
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

#[trace("FR-104-AC-1")]
#[test]
fn the_agent_step_takes_the_contract_inputs() {
    let text = workflow("agent-step.yml");
    assert!(text.contains("  workflow_call:\n"));
    for input in [
        "step:",
        "subject:",
        "tracker_url:",
        "request_id:",
        "claude-code-version:",
        "anthropic_api_key:",
    ] {
        assert!(
            text.contains(&format!("      {input}\n")),
            "missing {input}"
        );
    }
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

#[trace("FR-104-AC-5", "FR-110-AC-5")]
#[test]
fn review_gate_verifies_the_linked_agent_launch_attestation() {
    let text = workflow("review-gate.yml");
    assert!(text.contains("name: Verify linked agent launch artifact"));
    assert!(text.contains("gh run download"));
    assert!(text.contains("execution-observation-verify"));
    assert!(text.contains(".predicate.instruction_reference"));
    assert!(text.contains(".predicate.tracker_url"));
    assert!(text.contains("Verified agent launch"));
    assert!(text.contains(".predicate.initiating_actor"));
    assert!(text.contains("PR_HEAD"));
}

#[trace("FR-104-AC-4", "FR-110-AC-5")]
#[test]
fn the_agent_step_can_only_push_a_branch_and_open_a_draft() {
    let text = workflow("agent-step.yml");
    assert_eq!(
        job_permissions(&text),
        vec![
            "contents: write",
            "pull-requests: write",
            "id-token: write",
            "attestations: write",
        ]
    );
    for forbidden in [
        "gh pr review",
        "gh pr merge",
        "gh pr close",
        "--approve",
        "gh pr ready",
    ] {
        assert!(!text.contains(forbidden), "contains {forbidden}");
    }
    let script = script_of(&text, "Push the proposed change branch");
    assert!(script.contains(r#"git push --quiet origin "$branch""#));
    assert!(!script.contains("git push --quiet origin \"$BASE_REF\""));
}

#[trace("FR-104-AC-5", "FR-110-AC-5")]
#[test]
fn the_draft_pull_request_records_its_provenance() {
    let script = script_of(
        &workflow("agent-step.yml"),
        "Push the proposed change branch",
    );
    assert!(script.contains("head_branch=$branch"));
    let proposal = script_of(
        &workflow("agent-step.yml"),
        "Propose the attested change as a draft pull request",
    );
    assert!(proposal.contains("gh pr create --draft"));
    for field in [
        "Step",
        "Subject",
        "Tracker issue",
        "Request id",
        "Agent version (reported)",
        "Run",
        "Base commit",
    ] {
        assert!(
            proposal.contains(&format!("'- {field}: %s\\n'")),
            "body lacks {field}"
        );
    }
    let text = workflow("agent-step.yml");
    assert!(
        text.contains("predicate-type: application/vnd.agent-ix.execution-observation.v1+json")
    );
    assert!(text.contains("initiating_actor_type:$initiating_actor_type"));
    assert!(text.contains("instruction_digest:$prompt_digest"));
    assert!(text.contains("output_tree:$output_tree"));
    assert!(text.contains("[{name:\"agent-step-output\",digest:{sha256:$digest}}]"));
    assert!(text.contains("uses: actions/attest@1e69f48acb82d1966a394da916b4c1698aa569d6"));
    assert!(
        text.find("- name: Sign the protected launch and output binding")
            .unwrap()
            < text
                .find("- name: Propose the attested change as a draft pull request")
                .unwrap()
    );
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
    assert_eq!(job_permissions(&text), vec!["contents: read"]);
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

/// Run the delivery script with a stub `curl` that records what it was sent.
fn deliver(events: &str) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    std::fs::create_dir(&bin).unwrap();
    let record = dir.path().join("curl-args");
    let stub = bin.join("curl");
    std::fs::write(
        &stub,
        format!(
            "#!/usr/bin/env bash\nfor a in \"$@\"; do printf '%s\\n' \"$a\"; done > '{}'\n",
            record.display()
        ),
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    std::fs::write(dir.path().join("events.json"), events).unwrap();
    std::fs::write(dir.path().join("summary"), "").unwrap();
    let script = script_of(&workflow("record-events.yml"), "Post the signed events");
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());
    let status = Command::new("bash")
        .arg("-c")
        .arg(script)
        .env("PATH", path)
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
