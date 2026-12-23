// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX
//! CLI boundary coverage for receipt-record production.

use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Output},
};

use ix_trace_rs::trace;
use serde_json::{Value, json};
use tempfile::TempDir;

fn git(repository: &Path, args: &[&str]) -> Output {
    Command::new("git")
        .arg("-C")
        .arg(repository)
        .args(args)
        .output()
        .expect("git starts")
}

fn git_text(repository: &Path, args: &[&str]) -> String {
    let output = git(repository, args);
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .expect("git output is UTF-8")
        .trim()
        .to_owned()
}

/// A receipt policy with every member of a change receipt.
fn complete_policy() -> Value {
    json!({
        "protocol": "engineering-assurance.receipt-policy/v1",
        "gates": [{"name": "focused", "argv": ["true"]}],
        // `project` puts the id of the commit before the policy here.
        "adopted_at": "set by the project",
        "grace_minutes": 0
    })
}

fn git_policies(repository: &Path, receipt_policy: &Value) {
    let directory = repository.join(".engineering-assurance");
    fs::create_dir_all(&directory).expect("policy directory");
    fs::write(
        directory.join("receipt-policy.json"),
        receipt_policy.to_string(),
    )
    .expect("receipt policy");
    fs::write(
        directory.join("approval-policy.json"),
        json!({
            "protocol": "engineering-assurance.approval-policy/v1",
            "required_roles": ["engineer"],
            "individuals": {"alice": [{"source": "github", "id": "123"}]},
            "roles": {"engineer": ["alice"]},
            "agents": []
        })
        .to_string(),
    )
    .expect("approval policy");
    fs::write(
        directory.join("sinks.json"),
        json!({
            "protocol": "engineering-assurance.sink-config/v1",
            "private_store": {"destination": "fictional/records"}
        })
        .to_string(),
    )
    .expect("sink policy");
    fs::write(directory.join("workflow-identities.json"), json!({
        "protocol": "engineering-assurance.workflow-identities/v1",
        "identities": [
            {
                "role": "receipt_writer", "issuer": "https://token.actions.githubusercontent.com",
                "repository": "fictional/assurance", "workflow_path": ".github/workflows/change-receipt.yml",
                "ref": "refs/heads/main", "source_repository": "fictional/project",
                "source_workflow_path": ".github/workflows/change-receipt.yml", "event": "push",
                "source_ref": "refs/heads/main"
            },
            {
                "role": "statement_writer", "issuer": "https://token.actions.githubusercontent.com",
                "repository": "fictional/assurance", "workflow_path": ".github/workflows/approval-statement.yml",
                "ref": "refs/heads/main"
            },
            {
                "role": "record_publisher", "issuer": "https://token.actions.githubusercontent.com",
                "repository": "fictional/assurance", "workflow_path": ".github/workflows/record-publisher.yml",
                "ref": "refs/heads/main"
            }
        ]
    }).to_string()).expect("workflow identity policy");
}

/// A project with its policies, its record store and a stand-in for `gh`.
struct Project {
    temp: TempDir,
    source: PathBuf,
    commit: String,
    tree: String,
    remote: PathBuf,
    git_config: PathBuf,
    fake_bin: PathBuf,
    gh_log: PathBuf,
}

