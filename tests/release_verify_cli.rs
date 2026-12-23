// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Process-boundary tests for `release-verify` (FR-047, FR-051) on real
//! repositories whose release tags are signed with fictional ed25519 keys
//! generated inside each test.

#[path = "support/key_validity.rs"]
mod key_validity;
#[path = "support/temporary_folder.rs"]
mod temporary_folder;

use std::{
    fmt::Write as _,
    fs,
    io::Write,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

use engineering_assurance::{
    approval_gate::{AccountRef, AccountType, Approval, POLICY_PROTOCOL, RolePolicy},
    approval_statement::{
        ApprovalStatementLookup, ApprovalStatementPublishOutcome, ApprovalStatementReadError,
        ApprovalStatementStatus, RetainedApprovalStatement, verify_approval_statements,
    },
    approval_statement_writer::{
        ApprovalStatementSigner, ApprovalStatementWriteRequest, MergedPullRequest,
        PullRequestState, StatementSigningError, write_approval_statements,
    },
    attestation_signing::{
        BundleVerifier, TransparencyRequirement, VerificationFailure, WorkflowIdentityPolicy,
    },
    record_sink::{
        config::SinkKind,
        form::{Record, RecordId},
        sink::{ApprovalStatementReader, RecordSink, SinkResult},
    },
};
use ix_trace_rs::trace;
use key_validity::{git_judges_at_claimed_date, hours_from_now, keygen_path, minutes_from_now};
use serde_json::{Value, json};

#[path = "support/verifier_marker.rs"]
mod verifier_marker;
use std::collections::{BTreeMap, BTreeSet};

#[path = "support/producer_identity.rs"]
mod producer_identity;
#[path = "support/second_signature.rs"]
mod second;
#[path = "support/unread_signer.rs"]
mod unread_signer;

use cyclonedx_bom::models::bom::Bom;
use engineering_assurance::release::{MAX_SBOM_BYTES, SBOM_MEDIA_TYPE, SbomArtifact};
use sha2::{Digest, Sha256};
use unread_signer::add_unread_entry;

const REQUEST_PROTOCOL: &str = "engineering-assurance.release-verify-request/v1";
const RESULT_PROTOCOL: &str = "engineering-assurance.release-verify-result/v1";
const ALICE: &str = "alice@example.test";
const RECORD_PATH: &str = "release/REL-1.md";
const SNAPSHOT_PATH: &str = "release/snapshot.json";
const SBOM_PATH: &str = "release/shipped.cdx.json";
const EMPTY_BOM: &str =
    "{\"bomFormat\":\"CycloneDX\",\"specVersion\":\"1.7\",\"version\":1,\"components\":[]}\n";
const SHIPPED_BOM: &str = "{\"bomFormat\":\"CycloneDX\",\"specVersion\":\"1.7\",\"version\":1,\"components\":[{\"type\":\"library\",\"name\":\"juniper-parser\",\"version\":\"1.0.0\"}]}\n";
const FILES: [(&str, &str); 3] = [
    ("spec/a.md", "spec a\n"),
    ("soup/s.md", "soup s\n"),
    ("evidence/e.txt", "evidence e\n"),
];

const APPROVAL_FIXTURE_REPOSITORY: &str = "agent-ix/approval-fixture";
const WRITER_WORKFLOW: &str = ".github/workflows/statement-writer.yml";

fn hex_encode(bytes: &[u8]) -> String {
    let mut encoded = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        write!(encoded, "{byte:02x}").expect("writing to a String cannot fail");
    }
    encoded
}

struct FixtureStatementSigner;

impl ApprovalStatementSigner for FixtureStatementSigner {
    fn sign_statement(&self, bytes: &[u8]) -> Result<String, StatementSigningError> {
        let hex = hex_encode(bytes);
        Ok(format!("{WRITER_WORKFLOW}|{hex}"))
    }
}

struct FixtureRecordSink;

impl RecordSink for FixtureRecordSink {
    fn publish(&self, record: &Record) -> SinkResult {
        SinkResult::published(SinkKind::PrivateStore, record.id())
    }
}

struct FixtureApprovalReader(RetainedApprovalStatement);

impl ApprovalStatementReader for FixtureApprovalReader {
    fn lookup_approval_statements(
        &self,
        _destination: &str,
        _lookup: ApprovalStatementLookup<'_>,
    ) -> Result<Vec<RetainedApprovalStatement>, ApprovalStatementReadError> {
        Ok(vec![self.0.clone()])
    }
}

struct FixtureStatementVerifier;

impl BundleVerifier for FixtureStatementVerifier {
    fn verify(
        &self,
        payload: &[u8],
        bundle: &str,
        policy: &WorkflowIdentityPolicy,
    ) -> Result<(), VerificationFailure> {
        let Some((identity, signed_hex)) = bundle.split_once('|') else {
            return Err(VerificationFailure::InvalidSignature);
        };
        let expected_hex = hex_encode(payload);
        if expected_hex != signed_hex {
            return Err(VerificationFailure::InvalidSignature);
        }
        if identity != policy.workflow_path {
            return Err(VerificationFailure::UntrustedSigner);
        }
        Ok(())
    }
}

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
    String::from_utf8(run_program("git", repo, &refs, None))
        .expect("utf-8")
        .trim_end()
        .to_owned()
}

/// An empty repository, keys `a`, `b` and `m`, and an allowed-signers file
/// mapping `a` to alice and `m` to mallory (key `b` is unlisted).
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
    Fixture { dir }
}

/// Writes `files` into the working tree, stages exactly those paths and
/// commits them on the current branch. Returns the new commit.
fn commit_files(fixture: &Fixture, files: &[(&str, &str)], message: &str) -> String {
    let repo = fixture.repo();
    for (path, content) in files {
        let target = repo.join(path);
        fs::create_dir_all(target.parent().expect("parent")).expect("directories");
        fs::write(target, content).expect("file");
        git(&repo, None, &["add", "--", path]);
    }
    git(&repo, None, &["commit", "-q", "-m", message]);
    head(fixture)
}

fn head(fixture: &Fixture) -> String {
    git(&fixture.repo(), None, &["rev-parse", "HEAD"])
}

/// Commits three files and the `extra` ones; returns the baseline commit.
fn commit_baseline(fixture: &Fixture, extra: &[(&str, &str)]) -> String {
    let mut files: Vec<(&str, &str)> = FILES.to_vec();
    files.extend_from_slice(extra);
    commit_files(fixture, &files, "baseline")
}
fn record_text(baseline_commit: &str, snapshot_path: &str, owner: &str) -> String {
    format!(
        "---\nid: REL-1\ntitle: Release one\ntype: Release\nname: Release one\n\
         baseline_commit: \"{baseline_commit}\"\n\
         snapshot_path: {snapshot_path}\ndecision_owner: {owner}\n\
         accepted_anomalies:\n  - minor cosmetic defect\n---\n\nThe release record.\n"
    )
}

/// What a release commit holds.
struct Release {
    record: String,
    snapshot_path: String,
    snapshot: Option<String>,
    extra: Vec<(String, String)>,
}

impl Release {
    fn standard(baseline: &str) -> Self {
        Self {
            record: record_text(baseline, SNAPSHOT_PATH, ALICE),
            snapshot_path: SNAPSHOT_PATH.to_owned(),
            snapshot: Some("{\"evidence\":\"snapshot\"}\n".to_owned()),
            extra: Vec::new(),
        }
    }

    fn declare_sbom(&mut self, artifact: &Value) {
        self.record = self.record.replacen(
            "accepted_anomalies:",
            &format!("sbom_artifact: {artifact}\naccepted_anomalies:"),
            1,
        );
    }

    /// Commits the release on the current branch; returns the commit.
    fn commit(&self, fixture: &Fixture) -> String {
        let mut files: Vec<(&str, &str)> = vec![(RECORD_PATH, self.record.as_str())];
        if let Some(snapshot) = &self.snapshot {
            files.push((self.snapshot_path.as_str(), snapshot.as_str()));
        }
        for (path, content) in &self.extra {
            files.push((path.as_str(), content.as_str()));
        }
        commit_files(fixture, &files, "release")
    }
}

fn sbom_binding(path: &str, bytes: &[u8]) -> Value {
    json!({
        "artifact_ref": path,
        "media_type": SBOM_MEDIA_TYPE,
        "digest": format!("sha256:{:x}", Sha256::digest(bytes)),
    })
}

fn commit_signed_release(fixture: &Fixture, release: &Release, tag: &str) -> String {
    let commit = release.commit(fixture);
    sign(
        fixture,
        "a",
        tag,
        &commit,
        &message(&digest_at(fixture, &commit)),
    );
    commit
}

fn artifact_at(fixture: &Fixture, commit: &str, path: &str) -> Vec<u8> {
    run_program(
        "git",
        &fixture.repo(),
        &["cat-file", "blob", &format!("{commit}:{path}")],
        None,
    )
}

/// The `git-blob:` digest of the record at `commit`.
fn digest_at(fixture: &Fixture, commit: &str) -> String {
    let id = git(
        &fixture.repo(),
        None,
        &["rev-parse", &format!("{commit}:{RECORD_PATH}")],
    );
    format!("git-blob:{id}")
}

fn message(digest: &str) -> String {
    format!(
        "Release one\n\nApproved-Record-Id: REL-1\nApproved-Record-Digest: {digest}\n\
         Signed-off-meaning: approved for release"
    )
}

fn sign(fixture: &Fixture, key: &str, name: &str, commit: &str, message: &str) {
    let public = fixture.public(key);
    git(
        &fixture.repo(),
        Some(public.to_str().expect("utf-8")),
        &["tag", "-s", "-m", message, name, commit],
    );
}

/// A tag signed with the public key or certificate file `key`, whose tagger
/// date is `date`.
fn sign_at(fixture: &Fixture, key: &Path, date: &str, name: &str, commit: &str, message: &str) {
    let output = Command::new("git")
        .current_dir(fixture.repo())
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_COMMITTER_DATE", date)
        .args([
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "gpg.format=ssh",
            "-c",
            &format!("user.signingkey={}", key.display()),
            "tag",
            "-s",
            "-m",
            message,
            name,
            commit,
        ])
        .output()
        .expect("start git tag");
    assert!(output.status.success(), "{output:?}");
}

/// Baseline, release commit and a tag signed by alice: the valid release.
fn standard(fixture: &Fixture) -> (String, String) {
    let baseline = commit_baseline(fixture, &[]);
    let release = Release::standard(&baseline).commit(fixture);
    let digest = digest_at(fixture, &release);
    sign(fixture, "a", "v1", &release, &message(&digest));
    (baseline, release)
}

/// Produces and fixture-verifies a real writer output for the first commit in
/// the test repository, returning the private statement envelope stored by
/// the statement sink. The explicit test verifier models the signed workflow
/// identity; it never impersonates a real account.
fn verified_approval_statement_fixture(head_commit: &str) -> String {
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
    let account_types = BTreeMap::from([(account.clone(), AccountType::Human)]);
    let names = BTreeMap::from([(account.clone(), "alice".to_owned())]);
    let pull_request = format!("{APPROVAL_FIXTURE_REPOSITORY}#1");
    let approval = Approval {
        source: "github".into(),
        account,
        human: true,
        role: "developer".into(),
        meaning: "reviewed the change".into(),
        timestamp: "2026-11-14T10:00:00Z".into(),
        commit: head_commit.into(),
        pull_request: pull_request.clone(),
    };
    let merged = MergedPullRequest {
        repository: APPROVAL_FIXTURE_REPOSITORY,
        pull_request: &pull_request,
        head_commit,
        merged_commit: head_commit,
        merged_commit_sha256: "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee",
    };
    let (_, written) = write_approval_statements(
        &FixtureRecordSink,
        &FixtureStatementSigner,
        ApprovalStatementWriteRequest {
            pull_request: PullRequestState::Merged(merged),
            policy: &policy,
            approvals: &[approval],
            account_types: &account_types,
            approver_names: &names,
            record_ids: &[RecordId::from_random_bytes([8; 16])],
        },
    )
    .expect("fixture approval statement is written");
    let written = written.into_iter().next().expect("one selected approval");
    let retained = RetainedApprovalStatement {
        statement_bytes: written.statement_bytes.clone(),
        signature_bundle: written.signature_bundle.clone(),
        publish_outcome: ApprovalStatementPublishOutcome::Published,
    };
    let lookup = ApprovalStatementLookup {
        repository: APPROVAL_FIXTURE_REPOSITORY,
        merged_pull_request: &pull_request,
        merged_commit: head_commit,
        merged_commit_sha256: "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee",
    };
    let identity_policy = WorkflowIdentityPolicy {
        repository: APPROVAL_FIXTURE_REPOSITORY.into(),
        workflow_path: WRITER_WORKFLOW.into(),
        references: BTreeSet::from(["refs/heads/main".into()]),
        reference_prefixes: std::collections::BTreeSet::new(),
        issuer: "https://token.actions.githubusercontent.com".into(),
        transparency: TransparencyRequirement::PublicLog,
    };
    let verified = verify_approval_statements(
        &FixtureApprovalReader(retained),
        "fixture-private-store",
        lookup,
        &identity_policy,
        &policy,
        &FixtureStatementVerifier,
    );
    assert_eq!(verified.status, ApprovalStatementStatus::Verified);
    assert_eq!(
        verified.role_verdict.status,
        engineering_assurance::approval_gate::GateStatus::Satisfied
    );
    let statement: Value =
        serde_json::from_slice(&written.statement_bytes).expect("statement JSON");
    json!({"statement": statement, "signature_bundle": written.signature_bundle}).to_string()
}

