// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Host orchestration for the offline verifier's bounded request.

use std::{fs::File, io::Read, path::Path};

use engineering_assurance::attestation_signing::{
    SigstoreBundleVerifier, SourceWorkflowPolicy, WorkflowIdentityPolicy,
};
use engineering_assurance::offline_verify::{CheckResult, Outcome, Request, ResultDocument, Route};
use ix_trace_rs::implements;
use serde::Deserialize;

use crate::offline_signet_host::{self, TrustInput};

const MAX_ARTIFACT_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GitTrust {
    repository: String,
    revision: String,
    kind: engineering_assurance::signature_verify::TargetKind,
    allowed_signers: String,
    record_id: String,
    record_digest: String,
    trusted_root_path: Option<String>,
    expected_identity: Option<String>,
    expected_issuer: Option<String>,
    principal: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LocalTrust {
    trust_root: Option<String>,
    expected_subject: Option<String>,
    expected_identity: Option<String>,
    expected_issuer: Option<String>,
    verification: Option<serde_json::Value>,
    receipt: Option<ReceiptInput>,
    attestation: Option<AttestationInput>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AttestationInput {
    trusted_root_path: String,
    signer: VerificationSignerInput,
    source: SourcePolicyInput,
    repository: String,
    tag: String,
    commit: String,
    policy_uri: String,
    verifier_id: String,
    approval_source: engineering_assurance::attestation_verify::ApprovalSource,
    artifacts: Vec<AttestationArtifactInput>,
    statements: AttestationStatementsInput,
    release_tag: GitTrust,
    release_record_path: String,
    receipt: Option<ReceiptInput>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct VerificationSignerInput {
    repository: String,
    workflow_path: String,
    references: Vec<String>,
    issuer: String,
    transparency: LocalTransparency,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AttestationArtifactInput {
    name: String,
    path: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AttestationStatementsInput {
    provenance: StatementFilesInput,
    sbom: StatementFilesInput,
    test_result: StatementFilesInput,
    summary: StatementFilesInput,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StatementFilesInput {
    payload_path: String,
    bundle_path: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReceiptInput {
    trusted_root_path: String,
    note_ref: String,
    subject: ReceiptSubjectInput,
    receipt_signer: WorkflowPolicyInput,
    receipt_source: SourcePolicyInput,
    approval_signer: WorkflowPolicyInput,
    role_policy_path: String,
    private_destination: String,
    approval_proofs: Vec<ApprovalProofInput>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReceiptSubjectInput {
    repository: String,
    commit: String,
    commit_sha256: String,
    tree: String,
    merged_pull_request: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WorkflowPolicyInput {
    repository: String,
    workflow_path: String,
    references: Vec<String>,
    issuer: String,
    transparency: LocalTransparency,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum LocalTransparency {
    PublicLog,
    TimestampOnly,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SourcePolicyInput {
    repository: String,
    workflow_path: String,
    event: String,
    source_ref: Option<String>,
    source_ref_prefix: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ApprovalProofInput {
    statement_path: String,
    bundle_path: String,
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum Error {
    #[error("offline verifier request is invalid")]
    Request,
    #[error("offline verifier result cannot be encoded")]
    Encode,
}

#[implements("FR-102-AC-3", "FR-102-AC-11")]
pub(crate) fn execute_with_report(bytes: &[u8]) -> Result<(Vec<u8>, String), Error> {
    let request = Request::decode(bytes).map_err(|_| Error::Request)?;
    let checks = request
        .checks
        .into_iter()
        .map(|check| {
            let id = check.id.clone();
            let route = check.route;
            let result = evaluate(&check);
            CheckResult {
                id,
                route,
                outcome: match result {
                    Ok(value) => Outcome::Domain { result: value },
                    Err(code) => Outcome::Refused { code },
                },
            }
        })
        .collect();
    let result = ResultDocument::new(checks);
    let mut line = result.encode().map_err(|_| Error::Encode)?;
    line.push(b'\n');
    Ok((line, result.plain_report()))
}

#[cfg(test)]
mod tests {
    use super::execute_with_report;
    use ix_trace_rs::trace;
    use serde_json::Value;

    #[test]
    #[trace("FR-102-AC-3", "FR-102-AC-11")]
    fn tc_offline_mixed_refusals_keep_order_and_report_each_slot() {
        let request = br#"{"protocol":"portable-evidence-check/v1","checks":[{"id":"first","route":"receipt","artifact":"fixture/receipt","trust":{"trust_root":"fixture/trust-anchor","expected_subject":"sha256:subject","expected_identity":"id","expected_issuer":"issuer"}},{"id":"middle","route":"release-attestation","artifact":"fixture/attestation","trust":{"trust_root":"fixture/trust-anchor","expected_subject":"sha256:subject","expected_identity":"id","expected_issuer":"issuer"}},{"id":"last","route":"signed-package","artifact":"fixture/package","trust":{"verification":{"expected_package_id":"fixture","expected_manifest_sha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","expected_evidence_set_sha256":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","evidence_set_path":"evidence.json","trusted_root_path":"fixture/trust.json","signer":{"repository":"example/repo","workflow_path":".github/workflows/release.yml","references":["refs/tags/v1"],"issuer":"https://issuer.example.test","transparency":"public_log"},"expected_subjects":[],"signed_statements":[],"required_statement_ids":[]}}}]}"#;
        let (line, report) = execute_with_report(request).expect("request is valid");
        let result: Value = serde_json::from_slice(&line).expect("result JSON");
        assert_eq!(result["checks"][0]["id"], "first");
        assert_eq!(result["checks"][1]["id"], "middle");
        assert_eq!(result["checks"][2]["id"], "last");
        assert!(report.contains("first [receipt] refused: trust_input_invalid"));
        assert!(report.contains("middle [release-attestation] refused: trust_input_invalid"));
        assert!(report.contains("last [signed-package] refused: trust_input_invalid"));
    }

    #[test]
    #[trace("FR-102-AC-4")]
    fn tc_offline_unsigned_local_tag_returns_existing_approval_status() {
        let directory = tempfile::tempdir().expect("temporary local repository");
        let repository = git2::Repository::init(directory.path()).expect("initialize local repo");
        let tree_id = repository
            .treebuilder(None)
            .expect("tree builder")
            .write()
            .expect("write tree");
        let tree = repository.find_tree(tree_id).expect("empty tree");
        let signer = git2::Signature::now("Offline Fixture", "fixture@example.test")
            .expect("fixture signature");
        let commit_id = repository
            .commit(Some("HEAD"), &signer, &signer, "fixture", &tree, &[])
            .expect("fixture commit");
        let commit = repository
            .find_commit(commit_id)
            .expect("fixture commit object");
        let object = commit.as_object();
        repository
            .tag("fixture", &object, &signer, "unsigned fixture\n", false)
            .expect("create unsigned tag");
        std::fs::write(directory.path().join("allowed-signers"), "")
            .expect("empty allowed-signers fixture");
        let request = serde_json::json!({
            "protocol": "portable-evidence-check/v1",
            "checks": [{
                "id": "unsigned-tag",
                "route": "approval-tag",
                "artifact": "unused",
                "trust": {
                    "repository": directory.path().display().to_string(),
                    "revision": "refs/tags/fixture",
                    "kind": "tag",
                    "allowed_signers": directory.path().join("allowed-signers").display().to_string(),
                    "record_id": "REG-EXAMPLE",
                    "record_digest": "sha256:0123456789abcdef"
                }
            }]
        });
        let bytes = serde_json::to_vec(&request).expect("request JSON");
        let (line, _) = execute_with_report(&bytes).expect("offline evaluation");
        let result: Value = serde_json::from_slice(&line).expect("result JSON");
        assert_eq!(
            result["checks"][0]["outcome"]["result"]["status"],
            "unsigned"
        );
        assert_eq!(result["checks"][0]["id"], "unsigned-tag");
    }

    #[test]
    #[trace("FR-102-AC-4")]
    fn tc_offline_signed_local_tag_uses_native_signature_and_approval_verifiers() {
        use ed25519_dalek::Signer as _;

        let directory = tempfile::tempdir().expect("temporary local repository");
        let repository = git2::Repository::init(directory.path()).expect("initialize local repo");
        let tree_id = repository
            .treebuilder(None)
            .expect("tree builder")
            .write()
            .expect("write tree");
        let tree = repository.find_tree(tree_id).expect("empty tree");
        let tagger = git2::Signature::now("Offline Fixture", "fixture@example.test")
            .expect("fixture signature");
        let commit_id = repository
            .commit(Some("HEAD"), &tagger, &tagger, "fixture", &tree, &[])
            .expect("fixture commit");
        let principal = "assessor@example.test";
        let key = ed25519_dalek::SigningKey::from_bytes(&[9; 32]);
        let key_data = ssh_key::public::KeyData::Ed25519(ssh_key::public::Ed25519PublicKey(
            key.verifying_key().to_bytes(),
        ));
        let public = ssh_key::PublicKey::from(key_data.clone());
        let record_id = "REG-EXAMPLE";
        let record_digest = "sha256:0123456789abcdef";
        let message = format!(
            "release approval\n\nApproved-Record-Id: {record_id}\nApproved-Record-Digest: {record_digest}\nSigned-off-meaning: reviewed\n"
        );
        let tagger_time = tagger.when();
        let payload = format!(
            "object {commit_id}\ntype commit\ntag fixture\ntagger Offline Fixture <fixture@example.test> {} +0000\n\n{message}",
            tagger_time.seconds()
        );
        let signed_data =
            ssh_key::SshSig::signed_data("git", ssh_key::HashAlg::Sha512, payload.as_bytes())
                .expect("OpenSSH signed-data encoding");
        let signed = key.sign(&signed_data);
        let encoded =
            ssh_key::Signature::new(ssh_key::Algorithm::Ed25519, signed.to_bytes().to_vec())
                .expect("OpenSSH signature encoding");
        let armored = ssh_key::SshSig::new(key_data, "git", ssh_key::HashAlg::Sha512, encoded)
            .expect("SSHSIG value")
            .to_pem(ssh_key::LineEnding::LF)
            .expect("SSHSIG PEM");
        let mut tag_object = payload.into_bytes();
        tag_object.extend_from_slice(armored.as_bytes());
        let tag_id = repository
            .odb()
            .expect("object database")
            .write(git2::ObjectType::Tag, &tag_object)
            .expect("write signed tag object");
        repository
            .reference("refs/tags/fixture", tag_id, true, "test fixture")
            .expect("write tag ref");
        let allowed_signers = directory.path().join("allowed-signers");
        std::fs::write(
            &allowed_signers,
            format!(
                "{principal} namespaces=\"git\" {}\n",
                public.to_openssh().unwrap()
            ),
        )
        .expect("write receiver trust snapshot");
        let request = serde_json::json!({
            "protocol": "portable-evidence-check/v1",
            "checks": [{
                "id": "signed-tag",
                "route": "approval-tag",
                "artifact": "unused",
                "trust": {
                    "repository": directory.path().display().to_string(),
                    "revision": "refs/tags/fixture",
                    "kind": "tag",
                    "allowed_signers": allowed_signers.display().to_string(),
                    "record_id": record_id,
                    "record_digest": record_digest
                }
            }]
        });
        let bytes = serde_json::to_vec(&request).expect("request JSON");
        let (line, _) = execute_with_report(&bytes).expect("offline evaluation");
        let result: Value = serde_json::from_slice(&line).expect("result JSON");
        assert_eq!(
            result["checks"][0]["outcome"]["result"]["status"],
            "approved"
        );
        assert_eq!(
            result["checks"][0]["outcome"]["result"]["approval"]["approver"],
            principal
        );
    }

    #[test]
    #[trace("FR-102-AC-9")]
    fn tc_offline_package_route_calls_existing_local_verifier() {
        let directory = tempfile::tempdir().expect("package directory");
        let root = directory.path().join("trust.json");
        std::fs::write(&root, "{}").expect("local trust fixture");
        let request = serde_json::json!({
            "protocol": "portable-evidence-check/v1",
            "checks": [{
                "id": "package",
                "route": "signed-package",
                "artifact": directory.path(),
                "trust": {
                    "verification": {
                        "expected_package_id": "fixture",
                        "expected_manifest_sha256": "a".repeat(64),
                        "expected_evidence_set_sha256": "b".repeat(64),
                        "evidence_set_path": "evidence-set.json",
                        "trusted_root_path": root,
                        "signer": {
                            "repository": "example/repository",
                            "workflow_path": ".github/workflows/release.yml",
                            "references": ["refs/tags/v1"],
                            "issuer": "https://issuer.example.test",
                            "transparency": "public_log"
                        },
                        "expected_subjects": [],
                        "signed_statements": [],
                        "required_statement_ids": []
                    }
                }
            }]
        });
        let bytes = serde_json::to_vec(&request).expect("request JSON");
        let (line, _) = execute_with_report(&bytes).expect("offline evaluation");
        let result: Value = serde_json::from_slice(&line).expect("result JSON");
        assert_eq!(result["checks"][0]["outcome"]["kind"], "refused");
        assert_eq!(
            result["checks"][0]["outcome"]["code"],
            "assurance_package_invalid"
        );
    }

    #[test]
    #[trace("FR-102-AC-7")]
    fn tc_offline_receipt_route_reads_local_note_absence_as_domain_result() {
        let directory = tempfile::tempdir().expect("local repository");
        let repository = git2::Repository::init(directory.path()).expect("initialize repository");
        let tree_id = repository
            .treebuilder(None)
            .expect("tree builder")
            .write()
            .expect("empty tree");
        let tree = repository.find_tree(tree_id).expect("empty tree");
        let signer = git2::Signature::now("Offline Fixture", "fixture@example.test")
            .expect("fixture signature");
        let commit_id = repository
            .commit(Some("HEAD"), &signer, &signer, "fixture", &tree, &[])
            .expect("fixture commit");
        let commit_bytes = repository
            .odb()
            .expect("object database")
            .read(commit_id)
            .expect("commit bytes")
            .data()
            .to_vec();
        let digest = engineering_assurance::attestation_signing::git_object_sha256(&commit_bytes);
        let request = serde_json::json!({
            "protocol": "portable-evidence-check/v1",
            "checks": [{
                "id": "receipt-absent",
                "route": "receipt",
                "artifact": directory.path(),
                "trust": {
                    "receipt": {
                        "trusted_root_path": directory.path().join("root.json"),
                        "note_ref": "refs/notes/assurance-receipts",
                        "subject": {
                            "repository": "example/repository",
                            "commit": commit_id.to_string(),
                            "commit_sha256": digest,
                            "tree": tree_id.to_string(),
                            "merged_pull_request": "example/repository#1"
                        },
                        "receipt_signer": {
                            "repository": "agent-ix/engineering-assurance",
                            "workflow_path": ".github/workflows/receipt.yml",
                            "references": ["refs/heads/main"],
                            "issuer": "https://issuer.example.test",
                            "transparency": "public_log"
                        },
                        "receipt_source": {
                            "repository": "example/repository",
                            "workflow_path": ".github/workflows/receipt.yml",
                            "event": "pull_request",
                            "source_ref": "refs/heads/main"
                        },
                        "approval_signer": {
                            "repository": "agent-ix/engineering-assurance",
                            "workflow_path": ".github/workflows/approval.yml",
                            "references": ["refs/heads/main"],
                            "issuer": "https://issuer.example.test",
                            "transparency": "public_log"
                        },
                        "role_policy_path": directory.path().join("role-policy.json"),
                        "private_destination": "fixture",
                        "approval_proofs": []
                    }
                }
            }]
        });
        let bytes = serde_json::to_vec(&request).expect("request JSON");
        let (line, report) = execute_with_report(&bytes).expect("offline receipt evaluation");
        let result: Value = serde_json::from_slice(&line).expect("result JSON");
        assert_eq!(result["checks"][0]["outcome"]["kind"], "domain");
        assert_eq!(
            result["checks"][0]["outcome"]["result"]["status"],
            "unverifiable"
        );
        assert_eq!(
            result["checks"][0]["outcome"]["result"]["reason"],
            "note_absent"
        );
        assert!(report.contains("receipt-absent [receipt] unverifiable"));
        assert!(report.contains("reason: note_absent"));
    }
}

fn evaluate(
    check: &engineering_assurance::offline_verify::Check,
) -> Result<serde_json::Value, String> {
    match check.route {
        Route::SignetResponse => {
            let trust: TrustInput = serde_json::from_value(check.trust.clone())
                .map_err(|_| "trust_input_invalid".to_owned())?;
            offline_signet_host::verify_path(&check.artifact, trust)
                .map_err(|error| error.code().to_owned())
        }
        Route::ApprovalTag => {
            let trust: GitTrust = serde_json::from_value(check.trust.clone())
                .map_err(|_| "trust_input_invalid".to_owned())?;
            if !Path::new(&trust.repository).is_absolute()
                || !Path::new(&trust.allowed_signers).is_absolute()
                || trust.revision.is_empty()
                || trust.kind != engineering_assurance::signature_verify::TargetKind::Tag
                || !engineering_assurance::approval_verify::is_record_value(&trust.record_id)
                || !engineering_assurance::approval_verify::is_record_value(&trust.record_digest)
            {
                return Err("trust_input_invalid".into());
            }
            let tag = crate::offline_git::read_tag(Path::new(&trust.repository), &trust.revision)
                .map_err(|_| "local_tag_unavailable".to_owned())?;
            if engineering_assurance::signature_verify::split_tag_object(&tag.object_bytes)
                .is_some_and(|split| {
                    split.format == engineering_assurance::signature_verify::SignatureFormat::Cms
                })
            {
                return verify_gitsign_tag(&trust, &tag.object_bytes);
            }
            let allowed_signers = read_bounded(Path::new(&trust.allowed_signers), 1_048_576)
                .map_err(|_| "allowed_signers_unavailable".to_owned())?;
            let verified = crate::offline_git::verify_tag_signature(
                &tag.object_bytes,
                &allowed_signers,
                tag.tagger_time.unwrap_or_else(current_epoch_seconds),
            )
            .map_err(|_| "tag_signature_unverifiable".to_owned())?;
            let parsed_trailers = std::str::from_utf8(&verified.message)
                .ok()
                .and_then(|message| git2::message_trailers_strs(message).ok())
                .map(|trailers| {
                    trailers
                        .iter()
                        .map(|(key, value)| format!("{key}: {value}\n"))
                        .collect::<String>()
                })
                .unwrap_or_default();
            let meaning =
                engineering_assurance::signature_verify::signed_off_meaning(&parsed_trailers);
            let verdict = verified.verdict.with_meaning(Some(meaning));
            use engineering_assurance::approval_verify::bind;
            let bindings = engineering_assurance::approval_verify::Bindings {
                record_id: bind(
                    &engineering_assurance::signature_verify::trailer_values(
                        &parsed_trailers,
                        engineering_assurance::approval_verify::RECORD_ID_TRAILER,
                    ),
                    &trust.record_id,
                ),
                record_digest: bind(
                    &engineering_assurance::signature_verify::trailer_values(
                        &parsed_trailers,
                        engineering_assurance::approval_verify::RECORD_DIGEST_TRAILER,
                    ),
                    &trust.record_digest,
                ),
            };
            let decision = engineering_assurance::approval_verify::decide(
                &verdict,
                Some(bindings),
                engineering_assurance::signature_verify::tagger_signed_at(&verified.payload),
            );
            serde_json::to_value(serde_json::json!({
                "status": decision.status,
                "reason": decision.reason,
                "approval": decision.approval,
                "tag": tag.name,
                "target": tag.target_id,
                "tagger_time": tag.tagger_time,
            }))
            .map_err(|_| "approval_result_encoding_failed".to_owned())
        }
        Route::SealedPackage => {
            let trust: LocalTrust = serde_json::from_value(check.trust.clone())
                .map_err(|_| "trust_input_invalid".to_owned())?;
            if !Path::new(&check.artifact).is_absolute() {
                return Err("trust_input_invalid".into());
            }
            let request: engineering_assurance::assurance_package::request::VerifyPayload =
                serde_json::from_value(
                    trust
                        .verification
                        .ok_or_else(|| "trust_input_invalid".to_owned())?,
                )
                .map_err(|_| "trust_input_invalid".to_owned())?;
            crate::assurance_package_host::verify_offline_package(
                Path::new(&check.artifact),
                &request,
            )
            .map_err(|error| error.code().to_owned())
        }
        Route::Receipt => {
            let trust: LocalTrust = serde_json::from_value(check.trust.clone())
                .map_err(|_| "trust_input_invalid".to_owned())?;
            let input = trust
                .receipt
                .ok_or_else(|| "trust_input_invalid".to_owned())?;
            verify_receipt(&check.artifact, input).map_err(|error| error.to_owned())
        }
        Route::AttestationSet => {
            let trust: LocalTrust = serde_json::from_value(check.trust.clone())
                .map_err(|_| "trust_input_invalid".to_owned())?;
            let input = trust
                .attestation
                .ok_or_else(|| "trust_input_invalid".to_owned())?;
            verify_attestation(&check.artifact, input).map_err(str::to_owned)
        }
    }
}

#[implements("FR-102-AC-8")]
fn verify_attestation(
    release_directory: &str,
    input: AttestationInput,
) -> Result<serde_json::Value, &'static str> {
    if !Path::new(release_directory).is_absolute()
        || !Path::new(&input.trusted_root_path).is_absolute()
        || !Path::new(&input.release_record_path).is_absolute()
        || input.repository.is_empty()
        || input.tag.is_empty()
        || input.commit.is_empty()
        || input.artifacts.is_empty()
    {
        return Err("trust_input_invalid");
    }
    let record_bytes = read_bounded(Path::new(&input.release_record_path), MAX_ARTIFACT_BYTES)
        .map_err(|_| "release_record_unavailable")?;
    let record_digest = format!(
        "sha256:{}",
        hex::encode(sha2::Sha256::digest(&record_bytes))
    );
    if input.release_tag.record_digest != record_digest
        || !Path::new(&input.release_tag.repository).is_absolute()
    {
        return Err("release_record_binding_mismatch");
    }
    let tag = crate::offline_git::read_tag(
        Path::new(&input.release_tag.repository),
        &input.release_tag.revision,
    )
    .map_err(|_| "release_tag_unavailable")?;
    if tag.target_id != input.commit || tag.name != input.tag {
        return Err("release_tag_subject_mismatch");
    }
    let release_check = engineering_assurance::offline_verify::Check {
        id: "release-tag-check".to_owned(),
        route: Route::ApprovalTag,
        artifact: input.release_tag.repository.clone(),
        trust: serde_json::to_value(&input.release_tag).map_err(|_| "trust_input_invalid")?,
    };
    let release_result = evaluate(&release_check).map_err(|_| "release_tag_not_approved")?;
    if release_result
        .get("status")
        .and_then(serde_json::Value::as_str)
        != Some("approved")
    {
        return Err("release_tag_not_approved");
    }
    let roles_satisfied = match input.approval_source {
        engineering_assurance::attestation_verify::ApprovalSource::SignedTag => true,
        engineering_assurance::attestation_verify::ApprovalSource::PerPrStatements => {
            let receipt = input.receipt.ok_or("release_roles_unavailable")?;
            let receipt_result = verify_receipt(&input.release_tag.repository, receipt)
                .map_err(|_| "release_roles_unavailable")?;
            receipt_result
                .get("status")
                .and_then(serde_json::Value::as_str)
                == Some("verified")
        }
    };
    if !roles_satisfied {
        return Err("release_roles_unsatisfied");
    }
    let root_bytes = read_bounded(Path::new(&input.trusted_root_path), 4 * 1024 * 1024)
        .map_err(|_| "trusted_root_unavailable")?;
    let root_text = std::str::from_utf8(&root_bytes).map_err(|_| "trusted_root_invalid")?;
    let root = sigstore_verify::trust_root::TrustedRoot::from_json(root_text)
        .map_err(|_| "trusted_root_invalid")?;
    let verifier = SigstoreBundleVerifier::new(&root).map_err(|_| "trusted_root_invalid")?;
    let signer_policy = workflow_policy(WorkflowPolicyInput {
        repository: input.signer.repository,
        workflow_path: input.signer.workflow_path,
        references: input.signer.references,
        issuer: input.signer.issuer,
        transparency: input.signer.transparency,
    })?;
    let source_policy = SourceWorkflowPolicy {
        repository: input.source.repository,
        workflow_path: input.source.workflow_path,
        event: input.source.event,
        source_ref: input.source.source_ref,
        source_ref_prefix: input.source.source_ref_prefix,
    };
    let artifacts = input
        .artifacts
        .iter()
        .map(|artifact| {
            let bytes = read_bounded(Path::new(&artifact.path), MAX_ARTIFACT_BYTES)
                .map_err(|_| "release_artifact_unavailable")?;
            Ok(engineering_assurance::attestation_verify::ArtifactSubject {
                name: artifact.name.clone(),
                sha256: hex::encode(sha2::Sha256::digest(bytes)),
            })
        })
        .collect::<Result<Vec<_>, &'static str>>()?;
    let provenance = read_signed_statement(&input.statements.provenance)?;
    let sbom = read_signed_statement(&input.statements.sbom)?;
    let test_result = read_signed_statement(&input.statements.test_result)?;
    let summary = read_signed_statement(&input.statements.summary)?;
    let input_digests = [
        canonical_digest(&provenance.payload)?,
        canonical_digest(&sbom.payload)?,
        canonical_digest(&test_result.payload)?,
    ];
    let expected = engineering_assurance::attestation_verify::ExpectedRelease {
        repository: input.repository,
        tag: input.tag,
        commit: input.commit,
        policy_uri: input.policy_uri,
        verifier_id: input.verifier_id,
        artifacts,
        input_digests,
        approval_source: input.approval_source,
    };
    engineering_assurance::attestation_verify::verify_release_attestation_set(
        &verifier,
        &signer_policy,
        &source_policy,
        &expected,
        engineering_assurance::attestation_verify::ReleaseVerdicts {
            release_verified: true,
            roles_satisfied,
            approval_source: input.approval_source,
        },
        engineering_assurance::attestation_verify::ReleaseInputs {
            provenance: engineering_assurance::attestation_verify::SignedStatement {
                payload: &provenance.payload,
                bundle_json: &provenance.bundle,
            },
            sbom: engineering_assurance::attestation_verify::SignedStatement {
                payload: &sbom.payload,
                bundle_json: &sbom.bundle,
            },
            test_result: engineering_assurance::attestation_verify::SignedStatement {
                payload: &test_result.payload,
                bundle_json: &test_result.bundle,
            },
        },
        engineering_assurance::attestation_verify::SignedStatement {
            payload: &summary.payload,
            bundle_json: &summary.bundle,
        },
    )
    .map_err(|_| "release_attestation_invalid")?;
    Ok(serde_json::json!({"status": "verified"}))
}

struct LocalSignedStatement {
    payload: Vec<u8>,
    bundle: String,
}

fn read_signed_statement(
    input: &StatementFilesInput,
) -> Result<LocalSignedStatement, &'static str> {
    if !Path::new(&input.payload_path).is_absolute() || !Path::new(&input.bundle_path).is_absolute()
    {
        return Err("trust_input_invalid");
    }
    let payload = read_bounded(Path::new(&input.payload_path), 16 * 1024 * 1024)
        .map_err(|_| "release_statement_unavailable")?;
    let bundle = read_bounded(Path::new(&input.bundle_path), 32 * 1024 * 1024)
        .map_err(|_| "release_statement_unavailable")?;
    let bundle = String::from_utf8(bundle).map_err(|_| "release_statement_invalid")?;
    Ok(LocalSignedStatement { payload, bundle })
}

fn canonical_digest(payload: &[u8]) -> Result<String, &'static str> {
    engineering_assurance::attestation_verify::canonical_digest(payload, |canonical| {
        Ok(hex::encode(sha2::Sha256::digest(canonical)))
    })
    .map_err(|_| "release_statement_invalid")
}

#[implements("FR-102-AC-5")]
fn verify_gitsign_tag(trust: &GitTrust, tag_object: &[u8]) -> Result<serde_json::Value, String> {
    let root_path = trust
        .trusted_root_path
        .as_deref()
        .ok_or("trust_input_invalid")?;
    let identity = trust
        .expected_identity
        .as_deref()
        .ok_or("trust_input_invalid")?;
    let issuer = trust
        .expected_issuer
        .as_deref()
        .ok_or("trust_input_invalid")?;
    let principal = trust.principal.as_deref().ok_or("trust_input_invalid")?;
    if !Path::new(root_path).is_absolute()
        || identity.is_empty()
        || issuer.is_empty()
        || principal.is_empty()
    {
        return Err("trust_input_invalid".into());
    }
    if crate::offline_git::repository_sets_gitsign_key(Path::new(&trust.repository))
        .map_err(|_| "local_repository_unavailable".to_owned())?
    {
        return Err("gitsign_repository_configuration_refused".into());
    }
    let root_bytes = read_bounded(Path::new(root_path), 4 * 1024 * 1024)
        .map_err(|_| "trusted_root_unavailable".to_owned())?;
    let root = std::str::from_utf8(&root_bytes).map_err(|_| "trusted_root_invalid".to_owned())?;
    let (artifact, bundle) = match crate::approval_rekor::extract_bound(tag_object) {
        crate::approval_rekor::EmbeddedEntry::Bundle { artifact, bundle } => (artifact, bundle),
        crate::approval_rekor::EmbeddedEntry::Missing => {
            return Err("gitsign_rekor_entry_missing".into());
        }
        crate::approval_rekor::EmbeddedEntry::Invalid => {
            return Err("gitsign_cms_invalid".into());
        }
    };
    let integrated_time =
        crate::approval_rekor::verify_for_identity(&bundle, &artifact, root, identity, issuer)
            .ok_or_else(|| "gitsign_evidence_invalid".to_owned())?;
    let gitsign_identity = engineering_assurance::signature_verify::GitsignIdentity::new(
        identity.to_owned(),
        issuer.to_owned(),
    )
    .ok_or_else(|| "trust_input_invalid".to_owned())?;
    let entry = engineering_assurance::signature_verify::RegistryEntry::new(
        identity.to_owned(),
        issuer.to_owned(),
        principal.to_owned(),
    )
    .ok_or_else(|| "trust_input_invalid".to_owned())?;
    let registry = engineering_assurance::signature_verify::IdentityRegistry::new(vec![entry])
        .ok_or_else(|| "trust_input_invalid".to_owned())?;
    let gitsign_trust =
        engineering_assurance::signature_verify::GitsignTrust::new(gitsign_identity, registry);
    let verdict = engineering_assurance::signature_verify::classify_verified_gitsign(
        engineering_assurance::signature_verify::TargetKind::Tag,
        &gitsign_trust,
    );
    let split = engineering_assurance::signature_verify::split_tag_object(tag_object)
        .ok_or_else(|| "gitsign_cms_invalid".to_owned())?;
    let parsed_trailers = std::str::from_utf8(
        engineering_assurance::signature_verify::object_message(split.payload),
    )
    .ok()
    .and_then(|message| git2::message_trailers_strs(message).ok())
    .map(|trailers| {
        trailers
            .iter()
            .map(|(key, value)| format!("{key}: {value}\n"))
            .collect::<String>()
    })
    .unwrap_or_default();
    let meaning = engineering_assurance::signature_verify::signed_off_meaning(&parsed_trailers);
    let verdict = verdict.with_meaning(Some(meaning));
    let bind = engineering_assurance::approval_verify::bind;
    let bindings = engineering_assurance::approval_verify::Bindings {
        record_id: bind(
            &engineering_assurance::signature_verify::trailer_values(
                &parsed_trailers,
                engineering_assurance::approval_verify::RECORD_ID_TRAILER,
            ),
            &trust.record_id,
        ),
        record_digest: bind(
            &engineering_assurance::signature_verify::trailer_values(
                &parsed_trailers,
                engineering_assurance::approval_verify::RECORD_DIGEST_TRAILER,
            ),
            &trust.record_digest,
        ),
    };
    let decision = engineering_assurance::approval_verify::decide(
        &verdict,
        Some(bindings),
        engineering_assurance::signature_verify::tagger_signed_at(&split.payload),
    );
    serde_json::to_value(serde_json::json!({
        "status": decision.status,
        "reason": decision.reason,
        "approval": decision.approval,
        "integrated_time": integrated_time,
    }))
    .map_err(|_| "approval_result_encoding_failed".into())
}

#[implements("FR-102-AC-7")]
fn verify_receipt(
    repository_path: &str,
    input: ReceiptInput,
) -> Result<serde_json::Value, &'static str> {
    if !Path::new(repository_path).is_absolute()
        || !Path::new(&input.trusted_root_path).is_absolute()
        || !Path::new(&input.role_policy_path).is_absolute()
        || input.note_ref.is_empty()
        || input.private_destination.is_empty()
    {
        return Err("trust_input_invalid");
    }
    let repository =
        git2::Repository::open(repository_path).map_err(|_| "local_repository_unavailable")?;
    if repository.is_shallow() {
        return Err("local_repository_unavailable");
    }
    let commit_id =
        git2::Oid::from_str(&input.subject.commit).map_err(|_| "trust_input_invalid")?;
    let commit = repository
        .find_commit(commit_id)
        .map_err(|_| "local_commit_unavailable")?;
    if commit.tree_id().to_string() != input.subject.tree {
        return Err("local_commit_subject_mismatch");
    }
    let commit_bytes = repository
        .odb()
        .map_err(|_| "local_commit_unavailable")?
        .read(commit_id)
        .map_err(|_| "local_commit_unavailable")?
        .data()
        .to_vec();
    if engineering_assurance::attestation_signing::git_object_sha256(&commit_bytes)
        != input.subject.commit_sha256
    {
        return Err("local_commit_subject_mismatch");
    }
    let note = match repository.find_note(Some(&input.note_ref), commit_id) {
        Ok(note) => note,
        Err(error) if error.code() == git2::ErrorCode::NotFound => {
            return serde_json::to_value(engineering_assurance::receipt::ReceiptVerifyResult {
                protocol: engineering_assurance::receipt::VERIFY_RESULT_PROTOCOL.to_owned(),
                status: engineering_assurance::receipt::ReceiptStatus::Unverifiable,
                reason: Some(engineering_assurance::receipt::UnverifiableReason::NoteAbsent),
            })
            .map_err(|_| "receipt_result_encoding_failed");
        }
        Err(_) => return Err("local_receipt_note_unreadable"),
    };
    let groups =
        engineering_assurance::receipt::ReceiptBundleSet::parse_note_groups(note.message_bytes())
            .map_err(|_| "local_receipt_note_invalid")?;
    let root_bytes = read_bounded(Path::new(&input.trusted_root_path), 4 * 1024 * 1024)
        .map_err(|_| "trusted_root_unavailable")?;
    let root_text = std::str::from_utf8(&root_bytes).map_err(|_| "trusted_root_invalid")?;
    let root = sigstore_verify::trust_root::TrustedRoot::from_json(root_text)
        .map_err(|_| "trusted_root_invalid")?;
    let verifier = SigstoreBundleVerifier::new(&root).map_err(|_| "trusted_root_invalid")?;
    let receipt_signer = workflow_policy(input.receipt_signer)?;
    let approval_signer = workflow_policy(input.approval_signer)?;
    let source = SourceWorkflowPolicy {
        repository: input.receipt_source.repository,
        workflow_path: input.receipt_source.workflow_path,
        event: input.receipt_source.event,
        source_ref: input.receipt_source.source_ref,
        source_ref_prefix: input.receipt_source.source_ref_prefix,
    };
    let policy_bytes = read_bounded(Path::new(&input.role_policy_path), 1024 * 1024)
        .map_err(|_| "role_policy_unavailable")?;
    let role_policy: engineering_assurance::approval_gate::RolePolicy =
        serde_json::from_slice(&policy_bytes).map_err(|_| "role_policy_invalid")?;
    let mut retained = Vec::with_capacity(input.approval_proofs.len());
    for proof in input.approval_proofs {
        if !Path::new(&proof.statement_path).is_absolute()
            || !Path::new(&proof.bundle_path).is_absolute()
        {
            return Err("trust_input_invalid");
        }
        let statement_bytes = read_bounded(Path::new(&proof.statement_path), 4 * 1024 * 1024)
            .map_err(|_| "approval_proof_unavailable")?;
        let bundle_bytes = read_bounded(Path::new(&proof.bundle_path), 4 * 1024 * 1024)
            .map_err(|_| "approval_proof_unavailable")?;
        let signature_bundle =
            String::from_utf8(bundle_bytes).map_err(|_| "approval_proof_invalid")?;
        retained.push(engineering_assurance::record_sink::sink::RetainedApprovalStatement {
            statement_bytes,
            signature_bundle,
            publish_outcome: engineering_assurance::record_sink::sink::ApprovalStatementPublishOutcome::Published,
        });
    }
    let reader = OfflineApprovalReader { retained };
    let subject = engineering_assurance::receipt::ExpectedReceiptSubject {
        repository: input.subject.repository,
        commit: input.subject.commit,
        commit_sha256: input.subject.commit_sha256,
        tree: input.subject.tree,
        merged_pull_request: input.subject.merged_pull_request,
    };
    let context = engineering_assurance::receipt::ReceiptVerificationContext {
        subject: &subject,
        receipt_signer: &receipt_signer,
        receipt_source: &source,
        approval_signer: &approval_signer,
        role_policy: &role_policy,
        approval_reader: &reader,
        private_destination: &input.private_destination,
        verifier: &verifier,
    };
    let status = engineering_assurance::receipt::verify_receipt_groups(&groups, &context)
        .map_err(|_| "local_receipt_note_invalid")?;
    serde_json::to_value(engineering_assurance::receipt::ReceiptVerifyResult {
        protocol: engineering_assurance::receipt::VERIFY_RESULT_PROTOCOL.to_owned(),
        status,
        reason: None,
    })
    .map_err(|_| "receipt_result_encoding_failed")
}

fn workflow_policy(input: WorkflowPolicyInput) -> Result<WorkflowIdentityPolicy, &'static str> {
    let valid_repository = input.repository.split('/').count() == 2
        && input.repository.split('/').all(|part| !part.is_empty());
    if !valid_repository
        || !input.workflow_path.starts_with(".github/workflows/")
        || input.workflow_path.contains("..")
        || input.references.is_empty()
        || input.issuer.is_empty()
    {
        return Err("trust_input_invalid");
    }
    Ok(WorkflowIdentityPolicy {
        repository: input.repository,
        workflow_path: input.workflow_path,
        references: input.references.into_iter().collect(),
        reference_prefixes: std::collections::BTreeSet::new(),
        issuer: input.issuer,
        transparency: match input.transparency {
            LocalTransparency::PublicLog => {
                engineering_assurance::attestation_signing::TransparencyRequirement::PublicLog
            }
            LocalTransparency::TimestampOnly => {
                engineering_assurance::attestation_signing::TransparencyRequirement::TimestampOnly
            }
        },
    })
}

struct OfflineApprovalReader {
    retained: Vec<engineering_assurance::record_sink::sink::RetainedApprovalStatement>,
}

impl engineering_assurance::record_sink::sink::ApprovalStatementReader for OfflineApprovalReader {
    fn lookup_approval_statements(
        &self,
        _destination: &str,
        _lookup: engineering_assurance::approval_statement::ApprovalStatementLookup<'_>,
    ) -> Result<
        Vec<engineering_assurance::record_sink::sink::RetainedApprovalStatement>,
        engineering_assurance::record_sink::sink::ApprovalStatementReadError,
    > {
        Ok(self.retained.clone())
    }
}

fn read_artifact(path: &str) -> Result<Vec<u8>, ()> {
    let path = Path::new(path);
    if !path.is_absolute()
        || !path
            .symlink_metadata()
            .map_err(|_| ())?
            .file_type()
            .is_file()
    {
        return Err(());
    }
    let file = File::open(path).map_err(|_| ())?;
    let metadata = file.metadata().map_err(|_| ())?;
    if !metadata.is_file() || metadata.len() > MAX_ARTIFACT_BYTES {
        return Err(());
    }
    let mut bytes = Vec::with_capacity(usize::try_from(metadata.len()).map_err(|_| ())?);
    file.take(MAX_ARTIFACT_BYTES.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|_| ())?;
    if u64::try_from(bytes.len()).map_err(|_| ())? > MAX_ARTIFACT_BYTES {
        return Err(());
    }
    Ok(bytes)
}

fn read_bounded(path: &Path, limit: u64) -> Result<Vec<u8>, ()> {
    if !path.is_absolute()
        || !path
            .symlink_metadata()
            .map_err(|_| ())?
            .file_type()
            .is_file()
    {
        return Err(());
    }
    let file = File::open(path).map_err(|_| ())?;
    let metadata = file.metadata().map_err(|_| ())?;
    if !metadata.is_file() || metadata.len() > limit {
        return Err(());
    }
    let mut bytes = Vec::with_capacity(usize::try_from(metadata.len()).map_err(|_| ())?);
    file.take(limit.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|_| ())?;
    if u64::try_from(bytes.len()).map_err(|_| ())? > limit {
        return Err(());
    }
    Ok(bytes)
}

fn current_epoch_seconds() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|duration| i64::try_from(duration.as_secs()).ok())
        .unwrap_or(0)
}