fn project(receipt_policy: &Value) -> Project {
    let temp = TempDir::new().expect("temporary fixture");
    let source = temp.path().join("source");
    fs::create_dir(&source).expect("source repo");
    assert!(
        Command::new("git")
            .args(["init", "-q"])
            .current_dir(&source)
            .status()
            .expect("git init")
            .success()
    );
    for (key, value) in [
        ("user.name", "Receipt Fixture"),
        ("user.email", "receipt@example.invalid"),
    ] {
        git_text(&source, &["config", key, value]);
    }
    git_text(&source, &["commit", "-qm", "adoption", "--allow-empty"]);
    let mut receipt_policy = receipt_policy.clone();
    if let Some(adopted_at) = receipt_policy.get_mut("adopted_at") {
        *adopted_at = git_text(&source, &["rev-parse", "HEAD"]).into();
    }
    git_policies(&source, &receipt_policy);
    fs::write(source.join("tracked.txt"), "receipt fixture\n").expect("tracked file");
    git_text(&source, &["add", "."]);
    git_text(&source, &["commit", "-qm", "fixture"]);
    git_text(&source, &["branch", "-M", "main"]);
    let commit = git_text(&source, &["rev-parse", "HEAD"]);
    let tree = git_text(&source, &["rev-parse", "HEAD^{tree}"]);

    let remote = temp.path().join("records.git");
    assert!(
        Command::new("git")
            .args(["init", "--bare", "-q"])
            .arg(&remote)
            .status()
            .expect("bare store")
            .success()
    );
    let git_config = temp.path().join("gitconfig");
    fs::write(
        &git_config,
        format!(
            "[url \"file://{}\"]\n    insteadOf = {}\n",
            remote.display(),
            "https://github.com/fictional/records.git"
        ),
    )
    .expect("Git URL rewrite");
    let fake_bin = temp.path().join("bin");
    fs::create_dir(&fake_bin).expect("fake tool directory");
    let fake_gh = fake_bin.join("gh");
    let gh_log = temp.path().join("gh.log");
    fs::write(&fake_gh, format!(
        "#!/bin/sh\necho \"$2\" >> \"$FAKE_GH_LOG\"\ncase \"$2\" in\n  repos/fictional/project) printf '{{\"default_branch\":\"main\",\"private\":true}}\\n' ;;\n  repos/fictional/project/branches/main) printf '{{\"protected\":true,\"commit\":{{\"sha\":\"{commit}\"}}}}\\n' ;;\n  *) exit 2 ;;\nesac\n"
    )).expect("fake gh");
    fs::set_permissions(&fake_gh, fs::Permissions::from_mode(0o755)).expect("executable gh");

    Project {
        temp,
        source,
        commit,
        tree,
        remote,
        git_config,
        fake_bin,
        gh_log,
    }
}

#[trace("FR-075-AC-9")]
#[test]
fn receipt_record_cli_reads_base_policy_and_retains_private_record_before_signing() {
    let project = project(&complete_policy());
    let output = invoke_receipt_record(&project);
    let gh_calls = || fs::read_to_string(&project.gh_log).unwrap_or_default();
    assert!(
        !output.status.success(),
        "unavailable signing identity fails closed"
    );
    let error: Value = serde_json::from_slice(&output.stdout).expect("structured CLI error");
    assert_eq!(error["capability"], "receipt-record");
    assert_ne!(
        error["code"],
        "receipt_record_request_invalid",
        "{error}; gh calls={}",
        gh_calls()
    );

    let private_file = "records/66696374696f6e616c/70726f6a656374/09090909-0909-4909-8909-090909090909/private.json";
    let retained = Command::new("git")
        .arg("--git-dir")
        .arg(&project.remote)
        .args([
            "show",
            &format!("refs/heads/engineering-assurance-private-records:{private_file}"),
        ])
        .output()
        .expect("read retained private record");
    assert!(
        retained.status.success(),
        "private input was not retained: {}; CLI={error}; gh calls={}",
        String::from_utf8_lossy(&retained.stderr),
        gh_calls()
    );
    let retained: Value = serde_json::from_slice(&retained.stdout).expect("private record JSON");
    assert_eq!(
        retained.pointer("/change_record/pullRequest"),
        Some(&json!("fictional/project#17"))
    );
}

fn commit_object_sha256(source: &Path, commit: &str) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(source)
        .args(["cat-file", "commit", commit])
        .output()
        .expect("commit object");
    assert!(output.status.success());
    engineering_assurance::attestation_signing::git_object_sha256(&output.stdout)
}

