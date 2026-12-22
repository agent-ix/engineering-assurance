// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Process-boundary tests for the opt-in role-based review gate (FR-059, FR-061,
//! FR-062, FR-063 and FR-065).

use std::{
    fs,
    os::unix::fs::PermissionsExt,
    process::{Command, Stdio},
};

use ix_trace_rs::trace;
use serde_json::{Value, json};

const REQUEST_PROTOCOL: &str = "engineering-assurance.review-gate-request/v1";

fn policy() -> Value {
    json!({
        "protocol": "engineering-assurance.approval-policy/v1",
        "required_roles": ["security", "technical"],
        "individuals": {
            "alice": [{"source": "github", "id": "101"}],
            "bob": [{"source": "github", "id": "202"}]
        },
        "roles": {
            "security": ["alice"],
            "technical": ["bob"]
        },
        "agents": [{"source": "github", "id": "303"}]
    })
}

fn review(id: &str, role: &str, state: &str, edited: bool) -> Value {
    let second = id.parse::<u64>().expect("fixture review id") % 60;
    json!({
        "review_id": id.parse::<u64>().expect("fixture review id"),
        "account": {"source": "github", "id": id},
        "account_type": if id == "303" { "bot_or_app" } else { "human" },
        "state": state,
        "submitted_body": format!("Signed-off-meaning: reviewed\nRole: {role}"),
        "body_edited": edited,
        "submitted_at": format!("2026-11-14T03:00:{second:02}Z"),
        "commit": "head-1",
        "pull_request": "agent-ix/ea-109-sandbox#1"
    })
}

