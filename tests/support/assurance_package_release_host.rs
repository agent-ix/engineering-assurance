// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! `release-seal` over a complete fictional handoff, and the restore of what it
//! wrote. Signatures are real, from a Sigstore instance made in the test
//! process, so the production verifier checks them. No published release is
//! restored here.

use ix_trace_rs::trace;
use serde_json::json;

use engineering_assurance::{
    assurance_package::request::{ReleaseVerifyRequest, VerifyRequest},
    record_sink::{leak::PublicPathProof, sink::SigningFailed},
};

use super::*;
use offline_fixture::{ISSUER, Instance, Workflow};

#[allow(
    dead_code,
    reason = "these tests use only the Sigstore part of the fixture"
)]
#[path = "offline_fixture.rs"]
mod offline_fixture;

const REPOSITORY: &str = "example/widget";
const TAG: &str = "v1.2.3";
const TOOLING_TAG: &str = "v9.0.0";
const COMMIT: &str = "4444444444444444444444444444444444444444";
const ARTIFACT_NAME: &str = "widget.tar.gz";
const SOFTWARE: &[u8] = b"fictional released software";
const PROVENANCE: &str = "https://example.invalid/provenance/v1";

const BUILD: Workflow = Workflow {
    repository: REPOSITORY,
    path: ".github/workflows/release.yml",
    reference: "refs/tags/v1.2.3",
    source_repository: REPOSITORY,
    source_path: ".github/workflows/release.yml",
    source_reference: "refs/tags/v1.2.3",
};
/// The release workflow, called by [`BUILD`].
const SEAL: Workflow = Workflow {
    repository: RELEASE_SIGNER_REPOSITORY,
    path: RELEASE_SIGNER_WORKFLOW,
    reference: "refs/tags/v9.0.0",
    ..BUILD
};

fn server_url() -> String {
    ["https", "://", "github.com"].concat()
}

fn run_uri() -> String {
    format!("{}/{REPOSITORY}/actions/runs/41/attempts/2", server_url())
}

fn signer_policy(workflow: &Workflow) -> SignerPolicy {
    SignerPolicy {
        repository: workflow.repository.to_owned(),
        workflow_path: workflow.path.to_owned(),
        references: vec![workflow.reference.to_owned()],
        issuer: ISSUER.to_owned(),
        transparency: Transparency::TimestampOnly,
    }
}

/// Signs statements as `workflow`; `altered` signs other bytes than it is given.
struct WorkflowSigner<'a> {
    instance: &'a Instance,
    workflow: Workflow,
    altered: bool,
}

impl Signer for WorkflowSigner<'_> {
    fn sign_for_public_log(&self, _proof: &PublicPathProof<'_>) -> Result<String, SigningFailed> {
        Err(SigningFailed)
    }

    fn sign_without_public_log(&self, _canonical: &[u8]) -> Result<String, SigningFailed> {
        Err(SigningFailed)
    }

    fn sign_statement_without_public_log(&self, statement: &[u8]) -> Result<String, SigningFailed> {
        let mut signed = statement.to_vec();
        if self.altered {
            signed.push(b' ');
        }
        Ok(self
            .instance
            .bundle_of_run(&self.workflow, COMMIT, &run_uri(), &signed))
    }

    fn signed_payload(&self, _bundle: &str) -> Result<Vec<u8>, SigningFailed> {
        Err(SigningFailed)
    }
}

/// The files the protected workflow gives `release-seal`.
struct Handoff {
    _directory: tempfile::TempDir,
    root: PathBuf,
    instance: Instance,
    policy: VerifyPayload,
}