fn invoke_receipt_record(project: &Project) -> Output {
    let Project {
        temp,
        source,
        commit,
        tree,
        ..
    } = project;
    let gates = temp.path().join("gates.json");
    fs::write(
        &gates,
        json!({
            "protocol": "engineering-assurance.receipt-gate-results/v1",
            "commit": commit,
            "results": [{"name": "focused", "exitCode": 0}]
        })
        .to_string(),
    )
    .expect("gate results");
    let test_result = temp.path().join("test-result.json");
    fs::write(&test_result, json!({
        "_type": "https://in-toto.io/Statement/v1",
        "subject": [{"name": "fictional/project", "digest": {"gitCommit": commit, "gitTree": tree, "sha256": commit_object_sha256(source, commit)}}],
        "predicateType": "https://in-toto.io/attestation/test-result/v0.1",
        "predicate": {"result": "PASSED", "configuration": {}, "passedTests": ["tc_fixture"], "warnedTests": [], "failedTests": []}
    }).to_string()).expect("Test Result");
    let request = json!({
        "protocol": "engineering-assurance.receipt-record-request/v1", "repository": source,
        "github_repository": "fictional/project", "base_branch": "main", "commit": commit,
        "merged_pull_request": "fictional/project#17", "gate_results": gates,
        "test_result": test_result, "record_id": "09090909-0909-4909-8909-090909090909",
        "receipt_signer_repository": "fictional/assurance",
        "receipt_signer_workflow_path": ".github/workflows/change-receipt.yml", "receipt_signer_ref": "refs/heads/main",
        "record_publisher_repository": "fictional/assurance",
        "record_publisher_workflow_path": ".github/workflows/record-publisher.yml", "record_publisher_ref": "refs/heads/main",
        "approval_signer_repository": "fictional/assurance",
        "approval_signer_workflow_path": ".github/workflows/approval-statement.yml", "approval_signer_ref": "refs/heads/main"
    }).to_string();
    invoke("receipt-record", &request, project)
}

fn invoke_receipt_missing(project: &Project) -> Output {
    let request = json!({
        "protocol": "engineering-assurance.receipt-missing-request/v1",
        "repository": project.source, "github_repository": "fictional/project", "base_branch": "main",
        "receipt_signer_repository": "fictional/assurance",
        "receipt_signer_workflow_path": ".github/workflows/change-receipt.yml", "receipt_signer_ref": "refs/heads/main",
        "approval_signer_repository": "fictional/assurance",
        "approval_signer_workflow_path": ".github/workflows/approval-statement.yml", "approval_signer_ref": "refs/heads/main",
        "merged_pull_requests": {}
    }).to_string();
    invoke("receipt-missing", &request, project)
}

fn invoke(command: &str, request: &str, project: &Project) -> Output {
    let original_path = std::env::var_os("PATH").expect("PATH exists");
    let path = std::env::join_paths(
        std::iter::once(project.fake_bin.clone()).chain(std::env::split_paths(&original_path)),
    )
    .expect("fixture PATH");
    Command::new(env!("CARGO_BIN_EXE_engineering-assurance"))
        .args([command, "--request", request])
        .env("PATH", path)
        .env("GIT_CONFIG_GLOBAL", &project.git_config)
        .env("FAKE_GH_LOG", &project.gh_log)
        .env_remove("ACTIONS_ID_TOKEN_REQUEST_URL")
        .env_remove("ACTIONS_ID_TOKEN_REQUEST_TOKEN")
        .output()
        .expect("the command starts")
}

#[trace("FR-075-AC-10")]
#[test]
fn the_change_receipt_commands_refuse_a_policy_without_a_member_they_need() {
    let answers = |policy: &Value| {
        let project = project(policy);
        [
            invoke_receipt_record(&project),
            invoke_receipt_missing(&project),
        ]
        .map(|output| -> Value {
            serde_json::from_slice(&output.stdout).unwrap_or_else(|_| panic!("{output:?}"))
        })
    };
    let refusals = [
        "receipt_record_request_invalid",
        "receipt_missing_request_invalid",
    ];
    let without = |members: &[&str]| {
        let mut policy = complete_policy();
        let all = policy.as_object_mut().expect("policy");
        all.retain(|name, _| !members.contains(&name.as_str()));
        policy
    };
    for members in [
        &["gates", "adopted_at", "grace_minutes"][..],
        &["gates"],
        &["adopted_at"],
        &["grace_minutes"],
    ] {
        let codes = answers(&without(members)).map(|answer| answer["code"].clone());
        assert_eq!(codes, refusals, "without {members:?}");
    }

    // The complete policy in the same project: the record stops only at the
    // absent signing identity, and the check gives its result.
    let [record, missing] = answers(&complete_policy());
    assert_eq!(record["capability"], "receipt-record", "{record}");
    assert_ne!(record["code"], refusals[0], "{record}");
    assert!(missing.get("code").is_none(), "{missing}");
    assert!(missing["missing"].is_array(), "{missing}");
}