fn request(fixture: &Fixture, tag: &str) -> Value {
    json!({
        "protocol": REQUEST_PROTOCOL,
        "repository": fixture.repo().display().to_string(),
        "tag": tag,
        "record_path": RECORD_PATH,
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

fn run_release_command_with_report(request: &Value, report: &Path) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_engineering-assurance"));
    command
        .args(["release-verify", "--request", "-", "--report"])
        .arg(report)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().expect("the Cargo-built CLI must start");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(request.to_string().as_bytes())
        .expect("request");
    child.wait_with_output().expect("output")
}

fn result_on(request: &Value, path: Option<&Path>) -> Value {
    let output = run_command("release-verify", request.to_string().as_bytes(), path);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let text = std::str::from_utf8(&output.stdout).expect("utf-8");
    assert!(
        text.ends_with('\n') && text.matches('\n').count() == 1,
        "{text:?}"
    );
    let value: Value = serde_json::from_str(text).expect("json line");
    assert_eq!(value["protocol"], RESULT_PROTOCOL);
    producer_identity::assert_producer(&value);
    if let Some(approval) = value.get("approval") {
        for member in [
            "ea_version",
            "ea_source_revision",
            "generated_at",
            "generated_at_source",
        ] {
            assert_eq!(approval[member], value[member], "{member}: {value}");
        }
    }
    value
}

/// Removes execution-time metadata while preserving the release verdict and
/// all of its producer identity fields for semantic comparisons.
fn without_generated_at(result: &Value) -> Value {
    let mut result = result.clone();
    let object = result.as_object_mut().expect("release result object");
    object.remove("generated_at");
    if let Some(approval) = object.get_mut("approval") {
        approval
            .as_object_mut()
            .expect("approval object")
            .remove("generated_at");
        // The grading instant is the same clock sample.
        if let Some(grading) = approval["signature"]
            .get_mut("grading")
            .and_then(Value::as_object_mut)
        {
            grading.remove("evaluated_at");
        }
    }
    result
}

fn verdict(fixture: &Fixture, tag: &str) -> Value {
    result_on(&request(fixture, tag), None)
}

fn reasons(result: &Value) -> Vec<String> {
    result["reasons"]
        .as_array()
        .expect("reasons")
        .iter()
        .map(|reason| reason.as_str().expect("reason text").to_owned())
        .collect()
}

/// Asserts `not_released` with exactly the listed reasons.
fn assert_not_released(result: &Value, expected: &[&str]) {
    assert_eq!(result["status"], "not_released", "{result}");
    assert_eq!(reasons(result), expected, "{result}");
    for member in [
        "release",
        "release_commit",
        "baseline_commit",
        "approver",
        "meaning",
        "signed_at",
    ] {
        assert!(result.get(member).is_none(), "{member}: {result}");
    }
}

/// Where a repository names the meanings that approve a release.
const MEANINGS_PATH: &str = ".engineering-assurance/release-meanings.json";

const VERIFY_STEP: &str = "Verify the signed release tag against protected policy";

fn release_attestation_workflow() -> Value {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join(".github/workflows/release-attestation.yml");
    yaml_serde::from_slice(&fs::read(path).expect("release-attestation workflow exists"))
        .expect("workflow parses")
}

fn assert_workflow_rejects_release_verdict(result: &Value) {
    let temp = tempfile::tempdir().expect("temporary directory");
    let protected_base = temp.path().join("protected-base");
    fs::create_dir(&protected_base).expect("protected-base directory");
    git(&protected_base, None, &["init", "-q"]);
    fs::write(protected_base.join("allowed_signers"), "fixture signer\n")
        .expect("protected policy");
    git(&protected_base, None, &["add", "allowed_signers"]);
    git(
        &protected_base,
        None,
        &["commit", "-q", "-m", "protected policy"],
    );
    // The step fetches the protected commit into the source checkout.
    let source = temp.path().join("source");
    fs::create_dir(&source).expect("source directory");
    git(&source, None, &["init", "-q"]);

    let runner_temp = temp.path().join("runner-temp");
    let tooling = runner_temp.join("ea-tooling");
    fs::create_dir_all(&tooling).expect("tooling directory");
    let executable = tooling.join("engineering-assurance");
    fs::write(
        &executable,
        "#!/bin/sh\ncat \"$RUNNER_TEMP/release-verify-result.json\"\n",
    )
    .expect("fixture release verifier");
    let mut permissions = fs::metadata(&executable)
        .expect("fixture verifier metadata")
        .permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&executable, permissions).expect("fixture verifier executable");
    fs::write(
        runner_temp.join("release-verify-result.json"),
        serde_json::to_vec(result).expect("serialize release verification result"),
    )
    .expect("write fixture release verifier result");

    let workflow = release_attestation_workflow();
    let steps = workflow["jobs"]["verify"]["steps"]
        .as_array()
        .expect("verify steps");
    let verify_index = steps
        .iter()
        .position(|step| step["name"] == VERIFY_STEP)
        .expect("release verification step");
    let upload_index = steps
        .iter()
        .position(|step| step["name"] == "Upload verified attestation inputs")
        .expect("attestation input upload step");
    assert!(
        verify_index < upload_index,
        "verification precedes input upload"
    );
    // The Windows SBOM is prepared independently, but a failed `verify`
    // still prevents packaging and attestation.
    let jobs = &workflow["jobs"];
    assert_eq!(jobs["package"]["needs"], "verify");
    assert_eq!(
        jobs["attest"]["needs"],
        json!(["verify", "package", "windows-sbom"])
    );
    for job in ["package", "attest"] {
        assert!(jobs[job].get("if").is_none(), "{job} runs unconditionally");
    }

    let script = steps[verify_index]["run"]
        .as_str()
        .expect("release verification script");
    let output = Command::new("bash")
        .args(["-euo", "pipefail", "-c", script])
        .current_dir(temp.path())
        .env("RUNNER_TEMP", &runner_temp)
        .env("INPUT_TAG", "v1.2.3")
        .env("RECORD_PATH", "release/REL-1.md")
        .env("ALLOWED_SIGNERS_PATH", "allowed_signers")
        .env("GITHUB_WORKSPACE", temp.path())
        .env("GITHUB_RUN_ATTEMPT", "1")
        .output()
        .expect("release verification workflow step starts");
    assert_eq!(output.status.code(), Some(1));
    let rendered = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        rendered.contains("::error::release_verify_status=not_released"),
        "workflow reports the failed release-verify status: {rendered}"
    );
    assert!(
        !temp.path().join("attestation-inputs").exists(),
        "failed verification creates no attestation input directory"
    );
}