fn run(request: &Value) -> Value {
    let mut child = Command::new(env!("CARGO_BIN_EXE_engineering-assurance"))
        .args(["review-gate", "--request", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("review-gate starts");
    serde_json::to_writer(child.stdin.as_mut().expect("stdin"), &request).expect("request encodes");
    drop(child.stdin.take());
    let output = child.wait_with_output().expect("review-gate exits");
    assert!(
        output.status.success(),
        "review-gate failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("result is JSON")
}

fn run_with_env(
    request: &Value,
    arguments: &[String],
    path: &std::ffi::OsStr,
    conclusion: &str,
) -> Value {
    let mut child = Command::new(env!("CARGO_BIN_EXE_engineering-assurance"))
        .args(["review-gate", "--request", "-"])
        .args(arguments)
        .env("PATH", path)
        .env("FAKE_CONCLUSION", conclusion)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("review-gate source adapter starts");
    serde_json::to_writer(child.stdin.as_mut().expect("stdin"), request).expect("request encodes");
    drop(child.stdin.take());
    let output = child.wait_with_output().expect("review-gate exits");
    assert!(
        output.status.success(),
        "review-gate failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("result is JSON")
}

fn request(reviews: &[Value]) -> Value {
    json!({
        "protocol": REQUEST_PROTOCOL,
        "current_head": "head-1",
        "policy": policy(),
        "reviews": reviews,
        "account_types": [
            {"account": {"source": "github", "id": "101"}, "account_type": "human"},
            {"account": {"source": "github", "id": "202"}, "account_type": "human"}
        ]
    })
}

#[trace("FR-110-AC-1", "FR-110-AC-2", "FR-110-AC-3")]
#[test]
fn change_gate_cli_reads_protected_selection_and_exact_head_check_runs() {
    let temp = tempfile::tempdir().expect("temporary directory");
    let policy_repo = temp.path().join("policy");
    fs::create_dir_all(policy_repo.join(".engineering-assurance")).expect("policy directory");
    let git = |args: &[&str]| {
        let result = Command::new("git")
            .args(args)
            .current_dir(&policy_repo)
            .output()
            .expect("git starts");
        assert!(
            result.status.success(),
            "git failed: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        String::from_utf8(result.stdout).expect("git output")
    };
    git(&["init", "--quiet", "--initial-branch=main"]);
    git(&["config", "user.name", "Fixture"]);
    git(&["config", "user.email", "fixture@example.invalid"]);
    fs::write(
        policy_repo.join(".engineering-assurance/change-gate-policy.json"),
        json!({
            "protocol": "engineering-assurance.change-gate-policy/v1",
            "required_checks": [{
                "id": "FR-110-AC-1",
                "context": "spec-validation / validate",
                "app_id": 15368,
                "supervisor_workflow_path": ".github/workflows/spec.yml"
            }]
        })
        .to_string(),
    )
    .expect("protected gate policy writes");
    fs::write(
        policy_repo.join(".engineering-assurance/workflow-identities.json"),
        json!({"protocol":"engineering-assurance.workflow-identities/v1","identities":[{"role":"execution_observer","issuer":"fixture","repository":"fictional/project","workflow_path":".github/workflows/spec.yml","ref":"refs/heads/main"}]}).to_string(),
    ).expect("protected workflow identities write");
    git(&[
        "add",
        ".engineering-assurance/change-gate-policy.json",
        ".engineering-assurance/workflow-identities.json",
    ]);
    git(&["commit", "--quiet", "-m", "protected gate policy"]);
    let base = git(&["rev-parse", "HEAD"]).trim().to_owned();
    fs::write(policy_repo.join("candidate.txt"), "fictional head").expect("candidate writes");
    git(&["add", "candidate.txt"]);
    git(&["commit", "--quiet", "-m", "candidate change"]);
    let head = git(&["rev-parse", "HEAD"]).trim().to_owned();

    let fake_bin = temp.path().join("bin");
    fs::create_dir(&fake_bin).expect("fake bin");
    let fake_gh = fake_bin.join("gh");
    fs::write(
        &fake_gh,
        format!(
            "#!/bin/sh\nprintf '[{{\"check_runs\":[{{\"id\":9,\"run_id\":8,\"run_attempt\":1,\"name\":\"spec-validation / validate\",\"head_sha\":\"{head}\",\"status\":\"completed\",\"conclusion\":\"%s\",\"app\":{{\"id\":15368}},\"pull_requests\":[{{\"number\":17}}],\"external_id\":\"run-8\"}}]}}]\\n' \"$FAKE_CONCLUSION\"\n"
        ),
    )
    .expect("fake gh writes");
    fs::set_permissions(&fake_gh, fs::Permissions::from_mode(0o755)).expect("fake gh executable");
    let original_path = std::env::var_os("PATH").expect("PATH exists");
    let path = std::env::join_paths(
        std::iter::once(fake_bin).chain(std::env::split_paths(&original_path)),
    )
    .expect("test PATH");
    let args = vec![
        "--change-gate-policy-checkout".to_owned(),
        policy_repo.display().to_string(),
        "--change-gate-repository".to_owned(),
        "fictional/project".to_owned(),
        "--change-gate-base-ref".to_owned(),
        "refs/heads/main".to_owned(),
        "--change-gate-pull-request".to_owned(),
        "17".to_owned(),
        "--change-gate-base".to_owned(),
        base,
        "--change-gate-head".to_owned(),
        head.clone(),
        "--change-gate-attempt".to_owned(),
        "run-8/attempt-1".to_owned(),
    ];
    let mut request = request(&[review("101", "security", "APPROVED", false)]);
    request["current_head"] = json!(head);
    request["policy"] = json!({
        "protocol": "engineering-assurance.approval-policy/v1",
        "required_roles": ["security"],
        "individuals": {"alice": [{"source": "github", "id": "101"}]},
        "roles": {"security": ["alice"]},
        "agents": []
    });
    request["reviews"][0]["commit"] = json!(git(&["rev-parse", "HEAD"]).trim());
    request["reviews"][0]["pull_request"] = json!("fictional/project#17");
    let missing_supervisor = run_with_env(&request, &args, &path, "success");
    assert_eq!(missing_supervisor["status"], "unsatisfied");
    assert_eq!(
        missing_supervisor["change_gate"]["settled_checks"],
        json!([])
    );
    assert!(
        !missing_supervisor["change_gate"]["blockers"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert!(
        !missing_supervisor["review_summary"]["technical_blockers"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        missing_supervisor["review_summary"]["human_signoffs"],
        json!([])
    );
    let failed = run_with_env(&request, &args, &path, "failure");
    assert_eq!(failed["status"], "unsatisfied");
    assert!(
        !failed["review_summary"]["technical_blockers"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(failed["review_summary"]["human_signoffs"], json!([]));
    let mut missing_review = request.clone();
    missing_review["reviews"] = json!([]);
    let needs_review = run_with_env(&missing_review, &args, &path, "success");
    assert_eq!(needs_review["status"], "unsatisfied");
    assert_eq!(
        needs_review["review_summary"]["human_signoffs"][0]["role"],
        "security"
    );
    assert_eq!(
        failed["review_summary"]["technical_blockers"][0]["reason"],
        "origin_unverified"
    );
}

fn collect_request_with_fake_github(
    rest_response: &str,
    graphql_response: &str,
) -> (tempfile::TempDir, Value, std::path::PathBuf) {
    let temp = tempfile::tempdir().expect("temporary directory");
    let policy_repo = temp.path().join("policy");
    fs::create_dir_all(policy_repo.join(".engineering-assurance")).expect("policy directory");
    let init = Command::new("git")
        .args(["init", "--quiet", "--initial-branch=main"])
        .current_dir(&policy_repo)
        .status()
        .expect("git init starts");
    assert!(init.success(), "git init succeeds");
    let config = Command::new("git")
        .args(["config", "user.name", "Review Gate Fixture"])
        .current_dir(&policy_repo)
        .status()
        .expect("git config starts");
    assert!(config.success(), "git config succeeds");
    let config = Command::new("git")
        .args([
            "config",
            "user.email",
            "review-gate-fixture@example.invalid",
        ])
        .current_dir(&policy_repo)
        .status()
        .expect("git config starts");
    assert!(config.success(), "git config succeeds");
    fs::write(
        policy_repo.join(".engineering-assurance/approval-policy.json"),
        serde_json::to_vec(&policy()).expect("policy serializes"),
    )
    .expect("policy file writes");
    let add = Command::new("git")
        .args(["add", ".engineering-assurance/approval-policy.json"])
        .current_dir(&policy_repo)
        .status()
        .expect("git add starts");
    assert!(add.success(), "git add succeeds");
    let commit = Command::new("git")
        .args(["commit", "--quiet", "-m", "fixture policy"])
        .current_dir(&policy_repo)
        .status()
        .expect("git commit starts");
    assert!(commit.success(), "git commit succeeds");
    let base_sha = Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(&policy_repo)
        .output()
        .expect("git rev-parse starts");
    assert!(base_sha.status.success(), "git rev-parse succeeds");
    let base_sha = String::from_utf8(base_sha.stdout)
        .expect("commit id is UTF-8")
        .trim()
        .to_owned();

    let fake_bin = temp.path().join("bin");
    fs::create_dir(&fake_bin).expect("fake bin directory");
    let fake_gh = fake_bin.join("gh");
    fs::write(
        &fake_gh,
        "#!/bin/sh\ncase \"$*\" in\n  *graphql*) touch \"$FAKE_GRAPHQL_MARKER\"; printf '%s\\n' \"$FAKE_GRAPHQL_RESPONSE\" ;;\n  *'/pulls/1/reviews'*) printf '%s\\n' \"$FAKE_REST_RESPONSE\" ;;\n  *'/user/'*) printf '{\"type\":\"User\"}\\n' ;;\n  *) echo \"unexpected gh invocation\" >&2; exit 2 ;;\nesac\n",
    )
    .expect("fake gh writes");
    fs::set_permissions(&fake_gh, fs::Permissions::from_mode(0o755))
        .expect("fake gh is executable");
    let graphql_marker = temp.path().join("graphql-called");
    let original_path = std::env::var_os("PATH").expect("PATH exists");
    let path = std::env::join_paths(
        std::iter::once(fake_bin).chain(std::env::split_paths(&original_path)),
    )
    .expect("fake PATH joins");
    let collector = Command::new("bash")
        .args([
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/scripts/prepare-review-gate-request.sh"
            ),
            policy_repo.to_str().expect("policy path is UTF-8"),
            &base_sha,
            "agent-ix/ea-109-sandbox-20261114",
            "1",
        ])
        .env("PATH", path)
        .env(
            "REVIEW_GATE_HEAD_SHA",
            "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
        )
        .env("FAKE_REST_RESPONSE", rest_response)
        .env("FAKE_GRAPHQL_RESPONSE", graphql_response)
        .env("FAKE_GRAPHQL_MARKER", &graphql_marker)
        .output()
        .expect("request collector starts");
    assert!(
        collector.status.success(),
        "request collector failed: {}",
        String::from_utf8_lossy(&collector.stderr)
    );
    let request = serde_json::from_slice(&collector.stdout).expect("collector emits JSON");
    (temp, request, graphql_marker)
}

#[trace("FR-059-AC-1", "FR-065-AC-10")]
#[test]
fn agent_authored_pull_request_passes_with_distinct_human_role_approvals() {
    let result = run(&request(&[
        review("101", "security", "APPROVED", false),
        review("202", "technical", "APPROVED", false),
    ]));
    assert_eq!(result["status"], "satisfied");
    assert_eq!(
        result["assignments"].as_array().expect("assignments").len(),
        2
    );
    assert_eq!(result["assignments"][0]["account"]["id"], "101");
    assert_eq!(result["assignments"][1]["account"]["id"], "202");

    let workflow = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/.github/workflows/review-gate.yml"
    ))
    .expect("review-gate workflow exists");
    assert!(workflow.contains("  pull_request:"));
    assert!(!workflow.contains("github.event.pull_request.user.type"));
}

#[trace("FR-059-AC-6", "FR-062-AC-1")]
#[test]
fn edited_reviews_and_bot_reviews_cannot_satisfy_a_role() {
    let result = run(&request(&[
        review("101", "security", "APPROVED", true),
        review("303", "technical", "APPROVED", false),
    ]));
    assert_eq!(result["status"], "unsatisfied");
    assert_eq!(result["assignments"], json!([]));
    assert_eq!(
        result["missing"].as_array().expect("missing roles").len(),
        2
    );
}

#[trace("FR-061-AC-4", "FR-070-AC-2")]
#[test]
fn workflow_is_explicitly_opt_in_and_has_no_signing_identity() {
    let workflow = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/.github/workflows/review-gate.yml"
    ))
    .expect("review-gate workflow exists");
    assert!(workflow.contains("vars.EA_REVIEW_GATE_ENABLED == 'true'"));
    assert!(workflow.contains("contents: read"));
    assert!(workflow.contains("pull-requests: read"));
    assert!(workflow.contains("bash engine/scripts/prepare-review-gate-request.sh"));
    assert!(workflow.contains("id-token: write"));
    assert!(workflow.contains("attestations: write"));
    assert!(!workflow.contains("pull_request_target"));
    assert!(!workflow.contains("workflow_run"));
    assert!(workflow.contains("ref: ${{ github.event.pull_request.base.sha || github.sha }}"));

    let gate_source =
        std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/src/approval_gate.rs"))
            .expect("approval gate implementation exists");
    let gate_host = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/approval_gate_host.rs"
    ))
    .expect("approval gate adapter exists");
    for signing_symbol in ["sign_approval", "sign_statement", "gitsign", "cosign"] {
        assert!(!gate_source.contains(signing_symbol));
        assert!(!gate_host.contains(signing_symbol));
        assert!(!workflow.contains(signing_symbol));
    }

    let ruleset: Value =
        serde_json::from_str(include_str!("../examples/main-review-gate-ruleset.json"))
            .expect("review-gate ruleset is JSON");
    let rules = ruleset["rules"].as_array().expect("rules");
    let rule_types: Vec<_> = rules
        .iter()
        .filter_map(|rule| rule["type"].as_str())
        .collect();
    assert!(rule_types.contains(&"pull_request"));
    assert!(rule_types.contains(&"required_status_checks"));
    assert!(rule_types.contains(&"non_fast_forward"));
    assert!(rule_types.contains(&"deletion"));
    assert!(!rule_types.contains(&"merge_queue"));
    let pull_request = rules
        .iter()
        .find(|rule| rule["type"] == "pull_request")
        .expect("pull-request protection");
    assert_eq!(
        pull_request["parameters"]["dismiss_stale_reviews_on_push"],
        true
    );
    assert_eq!(
        pull_request["parameters"]["require_last_push_approval"],
        true
    );
    assert_eq!(
        pull_request["parameters"]["require_code_owner_review"],
        false
    );
    assert_eq!(
        pull_request["parameters"]["required_review_thread_resolution"],
        false
    );
    assert_eq!(
        pull_request["parameters"]["required_approving_review_count"],
        1
    );
    let status_checks = rules
        .iter()
        .find(|rule| rule["type"] == "required_status_checks")
        .expect("required review-gate status");
    assert_eq!(
        status_checks["parameters"]["strict_required_status_checks_policy"],
        true
    );
    assert_eq!(
        status_checks["parameters"]["required_status_checks"][0]["context"],
        "review-gate / review-gate"
    );
    assert_eq!(ruleset["bypass_actors"], json!([]));
}

#[trace("FR-109-AC-7", "FR-110-AC-7")]
#[test]
fn managed_signers_alone_require_the_review_gate_on_the_pull_request_run() {
    let workflow: Value =
        yaml_serde::from_str(include_str!("../.github/workflows/review-gate.yml"))
            .expect("review-gate workflow is YAML");
    let job = &workflow["jobs"]["review-gate"];
    assert_eq!(
        job["if"],
        "${{ vars.EA_REVIEW_GATE_ENABLED == 'true' || vars.EA_MANAGED_SIGNERS_ENABLED == 'true' || vars.EA_CHANGE_GATE_ENABLED == 'true' }}"
    );
    assert_eq!(job["permissions"]["checks"], "read");
    assert_eq!(job["permissions"]["id-token"], "write");
    assert_eq!(job["permissions"]["attestations"], "write");
    assert_eq!(
        workflow["on"]["pull_request"]["types"],
        json!(["opened", "reopened", "synchronize", "ready_for_review"])
    );
    assert_eq!(
        workflow["concurrency"]["group"],
        "review-gate-${{ github.event_name }}-${{ github.event.pull_request.number || github.run_id }}"
    );
    let steps = job["steps"].as_array().expect("review-gate steps");
    let step = |name| {
        steps
            .iter()
            .find(|step| step["name"] == name)
            .expect("required review-gate step")
    };
    assert_eq!(
        step("Check out the merge preview as data")["with"]["ref"],
        "${{ github.sha }}"
    );
    let collect = step("Collect source review data")["run"]
        .as_str()
        .expect("collector");
    assert!(collect.contains("prepare-review-gate-request.sh"));
    let evaluate = step("Evaluate human and technical evidence");
    assert_eq!(
        evaluate["if"],
        "${{ github.event.pull_request.number != null }}"
    );
    assert_eq!(evaluate["env"]["REVIEW_GATE_PREVIEW"], "${{ github.sha }}");
    let command = evaluate["run"].as_str().expect("evaluation command");
    assert!(command.contains("--managed-signers-repository"));
    assert!(command.contains("--change-gate-policy-checkout"));
    assert!(command.contains("jq -e '.status == \"satisfied\"'"));
    let attestation = step("Sign the exact reviewer decision");
    assert_eq!(
        attestation["with"]["predicate-type"],
        "https://schemas.agent-ix.ai/attestation/change-gate-decision/v1"
    );
    assert_eq!(
        attestation["with"]["subject-path"],
        "reviewer-decision/subject.json"
    );
    let reviewer_view = steps
        .iter()
        .find(|step| step["name"] == "Publish the unresolved reviewer view")
        .expect("reviewer view step");
    assert_eq!(
        reviewer_view["if"],
        "${{ always() && github.event.pull_request.number != null }}"
    );
    assert!(
        reviewer_view["run"]
            .as_str()
            .expect("reviewer view script")
            .contains(".review_summary // []")
    );
    assert_eq!(
        evaluate["env"]["REVIEW_GATE_HEAD_SHA"],
        "${{ github.event.pull_request.head.sha }}"
    );
    for argument in [
        "--change-gate-policy-checkout",
        "--change-gate-repository",
        "--change-gate-pull-request",
        "--change-gate-base",
        "--change-gate-head",
        "--change-gate-attempt",
    ] {
        assert!(command.contains(argument));
    }
}

#[trace("FR-059-AC-6")]
#[test]
fn unavailable_source_metadata_never_yields_approval() {
    let mut request = request(&[review("101", "security", "APPROVED", false)]);
    request["source_unavailable"] = json!(true);
    let result = run(&request);
    assert_eq!(result["status"], "unavailable");
    assert_eq!(result["assignments"], json!([]));
    assert_eq!(result["error"], "approval_source_unavailable");
}

#[trace("FR-063-AC-4")]
#[test]
fn a_successful_empty_review_list_is_available_and_fails_as_missing_roles() {
    let (_temp, request, graphql_marker) = collect_request_with_fake_github("[[]]", "");
    assert_eq!(request["source_unavailable"], false);
    assert_eq!(request["reviews"], json!([]));
    assert!(
        !graphql_marker.exists(),
        "empty reviews need no edit metadata"
    );

    let result = run(&request);
    assert_eq!(result["status"], "unsatisfied");
    assert_eq!(result["error"], Value::Null);
    assert_eq!(
        result["missing"].as_array().expect("missing roles").len(),
        2
    );
    assert!(
        result["missing"]
            .as_array()
            .expect("missing roles")
            .iter()
            .all(|role| role["reason"] == "no_approval")
    );
}

#[trace("FR-059-AC-6")]
#[test]
fn malformed_review_edit_metadata_remains_source_unavailable() {
    let rest_response = concat!(
        "[[{\"id\":1,\"user\":{\"id\":101,\"type\":\"User\"},",
        "\"state\":\"APPROVED\",\"body\":\"Signed-off-meaning: reviewed\\nRole: security\",",
        "\"submitted_at\":\"2026-11-14T03:00:00Z\",",
        "\"commit_id\":\"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb\"}]]"
    );
    let (_temp, request, graphql_marker) = collect_request_with_fake_github(rest_response, "[]");
    assert_eq!(request["source_unavailable"], true);
    assert!(
        graphql_marker.exists(),
        "review items require edit metadata"
    );

    let result = run(&request);
    assert_eq!(result["status"], "unavailable");
    assert_eq!(result["error"], "approval_source_unavailable");
}

#[trace("FR-061-AC-1", "FR-065-AC-6")]
#[test]
fn review_gate_requires_all_three_distinct_roles_before_merge() {
    let policy = json!({
        "protocol": "engineering-assurance.approval-policy/v1",
        "required_roles": ["security", "technical", "stakeholder"],
        "individuals": {
            "alice": [{"source": "github", "id": "101"}],
            "bob": [{"source": "github", "id": "202"}],
            "carol": [{"source": "github", "id": "404"}]
        },
        "roles": {
            "security": ["alice"],
            "technical": ["bob"],
            "stakeholder": ["carol"]
        },
        "agents": [{"source": "github", "id": "303"}]
    });
    let request_for_reviews = |reviews| {
        json!({
            "protocol": REQUEST_PROTOCOL,
            "current_head": "head-1",
            "policy": policy,
            "reviews": reviews,
            "account_types": [
                {"account": {"source": "github", "id": "101"}, "account_type": "human"},
                {"account": {"source": "github", "id": "202"}, "account_type": "human"},
                {"account": {"source": "github", "id": "404"}, "account_type": "human"}
            ]
        })
    };
    let all_roles = run(&request_for_reviews(vec![
        review("101", "security", "APPROVED", false),
        review("202", "technical", "APPROVED", false),
        review("404", "stakeholder", "APPROVED", false),
    ]));
    assert_eq!(all_roles["status"], "satisfied");
    assert_eq!(
        all_roles["assignments"]
            .as_array()
            .expect("assignments")
            .len(),
        3
    );

    let missing_stakeholder = run(&request_for_reviews(vec![
        review("101", "security", "APPROVED", false),
        review("202", "technical", "APPROVED", false),
    ]));
    assert_eq!(missing_stakeholder["status"], "unsatisfied");
    assert_eq!(missing_stakeholder["missing"][0]["role"], "stakeholder");
}

#[trace("FR-063-AC-1")]
#[test]
fn an_empty_required_role_fails_visibly() {
    let mut request = request(&[]);
    request["policy"]["required_roles"]
        .as_array_mut()
        .expect("required roles")
        .push(json!("stakeholder"));
    request["policy"]["roles"]["stakeholder"] = json!([]);

    let result = run(&request);
    assert_eq!(result["status"], "unsatisfied");
    assert_eq!(result["error"], "approval_role_unstaffed");
    assert_eq!(result["missing"][0]["role"], "stakeholder");
}
