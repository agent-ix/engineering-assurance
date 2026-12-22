// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! `offline-verify` (FR-114) through the built command, with no program on
//! `PATH`, over fictional evidence signed in the test process.

#[path = "support/offline_evidence.rs"]
mod offline_evidence;
#[path = "support/offline_fixture.rs"]
mod offline_fixture;
#[path = "support/offline_ssh_key.rs"]
#[allow(dead_code)]
mod offline_ssh_key;

use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Output, Stdio},
};

use ix_trace_rs::trace;
use serde_json::{Value, json};

use offline_evidence::{Evidence, TAG, tag_check};
use offline_fixture::{Instance, tag_payload};
use offline_ssh_key::TestKey;

fn run(request: &Value, report: Option<&Path>) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_engineering-assurance"));
    command.args(["offline-verify", "--request", "-"]);
    if let Some(report) = report {
        command.arg("--report").arg(report);
    }
    let mut child = command
        .env("PATH", "")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the command starts");
    let mut stdin = child.stdin.take().expect("piped input");
    stdin
        .write_all(request.to_string().as_bytes())
        .expect("the command reads its request");
    drop(stdin);
    child.wait_with_output().expect("the command ends")
}

fn request(checks: &[Value]) -> Value {
    json!({ "protocol": "portable-evidence-check/v1", "checks": checks })
}

/// The status of a result slot as the report writes it.
fn status(slot: &Value) -> String {
    let outcome = &slot["outcome"];
    if outcome["kind"] == "refused" {
        return format!("refused: {}", outcome["code"].as_str().expect("code"));
    }
    let member = match slot["route"].as_str().expect("route") {
        "signed-response" => "grade",
        "signed-package" => "current",
        _ => "status",
    };
    let status = &outcome["result"][member];
    status.as_str().expect("status").to_owned()
}

/// Runs one check and returns its exit status, its status and the whole slot.
fn verify(check: &Value) -> (i32, String, Value) {
    let output = run(&request(std::slice::from_ref(check)), None);
    let line: Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|_| {
        panic!("no result: {}", String::from_utf8_lossy(&output.stderr));
    });
    let slot = line["checks"][0].clone();
    let code = output.status.code().expect("exit status");
    (code, status(&slot), slot)
}

#[track_caller]
fn assert_status(check: &Value, code: i32, expected: &str) {
    let (actual_code, actual, slot) = verify(check);
    assert_eq!((actual_code, actual.as_str()), (code, expected), "{slot}");
}

/// The check with the member at `pointer` replaced.
fn with(check: &Value, pointer: &str, value: impl Into<Value>) -> Value {
    let mut check = check.clone();
    *check.pointer_mut(pointer).expect("fixture member") = value.into();
    check
}

#[test]
#[trace("FR-114-AC-1", "FR-114-AC-10")]
fn a_request_outside_its_contract_is_rejected_without_a_result() {
    let evidence = Evidence::new();
    let check = evidence.approval();
    let mut unknown = check.clone();
    unknown["extra"] = json!(true);
    let mut unknown_trust = check.clone();
    unknown_trust["trust"]["extra"] = json!(true);
    let many: Vec<Value> = (0..33)
        .map(|index| with(&check, "/id", format!("check-{index}")))
        .collect();
    let other_route = with(&check, "/route", "receipt");
    for checks in [
        vec![unknown],
        vec![unknown_trust],
        vec![check.clone(), check.clone()],
        vec![],
        many,
        vec![other_route],
    ] {
        let output = run(&request(&checks), None);
        assert_eq!(output.status.code(), Some(2));
        let line: Value = serde_json::from_slice(&output.stdout).expect("error is JSON");
        assert_eq!(line["code"], "offline_verify_request_invalid");
        assert_eq!(line.get("checks"), None);
    }
}

#[test]
#[trace("FR-114-AC-2", "FR-114-AC-10")]
fn an_approval_tag_is_approved_only_as_signed_by_an_allowed_key_for_its_record() {
    let evidence = Evidence::new();
    let approved = evidence.approval();
    assert_status(&approved, 0, "approved");

    let signed = evidence.signed_tag(&tag_payload(TAG, &evidence.base, "REC-1", "sha256:one"));
    let changed = String::from_utf8(signed)
        .expect("tag is text")
        .replacen("reviewed", "rejected", 1);
    evidence.repository.tag("changed", changed.as_bytes());
    assert_status(&with(&approved, "/trust/tag", "changed"), 1, "signed_bad");

    evidence.repository.point("light", &evidence.base);
    assert_status(&with(&approved, "/trust/tag", "light"), 1, "unsigned");

    for (pointer, value) in [
        ("/trust/record_id", "REC-2"),
        ("/trust/record_digest", "sha256:two"),
    ] {
        assert_status(&with(&approved, pointer, value), 1, "wrong_record");
    }

    let public = evidence.key.public_line();
    let signers = "/trust/allowed_signers_path";
    for (name, line) in [
        (
            "other",
            format!("alice {}\n", TestKey::ed25519(9).public_line()),
        ),
        (
            "expired",
            format!("alice valid-before=\"20251231\" {public}\n"),
        ),
        ("namespace", format!("alice namespaces=\"file\" {public}\n")),
    ] {
        let path = evidence.write(name, line.as_bytes());
        assert_status(&with(&approved, signers, path), 1, "untrusted_signer");
    }
    let pattern = evidence.write("pattern", format!("*lice {public}\n").as_bytes());
    assert_status(
        &with(&approved, signers, pattern),
        1,
        "refused: allowed_signers_entry_unsupported",
    );
}