#[test]
#[trace("FR-047-AC-17")]
fn tc_1203_not_released_result_without_approval_carries_producer_identity() {
    let fixture = fixture();
    let result = result_on(&request(&fixture, "no-such-release-tag"), None);
    assert_eq!(result["status"], "not_released");
    assert!(result.get("approval").is_none());
    producer_identity::assert_producer(&result);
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
#[trace("FR-047-AC-1", "FR-047-AC-25", "FR-051-AC-1")]
fn tc_380_a_signed_release_of_the_parent_commit_is_released() {
    let fixture = fixture();
    let (baseline, release_commit) = standard(&fixture);
    let result = verdict(&fixture, "v1");
    assert_eq!(result["status"], "released", "{result}");
    assert_eq!(result["reasons"], json!([]));
    assert_eq!(result["approver"], ALICE);
    assert_eq!(result["meaning"], json!(["approved for release"]));
    assert_eq!(result["signed_at_source"], "tagger_date");
    assert!(
        result["signed_at"]
            .as_str()
            .is_some_and(|t| t.ends_with('Z'))
    );
    assert_eq!(
        result["release"],
        json!({
            "id": "REL-1",
            "name": "Release one",
            "snapshot_path": SNAPSHOT_PATH,
            "snapshot_contents": "not_read"
        })
    );
    assert_eq!(result["baseline_commit"], baseline);
    assert_eq!(result["release_commit"], release_commit);
    assert!(result.get("baseline").is_none(), "{result}");
    assert!(result.get("absent_items").is_none(), "{result}");
    assert_eq!(
        result["accepted_anomalies"],
        json!(["minor cosmetic defect"])
    );
    assert_eq!(result["approval"]["status"], "approved");
    // The tag's tree is the baseline plus the record and the snapshot only.
    let changed = git(
        &fixture.repo(),
        None,
        &["diff-tree", "-r", "--name-only", &baseline, "v1^{commit}"],
    );
    let mut paths: Vec<&str> = changed.lines().collect();
    paths.sort_unstable();
    assert_eq!(paths, [RECORD_PATH, SNAPSHOT_PATH]);
}

#[test]
#[trace("FR-047-AC-26")]
fn the_name_inside_the_signed_tag_must_be_the_requested_release_name() {
    let fixture = fixture();
    standard(&fixture);
    let repo = fixture.repo();
    let object = git(&repo, None, &["rev-parse", "refs/tags/v1"]);
    git(&repo, None, &["update-ref", "refs/tags/v2", &object]);
    for name in ["v1", "refs/tags/v1"] {
        assert_eq!(verdict(&fixture, name)["status"], "released", "{name}");
    }
    for name in ["v2", "refs/tags/v2"] {
        let result = verdict(&fixture, name);
        assert_not_released(&result, &["unverifiable"]);
        assert_eq!(result["tag"], "v2");
        assert_eq!(result["approval"]["reason"], "tag_name_mismatch");
        assert_eq!(result["approval"]["tag_object_id"], object);
    }
}

#[test]
#[trace("FR-047-AC-25", "FR-047-AC-23")]
fn the_verified_commit_pins_the_snapshot_and_exact_sbom_bytes_after_the_tag_moves() {
    let fixture = fixture();
    let repo = fixture.repo();
    let baseline = commit_baseline(&fixture, &[]);
    let mut before = Release::standard(&baseline);
    let expected = sbom_binding(SBOM_PATH, SHIPPED_BOM.as_bytes());
    before.snapshot = Some("{\"snapshot\":\"before\"}\n".to_owned());
    before.declare_sbom(&expected);
    before
        .extra
        .push((SBOM_PATH.to_owned(), SHIPPED_BOM.to_owned()));
    let approved_commit = commit_signed_release(&fixture, &before, "shipment");
    let verdict = verdict(&fixture, "shipment");
    assert_eq!(verdict["status"], "released", "{verdict}");
    assert_eq!(verdict["release_commit"], approved_commit);
    assert_eq!(verdict["release"]["sbom_artifact"], expected);

    git(&repo, None, &["switch", "-q", "--detach", &baseline]);
    let mut after = Release::standard(&baseline);
    after.snapshot = Some("{\"snapshot\":\"after\"}\n".to_owned());
    after.declare_sbom(&sbom_binding(SBOM_PATH, EMPTY_BOM.as_bytes()));
    after
        .extra
        .push((SBOM_PATH.to_owned(), EMPTY_BOM.to_owned()));
    let other_commit = commit_signed_release(&fixture, &after, "replacement");
    git(
        &repo,
        None,
        &["update-ref", "refs/tags/shipment", "refs/tags/replacement"],
    );
    assert_eq!(
        git(&repo, None, &["rev-parse", "shipment^{commit}"]),
        other_commit
    );
    assert_ne!(approved_commit, other_commit);

    let commit = verdict["release_commit"].as_str().expect("verified commit");
    let snapshot = verdict["release"]["snapshot_path"]
        .as_str()
        .expect("snapshot path");
    let citation = &verdict["release"]["sbom_artifact"];
    let artifact: SbomArtifact = serde_json::from_value(citation.clone()).expect("verified tuple");
    let path = artifact.artifact_ref();
    let bytes = artifact_at(&fixture, commit, path);
    assert_eq!(
        artifact_at(&fixture, commit, snapshot),
        b"{\"snapshot\":\"before\"}\n"
    );
    assert_eq!(
        artifact_at(&fixture, "shipment", snapshot),
        b"{\"snapshot\":\"after\"}\n"
    );
    assert!(artifact.matches_bytes(path, SBOM_MEDIA_TYPE, &bytes));
    assert!(!artifact.matches_bytes(
        path,
        SBOM_MEDIA_TYPE,
        &artifact_at(&fixture, &other_commit, path)
    ));
    assert!(!artifact.matches_bytes("release/other.cdx.json", SBOM_MEDIA_TYPE, &bytes));
    assert!(!artifact.matches_bytes(path, "application/json", &bytes));
    let parsed = Bom::parse_from_json(bytes.as_slice()).expect("verified bytes form a BOM");
    let components = parsed.components.expect("component list");
    assert_eq!(components.0.len(), 1);
    assert_eq!(components.0[0].name.to_string(), "juniper-parser");
    let finding = json!({"release_commit": commit, "sbom_artifact": citation});
    assert_eq!(
        finding,
        json!({"release_commit": approved_commit, "sbom_artifact": expected})
    );
}

#[test]
#[trace("FR-047-AC-25")]
fn the_consumer_can_distinguish_an_empty_inventory_from_missing_or_malformed_evidence() {
    let fixture = fixture();
    let repo = fixture.repo();
    let baseline = commit_baseline(&fixture, &[]);
    for (tag, supplied) in [
        ("missing", None),
        ("empty", Some(EMPTY_BOM)),
        ("malformed", Some("{invalid CycloneDX")),
    ] {
        let mut release = Release::standard(&baseline);
        if let Some(content) = supplied {
            release.declare_sbom(&sbom_binding(SBOM_PATH, content.as_bytes()));
            release
                .extra
                .push((SBOM_PATH.to_owned(), content.to_owned()));
        }
        git(&repo, None, &["switch", "-q", "--detach", &baseline]);
        let commit = commit_signed_release(&fixture, &release, tag);
        let verdict = verdict(&fixture, tag);
        assert_eq!(verdict["status"], "released", "{tag}: {verdict}");
        assert_eq!(verdict["release_commit"], commit);
        let Some(content) = supplied else {
            assert!(
                verdict["release"].get("sbom_artifact").is_none(),
                "{verdict}"
            );
            continue;
        };
        let citation = &verdict["release"]["sbom_artifact"];
        assert_eq!(citation, &sbom_binding(SBOM_PATH, content.as_bytes()));
        let artifact: SbomArtifact =
            serde_json::from_value(citation.clone()).expect("verified tuple");
        let bytes = artifact_at(&fixture, &commit, artifact.artifact_ref());
        assert!(artifact.matches_bytes(SBOM_PATH, SBOM_MEDIA_TYPE, &bytes));
        let parsed = Bom::parse_from_json(bytes.as_slice());
        if tag == "empty" {
            let components = parsed.expect("valid BOM").components.expect("components");
            assert_eq!(components.0.len(), 0);
        } else {
            assert!(parsed.is_err(), "malformed content has no known inventory");
        }
    }
}

#[test]
#[trace("FR-047-AC-22")]
fn the_verifier_refuses_missing_mismatched_oversized_and_non_regular_sboms() {
    let fixture = fixture();
    let repo = fixture.repo();
    let baseline = commit_baseline(&fixture, &[("release/preexisting.json", EMPTY_BOM)]);
    let digest_matches = sbom_binding(SBOM_PATH, EMPTY_BOM.as_bytes());
    let oversized = "x".repeat(usize::try_from(MAX_SBOM_BYTES).expect("size") + 1);
    for (tag, path, bytes, binding) in [
        ("missing", SBOM_PATH, None, digest_matches.clone()),
        (
            "changed",
            SBOM_PATH,
            Some(SHIPPED_BOM),
            digest_matches.clone(),
        ),
        (
            "oversized",
            SBOM_PATH,
            Some(oversized.as_str()),
            sbom_binding(SBOM_PATH, oversized.as_bytes()),
        ),
        (
            "preexisting",
            "release/preexisting.json",
            None,
            sbom_binding("release/preexisting.json", EMPTY_BOM.as_bytes()),
        ),
        (
            "symlink",
            SBOM_PATH,
            None,
            sbom_binding(SBOM_PATH, b"fixture-target"),
        ),
    ] {
        git(&repo, None, &["switch", "-q", "--detach", &baseline]);
        let mut release = Release::standard(&baseline);
        release.declare_sbom(&binding);
        if let Some(bytes) = bytes {
            release.extra.push((path.to_owned(), bytes.to_owned()));
        }
        if tag == "symlink" {
            std::os::unix::fs::symlink("fixture-target", repo.join(path)).expect("symlink");
            git(&repo, None, &["add", "--", path]);
        }
        commit_signed_release(&fixture, &release, tag);
        assert_not_released(&verdict(&fixture, tag), &["sbom_artifact_invalid"]);
    }
}

#[test]
#[trace("FR-047-AC-6", "FR-051-AC-3")]
fn a_valid_sbom_binding_does_not_admit_a_fourth_release_path() {
    let fixture = fixture();
    let baseline = commit_baseline(&fixture, &[]);
    let mut release = Release::standard(&baseline);
    release.declare_sbom(&sbom_binding(SBOM_PATH, EMPTY_BOM.as_bytes()));
    release.extra.extend([
        (SBOM_PATH.to_owned(), EMPTY_BOM.to_owned()),
        (
            "release/unrelated.md".to_owned(),
            "unrelated file\n".to_owned(),
        ),
    ]);
    commit_signed_release(&fixture, &release, "four-paths");
    let result = verdict(&fixture, "four-paths");
    assert_eq!(result["approval"]["status"], "approved", "{result}");
    assert_not_released(&result, &["release_commit_changes_other_paths"]);
}

#[test]
#[trace("FR-047-AC-22")]
fn a_release_record_refuses_invalid_or_conflicting_sbom_declarations() {
    let fixture = fixture();
    let baseline = commit_baseline(&fixture, &[]);
    let digest = sbom_binding(SBOM_PATH, EMPTY_BOM.as_bytes());
    for (tag, member, value) in [
        ("path-record", "artifact_ref", json!(RECORD_PATH)),
        ("path-snapshot", "artifact_ref", json!(SNAPSHOT_PATH)),
        (
            "path-traversal",
            "artifact_ref",
            json!("another/../shipped.json"),
        ),
        ("media-type", "media_type", json!("application/json")),
        ("digest", "digest", json!("sha256:0123")),
        ("unknown-key", "unlisted", json!("extra member")),
    ] {
        git(
            &fixture.repo(),
            None,
            &["switch", "-q", "--detach", &baseline],
        );
        let mut binding = digest.clone();
        binding[member] = value;
        let mut release = Release::standard(&baseline);
        release.declare_sbom(&binding);
        commit_signed_release(&fixture, &release, tag);
        assert_not_released(&verdict(&fixture, tag), &["record_invalid"]);
    }
}

#[test]
#[trace("FR-047-AC-24")]
fn an_approved_replacement_tag_cannot_authenticate_another_release_commit() {
    let fixture = fixture();
    let repo = fixture.repo();
    let baseline = commit_baseline(&fixture, &[]);
    let mut release = Release::standard(&baseline);
    release.declare_sbom(&sbom_binding(SBOM_PATH, EMPTY_BOM.as_bytes()));
    release
        .extra
        .push((SBOM_PATH.to_owned(), EMPTY_BOM.to_owned()));
    // Both tag objects carry the name `shipment`; the second one waits under
    // the ref `replacement`.
    let original = commit_signed_release(&fixture, &release, "shipment");
    let original_tag = git(&repo, None, &["rev-parse", "refs/tags/shipment"]);
    git(&repo, None, &["tag", "-d", "shipment"]);
    git(&repo, None, &["switch", "-q", "--detach", &baseline]);
    release.snapshot = Some("{\"snapshot\":\"replacement\"}\n".to_owned());
    let replacement = commit_signed_release(&fixture, &release, "shipment");
    git(
        &repo,
        None,
        &["update-ref", "refs/tags/replacement", "refs/tags/shipment"],
    );
    git(
        &repo,
        None,
        &["update-ref", "refs/tags/shipment", &original_tag],
    );
    let record_digest = digest_at(&fixture, &original);
    assert_ne!(replacement, original);
    assert_eq!(digest_at(&fixture, &replacement), record_digest);

    let shim = fixture.root().join("race-bin");
    fs::create_dir(&shim).expect("shim directory");
    let inherited = std::env::var_os("PATH").expect("PATH");
    let real_git = std::env::split_paths(&inherited)
        .map(|dir| dir.join("git"))
        .find(|path| path.is_file())
        .expect("real Git");
    fs::write(
        shim.join("real-git"),
        real_git.as_os_str().as_encoded_bytes(),
    )
    .expect("git path");
    fs::write(
        shim.join("record-object"),
        record_digest
            .strip_prefix("git-blob:")
            .expect("record object"),
    )
    .expect("fixture record object");
    let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let built = Command::new(rustc)
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/release_git_ref_move.rs"))
        .arg("-o")
        .arg(shim.join("git"))
        .output()
        .expect("build the Git fixture");
    assert!(built.status.success(), "{built:?}");
    let path = std::env::join_paths(std::iter::once(shim).chain(std::env::split_paths(&inherited)))
        .expect("fixture PATH");
    let result = result_on(&request(&fixture, "shipment"), Some(Path::new(&path)));
    assert_eq!(result["approval"]["status"], "approved", "{result}");
    let approving_id = git(&repo, None, &["rev-parse", "replacement"]);
    assert_eq!(result["approval"]["tag_object_id"], approving_id);
    assert_not_released(&result, &["release_tag_object_changed"]);
}

#[test]
#[trace("FR-047-AC-34")]
fn a_release_report_names_the_approver_the_meaning_and_the_times() {
    let fixture = fixture();
    let baseline = commit_baseline(&fixture, &[]);
    let release = Release::standard(&baseline).commit(&fixture);
    let digest = digest_at(&fixture, &release);
    let rejecting = message(&digest).replace(
        "Signed-off-meaning: approved for release",
        "Signed-off-meaning: rejected\u{202e}",
    );
    sign(&fixture, "a", "v1", &release, &rejecting);
    let report = fixture.root().join("report.txt");
    let output = run_release_command_with_report(&request(&fixture, "v1"), &report);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let verdict: Value = serde_json::from_slice(&output.stdout).expect("machine verdict");
    assert_eq!(verdict["status"], "released", "{verdict}");
    let text = fs::read_to_string(report).expect("plain-text report");
    let approver = verdict["approval"]["approver"].as_str().expect("approver");
    let claimed = verdict["approval"]["signed_at"]
        .as_str()
        .expect("claimed time");
    let lines = format!(
        "\nApproval source: signed tag\n\
         Approver: {approver}\n\
         Meaning: rejected\\u{{202e}}\n\
         Claimed time: {claimed} (tagger date, the signer's claim)\n\
         Trusted time: none (ssh_signature); the claimed time is not attested\n"
    );
    assert!(text.contains(&lines), "{text}");
}

#[test]
#[trace("FR-047-AC-35")]
fn an_empty_snapshot_is_reported_as_not_read() {
    let fixture = fixture();
    let baseline = commit_baseline(&fixture, &[]);
    let mut empty = Release::standard(&baseline);
    empty.snapshot = Some("{}\n".to_owned());
    let release = empty.commit(&fixture);
    let digest = digest_at(&fixture, &release);
    sign(&fixture, "a", "v1", &release, &message(&digest));
    let report = fixture.root().join("report.txt");
    let output = run_release_command_with_report(&request(&fixture, "v1"), &report);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let verdict: Value = serde_json::from_slice(&output.stdout).expect("machine verdict");
    assert_eq!(verdict["status"], "released", "{verdict}");
    assert_eq!(verdict["release"]["snapshot_contents"], "not_read");
    let text = fs::read_to_string(report).expect("plain-text report");
    let line = format!("\nRelease snapshot: {SNAPSHOT_PATH} (contents not read)\n");
    assert!(text.contains(&line), "{text}");
}

#[test]
#[trace("FR-047-AC-20")]
fn release_verify_writes_a_plain_report_of_the_machine_verdict() {
    let fixture = fixture();
    let _ = standard(&fixture);
    let report = fixture.root().join("verification report.txt");
    let output = run_release_command_with_report(&request(&fixture, "v1"), &report);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let verdict: Value = serde_json::from_slice(&output.stdout).expect("machine verdict");
    let text = fs::read_to_string(report).expect("plain-text report");
    let generated_at = verdict["generated_at"].as_str().expect("timestamp string");
    assert!(text.contains("Tag: v1"), "{text}");
    assert!(text.contains("Verdict: released"), "{text}");
    assert!(
        text.contains(&format!("Generated at: {generated_at}")),
        "{text}"
    );
    assert!(text.contains("Failure reasons: none"), "{text}");
    assert!(text.contains("not an additional decision"), "{text}");
    assert_eq!(verdict["status"], "released");

    let failed_report = fixture.root().join("failed verification report.txt");
    let failed_output =
        run_release_command_with_report(&request(&fixture, "missing-tag"), &failed_report);
    assert_eq!(failed_output.status.code(), Some(0), "{failed_output:?}");
    let failed_verdict: Value =
        serde_json::from_slice(&failed_output.stdout).expect("not-released machine verdict");
    assert_eq!(failed_verdict["status"], "not_released");
    let failed_text = fs::read_to_string(failed_report).expect("not-released report");
    let failed_generated_at = failed_verdict["generated_at"]
        .as_str()
        .expect("timestamp string");
    assert!(
        failed_text.contains("Verdict: not_released"),
        "{failed_text}"
    );
    assert!(
        failed_text.contains(&format!("Generated at: {failed_generated_at}")),
        "{failed_text}"
    );
    for reason in failed_verdict["reasons"].as_array().expect("reason array") {
        let reason = serde_json::to_string(reason).expect("reason encoding");
        assert!(failed_text.contains(&reason), "{reason}: {failed_text}");
    }

    let occupied_report = fixture.root().join("occupied report.txt");
    fs::write(&occupied_report, "previous evidence\n").expect("existing report");
    let collision = run_release_command_with_report(&request(&fixture, "v1"), &occupied_report);
    assert_eq!(collision.status.code(), Some(2), "{collision:?}");
    let collision_verdict: Value =
        serde_json::from_slice(&collision.stdout).expect("verdict remains on stdout");
    for member in ["status", "tag", "reasons"] {
        assert_eq!(collision_verdict[member], verdict[member], "{member}");
    }
    assert!(String::from_utf8_lossy(&collision.stderr).contains("report"));
    assert_eq!(
        fs::read_to_string(occupied_report).expect("old report preserved"),
        "previous evidence\n"
    );
}

#[test]
#[trace("FR-047-AC-2", "FR-067-AC-2")]
fn tc_381_a_record_edited_after_the_message_was_composed_is_the_wrong_record() {
    let fixture = fixture();
    let baseline = commit_baseline(&fixture, &[]);
    let first = Release::standard(&baseline);
    let first_commit = first.commit(&fixture);
    let stale = digest_at(&fixture, &first_commit);
    // The record is edited and recommitted; the tag message keeps the old id.
    git(&fixture.repo(), None, &["reset", "-q", "--hard", &baseline]);
    let mut edited = Release::standard(&baseline);
    edited
        .record
        .push_str("An edit after the message was composed.\n");
    let edited_commit = edited.commit(&fixture);
    sign(&fixture, "a", "v1", &edited_commit, &message(&stale));
    let result = verdict(&fixture, "v1");
    assert_eq!(result["status"], "not_released", "{result}");
    assert_eq!(reasons(&result), ["wrong_record"]);
    assert_eq!(result["approval"]["status"], "wrong_record");
    assert_eq!(result["approval"]["binding"]["record_digest"], "mismatch");
    assert!(result.get("release").is_none());
    assert_workflow_rejects_release_verdict(&result);
}

#[test]
#[trace("FR-047-AC-3")]
fn tc_382_a_mapped_signer_who_is_not_the_decision_owner_does_not_release() {
    let fixture = fixture();
    let baseline = commit_baseline(&fixture, &[]);
    let release = Release::standard(&baseline).commit(&fixture);
    let digest = digest_at(&fixture, &release);
    sign(&fixture, "m", "v1", &release, &message(&digest));
    let result = verdict(&fixture, "v1");
    assert_eq!(result["status"], "not_released", "{result}");
    assert_eq!(reasons(&result), ["decision_owner_mismatch"]);
    assert_eq!(result["approval"]["approver"], "mallory@example.test");
    assert!(result.get("release").is_none());
}

#[test]
#[trace("FR-047-AC-4", "FR-067-AC-2")]
fn tc_383_an_unsigned_annotated_tag_is_unsigned() {
    let fixture = fixture();
    let baseline = commit_baseline(&fixture, &[]);
    let release = Release::standard(&baseline).commit(&fixture);
    let digest = digest_at(&fixture, &release);
    git(
        &fixture.repo(),
        None,
        &["tag", "-a", "-m", &message(&digest), "v1", &release],
    );
    let result = verdict(&fixture, "v1");
    assert_not_released(&result, &["unsigned"]);
    assert_eq!(result["approval"]["status"], "unsigned");
    assert!(
        result.get("release").is_none(),
        "unsigned tags yield no release statement"
    );
    assert_workflow_rejects_release_verdict(&result);
}

#[test]
#[trace("FR-047-AC-4")]
fn tc_384_a_lightweight_tag_is_unsigned() {
    let fixture = fixture();
    let baseline = commit_baseline(&fixture, &[]);
    let release = Release::standard(&baseline).commit(&fixture);
    git(&fixture.repo(), None, &["tag", "v1", &release]);
    let result = verdict(&fixture, "v1");
    assert_not_released(&result, &["unsigned"]);
    assert_eq!(result["approval"]["status"], "unsigned");
}

#[test]
#[trace("FR-047-AC-4")]
fn tc_385_a_tag_edited_after_signing_is_signed_bad() {
    let fixture = fixture();
    standard(&fixture);
    rewrite_tag(&fixture, "v1", |object| {
        object.replace("approved for release", "approved for something else")
    });
    let result = verdict(&fixture, "v1");
    assert_not_released(&result, &["signed_bad"]);
    assert_eq!(result["approval"]["status"], "signed_bad");
}

#[test]
#[trace("FR-047-AC-4", "FR-067-AC-2")]
fn tc_386_a_good_signature_by_an_unmapped_key_is_an_untrusted_signer() {
    let fixture = fixture();
    let baseline = commit_baseline(&fixture, &[]);
    let release = Release::standard(&baseline).commit(&fixture);
    let digest = digest_at(&fixture, &release);
    sign(&fixture, "b", "v1", &release, &message(&digest));
    let result = verdict(&fixture, "v1");
    assert_not_released(&result, &["untrusted_signer"]);
    assert_eq!(result["approval"]["status"], "untrusted_signer");
    assert!(
        result.get("release").is_none(),
        "untrusted tags yield no release statement"
    );
    assert_workflow_rejects_release_verdict(&result);
}

#[test]
#[trace("FR-047-AC-4")]
fn tc_387_a_tag_without_a_signed_off_meaning_is_meaning_missing() {
    let fixture = fixture();
    let baseline = commit_baseline(&fixture, &[]);
    let release = Release::standard(&baseline).commit(&fixture);
    let digest = digest_at(&fixture, &release);
    let without =
        format!("Release one\n\nApproved-Record-Id: REL-1\nApproved-Record-Digest: {digest}");
    sign(&fixture, "a", "v1", &release, &without);
    let result = verdict(&fixture, "v1");
    assert_not_released(&result, &["meaning_missing"]);
    assert_eq!(result["approval"]["status"], "meaning_missing");
}

#[test]
#[trace("FR-047-AC-5")]
fn tc_388_a_baseline_commit_not_in_the_repository_is_unknown() {
    let fixture = fixture();
    let baseline = commit_baseline(&fixture, &[]);
    let absent = "1".repeat(baseline.len());
    let mut release = Release::standard(&baseline);
    release.record = record_text(&absent, SNAPSHOT_PATH, ALICE);
    let commit = release.commit(&fixture);
    let digest = digest_at(&fixture, &commit);
    sign(&fixture, "a", "v1", &commit, &message(&digest));
    let result = verdict(&fixture, "v1");
    // The release commit's parent cannot be compared with an unknown commit.
    assert_not_released(&result, &["baseline_commit_unknown"]);
    assert_eq!(result["approval"]["status"], "approved");
}

#[test]
#[trace("FR-047-AC-8", "FR-049-AC-2")]
fn tc_390_a_modified_working_tree_file_leaves_the_verdict_and_the_tree_unchanged() {
    let fixture = fixture();
    let repo = fixture.repo();
    standard(&fixture);
    fs::write(repo.join("spec/a.md"), "modified after the release\n").expect("modify");
    let status_before = git(&repo, None, &["status", "--porcelain=v2", "--branch"]);
    let refs_before = git(&repo, None, &["for-each-ref"]);
    let index_before = git(&repo, None, &["ls-files", "--stage"]);
    let result = verdict(&fixture, "v1");
    assert_eq!(result["status"], "released", "{result}");
    assert_eq!(
        fs::read_to_string(repo.join("spec/a.md")).expect("file"),
        "modified after the release\n"
    );
    assert_eq!(
        git(&repo, None, &["status", "--porcelain=v2", "--branch"]),
        status_before
    );
    assert_eq!(git(&repo, None, &["for-each-ref"]), refs_before);
    assert_eq!(git(&repo, None, &["ls-files", "--stage"]), index_before);
}

#[test]
#[trace("FR-047-AC-1", "FR-049-AC-1")]
fn tc_394_two_baselines_report_the_two_commit_hashes_git_gives() {
    let fixture = fixture();
    let (first_baseline, _) = standard(&fixture);
    let repo = fixture.repo();
    // A second release on a branch from the first baseline, with an item changed.
    git(
        &repo,
        None,
        &["checkout", "-q", "-b", "second", &first_baseline],
    );
    let second_baseline = commit_files(&fixture, &[("spec/a.md", "spec a, revised\n")], "revise");
    let mut release = Release::standard(&second_baseline);
    release.record = release.record.replace("REL-1", "REL-2");
    let second_release = {
        let files: Vec<(&str, &str)> = vec![
            ("release/REL-1.md", release.record.as_str()),
            (SNAPSHOT_PATH, "{}\n"),
        ];
        commit_files(&fixture, &files, "second release")
    };
    let digest = digest_at(&fixture, &second_release);
    sign(
        &fixture,
        "a",
        "v2",
        &second_release,
        &message(&digest).replace("REL-1", "REL-2"),
    );
    let first = verdict(&fixture, "v1");
    let second = verdict(&fixture, "v2");
    assert_eq!(first["status"], "released", "{first}");
    assert_eq!(second["status"], "released", "{second}");
    assert_eq!(first["baseline_commit"], first_baseline);
    assert_eq!(second["baseline_commit"], second_baseline);
    assert_ne!(first["baseline_commit"], second["baseline_commit"]);
}

/// A release commit with two parents (the baseline and a side commit) whose
/// tree equals the baseline plus the record and the snapshot. Returns the
/// baseline commit and the release commit.
fn merge_release(fixture: &Fixture) -> (String, String) {
    let repo = fixture.repo();
    let baseline = commit_baseline(fixture, &[]);
    git(&repo, None, &["checkout", "-q", "-b", "side"]);
    commit_files(fixture, &[("side.txt", "side\n")], "side");
    git(&repo, None, &["checkout", "-q", "main"]);
    git(
        &repo,
        None,
        &[
            "merge",
            "-q",
            "-s",
            "ours",
            "--no-ff",
            "--no-commit",
            "side",
        ],
    );
    let release = Release::standard(&baseline);
    fs::create_dir_all(repo.join("release")).expect("directory");
    fs::write(repo.join(RECORD_PATH), &release.record).expect("record");
    fs::write(repo.join(SNAPSHOT_PATH), "{}\n").expect("snapshot");
    git(&repo, None, &["add", RECORD_PATH, SNAPSHOT_PATH]);
    git(&repo, None, &["commit", "-q", "-m", "merge release"]);
    (baseline, head(fixture))
}

#[test]
#[trace("FR-047-AC-6", "FR-067-AC-8")]
fn tc_395_a_release_commit_with_two_parents_is_not_a_child_of_the_baseline() {
    let fixture = fixture();
    let (_, commit) = merge_release(&fixture);
    let digest = digest_at(&fixture, &commit);
    sign(&fixture, "a", "v1", &commit, &message(&digest));
    let result = verdict(&fixture, "v1");
    assert_not_released(&result, &["release_commit_not_child_of_baseline"]);
}

#[test]
#[trace("FR-047-AC-6")]
fn tc_396_a_release_commit_on_a_different_parent_is_not_a_child_of_the_baseline() {
    let fixture = fixture();
    let earlier = commit_files(&fixture, &[("earlier.txt", "earlier\n")], "earlier");
    let baseline = commit_baseline(&fixture, &[]);
    git(
        &fixture.repo(),
        None,
        &["checkout", "-q", "--detach", &earlier],
    );
    let release = Release::standard(&baseline).commit(&fixture);
    let digest = digest_at(&fixture, &release);
    sign(&fixture, "a", "v1", &release, &message(&digest));
    let result = verdict(&fixture, "v1");
    assert_not_released(&result, &["release_commit_not_child_of_baseline"]);
}

#[test]
#[trace("FR-047-AC-6")]
fn tc_397_a_parent_that_is_a_descendant_of_the_baseline_is_not_the_baseline() {
    let fixture = fixture();
    let baseline = commit_baseline(&fixture, &[]);
    commit_files(&fixture, &[("later.txt", "after the baseline\n")], "later");
    let release = Release::standard(&baseline).commit(&fixture);
    let digest = digest_at(&fixture, &release);
    sign(&fixture, "a", "v1", &release, &message(&digest));
    let result = verdict(&fixture, "v1");
    assert_not_released(&result, &["release_commit_not_child_of_baseline"]);
}

#[test]
#[trace("FR-047-AC-6", "FR-051-AC-3")]
fn tc_398_a_release_commit_that_changes_a_further_path_changes_other_paths() {
    let fixture = fixture();
    let baseline = commit_baseline(&fixture, &[]);
    let mut release = Release::standard(&baseline);
    release
        .extra
        .push(("notes.txt".to_owned(), "one more path\n".to_owned()));
    let commit = release.commit(&fixture);
    let digest = digest_at(&fixture, &commit);
    sign(&fixture, "a", "v1", &commit, &message(&digest));
    let result = verdict(&fixture, "v1");
    assert_not_released(&result, &["release_commit_changes_other_paths"]);
}

#[test]
#[trace("FR-047-AC-6", "FR-051-AC-8")]
fn tc_399_a_record_modified_rather_than_added_is_not_added() {
    let fixture = fixture();
    let baseline = commit_baseline(&fixture, &[(RECORD_PATH, "an earlier file\n")]);
    let release = Release::standard(&baseline).commit(&fixture);
    let digest = digest_at(&fixture, &release);
    sign(&fixture, "a", "v1", &release, &message(&digest));
    let result = verdict(&fixture, "v1");
    assert_not_released(&result, &["release_commit_record_not_added"]);
}

#[test]
#[trace("FR-051-AC-2")]
fn tc_400_a_release_commit_without_the_snapshot_still_has_every_other_check_evaluated() {
    let fixture = fixture();
    let baseline = commit_baseline(&fixture, &[]);
    let mut release = Release::standard(&baseline);
    release.snapshot = None;
    let commit = release.commit(&fixture);
    let digest = digest_at(&fixture, &commit);
    // Signed by a mapped person who is not the decision owner: both reasons.
    sign(&fixture, "m", "v1", &commit, &message(&digest));
    let result = verdict(&fixture, "v1");
    assert_eq!(result["status"], "not_released", "{result}");
    assert_eq!(
        reasons(&result),
        [
            "release_commit_snapshot_not_added",
            "decision_owner_mismatch"
        ]
    );
}

#[test]
#[trace("FR-051-AC-3")]
fn tc_401_a_snapshot_in_the_working_tree_or_a_later_commit_is_not_added() {
    let fixture = fixture();
    let baseline = commit_baseline(&fixture, &[]);
    let mut release = Release::standard(&baseline);
    release.snapshot = None;
    let commit = release.commit(&fixture);
    let digest = digest_at(&fixture, &commit);
    sign(&fixture, "a", "v1", &commit, &message(&digest));
    fs::write(fixture.repo().join(SNAPSHOT_PATH), "{}\n").expect("working tree snapshot");
    let working = verdict(&fixture, "v1");
    assert_not_released(&working, &["release_commit_snapshot_not_added"]);
    commit_files(&fixture, &[(SNAPSHOT_PATH, "{}\n")], "snapshot, too late");
    let later = verdict(&fixture, "v1");
    assert_not_released(&later, &["release_commit_snapshot_not_added"]);
}

#[test]
#[trace("FR-047-AC-6", "FR-051-AC-8")]
fn tc_402_a_snapshot_path_that_exists_at_the_baseline_is_present_at_baseline() {
    // As a file of the tree and as an earlier snapshot.
    for (label, snapshot_path, extra) in [
        ("file", "spec/a.md", Vec::new()),
        (
            "earlier snapshot",
            SNAPSHOT_PATH,
            vec![(SNAPSHOT_PATH, "{\"earlier\":true}\n")],
        ),
    ] {
        let fixture = fixture();
        let baseline = commit_baseline(&fixture, &extra);
        let mut release = Release::standard(&baseline);
        release.record = record_text(&baseline, snapshot_path, ALICE);
        release.snapshot_path = snapshot_path.to_owned();
        release.snapshot = Some("{\"replaced\":true}\n".to_owned());
        let commit = release.commit(&fixture);
        let digest = digest_at(&fixture, &commit);
        sign(&fixture, "a", "v1", &commit, &message(&digest));
        let result = verdict(&fixture, "v1");
        assert_eq!(result["status"], "not_released", "{label}: {result}");
        let found = reasons(&result);
        assert!(
            found.contains(&"snapshot_path_present_at_baseline".to_owned()),
            "{label}: {result}"
        );
        // A modified file is not reported as added.
        assert!(
            found.contains(&"release_commit_snapshot_not_added".to_owned()),
            "{label}: {result}"
        );
    }
}

#[test]
#[trace("FR-047-AC-7")]
fn tc_403_a_record_missing_at_the_release_commit_is_unreadable_without_an_approval() {
    let fixture = fixture();
    commit_baseline(&fixture, &[]);
    let commit = commit_files(&fixture, &[(SNAPSHOT_PATH, "{}\n")], "snapshot only");
    sign(&fixture, "a", "v1", &commit, &message("git-blob:unknown"));
    let result = verdict(&fixture, "v1");
    assert_eq!(result["status"], "not_released", "{result}");
    assert_eq!(reasons(&result), ["record_unreadable"]);
    assert!(result.get("approval").is_none(), "{result}");
}

#[test]
#[trace("FR-047-AC-7")]
fn tc_404_an_invalid_record_or_one_outside_the_closed_schema_is_invalid_without_an_approval() {
    let fixture = fixture();
    let baseline = commit_baseline(&fixture, &[]);
    let valid = record_text(&baseline, SNAPSHOT_PATH, ALICE);
    let cases = [
        (
            "extra member",
            valid.replace("---\n\nThe", "extra: 1\n---\n\nThe"),
        ),
        ("no frontmatter", "The release record.\n".to_owned()),
        ("wrong type", valid.replace("type: Release", "type: Other")),
        (
            "baseline member",
            valid.replace(
                &format!("baseline_commit: \"{baseline}\"\n"),
                &format!("baseline:\n  path: baseline.md\n  commit: \"{baseline}\"\n"),
            ),
        ),
        ("bad id", valid.replace("id: REL-1", "id: X-1")),
        (
            "empty owner",
            valid.replace(&format!("decision_owner: {ALICE}"), "decision_owner: \"\""),
        ),
        ("short commit", valid.replace(&baseline, "abc123")),
        (
            "missing snapshot_path",
            valid.replace(&format!("snapshot_path: {SNAPSHOT_PATH}\n"), ""),
        ),
    ];
    for (label, record) in cases {
        let mut release = Release::standard(&baseline);
        release.record = record;
        let commit = release.commit(&fixture);
        let digest = digest_at(&fixture, &commit);
        let tag = format!("v-{}", label.replace(' ', "-"));
        sign(&fixture, "a", &tag, &commit, &message(&digest));
        let result = verdict(&fixture, &tag);
        assert_eq!(result["status"], "not_released", "{label}: {result}");
        assert_eq!(reasons(&result), ["record_invalid"], "{label}: {result}");
        assert!(result.get("approval").is_none(), "{label}: {result}");
    }
}

#[test]
#[trace("FR-051-AC-4")]
fn tc_405_a_snapshot_path_that_breaks_the_path_rules_or_equals_the_record_is_invalid() {
    let fixture = fixture();
    let baseline = commit_baseline(&fixture, &[]);
    let cases = [
        ("the record path", RECORD_PATH.to_owned()),
        ("absolute", "/etc/snapshot".to_owned()),
        ("dot dot", "../snapshot".to_owned()),
        ("glob", "release/*.json".to_owned()),
        ("control character", "\"release/\\u0007x\"".to_owned()),
        ("leading space", "\"release/ x\"".to_owned()),
    ];
    for (label, snapshot_path) in cases {
        let mut release = Release::standard(&baseline);
        release.record = record_text(&baseline, &snapshot_path, ALICE);
        release.snapshot = None;
        let commit = release.commit(&fixture);
        let digest = digest_at(&fixture, &commit);
        let tag = format!("v-{}", label.replace(' ', "-"));
        sign(&fixture, "a", &tag, &commit, &message(&digest));
        let result = verdict(&fixture, &tag);
        assert_eq!(reasons(&result), ["record_invalid"], "{label}: {result}");
        assert!(result.get("approval").is_none(), "{label}: {result}");
    }
}

#[test]
#[trace("FR-047-AC-8")]
fn tc_406_a_record_edited_in_the_working_tree_after_tagging_does_not_change_the_verdict() {
    let fixture = fixture();
    standard(&fixture);
    let before = verdict(&fixture, "v1");
    assert_eq!(before["status"], "released", "{before}");
    let record = fixture.repo().join(RECORD_PATH);
    fs::write(&record, "---\nnot a record any more\n---\n").expect("edit");
    assert_eq!(
        without_generated_at(&verdict(&fixture, "v1")),
        without_generated_at(&before),
        "editing the working tree preserves the release verdict from the tagged commit"
    );
    fs::remove_file(&record).expect("remove");
    assert_eq!(
        without_generated_at(&verdict(&fixture, "v1")),
        without_generated_at(&before),
        "removing the working-tree record preserves the release verdict from the tagged commit"
    );
}

#[test]
#[trace("FR-047-AC-9")]
fn tc_407_a_signed_commit_or_a_note_carrying_the_trailers_is_never_released() {
    let fixture = fixture();
    let baseline = commit_baseline(&fixture, &[]);
    let release = Release::standard(&baseline);
    let record_commit = release.commit(&fixture);
    let digest = digest_at(&fixture, &record_commit);
    let repo = fixture.repo();
    // A signed commit whose message carries the trailers.
    let public = fixture.public("a");
    let key = public.to_str().expect("utf-8");
    git(
        &repo,
        Some(key),
        &[
            "commit",
            "-q",
            "-S",
            "--allow-empty",
            "-m",
            &message(&digest),
        ],
    );
    git(&repo, None, &["branch", "signed-commit"]);
    // A note on the release commit carrying the trailers.
    git(
        &repo,
        None,
        &["notes", "add", "-m", &message(&digest), &record_commit],
    );
    for name in ["signed-commit", &record_commit] {
        let result = verdict(&fixture, name);
        assert_eq!(result["status"], "not_released", "{name}: {result}");
        // FR-041 never approves a commit: it is not an annotated tag object.
        assert_ne!(result["approval"]["status"], "approved", "{name}: {result}");
        assert!(!reasons(&result).is_empty(), "{name}: {result}");
    }
    let note_ref = verdict(&fixture, "refs/notes/commits");
    assert_eq!(note_ref["status"], "not_released", "{note_ref}");
    // A merge commit whose message carries the trailers, named as the tag.
    let merged = self::fixture();
    let (_, merge) = merge_release(&merged);
    let merge_digest = digest_at(&merged, &merge);
    git(
        &merged.repo(),
        None,
        &["commit", "-q", "--amend", "-m", &message(&merge_digest)],
    );
    let result = verdict(&merged, "main");
    assert_eq!(result["status"], "not_released", "{result}");
    assert_ne!(result["approval"]["status"], "approved", "{result}");
    assert!(
        reasons(&result).contains(&"release_commit_not_child_of_baseline".to_owned()),
        "{result}"
    );
}

#[test]
#[trace("FR-047-AC-13")]
fn tc_423_a_replace_ref_cannot_change_the_record_read_under_a_valid_signature() {
    let fixture = fixture();
    let (baseline, release) = standard(&fixture);
    let repo = fixture.repo();
    let record_id = git(
        &repo,
        None,
        &["rev-parse", &format!("{release}:{RECORD_PATH}")],
    );
    let mut forged = Release::standard(&baseline).record;
    forged = forged.replace("minor cosmetic defect", "FORGED critical defect waived");
    let forged_id = String::from_utf8(run_program(
        "git",
        &repo,
        &["hash-object", "-w", "--stdin"],
        Some(forged.as_bytes()),
    ))
    .expect("utf-8");
    git(&repo, None, &["replace", &record_id, forged_id.trim()]);
    assert_ne!(git(&repo, None, &["for-each-ref", "refs/replace"]), "");
    let result = verdict(&fixture, "v1");
    assert_eq!(result["status"], "released", "{result}");
    assert_eq!(
        result["accepted_anomalies"],
        json!(["minor cosmetic defect"])
    );
}

#[test]
#[trace("FR-047-AC-13")]
fn tc_424_a_graft_or_replace_graft_cannot_turn_a_merge_release_into_a_child() {
    let fixture = fixture();
    let (baseline, commit) = merge_release(&fixture);
    let digest = digest_at(&fixture, &commit);
    sign(&fixture, "a", "v1", &commit, &message(&digest));
    let repo = fixture.repo();
    git(&repo, None, &["replace", "--graft", &commit, &baseline]);
    let replaced = verdict(&fixture, "v1");
    assert_not_released(&replaced, &["release_commit_not_child_of_baseline"]);
    git(&repo, None, &["replace", "-d", &commit]);
    fs::write(
        repo.join(".git/info/grafts"),
        format!("{commit} {baseline}\n"),
    )
    .expect("grafts");
    let grafted = verdict(&fixture, "v1");
    assert_not_released(&grafted, &["release_commit_not_child_of_baseline"]);
}

#[test]
#[trace("FR-047-AC-13")]
fn tc_425_a_git_that_fails_is_a_machine_error_and_never_a_reason() {
    let fixture = fixture();
    standard(&fixture);
    let shim = fixture.root().join("shim-bin");
    fs::create_dir(&shim).expect("shim dir");
    fs::write(shim.join("git"), "#!/bin/sh\nexit 3\n").expect("shim");
    fs::set_permissions(shim.join("git"), fs::Permissions::from_mode(0o755)).expect("mode");
    let body = request(&fixture, "v1");
    for path in [Some(shim.as_path()), None] {
        let mut body = body.clone();
        if path.is_none() {
            // A directory that is not a repository: git exits 128.
            body["repository"] = json!(fixture.root().display().to_string());
        }
        let output = run_command("release-verify", body.to_string().as_bytes(), path);
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        let error: Value = serde_json::from_slice(&output.stdout).expect("error json");
        assert_eq!(error["code"], "release_verify_git_failed", "{error}");
    }
    // A tag that names nothing is not a git failure: the record cannot be read.
    let missing = verdict(&fixture, "no-such-tag");
    assert_eq!(reasons(&missing), ["record_unreadable"], "{missing}");
    assert!(missing.get("approval").is_none());
}

#[test]
#[cfg_attr(
    target_os = "macos",
    ignore = "requires creating a non-UTF-8 repository path; macOS filesystem APIs reject it"
)]
#[trace("FR-047-AC-6")]
fn tc_426_a_non_utf8_path_is_not_mistaken_for_the_snapshot_path() {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
    let fixture = fixture();
    let baseline = commit_baseline(&fixture, &[]);
    // The snapshot path holds U+FFFD, which is what a lossy decode of 0xFF gives.
    let snapshot_path = "release/\u{fffd}.json";
    let mut release = Release::standard(&baseline);
    release.record = record_text(&baseline, snapshot_path, ALICE);
    let repo = fixture.repo();
    fs::create_dir_all(repo.join("release")).expect("directory");
    fs::write(repo.join(RECORD_PATH), &release.record).expect("record");
    fs::write(repo.join(OsStr::from_bytes(b"release/\xff.json")), "{}\n").expect("odd path");
    git(&repo, None, &["add", "release"]);
    git(&repo, None, &["commit", "-q", "-m", "release"]);
    let commit = head(&fixture);
    let digest = digest_at(&fixture, &commit);
    sign(&fixture, "a", "v1", &commit, &message(&digest));
    let result = verdict(&fixture, "v1");
    assert_not_released(
        &result,
        &[
            "release_commit_changes_other_paths",
            "release_commit_snapshot_not_added",
        ],
    );
}

