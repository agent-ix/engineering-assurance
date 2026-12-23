// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Process-boundary tests for `approval-trail` (FR-043) on real repositories
//! whose annotated tags are signed with fictional ed25519 keys generated inside
//! each test.

#[path = "support/temporary_folder.rs"]
mod temporary_folder;

use std::{
    fmt::Write as _,
    fs,
    io::Write,
    os::unix::fs::PermissionsExt as _,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

use base64::{Engine, engine::general_purpose::STANDARD};
use cms::{
    content_info::ContentInfo,
    signed_data::{SignedData, SignerInfos},
};
use der::{Any, Decode, Encode, asn1::SetOfVec};
use ix_trace_rs::trace;
use serde_json::{Value, json};

#[path = "support/approval_timestamp.rs"]
mod approval_timestamp;
#[path = "support/verifier_marker.rs"]
mod verifier_marker;

#[path = "support/producer_identity.rs"]
mod producer_identity;
#[path = "support/unread_signer.rs"]
mod unread_signer;

use unread_signer::add_unread_entry;

const RECORD_ID: &str = "change-record-17";
const DIGEST: &str = "sha256:0123456789abcdef";
const REQUEST_PROTOCOL: &str = "engineering-assurance.approval-trail-request/v1";
const RESULT_PROTOCOL: &str = "engineering-assurance.approval-trail-result/v1";
const APPROVAL_VERIFY_RESULT_PROTOCOL: &str = "engineering-assurance.approval-verify-result/v1";
const ALICE: &str = "alice@example.test";

struct Fixture {
    dir: tempfile::TempDir,
}

impl Fixture {
    fn root(&self) -> &Path {
        self.dir.path()
    }

    fn repo(&self) -> PathBuf {
        self.root().join("repo")
    }

    fn allowed(&self) -> PathBuf {
        self.root().join("allowed_signers")
    }
}

fn run_program(
    program: &str,
    directory: &Path,
    arguments: &[&str],
    input: Option<&[u8]>,
) -> Vec<u8> {
    let mut child = Command::new(program)
        .args(arguments)
        .current_dir(directory)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env_remove("GIT_DIR")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("program must start");
    let mut stdin = child.stdin.take().expect("stdin");
    if let Some(input) = input {
        stdin.write_all(input).expect("input");
    }
    drop(stdin);
    let output = child.wait_with_output().expect("output");
    assert!(
        output.status.success(),
        "{program} {arguments:?}: {output:?}"
    );
    output.stdout
}

fn git(repo: &Path, arguments: &[&str]) -> String {
    let mut all = vec!["-c", "user.name=t", "-c", "user.email=t@example.invalid"];
    all.extend_from_slice(arguments);
    String::from_utf8(run_program("git", repo, &all, None)).expect("utf-8")
}

/// A repository with one commit, keys `a` and `b`, and an allowed-signers file
/// mapping `a` to alice (key `b` is unlisted).
fn fixture() -> Fixture {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    for key in ["a", "b"] {
        let path = root.join(key);
        run_program(
            "ssh-keygen",
            root,
            &[
                "-q",
                "-t",
                "ed25519",
                "-N",
                "",
                "-C",
                key,
                "-f",
                path.to_str().expect("utf-8"),
            ],
            None,
        );
    }
    let public = fs::read_to_string(root.join("a.pub")).expect("key");
    fs::write(root.join("allowed_signers"), format!("{ALICE} {public}")).expect("signers");
    let repo = root.join("repo");
    fs::create_dir(&repo).expect("repo dir");
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "base"]);
    Fixture { dir }
}

fn message(id: &str, digest: &str, meaning: Option<&str>) -> String {
    let base =
        format!("Approve the change\n\nApproved-Record-Id: {id}\nApproved-Record-Digest: {digest}");
    meaning.map_or_else(
        || base.clone(),
        |meaning| format!("{base}\nSigned-off-meaning: {meaning}"),
    )
}

fn good(meaning: &str) -> String {
    message(RECORD_ID, DIGEST, Some(meaning))
}

/// Signs an annotated tag whose tagger date is `date` (a git date with a zone).
fn signed_tag(fixture: &Fixture, key: &str, name: &str, text: &str, date: &str) {
    let public = fixture.root().join(format!("{key}.pub"));
    let output = Command::new("git")
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.invalid",
            "-c",
            "gpg.format=ssh",
            "-c",
            &format!("user.signingkey={}", public.display()),
            "tag",
            "-s",
            "-m",
            text,
            name,
        ])
        .current_dir(fixture.repo())
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_COMMITTER_DATE", date)
        .env_remove("GIT_DIR")
        .output()
        .expect("git");
    assert!(output.status.success(), "{output:?}");
}

/// An unsigned annotated tag object written as is, with the given header lines.
fn forged_tag(fixture: &Fixture, name: &str, tagger: Option<&str>, message: &[u8]) {
    let repo = fixture.repo();
    let commit = git(&repo, &["rev-parse", "HEAD"]);
    let tagger = tagger.map_or_else(String::new, |line| format!("tagger {line}\n"));
    let mut object = format!(
        "object {}\ntype commit\ntag {name}\n{tagger}\n",
        commit.trim()
    )
    .into_bytes();
    object.extend_from_slice(message);
    let id = run_program(
        "git",
        &repo,
        &["hash-object", "-t", "tag", "-w", "--literally", "--stdin"],
        Some(&object),
    );
    let id = String::from_utf8(id).expect("utf-8");
    git(
        &repo,
        &["update-ref", &format!("refs/tags/{name}"), id.trim()],
    );
}

fn request(fixture: &Fixture) -> Value {
    json!({
        "protocol": REQUEST_PROTOCOL,
        "repository": fixture.repo().display().to_string(),
        "record_id": RECORD_ID,
        "record_digest": DIGEST,
        "allowed_signers": fixture.allowed().display().to_string(),
    })
}

fn run_command(subcommand: &str, body: &[u8], extra: &[&str]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_engineering-assurance"))
        .args([subcommand, "--request", "-"])
        .args(extra)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the Cargo-built CLI must start");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(body)
        .expect("request");
    child.wait_with_output().expect("output")
}

