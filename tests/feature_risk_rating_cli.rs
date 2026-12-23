// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Process-boundary acceptance tests for signed feature risk ratings.
//!
//! External acceptance contract: PLAT-1448 FR‑021 and its linked FR‑027 ACs.
//! Local trace attributes name the Engineering Assurance signature and CLI
//! requirements exercised by these tests; the external requirement is not a
//! local `FR‑027`, which identifies atomic publish in this repository.

#[path = "support/temporary_folder.rs"]
mod temporary_folder;

use std::{
    fs,
    os::unix::fs::PermissionsExt as _,
    path::{Path, PathBuf},
    process::{Command, Output},
};

use ix_trace_rs::trace;
use serde_json::{Value, json};

#[path = "support/verifier_marker.rs"]
mod verifier_marker;

#[path = "support/unread_signer.rs"]
mod unread_signer;

use unread_signer::add_unread_entry;

struct Fixture {
    root: tempfile::TempDir,
}

impl Fixture {
    fn repo(&self) -> PathBuf {
        self.root.path().join("repo")
    }

    fn key(&self) -> PathBuf {
        self.root.path().join("signer")
    }

    fn other_key(&self) -> PathBuf {
        self.root.path().join("other")
    }

    fn allowed_signers(&self) -> PathBuf {
        self.root.path().join("allowed_signers")
    }
}

fn run(program: &str, cwd: &Path, args: &[&str]) -> Output {
    Command::new(program)
        .args(args)
        .current_dir(cwd)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env_remove("GIT_DIR")
        .output()
        .expect("process starts")
}

fn git(repo: &Path, args: &[&str]) -> String {
    let output = run("git", repo, args);
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).expect("git output is UTF-8")
}

fn fixture() -> Fixture {
    let root = tempfile::tempdir().expect("temporary fixture directory");
    let fixture = Fixture { root };
    let key = fixture.key();
    for path in [&key, &fixture.other_key()] {
        let output = run(
            "ssh-keygen",
            fixture.root.path(),
            &[
                "-q",
                "-t",
                "ed25519",
                "-N",
                "",
                "-C",
                "rating-test",
                "-f",
                path.to_str().expect("key path is UTF-8"),
            ],
        );
        assert!(output.status.success(), "ssh-keygen: {output:?}");
    }
    let public = fs::read_to_string(key.with_extension("pub")).expect("public key");
    set_allowed_signers(&fixture, "alice@example.test", &public);
    fs::create_dir_all(fixture.repo().join("spec/validation")).expect("validation directory");
    git(&fixture.repo(), &["init", "-q", "-b", "main"]);
    git(&fixture.repo(), &["config", "user.name", "Rating Test"]);
    git(
        &fixture.repo(),
        &["config", "user.email", "rating@example.test"],
    );
    git(&fixture.repo(), &["config", "gpg.format", "ssh"]);
    git(
        &fixture.repo(),
        &[
            "config",
            "user.signingkey",
            key.to_str().expect("key path is UTF-8"),
        ],
    );
    fs::write(fixture.repo().join("README.md"), "fixture repository\n").expect("base file");
    git(&fixture.repo(), &["add", "README.md"]);
    git(
        &fixture.repo(),
        &["commit", "--quiet", "--no-gpg-sign", "-m", "fixture base"],
    );
    fixture
}

fn set_allowed_signers(fixture: &Fixture, principal: &str, public_key: &str) {
    fs::write(
        fixture.allowed_signers(),
        format!("{principal} {public_key}"),
    )
    .expect("allowed-signers file");
}

fn public_key(path: &Path) -> String {
    fs::read_to_string(path.with_extension("pub")).expect("public key")
}

fn rating_file(fixture: &Fixture) -> PathBuf {
    let path = fixture.repo().join("spec/validation/FRR-001.md");
    fs::write(
        &path,
        "---\nid: FRR-001\ntype: FeatureRiskRating\nstatus: accepted\nrated_by: alice@example.test\n---\n\n# Rating\n",
    )
    .expect("rating document");
    path
}