impl Handoff {
    /// A handoff whose one test has `outcome`.
    fn new(outcome: &str) -> Self {
        let directory = tempfile::tempdir().expect("workspace");
        let root = directory.path().canonicalize().expect("canonical root");
        let instance = Instance::new();
        let software = digest_hex(SOFTWARE);
        let (evidence_set, members) = package_members(&instance, outcome);
        let package = root.join("package");
        let inventory: Vec<Value> = members
            .iter()
            .map(|(path, kind, bytes)| {
                write(&package.join(path), bytes);
                json!({
                    "path": path, "kind": kind,
                    "byteLength": bytes.len(), "digest": digest_hex(bytes)
                })
            })
            .collect();
        write_json(
            &root.join("prepare-result.json"),
            &json!({
                "protocol": RESULT_PROTOCOL,
                "packageId": "widget-1.2.3",
                "evidenceSetSha256": evidence_set,
                "manifest": {
                    "protocol": "engineering-assurance.package-manifest/v1", "version": 1,
                    "packageId": "widget-1.2.3", "evidenceSetDigest": evidence_set,
                    "members": inventory,
                    "manifestPath": "manifest.json",
                    "detachedSignaturePath": "attestations/package-manifest.sigstore.json",
                    "attempt": {
                        "protocol": "engineering-assurance.verification-attempt/v1", "version": 1,
                        "attemptId": "attempt-1", "packageId": "widget-1.2.3",
                        "kind": "initial", "predecessor": null, "reason": null,
                        "actor": "producer", "occurredAt": "2026-01-01T00:00:00Z",
                        "predecessorReceipt": null
                    }
                }
            }),
        );
        write_json(
            &root.join("subjects.json"),
            &json!([{ "name": ARTIFACT_NAME, "digest": { "sha256": software } }]),
        );
        write(
            &root.join("trusted-root.json"),
            instance.trusted_root().as_bytes(),
        );
        let policy = VerifyPayload {
            expected_package_id: String::new(),
            expected_manifest_sha256: String::new(),
            expected_evidence_set_sha256: String::new(),
            evidence_set_path: "evidence/set.json".to_owned(),
            trusted_root_path: PathBuf::from("trusted-root.json"),
            signer: signer_policy(&SEAL),
            expected_subjects: vec![ExpectedSoftwareSubject {
                subject_id: "widget".to_owned(),
                name: "widget".to_owned(),
                version: "1.2.3".to_owned(),
                source_revision: None,
                artifact_name: ARTIFACT_NAME.to_owned(),
                digest: String::new(),
            }],
            signed_statements: vec![VerifyStatement {
                id: "provenance".to_owned(),
                payload_path: "evidence/provenance.json".to_owned(),
                bundle_path: "evidence/provenance.sigstore.json".to_owned(),
                predicate_type: PROVENANCE.to_owned(),
                subject: StatementSubject::SoftwareSubjects(vec!["widget".to_owned()]),
                expected_source_revision: None,
                expected_run_invocation_uri: None,
                signer: signer_policy(&BUILD),
            }],
            required_statement_ids: vec!["provenance".to_owned()],
        };
        write_json(
            &root.join("policy.json"),
            &VerifyRequest::new(package, policy.clone()),
        );
        Self {
            _directory: directory,
            root,
            instance,
            policy,
        }
    }