fn trail_of(request: &Value) -> Value {
    let output = run_command("approval-trail", request.to_string().as_bytes(), &[]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let text = std::str::from_utf8(&output.stdout).expect("utf-8");
    assert!(
        text.ends_with('\n') && text.matches('\n').count() == 1,
        "{text:?}"
    );
    let value: Value = serde_json::from_str(text).expect("json line");
    assert_eq!(value["protocol"], RESULT_PROTOCOL);
    producer_identity::assert_producer(&value);
    for entry in value["entries"].as_array().expect("entries") {
        producer_identity::assert_producer(entry);
        assert_eq!(entry["generated_at"], value["generated_at"]);
    }
    value
}

fn trail(fixture: &Fixture) -> Value {
    trail_of(&request(fixture))
}

#[test]
#[trace("FR-041-AC-40", "FR-041-AC-41", "FR-043-AC-27", "FR-043-AC-35")]
#[allow(
    clippy::too_many_lines,
    reason = "one timestamped tag read by both commands"
)]
fn ssh_timestamp_is_bound_to_the_approved_tag_in_verify_and_trail() {
    let fixture = fixture();
    for (tag, date) in [
        ("v-one", "2026-05-01T09:00:00Z"),
        ("v-two", "2026-05-02T09:00:00Z"),
    ] {
        signed_tag(&fixture, "a", tag, &good("reviewed"), date);
    }
    let object_id = |tag| git(&fixture.repo(), &["rev-parse", tag]).trim().to_owned();
    let object = object_id("v-one");
    let different_object = object_id("v-two");
    let bytes = run_program("git", &fixture.repo(), &["cat-file", "tag", &object], None);
    let trusted_root = fixture.root().join("trusted-root.json");
    let root = approval_timestamp::issuer(fixture.root());
    let root_bytes = serde_json::to_vec(&root).expect("trust bytes");
    fs::write(&trusted_root, &root_bytes).expect("trust root");
    let before = time::OffsetDateTime::now_utc().unix_timestamp();
    let proof = approval_timestamp::response(fixture.root(), &bytes);
    let after = time::OffsetDateTime::now_utc().unix_timestamp();
    let evidence = fixture.root().join("timestamps");
    fs::create_dir(&evidence).expect("evidence directory");
    let proof_path = evidence.join(format!("{object}.tsr"));
    fs::write(&proof_path, &proof).expect("exact object proof");
    fs::write(evidence.join(format!("{different_object}.tsr")), &proof).expect("substituted proof");
    let mut trail_request = request(&fixture);
    trail_request["timestamp_evidence"] =
        json!({"directory": evidence, "trusted_root":trusted_root});
    let mut verify_request = trail_request.clone();
    verify_request["protocol"] = json!("engineering-assurance.approval-verify-request/v1");
    verify_request["tag"] = json!("v-one");
    let verify = |input: &Value| {
        let output = run_command("approval-verify", input.to_string().as_bytes(), &[]);
        assert!(output.status.success(), "{output:?}");
        serde_json::from_slice::<Value>(&output.stdout).expect("verify result")
    };
    let checked = verify(&verify_request);
    assert_eq!(checked["status"], "approved", "{checked}");
    assert_eq!(checked["trusted_at_source"], "rfc3161", "{checked}");
    assert_eq!(checked["signed_at"], "2026-05-01T09:00:00Z");
    let trusted_at = checked["trusted_at"].as_str().expect("verified time");
    let seconds =
        time::OffsetDateTime::parse(trusted_at, &time::format_description::well_known::Rfc3339)
            .expect("UTC time")
            .unix_timestamp();
    assert!((before..=after).contains(&seconds), "{trusted_at}");
    let root_digest = sha256_of(&root_bytes);
    let proof_digest = sha256_of(&proof);
    assert_eq!(
        checked["trust"]["timestamp_trusted_root_sha256"],
        root_digest
    );
    assert_eq!(checked["timestamp_response_sha256"], proof_digest);
    let signed_seconds = time::OffsetDateTime::parse(
        checked["signed_at"].as_str().expect("tagger date"),
        &time::format_description::well_known::Rfc3339,
    )
    .expect("signed time")
    .unix_timestamp();
    assert_eq!(checked["time_skew"], signed_seconds - seconds);

    let trail = trail_of(&trail_request);
    assert_eq!(trail["entries"][0]["object"], object);
    assert_eq!(trail["entries"][0]["trusted_at"], trusted_at);
    assert_eq!(trail["entries"][0]["trusted_at_source"], "rfc3161");
    assert_eq!(trail["entries"][0]["time_skew"], checked["time_skew"]);
    assert_eq!(
        trail["entries"][0]["timestamp_response_sha256"],
        proof_digest
    );
    assert_eq!(trail["entries"][1]["object"], different_object);
    assert_eq!(trail["entries"][1]["status"], "approved");
    assert_eq!(
        trail["entries"][1]["trusted_at_missing"],
        "rfc3161_unverified"
    );
    assert_eq!(trail["trust"]["timestamp_trusted_root_sha256"], root_digest);
    let output = run_command(
        "approval-trail",
        trail_request.to_string().as_bytes(),
        &["--format", "table"],
    );
    assert!(output.status.success(), "{output:?}");
    let table = String::from_utf8(output.stdout).expect("table");
    let time_cells = |tag| {
        table
            .lines()
            .skip(1)
            .find_map(|row| {
                let mut cells = row.split_whitespace().skip(5);
                (cells.next() == Some(tag)).then(|| cells.collect::<Vec<_>>())
            })
            .unwrap_or_else(|| panic!("no row for {tag}:\n{table}"))
    };
    assert_eq!(time_cells("v-one"), [trusted_at, "rfc3161", "-"]);
    assert_eq!(time_cells("v-two"), ["-", "-", "rfc3161_unverified"]);

    let renewed_proof = approval_timestamp::response(fixture.root(), &bytes);
    assert_ne!(proof, renewed_proof, "independently issued responses");
    fs::write(&proof_path, &renewed_proof).expect("renewed proof");
    let renewed = verify(&verify_request);
    assert_eq!(renewed["trusted_at_source"], "rfc3161");
    assert_eq!(
        renewed["timestamp_response_sha256"],
        sha256_of(&renewed_proof)
    );

    let mut wrong_record = verify_request.clone();
    wrong_record["record_digest"] = json!("different digest");
    let refused = verify(&wrong_record);
    assert_eq!(refused["status"], "wrong_record");
    assert!(refused.get("trusted_at").is_none() && refused.get("trusted_at_missing").is_none());

    let expect_missing = |reason| {
        let result = verify(&verify_request);
        assert_eq!(result["status"], "approved", "{result}");
        assert_eq!(result["trusted_at_missing"], reason);
        assert!(
            result.get("trusted_at").is_none() && result.get("timestamp_response_sha256").is_none()
        );
    };
    let marker = b"-----BEGIN SSH SIGNATURE-----";
    let signature_offset = bytes
        .windows(marker.len())
        .position(|part| part == marker)
        .expect("SSH signature marker");
    let unsigned_proof = approval_timestamp::response(fixture.root(), &bytes[..signature_offset]);
    let bare_token = approval_timestamp::bare_token(fixture.root(), &proof);
    for invalid in [
        unsigned_proof,
        bare_token,
        vec![0xff; (64 * 1024) + 1],
        vec![0xff; 30],
    ] {
        fs::write(&proof_path, invalid).expect("bad proof");
        expect_missing("rfc3161_unverified");
    }
    fs::remove_file(&proof_path).expect("remove proof");
    expect_missing("rfc3161_missing");
    fs::write(&proof_path, proof).expect("restore proof");
    let mut expired = root;
    expired["timestampAuthorities"][0]["validFor"] = json!({
        "start":"2025-01-01T00:00:00Z", "end":"2025-12-31T23:59:59Z"
    });
    fs::write(&trusted_root, expired.to_string()).expect("expired authority");
    expect_missing("rfc3161_unverified");

    let expect_refusal = |request: &Value, code| {
        let output = run_command("approval-verify", request.to_string().as_bytes(), &[]);
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        let error: Value = serde_json::from_slice(&output.stdout).expect("machine error");
        assert_eq!(error["code"], code, "{error}");
    };
    for (member, value) in [("directory", "relative"), ("additional", "unknown")] {
        let mut invalid = verify_request.clone();
        invalid["timestamp_evidence"][member] = json!(value);
        expect_refusal(&invalid, "approval_verify_request_invalid");
    }
    fs::remove_file(&trusted_root).expect("missing root");
    expect_refusal(&verify_request, "approval_verify_timestamp_trust_invalid");
    let output = run_command("approval-trail", trail_request.to_string().as_bytes(), &[]);
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let error: Value = serde_json::from_slice(&output.stdout).expect("machine error");
    assert_eq!(error["code"], "approval_trail_timestamp_trust_invalid");
    for invalid in [
        vec![b' '; (1024 * 1024) + 1],
        b"not a root".to_vec(),
        b"{\"mediaType\":\"application/vnd.dev.sigstore.trustedroot+json;version=0.1\"}".to_vec(),
    ] {
        fs::write(&trusted_root, invalid).expect("invalid trust input");
        expect_refusal(&verify_request, "approval_verify_timestamp_trust_invalid");
    }
}

