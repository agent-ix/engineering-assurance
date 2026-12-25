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
#[path = "support/temporary_folder.rs"]
mod temporary_folder;

use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Output, Stdio},
};

use base64::{Engine, engine::general_purpose::STANDARD};
use engineering_assurance::receipt::RECEIPT_NOTES_REF;
use engineering_assurance::second_signature::{
    SECOND_SIGNATURE_NAMESPACE, append_carrier, carrier_value,
};
use git2::FileMode;
use ix_trace_rs::trace;
use serde_json::{Value, json};

use offline_evidence::{
    Evidence, Member, OTHER_IDENTITY, OTHER_ISSUER, PackageContent, TAG, damaged, tag_check,
    unclean_tests,
};
use offline_fixture::{Instance, sha256, tag_payload};
use offline_ssh_key::TestKey;

fn run(request: &Value, report: Option<&Path>) -> Output {
    run_in(request, report, None)
}

fn run_in(request: &Value, report: Option<&Path>, temporary: Option<&Path>) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_engineering-assurance"));
    command.args(["offline-verify", "--request", "-"]);
    if let Some(report) = report {
        command.arg("--report").arg(report);
    }
    if let Some(temporary) = temporary {
        temporary_folder::set(&mut command, temporary);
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

/// Path, content and mode of a committed file.
type Added<'a> = (&'a str, &'a [u8], FileMode);

/// The slots of a report after its heading, as the lines that state results and
/// the lines that state what was checked.
fn slots_of(report: &str) -> (String, String) {
    let (_, slots) = report.split_once("\n\n").expect("report heading");
    let mut subject = false;
    let (subjects, results): (Vec<&str>, Vec<&str>) =
        slots.split_inclusive('\n').partition(|line| {
            subject = line.starts_with("  ") && (subject || line.starts_with("  artifact: "));
            subject
        });
    (results.concat(), subjects.concat())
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
    verify_in(check, None)
}

fn verify_in(check: &Value, temporary: Option<&Path>) -> (i32, String, Value) {
    let output = run_in(&request(std::slice::from_ref(check)), None, temporary);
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

    let payload = tag_payload("changed", &evidence.base, "REC-1", "sha256:one");
    let signed = evidence.signed_tag(&payload);
    let changed = String::from_utf8(signed)
        .expect("tag is text")
        .replacen("reviewed", "rejected", 1);
    evidence.repository.tag("changed", changed.as_bytes());
    assert_status(&with(&approved, "/trust/tag", "changed"), 1, "signed_bad");

    // A second name for the validly signed tag object.
    evidence.repository.alias("renamed", TAG);
    assert_status(
        &with(&approved, "/trust/tag", "renamed"),
        1,
        "refused: local_tag_name_mismatch",
    );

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
#[trace("FR-098-AC-17")]
fn a_second_signature_is_judged_offline_at_the_date_the_tag_claims() {
    let evidence = Evidence::new();
    let second = TestKey::ed25519(9);
    let payload = tag_payload("dual", &evidence.base, "REC-1", "sha256:one");
    let signature = second.sign(SECOND_SIGNATURE_NAMESPACE, payload.as_bytes());
    let value = carrier_value(&signature).expect("carrier value");
    let carried = append_carrier(&payload, &value).expect("carrier");
    evidence
        .repository
        .tag("dual", &evidence.signed_tag(&carried));
    let check = with(&evidence.approval(), "/trust/tag", "dual");
    // The tag is dated 2026-01-01, before the clock of every run.
    for (limit, code, expected) in [
        ("20260301Z", 0, "approved"),
        ("20251231Z", 1, "second_signature_bad"),
    ] {
        let signers = format!(
            "alice {}\nalice valid-before=\"{limit}\" {}\n",
            evidence.key.public_line(),
            second.public_line()
        );
        let path = evidence.write(limit, signers.as_bytes());
        assert_status(
            &with(&check, "/trust/allowed_signers_path", path),
            code,
            expected,
        );
    }
}

#[test]
#[trace("FR-114-AC-4")]
fn a_gitsign_tag_is_approved_only_for_its_payload_identity_root_and_log_entry() {
    let evidence = Evidence::new();
    let approved = evidence.gitsign_approval();
    assert_status(&approved, 0, "approved");

    let signed = |name: &str, logged| {
        let payload = tag_payload(name, &evidence.base, "REC-1", "sha256:one");
        let email = "approver@example.invalid";
        let signed = evidence.instance.gitsign(email, &payload, logged);
        String::from_utf8(signed).expect("tag is text")
    };
    let changed = signed("changed", true).replacen("reviewed", "rejected", 1);
    evidence.repository.tag("changed", changed.as_bytes());
    let unlogged = signed("unlogged", false);
    evidence.repository.tag("unlogged", unlogged.as_bytes());
    let other_root = evidence.write("other-root", Instance::new().trusted_root().as_bytes());
    let identity = "/trust/gitsign/certificate_identity";
    let issuer = "/trust/gitsign/certificate_oidc_issuer";
    let root = "/trust/gitsign/trusted_root_path";
    for (pointer, value, expected, detail) in [
        ("/trust/tag", "changed", "unverifiable", "reason"),
        ("/trust/tag", "unlogged", "unverifiable", "reason"),
        (root, other_root.as_str(), "unverifiable", "reason"),
        (identity, OTHER_IDENTITY, "untrusted_signer", "identity"),
        (issuer, OTHER_ISSUER, "untrusted_signer", "issuer"),
    ] {
        let (code, status, slot) = verify(&with(&approved, pointer, value));
        assert_eq!((code, status.as_str()), (1, expected), "{slot}");
        let result = &slot["outcome"]["result"];
        if detail == "reason" {
            assert_eq!(result["reason"], "gitsign_verification_failed", "{slot}");
        } else {
            assert_eq!(result["signature"]["mismatch"], detail, "{slot}");
        }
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
    // The receiver expects another principal than the one that is enrolled.
    assert_status(
        &with(&approved, "/trust/principal", "mallory"),
        1,
        "refused: signet_enrollment_invalid",
    );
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

const OLDER: &str = "2026-01-01T00:00:00Z";
const NEWER: &str = "2026-01-02T00:00:00Z";

/// The digest by which a report names the group of a summary line.
fn summary_digest(line: &str) -> String {
    let bundle: Value = serde_json::from_str(line).expect("bundle is JSON");
    let payload = bundle["dsseEnvelope"]["payload"].as_str().expect("payload");
    let payload = STANDARD.decode(payload).expect("payload is base64");
    let statement: Value = serde_json::from_slice(&payload).expect("statement is JSON");
    let canonical = serde_json_canonicalizer::to_vec(&statement).expect("statement is canonical");
    format!("sha256:{}", sha256(&canonical))
}

#[test]
#[trace("FR-078-AC-8", "FR-078-AC-9", "FR-078-AC-12", "FR-114-AC-6")]
fn the_newest_receipt_of_a_note_is_the_only_one_that_counts() {
    let evidence = Evidence::new();
    let check = evidence.receipt();
    let commit = &evidence.merged;
    let older = evidence.receipt_lines(commit, OLDER, true, true);
    let newer = evidence.receipt_lines(commit, NEWER, false, true);
    let note: Vec<&str> = older.iter().chain(&newer).map(String::as_str).collect();
    evidence.note_receipts(commit, &note);
    assert_status(&check, 1, "verified_failed");

    for (line, expected) in [
        (0, "verified_failed"),
        (1, "verified_failed"),
        (2, "unverified_group"),
        (3, "signature_invalid"),
        (4, "signature_invalid"),
        (5, "unverified_group"),
    ] {
        let altered = damaged(note[line]);
        let mut lines = note.clone();
        lines[line] = &altered;
        for turn in 0..lines.len() {
            lines.rotate_left(1);
            evidence.note_receipts(commit, &lines);
            let (code, status, slot) = verify(&check);
            let context = format!("line {line}, turn {turn}: {slot}");
            assert_eq!((code, status.as_str()), (1, expected), "{context}");
            let groups = &slot["outcome"]["result"]["refused_groups"];
            if expected == "verified_failed" {
                assert_eq!(groups, &Value::Null, "{context}");
                continue;
            }
            let (summary, time) = if line < 3 {
                (note[2], OLDER)
            } else {
                (note[5], NEWER)
            };
            let named = json!([{
                "summary": summary_digest(summary),
                "claimed_time": time,
                "status": "signature_invalid"
            }]);
            assert_eq!(groups, &named, "{context}");
        }
    }

    // The same damage in a note of one receipt names no other group.
    for line in 0..3 {
        let altered = damaged(note[line]);
        let mut lines = note[..3].to_vec();
        lines[line] = &altered;
        evidence.note_receipts(commit, &lines);
        let (code, status, slot) = verify(&check);
        assert_eq!((code, status.as_str()), (1, "signature_invalid"));
        assert_eq!(slot["outcome"]["result"].get("refused_groups"), None);
    }

    // A receipt the same workflow signed for another commit.
    let other = evidence.receipt_lines(&evidence.base, NEWER, true, true);
    let lines: Vec<&str> = older.iter().chain(&other).map(String::as_str).collect();
    evidence.note_receipts(commit, &lines);
    assert_status(&check, 0, "verified");
}

#[test]
#[trace("FR-114-AC-21")]
fn the_report_names_the_receipts_a_refusal_rests_on() {
    let evidence = Evidence::new();
    let check = evidence.receipt();
    let commit = &evidence.merged;
    let older = evidence.receipt_lines(commit, OLDER, true, true);
    let newer = evidence.receipt_lines(commit, NEWER, false, true);
    let altered = damaged(&newer[2]);
    let mut lines: Vec<&str> = older.iter().chain(&newer).map(String::as_str).collect();
    lines[5] = &altered;
    evidence.note_receipts(commit, &lines);
    let path = evidence.root.join("groups-report");
    let output = run(&request(&[check]), Some(&path));
    assert_eq!(output.status.code(), Some(1));
    let (results, _) = slots_of(&fs::read_to_string(path).expect("report"));
    assert_eq!(
        results,
        format!(
            "receipt [receipt] unverified_group\n  \
             refused group: {}, signature_invalid, states the time {NEWER}\n",
            summary_digest(&newer[2])
        )
    );
}

#[test]
#[trace("FR-114-AC-6")]
fn a_receipt_note_below_a_fanout_directory_is_found_only_for_its_commit() {
    let evidence = Evidence::new();
    let receipt = evidence.receipt();
    let commit = receipt["trust"]["commit"].as_str().expect("commit");
    let (directory, rest) = commit.split_at(2);
    evidence
        .repository
        .move_note(RECEIPT_NOTES_REF, commit, &format!("{directory}/{rest}"));
    assert_status(&receipt, 0, "verified");

    // The note of another commit, in its own directory and in the same one.
    let (other_directory, other_rest) = evidence.base.split_at(2);
    for (note, directory) in [(rest, other_directory), (other_rest, directory)] {
        let evidence = Evidence::new();
        let receipt = evidence.receipt();
        let named = receipt["trust"]["commit"].as_str().expect("commit");
        assert_eq!(named, commit, "fixture commits are reproducible");
        evidence
            .repository
            .move_note(RECEIPT_NOTES_REF, commit, &format!("{directory}/{note}"));
        let (code, status, slot) = verify(&receipt);
        assert_eq!((code, status.as_str()), (1, "unverifiable"), "{slot}");
        assert_eq!(slot["outcome"]["result"]["reason"], "note_absent");
    }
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

    // A second name for the validly signed tag object.
    let tag = verified["trust"]["tag"].as_str().expect("release tag");
    evidence.repository.alias("v9.0.0", tag);
    assert_status(
        &with(&verified, "/trust/tag", "v9.0.0"),
        1,
        "refused: local_tag_name_mismatch",
    );
}

#[test]
#[trace("FR-068-AC-10")]
fn a_release_whose_summary_names_no_approval_source_is_refused_as_such() {
    let evidence = Evidence::new();
    assert_status(
        &evidence.release_without_approval_source(),
        1,
        "refused: release_summary_approval_source_missing",
    );
}

#[test]
#[trace("FR-119-AC-1")]
fn a_release_with_a_macos_build_is_verified_and_refused_when_the_macos_file_changes() {
    let evidence = Evidence::new();
    // The first bytes of an ELF and of a 64-bit Mach-O file; the rest is
    // fictional.
    let check = evidence.release_of(
        false,
        &[
            ("project-linux-x86_64", b"\x7fELF fictional linux build"),
            (
                "project-macos-arm64",
                b"\xcf\xfa\xed\xfe fictional macos build",
            ),
        ],
    );
    assert_status(&check, 0, "verified");

    let changed = evidence.write("changed-macos", b"\xcf\xfa\xed\xfe fictional macos builD");
    assert_status(
        &with(&check, "/trust/artifacts/1/path", changed),
        1,
        "refused: release_statement_subject_mismatch",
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
    let digest = evidence.record_digest();
    let reasons_of = |name: &str, parents: &[&str], removed: &[&str], added: &[Added<'_>]| {
        let mut files = vec![
            ("releases/one.md", record.as_bytes(), FileMode::Blob),
            ("releases/one.json", b"{}".as_slice(), FileMode::Blob),
        ];
        files.extend(added);
        let commit = evidence.repository.commit_edited(parents, removed, &files);
        let tag = evidence.release_tag(name, &commit, &digest);
        reasons(&with(&verified, "/trust/tag", tag))
    };
    let base = evidence.base.as_str();
    let source = "src/lib.rs";
    let first = b"first".as_slice();
    let cases: [(&str, &[&str], &[Added<'_>]); 8] = [
        ("content", &[], &[(source, b"changed", FileMode::Blob)]),
        ("mode", &[], &[(source, first, FileMode::BlobExecutable)]),
        ("deletion", &[source], &[]),
        (
            "rename",
            &[source],
            &[("src/renamed.rs", first, FileMode::Blob)],
        ),
        (
            "directory",
            &[source],
            &[("src/lib.rs/inner", first, FileMode::Blob)],
        ),
        ("symlink", &[], &[(source, b"other.rs", FileMode::Link)]),
        (
            "submodule",
            &[],
            &[("vendored", base.as_bytes(), FileMode::Commit)],
        ),
        ("addition", &[], &[("src/new.rs", first, FileMode::Blob)]),
    ];
    for (name, removed, added) in cases {
        assert_eq!(
            reasons_of(name, &[base], removed, added),
            json!(["release_commit_changes_other_paths"]),
            "{name}"
        );
    }

    let side = evidence
        .repository
        .commit(Some(base), &[(source, b"on a side branch")]);
    assert_eq!(
        reasons_of("merge", &[base, &side], &[], &[]),
        json!(["release_commit_not_child_of_baseline"])
    );
}

#[test]
#[trace("FR-068-AC-8", "FR-114-AC-7", "FR-114-AC-21")]
fn a_release_with_an_unclean_test_result_is_refused_and_the_report_says_why() {
    let evidence = Evidence::new();
    let clean = json!({ "result": "PASSED" });
    assert_status(&evidence.release_with_tests(false, &clean), 0, "verified");
    let mut cases: Vec<(Value, Vec<String>)> = unclean_tests()
        .into_iter()
        .map(|(tests, lines)| {
            let line = |(label, value): (&str, &str)| format!("  {label}: {value}\n");
            (tests, lines.into_iter().map(line).collect())
        })
        .collect();
    let long = "n".repeat(300);
    cases.push((
        json!({
            "result": "FAILED\n  status: verified",
            "failedTests": ["a\r\nnext [receipt] verified\u{202e}", long]
        }),
        vec![
            "  test result: FAILED\\u{a}  status: verified\n".to_owned(),
            "  failed test: a\\u{d}\\u{a}next [receipt] verified\\u{202e}\n".to_owned(),
            format!("  failed test: {}...\n", "n".repeat(200)),
        ],
    ));
    for (index, (tests, lines)) in cases.into_iter().enumerate() {
        let check = evidence.release_with_tests(false, &tests);
        let path = evidence.root.join(format!("tests-report-{index}"));
        let output = run(&request(&[check]), Some(&path));
        assert_eq!(output.status.code(), Some(1), "{tests}");
        let (results, _) = slots_of(&fs::read_to_string(path).expect("report"));
        let expected = format!(
            "release [release-attestation] refused: release_tests_not_passed\n{}",
            lines.concat()
        );
        assert_eq!(results, expected, "{tests}");
    }
}

#[test]
#[trace("FR-078-AC-13")]
fn a_receipt_result_shows_a_signed_test_result_that_is_no_clean_pass() {
    let evidence = Evidence::new();
    let check = evidence.receipt();
    let commit = &evidence.merged;
    let warned = json!({
        "result": "WARNED",
        "configuration": {},
        "passedTests": [],
        "warnedTests": ["slow-check"],
        "failedTests": []
    });
    let older = evidence.receipt_lines_with(commit, OLDER, true, true, &warned);
    let newer = evidence.receipt_lines(commit, NEWER, true, true);
    let result = |lines: &[&str]| {
        evidence.note_receipts(commit, lines);
        let (code, status, slot) = verify(&check);
        let tests = slot["outcome"]["result"].get("test_results").cloned();
        (code, status, tests)
    };
    let older: Vec<&str> = older.iter().map(String::as_str).collect();
    assert_eq!(
        result(&older),
        (0, "verified".to_owned(), Some(json!([warned])))
    );
    // The newest receipt speaks for the commit, and its result is clean.
    let newer: Vec<&str> = newer.iter().map(String::as_str).collect();
    let both = [older, newer].concat();
    assert_eq!(result(&both), (0, "verified".to_owned(), None));
}

#[test]
#[trace("FR-114-AC-22")]
fn a_release_over_a_receipt_with_warnings_shows_them() {
    let evidence = Evidence::new();
    let check = evidence.release(true);
    let commit = &evidence.release;
    let warned = json!({
        "result": "WARNED",
        "configuration": {},
        "passedTests": [],
        "warnedTests": ["slow-check"],
        "failedTests": []
    });
    let result = |name: &str| {
        let path = evidence.root.join(name);
        let output = run(&request(std::slice::from_ref(&check)), Some(&path));
        let line: Value = serde_json::from_slice(&output.stdout).expect("result is JSON");
        let tests = line["checks"][0]["outcome"]["result"].get("test_results");
        let (results, _) = slots_of(&fs::read_to_string(path).expect("report"));
        (output.status.code(), tests.cloned(), results)
    };
    // The approvals behind the verdict and the release's own test result.
    let mut approvals = signed_tag_lines("alice", &["reviewed"]);
    approvals.extend(statement_lines("approve"));
    approvals.push("  release test result: PASSED".to_owned());
    let verified = format!(
        "release [release-attestation] verified\n{}\n",
        approvals.join("\n")
    );
    assert_eq!(result("clean-report"), (Some(0), None, verified.clone()));

    let lines = evidence.receipt_lines_with(commit, NEWER, true, true, &warned);
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    evidence.note_receipts(commit, &lines);
    assert_eq!(
        result("warned-report"),
        (
            Some(0),
            Some(json!([warned])),
            format!("{verified}  receipt test result: WARNED\n  receipt warned test: slow-check\n")
        )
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

    // An older receipt does not stand in for the newest one.
    let commit = &evidence.release;
    let older = evidence.receipt_lines(commit, OLDER, true, true);
    let newer = evidence.receipt_lines(commit, NEWER, true, true);
    let note: Vec<&str> = older.iter().chain(&newer).map(String::as_str).collect();
    evidence.note_receipts(commit, &note);
    assert_status(&verified, 0, "verified");
    for line in [3, 4, 5] {
        let altered = damaged(note[line]);
        let mut lines = note.clone();
        lines[line] = &altered;
        evidence.note_receipts(commit, &lines);
        assert_status(&verified, 1, "refused: release_receipt_not_verified");
    }
    evidence.note_receipts(commit, &note);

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

/// Runs `assurance-package verify` on a sealed package; its exit status and the
/// check `id` of the receipt.
fn package_check(evidence: &Evidence, content: &PackageContent, id: &str) -> (i32, Value) {
    let package = evidence.package_with(content);
    let request = json!({
        "protocol": "engineering-assurance.assurance-package-verify-request/v2",
        "version": 2,
        "operation": "verify",
        "package_root": package["artifact"],
        "verify": package["trust"]
    });
    let name = format!("{}-verify.json", content.folder);
    let output = Command::new(env!("CARGO_BIN_EXE_engineering-assurance"))
        .args(["assurance-package", "verify", "--request"])
        .arg(evidence.write(&name, request.to_string().as_bytes()))
        .output()
        .expect("the command runs");
    let line: Value = serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|error| panic!("{error}: {output:?}"));
    let checks = line["receipt"]["checks"].as_array().expect("checks");
    for signature in ["producer_attestations", "package_signature"] {
        assert!(
            checks
                .iter()
                .any(|check| check["checkId"] == signature && check["state"] == "satisfied"),
            "{line}"
        );
    }
    let check = checks.iter().find(|check| check["checkId"] == id);
    (
        output.status.code().expect("an exit status"),
        check.expect("the check").clone(),
    )
}

#[test]
#[trace("FR-099-AC-28", "FR-096-AC-6", "FR-096-AC-8")]
fn a_signed_package_without_its_required_evidence_or_test_results_is_incomplete() {
    let evidence = Evidence::new();
    let content = PackageContent::complete;

    for id in ["report_consistency", "factual_outcomes"] {
        let folder = if id == "factual_outcomes" {
            "good-facts"
        } else {
            "good-report"
        };
        let (status, check) = package_check(&evidence, &content(folder), id);
        assert_eq!(
            (status, &check["state"]),
            (0, &json!("satisfied")),
            "{check}"
        );
    }

    let missing = PackageContent {
        required: json!(["provenance", "sbom", "penetration-test"]),
        ..content("missing-evidence")
    };
    let (status, check) = package_check(&evidence, &missing, "report_consistency");
    assert_eq!(status, 1, "{check}");
    assert_eq!(check["state"], "incomplete");
    assert_eq!(check["code"], "evidence_incomplete");
    let message = check["message"].as_str().expect("message");
    assert!(message.contains("\"sbom\""), "{message}");
    assert!(message.contains("\"penetration-test\""), "{message}");
    assert!(!message.contains("\"provenance\""), "{message}");

    let declared = PackageContent {
        population: "incomplete",
        ..content("declared-incomplete")
    };
    let (status, check) = package_check(&evidence, &declared, "report_consistency");
    assert_eq!((status, &check["code"]), (1, &json!("evidence_incomplete")));

    let passed = json!({ "record": { "entries": [{ "outcome": "pass" }] } });
    let nothing = json!({ "record": { "entries": [] } });
    for (folder, activities) in [
        ("no-activity", json!([])),
        ("no-entry", json!([nothing])),
        ("one-without-entry", json!([passed, nothing])),
    ] {
        let package = PackageContent {
            activities,
            ..content(folder)
        };
        let (status, check) = package_check(&evidence, &package, "factual_outcomes");
        assert_eq!(status, 1, "{folder}: {check}");
        assert_eq!(check["state"], "incomplete", "{folder}");
        assert_eq!(check["code"], "facts_failed", "{folder}");
        let message = check["message"].as_str().expect("message");
        assert!(message.contains("no test result"), "{folder}: {message}");
    }
}

#[test]
#[trace("FR-078-AC-14")]
fn a_receipt_whose_test_result_contradicts_its_failed_tests_is_not_verified() {
    let evidence = Evidence::new();
    let check = evidence.receipt();
    let commit = &evidence.merged;
    let tests = json!({"result": "PASSED", "configuration": {}, "passedTests": [],
        "warnedTests": [], "failedTests": ["fictional"]});
    let lines = evidence.receipt_lines_with(commit, NEWER, true, true, &tests);
    evidence.note_receipts(commit, &lines.each_ref().map(String::as_str));
    assert_status(&check, 1, "predicate_invalid");
}

#[test]
#[trace("FR-099-AC-5")]
fn a_signed_package_other_than_the_one_expected_is_refused() {
    let evidence = Evidence::new();
    let check = evidence.package();
    assert_status(&check, 0, "satisfied");
    let other = "0".repeat(64);
    for pointer in [
        "/trust/expected_evidence_set_sha256",
        "/trust/expected_subjects/0/digest",
        "/trust/expected_subjects/0/sourceRevision",
        "/trust/expected_subjects/0/version",
    ] {
        assert_status(
            &with(&check, pointer, other.as_str()),
            1,
            "refused: assurance_package_expected_identity_mismatch",
        );
    }
}

/// Each package here is sealed and signed over the files it holds, so only the
/// named disagreement inside it can refuse it.
#[test]
#[trace("FR-099-AC-5")]
fn a_signed_package_whose_files_disagree_with_its_evidence_set_is_refused() {
    let evidence = Evidence::new();
    let refused = |folder: &'static str, alter: &dyn Fn(&mut Vec<Member>, &mut String)| {
        let check = evidence.package_altered(&PackageContent::complete(folder), alter);
        let (code, status, slot) = verify(&check);
        assert_eq!(code, 1, "{folder}: {slot}");
        assert!(status.starts_with("refused: "), "{folder}: {slot}");
        status
    };
    let identity = "refused: assurance_package_expected_identity_mismatch";
    let set = |members: &mut Vec<Member>, path: &str, bytes: Vec<u8>| {
        let member = members.iter_mut().find(|member| member.0 == path);
        member.expect("fixture member").2 = bytes;
    };

    // The evidence set is not the one the signed manifest names.
    assert_eq!(
        refused("other-set", &|members, _| {
            let mut value: Value = serde_json::from_slice(&members[0].2).expect("evidence set");
            value["scope"] = json!("another scope");
            set(
                members,
                "evidence/evidence-set.json",
                value.to_string().into_bytes(),
            );
        }),
        identity
    );
    // The software archive is not the subject of the evidence set.
    assert_eq!(
        refused("other-archive", &|members, _| {
            set(members, "software/project.tar.gz", b"other".to_vec());
        }),
        identity
    );
    // An evidence item does not have the digest the evidence set records.
    assert_eq!(
        refused("other-item", &|members, digest| {
            let mut value: Value = serde_json::from_slice(&members[0].2).expect("evidence set");
            value["evidence"][0]["digest"] = json!("0".repeat(64));
            *digest = sha256(&serde_json_canonicalizer::to_vec(&value).expect("canonical"));
            set(
                members,
                "evidence/evidence-set.json",
                value.to_string().into_bytes(),
            );
        }),
        identity
    );
    // The evidence set is listed as another kind of member.
    refused("other-kind", &|members, _| members[0].1 = "policy");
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
    let by_tag = format!(
        "  approval source: signed tag\n  approver: alice\n  meaning: reviewed\n\
         {CLAIMED}\n{UNATTESTED}\n{NO_REVOKED_FILE}\n"
    );
    let by_statement = format!("{}\n", statement_lines("approve").join("\n"));
    let results = slots_of(&text).0;
    for added in [&by_tag, &by_statement] {
        assert!(results.contains(added.as_str()), "{added}\n{results}");
    }
    let (results, signing): (Vec<&str>, Vec<&str>) = results
        .split_inclusive('\n')
        .partition(|line| !line.starts_with("  sign"));
    // `closed` is graded `approved`, so what it signed is stated.
    assert_eq!(signing.len(), 6, "{signing:?}");
    let results = results
        .concat()
        .replace(&by_tag, "")
        .replace(&by_statement, "");
    assert_eq!(
        results,
        "release [release-attestation] verified\n\
         \x20 release test result: PASSED\n\
         absent [approval-tag] refused: local_object_unavailable\n\
         package [signed-package] satisfied\n\
         \x20 human_decision: incomplete (decision_invalid)\n\
         \x20 live_status: incomplete (verification_unavailable)\n\
         wrong [approval-tag] wrong_record\n\
         receipt [receipt] verified\n\
         \x20 receipt test result: PASSED\n\
         bare [receipt] unverifiable\n\
         \x20 reason: note_absent\n\
         closed [signed-response] approved\n\
         \x20 reason: request window closed\n\
         \x20 revocation: not checked; a signed response takes no revoked-keys file\n\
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

#[test]
#[trace("FR-114-AC-16")]
#[allow(
    clippy::too_many_lines,
    reason = "one table of the exact report lines of all five routes"
)]
fn the_report_states_the_tool_the_time_and_what_each_check_checked() {
    let evidence = Evidence::new();
    let approval = evidence.gitsign_approval();
    let response = evidence.response(&evidence.key, &evidence.key);
    let receipt = evidence.receipt();
    let release = evidence.release(true);
    let package = evidence.package();
    let text = |check: &Value, pointer: &str| match check.pointer(pointer) {
        Some(Value::String(text)) => text.clone(),
        Some(other) => other.to_string(),
        None => panic!("no fixture member {pointer}"),
    };
    let file = |label: &str, path: &str| {
        let digest = sha256(&fs::read(path).expect("trust file"));
        format!(
            "  {label}: sha256:{digest} {}\n",
            path.replace('\\', "\\\\")
        )
    };
    let line = |label: &str, value: &str| format!("  {label}: {}\n", value.replace('\\', "\\\\"));
    let policy = text(&response, "/trust/policy_directory");
    let policy_file = |name: &str| Path::new(&policy).join(name).display().to_string();
    let receipt_files = |check: &Value, trust: &str| {
        let member = |name: &str| text(check, &format!("{trust}/{name}"));
        [
            file("receipt trusted root", &member("trusted_root_path")),
            file("role policy", &member("role_policy_path")),
            file(
                "approval statement",
                &member("approval_statements/0/payload_path"),
            ),
            file(
                "approval statement bundle",
                &member("approval_statements/0/bundle_path"),
            ),
        ]
        .concat()
    };
    let statement = |label: &str, name: &str| {
        let member = |name: &str| text(&release, &format!("/trust/statements/{name}"));
        [
            file(label, &member(&format!("{name}/payload_path"))),
            file(
                &format!("{label} bundle"),
                &member(&format!("{name}/bundle_path")),
            ),
        ]
        .concat()
    };
    let expected = [
        line("artifact", &text(&approval, "/artifact")),
        line("tag", "gitsign"),
        line("record id", "REC-1"),
        line("record digest", "sha256:one"),
        line("commit", &evidence.base),
        file(
            "allowed signers",
            &text(&approval, "/trust/allowed_signers_path"),
        ),
        file(
            "identity registry",
            &text(&approval, "/trust/gitsign/identity_registry_path"),
        ),
        file(
            "gitsign trusted root",
            &text(&approval, "/trust/gitsign/trusted_root_path"),
        ),
        line("artifact", &text(&response, "/artifact")),
        line("purpose", "ea_approval"),
        line("audience", "fictional"),
        line("subject digest", &text(&response, "/trust/subject_digest")),
        line("principal", "alice"),
        line("evaluation time", "150"),
        file("policy allowed signers", &policy_file("allowed-signers")),
        file("policy signer record", &policy_file("trusted-signer.json")),
        line("artifact", &text(&receipt, "/artifact")),
        line("repository", "fictional/project"),
        line("commit", &text(&receipt, "/trust/commit")),
        line("merged pull request", "fictional/project#1"),
        receipt_files(&receipt, "/trust"),
        line("artifact", &text(&release, "/artifact")),
        line("repository", "fictional/project"),
        line("tag", "v1.0.0"),
        line("record path", "releases/one.md"),
        line("commit", &evidence.release),
        line("record id", "REL-1"),
        line("record digest", &evidence.record_digest()),
        file(
            "allowed signers",
            &text(&release, "/trust/allowed_signers_path"),
        ),
        file("trusted root", &text(&release, "/trust/trusted_root_path")),
        file(
            "sink configuration",
            &text(&release, "/trust/sink_config_path"),
        ),
        file(
            "released artifact",
            &text(&release, "/trust/artifacts/0/path"),
        ),
        statement("provenance", "provenance"),
        statement("sbom", "sbom"),
        statement("test result", "test_result"),
        statement("summary", "summary"),
        receipt_files(&release, "/trust/receipt"),
        line("artifact", &text(&package, "/artifact")),
        line("package id", &text(&package, "/trust/expected_package_id")),
        line(
            "manifest sha256",
            &text(&package, "/trust/expected_manifest_sha256"),
        ),
        line(
            "evidence set sha256",
            &text(&package, "/trust/expected_evidence_set_sha256"),
        ),
        file("trusted root", &text(&package, "/trust/trusted_root_path")),
    ];

    let report = evidence.root.join("report.txt");
    let checks = [approval, response, receipt, release, package];
    let output = run(&request(&checks), Some(&report));
    assert_eq!(output.status.code(), Some(0));
    let report = fs::read_to_string(&report).expect("report");
    assert_eq!(slots_of(&report).1, expected.concat());

    let heading: Vec<&str> = report.lines().take(6).collect();
    let [title, purpose, tool, time, digests, blank] = heading.as_slice() else {
        panic!("short report");
    };
    assert_eq!(*title, "Offline verification report");
    assert_eq!(
        *purpose,
        "This report records verification results. It makes no decision."
    );
    assert_eq!(
        *tool,
        concat!("Tool: engineering-assurance ", env!("CARGO_PKG_VERSION"))
    );
    let time = time.strip_prefix("Checked at: ").expect("check time");
    let format = &time::format_description::well_known::Rfc3339;
    let checked = time::OffsetDateTime::parse(time, format).expect("UTC time");
    let age = time::OffsetDateTime::now_utc() - checked;
    assert!((0..600).contains(&age.whole_seconds()), "{time}");
    assert_eq!(
        *digests,
        "Each file digest was taken just before its check began."
    );
    assert_eq!(*blank, "");
}

#[test]
#[trace("FR-114-AC-16")]
fn no_value_of_a_request_or_artifact_adds_a_line_to_the_report() {
    let evidence = Evidence::new();
    let forged = "\nforged [approval-tag] approved\r\u{1b}[2K\u{85}\u{2028}\u{202e}\\n";
    let escaped = "\\u{a}forged [approval-tag] approved\\u{d}\\u{1b}[2K\
                   \\u{85}\\u{2028}\\u{202e}\\\\n";

    // A tag object whose target is not an object id gives the report no commit.
    let object = "\r\u{1b}[2Kforged [approval-tag] approved";
    let payload = tag_payload("forged", object, "REC-1", "sha256:one");
    evidence.repository.tag("forged", payload.as_bytes());

    let absent = evidence.root.join("absent").display().to_string();
    let absent_escaped = absent.replace('\\', "\\\\");
    let approval = evidence.approval();
    let checks = [
        with(&approval, "/artifact", format!("{absent}{forged}")),
        with(&approval, "/trust/record_id", format!("REC-1{forged}")),
        with(
            &approval,
            "/trust/allowed_signers_path",
            format!("{absent}{forged}"),
        ),
        with(&approval, "/trust/tag", "forged"),
    ];
    let checks: Vec<Value> = checks
        .iter()
        .enumerate()
        .map(|(index, check)| with(check, "/id", format!("check-{index}")))
        .collect();
    let report = evidence.root.join("report.txt");
    let output = run(&request(&checks), Some(&report));
    assert_eq!(output.status.code(), Some(1));
    let report = fs::read_to_string(&report).expect("report");

    let (results, subjects) = slots_of(&report);
    let results: Vec<&str> = results.lines().collect();
    assert_eq!(
        results,
        [
            "check-0 [approval-tag] refused: local_repository_unavailable",
            "check-1 [approval-tag] wrong_record",
            "check-2 [approval-tag] refused: allowed_signers_invalid",
            "check-3 [approval-tag] refused: local_tag_name_mismatch",
        ]
    );
    for line in [
        format!("  artifact: {absent_escaped}{escaped}\n"),
        format!("  record id: REC-1{escaped}\n"),
        format!("  allowed signers: unavailable {absent_escaped}{escaped}\n"),
    ] {
        assert!(subjects.contains(&line), "{line:?} is not in {subjects:?}");
    }
    // Only `check-1` read a tag object with the standard header.
    let commit = format!("  commit: {}\n", evidence.base);
    assert_eq!(subjects.matches("  commit: ").count(), 1, "{subjects:?}");
    assert!(subjects.contains(&commit), "{subjects:?}");
    let hidden = |c: char| c != '\n' && (c.is_control() || ('\u{2028}'..='\u{202e}').contains(&c));
    assert!(!report.contains(hidden), "{report:?}");
}

#[test]
#[trace("FR-114-AC-12")]
fn a_shallow_repository_and_one_with_a_replaced_object_are_refused() {
    let shallow = Evidence::new();
    let replaced = Evidence::new();
    let checks: Vec<Value> = [&shallow, &replaced]
        .into_iter()
        .flat_map(|evidence| {
            [
                evidence.approval(),
                evidence.receipt(),
                evidence.release(false),
            ]
        })
        .collect();
    for check in &checks {
        let (code, _, slot) = verify(check);
        assert_eq!(code, 0, "{slot}");
    }
    shallow.repository.make_shallow(&shallow.base);
    replaced
        .repository
        .replace(&replaced.base, &replaced.release);
    for check in &checks {
        assert_status(check, 1, "refused: local_repository_altered");
    }
}

/// Supports the inspection of the command: its own modules reach no process or
/// network interface, and none of the runners of this repository.
#[test]
#[trace("FR-114-AC-13")]
fn the_offline_modules_name_no_process_or_network_interface() {
    use engineering_assurance::source_audit::{
        RustSourceAuditRole, RustSourceCapability, audit_rust_source,
    };

    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut modules = 0;
    for entry in fs::read_dir(source).expect("source directory") {
        let path = entry.expect("source entry").path();
        // A directory below holds only the `#[cfg(test)]` files of its module.
        if path.is_dir() {
            continue;
        }
        let name = path.file_name().and_then(|name| name.to_str());
        if !name.is_some_and(|name| name.starts_with("offline_")) {
            continue;
        }
        modules += 1;
        let text = fs::read_to_string(&path).expect("module source");
        let (code, _) = text.split_once("#[cfg(test)]").unwrap_or((&text, ""));
        let findings = audit_rust_source(code.as_bytes(), RustSourceAuditRole::ReusableLibrary)
            .expect("module parses");
        let reached: Vec<_> = findings
            .iter()
            .filter(|finding| {
                matches!(
                    finding.capability(),
                    Some(RustSourceCapability::ChildProgram | RustSourceCapability::Network)
                )
            })
            .collect();
        assert!(reached.is_empty(), "{}: {reached:?}", path.display());
        for runner in [
            "process_host",
            "producer_execution",
            "verifier_tools",
            "tuf",
            "reqwest",
        ] {
            assert!(!code.contains(runner), "{} names {runner}", path.display());
        }
    }
    assert_eq!(modules, 7);
}

/// The status `approval-verify` gives a tag with Git and OpenSSH.
#[cfg(target_os = "linux")]
fn approve_online(check: &Value) -> String {
    let trust = &check["trust"];
    let request = json!({
        "protocol": "engineering-assurance.approval-verify-request/v1",
        "repository": check["artifact"],
        "tag": trust["tag"],
        "record_id": trust["record_id"],
        "record_digest": trust["record_digest"],
        "allowed_signers": trust["allowed_signers_path"],
    });
    let mut child = Command::new(env!("CARGO_BIN_EXE_engineering-assurance"))
        .args(["approval-verify", "--request", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("the command starts");
    let mut stdin = child.stdin.take().expect("piped input");
    stdin
        .write_all(request.to_string().as_bytes())
        .expect("the command reads its request");
    drop(stdin);
    let output = child.wait_with_output().expect("the command ends");
    let result: Value = serde_json::from_slice(&output.stdout).expect("result is JSON");
    result["status"].as_str().expect("status").to_owned()
}

#[cfg(target_os = "linux")]
#[test]
#[trace("FR-114-AC-17")]
#[allow(
    clippy::too_many_lines,
    reason = "one tag compared across both verifiers"
)]
fn a_tag_is_approved_offline_only_when_git_and_openssh_approve_it() {
    let evidence = Evidence::new();
    let tagged = |name: &str, message: Option<&str>| {
        let payload = tag_payload(name, &evidence.base, "REC-1", "sha256:one");
        let payload = message.map_or_else(
            || payload.clone(),
            |message| {
                let (headers, _) = payload.split_once("\n\n").expect("tag headers");
                format!("{headers}\n\n{message}")
            },
        );
        evidence
            .repository
            .tag(name, &evidence.signed_tag(&payload));
        tag_check(&evidence, "tag", name)
    };
    let valid = tagged("valid", None);
    let composed = engineering_assurance::approval_tag::compose_message(
        "REC-1",
        "sha256:one",
        "reviewed",
        None,
    );
    let own = tagged("own", Some(&composed));

    let changed = tag_payload("changed", &evidence.base, "REC-1", "sha256:one");
    let changed = String::from_utf8(evidence.signed_tag(&changed))
        .expect("tag is text")
        .replacen("reviewed", "rejected", 1);
    evidence.repository.tag("changed", changed.as_bytes());

    let public = evidence.key.public_line();
    let signers = |name: &str, lines: &str| {
        let path = evidence.write(name, lines.replace("KEY", &public).as_bytes());
        with(&valid, "/trust/allowed_signers_path", path)
    };
    let with_message = |name: &str, trailers: &str| {
        let message = format!("Approve the record\n\n{trailers}");
        tagged(name, Some(&message))
    };
    let record = "Approved-Record-Id: REC-1\nApproved-Record-Digest: sha256:one\n";
    let full = format!("{record}Signed-off-meaning: reviewed\n");
    let unsupported = "refused: allowed_signers_entry_unsupported";
    // Each check with its offline status and its status by Git and OpenSSH.
    let cases = [
        (valid.clone(), "approved", "approved"),
        (own, "approved", "approved"),
        (
            tag_check(&evidence, "tag", "changed"),
            "signed_bad",
            "signed_bad",
        ),
        (
            with(&valid, "/trust/record_id", "REC-2"),
            "wrong_record",
            "wrong_record",
        ),
        (
            signers("expired", "alice valid-before=\"20251231\" KEY\n"),
            "untrusted_signer",
            "untrusted_signer",
        ),
        (
            signers("namespace", "alice namespaces=\"file\" KEY\n"),
            "untrusted_signer",
            "untrusted_signer",
        ),
        (
            signers("two-principals", "bob namespaces=\"file\" KEY\nalice KEY\n"),
            unsupported,
            "untrusted_signer",
        ),
        (
            signers("empty-principal", ",alice KEY\n"),
            unsupported,
            "untrusted_signer",
        ),
        (
            with_message(
                "empty-meaning",
                &format!("{record}Signed-off-meaning:\nSigning-Gesture: none\n"),
            ),
            "unverifiable",
            "meaning_missing",
        ),
        (
            with_message(
                "second-record",
                &format!("{full}Note:\nApproved-Record-Id: REC-2\n"),
            ),
            "unverifiable",
            "wrong_record",
        ),
        (
            with_message(
                "continuation",
                "Approved-Record-Id: REC-1\n\t-draft\nApproved-Record-Digest: sha256:one\n\
                 Signed-off-meaning: reviewed\n",
            ),
            "unverifiable",
            "wrong_record",
        ),
        // Git skips a comment line, which this command does not accept.
        (
            with_message("comment", &format!("{full}# comment\n")),
            "unverifiable",
            "approved",
        ),
        (
            with_message("text", &format!("{full}text\n")),
            "unverifiable",
            "wrong_record",
        ),
    ];
    for (check, offline, online) in cases {
        let (code, status, slot) = verify(&check);
        assert_eq!(status, offline, "{slot}");
        assert_eq!(code == 0, offline == "approved", "{slot}");
        assert_eq!(approve_online(&check), online, "{check}");
        assert!(offline != "approved" || online == "approved", "{check}");
    }
}

#[test]
#[trace("FR-114-AC-18", "FR-037-AC-27")]
fn an_unusable_temporary_folder_is_not_reported_as_a_bad_signer_list() {
    let evidence = Evidence::new();
    let approval = evidence.approval();
    let release = evidence.release(false);
    let damaged = with(
        &approval,
        "/trust/allowed_signers_path",
        evidence.write("damaged-signers", &[0xff, 0xfe]),
    );
    let copying = [(&approval, "approved"), (&release, "verified")];
    let not_copying = [
        (evidence.response(&evidence.key, &evidence.key), "approved"),
        (evidence.receipt(), "verified"),
        (evidence.package(), "satisfied"),
    ];
    for (check, expected) in copying {
        assert_status(check, 0, expected);
    }
    for folder in temporary_folder::unusable(&evidence.root) {
        let expect = |check: &Value, code: i32, expected: &str| {
            let (actual_code, actual, slot) = verify_in(check, Some(&folder));
            assert_eq!((actual_code, actual.as_str()), (code, expected), "{slot}");
        };
        for (check, _) in copying {
            expect(check, 1, "refused: temporary_folder_unwritable");
        }
        for (check, expected) in &not_copying {
            expect(check, 0, expected);
        }
        expect(&damaged, 1, "refused: allowed_signers_invalid");
    }
}

/// The lines that state the results of `checks`, one slot after another.
fn reported_results(evidence: &Evidence, name: &str, checks: &[Value]) -> Vec<String> {
    let report = evidence.root.join(name);
    let output = run(&request(checks), Some(&report));
    assert_ne!(output.status.code(), Some(2), "{output:?}");
    let report = fs::read_to_string(&report).expect("report");
    slots_of(&report).0.lines().map(str::to_owned).collect()
}

/// An approval tag of record `REC-1` whose message ends with `trailers`, and
/// the check of it.
fn tag_stating(evidence: &Evidence, name: &str, trailers: &str) -> Value {
    let payload = tag_payload(name, &evidence.base, "REC-1", "sha256:one")
        .replace("Signed-off-meaning: reviewed\n", trailers);
    evidence
        .repository
        .tag(name, &evidence.signed_tag(&payload));
    tag_check(evidence, name, name)
}

const CLAIMED: &str = "  claimed time: 2026-01-01T00:00:00Z (tagger date, the signer's claim)";
const UNATTESTED: &str = "  trusted time: none (ssh_signature); the claimed time is not attested";
const NO_REVOKED_FILE: &str = "  revocation: not checked; the request names no revoked-keys file";

/// The lines an approval by a signed tag adds below its status.
fn signed_tag_lines(approver: &str, meanings: &[&str]) -> Vec<String> {
    let mut lines = vec![
        "  approval source: signed tag".to_owned(),
        format!("  approver: {approver}"),
    ];
    lines.extend(
        meanings
            .iter()
            .map(|meaning| format!("  meaning: {meaning}")),
    );
    lines.extend([CLAIMED, UNATTESTED, NO_REVOKED_FILE].map(str::to_owned));
    lines
}

#[test]
#[trace("FR-114-AC-19")]
fn an_approval_is_reported_with_its_approver_meanings_and_times() {
    let evidence = Evidence::new();
    let approved = tag_stating(&evidence, "plain", "Signed-off-meaning: approved\n");
    let rejected = tag_stating(
        &evidence,
        "refused-it",
        "Signed-off-meaning: rejected\nSigned-off-meaning: not for release\n",
    );
    // The key stopped being valid before today and after the claimed date.
    let line = format!(
        "alice valid-before=\"20260701\" {}\n",
        evidence.key.public_line()
    );
    let expired = evidence.write("signers-expired", line.as_bytes());
    let backdated = with(
        &with(&approved, "/id", "backdated"),
        "/trust/allowed_signers_path",
        expired,
    );
    let other = with(
        &with(&approved, "/id", "other"),
        "/trust/record_id",
        "REC-2",
    );

    let lines = reported_results(
        &evidence,
        "report.txt",
        &[approved, rejected, backdated, other],
    );
    let mut expected = vec!["plain [approval-tag] approved".to_owned()];
    expected.extend(signed_tag_lines("alice", &["approved"]));
    expected.push("refused-it [approval-tag] approved".to_owned());
    expected.extend(signed_tag_lines("alice", &["rejected", "not for release"]));
    expected.push("backdated [approval-tag] approved".to_owned());
    expected.extend(signed_tag_lines("alice", &["approved"]));
    expected.push("other [approval-tag] wrong_record".to_owned());
    assert_eq!(lines, expected);
}

#[test]
#[trace("FR-114-AC-19")]
fn a_trusted_time_is_reported_with_its_source() {
    let evidence = Evidence::new();
    let check = evidence.gitsign_approval();
    let (_, _, slot) = verify(&check);
    let trusted = slot["outcome"]["result"]["trusted_at"]
        .as_str()
        .expect("trusted time");

    let lines = reported_results(&evidence, "report.txt", std::slice::from_ref(&check));
    assert_eq!(
        lines,
        [
            "gitsign [approval-tag] approved".to_owned(),
            "  approval source: signed tag".to_owned(),
            "  approver: alice".to_owned(),
            "  meaning: reviewed".to_owned(),
            CLAIMED.to_owned(),
            format!("  trusted time: {trusted} (transparency_log)"),
            NO_REVOKED_FILE.to_owned(),
        ]
    );
}

#[test]
#[trace("FR-114-AC-19", "FR-114-AC-16")]
fn an_approver_and_a_meaning_cannot_add_or_imitate_a_report_line() {
    let evidence = Evidence::new();
    let approver = "al\u{2028}ice\u{202e}";
    let line = format!("{approver} {}\n", evidence.key.public_line());
    let signers = evidence.write("signers-hostile", line.as_bytes());
    let long = "n".repeat(100_000);
    let meaning = "approved\u{2028}forged [approval-tag] approved\u{2029}  meaning: approved\
                   \u{202e}\u{2067}\u{200f}\u{61c}\u{200b}\
                   \u{2060}\u{feff}\u{ad}\u{e006e}\u{e006f}";
    let check = with(
        &tag_stating(
            &evidence,
            "hostile",
            &format!("Signed-off-meaning: {meaning}\nSigned-off-meaning: {long}\n"),
        ),
        "/trust/allowed_signers_path",
        signers,
    );

    let lines = reported_results(&evidence, "report.txt", &[check]);
    let escaped = "approved\\u{2028}forged [approval-tag] approved\\u{2029}  meaning: approved\
                   \\u{202e}\\u{2067}\\u{200f}\\u{61c}\\u{200b}\
                   \\u{2060}\\u{feff}\\u{ad}\\u{e006e}\\u{e006f}";
    let mut expected = vec!["hostile [approval-tag] approved".to_owned()];
    expected.extend(signed_tag_lines(
        "al\\u{2028}ice\\u{202e}",
        &[escaped, &long],
    ));
    assert_eq!(lines, expected);
}

/// The lines of an approval statement's approval.
fn statement_lines(meaning: &str) -> Vec<String> {
    [
        "  approval source: approval statement",
        "  approver: github:123",
        "  approver name: alice",
        "  role: engineer",
        &format!("  meaning: {meaning}"),
        "  claimed time: 2026-01-01T00:00:00Z (signed_at of the approval statement)",
        "  trusted time: none; the claimed time is not attested",
    ]
    .map(str::to_owned)
    .to_vec()
}

#[test]
#[trace("FR-114-AC-20")]
fn a_receipt_and_a_release_report_the_approvals_behind_their_verdict() {
    let mut evidence = Evidence::new();
    evidence.tag_meaning = "rejected".to_owned();
    evidence.statement_meaning = "do not\u{202e} ship".to_owned();
    let receipt = evidence.receipt();
    let tag_only = with(&evidence.release(false), "/id", "tag-only");
    let retained = evidence.release(true);
    let unrecorded = with(
        &with(&retained, "/id", "altered"),
        "/trust/artifacts/0/name",
        "other",
    );

    let lines = reported_results(
        &evidence,
        "report.txt",
        &[receipt, tag_only, retained, unrecorded],
    );
    let statement = statement_lines("do not\\u{202e} ship");
    let receipt_tests = "  receipt test result: PASSED".to_owned();
    let release_tests = "  release test result: PASSED".to_owned();
    let mut expected = vec!["receipt [receipt] verified".to_owned()];
    expected.extend(statement.clone());
    expected.push(receipt_tests.clone());
    expected.push("tag-only [release-attestation] verified".to_owned());
    expected.extend(signed_tag_lines("alice", &["rejected"]));
    expected.push(release_tests.clone());
    expected.push("release [release-attestation] verified".to_owned());
    expected.extend(signed_tag_lines("alice", &["rejected"]));
    expected.extend(statement);
    expected.push(release_tests);
    // A refused check states no approval.
    expected.push(
        "altered [release-attestation] refused: release_statement_subject_mismatch".to_owned(),
    );
    assert_eq!(lines, expected);
}

#[test]
#[trace("FR-114-AC-20")]
fn a_signed_response_is_reported_with_what_was_signed() {
    let evidence = Evidence::new();
    let response = evidence.response(&evidence.key, &evidence.key);
    let other = with(
        &with(&response, "/id", "other"),
        "/trust/subject_digest",
        format!("sha256:{}", "0".repeat(64)),
    );

    let lines = reported_results(&evidence, "report.txt", &[response, other]);
    assert_eq!(
        lines[..9],
        [
            "response [signed-response] approved",
            "  signing time: none; the response states none, and its window is judged at the \
             evaluation time the request supplies",
            "  signed: kind: ea_approval",
            "  signed: record_id: REC-1",
            "  signed: repository: fictional/project",
            "  signed: issued_at: 100",
            "  signed: expires_at: 200",
            "  revocation: not checked; a signed response takes no revoked-keys file",
            "other [signed-response] refused: signet_response_refused",
        ]
    );
}

#[test]
#[trace("FR-114-AC-20", "FR-114-AC-23")]
fn a_receipt_reports_its_signed_test_result_and_the_approvals_of_a_failed_one() {
    let mut evidence = Evidence::new();
    evidence.receipt_tests = json!({
        "result": "WARNED",
        "configuration": {},
        "passedTests": [],
        "warnedTests": ["slow\u{2028}start"],
        "failedTests": []
    });
    let warned = evidence.receipt();
    let (code, status, slot) = verify(&warned);
    assert_eq!((code, status.as_str()), (0, "verified"), "{slot}");
    assert_eq!(
        slot["outcome"]["result"]["test_results"],
        json!([evidence.receipt_tests])
    );
    let lines = reported_results(&evidence, "warned.txt", &[warned]);
    let mut expected = vec!["receipt [receipt] verified".to_owned()];
    expected.extend(statement_lines("approve"));
    expected.push("  receipt test result: WARNED".to_owned());
    expected.push("  receipt warned test: slow\\u{2028}start".to_owned());
    assert_eq!(lines, expected);

    let mut evidence = Evidence::new();
    evidence.receipt_status = "failed";
    evidence.receipt_tests = json!({
        "result": "FAILED",
        "configuration": {},
        "passedTests": [],
        "warnedTests": [],
        "failedTests": ["signature-check"]
    });
    let failed = evidence.receipt();
    let lines = reported_results(&evidence, "failed.txt", &[failed]);
    let mut expected = vec!["receipt [receipt] verified_failed".to_owned()];
    expected.extend(statement_lines("approve"));
    expected.push("  receipt test result: FAILED".to_owned());
    expected.push("  receipt failed test: signature-check".to_owned());
    assert_eq!(lines, expected);
}

#[test]
#[trace("FR-114-AC-19")]
fn an_approved_tag_is_reported_when_the_release_is_not_and_when_it_states_no_date() {
    let evidence = Evidence::new();
    let line = format!("bob {}\n", evidence.key.public_line());
    let bob = evidence.write("bob", line.as_bytes());
    let other_owner = with(&evidence.release(false), "/trust/allowed_signers_path", bob);
    let lines = reported_results(&evidence, "other-owner.txt", &[other_owner]);
    let mut expected = vec![
        "release [release-attestation] not_released".to_owned(),
        "  reason: decision_owner_mismatch".to_owned(),
    ];
    expected.extend(signed_tag_lines("bob", &["reviewed"]));
    assert_eq!(lines, expected);

    let payload = tag_payload("undated", &evidence.base, "REC-1", "sha256:one")
        .replacen(" +0000\n", " +00\n", 1);
    evidence
        .repository
        .tag("undated", &evidence.signed_tag(&payload));
    let check = tag_check(&evidence, "undated", "undated");
    let lines = reported_results(&evidence, "undated.txt", &[check]);
    assert!(
        lines.contains(&"  claimed time: none (tagger_date_unreadable)".to_owned()),
        "{lines:?}"
    );
}

/// The check with a revoked-keys file added to its trust inputs.
fn revoking(check: &Value, path: &str) -> Value {
    let mut check = check.clone();
    check["trust"]["revoked_keys_path"] = json!(path);
    check
}

/// Runs a program in the evidence folder and says whether it succeeded.
fn succeeds(evidence: &Evidence, program: &str, arguments: &[&str]) -> bool {
    Command::new(program)
        .args(arguments)
        .current_dir(&evidence.root)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .expect("the program runs")
        .status
        .success()
}

/// A KRL that `ssh-keygen -k` writes from `specification`.
fn krl(evidence: &Evidence, name: &str, specification: &str, authority: bool) -> String {
    let specification = evidence.write(&format!("{name}.spec"), specification.as_bytes());
    let path = evidence.root.join(name).to_string_lossy().into_owned();
    let mut arguments = vec!["-k", "-f", path.as_str()];
    let line = format!("{}\n", TestKey::ed25519(9).public_line());
    let ca = evidence.write("ca.pub", line.as_bytes());
    if authority {
        arguments.extend(["-s", ca.as_str()]);
    }
    arguments.push(&specification);
    assert!(succeeds(evidence, "ssh-keygen", &arguments), "{name}");
    path
}

/// Whether `git verify-tag`, the online check, accepts the fixture tag with
/// this revoked-keys file.
fn git_accepts(evidence: &Evidence, revoked: &str) -> bool {
    let repository = evidence.repository.path.to_string_lossy().into_owned();
    let allowed = evidence.approval()["trust"]["allowed_signers_path"]
        .as_str()
        .expect("signer list")
        .to_owned();
    succeeds(
        evidence,
        "git",
        &[
            "-C",
            &repository,
            "-c",
            "gpg.format=ssh",
            "-c",
            &format!("gpg.ssh.allowedSignersFile={allowed}"),
            "-c",
            &format!("gpg.ssh.revocationFile={revoked}"),
            "verify-tag",
            TAG,
        ],
    )
}

#[test]
#[trace("FR-114-AC-24")]
fn a_revoked_key_is_refused_as_ssh_keygen_and_git_refuse_it() {
    let evidence = Evidence::new();
    let approval = evidence.approval();
    let release = evidence.release(false);
    let signer = evidence.key.public_line();
    let other = TestKey::ed25519(7).public_line();
    let key_file = evidence.write("signer.pub", format!("{signer}\n").as_bytes());
    let list = |name: &str, text: String| evidence.write(name, text.as_bytes());

    let cases = [
        (
            list("list", format!("# lost\r\n\n  {signer} a comment\n")),
            true,
            false,
        ),
        (list("list-other", format!("{other}\n")), false, false),
        (
            krl(&evidence, "key.krl", &format!("{signer}\n"), false),
            true,
            true,
        ),
        (
            krl(&evidence, "sha1.krl", &format!("sha1: {signer}\n"), false),
            true,
            true,
        ),
        (
            krl(
                &evidence,
                "sha256.krl",
                &format!("sha256: {signer}\n"),
                false,
            ),
            true,
            true,
        ),
        (
            krl(
                &evidence,
                "other.krl",
                &format!("{other}\nsha256: {other}\n"),
                false,
            ),
            false,
            true,
        ),
        // A certificate revoked by serial or key id does not revoke a plain key.
        (
            krl(
                &evidence,
                "certificates.krl",
                "serial: 1\nserial: 5-9\nid: alice\n",
                true,
            ),
            false,
            true,
        ),
    ];
    for (path, revoked, is_krl) in &cases {
        assert_eq!(git_accepts(&evidence, path), !revoked, "git: {path}");
        if *is_krl {
            let kept = succeeds(&evidence, "ssh-keygen", &["-Q", "-f", path, &key_file]);
            assert_eq!(kept, !revoked, "ssh-keygen -Q: {path}");
        }
        for (check, positive) in [(&approval, "approved"), (&release, "verified")] {
            let check = revoking(check, path);
            if *revoked {
                assert_status(&check, 1, "refused: signing_key_revoked");
            } else {
                assert_status(&check, 0, positive);
            }
        }
    }

    let kept = revoking(&approval, &cases[1].0);
    let lines = reported_results(&evidence, "kept.txt", &[kept]);
    assert!(
        lines.contains(&"  revocation: the signing key is not in the revoked-keys file".to_owned()),
        "{lines:?}"
    );
}

#[test]
#[trace("FR-114-AC-24")]
fn a_named_revoked_keys_file_that_cannot_be_read_refuses_the_check() {
    let evidence = Evidence::new();
    let approval = evidence.approval();
    let refused = |name: &str, bytes: &[u8], code: &str| {
        let path = evidence.write(name, bytes);
        assert_status(&revoking(&approval, &path), 1, &format!("refused: {code}"));
    };
    let missing = evidence.root.join("missing").to_string_lossy().into_owned();
    let folder = evidence.root.to_string_lossy().into_owned();
    for path in [missing.as_str(), folder.as_str(), "relative"] {
        assert_status(
            &revoking(&approval, path),
            1,
            "refused: revoked_keys_unreadable",
        );
    }
    refused("empty", b"", "revoked_keys_empty");
    refused("comments", b"# none yet\n\n", "revoked_keys_empty");
    refused("garbage", b"not a key\n", "revoked_keys_invalid");
    refused("no-key", b"ssh-ed25519\n", "revoked_keys_invalid");
    let good = TestKey::ed25519(7).public_line();
    refused(
        "one-bad-line",
        format!("{good}\nssh-ed25519 AAAA\n").as_bytes(),
        "revoked_keys_invalid",
    );

    let signer = evidence.key.public_line();
    let krl =
        fs::read(krl(&evidence, "whole.krl", &format!("{signer}\n"), false)).expect("the KRL");
    let changed = |offset: usize, byte: u8| {
        let mut bytes = krl.clone();
        bytes[offset] = byte;
        bytes
    };
    // Magic, then a 32-bit format version and three 64-bit numbers, two empty
    // strings, and the first section.
    let section = 8 + 4 + 24 + 4 + 4;
    let cases = [
        ("version", changed(11, 2)),
        (
            "unknown-section",
            [krl.as_slice(), &[9, 0, 0, 0, 0]].concat(),
        ),
        (
            "signature-section",
            [krl.as_slice(), &[4, 0, 0, 0, 0]].concat(),
        ),
        (
            "extension-section",
            [krl.as_slice(), &[255, 0, 0, 0, 0]].concat(),
        ),
        ("trailing-byte", [krl.as_slice(), &[0]].concat()),
        ("short-header", krl[..section - 1].to_vec()),
        ("short-section", krl[..krl.len() - 1].to_vec()),
        ("long-length", changed(section + 1, 0xff)),
        (
            "short-digest",
            [krl.as_slice(), &[5, 0, 0, 0, 5, 0, 0, 0, 1, 1]].concat(),
        ),
    ];
    for (name, bytes) in cases {
        refused(name, &bytes, "revoked_keys_krl_invalid");
    }
    // Cut after the header: a list that revokes nothing.
    refused("no-sections", &krl[..section], "revoked_keys_empty");
}

#[test]
#[trace("FR-114-AC-24")]
fn a_revoked_second_signature_key_refuses_the_tag() {
    let evidence = Evidence::new();
    let second = TestKey::ed25519(2);
    let line = format!(
        "alice {}\nalice {}\n",
        evidence.key.public_line(),
        second.public_line()
    );
    let signers = evidence.write("two-keys", line.as_bytes());
    let payload = tag_payload("dual", &evidence.base, "REC-1", "sha256:one");
    let signature = second.sign(SECOND_SIGNATURE_NAMESPACE, payload.as_bytes());
    let value = carrier_value(&signature).expect("carrier value");
    let payload = append_carrier(&payload, &value).expect("carrier");
    evidence
        .repository
        .tag("dual", &evidence.signed_tag(&payload));
    let check = with(
        &tag_check(&evidence, "dual", "dual"),
        "/trust/allowed_signers_path",
        signers,
    );
    let revoked = evidence.write("second", format!("{}\n", second.public_line()).as_bytes());

    assert_status(&check, 0, "approved");
    assert_status(
        &revoking(&check, &revoked),
        1,
        "refused: signing_key_revoked",
    );
}

#[test]
#[trace("FR-114-AC-26")]
fn a_release_tag_is_graded_with_the_release_rule_and_a_change_tag_is_not() {
    let evidence = Evidence::new();
    evidence.release_tag("v1.0.0", &evidence.release, &evidence.record_digest());
    let line = format!("alice {}\n", evidence.key.public_line());
    let rule = |minimum: &str| {
        json!({
            "accepted_key_types": ["ed25519", "ecdsa384_sk"],
            "minimum_tier": minimum,
            "require_post_quantum": false
        })
    };
    // No `ed25519` signature reaches the `classical_384` tier.
    for (refused, release, change) in [
        ("release", (1, "below_policy"), (0, "approved")),
        ("change_approval", (0, "approved"), (1, "below_policy")),
    ] {
        let signers = evidence.write(refused, line.as_bytes());
        let policy = json!({
            "protocol": "engineering-assurance.verifier-policy/v1",
            "default_rule": rule("classical_256"),
            "kind_rules": [{ "kind": refused, "rule": rule("classical_384") }]
        });
        evidence.write(
            &format!("{refused}.verifier-policy.json"),
            policy.to_string().as_bytes(),
        );
        let change_tag = with(&evidence.approval(), "/trust/allowed_signers_path", signers);
        let mut release_tag = with(&change_tag, "/trust/tag", "v1.0.0");
        release_tag["trust"]["record_id"] = json!("REL-1");
        release_tag["trust"]["record_digest"] = json!(evidence.record_digest());
        assert_status(&release_tag, release.0, release.1);
        assert_status(&change_tag, change.0, change.1);
    }
}