    fn signer(&self) -> WorkflowSigner<'_> {
        WorkflowSigner {
            instance: &self.instance,
            workflow: SEAL,
            altered: false,
        }
    }

    fn output(&self) -> PathBuf {
        self.root.join("sealed")
    }

    fn seal(&self, signer: &dyn Signer) -> Result<String, AssurancePackageError> {
        let path = |name: &str| self.root.join(name);
        let policy = fs::read(path("policy.json")).expect("policy");
        seal_release_handoff_with_signer(
            &ReleaseHandoffRequest {
                package_root: &path("package"),
                prepare_result_path: &path("prepare-result.json"),
                policy_path: &path("policy.json"),
                trusted_root_path: &path("trusted-root.json"),
                release_subjects_path: &path("subjects.json"),
                release_repository: REPOSITORY,
                github_server_url: &server_url(),
                release_tag: TAG,
                tooling_tag: TOOLING_TAG,
                release_commit: COMMIT,
                run_id: "41",
                run_attempt: "2",
                expected_policy_sha256: &digest_hex(&policy),
                output_dir: &self.output(),
            },
            signer,
        )
    }

    /// Runs `verify-release` over downloaded assets.
    fn verify_release(&self, assets: &Path) -> Result<Value, &'static str> {
        let request = ReleaseVerifyRequest::new(
            assets.to_owned(),
            self.root.join("trusted-root.json"),
            signer_policy(&SEAL),
            ExpectedRelease {
                repository: REPOSITORY.to_owned(),
                tag: TAG.to_owned(),
                commit: COMMIT.to_owned(),
                server_url: server_url(),
                run_id: None,
                run_attempt: None,
                repository_id: None,
                policy_sha256: None,
            },
        );
        run("verify-release", &request).map(|(result, _)| result)
    }

    /// Runs `verify` over unpacked files, with the manifest digest that
    /// `verify-release` authenticated and the digest of the software in hand.
    fn verify(&self, package: &Path, manifest_sha256: &str) -> Result<(Value, u8), &'static str> {
        let mut policy = self.policy.clone();
        policy.expected_package_id = "widget-1.2.3".to_owned();
        manifest_sha256.clone_into(&mut policy.expected_manifest_sha256);
        let prepared: Value = serde_json::from_slice(
            &fs::read(self.root.join("prepare-result.json")).expect("prepare result"),
        )
        .expect("prepare result JSON");
        prepared["evidenceSetSha256"]
            .as_str()
            .expect("evidence-set digest")
            .clone_into(&mut policy.expected_evidence_set_sha256);
        policy.trusted_root_path = self.root.join("trusted-root.json");
        policy.expected_subjects[0].source_revision = Some(COMMIT.to_owned());
        policy.expected_subjects[0].digest = digest_hex(SOFTWARE);
        policy.signed_statements[0].expected_source_revision = Some(COMMIT.to_owned());
        policy.signed_statements[0].expected_run_invocation_uri = Some(run_uri());
        run("verify", &VerifyRequest::new(package.to_owned(), policy))
    }
}

/// Runs one operation on its request bytes, as the command does.
fn run(operation: &str, request: &impl Serialize) -> Result<(Value, u8), &'static str> {
    let bytes = serde_json::to_vec(request).expect("request");
    let (line, exit_code) = execute(&bytes, operation).map_err(|error| error.code())?;
    Ok((
        serde_json::from_slice(&line).expect("result line"),
        exit_code,
    ))
}

fn write(path: &Path, bytes: &[u8]) {
    fs::create_dir_all(path.parent().expect("parent")).expect("directory");
    fs::write(path, bytes).expect("fixture file");
}

fn write_json(path: &Path, value: &impl Serialize) {
    write(path, &serde_json::to_vec(value).expect("fixture JSON"));
}

type Member = (&'static str, &'static str, Vec<u8>);