fn approval(fixture: &Fixture, tag: &str) -> Value {
    let request = json!({
        "protocol": "engineering-assurance.approval-verify-request/v1",
        "repository": fixture.repo().display().to_string(),
        "tag": tag,
        "record_id": RECORD_ID,
        "record_digest": DIGEST,
        "allowed_signers": fixture.allowed().display().to_string(),
    });
    let output = run_command("approval-verify", request.to_string().as_bytes(), &[]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let text = std::str::from_utf8(&output.stdout).expect("utf-8");
    assert!(
        text.ends_with('\n') && text.matches('\n').count() == 1,
        "{text:?}"
    );
    let value: Value = serde_json::from_str(text).expect("json line");
    assert_eq!(value["protocol"], APPROVAL_VERIFY_RESULT_PROTOCOL);
    value
}

/// The `tag_receipts` request member over policy files written into the fixture:
/// one `receipt_writer` identity for tag receipts, the given `prefixes` and
/// `accepted_tags`.
fn tag_receipts_member(fixture: &Fixture, prefixes: &[&str], accepted: &Value) -> Value {
    let identities = json!({
        "protocol": "engineering-assurance.workflow-identities/v1",
        "identities": [{
            "role": "receipt_writer",
            "issuer": "https://token.actions.githubusercontent.com",
            "repository": "fictional/engineering-assurance",
            "workflow_path": ".github/workflows/tag-receipt.yml",
            "ref": "refs/heads/main",
            "source_repository": "fictional/project",
            "source_workflow_path": ".github/workflows/tag-receipt-push.yml",
            "event": "push",
            "source_ref_prefix": "refs/tags/approve-"
        }]
    });
    let policy = json!({
        "protocol": "engineering-assurance.receipt-policy/v1",
        "tag_receipts": {"prefixes": prefixes, "accepted_tags": accepted}
    });
    let identities_path = fixture.root().join("workflow-identities.json");
    let policy_path = fixture.root().join("receipt-policy.json");
    fs::write(&identities_path, identities.to_string()).expect("identities");
    fs::write(&policy_path, policy.to_string()).expect("policy");
    json!({
        "workflow_identities": identities_path.display().to_string(),
        "receipt_policy": policy_path.display().to_string(),
    })
}

/// The trail of a request that carries tag receipts whose policy covers no tag
/// of the fixture and accepts nothing.
fn trail_with_tag_receipts(fixture: &Fixture) -> Value {
    let mut body = request(fixture);
    body["tag_receipts"] = tag_receipts_member(fixture, &["no-such-prefix-"], &json!([]));
    trail_of(&body)
}

fn tags(trail: &Value) -> Vec<String> {
    trail["entries"]
        .as_array()
        .expect("entries")
        .iter()
        .map(|e| e["tag"].as_str().expect("tag").to_owned())
        .collect()
}

fn entry<'a>(trail: &'a Value, tag: &str) -> &'a Value {
    trail["entries"]
        .as_array()
        .expect("entries")
        .iter()
        .find(|e| e["tag"] == tag)
        .unwrap_or_else(|| panic!("{tag} not listed: {trail}"))
}

#[test]
#[trace("FR-043-AC-26")]
fn tc_1202_empty_trail_carries_producer_identity() {
    let fixture = fixture();
    let result = trail(&fixture);
    assert_eq!(
        result["entries"].as_array().expect("entries").as_slice(),
        [] as [Value; 0]
    );
    producer_identity::assert_producer(&result);
}

#[test]
#[trace("FR-043-AC-1", "FR-043-CON-3")]
fn tc_352_an_approval_and_a_later_revocation_are_listed_in_time_order() {
    let fixture = fixture();
    // The later tag sorts first by name and is created first.
    signed_tag(
        &fixture,
        "a",
        "a-revoke",
        &good("revoked"),
        "2026-05-02T09:00:00+0000",
    );
    signed_tag(
        &fixture,
        "a",
        "z-approve",
        &good("approved"),
        "2026-05-01T09:00:00+0000",
    );
    let result = trail_with_tag_receipts(&fixture);
    assert_eq!(tags(&result), ["z-approve", "a-revoke"]);
    for (tag, meaning, at) in [
        ("z-approve", "approved", "2026-05-01T09:00:00Z"),
        ("a-revoke", "revoked", "2026-05-02T09:00:00Z"),
    ] {
        let listed = entry(&result, tag);
        assert_eq!(listed["status"], "approved", "{listed}");
        assert_eq!(listed["approver"], ALICE);
        assert_eq!(listed["meaning"], json!([meaning]));
        assert_eq!(listed["signed_at"], at);
        assert_eq!(listed["claimed_at"], at);
    }
    assert_eq!(result["ordering"], "claimed_at_ascending");
    assert_eq!(result["record_id"], RECORD_ID);
    assert_eq!(result["record_digest"], DIGEST);
    assert_eq!(
        result["trust"]["allowed_signers"],
        fixture.allowed().display().to_string()
    );
    assert_eq!(result["considered"], 2);
    assert_eq!(result["unreadable"], json!([]));
    assert_eq!(result["complete"], true);
    assert_eq!(result["truncated"], false);
    assert!(result.get("truncation").is_none());
}

#[test]
#[trace("FR-043-AC-2", "FR-043-CON-3")]
fn tc_353_failed_and_untrusted_approvals_are_listed_with_their_verdict() {
    let fixture = fixture();
    let date = "2026-05-01T09:00:00+0000";
    signed_tag(&fixture, "a", "v-ok", &good("approved"), date);
    signed_tag(
        &fixture,
        "a",
        "v-bad",
        &format!("{}\nSigning-Gesture: agent_confirm", good("approved")),
        date,
    );
    let repo = fixture.repo();
    let object = git(&repo, &["cat-file", "tag", "v-bad"]).replace("reviewed", "x");
    let tampered = object.replace("Approve the change", "Approve the changes");
    let id = run_program(
        "git",
        &repo,
        &["hash-object", "-t", "tag", "-w", "--literally", "--stdin"],
        Some(tampered.as_bytes()),
    );
    git(
        &repo,
        &[
            "update-ref",
            "refs/tags/v-bad",
            String::from_utf8(id).expect("utf-8").trim(),
        ],
    );
    signed_tag(
        &fixture,
        "b",
        "v-untrusted",
        &format!("{}\nSigning-Gesture: agent_confirm", good("approved")),
        date,
    );
    signed_tag(
        &fixture,
        "a",
        "v-digest",
        &format!(
            "{}\nSigning-Gesture: agent_confirm",
            message(RECORD_ID, "sha256:other", Some("approved"))
        ),
        date,
    );
    signed_tag(
        &fixture,
        "a",
        "v-nomeaning",
        &format!(
            "{}\nSigning-Gesture: agent_confirm",
            message(RECORD_ID, DIGEST, None)
        ),
        date,
    );
    let result = trail(&fixture);
    assert_eq!(result["entries"].as_array().expect("entries").len(), 5);
    for (tag, expected) in [
        ("v-ok", "approved"),
        ("v-bad", "signed_bad"),
        ("v-untrusted", "untrusted_signer"),
        ("v-digest", "wrong_record"),
        ("v-nomeaning", "meaning_missing"),
    ] {
        assert_eq!(entry(&result, tag)["status"], expected, "{tag}");
        if expected != "approved" {
            assert!(
                entry(&result, tag).get("gesture").is_none(),
                "{tag}: {}",
                entry(&result, tag)
            );
        }
    }
    assert!(entry(&result, "v-untrusted").get("approver").is_none());
}

#[test]
#[trace("FR-086-AC-6")]
fn trail_carries_declared_and_undeclared_gestures_from_approval_verify() {
    let fixture = fixture();
    signed_tag(
        &fixture,
        "a",
        "v-no-gesture",
        &good("approved"),
        "2026-05-01T08:00:00+0000",
    );
    signed_tag(
        &fixture,
        "a",
        "v-gesture",
        &format!("{}\nSigning-Gesture: agent_confirm", good("approved")),
        "2026-05-01T09:00:00+0000",
    );

    let undeclared_verified = approval(&fixture, "v-no-gesture");
    let verified = approval(&fixture, "v-gesture");
    let listed = trail(&fixture);
    let undeclared_entry = entry(&listed, "v-no-gesture");
    let listed_entry = entry(&listed, "v-gesture");
    assert_eq!(
        undeclared_verified["status"], "approved",
        "{undeclared_verified}"
    );
    assert_eq!(undeclared_verified["gesture"], json!({"declared": "none"}));
    assert_eq!(undeclared_entry["gesture"], undeclared_verified["gesture"]);
    assert_eq!(verified["status"], "approved", "{verified}");
    assert_eq!(verified["gesture"], json!({"declared": "agent_confirm"}));
    assert_eq!(listed_entry["gesture"], verified["gesture"]);
}

#[test]
#[trace("FR-043-AC-3")]
fn tc_354_other_records_and_non_approval_tags_are_not_listed() {
    let fixture = fixture();
    let date = "2026-05-01T09:00:00+0000";
    signed_tag(&fixture, "a", "v-mine", &good("approved"), date);
    signed_tag(
        &fixture,
        "a",
        "v-other",
        &message("another-record", DIGEST, Some("approved")),
        date,
    );
    git(&fixture.repo(), &["tag", "v-light"]);
    git(
        &fixture.repo(),
        &["tag", "-a", "-m", "plain release note", "v-plain"],
    );
    let result = trail_with_tag_receipts(&fixture);
    assert_eq!(tags(&result), ["v-mine"]);
    assert_eq!(result["considered"], 4);
    assert_eq!(result["unreadable"], json!([]));
    assert_eq!(result["complete"], true);
}