fn commit_rating(fixture: &Fixture, include_meaning: bool) {
    git(&fixture.repo(), &["add", "spec/validation/FRR-001.md"]);
    let mut args = vec![
        "commit",
        "--quiet",
        "-S",
        "-m",
        "Accept feature risk rating",
    ];
    if include_meaning {
        args.extend(["-m", "Signed-off-meaning: feature-risk-rating-accepted"]);
    }
    git(&fixture.repo(), &args);
}

/// A file name below the rating folder and what creates it.
type Creation<'a> = (&'a str, &'a dyn Fn(&Path));

fn acceptance(fixture: &Fixture) -> (Output, Value) {
    let request = json!({
        "protocol": "engineering-assurance.rating-acceptance-request/v1",
        "repository": fixture.repo(),
        "allowed_signers": fixture.allowed_signers(),
    });
    let request = serde_json::to_string(&request).expect("request JSON");
    let output = Command::new(env!("CARGO_BIN_EXE_engineering-assurance"))
        .args(["rating-acceptance", "--request", &request])
        .output()
        .expect("rating-acceptance starts");
    let result = serde_json::from_slice(&output.stdout).expect("acceptance JSON");
    (output, result)
}

fn verify_head(fixture: &Fixture) -> Value {
    let request = json!({
        "protocol": "engineering-assurance.signature-verify-request/v1",
        "repository": fixture.repo(),
        "revision": "HEAD",
        "kind": "commit",
        "allowed_signers": fixture.allowed_signers(),
    });
    let request = serde_json::to_string(&request).expect("request JSON");
    let output = Command::new(env!("CARGO_BIN_EXE_engineering-assurance"))
        .args(["signature-verify", "--request", &request])
        .output()
        .expect("signature-verify starts");
    assert!(output.status.success(), "{output:?}");
    serde_json::from_slice(&output.stdout).expect("signature verification JSON")
}

#[test]
/// PLAT-1448 FR‑021 / FR‑027 AC-1: a mapped signed commit with the required meaning is accepted.
/// PLAT-1448 FR‑021 / FR‑027 AC-10: a later unsigned edit invalidates acceptance.
#[trace(
    "FR-036-AC-1",
    "FR-036-AC-2",
    "FR-037-AC-1",
    "FR-037-AC-5",
    "FR-090-AC-1"
)]
fn signed_rating_is_accepted_and_a_later_worktree_edit_invalidates_it() {
    let fixture = fixture();
    let path = rating_file(&fixture);
    commit_rating(&fixture, true);
    let verified = verify_head(&fixture);
    assert_eq!(verified["status"], "signed_valid", "{verified}");
    assert_eq!(
        verified["signer"]["principal"], "alice@example.test",
        "{verified}"
    );

    let (accepted, result) = acceptance(&fixture);
    assert!(accepted.status.success(), "{accepted:?}");
    assert_eq!(result["results"][0]["status"], "accepted", "{result}");

    fs::write(
        &path,
        "---\nid: FRR-001\ntype: FeatureRiskRating\nstatus: accepted\nrated_by: alice@example.test\n---\n\n# Rating\n\nChanged after the signed commit.\n",
    )
    .expect("later unsigned edit");
    let (invalidated, result) = acceptance(&fixture);
    assert_eq!(invalidated.status.code(), Some(1), "{invalidated:?}");
    assert_eq!(result["results"][0]["status"], "not_accepted", "{result}");
    assert_eq!(result["results"][0]["reason"], "not_committed", "{result}");

    git(&fixture.repo(), &["add", "spec/validation/FRR-001.md"]);
    git(
        &fixture.repo(),
        &[
            "commit",
            "--quiet",
            "--no-gpg-sign",
            "-m",
            "unsigned rating edit",
        ],
    );
    let (unsigned_edit, result) = acceptance(&fixture);
    assert_eq!(unsigned_edit.status.code(), Some(1), "{unsigned_edit:?}");
    assert_eq!(result["results"][0]["reason"], "unsigned", "{result}");
}

