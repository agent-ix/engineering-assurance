// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Deployment and access review controls over the native command boundary.

use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use ix_trace_rs::trace;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

#[path = "support/control_period_cli.rs"]
mod control_period;

const AUTHOR: &str = "ix://example-org/governance/person-author";
const APPROVER: &str = "ix://example-org/governance/person-approver";
const DEPLOYER: &str = "ix://example-org/governance/person-deployer";
const OWNER: &str = "ix://example-org/governance/person-owner";
const SCOPE: &str = "ix://example-org/governance/team-operations";
const SYSTEM: &str = "ix://example-org/governance/system-orders";
const START: &str = "2025-01-01T00:00:00Z";
const AUTHOR_AT: &str = "2025-02-01T01:00:00Z";
const APPROVED_AT: &str = "2025-02-02T02:00:00Z";
const DEPLOYED_AT: &str = "2025-02-03T03:00:00Z";
const COMPLETED_AT: &str = "2025-02-03T03:01:00Z";

fn role(name: &str) -> String {
    format!("ix://example-org/governance/role-{name}")
}

fn governance() -> Value {
    let assignments: Vec<_> = [
        (AUTHOR, "author"),
        (APPROVER, "approver"),
        (DEPLOYER, "deployer"),
        (OWNER, "owner"),
    ]
    .into_iter()
    .map(|(principal, duty)| {
        json!({
            "id": format!("ix://example-org/governance/assignment-{duty}"),
            "assigned_principal": principal, "assigned_role": role(duty),
            "applies_to_scope": SCOPE, "start": START,
        })
    })
    .collect();
    json!({
        "source": "fictional validated governance snapshot 1", "system": SYSTEM, "scope": SCOPE,
        "roles": {"author": role("author"), "approver": role("approver"), "deployer": role("deployer"), "system_owner": role("owner")},
        "principals": [
            {"id": AUTHOR, "kind": "person", "accounts": [{"source": "github", "id": "101"}, {"source": "review-system", "id": "author-x"}]},
            {"id": APPROVER, "kind": "person", "accounts": [{"source": "github", "id": "102"}]},
            {"id": DEPLOYER, "kind": "person", "accounts": [{"source": "github", "id": "103"}]},
            {"id": OWNER, "kind": "person", "accounts": []}
        ],
        "assignments": assignments
    })
}

fn actor(source: &str, account: &str, at: &str) -> Value {
    json!({"account": {"source": source, "id": account}, "account_type": "human", "source_reference": "fictional event", "at": at})
}

fn deployment() -> Value {
    let sha = "a".repeat(40);
    json!({
        "protocol": "engineering-assurance.controls-deploy-request/v1",
        "event": {
            "repository": {"full_name": "example-org/orders"},
            "deployment": {"id": 456, "ref": "refs/tags/v1", "sha": sha, "environment": "prod", "created_at": DEPLOYED_AT, "creator": {"id": 103, "type": "User", "login": "ignored"}},
            "deployment_status": {"id": 789, "state": "success", "environment": "prod", "created_at": COMPLETED_AT}
        },
        "production_environments": ["prod"],
        "release": {
            "repository": "example-org/orders", "tag": "v1", "commit": sha, "evidence": "fictional release proof",
            "changes": [ {"id": "change-1", "author": actor("github", "101", AUTHOR_AT), "approvers": [actor("github", "102", APPROVED_AT)]} ]
        },
        "governance": governance()
    })
}

fn run(command: &str, request: &Value, expected_exit: i32) -> Value {
    serde_json::from_slice(&run_raw(command, &request.to_string(), expected_exit))
        .expect("result JSON")
}