#[test]
#[trace("FR-043-AC-4", "FR-043-CON-1")]
fn tc_355_each_entry_is_the_approval_verify_result_for_its_tag() {
    let fixture = fixture();
    let date = "2026-05-01T09:00:00-0800";
    signed_tag(&fixture, "a", "v-ok", &good("approved"), date);
    signed_tag(&fixture, "b", "v-untrusted", &good("approved"), date);
    signed_tag(
        &fixture,
        "a",
        "v-digest",
        &message(RECORD_ID, "sha256:other", Some("approved")),
        date,
    );
    let result = trail(&fixture);
    for tag in ["v-ok", "v-untrusted", "v-digest"] {
        let mut body = request(&fixture);
        body["tag"] = json!(tag);
        body["protocol"] = json!("engineering-assurance.approval-verify-request/v1");
        let output = run_command("approval-verify", body.to_string().as_bytes(), &[]);
        let mut verified: Value = serde_json::from_slice(&output.stdout).expect("json");
        let members = verified.as_object_mut().expect("object");
        for echo in ["protocol", "record_id", "record_digest", "trust"] {
            members.remove(echo);
        }
        let mut listed = entry(&result, tag).clone();
        let claimed = listed.as_object_mut().expect("object").remove("claimed_at");
        let object = listed.as_object_mut().expect("object").remove("object");
        assert_eq!(
            object,
            Some(json!(
                git(&fixture.repo(), &["rev-parse", &format!("refs/tags/{tag}")]).trim()
            )),
            "{tag}"
        );
        assert_eq!(
            verified["tag_object_id"],
            object.clone().expect("tag object"),
            "{tag}"
        );
        verified
            .as_object_mut()
            .expect("approval result")
            .remove("tag_object_id");
        let verified_generated_at = verified
            .as_object_mut()
            .expect("approval result")
            .remove("generated_at");
        assert_eq!(
            listed
                .as_object_mut()
                .expect("trail entry")
                .remove("generated_at"),
            Some(result["generated_at"].clone()),
            "trail entry shares the invocation timestamp"
        );
        // Each command grades at its own clock sample. An untrusted signer is
        // not graded.
        let verified_generated_at = verified_generated_at.expect("generated_at");
        if tag == "v-untrusted" {
            assert!(listed["signature"].get("grading").is_none(), "{listed}");
        } else {
            assert_eq!(
                listed["signature"]["grading"]["evaluated_at"],
                result["generated_at"]
            );
            assert_eq!(
                verified["signature"]["grading"]["evaluated_at"],
                verified_generated_at
            );
            listed["signature"] = without_instant(listed["signature"].take());
            verified["signature"] = without_instant(verified["signature"].take());
        }
        assert_eq!(listed, verified, "{tag}");
        assert_eq!(claimed, Some(json!("2026-05-01T17:00:00Z")), "{tag}");
    }
}

#[test]
#[trace("FR-043-AC-5")]
fn tc_356_entries_without_a_time_follow_the_timed_ones_by_tag_name() {
    let fixture = fixture();
    let unsigned = message(RECORD_ID, DIGEST, Some("approved"));
    forged_tag(&fixture, "n-b", None, unsigned.as_bytes());
    forged_tag(
        &fixture,
        "n-a",
        Some("t <t@example.invalid> yesterday +0000"),
        unsigned.as_bytes(),
    );
    forged_tag(
        &fixture,
        "t-late",
        Some("t <t@example.invalid> 1800000000 +0000"),
        unsigned.as_bytes(),
    );
    signed_tag(
        &fixture,
        "b",
        "t-early",
        &good("approved"),
        "2026-01-01T00:00:00+0000",
    );
    let result = trail(&fixture);
    assert_eq!(tags(&result), ["t-early", "t-late", "n-a", "n-b"]);
    // The claim is shown whatever the verdict, and attests nothing.
    let early = entry(&result, "t-early");
    assert_eq!(early["status"], "untrusted_signer");
    assert_eq!(early["claimed_at"], "2026-01-01T00:00:00Z");
    assert!(early.get("signed_at").is_none());
    assert_eq!(entry(&result, "t-late")["status"], "unsigned");
    assert!(entry(&result, "n-a").get("claimed_at").is_none());
    assert!(entry(&result, "n-b").get("claimed_at").is_none());
}

#[test]
#[trace("FR-043-AC-6")]
fn tc_357_more_than_ten_thousand_tags_are_truncated_and_say_so() {
    let fixture = fixture();
    let repo = fixture.repo();
    let commit = git(&repo, &["rev-parse", "HEAD"]);
    let mut updates = String::new();
    for n in 0..10_001 {
        writeln!(updates, "create refs/tags/l-{n:05} {}", commit.trim()).expect("string");
    }
    run_program(
        "git",
        &repo,
        &["update-ref", "--stdin"],
        Some(updates.as_bytes()),
    );
    let result = trail(&fixture);
    assert_eq!(result["truncated"], true);
    assert_eq!(result["truncation"], "tag_limit");
    assert_eq!(result["considered"], 10_000);
    assert_eq!(tags(&result), Vec::<String>::new());
}

#[test]
#[trace("FR-043-AC-7")]
fn tc_358_hostile_tag_names_are_listed_and_run_nothing() {
    let fixture = fixture();
    signed_tag(
        &fixture,
        "a",
        "base",
        &good("approved"),
        "2026-05-01T09:00:00+0000",
    );
    let repo = fixture.repo();
    let names = [
        "--help",
        "--end-of-options",
        "HEAD",
        "main",
        "a;touch${IFS}pwned",
        "a$(touch${IFS}pwned)",
        "it's",
        "a\"b",
        "b`touch${IFS}pwned`",
    ];
    // `git tag` refuses some of these names, so the objects are made by hand.
    let text = format!("{}\n", good("approved"));
    for name in names {
        forged_signed_tag(&fixture, "a", name, text.as_bytes());
    }
    let result = trail(&fixture);
    let mut listed = tags(&result);
    listed.sort();
    let mut expected: Vec<String> = names.iter().map(|n| (*n).to_owned()).collect();
    expected.push("base".to_owned());
    expected.sort();
    assert_eq!(listed, expected);
    for tag in &listed {
        assert_eq!(entry(&result, tag)["status"], "approved", "{tag}");
    }
    assert!(!repo.join("pwned").exists());
    assert!(!Path::new("pwned").exists());
}

/// Signs an annotated tag whose message is exactly `message` (bytes), with the
/// tagger date 1700000000.
fn forged_signed_tag(fixture: &Fixture, key: &str, name: &str, message: &[u8]) {
    let repo = fixture.repo();
    let commit = git(&repo, &["rev-parse", "HEAD"]);
    let mut payload = format!(
        "object {}\ntype commit\ntag {name}\ntagger t <t@example.invalid> 1700000000 +0000\n\n",
        commit.trim()
    )
    .into_bytes();
    payload.extend_from_slice(message);
    let path = fixture.root().join(format!("{name}.payload"));
    fs::write(&path, &payload).expect("payload");
    let private = fixture.root().join(key);
    run_program(
        "ssh-keygen",
        fixture.root(),
        &[
            "-Y",
            "sign",
            "-n",
            "git",
            "-f",
            private.to_str().expect("utf-8"),
            path.to_str().expect("utf-8"),
        ],
        None,
    );
    let mut object = payload;
    object.extend(fs::read(fixture.root().join(format!("{name}.payload.sig"))).expect("sig"));
    let id = run_program(
        "git",
        &repo,
        &["hash-object", "-t", "tag", "-w", "--literally", "--stdin"],
        Some(&object),
    );
    let id = String::from_utf8(id).expect("utf-8");
    git(
        &repo,
        &["update-ref", &format!("refs/tags/{name}"), id.trim()],
    );
}