#[test]
#[trace("FR-090-AC-1")]
fn a_git_setting_that_shows_signatures_does_not_hide_an_accepted_rating() {
    let fixture = fixture();
    rating_file(&fixture);
    commit_rating(&fixture, true);
    git(&fixture.repo(), &["config", "log.showSignature", "true"]);
    let (accepted, result) = acceptance(&fixture);
    assert!(accepted.status.success(), "{accepted:?}");
    assert_eq!(result["results"][0]["status"], "accepted", "{result}");
}

#[test]
/// FR-090-AC-1: a valid signer and acceptance trailer cannot accept a proposed rating.
#[trace("FR-090-AC-1")]
fn signed_proposed_rating_is_not_accepted() {
    let fixture = fixture();
    let path = rating_file(&fixture);
    let proposed = fs::read_to_string(&path)
        .expect("accepted fixture rating")
        .replace("status: accepted", "status: proposed");
    fs::write(&path, proposed).expect("proposed rating");
    commit_rating(&fixture, true);

    let verified = verify_head(&fixture);
    assert_eq!(verified["status"], "signed_valid", "{verified}");
    assert_eq!(
        verified["signer"]["principal"], "alice@example.test",
        "{verified}"
    );

    let (output, result) = acceptance(&fixture);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(result["results"][0]["status"], "not_accepted", "{result}");
    assert_eq!(
        result["results"][0]["reason"], "status_proposed",
        "{result}"
    );
}

#[test]
/// PLAT-1448 FR‑021 / FR‑027 AC-5: missing acceptance meaning is refused.
#[trace("FR-037-AC-6")]
fn signed_rating_without_acceptance_meaning_has_exact_reason() {
    let fixture = fixture();
    rating_file(&fixture);
    commit_rating(&fixture, false);
    let (output, result) = acceptance(&fixture);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(
        result["results"][0]["reason"], "meaning_missing",
        "{result}"
    );
}

#[test]
/// PLAT-1448 FR‑021 / FR‑027 AC-2: unsigned rating commits are refused.
#[trace("FR-036-AC-2")]
fn unsigned_rating_commit_has_exact_reason() {
    let fixture = fixture();
    rating_file(&fixture);
    git(&fixture.repo(), &["add", "spec/validation/FRR-001.md"]);
    git(
        &fixture.repo(),
        &[
            "commit",
            "--quiet",
            "--no-gpg-sign",
            "-m",
            "unsigned rating",
        ],
    );
    let (output, result) = acceptance(&fixture);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(result["results"][0]["reason"], "unsigned", "{result}");
}

#[test]
/// PLAT-1448 FR‑021 / FR‑027 allowed-signers obligation: invalid trust input is never accepted.
#[trace("FR-037-AC-3", "FR-014-AC-3", "FR-097-AC-2")]
fn missing_or_malformed_allowed_signers_fails_closed() {
    for malformed in [false, true] {
        let fixture = fixture();
        rating_file(&fixture);
        commit_rating(&fixture, true);
        let allowed_signers = fixture.allowed_signers();
        fs::remove_file(&allowed_signers).expect("remove allowed-signers file");
        if malformed {
            fs::create_dir(&allowed_signers).expect("malformed allowed-signers directory");
        }

        let (output, result) = acceptance(&fixture);
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        assert_eq!(
            result["code"], "rating_acceptance_allowed_signers_invalid",
            "{result}"
        );
        assert!(result.get("results").is_none(), "{result}");
    }
}

#[test]
/// PLAT-1448 FR‑021 / FR‑027 AC-3: an unmapped signer is refused.
#[trace("FR-036-AC-3", "FR-037-AC-2")]
fn valid_signature_without_a_mapped_signer_has_exact_reason() {
    let fixture = fixture();
    rating_file(&fixture);
    commit_rating(&fixture, true);
    set_allowed_signers(
        &fixture,
        "bob@example.test",
        &public_key(&fixture.other_key()),
    );
    let (output, result) = acceptance(&fixture);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(
        result["results"][0]["reason"], "signer_unmapped",
        "{result}"
    );
}