/// The evidence-set digest and every member of the fictional package.
fn package_members(instance: &Instance, outcome: &str) -> (String, Vec<Member>) {
    let software = digest_hex(SOFTWARE);
    let bytes = |value: &Value| serde_json::to_vec(value).expect("fixture JSON");
    let provenance = bytes(&json!({
        "_type": engineering_assurance::attestation_signing::STATEMENT_V1_TYPE,
        "subject": [{ "name": ARTIFACT_NAME, "digest": { "sha256": software } }],
        "predicateType": PROVENANCE,
        "predicate": {}
    }));
    let bundle = instance.bundle_of_run(&BUILD, COMMIT, &run_uri(), &provenance);
    let results = b"fictional test log".to_vec();
    let evidence_set = bytes(&json!({
        "protocol": "engineering-assurance.evidence-set/v1", "version": 1,
        "evidenceSetId": "widget-evidence",
        "subjects": [{
            "protocol": "engineering-assurance.software-subject/v1", "schemaVersion": 1,
            "subjectId": "widget", "name": "widget", "version": "1.2.3",
            "sourceRevision": COMMIT, "artifactName": ARTIFACT_NAME, "digest": software
        }],
        "intendedUse": null, "scope": "fictional scope", "requiredPopulation": ["unit-tests"],
        "evidence": [{
            "evidenceId": "unit-tests", "location": "evidence/unit-tests.txt",
            "digest": digest_hex(&results), "producerId": "builder",
            "subjects": [{ "subjectId": "widget", "digest": software }]
        }],
        "producers": [{
            "producerId": "builder", "name": "Fictional builder", "version": "1",
            "invocationId": "run-41"
        }],
        "policies": [], "createdAt": "2026-01-01T00:00:00Z"
    }));
    let evidence_digest =
        canonical_evidence_set_digest(&decode_evidence_set(&evidence_set).expect("evidence set"))
            .expect("evidence-set digest");
    let report = bytes(&json!({
        "protocol": "quoin.assurance-report/v1", "schemaVersion": 1,
        "evidenceSetId": "widget-evidence",
        "subjects": [{
            "subjectId": "widget", "name": "widget", "version": "1.2.3",
            "artifactName": ARTIFACT_NAME, "sha256": software, "sourceRevision": COMMIT
        }],
        "sources": [{ "id": "unit-tests", "sha256": digest_hex(&results) }],
        "testActivities": [{ "record": { "entries": [
            { "symbol": "widget::starts", "outcome": "pass" },
            { "symbol": "widget::stops", "outcome": outcome }
        ] } }],
        "populationCompleteness": { "state": "complete" }
    }));
    let (html, markdown, summary) = (b"<p>report</p>", b"# Report", b"# Summary");
    let report_manifest = bytes(&json!({
        "protocol": "quoin.assurance-report-manifest/v1", "schemaVersion": 1,
        "evidenceSetId": "widget-evidence", "modelSha256": digest_hex(&report),
        "inputs": { "unit-tests": digest_hex(&results) },
        "outputs": {
            "index.html": digest_hex(html),
            "assurance-report.json": digest_hex(&report),
            "assurance-report.md": digest_hex(markdown),
            "workflow-summary.md": digest_hex(summary)
        }
    }));
    let members = vec![
        ("evidence/provenance.json", "attestation", provenance),
        (
            "evidence/provenance.sigstore.json",
            "original_bundle",
            bundle.into_bytes(),
        ),
        ("evidence/set.json", "evidence", evidence_set),
        ("evidence/unit-tests.txt", "evidence", results),
        ("report/assurance-report.json", "json_report", report),
        (
            "report/assurance-report.md",
            "markdown_report",
            markdown.to_vec(),
        ),
        ("report/index.html", "html_report", html.to_vec()),
        ("report/manifest.json", "evidence", report_manifest),
        (
            "report/workflow-summary.md",
            "workflow_summary",
            summary.to_vec(),
        ),
        (
            "software/widget.tar.gz",
            "software_archive",
            SOFTWARE.to_vec(),
        ),
    ];
    (evidence_digest.as_str().to_owned(), members)
}

#[test]
#[trace("FR-099-AC-27")]
fn release_seal_names_the_outcome_and_each_unsatisfied_required_check() {
    let other_workflow = Workflow {
        path: ".github/workflows/other.yml",
        ..SEAL
    };
    let cases = [
        (
            "fail",
            SEAL,
            false,
            "outcome negative_or_incomplete; unsatisfied required checks: \
             factual_outcomes (facts_failed)",
        ),
        (
            "pass",
            other_workflow.clone(),
            false,
            "outcome negative_or_incomplete; unsatisfied required checks: \
             package_signature (trust_untrusted)",
        ),
        (
            "pass",
            SEAL,
            true,
            "outcome invalid_or_unavailable; unsatisfied required checks: \
             package_signature (package_integrity_failure)",
        ),
        (
            "fail",
            other_workflow,
            false,
            "outcome negative_or_incomplete; unsatisfied required checks: \
             factual_outcomes (facts_failed), package_signature (trust_untrusted)",
        ),
    ];
    for (outcome, workflow, altered, expected) in cases {
        let handoff = Handoff::new(outcome);
        let refused = handoff
            .seal(&WorkflowSigner {
                workflow,
                altered,
                ..handoff.signer()
            })
            .expect_err(expected);
        assert_eq!(
            refused.code(),
            "assurance_package_verification_unsatisfied",
            "{expected}"
        );
        assert_eq!(
            refused.to_string(),
            format!(
                "assurance-package verification did not satisfy the release policy: {expected}"
            )
        );
        assert!(!handoff.output().exists(), "{expected}");
    }
}