#[test]
#[trace("FR-114-AC-4")]
fn a_gitsign_tag_is_approved_only_for_its_payload_identity_root_and_log_entry() {
    let evidence = Evidence::new();
    let approved = evidence.gitsign_approval();
    assert_status(&approved, 0, "approved");

    let payload = tag_payload("gitsign", &evidence.base, "REC-1", "sha256:one");
    let email = "approver@example.invalid";
    let signed = evidence.instance.gitsign(email, &payload, true);
    let signed = String::from_utf8(signed).expect("tag is text");
    let changed = signed.replacen("reviewed", "rejected", 1);
    evidence.repository.tag("changed", changed.as_bytes());
    let unlogged = evidence.instance.gitsign(email, &payload, false);
    evidence.repository.tag("unlogged", &unlogged);
    let other_root = evidence.write("other-root", Instance::new().trusted_root().as_bytes());
    for check in [
        with(&approved, "/trust/tag", "changed"),
        with(&approved, "/trust/tag", "unlogged"),
        with(
            &approved,
            "/trust/gitsign/certificate_identity",
            "other@example.invalid",
        ),
        with(
            &approved,
            "/trust/gitsign/certificate_oidc_issuer",
            "https://other.example",
        ),
        with(&approved, "/trust/gitsign/trusted_root_path", other_root),
    ] {
        let (code, status, slot) = verify(&check);
        assert_eq!(code, 1, "{slot}");
        assert_ne!(status, "approved");
        assert_eq!(slot["outcome"]["kind"], "domain", "{slot}");
    }
}

#[test]
#[trace("FR-114-AC-5", "FR-114-AC-10")]
fn a_signet_response_is_positive_only_as_signed_by_the_enrolled_key_in_its_window() {
    let evidence = Evidence::new();
    let approved = evidence.response(&evidence.key, &evidence.key);
    assert_status(&approved, 0, "approved");

    let path = approved["artifact"].as_str().expect("response path");
    let response = fs::read_to_string(path).expect("response");
    let response: Value = serde_json::from_str(&response).expect("response is JSON");
    let other_signature = evidence.key.sign("file", b"other bytes");
    for (pointer, value, expected) in [
        (
            "/request/statement/issued_at",
            json!(101),
            "refused: signet_response_invalid",
        ),
        (
            "/signatures/0/signature",
            json!(other_signature),
            "invalid_signature",
        ),
    ] {
        let altered = with(&response, pointer, value).to_string();
        let altered = evidence.write("altered-response", altered.as_bytes());
        assert_status(&with(&approved, "/artifact", altered), 1, expected);
    }

    // The response names the enrolled key; another key signed it.
    let other = evidence.response(&evidence.key, &TestKey::ed25519(9));
    assert_status(&other, 1, "untrusted");

    let other_subject = ix_signet::statement::digest(b"other");
    for (pointer, value) in [
        ("/trust/subject_digest", other_subject.as_str()),
        ("/trust/audience", "elsewhere"),
    ] {
        assert_status(
            &with(&approved, pointer, value),
            1,
            "refused: signet_response_refused",
        );
    }

    let (code, status, slot) = verify(&with(&approved, "/trust/evaluation_time", 500));
    assert_eq!((code, status.as_str()), (1, "approved"));
    assert_eq!(slot["outcome"]["result"]["window_open"], false);
}