#[test]
/// PLAT-1448 FR‑021 / FR‑027 AC-4: a different mapped principal is refused.
#[trace("FR-037-AC-4")]
fn mapped_signer_with_the_wrong_principal_has_exact_reason() {
    let fixture = fixture();
    rating_file(&fixture);
    commit_rating(&fixture, true);
    set_allowed_signers(&fixture, "bob@example.test", &public_key(&fixture.key()));
    let (output, result) = acceptance(&fixture);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(
        result["results"][0]["reason"], "principal_mismatch",
        "{result}"
    );
}

#[test]
/// A signer whose quoted principal holds spaces is mapped whole and accepted.
#[trace("FR-090-AC-3", "FR-037-AC-1")]
fn signed_rating_by_a_name_with_spaces_is_accepted() {
    let fixture = fixture();
    set_allowed_signers(
        &fixture,
        "\"Jane Doe\" namespaces=\"git\"",
        &public_key(&fixture.key()),
    );
    let path = rating_file(&fixture);
    let named = fs::read_to_string(&path)
        .expect("fixture rating")
        .replace("rated_by: alice@example.test", "rated_by: \"Jane Doe\"");
    fs::write(&path, named).expect("rating by a name with spaces");
    commit_rating(&fixture, true);

    let verified = verify_head(&fixture);
    assert_eq!(verified["signer"]["principal"], "Jane Doe", "{verified}");

    let (output, result) = acceptance(&fixture);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(result["results"][0]["status"], "accepted", "{result}");
}

#[test]
/// PLAT-1448 FR‑021 / FR‑027: an uncommitted rating cannot be accepted.
#[trace("FR-090-AC-1")]
fn uncommitted_rating_file_has_exact_reason() {
    let fixture = fixture();
    rating_file(&fixture);
    let (output, result) = acceptance(&fixture);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(result["results"][0]["reason"], "not_committed", "{result}");
}

#[test]
#[trace("FR-036-AC-23")]
fn a_failed_check_never_accepts_a_rating_whether_bad_or_unverifiable() {
    let fixture = fixture();
    rating_file(&fixture);
    commit_rating(&fixture, true);
    let object = git(&fixture.repo(), &["cat-file", "commit", "HEAD"]).replace(
        "Accept feature risk rating",
        "Accept another feature risk rating",
    );
    let altered = fixture.root.path().join("altered-commit");
    fs::write(&altered, object).expect("altered commit");
    let id = git(
        &fixture.repo(),
        &[
            "hash-object",
            "-t",
            "commit",
            "-w",
            altered.to_str().expect("path is UTF-8"),
        ],
    );
    git(
        &fixture.repo(),
        &["update-ref", "refs/heads/main", id.trim()],
    );

    let bad = verify_head(&fixture);
    assert_eq!(bad["status"], "signed_bad", "{bad}");
    let (output, result) = acceptance(&fixture);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(result["results"][0]["reason"], "signature_bad", "{result}");

    add_unread_entry(&fixture.allowed_signers());
    let unread = verify_head(&fixture);
    assert_eq!(unread["reason"], "unsupported_key_type", "{unread}");
    let (output, result) = acceptance(&fixture);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_ne!(result["results"][0]["status"], "accepted", "{result}");
    assert_eq!(result["results"][0]["reason"], "unverifiable", "{result}");
}

#[test]
#[trace("FR-097-AC-2")]
fn a_broken_policy_refuses_before_any_verifier() {
    let fixture = fixture();
    rating_file(&fixture);
    commit_rating(&fixture, true);
    let (path, marker) = verifier_marker::verifier_marker(fixture.root.path());
    let request = json!({
        "protocol": "engineering-assurance.rating-acceptance-request/v1",
        "repository": fixture.repo(),
        "allowed_signers": fixture.allowed_signers(),
    })
    .to_string();
    verifier_marker::broken_policies(&fixture.allowed_signers(), || {
        let output = Command::new(env!("CARGO_BIN_EXE_engineering-assurance"))
            .args(["rating-acceptance", "--request", &request])
            .env("PATH", &path)
            .output()
            .expect("rating-acceptance starts");
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        let error: Value = serde_json::from_slice(&output.stdout).expect("machine error");
        assert_eq!(error["code"], "rating_acceptance_allowed_signers_invalid");
        assert!(!marker.exists());
    });
}