#[test]
#[trace("FR-047-AC-10", "FR-047-AC-17", "FR-097-AC-4")]
fn tc_408_the_approval_member_equals_the_approval_verify_output() {
    let fixture = fixture();
    let (_, release) = standard(&fixture);
    let digest = digest_at(&fixture, &release);
    // With no policy, and with one that gives both kinds the same rule, the
    // two commands differ only in the kind they name and in their instants.
    let compare = |status: &str| {
        let result = verdict(&fixture, "v1");
        let approval = json!({
            "protocol": "engineering-assurance.approval-verify-request/v1",
            "repository": fixture.repo().display().to_string(),
            "tag": "v1",
            "record_id": "REL-1",
            "record_digest": digest,
            "allowed_signers": fixture.allowed().display().to_string(),
        });
        let output = run_command("approval-verify", approval.to_string().as_bytes(), None);
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        let mut expected: Value = serde_json::from_slice(&output.stdout).expect("json");
        let mut embedded = result["approval"].clone();
        assert_eq!(embedded["generated_at"], result["generated_at"]);
        assert_eq!(embedded["signature"]["status"], status, "{embedded}");
        assert_eq!(embedded["signature"]["grading"]["kind"], "release");
        assert_eq!(expected["signature"]["grading"]["kind"], "change_approval");
        for side in [&mut embedded, &mut expected] {
            side.as_object_mut()
                .expect("approval result")
                .remove("generated_at");
            let mut signature = without_instant(side["signature"].take());
            let grading = signature["grading"].as_object_mut().expect("grading");
            grading.remove("kind");
            grading.remove("rule");
            side["signature"] = signature;
        }
        assert_eq!(embedded, expected);
    };
    compare("signed_valid");
    verifier_marker::strict_kinds_policy(&fixture.allowed(), &["release", "change_approval"]);
    compare("below_policy");
}

