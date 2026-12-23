// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! FR-121: the checks that need a real tool have something that starts them.

use std::{fs, path::Path};

use ix_trace_rs::trace;
use serde_json::Value;

#[path = "support/openssh_release.rs"]
mod openssh_release;

use openssh_release::assert_openssh_release_is_authenticated;

/// The targets that only a person with a security key can run.
const NEEDS_A_PERSON: [&str; 2] = ["fido-integration", "fido-approval-integration"];

fn read(relative: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(relative);
    fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{} must be readable: {error}", path.display()))
}

/// The recipe of one `Makefile` target, with continued lines joined.
fn recipe(makefile: &str, target: &str) -> String {
    let joined = makefile.replace("\\\n", " ");
    let header = format!("{target}:");
    joined
        .lines()
        .skip_while(|line| !line.starts_with(&header))
        .skip(1)
        .take_while(|line| line.starts_with('\t'))
        .collect::<Vec<_>>()
        .join("\n")
}

#[trace("FR-121-AC-1")]
#[test]
fn real_tool_test_starts_every_lane_that_needs_no_person() {
    let makefile = read("Makefile");
    let lanes: Vec<&str> = makefile
        .lines()
        .filter_map(|line| line.split_once(':'))
        .map(|(target, _)| target)
        .filter(|target| target.ends_with("-integration") && !target.contains([' ', '\t', '.']))
        .collect();
    assert!(lanes.len() >= 10, "read only {} lanes", lanes.len());
    let aggregate = recipe(&makefile, "real-tool-test");
    let started: Vec<&str> = aggregate.split_whitespace().collect();
    let missing: Vec<&str> = lanes
        .iter()
        .copied()
        .filter(|lane| !NEEDS_A_PERSON.contains(lane) && !started.contains(lane))
        .collect();
    assert!(
        missing.is_empty(),
        "real-tool-test does not start {missing:?}"
    );
}

#[trace("FR-121-AC-2")]
#[test]
fn the_tests_that_the_key_and_root_targets_name_exist() {
    let makefile = read("Makefile");
    let sources: String = [
        "tests/signature_verify_cli.rs",
        "tests/approval_verify_cli.rs",
        "tests/approval_tag_cli.rs",
        "tests/release_commands_cli.rs",
        "src/github_trust_root_host.rs",
    ]
    .iter()
    .map(|file| read(file))
    .collect();
    for (target, expected) in [
        ("composite-key-integration", 6),
        ("github-root-integration", 1),
    ] {
        let recipe = recipe(&makefile, target);
        let (_, filters) = recipe
            .split_once("--include-ignored --test-threads=4")
            .unwrap_or_else(|| panic!("{target} must run its ignored tests"));
        let names: Vec<&str> = filters.split_whitespace().collect();
        assert_eq!(names.len(), expected, "{target}: {names:?}");
        for name in names {
            assert!(
                sources.contains(&format!("fn {name}()")),
                "{target} names a test that does not exist: {name}"
            );
        }
    }
}

#[trace("FR-121-AC-3")]
#[test]
fn the_workflow_runs_both_groups_by_hand_and_keeps_the_output() {
    let workflow: Value = yaml_serde::from_str(&read(".github/workflows/real-tool-checks.yml"))
        .expect("workflow parses as YAML");
    let triggers: Vec<&String> = workflow["on"]
        .as_object()
        .expect("triggers")
        .keys()
        .collect();
    assert_eq!(triggers, ["workflow_dispatch"]);
    let steps = workflow["jobs"]["checks"]["steps"]
        .as_array()
        .expect("steps");
    let install = steps
        .iter()
        .find(|step| step["name"] == "Install verified OpenSSH 10.6p2")
        .expect("OpenSSH install step");
    assert_openssh_release_is_authenticated(
        install["run"].as_str().expect("OpenSSH install script"),
    );
    let scripts: String = steps
        .iter()
        .filter_map(|step| step["run"].as_str())
        .collect();
    for part in [
        "composite-key-integration",
        "github-root-integration",
        "ssh -V",
    ] {
        assert!(scripts.contains(part), "no step holds {part}");
    }
    assert!(
        steps.iter().any(|step| step["uses"]
            .as_str()
            .is_some_and(|action| action.starts_with("actions/upload-artifact@"))),
        "the output is not kept"
    );
}