#[test]
#[trace("FR-097-AC-16", "FR-097-AC-17")]
fn rating_acceptance_grades_under_the_risk_rating_rule() {
    let fixture = fixture();
    rating_file(&fixture);
    commit_rating(&fixture, true);
    verifier_marker::strict_kind_policy(&fixture.allowed_signers(), "risk_rating");
    // The same commit passes with no kind, so the refusal comes from the kind.
    assert_eq!(verify_head(&fixture)["status"], "signed_valid");
    let (output, result) = acceptance(&fixture);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(result["results"][0]["status"], "not_accepted", "{result}");
    assert_eq!(result["results"][0]["reason"], "below_policy", "{result}");
}

#[test]
#[trace("FR-090-AC-8")]
fn an_accepted_rating_says_that_its_date_is_the_claim_of_the_signer() {
    let fixture = fixture();
    let limited = format!("valid-before=\"20200101Z\" {}", public_key(&fixture.key()));
    set_allowed_signers(&fixture, "alice@example.test", &limited);
    rating_file(&fixture);
    let repo = fixture.repo();
    git(&repo, &["add", "spec/validation/FRR-001.md"]);
    let commit_at = |date: &str, amend: &[&str]| {
        let output = Command::new("git")
            .args([
                "commit",
                "--quiet",
                "-S",
                "-m",
                "Accept feature risk rating",
            ])
            .args(["-m", "Signed-off-meaning: feature-risk-rating-accepted"])
            .args(amend)
            .current_dir(&repo)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_COMMITTER_DATE", date)
            .output()
            .expect("git starts");
        assert!(output.status.success(), "{output:?}");
    };
    commit_at("2019-06-01T14:00:00+0200", &[]);
    let (output, result) = acceptance(&fixture);
    assert_eq!(output.status.code(), Some(0), "{result}");
    let accepted = &result["results"][0];
    assert_eq!(accepted["status"], "accepted", "{accepted}");
    assert_eq!(accepted["signed_at"], "2019-06-01T12:00:00Z", "{accepted}");
    assert_eq!(accepted["signed_at_source"], "committer_date");
    assert_eq!(accepted["trusted_at_missing"], "ssh_signature");

    commit_at("2021-06-01T12:00:00+0000", &["--amend"]);
    let (output, result) = acceptance(&fixture);
    assert_eq!(output.status.code(), Some(1), "{result}");
    let refused = &result["results"][0];
    assert_eq!(refused["status"], "not_accepted", "{refused}");
    for member in ["signed_at", "signed_at_source", "trusted_at_missing"] {
        assert!(refused.get(member).is_none(), "{member}: {refused}");
    }
}

#[test]
#[trace("FR-037-AC-27")]
fn an_unusable_temporary_folder_is_not_reported_as_a_bad_signer_list() {
    let fixture = fixture();
    rating_file(&fixture);
    commit_rating(&fixture, true);
    assert!(acceptance(&fixture).0.status.success());
    let request = json!({
        "protocol": "engineering-assurance.rating-acceptance-request/v1",
        "repository": fixture.repo(),
        "allowed_signers": fixture.allowed_signers(),
    })
    .to_string();
    for folder in temporary_folder::unusable(fixture.root.path()) {
        let mut command = Command::new(env!("CARGO_BIN_EXE_engineering-assurance"));
        command.args(["rating-acceptance", "--request", &request]);
        let output = temporary_folder::run(&mut command, b"", &folder);
        temporary_folder::assert_machine_error(
            &output,
            "rating_acceptance_temporary_folder_unwritable",
        );
    }
}

const ALICE: &str = "alice@example.test";