#[test]
#[trace("FR-099-AC-28")]
fn release_seal_refuses_a_malformed_policy_or_trust_root_before_it_signs() {
    for name in ["policy.json", "trusted-root.json"] {
        let handoff = Handoff::new("pass");
        fs::write(handoff.root.join(name), b"{").expect("malformed file");
        assert_eq!(
            handoff.seal(&handoff.signer()).expect_err(name).code(),
            "assurance_package_trust_policy_invalid",
            "{name}"
        );
        assert!(
            !handoff.root.join("package/manifest.json").exists(),
            "{name}"
        );
        assert!(!handoff.output().exists(), "{name}");
    }
}

/// Copies the sealed assets, as a download would, to a new directory.
fn download(handoff: &Handoff, name: &str) -> PathBuf {
    let assets = handoff.root.join(name);
    fs::create_dir(&assets).expect("download directory");
    for entry in fs::read_dir(handoff.output()).expect("sealed assets") {
        let entry = entry.expect("sealed asset");
        fs::copy(entry.path(), assets.join(entry.file_name())).expect("downloaded asset");
    }
    assets
}

/// Unpacks the package archive into a new directory with a plain tar reader.
fn unpack(handoff: &Handoff, assets: &Path, name: &str) -> PathBuf {
    let restored = handoff.root.join(name);
    fs::create_dir(&restored).expect("clean directory");
    let archive = fs::File::open(assets.join(ARCHIVE_ASSET)).expect("package archive");
    tar::Archive::new(flate2::read::GzDecoder::new(archive))
        .unpack(&restored)
        .expect("unpacked archive");
    restored
}

/// The package-relative path and bytes of every file below `root`.
fn files(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut paths = Vec::new();
    collect_regular_files(root, root, &mut paths).expect("regular files");
    paths
        .into_iter()
        .map(|path| {
            let bytes = fs::read(&path).expect("file");
            let relative = path.strip_prefix(root).expect("relative path");
            (relative.to_owned(), bytes)
        })
        .collect()
}

fn manifest_sha256(result: &Value) -> &str {
    result["context"]["manifest_sha256"]
        .as_str()
        .expect("authenticated manifest digest")
}

#[test]
#[trace("FR-100-AC-5")]
fn a_sealed_package_restores_to_its_exact_bytes_and_verifies_in_a_clean_directory() {
    let handoff = Handoff::new("pass");
    handoff.seal(&handoff.signer()).expect("sealed release");
    let assets = download(&handoff, "assets");
    let sealed = files(&handoff.root.join("package"));
    fs::remove_dir_all(handoff.root.join("package")).expect("remove the original");
    fs::remove_dir_all(handoff.output()).expect("remove the original assets");

    let result = handoff.verify_release(&assets).expect("downloaded assets");
    let restored = unpack(&handoff, &assets, "restored");
    let files = files(&restored);
    assert_eq!(files, sealed);

    // The bytes the producer handed over, not only what sealing left behind.
    let of = |path: &str| files[Path::new(path)].as_slice();
    assert_eq!(of("software/widget.tar.gz"), SOFTWARE);
    let prepared: PrepareResultLine =
        read_typed(&handoff.root.join("prepare-result.json")).expect("prepare result");
    for member in &prepared.manifest.members {
        assert_eq!(digest_hex(of(&member.path)), member.digest.as_str());
    }
    assert_eq!(files.len(), prepared.manifest.members.len() + 2);
    assert_eq!(
        of("manifest.json"),
        fs::read(assets.join(MANIFEST_ASSET)).expect("manifest asset")
    );
    assert_eq!(
        of("attestations/package-manifest.sigstore.json"),
        fs::read(assets.join(MANIFEST_SIGNATURE_ASSET)).expect("signature asset")
    );

    let (line, exit_code) = handoff
        .verify(&restored, manifest_sha256(&result))
        .expect("completed verification");
    assert_eq!(exit_code, 0, "{line}");
    assert_eq!(line["receipt"]["current"], "satisfied");
}

