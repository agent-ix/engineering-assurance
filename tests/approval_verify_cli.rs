// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Process-boundary tests for `approval-verify` (FR-041) on real repositories
//! whose annotated tags are signed with fictional ed25519 keys generated inside
//! each test.

#[path = "support/temporary_folder.rs"]
mod temporary_folder;

use std::{
    fs,
    io::Write,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

use engineering_assurance::approval_gate::{
    AccountRef, AccountType, GateStatus, MissingReason, POLICY_PROTOCOL, RolePolicy, evaluate,
};
use ix_trace_rs::trace;
use serde_json::{Value, json};

#[path = "support/verifier_marker.rs"]
mod verifier_marker;
use std::collections::BTreeMap;

#[path = "support/producer_identity.rs"]
mod producer_identity;
#[path = "support/unread_signer.rs"]
mod unread_signer;

use unread_signer::add_unread_entry;

const RECORD_ID: &str = "change-record-17";
const DIGEST: &str = "sha256:0123456789abcdef";
const REQUEST_PROTOCOL: &str = "engineering-assurance.approval-verify-request/v1";
const RESULT_PROTOCOL: &str = "engineering-assurance.approval-verify-result/v1";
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

    fn public(&self, key: &str) -> PathBuf {
        self.root().join(format!("{key}.pub"))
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

fn git(repo: &Path, key: Option<&str>, arguments: &[&str]) -> String {
    let mut all: Vec<String> = ["-c", "user.name=t", "-c", "user.email=t@example.invalid"]
        .map(str::to_owned)
        .to_vec();
    if let Some(key) = key {
        all.extend([
            "-c".to_owned(),
            "gpg.format=ssh".to_owned(),
            "-c".to_owned(),
            format!("user.signingkey={key}"),
        ]);
    }
    all.extend(arguments.iter().map(|a| (*a).to_owned()));
    let refs: Vec<&str> = all.iter().map(String::as_str).collect();
    String::from_utf8(run_program("git", repo, &refs, None)).expect("utf-8")
}

/// A repository with one commit, keys `a`, `b` and `m`, and an allowed-signers
/// file mapping `a` to alice and `m` to mallory (key `b` is unlisted).
fn fixture() -> Fixture {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    for key in ["a", "b", "m"] {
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
    let public = |key: &str| fs::read_to_string(root.join(format!("{key}.pub"))).expect("key");
    fs::write(
        root.join("allowed_signers"),
        format!(
            "{ALICE} {}mallory@example.test {}",
            public("a"),
            public("m")
        ),
    )
    .expect("allowed signers");
    let repo = root.join("repo");
    fs::create_dir(&repo).expect("repo dir");
    git(&repo, None, &["init", "-q", "-b", "main"]);
    git(
        &repo,
        None,
        &["commit", "-q", "--allow-empty", "-m", "base"],
    );
    Fixture { dir }
}

/// The message of an approval: a subject, then the given trailer lines.
fn approval(trailers: &[&str]) -> String {
    format!("Approve the change\n\n{}", trailers.join("\n"))
}

fn full_trailers() -> Vec<String> {
    vec![
        format!("Approved-Record-Id: {RECORD_ID}"),
        format!("Approved-Record-Digest: {DIGEST}"),
        "Signed-off-meaning: reviewed".to_owned(),
    ]
}

fn good_message() -> String {
    let lines = full_trailers();
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    approval(&refs)
}

fn signed_tag(fixture: &Fixture, key: &str, name: &str, message: &str) {
    let public = fixture.public(key);
    git(
        &fixture.repo(),
        Some(public.to_str().expect("utf-8")),
        &["tag", "-s", "-m", message, name],
    );
}

fn request(fixture: &Fixture, tag: &str) -> Value {
    json!({
        "protocol": REQUEST_PROTOCOL,
        "repository": fixture.repo().display().to_string(),
        "tag": tag,
        "record_id": RECORD_ID,
        "record_digest": DIGEST,
        "allowed_signers": fixture.allowed().display().to_string(),
    })
}

fn run_command(subcommand: &str, body: &[u8], path: Option<&Path>) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_engineering-assurance"));
    command
        .args([subcommand, "--request", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(path) = path {
        command.env("PATH", path);
    }
    let mut child = command.spawn().expect("the Cargo-built CLI must start");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(body)
        .expect("request");
    child.wait_with_output().expect("output")
}

/// The result of a request: exit 0, one JSON line, the result protocol.
fn result_on(request: &Value, path: Option<&Path>) -> Value {
    let output = run_command("approval-verify", request.to_string().as_bytes(), path);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let text = std::str::from_utf8(&output.stdout).expect("utf-8");
    assert!(
        text.ends_with('\n') && text.matches('\n').count() == 1,
        "{text:?}"
    );
    let value: Value = serde_json::from_str(text).expect("json line");
    assert_eq!(value["protocol"], RESULT_PROTOCOL);
    producer_identity::assert_producer(&value);
    for member in [
        "ea_version",
        "ea_source_revision",
        "generated_at",
        "generated_at_source",
    ] {
        assert!(
            value["signature"].get(member).is_none(),
            "{member}: {value}"
        );
    }
    value
}

fn result(request: &Value) -> Value {
    result_on(request, None)
}

fn status(fixture: &Fixture, tag: &str) -> Value {
    result(&request(fixture, tag))
}

/// Rewrites a tag object's bytes with `edit` and points the tag name at it.
fn rewrite_tag(fixture: &Fixture, name: &str, edit: impl Fn(&str) -> String) {
    let repo = fixture.repo();
    let object = git(&repo, None, &["cat-file", "tag", name]);
    let id = run_program(
        "git",
        &repo,
        &["hash-object", "-t", "tag", "-w", "--stdin"],
        Some(edit(&object).as_bytes()),
    );
    let id = String::from_utf8(id).expect("utf-8");
    git(
        &repo,
        None,
        &["update-ref", &format!("refs/tags/{name}"), id.trim()],
    );
}

#[test]
#[trace("FR-041-AC-1", "FR-041-CON-1", "FR-041-AC-11")]
fn tc_316_a_bound_signed_tag_with_a_meaning_is_approved() {
    let fixture = fixture();
    let message = approval(&[
        &format!("Approved-Record-Id: {RECORD_ID}"),
        &format!("Approved-Record-Digest: {DIGEST}"),
        "Signed-off-meaning: reviewed",
        "Signed-off-meaning: approved for release",
    ]);
    signed_tag(&fixture, "a", "v-approved", &message);
    for name in ["v-approved", "refs/tags/v-approved"] {
        let approved = status(&fixture, name);
        assert_eq!(approved["status"], "approved", "{approved}");
        assert_eq!(approved["approver"], ALICE);
        assert_eq!(
            approved["meaning"],
            json!(["reviewed", "approved for release"])
        );
        assert_eq!(approved["signature_kind"], "ssh");
        assert_eq!(approved["tag"], "v-approved");
        assert_eq!(approved["record_id"], RECORD_ID);
        assert_eq!(approved["record_digest"], DIGEST);
        assert_eq!(
            approved["binding"],
            json!({"record_id": "match", "record_digest": "match"})
        );
        assert_eq!(approved["signature"]["status"], "signed_valid");
        assert!(approved["signature"].get("protocol").is_none());
        assert!(approved.get("reason").is_none());
    }
}

#[test]
#[trace("FR-041-AC-42", "FR-036-AC-26")]
fn a_signed_tag_of_a_sha256_repository_is_approved() {
    let fixture = fixture();
    let repo = fixture.repo();
    fs::remove_dir_all(&repo).expect("remove the SHA-1 repository");
    fs::create_dir(&repo).expect("repository");
    git(
        &repo,
        None,
        &["init", "-q", "-b", "main", "--object-format=sha256"],
    );
    git(
        &repo,
        None,
        &["commit", "-q", "--allow-empty", "-m", "base"],
    );
    signed_tag(&fixture, "a", "v1", &good_message());
    let approved = status(&fixture, "v1");
    assert_eq!(approved["status"], "approved", "{approved}");
    let object = approved["tag_object_id"].as_str().expect("object id");
    assert_eq!(object.len(), 64);
}

/// Points `refs/tags/<name>` at the tag object that `refs/tags/<of>` names.
fn name_again(fixture: &Fixture, of: &str, name: &str) -> String {
    let repo = fixture.repo();
    let object = git(&repo, None, &["rev-parse", &format!("refs/tags/{of}")]);
    let object = object.trim().to_owned();
    let reference = format!("refs/tags/{name}");
    git(&repo, None, &["update-ref", &reference, &object]);
    object
}

#[test]
#[trace("FR-041-AC-42")]
fn the_name_inside_the_signed_tag_must_be_the_requested_tag_name() {
    let fixture = fixture();
    signed_tag(&fixture, "a", "v1", &good_message());
    let object = name_again(&fixture, "v1", "v2");
    for name in ["v1", "refs/tags/v1"] {
        assert_eq!(status(&fixture, name)["status"], "approved", "{name}");
    }
    for name in ["v2", "refs/tags/v2"] {
        let result = status(&fixture, name);
        assert_eq!(result["status"], "unverifiable", "{name}: {result}");
        assert_eq!(result["reason"], "tag_name_mismatch", "{name}: {result}");
        assert_eq!(result["tag"], "v2");
        assert_eq!(result["tag_object_id"], object);
        assert_eq!(result["signature"]["status"], "unverifiable");
        assert_eq!(result["signature"]["reason"], "tag_name_mismatch");
        for member in ["approver", "meaning", "signed_at"] {
            assert!(result.get(member).is_none(), "{member}: {result}");
        }
    }
}

#[test]
#[trace("FR-041-AC-42", "FR-036-AC-26")]
fn a_signed_tag_object_must_have_the_standard_header() {
    let fixture = fixture();
    let message = format!("{}\n", good_message());
    for (name, headers, expected) in [
        ("one", "tag one\n", "approved"),
        ("none", "", "unverifiable"),
        ("twice", "tag twice\ntag twice\n", "unverifiable"),
        ("first", "tag first\ntag other\n", "unverifiable"),
        ("last", "tag other\ntag last\n", "unverifiable"),
        ("more", "tag more\nencoding UTF-8\n", "unverifiable"),
    ] {
        signed_tag_with_headers(&fixture, "a", name, headers, message.as_bytes());
        let result = status(&fixture, name);
        assert_eq!(result["status"], expected, "{name}: {result}");
        if expected == "unverifiable" {
            assert_eq!(result["reason"], "tag_name_mismatch", "{name}: {result}");
        }
    }
}

#[cfg(target_os = "linux")]
#[test]
#[trace("FR-041-AC-38")]
#[allow(clippy::too_many_lines, reason = "one executor run and its evidence")]
fn producer_executor_completes_a_real_approval_verification() {
    use std::{collections::BTreeSet, os::unix::process::CommandExt};

    use engineering_assurance::producer_execution::{
        ArgumentBinding, CancellationBinding, CancellationToken, ContainmentBinding,
        ContractBinding, ExecutionBudget, ExecutionProcedure, ExitCodeBinding, MalformedResponse,
        OutputArtifact, PRODUCER_EXECUTION_REQUEST_PROTOCOL, ProcessEvidence, ProducerDescriptor,
        ProducerExecutionRequest, ProducerExecutionState, ProducerExecutor,
        ProducerResponseAdapter, ResponseBinding, StdinBinding,
    };

    struct ApprovalResponse(ResponseBinding);

    impl ProducerResponseAdapter for ApprovalResponse {
        type Observation = Value;

        fn binding(&self) -> &ResponseBinding {
            &self.0
        }

        fn decode(
            &self,
            process: &ProcessEvidence,
            _: &[OutputArtifact],
        ) -> Result<Value, MalformedResponse> {
            let result: Value =
                serde_json::from_slice(&process.stdout.bytes).map_err(|_| MalformedResponse)?;
            if result["protocol"] != RESULT_PROTOCOL {
                return Err(MalformedResponse);
            }
            Ok(result)
        }
    }

    let fixture = fixture();
    let tag = "v-contained";
    signed_tag(&fixture, "a", tag, &good_message());
    let approval_request = request(&fixture, tag);
    let output = Command::new(env!("CARGO_BIN_EXE_engineering-assurance"))
        .args([
            "approval-verify",
            "--request",
            &approval_request.to_string(),
        ])
        .process_group(0)
        .output()
        .expect("standalone group-leading approval verifier starts");
    assert!(output.status.success(), "{output:?}");
    let direct: Value = serde_json::from_slice(&output.stdout).expect("direct approval verdict");
    assert_eq!(direct["status"], "approved");

    let contract = |kind: &str| ContractBinding {
        kind: kind.to_owned(),
        version: "1".to_owned(),
    };
    let response = ResponseBinding {
        protocol: contract(RESULT_PROTOCOL),
        adapter: contract("fixture.approval-response"),
        exit_codes: ExitCodeBinding::Exact(BTreeSet::from([0])),
    };
    let request = ProducerExecutionRequest {
        protocol: PRODUCER_EXECUTION_REQUEST_PROTOCOL.to_owned(),
        producer: ProducerDescriptor {
            name: "engineering-assurance".to_owned(),
            version: env!("CARGO_PKG_VERSION").to_owned(),
            executable: fs::canonicalize(env!("CARGO_BIN_EXE_engineering-assurance"))
                .expect("canonical EA executable")
                .display()
                .to_string(),
        },
        caller: contract(REQUEST_PROTOCOL),
        procedure: ExecutionProcedure::Direct,
        capability_root: fixture.root().display().to_string(),
        arguments: [
            "approval-verify".to_owned(),
            "--inherit-process-group".to_owned(),
            "--request".to_owned(),
            approval_request.to_string(),
        ]
        .map(|value| ArgumentBinding::Literal { value })
        .to_vec(),
        environment: BTreeMap::from([(
            "PATH".to_owned(),
            std::env::var("PATH").expect("fixture Git and ssh-keygen are on PATH"),
        )]),
        inputs: Vec::new(),
        stdin: StdinBinding::Null,
        outputs: Vec::new(),
        output_trees: Vec::new(),
        containment: ContainmentBinding::ProcessGroupV1 {
            contract: contract("fixture.cooperative-confinement"),
        },
        cancellation: CancellationBinding::Disabled,
        budget: ExecutionBudget {
            timeout_millis: 10_000,
            max_stdout_bytes: 64 * 1024,
            max_stderr_bytes: 64 * 1024,
            max_input_bytes: 0,
            max_output_artifacts: 0,
            max_output_bytes: 0,
            max_descendants: 64,
            max_concurrency: 1,
        },
        response: response.clone(),
    };
    let execution = ProducerExecutor::new(1)
        .expect("one execution slot")
        .execute(
            &request,
            &CancellationToken::new(request.cancellation.clone()),
            &ApprovalResponse(response),
        )
        .expect("well-formed producer request");
    let ProducerExecutionState::Completed { observation } = execution.state else {
        panic!("approval verifier did not complete: {:?}", execution.state);
    };
    for field in [
        "status",
        "approver",
        "record_id",
        "record_digest",
        "tag_object_id",
    ] {
        assert_eq!(observation[field], direct[field], "{field}");
    }
    assert_eq!(
        observation["signature"]["status"],
        direct["signature"]["status"]
    );
}

#[cfg(target_os = "linux")]
#[test]
#[trace("FR-041-AC-38")]
fn inherited_group_option_refuses_an_ineligible_process_and_an_unknown_value() {
    let fixture = fixture();
    let tag = "v-ineligible";
    signed_tag(&fixture, "a", tag, &good_message());
    let body = request(&fixture, tag).to_string();
    let bin = fixture.root().join("guarded-tools");
    fs::create_dir(&bin).expect("stand-in directory");
    let mut markers = Vec::new();
    for tool in ["git", "ssh-keygen", "gitsign"] {
        let executable = bin.join(tool);
        fs::copy(
            env!("CARGO_BIN_EXE_producer-execution-fixture"),
            &executable,
        )
        .expect("install recording verifier");
        let marker = executable.with_extension("started");
        assert!(
            Command::new(&executable)
                .status()
                .expect("recording verifier starts")
                .success()
        );
        fs::remove_file(&marker).expect("recording verifier created its startup marker");
        markers.push(marker);
    }
    let run = |flag| {
        Command::new(env!("CARGO_BIN_EXE_engineering-assurance"))
            .args(["approval-verify", flag, "--request", &body])
            .env("PATH", &bin)
            .output()
            .expect("approval verifier starts")
    };
    let ineligible = run("--inherit-process-group");
    assert_eq!(ineligible.status.code(), Some(2));
    let error: Value = serde_json::from_slice(&ineligible.stdout).expect("machine error");
    assert_eq!(error["code"], "approval_verify_process_group_unavailable");

    let unknown = run("--inherit-process-group=unknown");
    assert_eq!(unknown.status.code(), Some(2));
    assert_eq!(unknown.stdout, b"");
    assert!(String::from_utf8_lossy(&unknown.stderr).contains("--inherit-process-group"));
    assert!(
        markers.iter().all(|marker| !marker.exists()),
        "refused requests must not start a verifier"
    );
}

#[test]
#[trace("FR-065-AC-8")]
fn a_valid_person_signed_approval_tag_does_not_replace_platform_reviews() {
    let fixture = fixture();
    signed_tag(&fixture, "a", "v-approval", &good_message());
    let tag = status(&fixture, "v-approval");
    assert_eq!(tag["status"], "approved", "{tag}");
    assert_eq!(tag["approver"], ALICE);
    assert_eq!(tag["signature"]["status"], "signed_valid");

    let account = AccountRef {
        source: "github".into(),
        id: "101".into(),
    };
    let policy = RolePolicy {
        protocol: POLICY_PROTOCOL.into(),
        required_roles: vec!["developer".into()],
        individuals: BTreeMap::from([("alice".into(), vec![account.clone()])]),
        roles: BTreeMap::from([("developer".into(), vec!["alice".into()])]),
        agents: Vec::new(),
    };
    let account_types = BTreeMap::from([(account, AccountType::Human)]);
    let no_platform_reviews = Vec::new();
    let gate = evaluate(&policy, &no_platform_reviews, &account_types);
    assert_eq!(gate.status, GateStatus::Unsatisfied);
    assert_eq!(gate.missing.len(), 1);
    assert_eq!(gate.missing[0].role, "developer");
    assert_eq!(gate.missing[0].reason, MissingReason::NoApproval);
}

#[test]
#[trace("FR-041-AC-11")]
fn tc_317_unrelated_trailers_keep_the_unchanged_signature_verdict() {
    let fixture = fixture();
    signed_tag(
        &fixture,
        "a",
        "v-other",
        &approval(&[
            "Approved-Record-Id: some-other-record",
            "Approved-Record-Digest: sha256:ffff",
            "Signed-off-meaning: reviewed",
        ]),
    );
    let approval = status(&fixture, "v-other");
    assert_eq!(approval["status"], "wrong_record");
    let body = json!({
        "protocol": "engineering-assurance.signature-verify-request/v1",
        "repository": fixture.repo().display().to_string(),
        "revision": "v-other",
        "kind": "tag",
        "allowed_signers": fixture.allowed().display().to_string(),
        "approval_kind": "change_approval",
    });
    let output = run_command("signature-verify", body.to_string().as_bytes(), None);
    let mut plain: Value = serde_json::from_slice(&output.stdout).expect("json");
    let plain = plain.as_object_mut().expect("object");
    for member in [
        "protocol",
        "ea_version",
        "ea_source_revision",
        "generated_at",
        "generated_at_source",
    ] {
        plain.remove(member);
    }
    assert_eq!(
        without_instant(approval["signature"].clone()),
        without_instant(Value::Object(plain.clone()))
    );
}

#[test]
#[trace("FR-041-AC-2")]
fn tc_318_a_digest_differing_by_one_character_is_the_wrong_record() {
    let fixture = fixture();
    signed_tag(
        &fixture,
        "a",
        "v-digest",
        &good_message().replace(DIGEST, "sha256:0123456789abcdee"),
    );
    let wrong = status(&fixture, "v-digest");
    assert_eq!(wrong["status"], "wrong_record");
    assert_eq!(
        wrong["binding"],
        json!({"record_id": "match", "record_digest": "mismatch"})
    );
    assert!(wrong.get("approver").is_none());
    assert!(wrong.get("meaning").is_none());
    assert!(wrong.get("signature_kind").is_none());
    // A tag edited after signing is not the signed tag.
    signed_tag(&fixture, "a", "v-tampered", &good_message());
    rewrite_tag(&fixture, "v-tampered", |o| o.replace(DIGEST, "sha256:0"));
    let tampered = status(&fixture, "v-tampered");
    assert_eq!(tampered["status"], "signed_bad", "{tampered}");
    assert_eq!(tampered["binding"]["record_digest"], "mismatch");
    assert!(tampered.get("approver").is_none(), "{tampered}");
    assert!(tampered.get("meaning").is_none(), "{tampered}");
    assert!(tampered.get("signature_kind").is_none(), "{tampered}");
}

#[test]
#[trace("FR-041-AC-3")]
fn tc_319_id_mismatch_missing_and_repeated_trailers_are_the_wrong_record() {
    let fixture = fixture();
    let id_line = format!("Approved-Record-Id: {RECORD_ID}");
    let digest_line = format!("Approved-Record-Digest: {DIGEST}");
    let digest_lower = digest_line.to_lowercase();
    let folded = format!("{digest_line}\n continued");
    let cases: [(&str, Vec<&str>, &str, &str); 10] = [
        (
            "v-id",
            vec!["Approved-Record-Id: other", &digest_line],
            "mismatch",
            "match",
        ),
        ("v-no-id", vec![&digest_line], "missing", "match"),
        ("v-no-digest", vec![&id_line], "match", "missing"),
        (
            "v-id-twice",
            vec![&id_line, &id_line, &digest_line],
            "repeated",
            "match",
        ),
        (
            "v-id-twice-one-wrong",
            vec![&id_line, "Approved-Record-Id: other", &digest_line],
            "repeated",
            "match",
        ),
        (
            "v-id-case",
            vec![&id_line, "approved-record-ID: other", &digest_line],
            "repeated",
            "match",
        ),
        (
            "v-digest-case",
            vec![&id_line, &digest_line, "APPROVED-RECORD-DIGEST: x"],
            "match",
            "repeated",
        ),
        (
            "v-digest-case-same",
            vec![&id_line, &digest_line, &digest_lower],
            "match",
            "repeated",
        ),
        ("v-folded", vec![&id_line, &folded], "match", "mismatch"),
        (
            "v-key-case-value-exact",
            vec!["approved-record-id: Change-Record-17", &digest_line],
            "mismatch",
            "match",
        ),
    ];
    for (name, lines, id, digest) in cases {
        let mut all = lines.clone();
        all.push("Signed-off-meaning: reviewed");
        all.push("Signing-Gesture: agent_confirm");
        signed_tag(&fixture, "a", name, &approval(&all));
        let wrong = status(&fixture, name);
        assert_eq!(wrong["status"], "wrong_record", "{name}: {wrong}");
        assert!(wrong.get("gesture").is_none(), "{name}: {wrong}");
        assert_eq!(
            wrong["binding"],
            json!({"record_id": id, "record_digest": digest}),
            "{name}"
        );
        assert!(wrong.get("approver").is_none());
    }
}

#[test]
#[trace("FR-041-AC-4")]
fn tc_320_a_good_signature_by_an_unlisted_key_is_an_untrusted_signer() {
    let fixture = fixture();
    signed_tag(
        &fixture,
        "b",
        "v-untrusted",
        &format!("{}\nSigning-Gesture: agent_confirm", good_message()),
    );
    let untrusted = status(&fixture, "v-untrusted");
    assert_eq!(untrusted["status"], "untrusted_signer", "{untrusted}");
    assert!(untrusted.get("gesture").is_none(), "{untrusted}");
    assert!(untrusted.get("approver").is_none());
    assert_eq!(untrusted["signature"]["status"], "signed_untrusted");
    assert_eq!(untrusted["signature"]["signer"]["mapping"], "unmapped");
    assert_eq!(
        untrusted["binding"],
        json!({"record_id": "match", "record_digest": "match"})
    );
}

#[test]
#[trace("FR-041-AC-5")]
fn tc_321_a_missing_or_blank_meaning_is_not_approved() {
    let fixture = fixture();
    let id_line = format!("Approved-Record-Id: {RECORD_ID}");
    let digest_line = format!("Approved-Record-Digest: {DIGEST}");
    let gesture_line = "Signing-Gesture: agent_confirm";
    signed_tag(
        &fixture,
        "a",
        "v-no-meaning",
        &approval(&[&id_line, &digest_line, gesture_line]),
    );
    let missing = status(&fixture, "v-no-meaning");
    assert_eq!(missing["status"], "meaning_missing", "{missing}");
    assert!(missing.get("meaning").is_none());
    assert!(missing.get("approver").is_none());
    assert!(missing.get("gesture").is_none(), "{missing}");
    assert!(missing.get("signature_kind").is_none());
    let blanks: [(&str, &[&str]); 4] = [
        ("v-empty", &["Signed-off-meaning:"]),
        ("v-spaces", &["Signed-off-meaning:    "]),
        ("v-unicode", &["Signed-off-meaning: \u{a0}\u{2003}"]),
        (
            "v-repeated-empty",
            &["Signed-off-meaning:", "Signed-off-meaning:  "],
        ),
    ];
    for (tag, meaning) in blanks {
        let mut trailers = vec![id_line.as_str(), digest_line.as_str()];
        trailers.extend_from_slice(meaning);
        trailers.push(gesture_line);
        signed_tag(&fixture, "a", tag, &approval(&trailers));
        let blank = status(&fixture, tag);
        assert_eq!(blank["status"], "meaning_missing", "{tag}: {blank}");
        assert!(blank.get("meaning").is_none(), "{tag}: {blank}");
        assert!(blank.get("approver").is_none(), "{tag}: {blank}");
        assert!(blank.get("gesture").is_none(), "{tag}: {blank}");
        assert!(blank.get("signature_kind").is_none(), "{tag}: {blank}");
    }
    signed_tag(
        &fixture,
        "a",
        "v-blank-and-real",
        &approval(&[
            &id_line,
            &digest_line,
            "Signed-off-meaning: reviewed",
            "Signed-off-meaning:",
            gesture_line,
        ]),
    );
    let mixed = status(&fixture, "v-blank-and-real");
    assert_eq!(mixed["status"], "meaning_missing", "{mixed}");
    assert!(mixed.get("meaning").is_none(), "{mixed}");
    assert!(mixed.get("approver").is_none(), "{mixed}");
    assert!(mixed.get("gesture").is_none(), "{mixed}");
    assert!(mixed.get("signature_kind").is_none(), "{mixed}");
}

#[test]
#[trace("FR-041-AC-6")]
fn tc_322_bad_unsigned_lightweight_and_unresolved_tags_are_never_approved() {
    let fixture = fixture();
    let repo = fixture.repo();
    signed_tag(
        &fixture,
        "a",
        "v-bad",
        &format!("{}\nSigning-Gesture: agent_confirm", good_message()),
    );
    rewrite_tag(&fixture, "v-bad", |o| o.replace("reviewed", "reviewes"));
    let bad = status(&fixture, "v-bad");
    assert_eq!(bad["status"], "signed_bad", "{bad}");
    assert!(bad.get("gesture").is_none(), "{bad}");
    assert_eq!(
        bad["binding"],
        json!({"record_id": "match", "record_digest": "match"})
    );
    assert!(bad.get("approver").is_none(), "{bad}");
    assert!(bad.get("meaning").is_none(), "{bad}");
    assert!(bad.get("signature_kind").is_none(), "{bad}");

    let plain_message = format!("{}\nSigning-Gesture: agent_confirm", good_message());
    git(&repo, None, &["tag", "-a", "-m", &plain_message, "v-plain"]);
    let plain = status(&fixture, "v-plain");
    assert_eq!(plain["status"], "unsigned");
    assert!(plain.get("gesture").is_none(), "{plain}");

    git(&repo, None, &["tag", "v-light"]);
    let light = status(&fixture, "v-light");
    assert_eq!(light["status"], "unsigned");
    assert!(light.get("gesture").is_none(), "{light}");
    assert_eq!(light["signature"]["reason"], "lightweight_tag");
    assert!(light.get("binding").is_none());

    for name in ["v-nothing", "main", "HEAD"] {
        let unresolved = status(&fixture, name);
        assert_eq!(unresolved["status"], "unverifiable", "{name}: {unresolved}");
        assert_eq!(unresolved["reason"], "revision_unresolved");
        assert_eq!(unresolved["signature"]["reason"], "revision_unresolved");
        assert!(unresolved.get("gesture").is_none(), "{unresolved}");
    }
    for name in ["v-bad", "v-plain", "v-light", "main"] {
        assert_ne!(status(&fixture, name)["status"], "approved");
    }
}

#[test]
#[trace("FR-041-AC-7")]
fn tc_323_trailers_on_the_commit_do_not_bind_and_a_commit_is_not_a_tag() {
    let fixture = fixture();
    let repo = fixture.repo();
    let public = fixture.public("a");
    let key = public.to_str().expect("utf-8");
    let commit_message = good_message();
    git(
        &repo,
        Some(key),
        &["commit", "-q", "-S", "--allow-empty", "-m", &commit_message],
    );
    signed_tag(&fixture, "a", "v-commit-trailers", "Approve the change");
    let tag = status(&fixture, "v-commit-trailers");
    assert_eq!(tag["status"], "wrong_record", "{tag}");
    assert_eq!(
        tag["binding"],
        json!({"record_id": "missing", "record_digest": "missing"})
    );
    // A signed commit and a signed merge commit, by branch name.
    git(&repo, None, &["branch", "side"]);
    git(&repo, None, &["checkout", "-q", "-b", "other", "HEAD~1"]);
    git(
        &repo,
        None,
        &["commit", "-q", "--allow-empty", "-m", "other"],
    );
    git(
        &repo,
        Some(key),
        &[
            "merge",
            "-q",
            "--no-ff",
            "-S",
            "-m",
            &commit_message,
            "side",
        ],
    );
    for name in ["main", "side", "other"] {
        let result = status(&fixture, name);
        assert_eq!(result["status"], "unverifiable", "{name}: {result}");
        assert_eq!(result["reason"], "revision_unresolved");
        assert_eq!(result["signature"]["reason"], "revision_unresolved");
    }
}

#[test]
#[trace("FR-041-AC-13")]
fn tc_324_a_message_of_only_trailer_lines_has_no_subject_and_binds_nothing() {
    let fixture = fixture();
    signed_tag(&fixture, "a", "v-only", &full_trailers().join("\n"));
    let only = status(&fixture, "v-only");
    assert_eq!(only["status"], "wrong_record", "{only}");
    assert_eq!(
        only["binding"],
        json!({"record_id": "missing", "record_digest": "missing"})
    );
    signed_tag(&fixture, "a", "v-subject", &good_message());
    let with_subject = status(&fixture, "v-subject");
    assert_eq!(with_subject["status"], "approved");
    assert_eq!(
        with_subject["binding"],
        json!({"record_id": "match", "record_digest": "match"})
    );
}

#[test]
#[trace("FR-041-AC-14")]
fn tc_325_the_trust_input_is_echoed_and_names_the_approver() {
    let fixture = fixture();
    // Mallory signs and the caller's own file maps her key.
    signed_tag(&fixture, "m", "v-mallory", &good_message());
    let by_default = status(&fixture, "v-mallory");
    assert_eq!(by_default["status"], "approved");
    assert_eq!(by_default["approver"], "mallory@example.test");
    assert_eq!(
        by_default["trust"]["allowed_signers"],
        json!(fixture.allowed().display().to_string())
    );
    // Another file names a different principal for the same key.
    let other = fixture.root().join("other_signers");
    let public = fs::read_to_string(fixture.public("m")).expect("key");
    fs::write(&other, format!("carol@example.test {public}")).expect("other file");
    let mut body = request(&fixture, "v-mallory");
    body["allowed_signers"] = json!(other.display().to_string());
    let remapped = result(&body);
    assert_eq!(remapped["status"], "approved");
    assert_eq!(remapped["approver"], "carol@example.test");
    assert_eq!(
        remapped["trust"]["allowed_signers"],
        json!(other.display().to_string())
    );
    assert_ne!(
        remapped["trust"]["allowed_signers_sha256"],
        by_default["trust"]["allowed_signers_sha256"]
    );
    // The trust input is echoed for statuses other than approved too.
    signed_tag(&fixture, "b", "v-untrusted", &good_message());
    let untrusted = status(&fixture, "v-untrusted");
    assert_eq!(
        untrusted["trust"]["allowed_signers"],
        json!(fixture.allowed().display().to_string())
    );
}

#[test]
#[trace("FR-041-AC-15")]
fn tc_326_a_message_git_cannot_read_is_unverifiable_not_a_wrong_record() {
    let fixture = fixture();
    signed_tag(&fixture, "a", "v-signed", &good_message());
    let shim = fixture.root().join("shim-bin");
    fs::create_dir(&shim).expect("shim dir");
    let real = std::env::split_paths(&std::env::var_os("PATH").expect("PATH"))
        .map(|dir| dir.join("git"))
        .find(|candidate| candidate.is_file())
        .expect("git");
    let ssh_keygen = std::env::split_paths(&std::env::var_os("PATH").expect("PATH"))
        .map(|dir| dir.join("ssh-keygen"))
        .find(|candidate| candidate.is_file())
        .expect("ssh-keygen");
    // Every git command but the trailer reader runs for real.
    let script = format!(
        "#!/bin/sh\nfor a in \"$@\"; do [ \"$a\" = interpret-trailers ] && exit 1; done\nexec {} \"$@\"\n",
        real.display()
    );
    fs::write(shim.join("git"), script).expect("shim");
    fs::set_permissions(shim.join("git"), fs::Permissions::from_mode(0o755)).expect("mode");
    std::os::unix::fs::symlink(ssh_keygen, shim.join("ssh-keygen")).expect("link");
    let unreadable = result_on(&request(&fixture, "v-signed"), Some(&shim));
    assert_eq!(unreadable["status"], "unverifiable", "{unreadable}");
    assert_eq!(unreadable["reason"], "trailer_unreadable");
    assert_eq!(unreadable["signature"]["status"], "signed_valid");
    assert!(unreadable.get("binding").is_none());
}

#[test]
#[trace("FR-041-AC-37")]
fn tc_1201_result_without_trust_inputs_still_carries_producer_identity() {
    let fixture = fixture();
    pin_allowed_signers(&fixture);
    signed_tag(&fixture, "a", "v-signed", &good_message());
    let plain = fixture.root().join("plain");
    fs::create_dir(&plain).expect("plain directory");
    let mut body = request(&fixture, "v-signed");
    body["repository"] = json!(plain.display().to_string());
    body["allowed_signers"] = json!("pin:trust/allowed_signers");

    let result = result(&body);
    assert_eq!(result["status"], "unverifiable");
    assert!(result.get("trust").is_none());
    producer_identity::assert_producer(&result);
}

#[test]
#[trace("FR-041-AC-10")]
fn tc_327_invalid_requests_are_machine_errors_and_never_start_git() {
    let fixture = fixture();
    signed_tag(&fixture, "a", "v-signed", &good_message());
    let marker = fixture.root().join("git-was-started");
    let shim = fixture.root().join("shim-bin");
    fs::create_dir(&shim).expect("shim dir");
    fs::write(
        shim.join("git"),
        format!("#!/bin/sh\n: > '{}'\nexit 1\n", marker.display()),
    )
    .expect("shim");
    fs::set_permissions(shim.join("git"), fs::Permissions::from_mode(0o755)).expect("mode");
    let gitsign = |value: Value| json!({"gitsign": value});
    let long = "a".repeat(257);
    let mutations: Vec<(&str, Value)> = vec![
        ("unknown", json!({"extra": 1})),
        ("protocol", json!({"protocol": "wrong"})),
        ("empty id", json!({"record_id": ""})),
        ("long id", json!({"record_id": long})),
        ("dash id", json!({"record_id": "-id"})),
        ("control id", json!({"record_id": "a\nb"})),
        ("empty digest", json!({"record_digest": ""})),
        ("long digest", json!({"record_digest": long})),
        ("dash digest", json!({"record_digest": "-d"})),
        ("control digest", json!({"record_digest": "a\u{7}b"})),
        ("relative repo", json!({"repository": "repo"})),
        ("relative signers", json!({"allowed_signers": "signers"})),
        ("dash tag", json!({"tag": "--help"})),
        ("tag space", json!({"tag": "v 1"})),
        ("gitsign empty", gitsign(json!({}))),
        (
            "gitsign dash",
            gitsign(json!({
                "certificate_identity": "-x",
                "certificate_oidc_issuer": "https://issuer.example.test",
                "principal": "p",
            })),
        ),
    ];
    for (label, mutation) in mutations {
        let mut body = request(&fixture, "v-signed");
        for (key, value) in mutation.as_object().expect("object") {
            body[key] = value.clone();
        }
        let output = run_command("approval-verify", body.to_string().as_bytes(), Some(&shim));
        assert_eq!(output.status.code(), Some(2), "{label}: {output:?}");
        let error: Value = serde_json::from_slice(&output.stdout).expect("error json");
        assert_eq!(error["protocol"], "engineering-assurance.error/v1");
        assert_eq!(error["capability"], "approval-verify");
        assert_eq!(error["code"], "approval_verify_request_invalid", "{label}");
        assert_ne!(output.stderr, [] as [u8; 0]);
    }
    let output = run_command("approval-verify", b"{not json", Some(&shim));
    assert_eq!(output.status.code(), Some(2));
    let error: Value = serde_json::from_slice(&output.stdout).expect("error json");
    assert_eq!(error["code"], "approval_verify_request_unreadable");
    let mut body = request(&fixture, "v-signed");
    body["allowed_signers"] = json!(fixture.root().join("missing").display().to_string());
    let output = run_command("approval-verify", body.to_string().as_bytes(), Some(&shim));
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let error: Value = serde_json::from_slice(&output.stdout).expect("error json");
    assert_eq!(error["code"], "approval_verify_allowed_signers_invalid");
    assert!(!marker.exists(), "a refused request must not start git");
    let valid = request(&fixture, "v-signed").to_string();
    run_command("approval-verify", valid.as_bytes(), Some(&shim));
    assert!(marker.exists(), "a valid request must start git");
}

/// Signs `message` into an annotated tag object by hand (`ssh-keygen -Y sign`,
/// as git does), so the message may hold bytes `git tag -m` cannot take.
fn forged_signed_tag(fixture: &Fixture, key: &str, name: &str, message: &[u8]) {
    signed_tag_with_headers(fixture, key, name, &format!("tag {name}\n"), message);
}

/// As [`forged_signed_tag`], with `tag_headers` in place of its `tag` header.
fn signed_tag_with_headers(
    fixture: &Fixture,
    key: &str,
    name: &str,
    tag_headers: &str,
    message: &[u8],
) {
    let repo = fixture.repo();
    let commit = git(&repo, None, &["rev-parse", "HEAD"]);
    let mut payload = format!(
        "object {}\ntype commit\n{tag_headers}tagger t <t@example.invalid> 1700000000 +0000\n\n",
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
    object.extend(fs::read(fixture.root().join(format!("{name}.payload.sig"))).expect("signature"));
    let id = run_program(
        "git",
        &repo,
        &["hash-object", "-t", "tag", "-w", "--literally", "--stdin"],
        Some(&object),
    );
    let id = String::from_utf8(id).expect("utf-8");
    // `git update-ref` refuses an object with no `tag` header.
    fs::write(repo.join(".git/refs/tags").join(name), id).expect("tag ref");
}

#[test]
#[trace("FR-041-AC-15", "FR-041-CON-1")]
fn tc_330_a_nul_or_non_utf8_message_is_unreadable_and_never_approves() {
    let fixture = fixture();
    // The digest a trusting reader would see before the NUL is the request's.
    let nul = format!(
        "Approve the change\n\nApproved-Record-Id: {RECORD_ID}\nApproved-Record-Digest: {DIGEST}\0EXTRA\nSigned-off-meaning: reviewed\n"
    );
    forged_signed_tag(&fixture, "a", "v-nul", nul.as_bytes());
    // A lossy decode would turn the byte 0xFF into the requested U+FFFD.
    let mut invalid =
        format!("Approve the change\n\nApproved-Record-Digest: {DIGEST}\nApproved-Record-Id: id-")
            .into_bytes();
    invalid.extend_from_slice(b"\xff\nSigned-off-meaning: reviewed\n");
    forged_signed_tag(&fixture, "a", "v-invalid", &invalid);
    for (name, id) in [("v-nul", RECORD_ID), ("v-invalid", "id-\u{fffd}")] {
        let mut body = request(&fixture, name);
        body["record_id"] = json!(id);
        let unreadable = result(&body);
        assert_eq!(unreadable["status"], "unverifiable", "{name}: {unreadable}");
        assert_eq!(unreadable["reason"], "trailer_unreadable");
        assert_eq!(unreadable["signature"]["status"], "signed_valid");
        assert!(unreadable.get("binding").is_none());
        assert!(unreadable.get("approver").is_none());
    }
}

/// Signs an annotated tag whose tagger date is `date` (a git date with a zone).
fn signed_tag_at(fixture: &Fixture, key: &str, name: &str, message: &str, date: &str) {
    let public = fixture.public(key);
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
            message,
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

#[test]
#[trace("FR-041-AC-16", "FR-041-AC-21")]
fn tc_334_an_approval_carries_person_meaning_and_utc_signing_time_together() {
    let fixture = fixture();
    // Local +0530 and -0800 offsets both normalize to UTC.
    signed_tag_at(
        &fixture,
        "a",
        "v-east",
        &good_message(),
        "2026-03-04T10:00:00+0530",
    );
    signed_tag_at(
        &fixture,
        "a",
        "v-west",
        &good_message(),
        "2026-12-31T20:30:00-0800",
    );
    let east = status(&fixture, "v-east");
    assert_eq!(east["status"], "approved", "{east}");
    assert_eq!(east["approver"], ALICE);
    assert_eq!(east["meaning"], json!(["reviewed"]));
    assert_eq!(east["signed_at"], "2026-03-04T04:30:00Z");
    assert_eq!(east["signed_at_source"], "tagger_date");
    assert!(east.get("signed_at_missing").is_none());
    let west = status(&fixture, "refs/tags/v-west");
    assert_eq!(west["signed_at"], "2027-01-01T04:30:00Z");
    assert_eq!(west["signed_at_source"], "tagger_date");
    // signature-verify output is unchanged by the signing time.
    let body = json!({
        "protocol": "engineering-assurance.signature-verify-request/v1",
        "repository": fixture.repo().display().to_string(),
        "revision": "v-east",
        "kind": "tag",
        "allowed_signers": fixture.allowed().display().to_string(),
        "approval_kind": "change_approval",
    });
    let output = run_command("signature-verify", body.to_string().as_bytes(), None);
    let plain: Value = serde_json::from_slice(&output.stdout).expect("json");
    assert!(plain.get("signed_at").is_none(), "{plain}");
    let plain = {
        let mut plain = plain;
        let object = plain.as_object_mut().expect("object");
        for member in [
            "protocol",
            "ea_version",
            "ea_source_revision",
            "generated_at",
            "generated_at_source",
        ] {
            object.remove(member);
        }
        plain
    };
    assert_eq!(
        without_instant(east["signature"].clone()),
        without_instant(plain)
    );
}

#[test]
#[trace("FR-041-AC-19")]
fn tc_335_a_status_other_than_approved_carries_no_signing_time() {
    let fixture = fixture();
    signed_tag_at(
        &fixture,
        "a",
        "v-wrong",
        &format!(
            "{}\nSigning-Gesture: agent_confirm",
            good_message().replace(DIGEST, "sha256:0")
        ),
        "2026-03-04T10:00:00+0000",
    );
    signed_tag_at(
        &fixture,
        "b",
        "v-untrusted",
        &format!("{}\nSigning-Gesture: agent_confirm", good_message()),
        "2026-03-04T10:00:00+0000",
    );
    signed_tag_at(
        &fixture,
        "a",
        "v-nomeaning",
        &approval(&[
            &format!("Approved-Record-Id: {RECORD_ID}"),
            &format!("Approved-Record-Digest: {DIGEST}"),
            "Signing-Gesture: agent_confirm",
        ]),
        "2026-03-04T10:00:00+0000",
    );
    for (tag, expected) in [
        ("v-wrong", "wrong_record"),
        ("v-untrusted", "untrusted_signer"),
        ("v-nomeaning", "meaning_missing"),
    ] {
        let other = status(&fixture, tag);
        assert_eq!(other["status"], expected, "{other}");
        for member in [
            "gesture",
            "signature_kind",
            "signed_at",
            "signed_at_source",
            "signed_at_missing",
            "trusted_at",
            "trusted_at_source",
            "trusted_at_missing",
            "time_skew",
        ] {
            assert!(other.get(member).is_none(), "{tag} {member}: {other}");
        }
    }
}

#[test]
#[trace("FR-041-AC-22", "FR-041-CON-4")]
fn tc_336_approval_reports_the_exact_annotated_tag_object() {
    let fixture = fixture();
    signed_tag(&fixture, "a", "v-bound", &good_message());
    let expected = git(&fixture.repo(), None, &["rev-parse", "v-bound^{tag}"])
        .trim()
        .to_owned();

    let verified = status(&fixture, "v-bound");

    assert_eq!(verified["status"], "approved", "{verified}");
    assert_eq!(verified["tag_object_id"], expected, "{verified}");
}

#[test]
#[trace("FR-041-AC-23", "FR-041-AC-24", "FR-041-CON-4")]
fn tc_337_moving_the_tag_ref_after_message_read_keeps_verification_on_the_loaded_object() {
    let fixture = fixture();
    signed_tag(&fixture, "a", "v-race", &good_message());
    let replacement_message = approval(&[
        "Approved-Record-Id: replacement-record",
        &format!("Approved-Record-Digest: {DIGEST}"),
        "Signed-off-meaning: replacement",
    ]);
    signed_tag(&fixture, "b", "v-replacement", &replacement_message);
    let original = git(&fixture.repo(), None, &["rev-parse", "v-race^{tag}"])
        .trim()
        .to_owned();
    let replacement = git(&fixture.repo(), None, &["rev-parse", "v-replacement^{tag}"])
        .trim()
        .to_owned();
    let shim = fixture.root().join("race-bin");
    fs::create_dir(&shim).expect("race bin");
    let verified_object = fixture.root().join("verified-tag-object");
    let real_git_path = std::env::split_paths(&std::env::var_os("PATH").expect("PATH"))
        .map(|dir| dir.join("git"))
        .find(|candidate| candidate.is_file())
        .expect("git");
    let real_git = real_git_path.display();
    let ssh_keygen = std::env::split_paths(&std::env::var_os("PATH").expect("PATH"))
        .map(|dir| dir.join("ssh-keygen"))
        .find(|candidate| candidate.is_file())
        .expect("ssh-keygen");
    let wrapper = format!(
        "#!/bin/sh\nverify_tag=0\nlast=\nfor a in \"$@\"; do\n  if [ \"$a\" = verify-tag ]; then verify_tag=1; fi\n  last=$a\ndone\nif [ \"$verify_tag\" = 1 ]; then\n  printf '%s\\n' \"$last\" > '{}'\n  {real_git} -C '{}' update-ref refs/tags/v-race '{replacement}'\nfi\nexec {real_git} \"$@\"\n",
        verified_object.display(),
        fixture.repo().display(),
    );
    fs::write(shim.join("git"), wrapper).expect("git wrapper");
    fs::set_permissions(shim.join("git"), fs::Permissions::from_mode(0o755))
        .expect("git wrapper mode");
    std::os::unix::fs::symlink(&ssh_keygen, shim.join("ssh-keygen")).expect("ssh-keygen link");

    let verified = result_on(&request(&fixture, "v-race"), Some(&shim));

    assert_eq!(verified["status"], "approved", "{verified}");
    assert_eq!(verified["tag_object_id"], original, "{verified}");
    assert_eq!(
        fs::read_to_string(&verified_object)
            .expect("signature verification input was captured")
            .trim(),
        original,
        "signature verification receives the same immutable annotated tag object"
    );
    assert_eq!(
        git(&fixture.repo(), None, &["rev-parse", "refs/tags/v-race"]).trim(),
        replacement
    );

    signed_tag(&fixture, "a", "v-deleted", &good_message());
    let deleted_object = git(&fixture.repo(), None, &["rev-parse", "v-deleted^{tag}"])
        .trim()
        .to_owned();
    let delete_shim = fixture.root().join("delete-bin");
    fs::create_dir(&delete_shim).expect("delete bin");
    let delete_wrapper = format!(
        "#!/bin/sh\nfor a in \"$@\"; do\n  if [ \"$a\" = verify-tag ]; then\n    {} -C '{}' update-ref -d refs/tags/v-deleted\n  fi\ndone\nexec {} \"$@\"\n",
        real_git,
        fixture.repo().display(),
        real_git,
    );
    fs::write(delete_shim.join("git"), delete_wrapper).expect("delete git wrapper");
    fs::set_permissions(delete_shim.join("git"), fs::Permissions::from_mode(0o755))
        .expect("delete git wrapper mode");
    std::os::unix::fs::symlink(ssh_keygen, delete_shim.join("ssh-keygen"))
        .expect("delete ssh-keygen link");

    let verified = result_on(&request(&fixture, "v-deleted"), Some(&delete_shim));

    assert_eq!(verified["status"], "approved", "{verified}");
    assert_eq!(verified["tag_object_id"], deleted_object, "{verified}");
    let deleted = Command::new("git")
        .args([
            "-C",
            fixture.repo().to_str().expect("repo path"),
            "show-ref",
            "--verify",
            "refs/tags/v-deleted",
        ])
        .output()
        .expect("show deleted ref");
    assert!(!deleted.status.success());
}

#[test]
#[trace("FR-041-AC-25")]
fn tc_338_allowed_signers_changes_after_capture_do_not_change_the_verified_trust_snapshot() {
    let fixture = fixture();
    signed_tag(&fixture, "a", "v-trust", &good_message());
    let captured_trust = fs::read(fixture.allowed()).expect("initial allowed signers");
    let shim = fixture.root().join("trust-bin");
    fs::create_dir(&shim).expect("trust bin");
    let real_git = std::env::split_paths(&std::env::var_os("PATH").expect("PATH"))
        .map(|dir| dir.join("git"))
        .find(|candidate| candidate.is_file())
        .expect("git");
    let real_ssh_keygen = std::env::split_paths(&std::env::var_os("PATH").expect("PATH"))
        .map(|dir| dir.join("ssh-keygen"))
        .find(|candidate| candidate.is_file())
        .expect("ssh-keygen");
    let replacement = format!(
        "mallory@example.test {}",
        fs::read_to_string(fixture.public("a")).expect("public key")
    );
    let git_wrapper = format!(
        "#!/bin/sh\nfor a in \"$@\"; do\n  if [ \"$a\" = verify-tag ]; then\n    printf '%s\\n' '{}' > '{}'\n    for setting in \"$@\"; do\n      case \"$setting\" in gpg.ssh.allowedSignersFile=*) /bin/cat \"${{setting#*=}}\" > '{}' ;; esac\n    done\n  fi\ndone\nexec '{}' \"$@\"\n",
        replacement.trim(),
        fixture.allowed().display(),
        fixture.root().join("observed-allowed-signers").display(),
        real_git.display(),
    );
    fs::write(shim.join("git"), git_wrapper).expect("git wrapper");
    fs::set_permissions(shim.join("git"), fs::Permissions::from_mode(0o755))
        .expect("git wrapper mode");
    std::os::unix::fs::symlink(real_ssh_keygen, shim.join("ssh-keygen")).expect("ssh-keygen link");

    let verified = result_on(&request(&fixture, "v-trust"), Some(&shim));

    assert_eq!(verified["status"], "approved", "{verified}");
    assert_eq!(verified["approver"], ALICE, "{verified}");
    // The digest is of the bytes the verifier received, not of the file as it
    // stands after the replacement, and has the documented form.
    assert_eq!(
        verified["trust"]["allowed_signers_sha256"],
        sha256_of(&captured_trust),
        "{verified}"
    );
    assert!(
        fs::read_to_string(fixture.allowed())
            .expect("mutated allowed signers")
            .starts_with("mallory@example.test ")
    );
    assert_eq!(
        fs::read(fixture.root().join("observed-allowed-signers"))
            .expect("git verifier's allowed-signers bytes"),
        captured_trust
    );
    assert_ne!(verified["tag_object_id"], Value::Null);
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

/// What `git --version` prints, without its final newline.
fn git_version_text() -> String {
    let output = Command::new("git").arg("--version").output().expect("git");
    String::from_utf8(output.stdout)
        .expect("utf-8")
        .trim_end_matches('\n')
        .to_owned()
}

/// Whether the host git judges SSH key validity at the claimed tagger date
/// (git 2.35 and later).
fn git_judges_at_tagger_date() -> bool {
    let text = git_version_text();
    let mut parts = text
        .trim_start_matches("git version ")
        .split(|c: char| !c.is_ascii_digit());
    let major: u32 = parts.next().and_then(|p| p.parse().ok()).expect("major");
    let minor: u32 = parts.next().and_then(|p| p.parse().ok()).expect("minor");
    (major, minor) >= (2, 35)
}

/// Commits the allowed-signers file at `trust/allowed_signers` and tags that
/// commit `pin`, so `pin:trust/allowed_signers` names the mapping in force.
fn pin_allowed_signers(fixture: &Fixture) {
    let repo = fixture.repo();
    fs::create_dir_all(repo.join("trust")).expect("trust dir");
    fs::copy(fixture.allowed(), repo.join("trust/allowed_signers")).expect("copy");
    git(&repo, None, &["add", "trust/allowed_signers"]);
    git(&repo, None, &["commit", "-q", "-m", "mapping in force"]);
    git(&repo, None, &["tag", "pin"]);
}

#[test]
#[trace("FR-041-AC-34", "FR-037-AC-24", "FR-037-AC-25")]
fn a_committed_allowed_signers_source_fixes_the_trust_identity() {
    let fixture = fixture();
    pin_allowed_signers(&fixture);
    signed_tag(&fixture, "a", "v-pinned", &good_message());
    let pinned = fs::read(fixture.allowed()).expect("mapping bytes");
    let commit = git(&fixture.repo(), None, &["rev-parse", "pin^{commit}"])
        .trim()
        .to_owned();
    let mut body = request(&fixture, "v-pinned");
    body["allowed_signers"] = json!("pin:trust/allowed_signers");

    let first = result(&body);
    assert_eq!(first["status"], "approved", "{first}");
    assert_eq!(first["approver"], ALICE);
    let trust = &first["trust"];
    assert_eq!(trust["allowed_signers"], "pin:trust/allowed_signers");
    assert_eq!(trust["allowed_signers_commit"], commit);
    assert_eq!(trust["allowed_signers_sha256"], sha256_of(&pinned));
    assert_eq!(trust["ea_version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(trust["git_version"], git_version_text());

    // The working-tree copy is edited and the branch moves on; the same
    // `<rev>:<path>` still names the committed mapping.
    let repo = fixture.repo();
    let public = fs::read_to_string(fixture.public("a")).expect("key");
    fs::write(
        repo.join("trust/allowed_signers"),
        format!("carol@example.test {public}"),
    )
    .expect("edit working tree");
    git(&repo, None, &["commit", "-q", "-a", "-m", "remap"]);
    let again = result(&body);
    assert_eq!(again["approver"], ALICE, "{again}");
    assert_eq!(again["trust"], first["trust"]);

    // An absolute-path request against the edited file digests different bytes.
    fs::write(fixture.allowed(), format!("carol@example.test {public}")).expect("edit file");
    let by_path = status(&fixture, "v-pinned");
    assert_eq!(by_path["approver"], "carol@example.test", "{by_path}");
    assert_ne!(
        by_path["trust"]["allowed_signers_sha256"],
        trust["allowed_signers_sha256"]
    );
    assert!(by_path["trust"].get("allowed_signers_commit").is_none());
    let digest = by_path["trust"]["allowed_signers_sha256"]
        .as_str()
        .expect("digest");
    assert_eq!(digest.len(), "sha256:".len() + 64);
    assert!(digest.starts_with("sha256:"));
    assert!(
        digest["sha256:".len()..]
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    );
}

#[test]
#[trace("FR-037-AC-24", "FR-041-AC-10")]
fn a_committed_allowed_signers_source_is_refused_as_the_trust_source_rules_say() {
    let fixture = fixture();
    pin_allowed_signers(&fixture);
    let repo = fixture.repo();
    fs::write(repo.join("big"), vec![b'#'; 1024 * 1024 + 1]).expect("big");
    fs::write(repo.join("binary"), [0xff_u8, 0xfe, 0x00]).expect("binary");
    git(&repo, None, &["add", "big", "binary"]);
    git(
        &repo,
        None,
        &["commit", "-q", "-m", "oversized and non-UTF-8"],
    );
    signed_tag(&fixture, "a", "v-signed", &good_message());
    for source in [
        "no-such-revision:trust/allowed_signers",
        "pin:trust/absent",
        "pin:big",
        "pin:binary",
        "pin:trust",
    ] {
        let mut body = request(&fixture, "v-signed");
        body["allowed_signers"] = json!(source);
        let output = run_command("approval-verify", body.to_string().as_bytes(), None);
        assert_eq!(output.status.code(), Some(2), "{source}: {output:?}");
        let error: Value = serde_json::from_slice(&output.stdout).expect("machine error");
        assert_eq!(
            error["code"], "approval_verify_allowed_signers_invalid",
            "{source}: {error}"
        );
    }
    // Neither an absolute path nor a well-formed address is a request error.
    for source in [
        "relative/allowed_signers",
        "pin:/abs",
        "pin:a/../b",
        ":path",
        "-x:path",
    ] {
        let mut body = request(&fixture, "v-signed");
        body["allowed_signers"] = json!(source);
        let output = run_command("approval-verify", body.to_string().as_bytes(), None);
        assert_eq!(output.status.code(), Some(2), "{source}: {output:?}");
        let error: Value = serde_json::from_slice(&output.stdout).expect("machine error");
        assert_eq!(error["code"], "approval_verify_request_invalid", "{source}");
    }
}

#[test]
#[trace("FR-041-AC-35")]
fn trust_is_absent_only_when_git_failed_reading_the_allowed_signers_source() {
    let fixture = fixture();
    pin_allowed_signers(&fixture);
    signed_tag(&fixture, "a", "v-signed", &good_message());
    let not_a_repository = fixture.root().join("plain");
    fs::create_dir(&not_a_repository).expect("plain directory");

    // Git cannot answer while the committed source is read: no trust at all.
    let mut committed = request(&fixture, "v-signed");
    committed["repository"] = json!(not_a_repository.display().to_string());
    committed["allowed_signers"] = json!("pin:trust/allowed_signers");
    let failed = result(&committed);
    assert_eq!(failed["status"], "unverifiable", "{failed}");
    assert_eq!(failed["reason"], "repository_unavailable");
    assert!(failed.get("trust").is_none(), "{failed}");
    assert!(failed["tag_object_id"].is_null());

    // Every result with a trust carries the digest and both versions, and the
    // commit exactly when the source was a committed address.
    let ok = status(&fixture, "v-signed");
    for member in ["allowed_signers_sha256", "ea_version", "git_version"] {
        assert!(ok["trust"].get(member).is_some(), "{member}: {ok}");
    }
    assert!(ok["trust"].get("allowed_signers_commit").is_none());
    let mut committed = request(&fixture, "v-signed");
    committed["allowed_signers"] = json!("pin:trust/allowed_signers");
    let with_commit = result(&committed);
    assert!(with_commit["trust"]["allowed_signers_commit"].is_string());
    let untrusted_tag = {
        signed_tag(&fixture, "b", "v-untrusted", &good_message());
        status(&fixture, "v-untrusted")
    };
    assert_eq!(untrusted_tag["status"], "untrusted_signer");
    assert!(
        untrusted_tag["trust"]
            .get("allowed_signers_sha256")
            .is_some()
    );

    // A registry that git cannot read leaves the rest of the trust in place.
    let mut gitsign = request(&fixture, "v-signed");
    gitsign["repository"] = json!(not_a_repository.display().to_string());
    gitsign["gitsign"] = json!({
        "certificate_identity": "someone@example.test",
        "certificate_oidc_issuer": "https://issuer.example.test",
    });
    gitsign["identity_registry"] = json!("pin:registry.json");
    let registry_failed = result(&gitsign);
    assert_eq!(
        registry_failed["status"], "unverifiable",
        "{registry_failed}"
    );
    let trust = &registry_failed["trust"];
    for member in [
        "allowed_signers",
        "allowed_signers_sha256",
        "ea_version",
        "git_version",
        "identity_registry",
    ] {
        assert!(trust.get(member).is_some(), "{member}: {registry_failed}");
    }
    assert!(trust.get("identity_registry_commit").is_none());
}

/// The fixture allowed-signers file with a `valid-before` in the past for alice.
fn expire_alice(fixture: &Fixture) {
    let public = fs::read_to_string(fixture.public("a")).expect("key");
    fs::write(
        fixture.allowed(),
        format!("{ALICE} valid-before=\"20200101\" {public}"),
    )
    .expect("expired mapping");
}

#[test]
#[trace("FR-041-AC-36", "FR-041-AC-31", "FR-037-AC-23")]
fn a_backdated_tag_is_judged_by_the_recorded_git_version() {
    let fixture = fixture();
    expire_alice(&fixture);
    signed_tag_at(
        &fixture,
        "a",
        "v-backdated",
        &good_message(),
        "2019-06-01T12:00:00+0000",
    );
    let verdict = status(&fixture, "v-backdated");
    assert_eq!(verdict["trust"]["git_version"], git_version_text());
    if git_judges_at_tagger_date() {
        // git 2.35 and later judge the entry at the claimed date.
        assert_eq!(verdict["status"], "approved", "{verdict}");
        assert_eq!(verdict["signed_at"], "2019-06-01T12:00:00Z");
        assert_eq!(verdict["trusted_at_missing"], "ssh_signature");
        assert!(verdict.get("trusted_at").is_none());
        assert!(verdict.get("time_skew").is_none());
    } else {
        // Earlier git judges the entry at the verification time.
        assert_eq!(verdict["status"], "untrusted_signer", "{verdict}");
        assert!(verdict.get("trusted_at_missing").is_none());
    }
}

#[test]
#[trace("FR-041-AC-32")]
fn a_key_expired_before_signing_and_verification_is_untrusted_on_any_git() {
    let fixture = fixture();
    expire_alice(&fixture);
    signed_tag_at(
        &fixture,
        "a",
        "v-late",
        &good_message(),
        "2026-03-04T10:00:00+0000",
    );
    let verdict = status(&fixture, "v-late");
    assert_eq!(verdict["status"], "untrusted_signer", "{verdict}");
    assert_eq!(verdict["signature"]["signer"]["mapping"], "unmapped");
}

#[test]
#[trace("FR-041-AC-27", "FR-043-AC-27")]
fn an_ssh_approval_has_a_claimed_time_and_no_trusted_time_however_backdated() {
    let fixture = fixture();
    signed_tag_at(
        &fixture,
        "a",
        "v-old",
        &good_message(),
        "2001-01-01T00:00:00+0000",
    );
    signed_tag(&fixture, "a", "v-now", &good_message());
    for tag in ["v-old", "v-now"] {
        let approved = status(&fixture, tag);
        assert_eq!(approved["status"], "approved", "{approved}");
        assert_eq!(approved["signed_at_source"], "tagger_date");
        assert_eq!(approved["trusted_at_missing"], "ssh_signature");
        for member in ["trusted_at", "trusted_at_source", "time_skew"] {
            assert!(approved.get(member).is_none(), "{tag} {member}: {approved}");
        }
    }
}

const QUINN: &str = "quinn@example.test";
const COMPOSITE_KEY_TYPE: &str = "mldsa44-ed25519";

#[test]
#[trace("FR-041-AC-1", "FR-095-AC-1")]
#[ignore = "needs an ssh-keygen with mldsa44-ed25519 first on PATH; run with --include-ignored"]
fn a_tag_signed_by_a_composite_post_quantum_key_is_approved() {
    let fixture = fixture();
    // The tool `PATH` selects is the one the command under test runs.
    run_program(
        "ssh-keygen",
        fixture.root(),
        &[
            "-q",
            "-t",
            COMPOSITE_KEY_TYPE,
            "-N",
            "",
            "-C",
            "q",
            "-f",
            "q",
        ],
        None,
    );
    let public = fs::read_to_string(fixture.public("q")).expect("key");
    let mut allowed = fs::read_to_string(fixture.allowed()).expect("allowed");
    allowed.push_str(QUINN);
    allowed.push(' ');
    allowed.push_str(&public);
    fs::write(fixture.allowed(), &allowed).expect("allowed signers");
    let listing = run_program(
        "ssh-keygen",
        fixture.root(),
        &["-l", "-E", "sha256", "-f", "q.pub"],
        None,
    );
    let listing = String::from_utf8(listing).expect("utf-8");
    let fingerprint = listing.split_whitespace().nth(1).expect("fingerprint");
    let enrollment = json!({
        "protocol": "engineering-assurance.authenticator-enrollment/v2",
        "allowed_signers_sha256": sha256_of(allowed.as_bytes()),
        "entries": [{
            "principal": QUINN,
            "role": "primary",
            "key_type": "mldsa44_ed25519",
            "key_fingerprint": fingerprint,
            "authenticator_class": "software",
        }],
    });
    fs::write(
        fixture.root().join("allowed_signers.enrollment.json"),
        enrollment.to_string(),
    )
    .expect("enrollment");
    signed_tag(&fixture, "q", "v-composite", &good_message());

    let approved = status(&fixture, "v-composite");
    assert_eq!(approved["status"], "approved", "{approved}");
    assert_eq!(approved["approver"], QUINN);
    assert_eq!(approved["meaning"], json!(["reviewed"]));
    assert_eq!(approved["signature_kind"], "ssh");
    assert_eq!(approved["tag"], "v-composite");
    assert_eq!(approved["signature"]["status"], "signed_valid");
    assert_eq!(
        approved["signature"]["gesture"],
        json!({"evidenced": "none"})
    );
    // The fingerprint is read from the verifier's record, which names the
    // composite key type; without it the declaration would be absent.
    assert_eq!(
        approved["signature"]["authenticator"]["key_fingerprint"], fingerprint,
        "{approved}"
    );
    assert_eq!(
        approved["signature"]["authenticator"]["declared"],
        "software"
    );
}

#[test]
#[trace("FR-036-AC-23")]
fn a_failed_check_is_not_approved_whether_bad_or_unverifiable() {
    let fixture = fixture();
    signed_tag(&fixture, "a", "v-tampered", &good_message());
    rewrite_tag(&fixture, "v-tampered", |o| {
        o.replace("reviewed", "released")
    });
    let bad = status(&fixture, "v-tampered");
    assert_eq!(bad["status"], "signed_bad", "{bad}");
    add_unread_entry(&fixture.allowed());
    let unread = status(&fixture, "v-tampered");
    assert_eq!(unread["status"], "unverifiable", "{unread}");
    assert_eq!(unread["reason"], "unsupported_key_type", "{unread}");
    for result in [bad, unread] {
        for member in ["approver", "meaning", "signature_kind"] {
            assert!(result.get(member).is_none(), "{member}: {result}");
        }
    }
}

#[test]
#[trace("FR-097-AC-2")]
fn a_broken_policy_refuses_before_any_verifier() {
    let fixture = fixture();
    signed_tag(&fixture, "a", "v1", &good_message());
    let (path, marker) = verifier_marker::verifier_marker(fixture.root());
    verifier_marker::broken_policies(&fixture.allowed(), || {
        let output = run_command(
            "approval-verify",
            request(&fixture, "v1").to_string().as_bytes(),
            Some(&path),
        );
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        let error: Value = serde_json::from_slice(&output.stdout).expect("machine error");
        assert_eq!(error["code"], "approval_verify_allowed_signers_invalid");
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

#[test]
#[trace("FR-097-AC-16", "FR-097-AC-4")]
fn a_grade_is_the_approval_status_and_carries_no_approval_members() {
    let fixture = fixture();
    signed_tag(&fixture, "a", "v1", &good_message());
    verifier_marker::strict_kind_policy(&fixture.allowed(), "change_approval");
    let result = status(&fixture, "v1");
    assert_eq!(result["status"], "below_policy", "{result}");
    assert_eq!(result["signature"]["status"], "below_policy");
    assert_eq!(result["signature"]["grading"]["rule"], "change_approval");
    for member in [
        "approver",
        "meaning",
        "signature_kind",
        "signed_at",
        "trusted_at_missing",
        "gesture",
    ] {
        assert!(result.get(member).is_none(), "{member}: {result}");
    }
}

#[test]
#[trace("FR-097-AC-16", "FR-098-AC-3")]
fn a_bad_second_signature_is_the_approval_status() {
    let fixture = fixture();
    let message = format!("{}\nSecond-Signature: AA AA", good_message());
    signed_tag(&fixture, "a", "v1", &message);
    let result = status(&fixture, "v1");
    assert_eq!(result["status"], "second_signature_bad", "{result}");
    assert_eq!(result["signature"]["status"], "second_signature_bad");
    for member in ["approver", "meaning", "signature_kind", "signed_at"] {
        assert!(result.get(member).is_none(), "{member}: {result}");
    }
}

#[test]
#[trace("FR-037-AC-27")]
fn an_unusable_temporary_folder_is_not_reported_as_a_bad_signer_list() {
    let fixture = fixture();
    signed_tag(&fixture, "a", "v1", &good_message());
    assert_eq!(status(&fixture, "v1")["status"], "approved");
    for folder in temporary_folder::unusable(fixture.root()) {
        let mut command = Command::new(env!("CARGO_BIN_EXE_engineering-assurance"));
        command.args(["approval-verify", "--request", "-"]);
        let output = temporary_folder::run(
            &mut command,
            request(&fixture, "v1").to_string().as_bytes(),
            &folder,
        );
        temporary_folder::assert_machine_error(
            &output,
            "approval_verify_temporary_folder_unwritable",
        );
    }
}