/// A stand-in `quire` that lists FR-001 and FR-002 as unrated and finds every
/// draft valid.
fn fake_quire(fixture: &Fixture) -> PathBuf {
    let report = fixture.root.path().join("relations.json");
    let row = |id: &str| json!({"document": {"id": id, "path": format!("spec/{id}.md")}, "state": "uncovered"});
    fs::write(
        &report,
        json!({"relations": [{"name": "fr-has-risk-rating", "rows": [row("FR-001"), row("FR-002")]}]})
            .to_string(),
    )
    .expect("relation report");
    let program = fixture.root.path().join("quire");
    fs::write(
        &program,
        format!(
            "#!/bin/sh\n[ \"$1\" = validate ] || cat '{}'\n",
            report.display()
        ),
    )
    .expect("stand-in quire");
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).expect("mode");
    program
}

fn rating_run(fixture: &Fixture, run: &str) -> Value {
    json!({
        "protocol": "engineering-assurance.feature-risk-rating-request/v1",
        "state_dir": fixture.root.path().join("state"),
        "skill_root": Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("engineering_assurance/skills/assurance-onboarding"),
        "ix_flow_executable": "ix-flow",
        "run_id": run,
        "decision_owner": ALICE,
        "repository": fixture.repo(),
        "repository_id": "example/service",
        "quire_executable": fake_quire(fixture),
    })
}

fn present_rating(fixture: &Fixture, run: &str) -> Value {
    let mut request = rating_run(fixture, run);
    let draft = json!({
        "operation": "present",
        "allowed_signers": fixture.allowed_signers(),
        "rating_id": "FRR-001",
        "rating_path": "spec/validation/FRR-001.md",
        "rating": "high_process_risk",
        "rated_by": ALICE,
        "intended_use": "IU-001",
        "fr_ids": ["FR-001"],
        "rationale": "First rationale.",
        "assurance_activities": "| Activity | Acceptance criterion |\n|---|---|\n| Review | FR-001-AC-1 |",
    });
    let members = draft.as_object().expect("object").clone();
    request.as_object_mut().expect("object").extend(members);
    request
}

fn decide_rating(fixture: &Fixture, run: &str) -> Value {
    let mut request = rating_run(fixture, run);
    request["operation"] = json!("decide");
    request["choice"] = json!("accept");
    request
}

fn rating_workflow(fixture: &Fixture, request: &Value) -> (Option<i32>, Value) {
    fs::create_dir_all(fixture.root.path().join("state")).expect("state directory");
    let file = fixture.root.path().join("workflow-request.json");
    fs::write(&file, request.to_string()).expect("request");
    let output = Command::new(env!("CARGO_BIN_EXE_engineering-assurance"))
        .args(["feature-risk-rating", "--request"])
        .arg(&file)
        .output()
        .expect("command starts");
    let value =
        serde_json::from_slice(&output.stdout).unwrap_or_else(|_| panic!("JSON line: {output:?}"));
    (output.status.code(), value)
}

fn shown(fixture: &Fixture, request: &Value) -> Value {
    let (status, value) = rating_workflow(fixture, request);
    assert_eq!(status, Some(0), "{value}");
    value
}

fn refused(fixture: &Fixture, request: &Value, code: &str) -> Value {
    let (status, value) = rating_workflow(fixture, request);
    assert_eq!(status, Some(2), "{value}");
    assert_eq!(value["code"], code, "{value}");
    value
}

fn ix_flow(fixture: &Fixture, arguments: &[&str]) -> Value {
    let output = Command::new("ix-flow")
        .args(arguments)
        .arg("--state-dir")
        .arg(fixture.root.path().join("state"))
        .arg("--json")
        .output()
        .expect("ix-flow starts");
    serde_json::from_slice(&output.stdout).unwrap_or_else(|_| panic!("JSON: {output:?}"))
}

/// The person's acknowledgement of the gate into `recorded`.
fn acknowledge(fixture: &Fixture, run: &str) {
    let gate = ix_flow(fixture, &["advance", run, "recorded"]);
    let token = gate["open_gates"][0]["token"]
        .as_str()
        .unwrap_or_else(|| panic!("gate token: {gate}"));
    let acknowledged = ix_flow(
        fixture,
        &[
            "ack",
            run,
            token,
            "--reviewer",
            ALICE,
            "--kind",
            "decision",
            "--note",
            "accept",
        ],
    );
    assert_eq!(acknowledged["ok"], true, "{acknowledged}");
}