#[test]
#[trace("FR-114-AC-6")]
fn a_receipt_is_verified_only_for_its_commit_signer_and_root() {
    let evidence = Evidence::new();
    let verified = evidence.receipt();
    assert_status(&verified, 0, "verified");

    let statement = "/trust/approval_statements/0/payload_path";
    let path = verified.pointer(statement).and_then(Value::as_str);
    let altered = fs::read_to_string(path.expect("statement path"))
        .expect("statement")
        .replacen("\"approve\"", "\"decline\"", 1);
    let altered = evidence.write("altered-statement", altered.as_bytes());
    assert_status(
        &with(&verified, statement, altered),
        1,
        "approvals_mismatch",
    );

    assert_status(
        &with(
            &verified,
            "/trust/receipt_signer/repository",
            "fictional/other",
        ),
        1,
        "untrusted_signer",
    );
    let other_root = evidence.write("other-root", Instance::new().trusted_root().as_bytes());
    assert_status(
        &with(&verified, "/trust/trusted_root_path", other_root),
        1,
        "signature_invalid",
    );

    // The same note under another commit.
    evidence.copy_receipt_to(&evidence.base);
    let other_commit = with(&verified, "/trust/commit", evidence.base.as_str());
    assert_status(&other_commit, 1, "wrong_subject");

    let bare = evidence.repository.commit(Some(&evidence.base), &[]);
    let (code, status, slot) = verify(&with(&verified, "/trust/commit", bare));
    assert_eq!((code, status.as_str()), (1, "unverifiable"));
    assert_eq!(slot["outcome"]["result"]["reason"], "note_absent");
}

#[test]
#[trace("FR-114-AC-7")]
fn a_release_is_verified_only_for_its_artifacts_signer_root_and_tag() {
    let evidence = Evidence::new();
    let verified = evidence.release(false);
    assert_status(&verified, 0, "verified");

    let altered = evidence.write("altered-artifact", b"other bytes");
    assert_status(
        &with(&verified, "/trust/artifacts/0/path", altered),
        1,
        "refused: release_statement_subject_mismatch",
    );
    assert_status(
        &with(&verified, "/trust/signer/repository", "fictional/other"),
        1,
        "refused: release_statement_signer_untrusted",
    );
    assert_status(
        &with(&verified, "/trust/source/repository", "fictional/other"),
        1,
        "refused: release_statement_signer_untrusted",
    );
    let other_root = evidence.write("other-root", Instance::new().trusted_root().as_bytes());
    assert_status(
        &with(&verified, "/trust/trusted_root_path", other_root),
        1,
        "refused: release_statement_signature_invalid",
    );
    let summary = verified["trust"]["statements"]["provenance"].clone();
    assert_status(
        &with(&verified, "/trust/statements/summary", summary),
        1,
        "refused: release_statement_invalid",
    );
}

/// The release verdict is derived: an approved tag alone does not make a
/// release, and neither do statements that say it passed.
#[test]
#[trace("FR-114-AC-7", "FR-047-AC-5")]
fn a_tag_that_is_not_a_release_is_reported_with_its_reasons() {
    let evidence = Evidence::new();
    let verified = evidence.release(false);
    let reasons = |check: &Value| {
        let (code, status, slot) = verify(check);
        assert_eq!((code, status.as_str()), (1, "not_released"), "{slot}");
        slot["outcome"]["result"]["reasons"].clone()
    };

    let tag = evidence.release_tag("other-digest", &evidence.release, "git-blob:0");
    let other_record = with(&verified, "/trust/tag", tag);
    assert_eq!(reasons(&other_record), json!(["wrong_record"]));

    let line = format!("bob {}\n", evidence.key.public_line());
    let bob = evidence.write("bob", line.as_bytes());
    let other_owner = with(&verified, "/trust/allowed_signers_path", bob);
    assert_eq!(reasons(&other_owner), json!(["decision_owner_mismatch"]));

    let record = evidence.release_record();
    let wide = evidence.repository.commit(
        Some(&evidence.base),
        &[
            ("releases/one.md", record.as_bytes()),
            ("releases/one.json", b"{}"),
            ("src/lib.rs", b"changed"),
        ],
    );
    let digest = evidence.record_digest();
    let tag = evidence.release_tag("wide", &wide, &digest);
    assert_eq!(
        reasons(&with(&verified, "/trust/tag", tag)),
        json!(["release_commit_changes_other_paths"])
    );
}

#[test]
#[trace("FR-114-AC-7")]
fn retained_approvals_need_a_verified_receipt_for_the_released_commit() {
    let evidence = Evidence::new();
    let verified = evidence.release(true);
    assert_status(&verified, 0, "verified");

    let mut missing = verified.clone();
    let trust = missing["trust"].as_object_mut().expect("trust object");
    trust.remove("receipt");
    assert_status(&missing, 1, "refused: release_receipt_missing");

    // This receipt verifies on its own, for the commit it names.
    let other = evidence.receipt();
    assert_status(&other, 0, "verified");
    assert_status(
        &with(&verified, "/trust/receipt", other["trust"].clone()),
        1,
        "refused: release_receipt_subject_mismatch",
    );
    assert_status(
        &with(&verified, "/trust/receipt/repository", "fictional/other"),
        1,
        "refused: release_receipt_subject_mismatch",
    );
    assert_status(
        &with(
            &verified,
            "/trust/receipt/receipt_signer/repository",
            "fictional/other",
        ),
        1,
        "refused: release_receipt_not_verified",
    );

    // Statements that name the signed tag as the approval source.
    let tag_only = evidence.release(false);
    let statements = tag_only["trust"]["statements"].clone();
    assert_status(
        &with(&verified, "/trust/statements", statements),
        1,
        "refused: release_summary_mismatch",
    );
}