#[test]
#[trace("FR-047-AC-10", "FR-047-AC-27", "FR-053-AC-2")]
fn tc_409_invalid_requests_are_machine_errors_and_never_start_git() {
    let fixture = fixture();
    standard(&fixture);
    let marker = fixture.root().join("git-was-started");
    let shim = fixture.root().join("shim-bin");
    fs::create_dir(&shim).expect("shim dir");
    fs::write(
        shim.join("git"),
        format!("#!/bin/sh\n: > '{}'\nexit 1\n", marker.display()),
    )
    .expect("shim");
    fs::set_permissions(shim.join("git"), fs::Permissions::from_mode(0o755)).expect("mode");
    let mutations: Vec<(&str, Value)> = vec![
        ("unknown member", json!({"extra": 1})),
        ("attestation member", json!({"attestation": "/tmp/a.json"})),
        ("protocol", json!({"protocol": "wrong"})),
        ("relative repository", json!({"repository": "repo"})),
        ("relative signers", json!({"allowed_signers": "signers"})),
        ("dash tag", json!({"tag": "--help"})),
        ("tag space", json!({"tag": "v 1"})),
        ("dash record path", json!({"record_path": "-release.md"})),
        (
            "absolute record path",
            json!({"record_path": "/release.md"}),
        ),
        (
            "dot dot record path",
            json!({"record_path": "../release.md"}),
        ),
        ("glob record path", json!({"record_path": "release/*.md"})),
        ("gitsign empty", json!({"gitsign": {}})),
        (
            "signer question in words",
            json!({"require_current_signer": "yes"}),
        ),
        (
            "no seconds",
            json!({"require_current_signer": true, "current_signer_for_seconds": 0}),
        ),
        (
            "more than a day",
            json!({"require_current_signer": true, "current_signer_for_seconds": 86401}),
        ),
        (
            "seconds without the signer question",
            json!({"current_signer_for_seconds": 3600}),
        ),
        ("no meanings", json!({"approving_meanings": null})),
        ("empty meanings", json!({"approving_meanings": []})),
        ("blank meaning", json!({"approving_meanings": [" "]})),
        ("other meanings", json!({"approving_meanings": {"a": 1}})),
        (
            "meanings outside a commit",
            json!({"approving_meanings": "/release-meanings.json"}),
        ),
    ];
    for (label, mutation) in mutations {
        let mut body = request(&fixture, "v1");
        for (key, value) in mutation.as_object().expect("object") {
            body[key] = value.clone();
        }
        let output = run_command("release-verify", body.to_string().as_bytes(), Some(&shim));
        assert_eq!(output.status.code(), Some(2), "{label}: {output:?}");
        let error: Value = serde_json::from_slice(&output.stdout).expect("error json");
        assert_eq!(error["protocol"], "engineering-assurance.error/v1");
        assert_eq!(error["capability"], "release-verify");
        assert_eq!(error["code"], "release_verify_request_invalid", "{label}");
    }
    let output = run_command("release-verify", b"{not json", Some(&shim));
    assert_eq!(output.status.code(), Some(2));
    let error: Value = serde_json::from_slice(&output.stdout).expect("error json");
    assert_eq!(error["code"], "release_verify_request_unreadable");
    let mut body = request(&fixture, "v1");
    body["allowed_signers"] = json!(fixture.root().join("missing").display().to_string());
    let output = run_command("release-verify", body.to_string().as_bytes(), Some(&shim));
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let error: Value = serde_json::from_slice(&output.stdout).expect("error json");
    assert_eq!(error["code"], "release_verify_allowed_signers_invalid");
    assert!(!marker.exists(), "a refused request must not start git");

    // The same request with usable values of both new members gets to git.
    let mut body = request(&fixture, "v1");
    body["require_current_signer"] = json!(true);
    body["approving_meanings"] = json!(["approved for release"]);
    run_command("release-verify", body.to_string().as_bytes(), Some(&shim));
    assert!(marker.exists(), "a valid request must start git");
}

#[test]
#[trace("FR-053-AC-1")]
fn tc_410_attestation_files_neither_make_nor_unmake_a_release() {
    let fixture = fixture();
    let (_, release) = standard(&fixture);
    let without = verdict(&fixture, "v1");
    assert_eq!(without["status"], "released", "{without}");
    // Attestation files in the working tree and in a later commit change nothing.
    fs::write(
        fixture.repo().join("release/attestation.json"),
        "{\"verdict\":\"approved\"}\n",
    )
    .expect("working tree attestation");
    commit_files(
        &fixture,
        &[("release/attestation-2.json", "{\"verdict\":\"approved\"}\n")],
        "attestation",
    );
    assert_eq!(
        without_generated_at(&verdict(&fixture, "v1")),
        without_generated_at(&without),
        "attestation files do not change the release verdict"
    );
    // The same release commit under an unsigned tag is never released.
    let digest = digest_at(&fixture, &release);
    git(
        &fixture.repo(),
        None,
        &["tag", "-a", "-m", &message(&digest), "v-unsigned", &release],
    );
    let result = verdict(&fixture, "v-unsigned");
    assert_not_released(&result, &["unsigned"]);
}

#[test]
#[trace("FR-066-AC-4")]
fn tc_533_release_verdict_is_identical_with_the_four_attestation_files_present_or_removed() {
    let fixture = fixture();
    standard(&fixture);
    let baseline = verdict(&fixture, "v1");
    assert_eq!(baseline["status"], "released", "{baseline}");

    let statements = [
        "provenance.json",
        "sbom.cdx.json",
        "test-result.json",
        "verification-summary.json",
    ];
    let attestations = fixture.repo().join("attestations");
    fs::create_dir_all(&attestations).expect("attestation directory");
    for (index, name) in statements.iter().enumerate() {
        fs::write(
            attestations.join(name),
            format!("{{\"statement\":{index}}}\n"),
        )
        .expect("attestation statement fixture");
    }
    assert_eq!(
        without_generated_at(&verdict(&fixture, "v1")),
        without_generated_at(&baseline),
        "the four attestation files do not change the release verdict"
    );

    fs::remove_dir_all(&attestations).expect("remove attestation statements");
    assert_eq!(
        without_generated_at(&verdict(&fixture, "v1")),
        without_generated_at(&baseline),
        "removing the four attestation files does not change the release verdict"
    );
}

#[test]
#[trace("FR-065-AC-2")]
fn release_verify_refuses_an_approval_statement_request_member() {
    let fixture = fixture();
    let mut body = request(&fixture, "v1");
    body["approval_statement"] = json!({"predicate": {"meaning": "reviewed"}});
    let output = run_command("release-verify", body.to_string().as_bytes(), None);
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let error: Value = serde_json::from_slice(&output.stdout).expect("error json");
    assert_eq!(error["code"], "release_verify_request_invalid");
}

#[test]
#[trace("FR-065-AC-1")]
fn an_approval_statement_cannot_release_an_unsigned_tag() {
    let with_statement = fixture();
    git(
        &with_statement.repo(),
        None,
        &["commit", "--allow-empty", "-q", "-m", "seed"],
    );
    let initial_commit = head(&with_statement);
    let approval_statement = verified_approval_statement_fixture(&initial_commit);
    let baseline = commit_baseline(
        &with_statement,
        &[("approval/statement.json", &approval_statement)],
    );
    let release = Release::standard(&baseline).commit(&with_statement);
    let digest = digest_at(&with_statement, &release);
    git(
        &with_statement.repo(),
        None,
        &["tag", "-a", "-m", &message(&digest), "v1", &release],
    );
    let unsigned = verdict(&with_statement, "v1");
    assert_not_released(&unsigned, &["unsigned"]);

    // A separate equivalent release with the approval statement removed is
    // accepted only when its release tag has the mapped human signature.
    let without_statement = fixture();
    let (_, _) = standard(&without_statement);
    let signed = verdict(&without_statement, "v1");
    assert_eq!(signed["status"], "released", "{signed}");
    assert_eq!(signed["reasons"], json!([]));
}

#[test]
#[trace("FR-051-AC-5", "FR-051-AC-6")]
fn tc_411_a_snapshot_that_is_not_json_does_not_change_the_verdict_or_the_members() {
    let reference = {
        let fixture = fixture();
        standard(&fixture);
        verdict(&fixture, "v1")
    };
    let fixture = fixture();
    let baseline = commit_baseline(&fixture, &[]);
    let mut release = Release::standard(&baseline);
    release.snapshot = Some("{not json at all\u{0}\n".to_owned());
    let commit = release.commit(&fixture);
    let digest = digest_at(&fixture, &commit);
    sign(&fixture, "a", "v1", &commit, &message(&digest));
    let result = verdict(&fixture, "v1");
    assert_eq!(result["status"], "released", "{result}");
    let members = |value: &Value| -> Vec<String> {
        let mut keys: Vec<String> = value.as_object().expect("object").keys().cloned().collect();
        keys.sort();
        keys
    };
    assert_eq!(members(&result), members(&reference));
    assert_eq!(result["release"]["snapshot_path"], SNAPSHOT_PATH);
    assert_eq!(
        members(&result["release"]),
        ["id", "name", "snapshot_contents", "snapshot_path"]
    );
}

#[test]
#[trace("FR-049-AC-1", "FR-049-AC-2")]
fn tc_412_the_result_is_complete_and_the_same_without_any_other_tool_on_the_path() {
    let fixture = fixture();
    standard(&fixture);
    let with_path = verdict(&fixture, "v1");
    // A path that holds only git and ssh-keygen: no Quoin or Quire executable.
    let bin = fixture.root().join("only-git");
    fs::create_dir(&bin).expect("bin");
    for tool in ["git", "ssh-keygen"] {
        let found = ["/usr/bin", "/bin", "/usr/local/bin"]
            .iter()
            .map(|dir| Path::new(dir).join(tool))
            .find(|candidate| candidate.exists())
            .expect("tool on the machine");
        std::os::unix::fs::symlink(found, bin.join(tool)).expect("symlink");
    }
    let restricted = result_on(&request(&fixture, "v1"), Some(&bin));
    assert_eq!(
        without_generated_at(&restricted),
        without_generated_at(&with_path)
    );
    for member in [
        "status",
        "approver",
        "meaning",
        "signed_at",
        "signed_at_source",
        "baseline_commit",
        "accepted_anomalies",
        "approval",
        "release",
    ] {
        assert!(restricted.get(member).is_some(), "{member}: {restricted}");
    }
}

#[test]
#[trace("FR-047-AC-6", "FR-094-AC-8")]
fn tc_429_a_root_release_commit_is_not_a_child_of_the_baseline() {
    let fixture = fixture();
    let baseline = commit_baseline(&fixture, &[]);
    let repo = fixture.repo();
    // A release commit with no parent that holds the record and the snapshot.
    git(&repo, None, &["checkout", "-q", "--orphan", "root-release"]);
    git(&repo, None, &["rm", "-q", "-r", "-f", "--", "."]);
    let release = Release::standard(&baseline).commit(&fixture);
    assert_eq!(
        git(&repo, None, &["rev-list", "--parents", "-n", "1", &release]),
        release
    );
    let digest = digest_at(&fixture, &release);
    sign(&fixture, "a", "v1", &release, &message(&digest));
    let result = verdict(&fixture, "v1");
    assert_not_released(&result, &["release_commit_not_child_of_baseline"]);
}

#[test]
#[trace("FR-047-AC-6")]
fn tc_430_a_record_that_names_another_commit_than_the_parent_is_not_released() {
    let fixture = fixture();
    let first = commit_baseline(&fixture, &[]);
    // The base moved after the decision was presented at `first`.
    commit_files(&fixture, &[("moved.txt", "the base moved\n")], "moved");
    let release = Release::standard(&first).commit(&fixture);
    let digest = digest_at(&fixture, &release);
    sign(&fixture, "a", "v1", &release, &message(&digest));
    let result = verdict(&fixture, "v1");
    assert_not_released(&result, &["release_commit_not_child_of_baseline"]);
    assert_eq!(result["approval"]["status"], "approved");
    assert!(result.get("baseline_commit").is_none(), "{result}");
}

#[test]
#[trace("FR-047-AC-18")]
fn tc_431_a_shallow_clone_is_refused_and_a_full_clone_is_judged() {
    let fixture = fixture();
    standard(&fixture);
    let source = format!("file://{}", fixture.repo().display());
    let shallow = fixture.root().join("shallow");
    let full = fixture.root().join("full");
    for (directory, depth) in [(&shallow, Some("--depth=1")), (&full, None)] {
        let mut arguments = vec!["clone", "-q"];
        arguments.extend(depth);
        arguments.extend([source.as_str(), directory.to_str().expect("utf-8")]);
        run_program("git", fixture.root(), &arguments, None);
    }
    let mut body = request(&fixture, "v1");
    body["repository"] = json!(shallow.display().to_string());
    let output = run_command("release-verify", body.to_string().as_bytes(), None);
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let error: Value = serde_json::from_slice(&output.stdout).expect("error json");
    assert_eq!(
        error["code"], "release_verify_repository_shallow",
        "{error}"
    );
    assert!(error.get("status").is_none(), "{error}");
    body["repository"] = json!(full.display().to_string());
    let result = result_on(&body, None);
    assert_eq!(result["status"], "released", "{result}");
}

/// Commits `entries` as `registry.json` in a root commit that branch `registry`
/// names, without touching HEAD or the working tree. Returns the commit id.
fn commit_registry(fixture: &Fixture, content: &str) -> String {
    let repo = fixture.repo();
    let blob = run_program(
        "git",
        &repo,
        &["hash-object", "-t", "blob", "-w", "--stdin"],
        Some(content.as_bytes()),
    );
    let blob = String::from_utf8(blob).expect("utf-8").trim().to_owned();
    let tree = run_program(
        "git",
        &repo,
        &["mktree"],
        Some(format!("100644 blob {blob}\tregistry.json\n").as_bytes()),
    );
    let tree = String::from_utf8(tree).expect("utf-8").trim().to_owned();
    let commit = git(&repo, None, &["commit-tree", &tree, "-m", "registry"]);
    git(&repo, None, &["update-ref", "refs/heads/registry", &commit]);
    commit
}