#[test]
#[trace("FR-043-AC-8")]
fn tc_359_a_signed_tag_whose_message_cannot_be_read_is_listed_as_unreadable() {
    let fixture = fixture();
    signed_tag(
        &fixture,
        "a",
        "v-ok",
        &good("approved"),
        "2026-05-01T09:00:00+0000",
    );
    let nul = format!(
        "Approve the change\n\nApproved-Record-Id: {RECORD_ID}\0\nApproved-Record-Digest: {DIGEST}\n"
    );
    forged_signed_tag(&fixture, "a", "v-nul", nul.as_bytes());
    let result = trail(&fixture);
    assert_eq!(tags(&result), ["v-ok"]);
    assert_eq!(
        result["unreadable"],
        json!([{"tag": "v-nul", "reason": "trailer_unreadable"}])
    );
    assert_eq!(result["complete"], false);
    assert_eq!(result["truncated"], false);
    assert_eq!(result["considered"], 2);
}

#[test]
#[cfg_attr(
    target_os = "macos",
    ignore = "requires creating a non-UTF-8 Git ref; macOS filesystem APIs reject it"
)]
#[trace("FR-043-AC-14")]
fn tc_363_a_tag_with_a_non_utf8_name_is_listed_escaped() {
    use std::os::unix::ffi::OsStrExt;
    let fixture = fixture();
    signed_tag(
        &fixture,
        "a",
        "base",
        &good("approved"),
        "2026-05-01T09:00:00+0000",
    );
    let repo = fixture.repo();
    let id = git(&repo, &["rev-parse", "refs/tags/base"]);
    let status = Command::new("git")
        .arg("update-ref")
        .arg(std::ffi::OsStr::from_bytes(b"refs/tags/caf\xe9"))
        .arg(id.trim())
        .current_dir(&repo)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .status()
        .expect("git");
    assert!(status.success());
    let result = trail(&fixture);
    assert_eq!(tags(&result), ["base"]);
    assert_eq!(
        result["unreadable"],
        json!([{
            "tag": "caf\\xe9",
            "tag_escaped": true,
            "tag_hex": "636166e9",
            "reason": "tag_name_not_utf8",
        }])
    );
    assert_eq!(result["complete"], false);
}

#[test]
#[trace("FR-043-AC-15")]
fn tc_364_a_tag_over_the_output_bound_is_listed_with_the_approval_verify_reason() {
    let fixture = fixture();
    let mut message = vec![b'x'; 9 * 1024 * 1024];
    message.extend_from_slice(
        format!(
            "\n\nApproved-Record-Id: {RECORD_ID}\nApproved-Record-Digest: {DIGEST}\nSigned-off-meaning: revoked\n"
        )
        .as_bytes(),
    );
    forged_tag(
        &fixture,
        "v-huge",
        Some("t <t@example.invalid> 1700000000 +0000"),
        &message,
    );
    let mut body = request(&fixture);
    body["tag"] = json!("v-huge");
    body["protocol"] = json!("engineering-assurance.approval-verify-request/v1");
    let output = run_command("approval-verify", body.to_string().as_bytes(), &[]);
    let verified: Value = serde_json::from_slice(&output.stdout).expect("json");
    assert_eq!(verified["status"], "unverifiable");
    assert_eq!(verified["reason"], "output_exceeded");
    let result = trail(&fixture);
    assert_eq!(tags(&result), Vec::<String>::new());
    assert_eq!(
        result["unreadable"],
        json!([{"tag": "v-huge", "reason": "output_exceeded"}])
    );
    assert_eq!(result["complete"], false);
}

#[test]
#[trace("FR-043-AC-17", "FR-036-AC-26")]
fn tc_366_entries_carry_the_verified_tag_object_id() {
    let fixture = fixture();
    signed_tag(
        &fixture,
        "a",
        "v-1",
        &good("approved"),
        "2026-05-01T09:00:00+0000",
    );
    let repo = fixture.repo();
    let id = git(&repo, &["rev-parse", "refs/tags/v-1"]);
    git(&repo, &["update-ref", "refs/tags/v-1-copy", id.trim()]);
    signed_tag(
        &fixture,
        "a",
        "v-2",
        &good("revoked"),
        "2026-05-02T09:00:00+0000",
    );
    let other = git(&repo, &["rev-parse", "refs/tags/v-2"]);
    let result = trail(&fixture);
    assert_eq!(entry(&result, "v-1")["object"], id.trim());
    assert_eq!(entry(&result, "v-1-copy")["object"], id.trim());
    // The name inside the signed tag is `v-1`.
    assert_eq!(entry(&result, "v-1")["status"], "approved");
    assert_eq!(entry(&result, "v-1-copy")["status"], "unverifiable");
    assert_eq!(entry(&result, "v-1-copy")["reason"], "tag_name_mismatch");
    assert_eq!(entry(&result, "v-2")["object"], other.trim());
}