#[test]
#[trace("FR-100-AC-6")]
fn verify_release_refuses_a_missing_truncated_or_altered_asset() {
    let handoff = Handoff::new("pass");
    handoff.seal(&handoff.signer()).expect("sealed release");
    let assets = download(&handoff, "assets");
    let archive = assets.join(ARCHIVE_ASSET);
    let original = fs::read(&archive).expect("archive");
    let refused = || handoff.verify_release(&assets).err();
    assert_eq!(refused(), None);

    fs::remove_file(&archive).expect("missing asset");
    assert_eq!(refused(), Some("assurance_package_invalid"));

    fs::write(&archive, &original[..original.len() / 2]).expect("truncated archive");
    assert_eq!(
        refused(),
        Some("assurance_package_expected_identity_mismatch")
    );

    let mut altered = original.clone();
    altered[original.len() / 2] ^= 1;
    fs::write(&archive, altered).expect("altered archive");
    assert_eq!(
        refused(),
        Some("assurance_package_expected_identity_mismatch")
    );

    fs::write(&archive, original).expect("undamaged archive");
    assert_eq!(refused(), None);
}

#[cfg(unix)]
#[test]
#[trace("FR-100-AC-6")]
fn verify_release_refuses_an_asset_it_may_not_read() {
    use std::os::unix::fs::PermissionsExt as _;

    let handoff = Handoff::new("pass");
    handoff.seal(&handoff.signer()).expect("sealed release");
    let assets = download(&handoff, "assets");
    let archive = assets.join(ARCHIVE_ASSET);
    let set_mode = |mode| {
        fs::set_permissions(&archive, fs::Permissions::from_mode(mode)).expect("mode");
    };

    set_mode(0o000);
    assert_eq!(
        fs::File::open(&archive)
            .expect_err("run without the right to read every file")
            .kind(),
        std::io::ErrorKind::PermissionDenied
    );
    assert_eq!(
        handoff.verify_release(&assets).err(),
        Some("assurance_package_invalid")
    );
    set_mode(0o600);
    handoff.verify_release(&assets).expect("readable again");
}

#[test]
#[trace("FR-100-AC-6")]
fn verify_refuses_restored_files_with_a_missing_or_altered_member() {
    let handoff = Handoff::new("pass");
    handoff.seal(&handoff.signer()).expect("sealed release");
    let assets = download(&handoff, "assets");
    let result = handoff.verify_release(&assets).expect("downloaded assets");
    let restored = unpack(&handoff, &assets, "restored");
    let verify = || {
        handoff
            .verify(&restored, manifest_sha256(&result))
            .map(|(_, exit_code)| exit_code)
    };
    assert_eq!(verify(), Ok(0));

    for path in [
        "software/widget.tar.gz",
        "report/index.html",
        "evidence/unit-tests.txt",
    ] {
        let member = restored.join(path);
        let original = fs::read(&member).expect("member");
        fs::remove_file(&member).expect("partial restore");
        assert_eq!(verify(), Err("assurance_package_invalid"), "missing {path}");

        // The length stays the same, so only the digest can tell.
        let mut altered = original.clone();
        altered[0] ^= 1;
        fs::write(&member, altered).expect("altered member");
        assert_eq!(verify(), Err("assurance_package_invalid"), "altered {path}");

        fs::write(&member, original).expect("undamaged member");
        assert_eq!(verify(), Ok(0), "{path}");
    }
}