fn run_raw(command: &str, request: &str, expected_exit: i32) -> Vec<u8> {
    let mut process = Command::new(env!(
        "CARGO_BIN_EXE_engineering-assurance-production-controls"
    ));
    process.args([command, "--request", request]);
    if command == "controls-access-review-verify" {
        process.arg("--approval-verifier").arg(
            std::env::var_os("EA_CONTROL_VERIFIER").expect(
                "EA_CONTROL_VERIFIER must name the root EA binary built from this checkout",
            ),
        );
    }
    let output = process.output().expect("launch controls command");
    assert_eq!(
        output.status.code(),
        Some(expected_exit),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

#[test]
#[trace("FR-106-AC-1", "FR-106-AC-7")]
fn production_event_is_joined_to_exact_release_and_records_source_facts() {
    let request = deployment();
    let result = run("controls-deploy", &request, 0);
    let mut child = Command::new(env!(
        "CARGO_BIN_EXE_engineering-assurance-production-controls"
    ))
    .args(["controls-deploy", "--request", "-"])
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .spawn()
    .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(&serde_json::to_vec(&request).unwrap())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap(),
        result
    );
    assert_eq!(result["satisfied"], true);
    let event = &result["deployment"];
    assert_eq!(event["repository"], "example-org/orders");
    assert_eq!(event["tag"], "v1");
    assert_eq!(event["commit"], "a".repeat(40));
    assert_eq!(event["environment"], "prod");
    assert_eq!(event["deployment_id"], 456);
    assert_eq!(event["status_id"], 789);
    assert_eq!(event["completed_at"], COMPLETED_AT);
    assert_eq!(event["deployer"]["account"]["id"], "103");
    assert_eq!(event["deployer"]["account"]["source"], "github");
    assert_eq!(result["governance"]["system"], SYSTEM);
    assert_eq!(event["deployer"]["at"], DEPLOYED_AT);
    for (path, value) in [
        ("/event/deployment_status/state", json!("failure")),
        ("/event/deployment_status/environment", json!("staging")),
        ("/event/deployment/ref", json!("v2")),
        ("/event/deployment/sha", json!("b".repeat(40))),
        ("/event/repository/full_name", json!("elsewhere/orders")),
        ("/release/changes", json!([])),
    ] {
        let mut bad = request.clone();
        *bad.pointer_mut(path).expect("fixture pointer") = value;
        assert_eq!(
            run("controls-deploy", &bad, 2)["protocol"],
            "engineering-assurance.error/v1",
            "{path}"
        );
    }
    let mut staging = request.clone();
    staging["event"]["deployment"]["environment"] = json!("staging");
    staging["event"]["deployment_status"]["environment"] = json!("staging");
    assert_eq!(
        run("controls-deploy", &staging, 2)["code"],
        "controls_event_invalid"
    );
    let mut bad = request;
    bad["unrecognized"] = json!(true);
    assert_eq!(
        run("controls-deploy", &bad, 2)["code"],
        "controls_request_invalid"
    );
}

fn has_finding(result: &Value, reason: &str, duty: &str, other: Option<&str>) -> bool {
    result["changes"][0]["findings"]
        .as_array()
        .unwrap()
        .iter()
        .any(|f| {
            f["reason"] == reason
                && f["duty"] == duty
                && f.get("other_duty").and_then(Value::as_str) == other
        })
}

#[test]
#[trace("FR-106-AC-2", "FR-106-AC-7")]
fn each_duty_overlap_is_flagged_even_across_account_aliases() {
    let mut request = deployment();
    request["release"]["changes"][0]["author"] = actor("review-system", "author-x", AUTHOR_AT);
    request["event"]["deployment"]["creator"]["id"] = json!(101);
    let mut assignment = request["governance"]["assignments"][2].clone();
    assignment["assigned_principal"] = json!(AUTHOR);
    request["governance"]["assignments"][2] = assignment;
    let result = run("controls-deploy", &request, 0);
    assert_eq!(result["satisfied"], false);
    assert!(has_finding(
        &result,
        "overlapping_duties",
        "author",
        Some("deployer")
    ));
    assert_eq!(
        result["changes"][0]["findings"].as_array().unwrap().len(),
        1
    );
    request["release"]["changes"][0]["approvers"] = json!([actor("github", "101", APPROVED_AT)]);
    let result = run("controls-deploy", &request, 0);
    assert!(has_finding(
        &result,
        "overlapping_duties",
        "author",
        Some("approver")
    ));
    assert!(has_finding(
        &result,
        "overlapping_duties",
        "approver",
        Some("deployer")
    ));
    let mut mixed = deployment();
    let mut second = mixed["release"]["changes"][0].clone();
    second["id"] = json!("change-2");
    second["author"] = actor("github", "103", AUTHOR_AT);
    mixed["release"]["changes"]
        .as_array_mut()
        .unwrap()
        .push(second);
    let mut assignment = mixed["governance"]["assignments"][0].clone();
    assignment["id"] = json!("ix://example-org/governance/assignment-author-deployer");
    assignment["assigned_principal"] = json!(DEPLOYER);
    mixed["governance"]["assignments"]
        .as_array_mut()
        .unwrap()
        .push(assignment);
    let mixed_result = run("controls-deploy", &mixed, 0);
    assert_eq!(mixed_result["satisfied"], false);
    assert_eq!(mixed_result["changes"][0]["satisfied"], true);
    assert_eq!(
        mixed_result["changes"][1]["findings"][0]["reason"],
        "overlapping_duties"
    );
}

#[test]
#[trace("FR-106-AC-3")]
fn missing_nonperson_unmapped_and_unauthorized_actors_are_exceptions() {
    let base = deployment();
    for (path, value) in [
        (
            "/governance/assignments/2/applies_to_scope",
            json!("ix://example-org/governance/team-other"),
        ),
        (
            "/governance/assignments/2/assigned_role",
            json!(role("author")),
        ),
        ("/governance/assignments/2/end", json!(DEPLOYED_AT)),
    ] {
        let mut bad = base.clone();
        if path.ends_with("end") {
            bad["governance"]["assignments"][2]["end"] = value;
        } else {
            *bad.pointer_mut(path).unwrap() = value;
        }
        assert!(
            has_finding(
                &run("controls-deploy", &bad, 0),
                "unauthorized",
                "deployer",
                None
            ),
            "{path}"
        );
    }
    let mut bad = base.clone();
    bad["release"]["changes"][0]["approvers"] = json!([]);
    bad["event"]["deployment"]["creator"]["id"] = json!(888);
    bad["event"]["deployment"]["creator"]["type"] = json!("Bot");
    let result = run("controls-deploy", &bad, 0);
    assert!(has_finding(&result, "missing_approval", "approver", None));
    assert!(has_finding(&result, "non_person", "deployer", None));
    assert!(has_finding(&result, "unknown_principal", "deployer", None));
    let mut bad = base;
    bad["governance"]["principals"][0]["accounts"][0]["id"] = json!(103.to_string());
    assert_eq!(
        run("controls-deploy", &bad, 2)["code"],
        "controls_governance_invalid"
    );
}

fn review_request() -> Value {
    json!({
        "protocol": "engineering-assurance.controls-access-review-request/v1",
        "input": {
            "governance": governance(),
            "review": {
                "protocol": "engineering-assurance.access-review/v1", "id": "review-1", "system": SYSTEM, "owner": OWNER,
                "period_start": START, "period_end": "2025-02-01T00:00:00Z", "reviewed_at": AUTHOR_AT, "next_due_at": "2025-03-01T00:00:00Z",
                "access": {
                    "code": [{"principal": AUTHOR, "permission": "code-write", "description": "fictional repository write", "decision": {"decision": "retain"}}],
                    "production": [{"principal": DEPLOYER, "permission": "deploy", "description": "fictional production access", "decision": {"decision": "remove_open"}}],
                    "data": [{"principal": APPROVER, "permission": "data-write", "description": "fictional data access", "decision": {"decision": "remove_completed", "removed_at": START, "evidence": "fictional removal event"}}]
                }
            }
        }
    })
}

#[test]
#[trace("FR-106-AC-4", "FR-106-AC-5")]
fn review_carries_all_inventories_and_removal_evidence_and_refuses_bad_inputs() {
    let request = review_request();
    let bytes = run_raw("controls-access-review", &request.to_string(), 0);
    let result: Value = serde_json::from_slice(&bytes).unwrap();
    // This literal is an independent canonical-byte oracle for this fixture,
    // including the null predecessor and sorted keys at every nesting level.
    let canonical_review = concat!(
        r#"{"access":{"code":[{"decision":{"decision":"retain"},"description":"fictional repository write","permission":"code-write","principal":"ix://example-org/governance/person-author"}],"data":[{"decision":{"decision":"remove_completed","evidence":"fictional removal event","removed_at":"2025-01-01T00:00:00Z"},"description":"fictional data access","permission":"data-write","principal":"ix://example-org/governance/person-approver"}],"production":[{"decision":{"decision":"remove_open"},"description":"fictional production access","permission":"deploy","principal":"ix://example-org/governance/person-deployer"}]}"#,
        r#","id":"review-1","next_due_at":"2025-03-01T00:00:00Z","owner":"ix://example-org/governance/person-owner","period_end":"2025-02-01T00:00:00Z","period_start":"2025-01-01T00:00:00Z","previous_review_id":null,"protocol":"engineering-assurance.access-review/v1","reviewed_at":"2025-02-01T01:00:00Z","system":"ix://example-org/governance/system-orders"}"#,
    );
    let digest = format!("sha256:{:x}", Sha256::digest(canonical_review.as_bytes()));
    assert_eq!(
        digest,
        "sha256:70ef925145aed13d17e941d1e174ebfb8dc6fad41e6a3254dce3cfb8321c3596"
    );
    assert_eq!(result["digest"], digest);
    assert!(
        String::from_utf8(bytes.clone())
            .unwrap()
            .contains(&format!("\"review\":{canonical_review},"))
    );
    let reversed_fields = request["input"]["review"]
        .as_object()
        .unwrap()
        .iter()
        .rev()
        .map(|(key, value)| format!("{}:{value}", serde_json::to_string(key).unwrap()))
        .collect::<Vec<_>>()
        .join(",");
    let reordered = format!(
        r#"{{"protocol":{},"input":{{"review":{{{reversed_fields}}},"governance":{}}}}}"#,
        request["protocol"], request["input"]["governance"]
    );
    assert_ne!(reordered, request.to_string());
    assert_eq!(run_raw("controls-access-review", &reordered, 0), bytes);
    assert_eq!(
        result["review"]["access"],
        request["input"]["review"]["access"]
    );
    assert!(
        result["tag_message"]
            .as_str()
            .unwrap()
            .contains(result["digest"].as_str().unwrap())
    );
    assert_eq!(result, run("controls-access-review", &request, 0));
    for (path, replacement, code) in [
        (
            "/input/review/owner",
            json!(AUTHOR),
            "controls_owner_unauthorized",
        ),
        (
            "/input/review/period_end",
            json!(START),
            "controls_review_invalid",
        ),
        (
            "/input/review/access/data/0/decision/evidence",
            json!(""),
            "controls_review_invalid",
        ),
    ] {
        let mut bad = request.clone();
        *bad.pointer_mut(path).unwrap() = replacement;
        assert_eq!(
            run("controls-access-review", &bad, 2)["code"],
            code,
            "{path}"
        );
    }
    let mut bad = request.clone();
    bad["input"]["review"]["access"]
        .as_object_mut()
        .unwrap()
        .remove("data");
    assert_eq!(
        run("controls-access-review", &bad, 2)["code"],
        "controls_request_invalid"
    );
    let mut bad = request;
    let entry = bad["input"]["review"]["access"]["code"][0].clone();
    bad["input"]["review"]["access"]["code"]
        .as_array_mut()
        .unwrap()
        .push(entry);
    assert_eq!(
        run("controls-access-review", &bad, 2)["code"],
        "controls_review_invalid"
    );
}

#[test]
#[trace("FR-106-AC-5")]
fn next_review_must_keep_prior_open_removal_until_completed() {
    let mut request = review_request();
    request["input"]["previous"] = request["input"]["review"].clone();
    let next = &mut request["input"]["review"];
    next["id"] = json!("review-2");
    next["previous_review_id"] = json!("review-1");
    next["period_start"] = next["period_end"].clone();
    next["period_end"] = json!("2025-03-01T00:00:00Z");
    next["reviewed_at"] = json!("2025-03-01T01:00:00Z");
    next["next_due_at"] = json!("2025-04-01T00:00:00Z");
    assert_eq!(
        run("controls-access-review", &request, 0)["review"]["id"],
        "review-2"
    );
    let mut bad = request.clone();
    bad["input"]["review"]["access"]["production"] = json!([]);
    assert_eq!(
        run("controls-access-review", &bad, 2)["code"],
        "controls_review_invalid"
    );
    request["input"]["review"]["access"]["production"][0]["decision"] = json!({"decision": "remove_completed", "removed_at": "2025-02-08T01:00:00Z", "evidence": "fictional removal proof"});
    let mut bad = request.clone();
    bad["input"]["review"]["access"]["production"][0]["decision"]["removed_at"] = json!(START);
    assert_eq!(
        run("controls-access-review", &bad, 2)["code"],
        "controls_review_invalid"
    );
    assert_eq!(
        run("controls-access-review", &request, 0)["review"]["access"]["production"][0]["decision"]
            ["decision"],
        "remove_completed"
    );
}

fn external(cwd: &Path, program: &str, args: &[&str]) {
    external_at(cwd, program, args, COMPLETED_AT);
}

fn external_at(cwd: &Path, program: &str, args: &[&str], committed_at: &str) {
    let output = Command::new(program)
        .current_dir(cwd)
        .env("GIT_COMMITTER_DATE", committed_at)
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{program} {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn signed_review_tags(root: &Path, message: &str) -> PathBuf {
    signed_review_tags_at(root, message, COMPLETED_AT)
}

fn signed_review_tags_at(root: &Path, message: &str, tagged_at: &str) -> PathBuf {
    external_at(root, "git", &["init", "-q"], tagged_at);
    external_at(
        root,
        "git",
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "--allow-empty",
            "-qm",
            "base",
        ],
        tagged_at,
    );
    for name in ["owner", "other"] {
        external_at(
            root,
            "ssh-keygen",
            &["-q", "-t", "ed25519", "-N", "", "-f", name],
            tagged_at,
        );
    }
    let signers = root.join("allowed_signers");
    fs::write(
        &signers,
        format!(
            "{OWNER} {}{AUTHOR} {}",
            fs::read_to_string(root.join("owner.pub")).unwrap(),
            fs::read_to_string(root.join("other.pub")).unwrap()
        ),
    )
    .unwrap();
    for (tag, key, text) in [
        ("valid", "owner", message.to_owned()),
        ("other", "other", message.to_owned()),
        (
            "meaning",
            "owner",
            message.replace("Access review confirmed", "Unrelated approval"),
        ),
    ] {
        external_at(
            root,
            "git",
            &[
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "-c",
                "gpg.format=ssh",
                "-c",
                &format!("user.signingkey={}", root.join(key).display()),
                "tag",
                "-s",
                "-m",
                &text,
                tag,
            ],
            tagged_at,
        );
    }
    external_at(
        root,
        "git",
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "tag.gpgSign=false",
            "tag",
            "-a",
            "-m",
            message,
            "unsigned",
        ],
        tagged_at,
    );
    signers
}

#[test]
#[trace("FR-106-AC-6", "FR-106-AC-8")]
fn recorded_review_verifies_only_with_its_owners_real_signature() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path();
    let request = review_request();
    let prepared = run("controls-access-review", &request, 0);
    let retained = root.join("review.json");
    fs::write(&retained, serde_json::to_vec(&prepared["review"]).unwrap()).unwrap();
    let signers = signed_review_tags(root, prepared["tag_message"].as_str().unwrap());
    let mut verify = json!({"protocol": "engineering-assurance.controls-access-review-verify-request/v1", "input": request["input"], "repository": root, "tag": "valid", "allowed_signers": signers});
    verify["input"]["review"] = serde_json::from_slice(&fs::read(retained).unwrap()).unwrap();
    let accepted = run("controls-access-review-verify", &verify, 0);
    assert_eq!(accepted["status"], "verified", "{accepted}");
    assert_eq!(accepted["approval"]["approver"], OWNER);
    assert_eq!(accepted["review_digest"], prepared["digest"]);
    verify["tag"] = json!("refs/tags/valid");
    let qualified = run("controls-access-review-verify", &verify, 0);
    assert_eq!(qualified["status"], "verified");
    assert_eq!(
        qualified["approval"]["tag_object_id"],
        accepted["approval"]["tag_object_id"]
    );
    verify["tag"] = json!("valid");
    for executable in [root.join("missing-verifier"), "relative-verifier".into()] {
        let output = Command::new(env!(
            "CARGO_BIN_EXE_engineering-assurance-production-controls"
        ))
        .args([
            "controls-access-review-verify",
            "--request",
            &verify.to_string(),
            "--approval-verifier",
        ])
        .arg(executable)
        .output()
        .unwrap();
        assert_eq!(output.status.code(), Some(2));
        let refusal: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(refusal["code"], "controls_approval_unavailable");
    }
    let mut forged = verify.clone();
    forged["approval"] = accepted["approval"].clone();
    assert_eq!(
        run("controls-access-review-verify", &forged, 2)["code"],
        "controls_request_invalid"
    );
    let mut expired_owner = verify.clone();
    expired_owner["input"]["governance"]["assignments"][3]["end"] = json!(APPROVED_AT);
    assert_eq!(
        run("controls-access-review-verify", &expired_owner, 0)["status"],
        "unverified"
    );
    for tag in ["other", "meaning", "unsigned"] {
        verify["tag"] = json!(tag);
        let refused = run("controls-access-review-verify", &verify, 0);
        assert_eq!(refused["status"], "unverified", "{refused}");
    }
    verify["tag"] = json!("valid");
    verify["input"]["review"]["access"]["code"][0]["description"] =
        json!("changed permission description");
    assert_eq!(
        run("controls-access-review-verify", &verify, 0)["status"],
        "unverified"
    );
}