#[test]
#[trace("FR-047-AC-14")]
fn tc_1048_the_gitsign_inputs_are_refused_with_the_release_codes() {
    let fixture = fixture();
    standard(&fixture);
    let identity = "carol@example.test";
    let issuer = "https://issuer.example.test";
    let registry_commit = commit_registry(
        &fixture,
        &json!({
            "protocol": "engineering-assurance.gitsign-identity-registry/v1",
            "entries": [{
                "certificate_identity": identity,
                "certificate_oidc_issuer": issuer,
                "principal": "Carol Example",
            }],
        })
        .to_string(),
    );
    let mut with_registry = request(&fixture, "v1");
    with_registry["gitsign"] = json!({
        "certificate_identity": identity,
        "certificate_oidc_issuer": issuer,
    });
    with_registry["identity_registry"] = json!("registry:registry.json");
    let code = |body: &Value, path: Option<&Path>| {
        let output = run_command("release-verify", body.to_string().as_bytes(), path);
        assert_eq!(output.status.code(), Some(2), "{body}: {output:?}");
        let error: Value = serde_json::from_slice(&output.stdout).expect("error json");
        assert_eq!(error["capability"], "release-verify");
        error["code"].clone()
    };

    // A principal in a request that otherwise validates.
    let mut principal = with_registry.clone();
    principal["gitsign"]["principal"] = json!("Mallory");
    assert_eq!(
        code(&principal, None),
        "release_verify_gitsign_principal_refused"
    );

    // An unusable registry: an unresolvable revision and a content error.
    let mut unresolved = with_registry.clone();
    unresolved["identity_registry"] = json!("no-such-branch:registry.json");
    assert_eq!(
        code(&unresolved, None),
        "release_verify_identity_registry_invalid"
    );
    let mut missing_path = with_registry.clone();
    missing_path["identity_registry"] = json!("registry:absent.json");
    assert_eq!(
        code(&missing_path, None),
        "release_verify_identity_registry_invalid"
    );

    // A git that fails while the registry is read is `release_verify_git_failed`,
    // never the registry code.
    let shim = fixture.root().join("shim-bin");
    fs::create_dir(&shim).expect("shim dir");
    fs::write(shim.join("git"), "#!/bin/sh\nexit 3\n").expect("shim");
    fs::set_permissions(shim.join("git"), fs::Permissions::from_mode(0o755)).expect("mode");
    assert_eq!(
        code(&with_registry, Some(&shim)),
        "release_verify_git_failed"
    );

    // A usable registry on an SSH-signed release leaves the verdict unchanged
    // and echoes the registry and its commit in the approval trust.
    let released = result_on(&with_registry, None);
    assert_eq!(released["status"], "released", "{released}");
    let trust = &released["approval"]["trust"];
    assert_eq!(trust["identity_registry"], "registry:registry.json");
    assert_eq!(trust["identity_registry_commit"], registry_commit);
}

#[test]
#[trace("FR-109-AC-6")]
fn a_removed_signer_cannot_use_a_backdated_claim_against_the_current_policy() {
    const POLICY: &str = ".engineering-assurance/allowed_signers";
    let fixture = fixture();
    fs::create_dir_all(fixture.repo().join(".engineering-assurance")).expect("policy directory");
    let signers = fs::read_to_string(fixture.allowed()).expect("signers");
    let earlier = commit_baseline(&fixture, &[(POLICY, &signers)]);
    let first = Release::standard(&earlier).commit(&fixture);
    sign(
        &fixture,
        "a",
        "early",
        &first,
        &message(&digest_at(&fixture, &first)),
    );

    git(
        &fixture.repo(),
        None,
        &["switch", "-c", "protected", &earlier],
    );
    let remaining = signers
        .lines()
        .filter(|line| !line.starts_with(ALICE))
        .collect::<Vec<_>>()
        .join("\n");
    let current = commit_files(&fixture, &[(POLICY, &remaining)], "remove earlier signer");
    let next = Release::standard(&current).commit(&fixture);
    sign_at(
        &fixture,
        &fixture.public("a"),
        "2000-01-01T00:00:00Z",
        "later",
        &next,
        &message(&digest_at(&fixture, &next)),
    );

    let mut live = request(&fixture, "later");
    live["allowed_signers"] = json!(format!("{current}:{POLICY}"));
    let refused = result_on(&live, None);
    assert_eq!(refused["status"], "not_released", "{refused}");
    assert_eq!(
        refused["approval"]["status"], "untrusted_signer",
        "{refused}"
    );
    assert_eq!(refused["trust"]["allowed_signers_commit"], current);

    let mut historical = request(&fixture, "early");
    historical["allowed_signers"] = json!(format!("{earlier}:{POLICY}"));
    let replayed = result_on(&historical, None);
    assert_eq!(replayed["status"], "released", "{replayed}");
    assert_eq!(replayed["trust"]["allowed_signers_commit"], earlier);
}

#[test]
#[trace("FR-109-AC-11")]
fn an_earlier_release_stays_verifiable_after_its_signer_has_expired() {
    if !git_judges_at_claimed_date() {
        return;
    }
    let fixture = fixture();
    let baseline = commit_baseline(&fixture, &[]);
    signed_in_2019(&fixture, &baseline, &fixture.public("a"));
    fs::write(
        fixture.allowed(),
        limited_alice(&fixture, "valid-before=\"20200101Z\""),
    )
    .expect("expired mapping");
    let verified = result_on(&request(&fixture, "v1"), None);
    assert_eq!(verified["status"], "released", "{verified}");
    assert_eq!(verified["signed_at"], SIGNED_IN_2019, "{verified}");
    assert_eq!(verified["trusted_at_missing"], "ssh_signature");
}

const SIGNED_IN_2019: &str = "2019-06-01T12:00:00Z";
const SECONDS_IN_2019: u64 = 1_559_390_400;

/// Commits the standard release and signs it as `v1` with a date in 2019.
fn signed_in_2019(fixture: &Fixture, baseline: &str, key: &Path) {
    let release = Release::standard(baseline).commit(fixture);
    let decision = message(&digest_at(fixture, &release));
    sign_at(fixture, key, SIGNED_IN_2019, "v1", &release, &decision);
}

/// The entry of alice for the key `a` with `options`.
fn limited_alice(fixture: &Fixture, options: &str) -> String {
    let public = fs::read_to_string(fixture.public("a")).expect("key");
    format!("{ALICE} {options} {public}")
}

/// The verdict on `v1` for a caller that issues on the result.
fn verdict_for_issuance(fixture: &Fixture) -> Value {
    let mut asked = request(fixture, "v1");
    asked["require_current_signer"] = json!(true);
    result_on(&asked, None)
}

#[test]
#[trace("FR-047-AC-27")]
fn a_release_to_issue_needs_a_signer_whose_entry_is_valid_now() {
    if !git_judges_at_claimed_date() {
        return;
    }
    let fixture = fixture();
    let baseline = commit_baseline(&fixture, &[]);
    signed_in_2019(&fixture, &baseline, &fixture.public("a"));
    for (options, current) in [
        ("valid-before=\"20200101Z\"", false),
        ("valid-before=\"20900101Z\"", true),
        ("", true),
    ] {
        fs::write(fixture.allowed(), limited_alice(&fixture, options)).expect("signers");
        let mut unasked = request(&fixture, "v1");
        assert_eq!(result_on(&unasked, None)["status"], "released", "{options}");
        unasked["require_current_signer"] = json!(false);
        assert_eq!(result_on(&unasked, None)["status"], "released", "{options}");
        let result = verdict_for_issuance(&fixture);
        if current {
            assert_eq!(result["status"], "released", "{options}: {result}");
        } else {
            assert_not_released(&result, &["signer_not_current"]);
            assert_eq!(result["approval"]["status"], "approved", "{result}");
        }
    }
}

#[test]
#[trace("FR-047-AC-27")]
fn a_release_to_issue_needs_a_certificate_that_is_valid_now() {
    if !git_judges_at_claimed_date() {
        return;
    }
    for (validity, current) in [("20190101:20200101", false), ("20190101:20900101", true)] {
        let fixture = fixture();
        // The key `m` is the certificate authority that certifies the key `a`.
        run_program(
            "ssh-keygen",
            fixture.root(),
            &[
                "-q", "-s", "m", "-I", "a", "-n", ALICE, "-V", validity, "a.pub",
            ],
            None,
        );
        let authority = fs::read_to_string(fixture.public("m")).expect("authority");
        fs::write(
            fixture.allowed(),
            format!("{ALICE} cert-authority {authority}"),
        )
        .expect("signers");
        let baseline = commit_baseline(&fixture, &[]);
        signed_in_2019(&fixture, &baseline, &fixture.public("a-cert"));
        assert_eq!(verdict(&fixture, "v1")["status"], "released", "{validity}");
        let result = verdict_for_issuance(&fixture);
        if current {
            assert_eq!(result["status"], "released", "{validity}: {result}");
        } else {
            assert_not_released(&result, &["signer_not_current"]);
        }
    }
}

#[test]
#[trace("FR-047-AC-30")]
fn a_release_to_issue_needs_a_second_key_that_is_valid_now() {
    let fixture = fixture();
    let baseline = commit_baseline(&fixture, &[]);
    let release = Release::standard(&baseline).commit(&fixture);
    second::generate(fixture.root(), "companion", "ed25519");
    second::dual_tag_at(
        &fixture.repo(),
        ("v1", &release),
        (&fixture.root().join("a"), &fixture.root().join("companion")),
        &format!("{}\n", message(&digest_at(&fixture, &release))),
        SECONDS_IN_2019,
    );
    for (limit, current) in [
        ("valid-before=\"20200101Z\"", false),
        ("valid-before=\"20900101Z\"", true),
        ("", true),
    ] {
        let companion = second::limited_line(ALICE, fixture.root(), "companion", limit);
        let signers = format!("{}{companion}", limited_alice(&fixture, ""));
        fs::write(fixture.allowed(), signers).expect("signers");
        let evidence = verdict(&fixture, "v1");
        assert_eq!(evidence["status"], "released", "{limit}: {evidence}");
        let result = verdict_for_issuance(&fixture);
        if current {
            assert_eq!(result["status"], "released", "{limit}: {result}");
        } else {
            assert_not_released(&result, &["signer_not_current"]);
        }
    }
}

/// The verdict on `v1` for a caller whose later steps issue within an hour.
fn verdict_for_an_hour(fixture: &Fixture) -> Value {
    let mut asked = request(fixture, "v1");
    asked["require_current_signer"] = json!(true);
    asked["current_signer_for_seconds"] = json!(3600);
    result_on(&asked, None)
}

/// Asserts what a caller learns about a signer who is valid now and, when
/// `lasts`, in an hour too.
fn assert_lasts_an_hour(fixture: &Fixture, lasts: bool, label: &str) {
    let now = verdict_for_issuance(fixture);
    assert_eq!(now["status"], "released", "{label}: {now}");
    assert!(now.get("signer_current_until").is_none(), "{label}: {now}");
    let result = verdict_for_an_hour(fixture);
    if !lasts {
        assert_not_released(&result, &["signer_expires_soon"]);
        assert!(result.get("signer_current_until").is_none(), "{result}");
        return;
    }
    assert_eq!(result["status"], "released", "{label}: {result}");
    let instant = |name: &str| {
        let text = result[name].as_str().expect(name);
        let format = &time::format_description::well_known::Rfc3339;
        time::OffsetDateTime::parse(text, format).expect(name)
    };
    assert_eq!(
        instant("signer_current_until") - instant("generated_at"),
        time::Duration::hours(1),
        "{label}: {result}"
    );
}

#[test]
#[trace("FR-047-AC-33")]
fn a_later_issuing_step_needs_keys_that_are_valid_until_then() {
    let fixture = fixture();
    let baseline = commit_baseline(&fixture, &[]);
    let release = Release::standard(&baseline).commit(&fixture);
    second::generate(fixture.root(), "companion", "ed25519");
    second::dual_tag_at(
        &fixture.repo(),
        ("v1", &release),
        (&fixture.root().join("a"), &fixture.root().join("companion")),
        &format!("{}\n", message(&digest_at(&fixture, &release))),
        SECONDS_IN_2019,
    );
    let until = |minutes| format!("valid-before=\"{}Z\"", minutes_from_now(minutes));
    for (first, companion, lasts) in [
        (until(30), String::new(), false),
        (String::new(), until(30), false),
        (until(120), until(120), true),
        (String::new(), String::new(), true),
    ] {
        let companion = second::limited_line(ALICE, fixture.root(), "companion", &companion);
        let signers = format!("{}{companion}", limited_alice(&fixture, &first));
        fs::write(fixture.allowed(), &signers).expect("signers");
        assert_lasts_an_hour(&fixture, lasts, &signers);
    }
}

#[test]
#[trace("FR-047-AC-33")]
fn a_later_issuing_step_needs_a_certificate_that_is_valid_until_then() {
    for (validity, lasts) in [("-1h:+30m", false), ("-1h:+2h", true)] {
        let fixture = fixture();
        // The key `m` is the certificate authority that certifies the key `a`.
        run_program(
            "ssh-keygen",
            fixture.root(),
            &[
                "-q", "-s", "m", "-I", "a", "-n", ALICE, "-V", validity, "a.pub",
            ],
            None,
        );
        let authority = fs::read_to_string(fixture.public("m")).expect("authority");
        fs::write(
            fixture.allowed(),
            format!("{ALICE} cert-authority {authority}"),
        )
        .expect("signers");
        let baseline = commit_baseline(&fixture, &[]);
        let release = Release::standard(&baseline).commit(&fixture);
        let decision = message(&digest_at(&fixture, &release));
        sign(&fixture, "a-cert", "v1", &release, &decision);
        assert_lasts_an_hour(&fixture, lasts, validity);
    }
}

#[test]
#[trace("FR-047-AC-31")]
fn a_check_that_ends_without_an_answer_says_nothing_about_the_key() {
    if !git_judges_at_claimed_date() {
        return;
    }
    let fixture = fixture();
    let baseline = commit_baseline(&fixture, &[]);
    signed_in_2019(&fixture, &baseline, &fixture.public("a"));
    let mut asked = request(&fixture, "v1");
    asked["require_current_signer"] = json!(true);
    let whole = keygen_path(&fixture.root().join("whole"), None);
    let released = result_on(&asked, Some(Path::new(&whole)));
    assert_eq!(released["status"], "released", "{released}");
    let faulty = keygen_path(&fixture.root().join("faulty"), Some("20190601120000"));
    let incomplete = result_on(&asked, Some(Path::new(&faulty)));
    assert_not_released(&incomplete, &["signer_check_incomplete"]);
}

#[test]
#[trace("FR-047-AC-31")]
fn a_gitsign_release_tag_has_no_entry_whose_dates_could_be_judged() {
    const ISSUER: &str = "https://issuer.example.test";
    let fixture = fixture();
    standard(&fixture);
    rewrite_tag(&fixture, "v1", |object| {
        let (payload, _) = object.split_once("-----BEGIN ").expect("signature");
        format!("{payload}-----BEGIN SIGNED MESSAGE-----\nAAAA\n-----END SIGNED MESSAGE-----\n")
    });
    let registry = json!({
        "protocol": "engineering-assurance.gitsign-identity-registry/v1",
        "entries": [{
            "certificate_identity": ALICE, "certificate_oidc_issuer": ISSUER, "principal": ALICE,
        }],
    });
    commit_registry(&fixture, &registry.to_string());
    // A stand-in that accepts every signature.
    let bin = fixture.root().join("gitsign-bin");
    fs::create_dir(&bin).expect("stand-in directory");
    fs::write(bin.join("gitsign"), "#!/bin/sh\nexit 0\n").expect("stand-in");
    fs::set_permissions(bin.join("gitsign"), fs::Permissions::from_mode(0o755)).expect("mode");
    let inherited = std::env::var_os("PATH").expect("PATH");
    let path = std::env::join_paths(std::iter::once(bin).chain(std::env::split_paths(&inherited)))
        .expect("PATH");
    let mut asked = request(&fixture, "v1");
    asked["gitsign"] = json!({
        "certificate_identity": ALICE, "certificate_oidc_issuer": ISSUER,
    });
    asked["identity_registry"] = json!("registry:registry.json");
    let released = result_on(&asked, Some(Path::new(&path)));
    assert_eq!(released["status"], "released", "{released}");
    asked["require_current_signer"] = json!(true);
    let result = result_on(&asked, Some(Path::new(&path)));
    assert_not_released(&result, &["gitsign_signer_not_accepted"]);
}