#[test]
#[trace("FR-043-AC-18")]
fn tc_367_the_table_replaces_terminal_and_bidi_characters() {
    let fixture = fixture();
    let name = "a\u{202e}b\u{85}c\u{200b}d";
    signed_tag(
        &fixture,
        "a",
        name,
        &good("ok\u{1b}[31mred\u{2067}x"),
        "2026-05-01T09:00:00+0000",
    );
    let output = run_command(
        "approval-trail",
        request(&fixture).to_string().as_bytes(),
        &["--format", "table"],
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let text = String::from_utf8(output.stdout).expect("utf-8");
    let row = text.lines().nth(1).expect("row");
    let mut fields = row.split_whitespace().skip(4);
    assert_eq!(fields.next(), Some("ok?[31mred?x"), "{row:?}");
    assert_eq!(fields.next(), Some("a?b?c?d"), "{row:?}");
    assert!(
        !text.chars().any(|c| c != '\n'
            && (c.is_control() || ('\u{200b}'..='\u{202e}').contains(&c) || c == '\u{2067}')),
        "{text:?}"
    );
}

#[test]
#[trace("FR-043-AC-9", "FR-043-AC-39")]
#[allow(clippy::too_many_lines, reason = "one trail and its expected table")]
fn tc_360_the_table_lists_the_trail_for_people() {
    let fixture = fixture();
    signed_tag(
        &fixture,
        "a",
        "v-1",
        &good("approved"),
        "2026-05-01T09:00:00+0000",
    );
    signed_tag(
        &fixture,
        "a",
        "v-2",
        &good("revoked"),
        "2026-05-02T09:00:00+0000",
    );
    signed_tag(
        &fixture,
        "b",
        "v-3",
        &good("approved"),
        "2026-05-03T09:00:00+0000",
    );
    forged_tag(
        &fixture,
        "v-nul",
        None,
        format!("Approved-Record-Id: {RECORD_ID}\0\n").as_bytes(),
    );
    let output = run_command(
        "approval-trail",
        request(&fixture).to_string().as_bytes(),
        &["--format", "table"],
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let text = String::from_utf8(output.stdout).expect("utf-8");
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 7, "{text}");
    let columns = |line: &str| {
        line.split_whitespace()
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        columns(lines[0]),
        [
            "CLAIMED_AT",
            "STATUS",
            "REASON",
            "APPROVER",
            "MEANING",
            "TAG",
            "TRUSTED_AT",
            "TRUSTED_AT_SOURCE",
            "TRUSTED_AT_MISSING"
        ]
    );
    assert_eq!(
        columns(lines[1]),
        [
            "2026-05-01T09:00:00Z",
            "approved",
            "-",
            ALICE,
            "approved",
            "v-1",
            "-",
            "-",
            "ssh_signature"
        ]
    );
    assert_eq!(
        columns(lines[2]),
        [
            "2026-05-02T09:00:00Z",
            "approved",
            "-",
            ALICE,
            "revoked",
            "v-2",
            "-",
            "-",
            "ssh_signature"
        ]
    );
    assert_eq!(
        columns(lines[3]),
        [
            "2026-05-03T09:00:00Z",
            "untrusted_signer",
            "-",
            "-",
            "-",
            "v-3",
            "-",
            "-",
            "-"
        ]
    );
    assert_eq!(
        columns(lines[4]),
        [
            "-",
            "unreadable",
            "trailer_unreadable",
            "-",
            "-",
            "v-nul",
            "-",
            "-",
            "-"
        ]
    );
    assert_eq!(lines[5], "tag receipts checked no");
    assert_eq!(
        lines[6],
        "considered 4, unreadable 1, truncated no, complete no"
    );
}

#[test]
#[trace("FR-043-AC-10")]
fn tc_361_invalid_requests_and_repositories_are_machine_errors() {
    let fixture = fixture();
    let long = "a".repeat(257);
    let gitsign = |value: Value| json!({"gitsign": value});
    let mutations: Vec<(&str, Value)> = vec![
        ("unknown", json!({"extra": 1})),
        ("tag member", json!({"tag": "v1"})),
        ("protocol", json!({"protocol": "wrong"})),
        ("empty id", json!({"record_id": ""})),
        ("long id", json!({"record_id": long})),
        ("dash digest", json!({"record_digest": "-d"})),
        ("control id", json!({"record_id": "a\nb"})),
        ("relative repo", json!({"repository": "repo"})),
        ("relative signers", json!({"allowed_signers": "signers"})),
        ("gitsign empty", gitsign(json!({}))),
    ];
    for (label, mutation) in mutations {
        let mut body = request(&fixture);
        for (key, value) in mutation.as_object().expect("object") {
            body[key] = value.clone();
        }
        let output = run_command("approval-trail", body.to_string().as_bytes(), &[]);
        assert_eq!(output.status.code(), Some(2), "{label}: {output:?}");
        let error: Value = serde_json::from_slice(&output.stdout).expect("error json");
        assert_eq!(error["protocol"], "engineering-assurance.error/v1");
        assert_eq!(error["capability"], "approval-trail");
        assert_eq!(error["code"], "approval_trail_request_invalid", "{label}");
        assert_ne!(output.stderr, [] as [u8; 0]);
    }
    let code = |output: Output| {
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        let error: Value = serde_json::from_slice(&output.stdout).expect("error json");
        error["code"].as_str().expect("code").to_owned()
    };
    assert_eq!(
        code(run_command("approval-trail", b"{not json", &[])),
        "approval_trail_request_unreadable"
    );
    let mut body = request(&fixture);
    body["allowed_signers"] = json!(fixture.root().join("missing").display().to_string());
    assert_eq!(
        code(run_command(
            "approval-trail",
            body.to_string().as_bytes(),
            &[]
        )),
        "approval_trail_allowed_signers_invalid"
    );
    let mut body = request(&fixture);
    body["repository"] = json!(fixture.root().join("missing").display().to_string());
    assert_eq!(
        code(run_command(
            "approval-trail",
            body.to_string().as_bytes(),
            &[]
        )),
        "approval_trail_repository_unavailable"
    );
}

/// `sha256:` and the lowercase hexadecimal SHA-256 of `bytes`, from `sha256sum`.
fn sha256_of(bytes: &[u8]) -> String {
    let mut child = Command::new("sha256sum")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("sha256sum must start");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(bytes)
        .expect("input");
    let output = child.wait_with_output().expect("output");
    let text = String::from_utf8(output.stdout).expect("utf-8");
    format!("sha256:{}", text.split_whitespace().next().expect("digest"))
}

#[test]
#[trace("FR-043-AC-26", "FR-043-AC-27")]
fn the_trail_trust_is_read_once_and_each_entry_carries_the_trusted_time_members() {
    let fixture = fixture();
    let repo = fixture.repo();
    fs::create_dir_all(repo.join("trust")).expect("trust dir");
    fs::copy(fixture.allowed(), repo.join("trust/allowed_signers")).expect("copy");
    git(&repo, &["add", "trust/allowed_signers"]);
    git(&repo, &["commit", "-q", "-m", "mapping in force"]);
    git(&repo, &["tag", "pin"]);
    let date = "2026-05-01T09:00:00+0000";
    signed_tag(&fixture, "a", "v-ok", &good("approved"), date);
    signed_tag(&fixture, "b", "v-untrusted", &good("approved"), date);
    let mapping = fs::read(fixture.allowed()).expect("mapping");
    let commit = git(&repo, &["rev-parse", "pin^{commit}"]).trim().to_owned();
    let git_version = String::from_utf8(
        Command::new("git")
            .arg("--version")
            .output()
            .expect("git")
            .stdout,
    )
    .expect("utf-8");

    let mut body = request(&fixture);
    body["allowed_signers"] = json!("pin:trust/allowed_signers");
    let result = trail_of(&body);
    let trust = &result["trust"];
    assert_eq!(trust["allowed_signers"], "pin:trust/allowed_signers");
    assert_eq!(trust["allowed_signers_sha256"], sha256_of(&mapping));
    assert_eq!(trust["allowed_signers_commit"], commit);
    assert_eq!(trust["ea_version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(trust["git_version"], git_version.trim_end_matches('\n'));
    let by_path = trail(&fixture);
    assert!(by_path["trust"].get("allowed_signers_commit").is_none());
    assert_eq!(
        by_path["trust"]["allowed_signers_sha256"],
        trust["allowed_signers_sha256"]
    );

    let approved = entry(&result, "v-ok");
    assert_eq!(approved["status"], "approved", "{approved}");
    assert_eq!(approved["trusted_at_missing"], "ssh_signature");
    for member in ["trusted_at", "trusted_at_source", "time_skew"] {
        assert!(approved.get(member).is_none(), "{member}: {approved}");
    }
    let untrusted = entry(&result, "v-untrusted");
    assert_eq!(untrusted["status"], "untrusted_signer", "{untrusted}");
    for member in [
        "trusted_at",
        "trusted_at_source",
        "trusted_at_missing",
        "time_skew",
    ] {
        assert!(untrusted.get(member).is_none(), "{member}: {untrusted}");
    }

    // A source that cannot be read is refused or leaves no trail, never a trail
    // with a partial trust.
    let mut unresolved = request(&fixture);
    unresolved["allowed_signers"] = json!("missing-revision:trust/allowed_signers");
    let output = run_command("approval-trail", unresolved.to_string().as_bytes(), &[]);
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let error: Value = serde_json::from_slice(&output.stdout).expect("machine error");
    assert_eq!(error["code"], "approval_trail_allowed_signers_invalid");
    let plain = fixture.root().join("plain");
    fs::create_dir(&plain).expect("plain directory");
    let mut unavailable = body;
    unavailable["repository"] = json!(plain.display().to_string());
    let output = run_command("approval-trail", unavailable.to_string().as_bytes(), &[]);
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let error: Value = serde_json::from_slice(&output.stdout).expect("machine error");
    assert_eq!(error["code"], "approval_trail_repository_unavailable");
}

#[test]
#[trace("FR-043-AC-24")]
fn tc_368_a_request_without_tag_receipts_is_checked_false_and_incomplete() {
    let fixture = fixture();
    signed_tag(
        &fixture,
        "a",
        "v-mine",
        &good("approved"),
        "2026-05-01T09:00:00+0000",
    );
    let result = trail(&fixture);
    assert_eq!(tags(&result), ["v-mine"]);
    assert_eq!(
        result["tag_receipts"],
        json!({"checked": false, "considered": 0})
    );
    assert_eq!(result["complete"], false);
    assert!(result["entries"][0].get("tag_receipt").is_none());
}

#[test]
#[trace("FR-043-AC-24")]
fn tc_368_a_malformed_tag_receipts_member_is_refused() {
    let fixture = fixture();
    let good_member = tag_receipts_member(&fixture, &["approve-"], &json!([]));
    let mut relative_policy = good_member.clone();
    relative_policy["receipt_policy"] = json!("receipt-policy.json");
    let mut relative_identities = good_member.clone();
    relative_identities["workflow_identities"] = json!("workflow-identities.json");
    let mut unknown = good_member;
    unknown["extra"] = json!(1);
    for (label, member) in [
        ("relative policy", relative_policy),
        ("relative identities", relative_identities),
        ("unknown member", unknown),
        ("not an object", json!("x")),
    ] {
        let mut body = request(&fixture);
        body["tag_receipts"] = member;
        let output = run_command("approval-trail", body.to_string().as_bytes(), &[]);
        assert_eq!(output.status.code(), Some(2), "{label}: {output:?}");
        let error: Value = serde_json::from_slice(&output.stdout).expect("error json");
        assert_eq!(error["code"], "approval_trail_request_invalid", "{label}");
    }
}

#[test]
#[trace("FR-043-AC-28")]
fn tc_368_an_absent_notes_ref_is_checked_and_each_prefix_tag_is_unreceipted() {
    let fixture = fixture();
    let date = "2026-05-01T09:00:00+0000";
    signed_tag(&fixture, "a", "approve-1", &good("approved"), date);
    signed_tag(&fixture, "a", "approve-2", &good("approved"), date);
    let mut body = request(&fixture);
    body["tag_receipts"] = tag_receipts_member(&fixture, &["approve-"], &json!([]));
    let result = trail_of(&body);
    assert_eq!(
        result["tag_receipts"],
        json!({"checked": true, "considered": 0})
    );
    for tag in ["approve-1", "approve-2"] {
        assert_eq!(entry(&result, tag)["tag_receipt"], "none", "{tag}");
    }
    assert_eq!(result["complete"], false);

    let accepted: Vec<Value> = ["approve-1", "approve-2"]
        .iter()
        .map(|tag| {
            json!({
                "ref": format!("refs/tags/{tag}"),
                "tag_object": git(&fixture.repo(), &["rev-parse", &format!("refs/tags/{tag}")]).trim(),
                "accepted_by": "alice@example.test",
                "reason": "predates adoption"
            })
        })
        .collect();
    body["tag_receipts"] = tag_receipts_member(&fixture, &["approve-"], &json!(accepted));
    let result = trail_of(&body);
    assert_eq!(result["complete"], true);
    let listed = entry(&result, "approve-1");
    assert_eq!(listed["tag_receipt"], "none");
    assert_eq!(listed["accepted_by"], "alice@example.test");
    assert_eq!(listed["accepted_reason"], "predates adoption");
}

#[test]
#[trace("FR-036-AC-23")]
fn a_failed_check_is_listed_and_approves_nothing_whether_bad_or_unverifiable() {
    let fixture = fixture();
    signed_tag(
        &fixture,
        "a",
        "v-tampered",
        &good("approved"),
        "2026-05-01T09:00:00+0000",
    );
    let repo = fixture.repo();
    let object = git(&repo, &["cat-file", "tag", "v-tampered"])
        .replace("Approve the change", "Approve the changes");
    let id = run_program(
        "git",
        &repo,
        &["hash-object", "-t", "tag", "-w", "--stdin"],
        Some(object.as_bytes()),
    );
    let id = String::from_utf8(id).expect("utf-8");
    git(&repo, &["update-ref", "refs/tags/v-tampered", id.trim()]);

    let bad = trail(&fixture);
    add_unread_entry(&fixture.allowed());
    let unread = trail(&fixture);
    for (result, status) in [(&bad, "signed_bad"), (&unread, "unverifiable")] {
        assert_eq!(tags(result), ["v-tampered"], "{result}");
        let listed = entry(result, "v-tampered");
        assert_eq!(listed["status"], status, "{listed}");
        assert!(listed.get("approver").is_none(), "{listed}");
    }
    assert_eq!(
        entry(&unread, "v-tampered")["reason"],
        "unsupported_key_type"
    );
}

#[test]
#[trace("FR-097-AC-2")]
fn a_broken_policy_refuses_before_any_verifier() {
    let fixture = fixture();
    signed_tag(&fixture, "a", "v1", &good("reviewed"), "1700000000 +0000");
    let (path, marker) = verifier_marker::verifier_marker(fixture.root());
    let body = request(&fixture).to_string();
    verifier_marker::broken_policies(&fixture.allowed(), || {
        let mut child = Command::new(env!("CARGO_BIN_EXE_engineering-assurance"))
            .args(["approval-trail", "--request", "-"])
            .env("PATH", &path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the Cargo-built CLI must start");
        child
            .stdin
            .take()
            .expect("stdin")
            .write_all(body.as_bytes())
            .expect("request");
        let output = child.wait_with_output().expect("output");
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        let error: Value = serde_json::from_slice(&output.stdout).expect("machine error");
        assert_eq!(error["code"], "approval_trail_allowed_signers_invalid");
        assert!(!marker.exists());
    });
}

/// A signature verdict without the evaluation instant, which is each run's own
/// clock sample.
fn without_instant(mut verdict: Value) -> Value {
    let removed = verdict["grading"]
        .as_object_mut()
        .and_then(|grading| grading.remove("evaluated_at"));
    assert!(removed.is_some(), "graded verdict: {verdict}");
    verdict
}

/// The armored CMS block of the offline Rekor fixture with its log entry taken
/// out: readable, and carrying no entry.
fn cms_block_without_a_log_entry() -> String {
    const FIXTURE: &str = include_str!("fixtures/approval-rekor/tag-object.txt");
    let armored: String = FIXTURE
        .lines()
        .skip_while(|line| *line != "-----BEGIN SIGNED MESSAGE-----")
        .skip(1)
        .take_while(|line| *line != "-----END SIGNED MESSAGE-----")
        .collect();
    let der_bytes = STANDARD.decode(armored).expect("fixture base64");
    let mut content = ContentInfo::from_der(&der_bytes).expect("content info");
    let mut data: SignedData = content.content.decode_as().expect("signed data");
    let mut signer = data.signer_infos.0.as_slice()[0].clone();
    assert!(signer.unsigned_attrs.take().is_some(), "fixture entry");
    data.signer_infos = SignerInfos(SetOfVec::try_from(vec![signer]).expect("one signer"));
    content.content = Any::encode_from(&data).expect("signed data encodes");
    let encoded = STANDARD.encode(content.to_der().expect("content info encodes"));
    let lines: Vec<&str> = encoded
        .as_bytes()
        .chunks(64)
        .map(|line| std::str::from_utf8(line).expect("base64 is ASCII"))
        .collect();
    format!(
        "-----BEGIN SIGNED MESSAGE-----\n{}\n-----END SIGNED MESSAGE-----\n",
        lines.join("\n")
    )
}

#[test]
#[trace("FR-043-AC-27", "FR-097-AC-13")]
fn a_gitsign_entry_carries_the_log_lookup_approval_verify_reports() {
    const IDENTITY: &str = "alice@example.test";
    const ISSUER: &str = "https://issuer.example.test";
    let fixture = fixture();
    let repo = fixture.repo();
    let registry = json!({
        "protocol": "engineering-assurance.gitsign-identity-registry/v1",
        "entries": [{
            "certificate_identity": IDENTITY,
            "certificate_oidc_issuer": ISSUER,
            "principal": ALICE,
        }],
    });
    fs::write(repo.join("registry.json"), registry.to_string()).expect("registry");
    git(&repo, &["add", "registry.json"]);
    git(&repo, &["commit", "-qm", "registry"]);
    let commit = git(&repo, &["rev-parse", "HEAD"]);
    let object = format!(
        "object {}\ntype commit\ntag keyless\ntagger t <t@example.invalid> 1700000000 +0000\n\n{}\n{}",
        commit.trim(),
        good("approved"),
        cms_block_without_a_log_entry()
    );
    let id = run_program(
        "git",
        &repo,
        &["hash-object", "-t", "tag", "-w", "--stdin"],
        Some(object.as_bytes()),
    );
    let id = String::from_utf8(id).expect("utf-8");
    git(&repo, &["update-ref", "refs/tags/keyless", id.trim()]);
    let bin = fixture.root().join("gitsign-bin");
    fs::create_dir(&bin).expect("bin");
    fs::write(bin.join("gitsign"), "#!/bin/sh\nexit 0\n").expect("stand-in");
    fs::set_permissions(bin.join("gitsign"), fs::Permissions::from_mode(0o755)).expect("mode");
    let path = format!("{}:/usr/bin:/bin", bin.display());
    let run = |subcommand: &str, body: &Value| -> Value {
        let mut child = Command::new(env!("CARGO_BIN_EXE_engineering-assurance"))
            .args([subcommand, "--request", "-"])
            .env("PATH", &path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the Cargo-built CLI must start");
        child
            .stdin
            .take()
            .expect("stdin")
            .write_all(body.to_string().as_bytes())
            .expect("request");
        let output = child.wait_with_output().expect("output");
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        serde_json::from_slice(&output.stdout).expect("result")
    };
    let mut body = request(&fixture);
    body["gitsign"] = json!({"certificate_identity": IDENTITY, "certificate_oidc_issuer": ISSUER});
    body["identity_registry"] = json!("main:registry.json");
    let trail = run("approval-trail", &body);
    let listed = entry(&trail, "keyless");
    body["protocol"] = json!("engineering-assurance.approval-verify-request/v1");
    body["tag"] = json!("keyless");
    let verified = run("approval-verify", &body);
    for result in [&verified, listed] {
        assert_eq!(result["status"], "approved", "{result}");
        assert_eq!(result["signature_kind"], "gitsign");
        assert_eq!(result["trusted_at_missing"], "no_log_entry", "{result}");
        // Without a verified entry the tag is graded at the host clock.
        let grading = &result["signature"]["grading"];
        assert_eq!(grading["evaluated_at_source"], "host_clock");
        assert_eq!(grading["tier"], "classical_256");
        assert!(grading["signatures"][0].get("key_type").is_none());
    }
}

#[test]
#[trace("FR-097-AC-16")]
fn a_graded_approval_is_listed_and_approves_nothing() {
    let fixture = fixture();
    signed_tag(
        &fixture,
        "a",
        "v1",
        &good("approved"),
        "2026-05-01T09:00:00-0800",
    );
    let complete_before = trail(&fixture)["complete"].clone();
    verifier_marker::strict_kind_policy(&fixture.allowed(), "change_approval");
    let result = trail(&fixture);
    let listed = entry(&result, "v1");
    assert_eq!(listed["status"], "below_policy", "{listed}");
    assert!(listed.get("approver").is_none(), "{listed}");
    assert_eq!(result["complete"], complete_before);
}

#[test]
#[trace("FR-097-AC-16", "FR-098-AC-3")]
fn a_tag_with_a_bad_second_signature_is_listed_and_approves_nothing() {
    let fixture = fixture();
    let message = format!("{}\nSecond-Signature: AA AA", good("approved"));
    signed_tag(&fixture, "a", "v1", &message, "2026-05-01T09:00:00-0800");
    let result = trail(&fixture);
    let listed = entry(&result, "v1");
    assert_eq!(listed["status"], "second_signature_bad", "{listed}");
    assert!(listed.get("approver").is_none(), "{listed}");
}

#[test]
#[trace("FR-037-AC-27")]
fn an_unusable_temporary_folder_is_not_reported_as_a_bad_signer_list() {
    let fixture = fixture();
    trail_of(&request(&fixture));
    for folder in temporary_folder::unusable(fixture.root()) {
        let mut command = Command::new(env!("CARGO_BIN_EXE_engineering-assurance"));
        command.args(["approval-trail", "--request", "-"]);
        let output = temporary_folder::run(
            &mut command,
            request(&fixture).to_string().as_bytes(),
            &folder,
        );
        temporary_folder::assert_machine_error(
            &output,
            "approval_trail_temporary_folder_unwritable",
        );
    }
}

/// Contents a power loss or a bad copy can leave in a ref file.
const DAMAGED_REFS: [&str; 3] = ["", "garbage\n", "ref: refs/tags/none\n"];

#[test]
#[trace("FR-043-AC-36", "FR-043-CON-3")]
fn a_tag_whose_ref_is_damaged_is_named_and_the_trail_is_not_complete() {
    let fixture = fixture();
    let date = |day: u8| format!("2026-05-0{day}T09:00:00+0000");
    signed_tag(&fixture, "a", "a-approve", &good("approved"), &date(1));
    signed_tag(&fixture, "a", "b-revoke", &good("revoked"), &date(2));
    let mut body = request(&fixture);
    body["tag_receipts"] = tag_receipts_member(&fixture, &["no-such-prefix-"], &json!([]));
    let intact = trail_of(&body);
    assert_eq!(tags(&intact), ["a-approve", "b-revoke"]);
    assert_eq!(intact["complete"], true, "{intact}");

    let revoking = fixture.repo().join(".git/refs/tags/b-revoke");
    for damage in DAMAGED_REFS {
        fs::write(&revoking, damage).expect("damaged ref");
        let result = trail_of(&body);
        assert_eq!(tags(&result), ["a-approve"], "{damage:?}");
        assert_eq!(
            result["unreadable"],
            json!([{"tag": "b-revoke", "reason": "tag_ref_broken"}]),
            "{damage:?}"
        );
        assert_eq!(result["considered"], 2, "{damage:?}");
        assert_eq!(result["complete"], false, "{damage:?}");

        let output = run_command(
            "approval-trail",
            body.to_string().as_bytes(),
            &["--format", "table"],
        );
        let table = String::from_utf8(output.stdout).expect("utf-8");
        assert!(
            table
                .lines()
                .any(|line| line.contains("b-revoke") && line.contains("tag_ref_broken")),
            "{table}"
        );
        assert!(
            table.contains("considered 2, unreadable 1, truncated no, complete no"),
            "{table}"
        );
    }
}

#[test]
#[trace("FR-043-AC-37")]
fn a_damaged_receipt_notes_ref_is_refused_and_an_absent_one_is_not() {
    let fixture = fixture();
    signed_tag(
        &fixture,
        "a",
        "a-approve",
        &good("approved"),
        "2026-05-01T09:00:00+0000",
    );
    let mut body = request(&fixture);
    body["tag_receipts"] = tag_receipts_member(&fixture, &["no-such-prefix-"], &json!([]));
    assert_eq!(trail_of(&body)["complete"], true);
    let notes = fixture.repo().join(".git/refs/notes");
    fs::create_dir_all(&notes).expect("notes folder");
    for damage in DAMAGED_REFS {
        fs::write(notes.join("assurance-tag-receipts"), damage).expect("damaged ref");
        let output = run_command("approval-trail", body.to_string().as_bytes(), &[]);
        assert_eq!(output.status.code(), Some(2), "{damage:?}: {output:?}");
        let error: Value = serde_json::from_slice(&output.stdout).expect("machine error");
        assert_eq!(error["code"], "approval_trail_repository_unavailable");
        assert!(
            error
                .to_string()
                .contains("refs/notes/assurance-tag-receipts"),
            "{error}"
        );
    }
}

#[test]
#[trace("FR-043-AC-38", "FR-043-AC-39")]
fn a_typing_error_in_the_receipt_policy_does_not_switch_receipt_checking_off() {
    const PROTOCOL: &str = "engineering-assurance.receipt-policy/v1";
    let fixture = fixture();
    let date = "2026-05-01T09:00:00+0000";
    signed_tag(&fixture, "a", "approve-1", &good("approved"), date);
    let mut body = request(&fixture);
    body["tag_receipts"] = tag_receipts_member(&fixture, &["approve-"], &json!([]));
    let policy_path = fixture.root().join("receipt-policy.json");
    let table = || {
        let output = run_command(
            "approval-trail",
            body.to_string().as_bytes(),
            &["--format", "table"],
        );
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        String::from_utf8(output.stdout).expect("utf-8")
    };
    let refused = |label: &str| {
        let output = run_command("approval-trail", body.to_string().as_bytes(), &[]);
        assert_eq!(output.status.code(), Some(2), "{label}: {output:?}");
        let error: Value = serde_json::from_slice(&output.stdout).expect("machine error");
        assert_eq!(error["code"], "approval_trail_request_invalid", "{label}");
        error["message"].as_str().expect("message").to_owned()
    };

    let spelled_right = trail_of(&body);
    assert_eq!(spelled_right["tag_receipts"]["checked"], true);
    assert_eq!(spelled_right["complete"], false);
    assert!(table().contains("\ntag receipts checked yes\n"));

    let member = json!({"prefixes": ["approve-"]});
    for (policy, named) in [
        (
            json!({"protocol": PROTOCOL, "tag_reciepts": member}),
            "tag_reciepts",
        ),
        (json!({"tag-receipts": member}), "tag-receipts"),
        (json!({"protocol": "something-else/v9"}), PROTOCOL),
        (json!({"tag_receipts": member}), "protocol"),
    ] {
        fs::write(&policy_path, policy.to_string()).expect("policy");
        let message = refused(&policy.to_string());
        assert!(message.contains(named), "{policy}: {message}");
    }

    fs::write(&policy_path, json!({"protocol": PROTOCOL}).to_string()).expect("policy");
    let left_out = trail_of(&body);
    assert_eq!(left_out["tag_receipts"]["checked"], false);
    assert_eq!(left_out["complete"], true);
    assert!(table().contains("\ntag receipts checked no\n"));

    tag_receipts_member(&fixture, &["approve-"], &json!([]));
    assert_eq!(trail_of(&body)["tag_receipts"]["checked"], true);
    let identities_path = fixture.root().join("workflow-identities.json");
    let identities = fs::read_to_string(&identities_path).expect("identities");
    fs::write(
        &identities_path,
        identities.replace("source_ref_prefix", "source_ref_prefx"),
    )
    .expect("identities");
    refused("misspelled identity member");
}