#[test]
#[trace("FR-114-AC-8")]
fn a_package_is_satisfied_only_with_its_members_signer_and_root() {
    let evidence = Evidence::new();
    let satisfied = evidence.package();
    assert_status(&satisfied, 0, "satisfied");

    assert_status(
        &with(&satisfied, "/trust/signer/repository", "fictional/other"),
        1,
        "negative_or_incomplete",
    );
    let other_root = evidence.write("other-root", Instance::new().trusted_root().as_bytes());
    assert_status(
        &with(&satisfied, "/trust/trusted_root_path", other_root),
        1,
        "invalid_or_unavailable",
    );
    assert_status(
        &with(
            &satisfied,
            "/trust/expected_manifest_sha256",
            "0".repeat(64),
        ),
        1,
        "refused: assurance_package_expected_identity_mismatch",
    );

    let root = Path::new(satisfied["artifact"].as_str().expect("package path"));
    fs::write(root.join("software/project.tar.gz"), b"altered bytes").expect("altered member");
    assert_status(&satisfied, 1, "refused: assurance_package_invalid");
}

#[test]
#[trace("FR-114-AC-9", "FR-114-AC-10", "FR-114-AC-11")]
fn a_mixed_request_keeps_its_order_and_never_replaces_a_report() {
    let evidence = Evidence::new();
    let approval = evidence.approval();
    let absent = with(&approval, "/trust/tag", "absent");
    let wrong = with(&approval, "/trust/record_id", "REC-2");
    let mut closed = evidence.response(&evidence.key, &evidence.key);
    closed["trust"]["evaluation_time"] = json!(500);
    let bare = with(&evidence.receipt(), "/trust/commit", evidence.base.as_str());
    let package = evidence.package();
    let other_signer = with(&package, "/trust/signer/repository", "fictional/other");
    let checks: Vec<Value> = [
        ("release", evidence.release(true)),
        ("absent", absent),
        ("package", package),
        ("wrong", wrong),
        ("receipt", evidence.receipt()),
        ("bare", bare),
        ("closed", closed),
        ("other-signer", other_signer),
        ("approval", approval),
    ]
    .into_iter()
    .map(|(id, check)| with(&check, "/id", id))
    .collect();

    let report = evidence.root.join("report.txt");
    let output = run(&request(&checks), Some(&report));
    assert_eq!(output.status.code(), Some(1));
    let line: Value = serde_json::from_slice(&output.stdout).expect("result is JSON");
    let slots = line["checks"].as_array().expect("result slots");
    let results: Vec<(&str, String)> = slots
        .iter()
        .map(|slot| (slot["id"].as_str().expect("id"), status(slot)))
        .collect();
    let expected = [
        ("release", "verified"),
        ("absent", "refused: local_object_unavailable"),
        ("package", "satisfied"),
        ("wrong", "wrong_record"),
        ("receipt", "verified"),
        ("bare", "unverifiable"),
        ("closed", "approved"),
        ("other-signer", "negative_or_incomplete"),
        ("approval", "approved"),
    ]
    .map(|(id, status)| (id, status.to_owned()));
    assert_eq!(results, expected);

    let text = fs::read_to_string(&report).expect("report");
    assert_eq!(
        text,
        "Offline verification report\n\
         This report records verification results. It makes no decision.\n\n\
         release [release-attestation] verified\n\
         absent [approval-tag] refused: local_object_unavailable\n\
         package [signed-package] satisfied\n\
         \x20 human_decision: incomplete (decision_invalid)\n\
         \x20 live_status: incomplete (verification_unavailable)\n\
         wrong [approval-tag] wrong_record\n\
         receipt [receipt] verified\n\
         bare [receipt] unverifiable\n\
         \x20 reason: note_absent\n\
         closed [signed-response] approved\n\
         \x20 reason: request window closed\n\
         other-signer [signed-package] negative_or_incomplete\n\
         \x20 package_signature: failed (trust_untrusted)\n\
         \x20 human_decision: incomplete (decision_invalid)\n\
         \x20 live_status: incomplete (verification_unavailable)\n\
         approval [approval-tag] approved\n"
    );

    fs::write(&report, "kept").expect("existing report");
    let positive = [tag_check(&evidence, "again", TAG)];
    let output = run(&request(&positive), Some(&report));
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(fs::read_to_string(&report).expect("report"), "kept");

    let fresh = evidence.root.join("fresh.txt");
    let output = run(&request(&positive), Some(&fresh));
    assert_eq!(output.status.code(), Some(0));
    assert!(fresh.exists());
}