#[test]
#[trace("FR-090-AC-4")]
fn a_rating_presented_again_shows_each_changed_draft_member_and_names_it() {
    let fixture = fixture();
    let other_activities = "| Activity | Acceptance criterion |\n|---|---|\n| Test | FR-001-AC-1 |";
    for (member, value) in [
        ("rating_id", json!("FRR-002")),
        ("rating_path", json!("spec/validation/FRR-002.md")),
        ("rating", json!("not_high_process_risk")),
        ("intended_use", json!("IU-002")),
        ("fr_ids", json!(["FR-001", "FR-002"])),
        ("rationale", json!("Second rationale.")),
        ("assurance_activities", json!(other_activities)),
    ] {
        let run = format!("rating-{}", member.replace('_', "-"));
        let mut request = present_rating(&fixture, &run);
        let first = shown(&fixture, &request);
        let same = shown(&fixture, &request);
        assert!(same.get("replaced").is_none(), "{same}");
        assert_eq!(same["presentation"], first["presentation"]);
        assert_eq!(same["presentation_sha256"], first["presentation_sha256"]);

        request[member] = value.clone();
        let second = shown(&fixture, &request);
        assert_eq!(second["presentation"]["draft"][member], value, "{second}");
        assert_eq!(second["replaced"]["inputs"], json!([member]), "{second}");
        assert_eq!(
            second["replaced"]["presentation_sha256"],
            first["presentation_sha256"]
        );
        assert_ne!(second["presentation_sha256"], first["presentation_sha256"]);
    }
}

#[test]
#[trace("FR-090-AC-4", "FR-090-AC-5")]
fn an_accepted_rating_is_the_draft_shown_last_and_stays() {
    let fixture = fixture();
    let run = "rating-choice";
    let mut request = present_rating(&fixture, run);
    let first = shown(&fixture, &request);
    request["rationale"] = json!("Second rationale.");
    let second = shown(&fixture, &request);
    acknowledge(&fixture, run);

    let mut decide = decide_rating(&fixture, run);
    refused(
        &fixture,
        &decide,
        "feature_risk_rating_presentation_outdated",
    );
    decide["presentation_sha256"] = first["presentation_sha256"].clone();
    refused(
        &fixture,
        &decide,
        "feature_risk_rating_presentation_outdated",
    );
    decide["presentation_sha256"] = second["presentation_sha256"].clone();
    let decided = shown(&fixture, &decide);
    assert!(
        decided["document"]["document"]
            .as_str()
            .expect("document")
            .contains("Second rationale."),
        "{decided}"
    );

    assert_eq!(
        shown(&fixture, &request)["presentation"],
        second["presentation"]
    );
    request["rationale"] = json!("Third rationale.");
    let refusal = refused(&fixture, &request, "feature_risk_rating_decision_changed");
    assert!(
        refusal["message"]
            .as_str()
            .expect("message")
            .contains("rationale;"),
        "{refusal}"
    );
}

#[test]
#[trace("FR-090-AC-5")]
fn a_rating_presented_once_is_decided_without_a_digest() {
    let fixture = fixture();
    shown(&fixture, &present_rating(&fixture, "rating-once"));
    acknowledge(&fixture, "rating-once");
    let decided = shown(&fixture, &decide_rating(&fixture, "rating-once"));
    assert_eq!(decided["decision"]["choice"], "accept", "{decided}");
}