#[test]
#[trace("FR-047-AC-32")]
fn a_refused_signer_is_explained_on_standard_error() {
    let fixture = fixture();
    standard(&fixture);
    let explained = |options: &str| {
        fs::write(fixture.allowed(), limited_alice(&fixture, options)).expect("signers");
        let body = request(&fixture, "v1").to_string();
        let output = run_command("release-verify", body.as_bytes(), None);
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        let result: Value = serde_json::from_slice(&output.stdout).expect("result");
        (result, String::from_utf8(output.stderr).expect("UTF-8"))
    };
    let (result, log) = explained(&format!("valid-before=\"{}Z\"", hours_from_now(-24)));
    assert_not_released(&result, &["untrusted_signer"]);
    assert_eq!(log.lines().count(), 1, "{log}");
    for part in ["untrusted_signer: ", "does not list", "validity dates"] {
        assert!(log.contains(part), "{part}: {log}");
    }
    let (result, log) = explained(&format!("valid-before=\"{}Z\"", hours_from_now(24)));
    assert_eq!(result["status"], "released", "{result}");
    assert_eq!(log, "");
}

#[test]
#[trace("FR-047-AC-15", "FR-047-AC-16")]
fn every_verdict_keeps_the_trust_identity_of_the_run() {
    let fixture = fixture();
    fs::create_dir_all(fixture.repo().join("trust")).expect("trust dir");
    let mapping = fs::read_to_string(fixture.allowed()).expect("mapping");
    let pin_commit = commit_files(&fixture, &[("trust/allowed_signers", &mapping)], "mapping");
    git(&fixture.repo(), None, &["tag", "pin"]);
    standard(&fixture);
    let mut committed = request(&fixture, "v1");
    committed["allowed_signers"] = json!("pin:trust/allowed_signers");

    let released = result_on(&committed, None);
    assert_eq!(released["status"], "released", "{released}");
    let trust = &released["trust"];
    assert_eq!(trust["allowed_signers"], "pin:trust/allowed_signers");
    assert_eq!(trust["allowed_signers_commit"], pin_commit);
    assert_eq!(trust["ea_version"], env!("CARGO_PKG_VERSION"));
    assert!(
        trust["git_version"]
            .as_str()
            .is_some_and(|v| v.starts_with("git version "))
    );
    assert!(
        trust["allowed_signers_sha256"]
            .as_str()
            .is_some_and(|d| d.starts_with("sha256:") && d.len() == 7 + 64)
    );
    assert_eq!(*trust, released["approval"]["trust"]);

    // The claimed time and the absence of a trusted time are both stated.
    assert_eq!(released["signed_at_source"], "tagger_date");
    assert!(released["signed_at"].is_string());
    assert_eq!(released["trusted_at_missing"], "ssh_signature");
    for member in ["trusted_at", "trusted_at_source", "time_skew"] {
        assert!(released.get(member).is_none(), "{member}: {released}");
    }

    // Editing the allowed-signers file changes the digest of a path request and
    // not that of the committed source.
    let by_path_before = verdict(&fixture, "v1");
    fs::write(fixture.allowed(), format!("{mapping}# edited\n")).expect("edit mapping");
    let by_path_after = verdict(&fixture, "v1");
    assert_ne!(
        by_path_before["trust"]["allowed_signers_sha256"],
        by_path_after["trust"]["allowed_signers_sha256"]
    );
    assert!(
        by_path_after["trust"]
            .get("allowed_signers_commit")
            .is_none()
    );
    assert_eq!(result_on(&committed, None)["trust"], released["trust"]);

    // A verdict with no `approval` member still carries the trust.
    let bare = self::fixture();
    commit_baseline(&bare, &[]);
    let early = commit_files(&bare, &[(SNAPSHOT_PATH, "{}\n")], "snapshot only");
    sign(
        &bare,
        "a",
        "v-no-record",
        &early,
        &message("git-blob:unknown"),
    );
    let without = result_on(&request(&bare, "v-no-record"), None);
    assert_eq!(without["status"], "not_released", "{without}");
    assert!(without.get("approval").is_none());
    assert!(without["trust"]["allowed_signers_sha256"].is_string());
    assert_eq!(without["trust"]["ea_version"], env!("CARGO_PKG_VERSION"));
}

#[test]
#[trace("FR-095-AC-6")]
fn enrollment_declaration_and_provenance_agree_on_all_four_routes() {
    use engineering_assurance::signature_verify::{
        AUTHENTICATOR_ENROLLMENT_PROTOCOL, AuthenticatorClass, AuthenticatorEnrollment,
        AuthenticatorEnrollmentEntry, KeyRole, KeyType,
    };
    let fixture = fixture();
    let (_, release) = standard(&fixture);
    let fingerprint_output = run_program(
        "ssh-keygen",
        fixture.root(),
        &["-lf", fixture.public("a").to_str().expect("path")],
        None,
    );
    let fingerprint_text = String::from_utf8(fingerprint_output).expect("fingerprint");
    let fingerprint = fingerprint_text
        .split_whitespace()
        .nth(1)
        .expect("fingerprint");
    let signers = fs::read(fixture.allowed()).expect("signers");
    let enrollment = AuthenticatorEnrollment {
        protocol: AUTHENTICATOR_ENROLLMENT_PROTOCOL.into(),
        allowed_signers_sha256: format!(
            "sha256:{}",
            sigstore_verify::crypto::sha256(&signers).to_hex()
        ),
        entries: vec![AuthenticatorEnrollmentEntry {
            principal: ALICE.into(),
            role: KeyRole::Primary,
            key_type: KeyType::Ed25519,
            key_fingerprint: fingerprint.into(),
            authenticator_class: AuthenticatorClass::YubikeyFido2,
        }],
    };
    let enrollment_bytes = serde_json::to_vec(&enrollment).expect("enrollment");
    let enrollment_digest = format!(
        "sha256:{}",
        sigstore_verify::crypto::sha256(&enrollment_bytes).to_hex()
    );
    fs::write(
        fixture.root().join("allowed_signers.enrollment.json"),
        &enrollment_bytes,
    )
    .expect("metadata");
    let invoke = |subcommand: &str, body: Value| -> Value {
        let output = run_command(subcommand, body.to_string().as_bytes(), None);
        assert!(output.status.success(), "{subcommand}: {output:?}");
        serde_json::from_slice(&output.stdout).expect("result")
    };
    let common = json!({"repository": fixture.repo(), "allowed_signers": fixture.allowed()});
    let mut signature_request = common.clone();
    signature_request["protocol"] = json!("engineering-assurance.signature-verify-request/v1");
    signature_request["revision"] = json!("v1");
    signature_request["kind"] = json!("tag");
    let signature = invoke("signature-verify", signature_request);
    assert_eq!(signature["status"], "signed_valid");
    assert_eq!(signature["authenticator"]["declared"], "yubikey_fido2");
    assert_eq!(signature["gesture"], json!({"evidenced":"none"}));
    let mut approval_request = common.clone();
    approval_request["protocol"] = json!("engineering-assurance.approval-verify-request/v1");
    approval_request["tag"] = json!("v1");
    approval_request["record_id"] = json!("REL-1");
    approval_request["record_digest"] = json!(digest_at(&fixture, &release));
    let approval = invoke("approval-verify", approval_request.clone());
    assert_eq!(approval["status"], "approved", "{approval}");
    let mut trail_request = approval_request;
    trail_request
        .as_object_mut()
        .expect("request")
        .remove("tag");
    trail_request["protocol"] = json!("engineering-assurance.approval-trail-request/v1");
    let trail = invoke("approval-trail", trail_request);
    let released = verdict(&fixture, "v1");
    assert_eq!(released["status"], "released");
    assert_eq!(
        approval["signature"]["authenticator"],
        signature["authenticator"]
    );
    assert_eq!(
        trail["entries"][0]["signature"]["authenticator"], signature["authenticator"],
        "{trail}"
    );
    assert_eq!(
        released["approval"]["signature"]["authenticator"],
        signature["authenticator"]
    );
    for result in [&approval, &trail, &released] {
        assert_eq!(
            result["trust"]["enrollment_sha256"], enrollment_digest,
            "{result}"
        );
        assert!(result["trust"].get("allowed_signers_commit").is_none());
    }
}

#[test]
#[trace("FR-036-AC-23")]
fn a_failed_check_is_not_released_whether_bad_or_unverifiable() {
    let fixture = fixture();
    standard(&fixture);
    rewrite_tag(&fixture, "v1", |object| {
        object.replace("approved for release", "approved for something else")
    });
    let bad = verdict(&fixture, "v1");
    assert_not_released(&bad, &["signed_bad"]);
    add_unread_entry(&fixture.allowed());
    let unread = verdict(&fixture, "v1");
    assert_not_released(&unread, &["unverifiable"]);
    assert_eq!(unread["approval"]["status"], "unverifiable", "{unread}");
    assert_eq!(
        unread["approval"]["reason"], "unsupported_key_type",
        "{unread}"
    );
    assert_workflow_rejects_release_verdict(&unread);
}

