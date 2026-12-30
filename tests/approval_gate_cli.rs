// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Process-boundary tests for the opt-in role-based review gate (FR-059, FR-061,
//! FR-062, FR-063 and FR-065).

use std::{
    fs,
    os::unix::fs::PermissionsExt,
    process::{Command, Output, Stdio},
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

fn answer(request: &Value) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_engineering-assurance"))
        .args(["review-gate", "--request", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("review-gate starts");
    serde_json::to_writer(child.stdin.as_mut().expect("stdin"), &request).expect("request encodes");
    drop(child.stdin.take());
    child.wait_with_output().expect("review-gate exits")
}

fn run(request: &Value) -> Value {
    let output = answer(request);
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

/// Commits of the author, of somebody else, of nobody known, and a merge that GitHub made.
const COMMITS: &str = r#"[[{"author":{"id":404},"committer":{"id":404,"login":"a"},"parents":[1]},{"author":{"id":202},"committer":{"id":19864447,"login":"web-flow"},"parents":[1]}],[{"author":null,"committer":null,"parents":[1]},{"author":{"id":505},"committer":{"login":"web-flow"},"parents":[1,2]}]]"#;

fn collect_request_with_fake_github(
    rest_response: &str,
    graphql_response: &str,
) -> (tempfile::TempDir, Value, std::path::PathBuf) {
    collect_with_commits(rest_response, graphql_response, COMMITS)
}

fn collect_with_commits(
    rest_response: &str,
    graphql_response: &str,
    commits: &str,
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
        "#!/bin/sh\ncase \"$*\" in\n  *graphql*) touch \"$FAKE_GRAPHQL_MARKER\"; printf '%s\\n' \"$FAKE_GRAPHQL_RESPONSE\" ;;\n  *'/pulls/1/reviews'*) printf '%s\\n' \"$FAKE_REST_RESPONSE\" ;;\n  *'/pulls/1/commits'*) printf '%s\\n' \"$FAKE_COMMITS_RESPONSE\" ;;\n  *'/pulls/1') printf '%s\\n' '{\"user\":{\"id\":404},\"commits\":4}' ;;\n  *'/user/'*) printf '{\"type\":\"User\"}\\n' ;;\n  *) echo \"unexpected gh invocation\" >&2; exit 2 ;;\nesac\n",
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
        .env("FAKE_COMMITS_RESPONSE", commits)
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
    assert!(!workflow.contains("id-token:"));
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
    assert_eq!(
        ruleset["bypass_actors"][0]["actor_type"],
        "OrganizationAdmin"
    );
    assert_eq!(ruleset["bypass_actors"][0]["actor_id"], Value::Null);
    assert_eq!(ruleset["bypass_actors"][0]["bypass_mode"], "pull_request");
}

#[trace("FR-109-AC-7")]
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
    let evaluate = step("Evaluate reviews and the signed signer policy change");
    assert_eq!(
        evaluate["if"],
        "${{ github.event.pull_request.number != null }}"
    );
    assert_eq!(evaluate["env"]["REVIEW_GATE_PREVIEW"], "${{ github.sha }}");
    let command = evaluate["run"].as_str().expect("evaluation command");
    assert!(command.contains("--managed-signers-repository"));
    assert!(command.contains("jq -e '.status == \"satisfied\"'"));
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

fn evaluate_agent_head(head: &str, conclusion: &str, approved: bool) -> Value {
    let temp = tempfile::tempdir().expect("GitHub fixtures");
    let base = "a".repeat(40);
    let repo = "fictional/project";
    let fixture = |args: &str, body: Value| {
        let file = temp.path().join(args);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, body.to_string()).unwrap();
    };
    fixture(
        &format!("api --hostname github.com repos/{repo}/pulls/17"),
        json!({
            "number":17, "changed_files":1, "base":{"sha":base,"repo":{"full_name":repo}},
            "head":{"sha":head}
        }),
    );
    fixture(
        &format!(
            "api --hostname github.com --paginate --slurp repos/{repo}/pulls/17/files?per_page=100"
        ),
        json!([[{"filename":"src/ledger.rs","status":"modified"}]]),
    );
    let check = |name: &str, result: &str| {
        json!({
            "name":name, "head_sha":head, "status":"completed", "conclusion":result,
            "app":{"id":424_242}
        })
    };
    fixture(
        &format!(
            "api --hostname github.com --paginate --slurp repos/{repo}/commits/{head}/check-runs?filter=latest&per_page=100"
        ),
        json!([{"total_count":2,"check_runs":[check("spec-validation","success"),check("spec-conformance",conclusion)]}]),
    );
    let gh = temp.path().join("gh");
    fs::write(&gh, "#!/bin/sh\nexec cat \"$FIXTURES/$*\"\n").unwrap();
    fs::set_permissions(&gh, fs::Permissions::from_mode(0o755)).unwrap();
    let path = std::env::var_os("PATH").unwrap();
    let mut input = request(&[
        review("101", "security", "APPROVED", false),
        review("202", "technical", "APPROVED", false),
    ]);
    input["current_head"] = json!(head);
    for row in input["reviews"].as_array_mut().unwrap() {
        row["pull_request"] = json!(format!("{repo}#17"));
    }
    if approved {
        for row in input["reviews"].as_array_mut().unwrap() {
            row["commit"] = json!(head);
        }
    }
    let mut child = Command::new(env!("CARGO_BIN_EXE_engineering-assurance"))
        .args([
            "review-gate",
            "--request",
            "-",
            "--change-gate-policy",
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/examples/change-gate-policy.json"
            ),
        ])
        .env("REVIEW_GATE_REPOSITORY", repo)
        .env("REVIEW_GATE_PULL_REQUEST", "17")
        .env("REVIEW_GATE_BASE_SHA", base)
        .env("FIXTURES", temp.path())
        .env(
            "PATH",
            std::env::join_paths(
                std::iter::once(temp.path().to_owned()).chain(std::env::split_paths(&path)),
            )
            .unwrap(),
        )
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    serde_json::to_writer(child.stdin.take().unwrap(), &input).unwrap();
    let result = child.wait_with_output().unwrap();
    assert!(result.status.success());
    serde_json::from_slice(&result.stdout).unwrap()
}

#[trace("FR-113-AC-1", "FR-113-AC-3")]
#[test]
fn spec_failure_holds_an_approved_pr_until_the_fixed_head_passes_and_is_reviewed() {
    let failed = evaluate_agent_head(&"b".repeat(40), "failure", true);
    assert_eq!(failed["status"], "unsatisfied", "{failed}");
    let summary = &failed["review_summary"];
    assert_eq!(summary["human_signoffs"], json!([]));
    let blockers = summary["technical_blockers"].as_array().unwrap();
    assert_eq!(blockers.len(), 1, "{failed}");
    assert_eq!(blockers[0]["check"], "spec-conformance", "{failed}");
    assert_eq!(blockers[0]["reason"], "check_failed");
    let head = "c".repeat(40);
    let pending = evaluate_agent_head(&head, "success", false);
    assert_eq!(pending["status"], "unsatisfied");
    assert_eq!(pending["review_summary"]["technical_blockers"], json!([]));
    assert_eq!(
        pending["review_summary"]["human_signoffs"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let fixed = evaluate_agent_head(&head, "success", true);
    assert_eq!(fixed["status"], "satisfied", "{fixed}");
    assert_eq!(
        fixed["review_summary"],
        json!({"technical_blockers":[],"human_signoffs":[]})
    );
}

#[trace("FR-113-AC-1", "FR-113-AC-3")]
#[test]
fn required_spec_review_uses_base_policy_and_enforces_the_result() {
    let workflow: Value =
        yaml_serde::from_str(include_str!("../.github/workflows/review-gate.yml")).unwrap();
    assert_eq!(
        workflow["permissions"],
        json!({"contents":"read","pull-requests":"read","checks":"read"})
    );
    let steps = workflow["jobs"]["review-gate"]["steps"].as_array().unwrap();
    assert_eq!(
        steps[0]["with"]["ref"],
        "${{ github.event.pull_request.base.sha || github.sha }}"
    );
    let command = steps
        .iter()
        .find(|step| step["name"] == "Evaluate reviews and the signed signer policy change")
        .unwrap()["run"]
        .as_str()
        .unwrap();
    assert!(
        command
            .contains("--change-gate-policy policy/.engineering-assurance/change-gate-policy.json")
    );
    assert!(command.contains(".review_summary // {missing, error}) | @json | @html"));
    assert!(
        command
            .trim_end()
            .ends_with("jq -e '.status == \"satisfied\"' result.json >/dev/null")
    );
}

/// Both reviewers approve, and these reviews of the first one are added.
fn with_later(reviews: &[(u64, &str, &str)]) -> Value {
    let mut all = vec![
        review("101", "security", "APPROVED", false),
        review("202", "technical", "APPROVED", false),
    ];
    all[0]["submitted_at"] = json!("2026-11-14T09:00:00Z");
    for (id, state, time) in reviews {
        let mut later = review("101", "security", state, false);
        later["review_id"] = json!(id);
        later["submitted_at"] = json!(time);
        all.push(later);
    }
    run(&request(&all))
}

/// Tracked by PLAT-3549: times were compared as text.
#[trace("FR-059-AC-11")]
#[test]
fn the_latest_review_is_the_one_with_the_latest_moment() {
    assert_eq!(with_later(&[])["status"], "satisfied");
    for later in ["2026-11-14T08:30:00-02:00", "2026-11-14T09:00:00.500Z"] {
        let result = with_later(&[(900, "CHANGES_REQUESTED", later)]);
        assert_eq!(result["status"], "unsatisfied", "{later}");
        assert_eq!(result["missing"][0]["role"], "security", "{later}");
        let restored = with_later(&[
            (900, "CHANGES_REQUESTED", later),
            (901, "APPROVED", "2026-11-14T08:45:00-02:00"),
        ]);
        assert_eq!(restored["status"], "satisfied", "{later}");
    }
    // Later as text and earlier as a moment: the approval stands.
    let earlier = with_later(&[(900, "CHANGES_REQUESTED", "2026-11-14T10:00:00+02:00")]);
    assert_eq!(earlier["status"], "satisfied");
}

#[trace("FR-059-AC-12")]
#[test]
fn a_review_without_a_time_or_one_id_for_two_reviews_gives_no_answer() {
    for (id, time) in [(900, "yesterday"), (900, ""), (101, "2026-11-14T09:00:00Z")] {
        let result = with_later(&[(id, "CHANGES_REQUESTED", time)]);
        assert_eq!(result["status"], "unavailable", "{id} {time}");
        assert_eq!(result["error"], "approval_source_unavailable");
        assert_eq!(result["assignments"], json!([]));
        assert_eq!(
            result["unavailable_accounts"],
            json!([{"source": "github", "id": "101"}])
        );
    }
    assert_eq!(
        with_later(&[(101, "APPROVED", "2026-11-14T09:00:00Z")])["status"],
        "satisfied"
    );
    // A comment decides nothing, so its time does not matter.
    assert_eq!(
        with_later(&[(900, "COMMENTED", "yesterday")])["status"],
        "satisfied"
    );
}

/// Tracked by PLAT-3570: the author, who may also approve, approved the change
/// and the gate was satisfied.
#[trace("FR-061-AC-14")]
#[test]
fn nobody_approves_their_own_change() {
    let reviews = [
        review("101", "security", "APPROVED", false),
        review("202", "technical", "APPROVED", false),
    ];
    let account = |id: &str| json!({"source": "github", "id": id});
    let ask = |authors: Value, reviews: &[Value]| {
        let mut request = request(reviews);
        request["policy"]["individuals"]["bob"] = json!([account("202"), account("205")]);
        request["policy"]["individuals"]["carol"] = json!([account("206")]);
        request["policy"]["roles"]["technical"] = json!(["bob", "carol"]);
        let types = request["account_types"].as_array_mut().expect("types");
        for id in ["205", "206"] {
            types.push(json!({"account": account(id), "account_type": "human"}));
        }
        request["authors"] = authors;
        run(&request)
    };
    // Bob wrote it, with either account.
    for author in ["202", "205"] {
        let result = ask(json!([account(author)]), &reviews);
        assert_eq!(result["status"], "unsatisfied", "{result}");
        assert_eq!(
            result["missing"],
            json!([{"role": "technical", "reason": "author_only"}])
        );
        let mut with_carol = reviews.to_vec();
        with_carol.push(review("206", "technical", "APPROVED", false));
        let result = ask(json!([account(author)]), &with_carol);
        assert_eq!(result["status"], "satisfied", "{result}");
        assert_eq!(result["assignments"][1]["individual"], "carol");
    }
    let result = ask(json!([account("999")]), &reviews);
    assert_eq!(result["status"], "satisfied", "{result}");
    // Nobody approved for the role, so the author is not the reason.
    let result = ask(json!([account("202")]), &reviews[..1]);
    assert_eq!(result["missing"][0]["reason"], "no_approval", "{result}");
}

#[trace("FR-061-AC-14")]
#[test]
fn a_request_without_an_author_says_that_nobody_checked_it() {
    let send = |request: &Value| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_engineering-assurance"))
            .args(["review-gate", "--request", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("review-gate starts");
        serde_json::to_writer(child.stdin.as_mut().expect("stdin"), request).expect("encodes");
        drop(child.stdin.take());
        child.wait_with_output().expect("review-gate exits")
    };
    let mut request = request(&[]);
    let output = send(&request);
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("names no author"));
    request["authors"] = json!([{"source": "github", "id": "101"}]);
    let output = send(&request);
    assert!(output.status.success() && output.stderr.is_empty());
    // A review whose time nothing was compared with.
    request["reviews"] = json!([review("101", "security", "APPROVED", false)]);
    let output = send(&request);
    assert!(String::from_utf8_lossy(&output.stderr).contains("evaluated_at"));
    request["evaluated_at"] = json!("2099-11-14T09:00:00Z");
    assert_eq!(send(&request).stderr, b"");
    request["reviews"] = json!([]);
    request["authors"] = json!([]);
    assert!(!send(&request).status.success());
    // A member that the protocol does not have is named as one.
    request["authors"] = json!([{"source": "github", "id": "101"}]);
    request["author"] = json!("101");
    let output = send(&request);
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(error.contains("unknown field `author`"), "{error}");
    assert!(String::from_utf8_lossy(&output.stdout).contains("review_gate_request_invalid"));

    let (_folder, collected, _) = collect_request_with_fake_github("[[]]", "{}");
    let account = |id: &str| json!({"source": "github", "id": id});
    assert_eq!(
        collected["authors"],
        json!([account("202"), account("404")])
    );
    assert_eq!(collected["source_unavailable"], false);
    assert!(
        collected["evaluated_at"]
            .as_str()
            .is_some_and(|at| at.ends_with('Z'))
    );
    let merged_by_hand = COMMITS.replace(
        r#""login":"web-flow"},"parents":[1,2]"#,
        r#""login":"c"},"parents":[1,2]"#,
    );
    let (_folder, collected, _) = collect_with_commits("[[]]", "{}", &merged_by_hand);
    assert_eq!(collected["authors"].as_array().map(Vec::len), Some(3));
    // Somebody commits under the name of another person.
    let other = COMMITS.replace(r#""committer":{"id":404"#, r#""committer":{"id":606"#);
    let (_folder, collected, _) = collect_with_commits("[[]]", "{}", &other);
    let authors = json!([account("202"), account("404"), account("606")]);
    assert_eq!(collected["authors"], authors);
    // Fewer commits than the pull request has.
    let (_folder, collected, _) = collect_with_commits("[[]]", "{}", "[[]]");
    assert_eq!(collected["source_unavailable"], true);
}

/// Tracked by PLAT-3570: an author, or a reviewer who took an approval back, was
/// written as no account can be, and the gate was satisfied without a word.
#[trace("FR-061-AC-15")]
#[test]
fn an_account_that_the_policy_cannot_know_is_refused() {
    let send = |request: &Value| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_engineering-assurance"))
            .args(["review-gate", "--request", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("review-gate starts");
        serde_json::to_writer(child.stdin.as_mut().expect("stdin"), request).expect("encodes");
        drop(child.stdin.take());
        let output = child.wait_with_output().expect("review-gate exits");
        let error = String::from_utf8_lossy(&output.stderr).into_owned();
        (output.status.success(), error)
    };
    let reviews = [
        review("101", "security", "APPROVED", false),
        review("202", "technical", "APPROVED", false),
    ];
    for (source, id) in [
        ("github", "bob"),
        ("github", "202 "),
        ("github", "0202"),
        ("github", "+202"),
        ("GitHub", "202"),
        ("gitlab", "202"),
    ] {
        let account = json!({"source": source, "id": id});
        let mut request = request(&reviews);
        request["authors"] = json!([{"source": "github", "id": "999"}, account]);
        let (is_answered, error) = send(&request);
        let named = format!("{id:?} of {source:?}");
        assert!(!is_answered && error.contains(&named), "{named}: {error}");

        if source != "gitlab" {
            let mut back = review("202", "technical", "CHANGES_REQUESTED", false);
            back["review_id"] = json!(900);
            back["account"] = account;
            request["authors"] = json!([{"source": "github", "id": "999"}]);
            request["reviews"]
                .as_array_mut()
                .expect("reviews")
                .push(back);
            let (is_answered, error) = send(&request);
            assert!(!is_answered && error.contains(&named), "{named}: {error}");
        }
    }
}

/// Tracked by PLAT-3570: the second account of an approver stood in the policy as
/// one of `GitHub`, so the change that it wrote was approved by its author.
#[trace("FR-061-AC-16")]
#[test]
fn an_account_of_the_policy_that_nothing_can_match_is_refused() {
    let reviews = [
        review("101", "security", "APPROVED", false),
        review("202", "technical", "APPROVED", false),
    ];
    for (member, account) in [
        ("individuals", json!({"source": "GitHub", "id": "909"})),
        ("individuals", json!({"source": "github", "id": "0909"})),
        ("agents", json!({"source": "GitHub", "id": "909"})),
    ] {
        let mut request = request(&reviews);
        request["authors"] = json!([{"source": "github", "id": "909"}]);
        let accounts = if member == "agents" {
            &mut request["policy"][member]
        } else {
            let people = request["policy"][member].as_object_mut().expect("people");
            people.values_mut().next().expect("a person")
        };
        if accounts.is_null() {
            *accounts = json!([]);
        }
        accounts.as_array_mut().expect("accounts").push(account);
        let output = answer(&request);
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("nothing can match"));
    }
}

/// Tracked by PLAT-3588: the filter that reads the edits had one bracket too few,
/// so the answer was "unavailable" for each pull request with a review.
#[trace("FR-059-AC-14")]
#[test]
fn a_review_whose_edits_github_states_reaches_the_gate() {
    let graphql = |ids: &[u64], edits: u64| {
        let nodes: Vec<_> = (ids.iter())
            .map(|id| {
                json!({"fullDatabaseId": id, "lastEditedAt": null, "userContentEdits":
                    {"totalCount": edits, "pageInfo": {"hasNextPage": edits > 1}}})
            })
            .collect();
        let reviews = json!({"totalCount": nodes.len(), "pageInfo": {"hasNextPage": false},
            "nodes": nodes});
        json!([{"data": {"repository": {"pullRequest": {"reviews": reviews}}}}]).to_string()
    };
    let one = |id: u64, account: u64, role: &str| {
        json!({"id": id, "user": {"id": account, "type": "User"}, "state": "APPROVED",
            "body": format!("Signed-off-meaning: reviewed\nRole: {role}"),
            "submitted_at": "2026-11-14T03:00:00Z",
            "commit_id": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"})
    };
    let rest = json!([[one(1, 101, "security")], [one(2, 202, "technical")]]).to_string();
    let commits = COMMITS.replace(r#"{"id":202}"#, r#"{"id":404}"#);
    for (ids, edits, status, edited) in [
        (&[1, 2][..], 0, "satisfied", Some(false)),
        (&[1, 2][..], 2, "unsatisfied", Some(true)),
        (&[1][..], 0, "unavailable", None),
        (&[1, 3][..], 0, "unavailable", None),
    ] {
        let (_folder, collected, _) = collect_with_commits(&rest, &graphql(ids, edits), &commits);
        assert_eq!(collected["source_unavailable"], edited.is_none(), "{ids:?}");
        if let Some(edited) = edited {
            assert_eq!(collected["reviews"][1]["body_edited"], edited);
        }
        assert_eq!(run(&collected)["status"], status, "{ids:?} {edits}");
    }
}

/// Tracked by PLAT-3549: of two decisions at one moment the one with the larger
/// number counted, a time in the future was the latest, and a stranger's
/// unreadable time stopped the gate.
#[trace("FR-059-AC-13")]
#[test]
fn two_decisions_at_one_moment_and_a_time_in_the_future_give_no_answer() {
    let at = "2026-11-14T09:00:00Z";
    for (id, time) in [(5, at), (900, at), (5, "2026-11-14T11:00:00+02:00")] {
        let result = with_later(&[(id, "CHANGES_REQUESTED", time)]);
        assert_eq!(result["status"], "unavailable", "{id} {time}");
        let account = json!([{"source": "github", "id": "101"}]);
        assert_eq!(result["unavailable_accounts"], account);
    }
    // An earlier disagreement is settled by the later review, and two approvals agree.
    let settled = with_later(&[
        (900, "CHANGES_REQUESTED", at),
        (901, "APPROVED", "2026-11-14T09:00:01Z"),
    ]);
    assert_eq!(settled["status"], "satisfied");
    assert_eq!(with_later(&[(900, "APPROVED", at)])["status"], "satisfied");

    let mut future = request(&[
        review("101", "security", "APPROVED", false),
        review("202", "technical", "APPROVED", false),
    ]);
    future["reviews"][0]["submitted_at"] = json!(at);
    for (read, status) in [
        (at, "satisfied"),
        ("2026-11-14T08:55:00Z", "satisfied"),
        ("2026-11-14T08:54:59Z", "unavailable"),
    ] {
        future["evaluated_at"] = json!(read);
        assert_eq!(run(&future)["status"], status, "{read}");
    }

    let mut stranger = review("777", "security", "CHANGES_REQUESTED", false);
    stranger["submitted_at"] = json!("yesterday");
    let result = run(&request(&[
        review("101", "security", "APPROVED", false),
        review("202", "technical", "APPROVED", false),
        stranger,
    ]));
    assert_eq!(result["status"], "satisfied", "{result}");
}