#[test]
#[trace("FR-090-AC-7")]
fn a_repository_without_a_rating_is_not_all_accepted() {
    let fixture = fixture();
    let folder = fixture.repo().join("spec/validation");
    let refused = |case: &str| {
        let (output, result) = acceptance(&fixture);
        assert_eq!(output.status.code(), Some(1), "{case}: {output:?}");
        assert_eq!(
            result,
            json!({
                "protocol": "engineering-assurance.rating-acceptance-result/v1",
                "results": [],
            }),
            "{case}"
        );
        let message = String::from_utf8(output.stderr).expect("UTF-8 message");
        assert!(message.contains("found no rating"), "{case}: {message}");
        assert!(
            message.contains(folder.to_str().expect("UTF-8 path")),
            "{case}: {message}"
        );
    };

    fs::remove_dir_all(&folder).expect("no folder");
    refused("absent folder");

    fs::create_dir_all(&folder).expect("empty folder");
    refused("empty folder");

    fs::write(
        folder.join("IU-001.md"),
        "---\nid: IU-001\ntype: IntendedUse\n---\n\n# Use\n",
    )
    .expect("another document");
    fs::write(folder.join("notes.md"), "# Notes\n").expect("plain document");
    refused("only other documents");

    rating_file(&fixture);
    commit_rating(&fixture, true);
    let (output, _) = acceptance(&fixture);
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
}

#[test]
#[trace("FR-090-AC-6")]
fn a_file_that_can_be_a_rating_but_cannot_be_read_is_named_as_not_accepted() {
    use std::os::unix::fs::symlink;

    const RATING: &str = "---\nid: FRR-002\ntype: FeatureRiskRating\nstatus: proposed\n---\n";
    let fixture = fixture();
    rating_file(&fixture);
    commit_rating(&fixture, true);
    let folder = fixture.repo().join("spec/validation");
    fs::write(
        folder.join("PLAN-001.md"),
        "---\nid: PLAN-001\ntype: ValidationPlan\n---\n\n# Plan\n",
    )
    .expect("another document");
    let outside = fixture.root.path().join("outside");
    fs::create_dir(&outside).expect("outside folder");
    fs::write(outside.join("FRR-002.md"), RATING).expect("outside rating");
    fs::write(outside.join("figure.png"), "figure").expect("outside figure");
    symlink(outside.join("figure.png"), folder.join("figure.png")).expect("figure link");
    let (output, result) = acceptance(&fixture);
    assert!(output.status.success(), "{result}");
    assert_eq!(result["results"].as_array().map(Vec::len), Some(1));

    let padded = format!("{RATING}{}", " ".repeat(1024 * 1024));
    let unreadable: [Creation; 7] = [
        ("linked.md", &|path| {
            symlink(outside.join("FRR-002.md"), path).expect("file link");
        }),
        ("linked-folder", &|path| {
            symlink(&outside, path).expect("folder link");
        }),
        ("large.md", &|path| {
            fs::write(path, &padded).expect("large file");
        }),
        ("latin1.md", &|path| {
            let bytes = [RATING.as_bytes(), b"caf\xe9\n"].concat();
            fs::write(path, bytes).expect("other encoding");
        }),
        ("repeated.md", &|path| {
            let text = RATING.replace("status:", "status: accepted\nstatus:");
            fs::write(path, text).expect("repeated member");
        }),
        ("mark.md", &|path| {
            fs::write(path, format!("\u{feff}{RATING}")).expect("byte order mark");
        }),
        ("unclosed.md", &|path| {
            let text = RATING.strip_suffix("---\n").expect("closing line");
            fs::write(path, text).expect("open frontmatter");
        }),
    ];
    for (name, create) in unreadable {
        let path = folder.join(name);
        create(&path);
        let (output, result) = acceptance(&fixture);
        assert_eq!(output.status.code(), Some(1), "{name}: {output:?}");
        let listed: Vec<&Value> = result["results"]
            .as_array()
            .expect("results")
            .iter()
            .filter(|entry| entry["path"] == format!("spec/validation/{name}"))
            .collect();
        assert_eq!(listed.len(), 1, "{name}: {result}");
        assert_eq!(listed[0]["status"], "not_accepted", "{name}");
        assert_eq!(listed[0]["reason"], "unreadable", "{name}");
        assert_eq!(
            result["results"].as_array().map(Vec::len),
            Some(2),
            "{name}: {result}"
        );
        fs::remove_file(&path).expect("remove");
    }
}