#[test]
#[trace("FR-097-AC-2")]
fn a_broken_policy_refuses_before_any_verifier() {
    let fixture = fixture();
    standard(&fixture);
    let (path, marker) = verifier_marker::verifier_marker(fixture.root());
    verifier_marker::broken_policies(&fixture.allowed(), || {
        let output = run_command(
            "release-verify",
            request(&fixture, "v1").to_string().as_bytes(),
            Some(&path),
        );
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        let error: Value = serde_json::from_slice(&output.stdout).expect("machine error");
        assert_eq!(error["code"], "release_verify_allowed_signers_invalid");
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
#[trace("FR-097-AC-4", "FR-097-AC-16", "FR-047-AC-10")]
fn the_release_kind_rule_refuses_a_tag_that_approval_verify_accepts() {
    let fixture = fixture();
    let (_, release) = standard(&fixture);
    verifier_marker::strict_kind_policy(&fixture.allowed(), "release");
    let approval = json!({
        "protocol": "engineering-assurance.approval-verify-request/v1",
        "repository": fixture.repo().display().to_string(),
        "tag": "v1",
        "record_id": "REL-1",
        "record_digest": digest_at(&fixture, &release),
        "allowed_signers": fixture.allowed().display().to_string(),
    });
    let output = run_command("approval-verify", approval.to_string().as_bytes(), None);
    let approved: Value = serde_json::from_slice(&output.stdout).expect("json");
    assert_eq!(approved["status"], "approved", "{approved}");
    assert_eq!(
        approved["signature"]["grading"]["rule"],
        "configured_default"
    );
    let result = verdict(&fixture, "v1");
    assert_not_released(&result, &["below_policy"]);
    assert_eq!(result["approval"]["status"], "below_policy");
    assert_eq!(
        result["approval"]["signature"]["grading"]["rule"],
        "release"
    );
    assert!(result.get("release").is_none(), "{result}");
}

#[test]
#[trace("FR-067-AC-12", "FR-097-AC-3")]
fn a_policy_committed_beside_the_trust_source_decides_the_release_result() {
    let fixture = fixture();
    standard(&fixture);
    let repo = fixture.repo();
    // The trust commit is a branch of its own, as a protected base is.
    git(&repo, None, &["checkout", "-q", "--orphan", "trust"]);
    git(&repo, None, &["rm", "-qrf", "."]);
    fs::copy(fixture.allowed(), repo.join("allowed_signers")).expect("signers");
    let pin = |message: &str| {
        git(&repo, None, &["add", "-A"]);
        git(&repo, None, &["commit", "-qm", message]);
        format!("{}:allowed_signers", head(&fixture))
    };
    let judged = |source: &str| {
        let mut body = request(&fixture, "v1");
        body["allowed_signers"] = json!(source);
        run_command("release-verify", body.to_string().as_bytes(), None)
    };
    let result = |source: &str| -> Value {
        let output = judged(source);
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        serde_json::from_slice(&output.stdout).expect("result")
    };
    let plain = pin("signers only");
    assert_eq!(result(&plain)["status"], "released");
    verifier_marker::strict_kind_policy(&repo.join("allowed_signers"), "release");
    let strict = pin("policy beside the signers");
    assert_not_released(&result(&strict), &["below_policy"]);

    let policy = repo.join("allowed_signers.verifier-policy.json");
    fs::rename(&policy, repo.join("elsewhere.json")).expect("move");
    std::os::unix::fs::symlink("elsewhere.json", &policy).expect("symlink");
    let linked = pin("symlinked policy");
    fs::remove_file(&policy).expect("remove");
    fs::create_dir(&policy).expect("directory");
    fs::write(policy.join("inner"), "{}").expect("inner");
    let directory = pin("directory policy");
    for source in [linked, directory] {
        let output = judged(&source);
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        let error: Value = serde_json::from_slice(&output.stdout).expect("machine error");
        assert_eq!(error["code"], "release_verify_allowed_signers_invalid");
    }
}

#[test]
#[trace("FR-097-AC-16", "FR-098-AC-3")]
fn a_bad_second_signature_keeps_a_releasable_tag_unreleased() {
    let fixture = fixture();
    let baseline = commit_baseline(&fixture, &[]);
    let release = Release::standard(&baseline).commit(&fixture);
    let digest = digest_at(&fixture, &release);
    let message = format!("{}\nSecond-Signature: AA AA", message(&digest));
    sign(&fixture, "a", "v1", &release, &message);
    let result = verdict(&fixture, "v1");
    assert_not_released(&result, &["second_signature_bad"]);
    assert_eq!(result["approval"]["status"], "second_signature_bad");
    assert!(result.get("release").is_none(), "{result}");
}

/// Runs the workflow's verification step with the Cargo-built verifier on a
/// release alice signed with key `a`. The commit of a separate protected base
/// lists `base_key` for her. The tagged commit, its working tree and the base's
/// uncommitted working tree list `tagged_key`.
fn verify_step_with_real_verifier(base_key: &str, tagged_key: &str) -> Output {
    let fixture = fixture();
    let signers = |key: &str| {
        let public = fs::read_to_string(fixture.public(key)).expect("public key");
        format!("{ALICE} {public}")
    };
    let tagged_signers = signers(tagged_key);
    let baseline = commit_baseline(&fixture, &[("allowed_signers", &tagged_signers)]);
    commit_signed_release(&fixture, &Release::standard(&baseline), "v1");
    run_verify_step(&fixture, &signers(base_key), &tagged_signers)
}

/// Runs the workflow's verification step on the release `v1` of `fixture`, whose
/// tree lists `tagged_signers`. The commit of the protected base lists
/// `base_signers`; its uncommitted working tree lists `tagged_signers`.
fn run_verify_step(fixture: &Fixture, base_signers: &str, tagged_signers: &str) -> Output {
    run_verify_step_with(fixture, base_signers, tagged_signers, None)
}

/// As [`run_verify_step`], with `meanings` as the meanings file of the commit of
/// the protected base.
fn run_verify_step_with(
    fixture: &Fixture,
    base_signers: &str,
    tagged_signers: &str,
    meanings: Option<&str>,
) -> Output {
    let workspace = fixture.root().join("workspace");
    let base = workspace.join("protected-base");
    fs::create_dir_all(&base).expect("protected base");
    fs::rename(fixture.repo(), workspace.join("source")).expect("source checkout");
    git(&base, None, &["init", "-q", "-b", "main"]);
    fs::write(base.join("allowed_signers"), base_signers).expect("base signers");
    git(&base, None, &["add", "allowed_signers"]);
    if let Some(meanings) = meanings {
        fs::create_dir(base.join(".engineering-assurance")).expect("policy folder");
        fs::write(base.join(MEANINGS_PATH), meanings).expect("meanings");
        git(&base, None, &["add", MEANINGS_PATH]);
    }
    git(&base, None, &["commit", "-qm", "protected policy"]);
    fs::write(base.join("allowed_signers"), tagged_signers).expect("base working tree");
    assert_eq!(
        fs::read_to_string(workspace.join("source/allowed_signers")).expect("source signers"),
        tagged_signers
    );

    let runner_temp = fixture.root().join("runner-temp");
    let tooling = runner_temp.join("ea-tooling");
    fs::create_dir_all(&tooling).expect("tooling directory");
    std::os::unix::fs::symlink(
        env!("CARGO_BIN_EXE_engineering-assurance"),
        tooling.join("engineering-assurance"),
    )
    .expect("real verifier");
    let workflow = release_attestation_workflow();
    let script = workflow["jobs"]["verify"]["steps"]
        .as_array()
        .expect("verify steps")
        .iter()
        .find(|step| step["name"] == VERIFY_STEP)
        .and_then(|step| step["run"].as_str())
        .expect("release verification script");
    Command::new("bash")
        .args(["-euo", "pipefail", "-c", script])
        .current_dir(&workspace)
        .env("RUNNER_TEMP", &runner_temp)
        .env("GITHUB_WORKSPACE", &workspace)
        .env("GITHUB_RUN_ATTEMPT", "1")
        .env("GITHUB_OUTPUT", fixture.root().join("github-output"))
        .env("INPUT_TAG", "v1")
        .env("RECORD_PATH", RECORD_PATH)
        .env("ALLOWED_SIGNERS_PATH", "allowed_signers")
        .output()
        .expect("release verification step starts")
}

#[test]
#[trace("FR-067-AC-3")]
fn the_workflow_step_judges_a_tag_by_the_signers_committed_to_the_protected_base() {
    // Only the base lists the signing key.
    let listed_by_base = verify_step_with_real_verifier("a", "b");
    assert!(listed_by_base.status.success(), "{listed_by_base:?}");

    // The tagged commit and both working trees list the key; the base does not.
    let listed_by_tag = verify_step_with_real_verifier("b", "a");
    assert_eq!(listed_by_tag.status.code(), Some(1), "{listed_by_tag:?}");
    let rendered = format!(
        "{}{}",
        String::from_utf8_lossy(&listed_by_tag.stdout),
        String::from_utf8_lossy(&listed_by_tag.stderr)
    );
    assert!(
        rendered.contains("::error::release_verify_status=not_released"),
        "the verifier reads the signers and rejects the tag: {rendered}"
    );
}

#[test]
#[trace("FR-067-AC-14")]
fn the_workflow_step_attests_no_release_of_a_signer_who_is_not_valid_now() {
    if !git_judges_at_claimed_date() {
        return;
    }
    for (options, current) in [
        ("valid-before=\"20200101Z\"", false),
        ("valid-before=\"20900101Z\"", true),
    ] {
        let fixture = fixture();
        let signers = limited_alice(&fixture, options);
        let baseline = commit_baseline(&fixture, &[("allowed_signers", &signers)]);
        signed_in_2019(&fixture, &baseline, &fixture.public("a"));
        let mut plain = request(&fixture, "v1");
        plain["allowed_signers"] = json!(format!("{baseline}:allowed_signers"));
        assert_eq!(result_on(&plain, None)["status"], "released", "{options}");

        let output = run_verify_step(&fixture, &signers, &signers);
        let rendered = String::from_utf8_lossy(&output.stdout);
        if current {
            assert!(output.status.success(), "{output:?}");
        } else {
            assert_eq!(output.status.code(), Some(1), "{output:?}");
            for part in [
                "::error::signer_not_current:",
                "Sign the release tag again with a key that is valid now.",
                "::error::release_verify_status=not_released",
            ] {
                assert!(rendered.contains(part), "{part}: {rendered}");
            }
        }
    }
}

#[test]
#[trace("FR-067-AC-17")]
fn the_workflow_step_explains_a_tag_signed_after_its_key_expired() {
    for (hours, valid) in [(-24, false), (24, true)] {
        let fixture = fixture();
        let limit = format!("valid-before=\"{}Z\"", hours_from_now(hours));
        let signers = limited_alice(&fixture, &limit);
        let baseline = commit_baseline(&fixture, &[("allowed_signers", &signers)]);
        commit_signed_release(&fixture, &Release::standard(&baseline), "v1");
        let output = run_verify_step(&fixture, &signers, &signers);
        let rendered = String::from_utf8_lossy(&output.stdout);
        if valid {
            assert!(output.status.success(), "{output:?}");
            assert!(!rendered.contains("::error::"), "{rendered}");
        } else {
            assert_eq!(output.status.code(), Some(1), "{output:?}");
            for part in [
                "::error::untrusted_signer: ",
                "does not list",
                "validity dates",
            ] {
                assert!(rendered.contains(part), "{part}: {rendered}");
            }
        }
    }
}

#[test]
#[trace("FR-067-AC-19")]
fn the_workflow_step_needs_a_signer_who_is_valid_for_another_hour() {
    for (minutes, lasts) in [(30, false), (120, true)] {
        let fixture = fixture();
        let limit = format!("valid-before=\"{}Z\"", minutes_from_now(minutes));
        let signers = limited_alice(&fixture, &limit);
        let baseline = commit_baseline(&fixture, &[("allowed_signers", &signers)]);
        commit_signed_release(&fixture, &Release::standard(&baseline), "v1");
        let started = time::OffsetDateTime::now_utc().unix_timestamp();
        let output = run_verify_step(&fixture, &signers, &signers);
        if lasts {
            assert!(output.status.success(), "{output:?}");
            let outputs =
                fs::read_to_string(fixture.root().join("github-output")).expect("step outputs");
            let until: i64 = outputs
                .lines()
                .find_map(|line| line.strip_prefix("signer_current_until="))
                .expect("the later instant")
                .parse()
                .expect("Unix seconds");
            let ended = time::OffsetDateTime::now_utc().unix_timestamp();
            assert!(
                (started + 3600..=ended + 3600).contains(&until),
                "{outputs}"
            );
        } else {
            assert_eq!(output.status.code(), Some(1), "{output:?}");
            let rendered = String::from_utf8_lossy(&output.stdout);
            assert!(
                rendered.contains("::error::signer_expires_soon: "),
                "{rendered}"
            );
        }
    }
}

#[test]
#[trace("FR-067-AC-17")]
fn the_workflow_step_names_the_error_of_a_verification_that_did_not_finish() {
    let fixture = fixture();
    let signers = limited_alice(&fixture, "");
    let baseline = commit_baseline(&fixture, &[("allowed_signers", &signers)]);
    commit_signed_release(&fixture, &Release::standard(&baseline), "v1");
    // The list of the protected base is larger than a signer list may be.
    let output = run_verify_step(&fixture, &"#".repeat(1024 * 1024 + 1), &signers);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let rendered = String::from_utf8_lossy(&output.stdout);
    let expected = "::error::release_verify_allowed_signers_invalid: ";
    assert!(rendered.contains(expected), "{rendered}");
}

#[test]
#[trace("FR-037-AC-27")]
fn an_unusable_temporary_folder_is_not_reported_as_a_bad_signer_list() {
    let fixture = fixture();
    standard(&fixture);
    assert_eq!(verdict(&fixture, "v1")["status"], "released");
    for folder in temporary_folder::unusable(fixture.root()) {
        let mut command = Command::new(env!("CARGO_BIN_EXE_engineering-assurance"));
        command.args(["release-verify", "--request", "-"]);
        let output = temporary_folder::run(
            &mut command,
            request(&fixture, "v1").to_string().as_bytes(),
            &folder,
        );
        temporary_folder::assert_machine_error(
            &output,
            "release_verify_temporary_folder_unwritable",
        );
    }
}

/// Signs `tag` on a new standard release, with one `Signed-off-meaning` for each
/// of `meanings`.
fn signed_with_meanings(fixture: &Fixture, release: &str, tag: &str, meanings: &[&str]) {
    let lines = meanings
        .iter()
        .map(|meaning| format!("Signed-off-meaning: {meaning}"))
        .collect::<Vec<_>>()
        .join("\n");
    let text = message(&digest_at(fixture, release))
        .replace("Signed-off-meaning: approved for release", &lines);
    sign(fixture, "a", tag, release, &text);
}

/// A meanings file that lists `meanings`.
fn meanings_file(meanings: &[&str]) -> String {
    json!({
        "protocol": "engineering-assurance.release-meanings/v1", "release_tag": meanings,
    })
    .to_string()
}

/// Meanings files that say nothing usable, with what is wrong with each.
fn unusable_meanings_files() -> [(&'static str, String); 9] {
    let protocol = "engineering-assurance.release-meanings/v1";
    let approved = "approved for release";
    [
        ("empty file", String::new()),
        ("not JSON", "approved for release\n".to_owned()),
        ("a bare list", json!([approved]).to_string()),
        (
            "the values without their names",
            json!([protocol, [approved]]).to_string(),
        ),
        (
            "unknown member",
            json!({"protocol": protocol, "release_tag": [approved], "release_tags": []})
                .to_string(),
        ),
        ("missing member", json!({"protocol": protocol}).to_string()),
        (
            "other protocol",
            json!({"protocol": "other/v1", "release_tag": [approved]}).to_string(),
        ),
        ("empty list", meanings_file(&[])),
        ("blank meaning", meanings_file(&[approved, " "])),
    ]
}

#[test]
#[trace("FR-047-AC-28")]
fn a_meaning_that_the_caller_does_not_list_does_not_approve_a_release() {
    const APPROVED: &str = "approved for release";
    let fixture = fixture();
    let (_, release) = standard(&fixture);
    for (index, meanings) in [
        &["rejected: do not release"][..],
        &["Approved for release"],
        &["approved  for release"],
        &[APPROVED, "rejected"],
    ]
    .into_iter()
    .enumerate()
    {
        let tag = format!("other-{index}");
        signed_with_meanings(&fixture, &release, &tag, meanings);
        let mut asked = request(&fixture, &tag);
        let plain = result_on(&asked, None);
        assert_eq!(plain["status"], "released", "{meanings:?}: {plain}");
        assert_eq!(plain["meaning"], json!(meanings), "{plain}");
        assert!(plain.get("approving_meanings").is_none(), "{plain}");

        asked["approving_meanings"] = json!([APPROVED]);
        let result = result_on(&asked, None);
        assert_not_released(&result, &["meaning_not_approving"]);
        assert_eq!(result["approval"]["meaning"], json!(meanings), "{result}");
        assert_eq!(result["approving_meanings"], json!([APPROVED]), "{result}");

        asked["approving_meanings"] = json!([&[APPROVED], meanings].concat());
        assert_eq!(result_on(&asked, None)["status"], "released");
    }
}

#[test]
#[trace("FR-047-AC-29")]
fn a_committed_file_names_the_meanings_and_only_its_absence_means_the_default() {
    const OWN: &str = "Freigabe erteilt";
    let fixture = fixture();
    let (_, release) = standard(&fixture);
    signed_with_meanings(&fixture, &release, "own", &[OWN]);
    let repo = fixture.repo();
    let folder = repo.join(".engineering-assurance");
    let judged = |tag: &str, address: &str| {
        let mut asked = request(&fixture, tag);
        asked["approving_meanings"] = json!(address);
        run_command("release-verify", asked.to_string().as_bytes(), None)
    };
    let result = |tag: &str, address: &str| -> Value {
        let output = judged(tag, address);
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        serde_json::from_slice(&output.stdout).expect("result")
    };
    let refused = |address: &str, label: &str| {
        let output = judged("v1", address);
        assert_eq!(output.status.code(), Some(2), "{label}: {output:?}");
        let error: Value = serde_json::from_slice(&output.stdout).expect("machine error");
        assert_eq!(
            error["code"], "release_verify_approving_meanings_invalid",
            "{label}"
        );
        assert!(
            error.to_string().contains(MEANINGS_PATH),
            "{label}: {error}"
        );
    };
    let commit = |label: &str| {
        git(&repo, None, &["add", "-A"]);
        git(&repo, None, &["commit", "-qm", label]);
        format!("{}:{MEANINGS_PATH}", head(&fixture))
    };

    let absent = format!("{release}:{MEANINGS_PATH}");
    assert_eq!(result("v1", &absent)["status"], "released");
    let without = result("own", &absent);
    assert_not_released(&without, &["meaning_not_approving"]);
    assert_eq!(
        without["approving_meanings"],
        json!(["approved for release"])
    );

    fs::create_dir(&folder).expect("policy folder");
    fs::write(folder.join("other.json"), "{}").expect("other file");
    let folder_only = commit("folder without the file");
    assert_eq!(result("v1", &folder_only)["status"], "released");

    fs::write(repo.join(MEANINGS_PATH), meanings_file(&[OWN])).expect("meanings");
    let own = commit("own wording");
    assert_eq!(result("own", &own)["status"], "released");
    // The file replaces the default.
    assert_not_released(&result("v1", &own), &["meaning_not_approving"]);

    refused(&format!("no-such-branch:{MEANINGS_PATH}"), "no revision");
    for (label, content) in unusable_meanings_files() {
        fs::write(repo.join(MEANINGS_PATH), content).expect("meanings");
        refused(&commit(label), label);
    }

    // The listing still names the file, but its content cannot be read.
    let content = meanings_file(&["approved for release", "unreadable"]);
    fs::write(repo.join(MEANINGS_PATH), content).expect("meanings");
    let unreadable = commit("content that git loses");
    let object = git(&repo, None, &["rev-parse", &unreadable]);
    let object = object.trim();
    fs::remove_file(
        repo.join(".git/objects")
            .join(&object[..2])
            .join(&object[2..]),
    )
    .expect("loose object");
    refused(&unreadable, "unreadable blob");
    // Staging again must not look for the lost object.
    fs::write(repo.join(MEANINGS_PATH), meanings_file(&[OWN])).expect("meanings");

    fs::rename(repo.join(MEANINGS_PATH), folder.join("elsewhere.json")).expect("move");
    std::os::unix::fs::symlink("elsewhere.json", repo.join(MEANINGS_PATH)).expect("symlink");
    refused(&commit("symbolic link"), "symbolic link");
    fs::remove_file(repo.join(MEANINGS_PATH)).expect("remove link");
    fs::create_dir(repo.join(MEANINGS_PATH)).expect("directory");
    fs::write(repo.join(MEANINGS_PATH).join("inner"), "{}").expect("inner");
    refused(&commit("directory"), "directory");
    fs::rename(&folder, repo.join("policy")).expect("move folder");
    std::os::unix::fs::symlink("policy", &folder).expect("folder link");
    refused(&commit("linked folder"), "linked folder");
}

/// The workflow step on a release of alice whose tag states `meaning`, with
/// `tagged` as the meanings file of the tagged tree and `base` as that of the
/// protected base.
fn verify_step_on_meaning(meaning: &str, tagged: Option<&str>, base: Option<&str>) -> Output {
    let fixture = fixture();
    let signers = limited_alice(&fixture, "");
    let mut files = vec![("allowed_signers", signers.as_str())];
    if let Some(tagged) = tagged {
        files.push((MEANINGS_PATH, tagged));
    }
    let baseline = commit_baseline(&fixture, &files);
    let release = Release::standard(&baseline).commit(&fixture);
    signed_with_meanings(&fixture, &release, "v1", &[meaning]);
    run_verify_step_with(&fixture, &signers, &signers, base)
}

#[test]
#[trace("FR-067-AC-15")]
fn the_workflow_step_attests_no_release_whose_tag_says_rejected() {
    let rejected = verify_step_on_meaning("rejected: do not release", None, None);
    assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
    let rendered = String::from_utf8_lossy(&rejected.stdout);
    for part in [
        "::error::meaning_not_approving:",
        "rejected: do not release",
        "approved for release",
        MEANINGS_PATH,
        "release_tag",
        "::error::release_verify_status=not_released",
    ] {
        assert!(rendered.contains(part), "{part}: {rendered}");
    }
    let approved = verify_step_on_meaning("approved for release", None, None);
    assert!(approved.status.success(), "{approved:?}");
}

#[test]
#[trace("FR-067-AC-16")]
fn the_workflow_step_takes_own_wording_from_the_protected_base_only() {
    const OWN: &str = "Freigabe erteilt";
    let own = meanings_file(&[OWN]);
    for tagged in [None, Some(own.as_str())] {
        let output = verify_step_on_meaning(OWN, tagged, None);
        assert_eq!(output.status.code(), Some(1), "{tagged:?}: {output:?}");
        assert!(
            String::from_utf8_lossy(&output.stdout).contains("::error::meaning_not_approving:"),
            "{tagged:?}: {output:?}"
        );
    }
    let listed = verify_step_on_meaning(OWN, None, Some(&own));
    assert!(listed.status.success(), "{listed:?}");

    for (label, content) in unusable_meanings_files() {
        let output = verify_step_on_meaning("approved for release", None, Some(&content));
        assert!(!output.status.success(), "{label}: {output:?}");
        let rendered = String::from_utf8_lossy(&output.stdout);
        for part in [
            "::error::release_verify_approving_meanings_invalid:",
            MEANINGS_PATH,
        ] {
            assert!(rendered.contains(part), "{label}, {part}: {rendered}");
        }
    }
}
