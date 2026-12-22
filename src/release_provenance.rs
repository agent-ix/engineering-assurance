// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Offline verification of authenticated GitLab release-job context (FR-111).

use ix_trace_rs::implements;
use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode, decode_header, jwk::JwkSet};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{SystemTime, UNIX_EPOCH},
};

/// Receiver-owned policy for admitting a release job from a configured provider.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ProviderRunPolicy {
    /// Exact token issuer.
    pub issuer: String,
    /// Exact token audience requested by the release job.
    pub audience: String,
    /// Stable project identifier.
    pub project_id: String,
    /// Exact project path from the provider token.
    pub project_path: String,
    /// Protected release ref, such as `refs/tags/v1.2.3`.
    pub protected_ref: String,
    /// Exact top-level pipeline configuration URI.
    pub config_uri: String,
    /// Exact SHA of the top-level pipeline configuration.
    pub config_sha: String,
    /// Receiver-pinned JSON Web Key Set. No network lookup is made.
    pub jwks_json: String,
}

/// Non-secret provider claims retained in a signed release-run assertion.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ProviderRunAssertion {
    /// Authenticated provider issuer.
    pub issuer: String,
    /// Authenticated token audience.
    pub audience: String,
    /// Stable project identifier.
    pub project_id: String,
    /// Project path at job execution time.
    pub project_path: String,
    /// Exact release source commit.
    pub commit_sha: String,
    /// Fully qualified Git ref.
    pub ref_path: String,
    /// Whether the provider marked the ref protected.
    pub ref_protected: bool,
    /// Provider pipeline identifier.
    pub pipeline_id: String,
    /// Provider job identifier; retries receive another job id.
    pub job_id: String,
    /// Unique token id used as the signer replay key.
    pub jti: String,
    /// Authenticated top-level CI configuration URI.
    pub config_uri: String,
    /// Authenticated top-level CI configuration commit.
    pub config_sha: String,
    /// Token issue time in Unix seconds. This is a provider assertion, not a trusted signing time.
    pub issued_at: u64,
    /// Signer's claimed admission time, bound by SSHSIG to the statement.
    pub admitted_at: u64,
}

/// Error returned when a provider job token or receiver policy is invalid.
#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
#[error("GitLab release-job identity is invalid")]
pub struct GitLabIdentityError;

#[derive(Debug, Deserialize)]
struct GitLabClaims {
    iss: String,
    aud: Audience,
    exp: u64,
    nbf: u64,
    iat: u64,
    jti: String,
    project_id: String,
    project_path: String,
    sha: String,
    ref_path: String,
    ref_protected: String,
    pipeline_id: String,
    job_id: String,
    ci_config_ref_uri: Option<String>,
    ci_config_sha: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum Audience {
    One(String),
    Many(Vec<String>),
}

impl Audience {
    fn contains(&self, expected: &str) -> bool {
        match self {
            Self::One(value) => value == expected,
            Self::Many(values) => values.iter().any(|value| value == expected),
        }
    }
}

const OFFLINE_RELEASE_REQUEST_PROTOCOL: &str = "release-sign-request/v1";

/// One locally signed, token-bound human role approval.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SignedRoleApproval {
    /// SSH allowed-signers principal identifying the approving human.
    pub principal: String,
    /// Required role named by the approval.
    pub role: String,
    /// Approval meaning retained for audit.
    pub meaning: String,
    /// RFC3339 signing time supplied inside the signed bytes.
    pub timestamp: String,
    /// Change reference covered by the approval.
    pub change_reference: String,
    /// OpenSSH SSHSIG detached signature, armored text.
    pub signature: String,
}

/// Canonical binding covered by each role approval signature.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RoleEvidenceRecord {
    /// Closed evidence protocol.
    pub protocol: String,
    /// Authenticated token project id.
    pub project_id: String,
    /// Authenticated token project path.
    pub project_path: String,
    /// Authenticated token source commit.
    pub commit_sha: String,
    /// Authenticated token pipeline id.
    pub pipeline_id: String,
    /// Authenticated token job id.
    pub job_id: String,
    /// Authenticated token id.
    pub jti: String,
    /// Independently signed approvals.
    pub approvals: Vec<SignedRoleApproval>,
}

/// Complete retained Test Result statement signed by the protected CI job.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SignedTestResultEvidence {
    /// Closed evidence protocol.
    pub protocol: String,
    /// Claims copied from the authenticated provider token.
    pub project_id: String,
    /// Claims copied from the authenticated provider token.
    pub project_path: String,
    /// Claims copied from the authenticated provider token.
    pub commit_sha: String,
    /// Claims copied from the authenticated provider token.
    pub pipeline_id: String,
    /// Claims copied from the authenticated provider token.
    pub job_id: String,
    /// Claims copied from the authenticated provider token.
    pub jti: String,
    /// Full in-toto Test Result statement, including subjects.
    pub statement: serde_json::Value,
    /// Receiver-pinned CI evidence principal.
    pub principal: String,
    /// OpenSSH SSHSIG over all fields except this signature.
    pub signature: String,
}

/// Run all protected release gates and internally assemble/sign one release set.
/// The request contains no verdict booleans or caller-created in-toto statements.
#[implements("FR-111-AC-4", "FR-111-AC-5", "FR-111-AC-6")]
pub fn produce_offline_release_attempt(
    request: &OfflineReleaseProductionRequest,
    receiver: &OfflineReleaseReceiverConfig,
) -> Result<SignedReleaseAttempt, OfflineReleaseError> {
    produce_offline_release_attempt_with_gates(request, receiver, sha256_hex, run_internal_gate)
}

fn sha256_hex(bytes: &[u8]) -> Result<String, ()> {
    Ok(Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

#[implements("FR-111-AC-4")]
fn verify_gitlab_role_evidence(
    path: &Path,
    allowed_signers_path: &Path,
    policy: &crate::approval_gate::RolePolicy,
    run: &ProviderRunAssertion,
) -> Result<(), OfflineReleaseError> {
    let evidence: RoleEvidenceRecord =
        serde_json::from_slice(&read_bounded(path, 4 * 1024 * 1024)?)
            .map_err(|_| OfflineReleaseError)?;
    if evidence.protocol != "provider-role-evidence/v1"
        || evidence.project_id != run.project_id
        || evidence.project_path != run.project_path
        || evidence.commit_sha != run.commit_sha
        || evidence.pipeline_id != run.pipeline_id
        || evidence.job_id != run.job_id
        || evidence.jti != run.jti
        || evidence.approvals.is_empty()
        || evidence.approvals.len() > 128
        || crate::approval_gate::validate_policy(policy).is_err()
    {
        return Err(OfflineReleaseError);
    }
    let mut approvals = Vec::with_capacity(evidence.approvals.len());
    let mut account_types = BTreeMap::new();
    for item in &evidence.approvals {
        if !policy.roles.get(&item.role).is_some_and(|principals| {
            principals.iter().any(|name| {
                policy.individuals.get(name).is_some_and(|accounts| {
                    accounts.iter().any(|account| {
                        account.source == "provider-local" && account.id == item.principal
                    })
                })
            })
        }) {
            return Err(OfflineReleaseError);
        }
        let unsigned = serde_json::json!({
            "protocol": evidence.protocol,
            "project_id": evidence.project_id,
            "project_path": evidence.project_path,
            "commit_sha": evidence.commit_sha,
            "pipeline_id": evidence.pipeline_id,
            "job_id": evidence.job_id,
            "jti": evidence.jti,
            "approval": {
                "principal": item.principal,
                "role": item.role,
                "meaning": item.meaning,
                "timestamp": item.timestamp,
                "change_reference": item.change_reference,
            }
        });
        let bytes = serde_json_canonicalizer::to_vec(&unsigned).map_err(|_| OfflineReleaseError)?;
        verify_ssh_signature_bytes(
            &bytes,
            &item.signature,
            allowed_signers_path,
            &item.principal,
            "provider-role-approval-v1",
        )?;
        let account = crate::approval_gate::AccountRef {
            source: "provider-local".to_owned(),
            id: item.principal.clone(),
        };
        account_types.insert(account.clone(), crate::approval_gate::AccountType::Human);
        approvals.push(crate::approval_gate::Approval {
            source: "provider-local".to_owned(),
            account,
            human: true,
            role: item.role.clone(),
            meaning: item.meaning.clone(),
            timestamp: item.timestamp.clone(),
            commit: run.commit_sha.clone(),
            pull_request: item.change_reference.clone(),
        });
    }
    for account in policy.individuals.values().flatten() {
        if account.source == "provider-local" {
            account_types
                .entry(account.clone())
                .or_insert(crate::approval_gate::AccountType::Human);
        }
    }
    let result = crate::approval_gate::evaluate(policy, &approvals, &account_types);
    if result.status != crate::approval_gate::GateStatus::Satisfied {
        return Err(OfflineReleaseError);
    }
    Ok(())
}

fn verify_ssh_signature_bytes(
    bytes: &[u8],
    signature: &str,
    allowed_signers_path: &Path,
    principal: &str,
    namespace: &str,
) -> Result<(), OfflineReleaseError> {
    let directory = tempfile::tempdir().map_err(|_| OfflineReleaseError)?;
    let signature_path = directory.path().join("evidence.sig");
    fs::write(&signature_path, signature).map_err(|_| OfflineReleaseError)?;
    let mut child = Command::new("ssh-keygen")
        .args(["-Y", "verify", "-f"])
        .arg(allowed_signers_path)
        .args(["-I", principal, "-n", namespace, "-s"])
        .arg(signature_path)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| OfflineReleaseError)?;
    child
        .stdin
        .take()
        .ok_or(OfflineReleaseError)?
        .write_all(bytes)
        .map_err(|_| OfflineReleaseError)?;
    if !child.wait().map_err(|_| OfflineReleaseError)?.success() {
        return Err(OfflineReleaseError);
    }
    Ok(())
}

#[implements("FR-111-AC-4")]
fn verify_gitlab_test_evidence(
    path: &Path,
    allowed_signers_path: &Path,
    expected_principal: &str,
    run: &ProviderRunAssertion,
    expected: &OfflineReleaseExpectations,
) -> Result<serde_json::Value, OfflineReleaseError> {
    let evidence: SignedTestResultEvidence =
        serde_json::from_slice(&read_bounded(path, 8 * 1024 * 1024)?)
            .map_err(|_| OfflineReleaseError)?;
    if evidence.protocol != "provider-test-evidence/v1"
        || evidence.project_id != run.project_id
        || evidence.project_path != run.project_path
        || evidence.commit_sha != run.commit_sha
        || evidence.pipeline_id != run.pipeline_id
        || evidence.job_id != run.job_id
        || evidence.jti != run.jti
        || evidence.principal != expected_principal
        || expected_principal.is_empty()
    {
        return Err(OfflineReleaseError);
    }
    let unsigned = serde_json::json!({
        "protocol": evidence.protocol,
        "project_id": evidence.project_id,
        "project_path": evidence.project_path,
        "commit_sha": evidence.commit_sha,
        "pipeline_id": evidence.pipeline_id,
        "job_id": evidence.job_id,
        "jti": evidence.jti,
        "statement": evidence.statement,
        "principal": evidence.principal,
    });
    let bytes = serde_json_canonicalizer::to_vec(&unsigned).map_err(|_| OfflineReleaseError)?;
    verify_ssh_signature_bytes(
        &bytes,
        &evidence.signature,
        allowed_signers_path,
        expected_principal,
        "provider-test-evidence-v1",
    )?;
    checked_test_predicate(&evidence.statement, expected)
}

fn produce_offline_release_attempt_with_gates(
    request: &OfflineReleaseProductionRequest,
    receiver: &OfflineReleaseReceiverConfig,
    digest_canonical_bytes: impl Fn(&[u8]) -> Result<String, ()>,
    mut run_gate: impl FnMut(&str, &serde_json::Value) -> Result<serde_json::Value, OfflineReleaseError>,
) -> Result<SignedReleaseAttempt, OfflineReleaseError> {
    if request.protocol != OFFLINE_RELEASE_REQUEST_PROTOCOL
        || !request.repository.is_absolute()
        || !request.repository.is_dir()
        || request.artifact_paths.is_empty()
        || request.artifact_paths.len() > 4096
        || request.token.len() > 128 * 1024
        || receiver.run_policy.jwks_json.len() > 1024 * 1024
        || receiver.record_path.is_empty()
    {
        return Err(OfflineReleaseError);
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| OfflineReleaseError)?
        .as_secs();
    let claimed_tag = receiver
        .run_policy
        .protected_ref
        .strip_prefix("refs/tags/")
        .ok_or(OfflineReleaseError)?;
    let tag_commit = Command::new("git")
        .arg("-C")
        .arg(&request.repository)
        .args(["rev-parse", "--verify", "--end-of-options"])
        .arg(format!("refs/tags/{claimed_tag}^{{commit}}"))
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|_| OfflineReleaseError)?;
    if !tag_commit.status.success() {
        return Err(OfflineReleaseError);
    }
    let checkout_commit = String::from_utf8(tag_commit.stdout)
        .map_err(|_| OfflineReleaseError)?
        .trim()
        .to_owned();
    let admitted =
        verify_gitlab_release_token(&request.token, &receiver.run_policy, &checkout_commit, now)
            .map_err(|_| OfflineReleaseError)?;
    let tag = admitted
        .ref_path
        .strip_prefix("refs/tags/")
        .ok_or(OfflineReleaseError)?;
    let allowed_signers = receiver.allowed_signers_path.to_string_lossy();
    let release_request = serde_json::json!({
        "protocol": "engineering-assurance.release-verify-request/v1",
        "repository": request.repository,
        "tag": tag,
        "record_path": receiver.record_path,
        "allowed_signers": allowed_signers,
        "gitsign": null,
        "identity_registry": receiver.identity_registry,
    });
    let release = run_gate("release-verify", &release_request)?;
    if release.get("status").and_then(serde_json::Value::as_str) != Some("released")
        || release.get("release").is_none()
        || release.get("release_commit").and_then(serde_json::Value::as_str)
            != Some(admitted.commit_sha.as_str())
        || checkout_commit != admitted.commit_sha
    {
        return Err(OfflineReleaseError);
    }
    verify_gitlab_role_evidence(
        &request.role_evidence_path,
        &receiver.allowed_signers_path,
        &receiver.role_policy,
        &admitted,
    )?;

    let expected = expected_release_subjects(
        &admitted.commit_sha,
        &request.repository.join("release-artifacts"),
        &request.artifact_paths,
    )?;
    let sbom_bytes = read_bounded(&request.sbom_path, 64 * 1024 * 1024)?;
    let sbom = verify_signed_release_sbom_binding(&release, &request.repository, &sbom_bytes)?;
    let test_predicate = verify_gitlab_test_evidence(
        &request.test_result_path,
        &receiver.allowed_signers_path,
        &receiver.test_evidence_principal,
        &admitted,
        &expected,
    )?;
    let subjects = expected.artifact_subjects.clone();
    let statement = |predicate_type: &str, predicate| crate::attestation_signing::StatementV1 {
        type_: crate::attestation_signing::STATEMENT_V1_TYPE.to_owned(),
        subject: subjects.clone(),
        predicate_type: predicate_type.to_owned(),
        predicate: serde_json::from_value(predicate).expect("JSON object predicate is valid"),
    };
    let source_statements = [
        statement(
            crate::attestation_verify::PROVENANCE_PREDICATE,
            serde_json::json!({
                "buildDefinition": {
                    "buildType": concat!("https:", "//schemas.agent-ix.org/agent-ix/engineering-assurance-release-build/v1"),
                    "externalParameters": {
                        "project_id": admitted.project_id,
                        "project_path": admitted.project_path,
                        "source_commit": admitted.commit_sha,
                        "protected_ref": admitted.ref_path,
                        "config_uri": admitted.config_uri,
                        "config_sha": admitted.config_sha,
                    },
                    "resolvedDependencies": [{
                        "uri": format!(concat!("git+https:", "//gitlab.com/{}@{}"), admitted.project_path, admitted.commit_sha),
                        "digest": {"gitCommit": admitted.commit_sha}
                    }]
                },
                "runDetails": {
                    "builder": {"id": admitted.config_uri},
                    "metadata": {
                        "invocationId": format!("{}:{}", admitted.pipeline_id, admitted.job_id)
                    },
                    "byproducts": []
                }
            }),
        ),
        statement(crate::attestation_verify::CYCLONEDX_PREDICATE, sbom),
        statement(
            crate::attestation_verify::TEST_RESULT_PREDICATE,
            test_predicate,
        ),
    ];
    let facts = crate::attestation_verify::SummaryFacts {
        repository: admitted.project_path.clone(),
        tag: tag.to_owned(),
        commit: admitted.commit_sha.clone(),
        policy_uri: format!(
            concat!(
                "https:",
                "//gitlab.com/{}/-/blob/{}/.engineering-assurance/approval-policy.json"
            ),
            admitted.project_path, receiver.base_branch
        ),
        verifier_id: format!(
            "provider:{}:{}:{}",
            admitted.project_id, admitted.pipeline_id, admitted.job_id
        ),
        resource_uri: Some(format!(
            concat!("https:", "//gitlab.com/{}/-/tree/{}"),
            admitted.project_path, tag
        )),
        time_verified: time::OffsetDateTime::from_unix_timestamp(
            i64::try_from(admitted.admitted_at).map_err(|_| OfflineReleaseError)?,
        )
        .map_err(|_| OfflineReleaseError)?
        .format(&time::format_description::well_known::Rfc3339)
        .map_err(|_| OfflineReleaseError)?,
        verdicts: crate::attestation_verify::ReleaseVerdicts {
            release_verified: true,
            roles_satisfied: true,
            approval_source: crate::attestation_verify::ApprovalSource::PerPrStatements,
        },
    };
    sign_offline_release_attempt(
        &request.token,
        &receiver.run_policy,
        &admitted.commit_sha,
        &receiver.signer,
        &expected,
        &facts,
        source_statements,
        digest_canonical_bytes,
    )
}

#[implements("FR-111-AC-5")]
fn verify_signed_release_sbom_binding(
    release_result: &serde_json::Value,
    repository: &Path,
    supplied_bytes: &[u8],
) -> Result<serde_json::Value, OfflineReleaseError> {
    let commit = release_result
        .get("release_commit")
        .and_then(serde_json::Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or(OfflineReleaseError)?;
    let binding = release_result
        .get("release")
        .and_then(|release| release.get("sbom_artifact"))
        .ok_or(OfflineReleaseError)?;
    let artifact_ref = binding
        .get("artifact_ref")
        .and_then(serde_json::Value::as_str)
        .ok_or(OfflineReleaseError)?;
    let media_type = binding
        .get("media_type")
        .and_then(serde_json::Value::as_str)
        .ok_or(OfflineReleaseError)?;
    let digest = binding
        .get("digest")
        .and_then(serde_json::Value::as_str)
        .ok_or(OfflineReleaseError)?;
    if artifact_ref.is_empty()
        || artifact_ref.starts_with('/')
        || artifact_ref.contains('\\')
        || artifact_ref
            .split('/')
            .any(|segment| segment.is_empty() || segment == "." || segment == "..")
        || media_type != "application/vnd.cyclonedx+json"
    {
        return Err(OfflineReleaseError);
    }
    let committed = Command::new("git")
        .arg("-C")
        .arg(repository)
        .args(["show", "--no-ext-diff"])
        .arg(format!("{commit}:{artifact_ref}"))
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|_| OfflineReleaseError)?;
    if !committed.status.success() || committed.stdout != supplied_bytes {
        return Err(OfflineReleaseError);
    }
    let actual_digest = format!(
        "sha256:{}",
        sha256_hex(supplied_bytes).map_err(|_| OfflineReleaseError)?
    );
    if digest != actual_digest {
        return Err(OfflineReleaseError);
    }
    let sbom: serde_json::Value =
        serde_json::from_slice(supplied_bytes).map_err(|_| OfflineReleaseError)?;
    if sbom.get("bomFormat").and_then(serde_json::Value::as_str) != Some("CycloneDX") {
        return Err(OfflineReleaseError);
    }
    Ok(sbom)
}

fn read_bounded(path: &Path, limit: u64) -> Result<Vec<u8>, OfflineReleaseError> {
    let metadata = fs::symlink_metadata(path).map_err(|_| OfflineReleaseError)?;
    if metadata.file_type().is_symlink() || !metadata.is_file() || metadata.len() > limit {
        return Err(OfflineReleaseError);
    }
    let file = fs::File::open(path).map_err(|_| OfflineReleaseError)?;
    let opened = file.metadata().map_err(|_| OfflineReleaseError)?;
    if !opened.is_file() || opened.len() > limit {
        return Err(OfflineReleaseError);
    }
    let mut bytes = Vec::with_capacity(opened.len() as usize);
    file.take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| OfflineReleaseError)?;
    if bytes.len() as u64 > limit {
        return Err(OfflineReleaseError);
    }
    Ok(bytes)
}

fn run_internal_gate(
    command: &str,
    request: &serde_json::Value,
) -> Result<serde_json::Value, OfflineReleaseError> {
    use std::io::Write;

    let executable = std::env::current_exe().map_err(|_| OfflineReleaseError)?;
    let mut child = Command::new(executable)
        .arg(command)
        .arg("--request")
        .arg("-")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| OfflineReleaseError)?;
    serde_json::to_writer(child.stdin.as_mut().ok_or(OfflineReleaseError)?, request)
        .map_err(|_| OfflineReleaseError)?;
    child
        .stdin
        .take()
        .ok_or(OfflineReleaseError)?
        .flush()
        .map_err(|_| OfflineReleaseError)?;
    let output = child.wait_with_output().map_err(|_| OfflineReleaseError)?;
    if !output.status.success() {
        return Err(OfflineReleaseError);
    }
    serde_json::from_slice(&output.stdout).map_err(|_| OfflineReleaseError)
}

fn checked_test_predicate(
    statement: &serde_json::Value,
    expected: &OfflineReleaseExpectations,
) -> Result<serde_json::Value, OfflineReleaseError> {
    let predicate = if statement.get("predicateType").is_some() {
        if statement.get("_type").and_then(serde_json::Value::as_str)
            != Some(crate::attestation_signing::STATEMENT_V1_TYPE)
            || statement
                .get("predicateType")
                .and_then(serde_json::Value::as_str)
                != Some(crate::attestation_verify::TEST_RESULT_PREDICATE)
        {
            return Err(OfflineReleaseError);
        }
        let actual = statement
            .get("subject")
            .and_then(serde_json::Value::as_array)
            .ok_or(OfflineReleaseError)?;
        if actual.len() != expected.artifact_subjects.len() {
            return Err(OfflineReleaseError);
        }
        for (actual, expected_subject) in actual.iter().zip(&expected.artifact_subjects) {
            if actual.get("name").and_then(serde_json::Value::as_str)
                != Some(expected_subject.name.as_str())
                || actual
                    .get("digest")
                    .and_then(|digest| digest.get("sha256"))
                    .and_then(serde_json::Value::as_str)
                    != expected_subject.digest.get("sha256").map(String::as_str)
            {
                return Err(OfflineReleaseError);
            }
        }
        statement
            .get("predicate")
            .cloned()
            .ok_or(OfflineReleaseError)?
    } else {
        return Err(OfflineReleaseError);
    };
    if predicate.get("result").and_then(serde_json::Value::as_str) != Some("PASSED")
        || predicate
            .get("failedTests")
            .and_then(serde_json::Value::as_array)
            .is_some_and(|failed| !failed.is_empty())
        || predicate
            .get("warnedTests")
            .and_then(serde_json::Value::as_array)
            .is_some_and(|warned| !warned.is_empty())
    {
        return Err(OfflineReleaseError);
    }
    Ok(predicate)
}

/// Verify a GitLab ID token using only receiver-pinned JWK bytes and produce a
/// credential-free assertion suitable for inclusion in a signed offline record.
///
/// The token is not returned or retained. The caller must keep it inside the
/// signing admission boundary and must bind this assertion to the signed
/// statement and a replay-protected release attempt.
///
/// # Errors
///
/// Returns [`GitLabIdentityError`] for malformed policy, missing keys, an
/// invalid signature, a time-invalid token, or any project/ref/config mismatch.
#[must_use]
#[implements("FR-111-AC-3")]
pub fn verify_gitlab_release_token(
    token: &str,
    policy: &ProviderRunPolicy,
    checkout_commit: &str,
    now_unix_seconds: u64,
) -> Result<ProviderRunAssertion, GitLabIdentityError> {
    if token.is_empty()
        || policy.issuer != concat!("https:", "//gitlab.com")
        || policy.audience.is_empty()
        || policy.project_id.is_empty()
        || policy.project_path.is_empty()
        || !policy.protected_ref.starts_with("refs/tags/")
        || policy.config_uri.is_empty()
        || policy.config_sha.is_empty()
    {
        return Err(GitLabIdentityError);
    }
    let header = decode_header(token).map_err(|_| GitLabIdentityError)?;
    if header.alg != Algorithm::RS256 {
        return Err(GitLabIdentityError);
    }
    let kid = header.kid.as_deref().ok_or(GitLabIdentityError)?;
    let jwks: JwkSet = serde_json::from_str(&policy.jwks_json).map_err(|_| GitLabIdentityError)?;
    let jwk = jwks.find(kid).ok_or(GitLabIdentityError)?;
    let key = DecodingKey::from_jwk(jwk).map_err(|_| GitLabIdentityError)?;
    let mut validation = Validation::new(Algorithm::RS256);
    validation.set_issuer(&[policy.issuer.as_str()]);
    validation.set_audience(&[policy.audience.as_str()]);
    validation.set_required_spec_claims(&["iss", "aud", "exp", "nbf", "iat"]);
    // Signing admission supplies its trusted clock explicitly below. Disable
    // the library's wall clock so fixtures and clock policy use one value.
    validation.validate_exp = false;
    validation.validate_nbf = false;
    let claims = decode::<GitLabClaims>(token, &key, &validation)
        .map_err(|_| GitLabIdentityError)?
        .claims;

    if claims.iss != policy.issuer
        || !claims.aud.contains(&policy.audience)
        || claims.exp <= now_unix_seconds
        || claims.nbf > now_unix_seconds
        || claims.iat > now_unix_seconds
        || claims.jti.is_empty()
        || claims.project_id != policy.project_id
        || claims.project_path != policy.project_path
        || claims.ref_path != policy.protected_ref
        || claims.ref_protected != "true"
        || claims.sha != checkout_commit
        || claims.pipeline_id.is_empty()
        || claims.job_id.is_empty()
        || claims.ci_config_ref_uri.as_deref() != Some(policy.config_uri.as_str())
        || claims.ci_config_sha.as_deref() != Some(policy.config_sha.as_str())
    {
        return Err(GitLabIdentityError);
    }

    Ok(ProviderRunAssertion {
        issuer: claims.iss,
        audience: policy.audience.clone(),
        project_id: claims.project_id,
        project_path: claims.project_path,
        commit_sha: claims.sha,
        ref_path: claims.ref_path,
        ref_protected: true,
        pipeline_id: claims.pipeline_id,
        job_id: claims.job_id,
        jti: claims.jti,
        config_uri: policy.config_uri.clone(),
        config_sha: policy.config_sha.clone(),
        issued_at: claims.iat,
        admitted_at: now_unix_seconds,
    })
}

/// Assertion-carrying, credential-free envelope used by the private signer.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct OfflineReleaseEnvelope {
    /// Closed wire protocol identifier.
    pub protocol: String,
    /// Canonical in-toto Statement v1 bytes encoded as JSON.
    pub statement: serde_json::Value,
    /// Provider job identity authenticated at signer admission.
    pub run: ProviderRunAssertion,
    /// OpenSSH signature over the canonical envelope payload.
    pub signature: String,
}

/// Receiver-owned signing and replay-store paths.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct OfflineSignerConfig {
    /// Ed25519 private key used only inside the signer boundary.
    pub private_key_path: PathBuf,
    /// Receiver-owned allowed-signers policy.
    pub allowed_signers_path: PathBuf,
    /// Principal derived from the authenticated project, pipeline and job.
    pub principal: String,
    /// Durable directory for attempt reservations and results.
    pub replay_directory: PathBuf,
}

/// Inputs accepted by the provider release-signing boundary.
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OfflineReleaseProductionRequest {
    /// Closed request protocol.
    pub protocol: String,
    /// GitLab job ID token; consumed in memory and never persisted.
    pub token: String,
    /// Checkout root used by release and retained evidence gates.
    pub repository: PathBuf,
    /// Exact release artifacts hashed by the signer boundary.
    pub artifact_paths: Vec<PathBuf>,
    /// CycloneDX artifact generated by the supported runner's pinned tool.
    pub sbom_path: PathBuf,
    /// Retained Test Result statement generated by the protected job.
    pub test_result_path: PathBuf,
    /// Canonical role-evidence records signed by receiver-authorized humans.
    pub role_evidence_path: PathBuf,
}

/// Receiver-owned provider release policy and private signing configuration.
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OfflineReleaseReceiverConfig {
    /// Pinned ID-token and pipeline admission policy.
    pub run_policy: ProviderRunPolicy,
    /// Receiver-owned source-neutral role policy for local signed approvals.
    pub role_policy: crate::approval_gate::RolePolicy,
    /// Principal allowed to sign retained same-job test evidence.
    pub test_evidence_principal: String,
    /// Protected default branch for the receiver-owned role policy record.
    pub base_branch: String,
    /// Release record path read by the existing release gate.
    pub record_path: String,
    /// Allowed-signers path used by the existing signed-tag gate.
    pub allowed_signers_path: PathBuf,
    /// Optional existing identity registry for configured signature adapters.
    pub identity_registry: Option<PathBuf>,
    /// Receiver-owned SSH signing key and replay-store configuration.
    pub signer: OfflineSignerConfig,
}

/// Complete ordered release-attempt result. It is returned only after all four
/// envelopes are signed, verified and durably committed.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SignedReleaseAttempt {
    /// Provenance, SBOM, Test Result and verification summary envelopes.
    pub envelopes: [OfflineReleaseEnvelope; 4],
}

/// Receiver-owned release subjects expected from independently supplied files.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OfflineReleaseExpectations {
    /// Exact release source commit admitted by receiver policy.
    commit_sha: String,
    /// Exact artifact names and SHA-256 digests computed at the receiver.
    artifact_subjects: Vec<crate::attestation_signing::SubjectV1>,
}

/// Compute receiver-owned expected subjects directly from regular artifact files.
#[implements("FR-111-AC-5")]
pub fn expected_release_subjects(
    commit_sha: &str,
    artifact_root: &Path,
    artifact_paths: &[PathBuf],
) -> Result<OfflineReleaseExpectations, OfflineReleaseError> {
    if commit_sha.is_empty() || !artifact_root.is_absolute() || artifact_paths.is_empty() {
        return Err(OfflineReleaseError);
    }
    let discovered = release_artifact_subjects(artifact_root)?;
    let declared = artifact_paths
        .iter()
        .map(|path| {
            path.strip_prefix(artifact_root)
                .ok()
                .ok_or(OfflineReleaseError)
                .and_then(release_relative_name)
        })
        .collect::<Result<std::collections::BTreeSet<_>, _>>()?;
    let discovered_names = discovered.iter().map(|subject| subject.name.clone()).collect();
    if declared != discovered_names {
        return Err(OfflineReleaseError);
    }
    Ok(OfflineReleaseExpectations {
        commit_sha: commit_sha.to_owned(),
        artifact_subjects: discovered,
    })
}

/// Hash every regular file under the release root, rejecting symlinks and
/// unsupported entries so hosted and private routes bind the same inventory.
#[implements("FR-111-AC-5")]
pub fn release_artifact_subjects(
    artifact_root: &Path,
) -> Result<Vec<crate::attestation_signing::SubjectV1>, OfflineReleaseError> {
    use crate::attestation_signing::SubjectV1;
    const MAX_ARTIFACTS: usize = 10_000;
    const MAX_ARTIFACT_BYTES: u64 = 8 * 1024 * 1024 * 1024;
    let mut ancestor = PathBuf::new();
    for component in artifact_root.components() {
        ancestor.push(component);
        if fs::symlink_metadata(&ancestor)
            .map_err(|_| OfflineReleaseError)?
            .file_type()
            .is_symlink()
        {
            return Err(OfflineReleaseError);
        }
    }
    let root_metadata = fs::symlink_metadata(artifact_root).map_err(|_| OfflineReleaseError)?;
    if !root_metadata.is_dir() || root_metadata.file_type().is_symlink() {
        return Err(OfflineReleaseError);
    }
    let mut files = Vec::new();
    collect_release_files(artifact_root, &mut files)?;
    if files.is_empty() || files.len() > MAX_ARTIFACTS {
        return Err(OfflineReleaseError);
    }
    let mut subjects = Vec::with_capacity(files.len());
    for path in files {
        let metadata = fs::symlink_metadata(&path).map_err(|_| OfflineReleaseError)?;
        if metadata.file_type().is_symlink() || !metadata.is_file() || metadata.len() > MAX_ARTIFACT_BYTES {
            return Err(OfflineReleaseError);
        }
        let relative = path.strip_prefix(artifact_root).map_err(|_| OfflineReleaseError)?;
        let name = release_relative_name(relative)?;
        let mut file = fs::File::open(&path).map_err(|_| OfflineReleaseError)?;
        if !file.metadata().map_err(|_| OfflineReleaseError)?.is_file() {
            return Err(OfflineReleaseError);
        }
        let mut hasher = Sha256::new();
        let mut buffer = [0_u8; 64 * 1024];
        loop {
            let count = file.read(&mut buffer).map_err(|_| OfflineReleaseError)?;
            if count == 0 { break; }
            hasher.update(&buffer[..count]);
        }
        let digest = hasher.finalize().iter().map(|byte| format!("{byte:02x}")).collect();
        subjects.push(SubjectV1 { name, digest: [("sha256".to_owned(), digest)].into() });
    }
    subjects.sort_by(|left, right| left.name.cmp(&right.name));
    Ok(subjects)
}

fn release_relative_name(relative: &Path) -> Result<String, OfflineReleaseError> {
    let name = relative.to_str().ok_or(OfflineReleaseError)?;
    #[cfg(windows)]
    {
        Ok(name.replace('\\', "/"))
    }
    #[cfg(not(windows))]
    {
        Ok(name.to_owned())
    }
}

fn collect_release_files(root: &Path, files: &mut Vec<PathBuf>) -> Result<(), OfflineReleaseError> {
    for entry in fs::read_dir(root).map_err(|_| OfflineReleaseError)? {
        let entry = entry.map_err(|_| OfflineReleaseError)?;
        let kind = entry.file_type().map_err(|_| OfflineReleaseError)?;
        if kind.is_symlink() { return Err(OfflineReleaseError); }
        if kind.is_dir() {
            collect_release_files(&entry.path(), files)?;
        } else if kind.is_file() {
            files.push(entry.path());
            if files.len() > 10_000 { return Err(OfflineReleaseError); }
        } else {
            return Err(OfflineReleaseError);
        }
    }
    Ok(())
}

/// The private release transaction failed or refused its input.
#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
#[error("offline release attestation transaction failed")]
pub struct OfflineReleaseError;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct AttemptLedgerEntry {
    input_digest: String,
    assertion: ProviderRunAssertion,
    result: Option<SignedReleaseAttempt>,
}

#[derive(Serialize)]
struct UnsignedEnvelope<'a> {
    protocol: &'static str,
    statement: &'a serde_json::Value,
    run: &'a ProviderRunAssertion,
}

/// Admit and sign one complete four-statement release attempt. The transaction
/// signs and verifies the three source statements before calling the existing
/// summary builder, then signs and verifies the summary before storing any
/// successful result. The bearer token is never written to the replay store.
///
/// # Errors
///
/// Returns an error for invalid token or release gates, a changed replay,
/// signing or verification failure, or an unavailable durable store.
#[implements("FR-111-AC-4", "FR-111-AC-5", "FR-111-AC-6")]
fn sign_offline_release_attempt(
    token: &str,
    run_policy: &ProviderRunPolicy,
    checkout_commit: &str,
    signer: &OfflineSignerConfig,
    expected: &OfflineReleaseExpectations,
    facts: &crate::attestation_verify::SummaryFacts,
    source_statements: [crate::attestation_signing::StatementV1; 3],
    digest_canonical_bytes: impl Fn(&[u8]) -> Result<String, ()>,
) -> Result<SignedReleaseAttempt, OfflineReleaseError> {
    use crate::attestation_verify::{
        ReleaseInputs, SignedStatement, build_verification_summary_with,
    };

    if !facts.verdicts.release_verified || !facts.verdicts.roles_satisfied {
        return Err(OfflineReleaseError);
    }
    if expected.commit_sha != checkout_commit
        || expected.artifact_subjects.is_empty()
        || source_statements
            .iter()
            .any(|statement| statement.subject != expected.artifact_subjects)
    {
        return Err(OfflineReleaseError);
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| OfflineReleaseError)?
        .as_secs();
    let admitted = verify_gitlab_release_token(token, run_policy, checkout_commit, now)
        .map_err(|_| OfflineReleaseError)?;
    if facts.repository != admitted.project_path
        || facts.tag
            != admitted
                .ref_path
                .strip_prefix("refs/tags/")
                .unwrap_or_default()
        || facts.commit != admitted.commit_sha
        || facts.commit != checkout_commit
    {
        return Err(OfflineReleaseError);
    }
    if signer.principal != derive_principal(&admitted) {
        return Err(OfflineReleaseError);
    }
    ensure_ed25519_private_key(&signer.private_key_path)?;
    let input_digest = attempt_input_digest(&admitted, facts, &source_statements)?;
    fs::create_dir_all(&signer.replay_directory).map_err(|_| OfflineReleaseError)?;
    let ledger_path = ledger_path(&signer.replay_directory, &admitted.jti);
    let mut ledger = match read_ledger(&ledger_path)? {
        Some(entry) if entry.input_digest != input_digest => return Err(OfflineReleaseError),
        Some(entry) => entry,
        None => {
            let entry = AttemptLedgerEntry {
                input_digest: input_digest.clone(),
                assertion: admitted.clone(),
                result: None,
            };
            write_new_ledger(&ledger_path, &entry)?;
            read_ledger(&ledger_path)?.ok_or(OfflineReleaseError)?
        }
    };
    // A concurrent request may have won the create-new reservation between
    // our initial read and write. Recheck both the complete attempt digest
    // and the authenticated assertion before resuming or returning its result.
    if ledger.input_digest != input_digest || ledger.assertion.jti != admitted.jti {
        return Err(OfflineReleaseError);
    }
    if let Some(result) = ledger.result {
        return Ok(result);
    }
    let run = ledger.assertion.clone();
    let mut envelopes = Vec::with_capacity(3);
    let mut payloads = Vec::with_capacity(3);
    for statement in source_statements {
        let payload = statement
            .canonical_bytes()
            .map_err(|_| OfflineReleaseError)?;
        let envelope = sign_envelope(&statement, &run, signer)?;
        verify_envelope(&payload, &envelope, signer)?;
        payloads.push(payload);
        envelopes.push(envelope);
    }
    let encoded = envelopes
        .iter()
        .map(serde_json::to_string)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| OfflineReleaseError)?;
    let inputs = ReleaseInputs {
        provenance: SignedStatement {
            payload: &payloads[0],
            bundle_json: &encoded[0],
        },
        sbom: SignedStatement {
            payload: &payloads[1],
            bundle_json: &encoded[1],
        },
        test_result: SignedStatement {
            payload: &payloads[2],
            bundle_json: &encoded[2],
        },
    };
    let private_facts = crate::attestation_verify::SummaryFacts {
        repository: facts.repository.clone(),
        tag: facts.tag.clone(),
        commit: facts.commit.clone(),
        policy_uri: facts.policy_uri.clone(),
        verifier_id: format!("opensshssig:provider:{}", run.project_id),
        resource_uri: facts.resource_uri.clone(),
        time_verified: time::OffsetDateTime::from_unix_timestamp(
            i64::try_from(run.admitted_at).map_err(|_| OfflineReleaseError)?,
        )
        .map_err(|_| OfflineReleaseError)?
        .format(&time::format_description::well_known::Rfc3339)
        .map_err(|_| OfflineReleaseError)?,
        verdicts: facts.verdicts.clone(),
    };
    let summary = build_verification_summary_with(
        &private_facts,
        inputs,
        digest_canonical_bytes,
        |document, predicate_type| {
            let envelope: OfflineReleaseEnvelope = serde_json::from_str(document.bundle_json)
                .map_err(|_| {
                    crate::attestation_verify::AttestationVerificationError::PredicateInvalid
                })?;
            let statement: crate::attestation_signing::StatementV1 =
                serde_json::from_slice(document.payload).map_err(|_| {
                    crate::attestation_verify::AttestationVerificationError::PredicateInvalid
                })?;
            if statement.predicate_type != predicate_type || envelope.run != run {
                return Err(
                    crate::attestation_verify::AttestationVerificationError::PredicateInvalid,
                );
            }
            verify_envelope(document.payload, &envelope, signer).map_err(|_| {
                crate::attestation_verify::AttestationVerificationError::PredicateInvalid
            })?;
            Ok(statement)
        },
    )
    .map_err(|_| OfflineReleaseError)?;
    let summary_payload = summary.canonical_bytes().map_err(|_| OfflineReleaseError)?;
    let summary_envelope = sign_envelope(&summary, &run, signer)?;
    verify_envelope(&summary_payload, &summary_envelope, signer)?;
    let result = SignedReleaseAttempt {
        envelopes: [
            envelopes.remove(0),
            envelopes.remove(0),
            envelopes.remove(0),
            summary_envelope,
        ],
    };
    verify_offline_release_attempt(
        &result,
        run_policy,
        &signer.allowed_signers_path,
        &signer.principal,
        expected,
    )?;
    ledger.result = Some(result.clone());
    write_ledger(&ledger_path, &ledger)?;
    Ok(result)
}

/// Verify an archived private release attempt without the original token or ledger.
#[implements("FR-111-AC-4", "FR-111-AC-5")]
pub fn verify_offline_release_attempt(
    result: &SignedReleaseAttempt,
    run_policy: &ProviderRunPolicy,
    allowed_signers_path: &Path,
    expected_principal: &str,
    expected: &OfflineReleaseExpectations,
) -> Result<(), OfflineReleaseError> {
    let run = &result.envelopes[0].run;
    if run.issuer != run_policy.issuer
        || run.audience != run_policy.audience
        || run.project_id != run_policy.project_id
        || run.project_path != run_policy.project_path
        || run.ref_path != run_policy.protected_ref
        || !run.ref_protected
        || run.config_uri != run_policy.config_uri
        || run.config_sha != run_policy.config_sha
        || derive_principal(run) != expected_principal
    {
        return Err(OfflineReleaseError);
    }
    for envelope in &result.envelopes {
        if &envelope.run != run {
            return Err(OfflineReleaseError);
        }
        verify_envelope_with_policy(envelope, allowed_signers_path, expected_principal)?;
    }
    validate_release_content(&result.envelopes, run, expected)?;
    Ok(())
}

fn validate_release_content(
    envelopes: &[OfflineReleaseEnvelope; 4],
    run: &ProviderRunAssertion,
    expected: &OfflineReleaseExpectations,
) -> Result<(), OfflineReleaseError> {
    use crate::attestation_verify::{
        CYCLONEDX_PREDICATE, PROVENANCE_PREDICATE, TEST_RESULT_PREDICATE,
        VERIFICATION_SUMMARY_PREDICATE,
    };
    let statements = envelopes
        .iter()
        .map(|envelope| {
            serde_json::from_value::<crate::attestation_signing::StatementV1>(
                envelope.statement.clone(),
            )
            .map_err(|_| OfflineReleaseError)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let predicates = [
        PROVENANCE_PREDICATE,
        CYCLONEDX_PREDICATE,
        TEST_RESULT_PREDICATE,
        VERIFICATION_SUMMARY_PREDICATE,
    ];
    for (statement, predicate) in statements.iter().zip(predicates) {
        if statement.type_ != crate::attestation_signing::STATEMENT_V1_TYPE
            || statement.predicate_type != predicate
        {
            return Err(OfflineReleaseError);
        }
    }
    let expected_artifacts = &expected.artifact_subjects;
    if expected_artifacts.is_empty()
        || run.commit_sha != expected.commit_sha
        || statements[0].subject != *expected_artifacts
        || statements[1].subject != *expected_artifacts
        || statements[2].subject != *expected_artifacts
    {
        return Err(OfflineReleaseError);
    }
    let summary = &statements[3];
    let mut expected_summary_subjects = expected_artifacts.clone();
    expected_summary_subjects.push(crate::attestation_signing::SubjectV1 {
        name: "git-commit".to_owned(),
        digest: [("gitCommit".to_owned(), run.commit_sha.clone())].into(),
    });
    if summary.subject != expected_summary_subjects
        || summary
            .predicate
            .get("verificationResult")
            .and_then(serde_json::Value::as_str)
            != Some("PASSED")
    {
        return Err(OfflineReleaseError);
    }
    let resource_uri = summary
        .predicate
        .get("resourceUri")
        .and_then(serde_json::Value::as_str)
        .ok_or(OfflineReleaseError)?;
    let release_tag = run.ref_path.strip_prefix("refs/tags/").unwrap_or_default();
    if resource_uri
        != format!(
            concat!("https:", "//gitlab.com/{}/-/tree/{}"),
            run.project_path, release_tag
        )
    {
        return Err(OfflineReleaseError);
    }
    let input_attestations = summary
        .predicate
        .get("inputAttestations")
        .and_then(serde_json::Value::as_array)
        .ok_or(OfflineReleaseError)?;
    if input_attestations.len() != 3 {
        return Err(OfflineReleaseError);
    }
    for (index, statement) in statements[..3].iter().enumerate() {
        let bytes = statement
            .canonical_bytes()
            .map_err(|_| OfflineReleaseError)?;
        let digest = Sha256::digest(bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        let expected_uri = predicates[index];
        if input_attestations[index]
            .get("uri")
            .and_then(serde_json::Value::as_str)
            != Some(expected_uri)
            || input_attestations[index]
                .get("digest")
                .and_then(|value| value.get("sha256"))
                .and_then(serde_json::Value::as_str)
                != Some(digest.as_str())
        {
            return Err(OfflineReleaseError);
        }
    }
    Ok(())
}

fn derive_principal(run: &ProviderRunAssertion) -> String {
    format!(
        "provider:{}:{}:{}",
        run.project_id, run.pipeline_id, run.job_id
    )
}

fn attempt_input_digest(
    run: &ProviderRunAssertion,
    facts: &crate::attestation_verify::SummaryFacts,
    statements: &[crate::attestation_signing::StatementV1; 3],
) -> Result<String, OfflineReleaseError> {
    let mut stable_run = run.clone();
    // The admission clock is generated on first use and retained in the
    // ledger. It is not an input supplied by a retrying caller.
    stable_run.admitted_at = 0;
    let bytes = serde_json_canonicalizer::to_vec(&serde_json::json!({
        "run": stable_run,
        "facts": {
            "repository": facts.repository,
            "tag": facts.tag,
            "commit": facts.commit,
            "policy_uri": facts.policy_uri,
            "verifier_id": facts.verifier_id,
            "resource_uri": facts.resource_uri,
            "release_verified": facts.verdicts.release_verified,
            "roles_satisfied": facts.verdicts.roles_satisfied,
            "approval_source": facts.verdicts.approval_source.as_str(),
        },
        "statements": statements,
    }))
    .map_err(|_| OfflineReleaseError)?;
    Ok(Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

fn ledger_path(directory: &Path, jti: &str) -> PathBuf {
    let digest = Sha256::digest(jti.as_bytes());
    let id = digest
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    directory.join(format!("{id}.json"))
}

fn read_ledger(path: &Path) -> Result<Option<AttemptLedgerEntry>, OfflineReleaseError> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() => return Err(OfflineReleaseError),
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(OfflineReleaseError),
    }
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|_| OfflineReleaseError),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err(OfflineReleaseError),
    }
}

fn write_new_ledger(path: &Path, entry: &AttemptLedgerEntry) -> Result<(), OfflineReleaseError> {
    let directory = path.parent().ok_or(OfflineReleaseError)?;
    let mut temporary =
        tempfile::NamedTempFile::new_in(directory).map_err(|_| OfflineReleaseError)?;
    serde_json::to_writer(&mut temporary, entry).map_err(|_| OfflineReleaseError)?;
    temporary
        .as_file()
        .sync_all()
        .map_err(|_| OfflineReleaseError)?;
    match temporary.persist_noclobber(path) {
        Ok(_) => Ok(()),
        Err(error) if error.error.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(_) => Err(OfflineReleaseError),
    }
}

fn write_ledger(path: &Path, entry: &AttemptLedgerEntry) -> Result<(), OfflineReleaseError> {
    let directory = path.parent().ok_or(OfflineReleaseError)?;
    let mut temporary =
        tempfile::NamedTempFile::new_in(directory).map_err(|_| OfflineReleaseError)?;
    serde_json::to_writer(&mut temporary, entry).map_err(|_| OfflineReleaseError)?;
    temporary
        .as_file()
        .sync_all()
        .map_err(|_| OfflineReleaseError)?;
    temporary.persist(path).map_err(|_| OfflineReleaseError)?;
    fs::File::open(directory)
        .and_then(|directory| directory.sync_all())
        .map_err(|_| OfflineReleaseError)?;
    Ok(())
}

fn ensure_ed25519_private_key(path: &Path) -> Result<(), OfflineReleaseError> {
    let output = Command::new("ssh-keygen")
        .args(["-y", "-f"])
        .arg(path)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|_| OfflineReleaseError)?;
    if !output.status.success() || !output.stdout.starts_with(b"ssh-ed25519 ") {
        return Err(OfflineReleaseError);
    }
    Ok(())
}

fn sign_envelope(
    statement: &crate::attestation_signing::StatementV1,
    run: &ProviderRunAssertion,
    signer: &OfflineSignerConfig,
) -> Result<OfflineReleaseEnvelope, OfflineReleaseError> {
    let statement_value = serde_json::to_value(statement).map_err(|_| OfflineReleaseError)?;
    let unsigned = UnsignedEnvelope {
        protocol: "release-envelope/v1",
        statement: &statement_value,
        run,
    };
    let payload = serde_json_canonicalizer::to_vec(&unsigned).map_err(|_| OfflineReleaseError)?;
    let directory = tempfile::tempdir().map_err(|_| OfflineReleaseError)?;
    let path = directory.path().join("statement.json");
    fs::write(&path, payload).map_err(|_| OfflineReleaseError)?;
    let status = Command::new("ssh-keygen")
        .args(["-Y", "sign", "-q", "-f"])
        .arg(&signer.private_key_path)
        .args(["-n", "ea-release-attestation-v1"])
        .arg(&path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|_| OfflineReleaseError)?;
    if !status.success() {
        return Err(OfflineReleaseError);
    }
    let signature =
        fs::read_to_string(path.with_extension("json.sig")).map_err(|_| OfflineReleaseError)?;
    Ok(OfflineReleaseEnvelope {
        protocol: "release-envelope/v1".to_owned(),
        statement: statement_value,
        run: run.clone(),
        signature,
    })
}

fn verify_envelope(
    payload: &[u8],
    envelope: &OfflineReleaseEnvelope,
    signer: &OfflineSignerConfig,
) -> Result<(), OfflineReleaseError> {
    let statement: crate::attestation_signing::StatementV1 =
        serde_json::from_value(envelope.statement.clone()).map_err(|_| OfflineReleaseError)?;
    if statement
        .canonical_bytes()
        .map_err(|_| OfflineReleaseError)?
        != payload
    {
        return Err(OfflineReleaseError);
    }
    verify_envelope_with_policy(envelope, &signer.allowed_signers_path, &signer.principal)
}

fn verify_envelope_with_policy(
    envelope: &OfflineReleaseEnvelope,
    allowed_signers_path: &Path,
    principal: &str,
) -> Result<(), OfflineReleaseError> {
    if envelope.protocol != "release-envelope/v1" {
        return Err(OfflineReleaseError);
    }
    let unsigned = UnsignedEnvelope {
        protocol: "release-envelope/v1",
        statement: &envelope.statement,
        run: &envelope.run,
    };
    let payload = serde_json_canonicalizer::to_vec(&unsigned).map_err(|_| OfflineReleaseError)?;
    let directory = tempfile::tempdir().map_err(|_| OfflineReleaseError)?;
    let path = directory.path().join("statement.json");
    let signature_path = directory.path().join("statement.sig");
    fs::write(&path, payload.clone()).map_err(|_| OfflineReleaseError)?;
    fs::write(&signature_path, &envelope.signature).map_err(|_| OfflineReleaseError)?;
    let mut child = Command::new("ssh-keygen")
        .args(["-Y", "verify", "-f"])
        .arg(allowed_signers_path)
        .args(["-I", principal, "-n", "ea-release-attestation-v1", "-s"])
        .arg(signature_path)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| OfflineReleaseError)?;
    child
        .stdin
        .take()
        .ok_or(OfflineReleaseError)?
        .write_all(&payload)
        .map_err(|_| OfflineReleaseError)?;
    if !child.wait().map_err(|_| OfflineReleaseError)?.success() {
        return Err(OfflineReleaseError);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ix_trace_rs::trace;
    use jsonschema::{Retrieve, Uri};
    use jsonwebtoken::{EncodingKey, Header, encode};
    use serde_json::json;
    use std::{
        fs,
        process::Command,
        time::{SystemTime, UNIX_EPOCH},
    };
    use tempfile::TempDir;

    const CONFIG_URI: &str = concat!(
        "https:",
        "//gitlab.com/agent-ix/demo//.gitlab-ci.yml@refs/heads/main"
    );
    const CONFIG_SHA: &str = "0123456789abcdef0123456789abcdef01234567";

    struct ReleaseSchemaRetriever;

    impl Retrieve for ReleaseSchemaRetriever {
        fn retrieve(
            &self,
            uri: &Uri<String>,
        ) -> Result<serde_json::Value, Box<dyn std::error::Error + Send + Sync>> {
            let name = uri.as_str().rsplit('/').next().unwrap_or_default();
            let contents = match name {
                "ArtifactSubject.json" => include_str!("../engineering_assurance/schemas/release-records/ArtifactSubject.json"),
                "AttestationStatement.json" => include_str!("../engineering_assurance/schemas/release-records/AttestationStatement.json"),
                "OfflineReleaseEnvelope.json" => include_str!("../engineering_assurance/schemas/release-records/OfflineReleaseEnvelope.json"),
                "SignedReleaseAttempt.json" => include_str!("../engineering_assurance/schemas/release-records/SignedReleaseAttempt.json"),
                "ProviderRunAssertion.json" => include_str!("../engineering_assurance/schemas/release-records/ProviderRunAssertion.json"),
                "SlsaProvenancePredicate.json" => include_str!("../engineering_assurance/schemas/release-records/SlsaProvenancePredicate.json"),
                "SlsaBuilder.json" => include_str!("../engineering_assurance/schemas/release-records/SlsaBuilder.json"),
                "SlsaBuildDefinition.json" => include_str!("../engineering_assurance/schemas/release-records/SlsaBuildDefinition.json"),
                "SlsaResourceDescriptor.json" => include_str!("../engineering_assurance/schemas/release-records/SlsaResourceDescriptor.json"),
                "SlsaRunDetails.json" => include_str!("../engineering_assurance/schemas/release-records/SlsaRunDetails.json"),
                "SlsaRunMetadata.json" => include_str!("../engineering_assurance/schemas/release-records/SlsaRunMetadata.json"),
                _ => return Err(format!("unknown schema ref {uri}").into()),
            };
            let schema: serde_json::Value = serde_json::from_str(contents)?;
            Ok(schema)
        }
    }

    fn assert_release_record_schema(schema: &str, value: &impl Serialize) {
        let schema: serde_json::Value = match schema {
            "ReleaseAttemptLedger" => serde_json::from_str(include_str!(
                "../engineering_assurance/schemas/release-records/ReleaseAttemptLedger.json"
            )),
            "ProviderRunAssertion" => serde_json::from_str(include_str!(
                "../engineering_assurance/schemas/release-records/ProviderRunAssertion.json"
            )),
            "SlsaProvenancePredicate" => serde_json::from_str(include_str!(
                "../engineering_assurance/schemas/release-records/SlsaProvenancePredicate.json"
            )),
            "SlsaBuilder" => serde_json::from_str(include_str!("../engineering_assurance/schemas/release-records/SlsaBuilder.json")),
            "SlsaBuildDefinition" => serde_json::from_str(include_str!("../engineering_assurance/schemas/release-records/SlsaBuildDefinition.json")),
            "SlsaResourceDescriptor" => serde_json::from_str(include_str!("../engineering_assurance/schemas/release-records/SlsaResourceDescriptor.json")),
            "SlsaRunDetails" => serde_json::from_str(include_str!("../engineering_assurance/schemas/release-records/SlsaRunDetails.json")),
            "SlsaRunMetadata" => serde_json::from_str(include_str!("../engineering_assurance/schemas/release-records/SlsaRunMetadata.json")),
            "OfflineReleaseEnvelope" => serde_json::from_str(include_str!(
                "../engineering_assurance/schemas/release-records/OfflineReleaseEnvelope.json"
            )),
            _ => panic!("unknown release record schema"),
        }
        .expect("generated schema JSON");
        let instance = serde_json::to_value(value).expect("serialized wire value");
        let validator = jsonschema::options()
            .with_retriever(ReleaseSchemaRetriever)
            .build(&schema)
            .expect("generated schema compiles");
        assert!(validator.is_valid(&instance), "{schema:?} rejects {instance:#}");
    }

    #[test]
    #[trace("FR-111-AC-4")]
    fn gitlab_token_is_authenticated_and_reduced_to_non_secret_run_claims() {
        let fixture = Fixture::new();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock after epoch")
            .as_secs();
        let token = fixture.token(json!({
            "iss":concat!("https:", "//gitlab.com"), "aud":"urn:agent-ix:ea-release",
            "exp":now + 300, "nbf":now - 1, "iat":now - 1, "jti":"gitlab-jti-fixture",
            "project_id":"42", "project_path":"agent-ix/demo", "sha":CONFIG_SHA,
            "ref_path":"refs/tags/v1.2.3", "ref_protected":"true",
            "pipeline_id":"501", "job_id":"7001",
            "ci_config_ref_uri":CONFIG_URI, "ci_config_sha":CONFIG_SHA
        }));

        let assertion = verify_gitlab_release_token(&token, &fixture.policy(), CONFIG_SHA, now)
            .expect("valid token is admitted");
        assert_eq!(assertion.project_id, "42");
        assert_eq!(assertion.pipeline_id, "501");
        assert_eq!(assertion.job_id, "7001");
        let archived = serde_json::to_string(&assertion).expect("assertion JSON");
        assert!(
            !archived.contains(&token),
            "bearer token must not leave admission"
        );
    }

    #[test]
    #[trace("FR-111-AC-4")]
    fn gitlab_token_refuses_wrong_project_checkout_run_and_pipeline_config() {
        let fixture = Fixture::new();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock after epoch")
            .as_secs();
        let cases = [
            ("43", "refs/tags/v1.2.3", CONFIG_SHA, CONFIG_URI, CONFIG_SHA),
            (
                "42",
                "refs/tags/v1.2.3",
                "fedcba9876543210fedcba9876543210fedcba98",
                CONFIG_URI,
                CONFIG_SHA,
            ),
            ("42", "refs/tags/v1.2.4", CONFIG_SHA, CONFIG_URI, CONFIG_SHA),
            (
                "42",
                "refs/tags/v1.2.3",
                CONFIG_SHA,
                concat!("https:", "//gitlab.com/agent-ix/demo/.gitlab-ci.yml"),
                CONFIG_SHA,
            ),
            (
                "42",
                "refs/tags/v1.2.3",
                CONFIG_SHA,
                CONFIG_URI,
                "fedcba9876543210fedcba9876543210fedcba98",
            ),
        ];
        for (project_id, ref_path, sha, config_uri, config_sha) in cases {
            let token = fixture.token(json!({
                "iss":concat!("https:", "//gitlab.com"), "aud":"urn:agent-ix:ea-release",
                "exp":now + 300, "nbf":now - 1, "iat":now - 1, "jti":"gitlab-jti-fixture",
                "project_id":project_id, "project_path":"agent-ix/demo", "sha":sha,
                "ref_path":ref_path, "ref_protected":"true", "pipeline_id":"501", "job_id":"7001",
                "ci_config_ref_uri":config_uri, "ci_config_sha":config_sha
            }));
            assert!(
                verify_gitlab_release_token(&token, &fixture.policy(), CONFIG_SHA, now).is_err()
            );
        }
    }

    #[test]
    #[trace("FR-111-AC-4", "FR-111-AC-5", "FR-111-AC-6")]
    fn offline_signing_is_one_atomic_four_statement_replay_unit() {
        let fixture = Fixture::new();
        let (signer, _ssh_dir) = ssh_signer();
        let policy = fixture.policy();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock after epoch")
            .as_secs();
        let token = fixture.token(token_claims(now));
        let facts = summary_facts();
        let statements = release_statements();
        let expected = OfflineReleaseExpectations {
            commit_sha: CONFIG_SHA.to_owned(),
            artifact_subjects: statements[0].subject.clone(),
        };
        let first = sign_offline_release_attempt(
            &token,
            &policy,
            CONFIG_SHA,
            &signer,
            &expected,
            &facts,
            statements.clone(),
            |bytes| {
                Ok(Sha256::digest(bytes)
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect())
            },
        )
        .expect("complete offline release attempt");
        assert_eq!(first.envelopes.len(), 4);
        let predicates = first
            .envelopes
            .iter()
            .map(|envelope| {
                envelope.statement["predicateType"]
                    .as_str()
                    .expect("predicate type")
            })
            .collect::<Vec<_>>();
        assert_eq!(
            predicates,
            [
                crate::attestation_verify::PROVENANCE_PREDICATE,
                crate::attestation_verify::CYCLONEDX_PREDICATE,
                crate::attestation_verify::TEST_RESULT_PREDICATE,
                crate::attestation_verify::VERIFICATION_SUMMARY_PREDICATE,
            ]
        );
        for envelope in &first.envelopes[..3] {
            assert_eq!(
                envelope.statement["subject"],
                serde_json::to_value(&expected.artifact_subjects).unwrap()
            );
        }
        let private_facts = crate::attestation_verify::SummaryFacts {
            repository: facts.repository.clone(),
            tag: facts.tag.clone(),
            commit: facts.commit.clone(),
            policy_uri: facts.policy_uri.clone(),
            verifier_id: format!("opensshssig:provider:{}", policy.project_id),
            resource_uri: facts.resource_uri.clone(),
            time_verified: time::OffsetDateTime::from_unix_timestamp(
                i64::try_from(first.envelopes[0].run.admitted_at).unwrap(),
            )
            .unwrap()
            .format(&time::format_description::well_known::Rfc3339)
            .unwrap(),
            verdicts: facts.verdicts.clone(),
        };
        let payloads = statements
            .iter()
            .map(|statement| statement.canonical_bytes().unwrap())
            .collect::<Vec<_>>();
        let private_bundles = first
            .envelopes
            .iter()
            .take(3)
            .map(|envelope| serde_json::to_string(envelope).unwrap())
            .collect::<Vec<_>>();
        let shared_contract = crate::attestation_verify::build_verification_summary_with(
            &private_facts,
            crate::attestation_verify::ReleaseInputs {
                provenance: crate::attestation_verify::SignedStatement {
                    payload: &payloads[0],
                    bundle_json: &private_bundles[0],
                },
                sbom: crate::attestation_verify::SignedStatement {
                    payload: &payloads[1],
                    bundle_json: &private_bundles[1],
                },
                test_result: crate::attestation_verify::SignedStatement {
                    payload: &payloads[2],
                    bundle_json: &private_bundles[2],
                },
            },
            sha256_hex,
            |document, predicate| {
                let envelope: OfflineReleaseEnvelope = serde_json::from_str(document.bundle_json)
                    .map_err(|_| {
                        crate::attestation_verify::AttestationVerificationError::PredicateInvalid
                    })?;
                let statement: crate::attestation_signing::StatementV1 =
                    serde_json::from_slice(document.payload).map_err(|_| {
                        crate::attestation_verify::AttestationVerificationError::PredicateInvalid
                    })?;
                if statement.predicate_type != predicate
                    || verify_envelope(document.payload, &envelope, &signer).is_err()
                {
                    return Err(
                        crate::attestation_verify::AttestationVerificationError::PredicateInvalid,
                    );
                }
                Ok(statement)
            },
        )
        .expect("shared summary verifies signed statements under explicit fixture trust");
        let private_summary: crate::attestation_signing::StatementV1 =
            serde_json::from_value(first.envelopes[3].statement.clone()).unwrap();
        assert_eq!(private_summary, shared_contract);
        verify_offline_release_attempt(
            &first,
            &policy,
            &signer.allowed_signers_path,
            &signer.principal,
            &expected,
        )
        .expect("archived set verifies without the token");
        let retry = sign_offline_release_attempt(
            &token,
            &policy,
            CONFIG_SHA,
            &signer,
            &expected,
            &facts,
            statements.clone(),
            |bytes| {
                Ok(Sha256::digest(bytes)
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect())
            },
        )
        .expect("identical replay returns complete set");
        assert_eq!(retry, first);

        let mut different_job_claims = token_claims(now);
        different_job_claims["pipeline_id"] = json!("502");
        different_job_claims["job_id"] = json!("7002");
        let different_job_token = fixture.token(different_job_claims);
        assert!(
            sign_offline_release_attempt(
                &different_job_token,
                &policy,
                CONFIG_SHA,
                &signer,
                &expected,
                &facts,
                statements.clone(),
                |bytes| Ok(Sha256::digest(bytes)
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect()),
            )
            .is_err(),
            "a different authenticated pipeline/job attempt cannot reuse the replay key"
        );

        let mut wrong_receiver_expectation = expected.clone();
        wrong_receiver_expectation.artifact_subjects[0]
            .digest
            .insert("sha256".to_owned(), "f".repeat(64));
        assert!(
            verify_offline_release_attempt(
                &first,
                &policy,
                &signer.allowed_signers_path,
                &signer.principal,
                &wrong_receiver_expectation,
            )
            .is_err(),
            "receiver-held artifact expectations reject a signed but unrelated subject set"
        );
        let empty_signers = _ssh_dir.path().join("empty-allowed-signers");
        fs::write(&empty_signers, "").unwrap();
        assert!(
            verify_offline_release_attempt(
                &first,
                &policy,
                &empty_signers,
                &signer.principal,
                &expected,
            )
            .is_err(),
            "missing private trust material refuses the archived set"
        );

        let mut failed_signer = signer.clone();
        failed_signer.private_key_path = _ssh_dir.path().join("missing-key");
        let mut failed_claims = token_claims(now);
        failed_claims["jti"] = json!("signer-failure-jti");
        let failed_token = fixture.token(failed_claims);
        assert!(
            sign_offline_release_attempt(
                &failed_token,
                &policy,
                CONFIG_SHA,
                &failed_signer,
                &expected,
                &facts,
                statements.clone(),
                |bytes| Ok(Sha256::digest(bytes)
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect()),
            )
            .is_err()
        );
        assert!(
            read_ledger(&ledger_path(&signer.replay_directory, "signer-failure-jti"))
                .unwrap()
                .is_none()
        );

        let mut failed_gate_facts = facts.clone();
        failed_gate_facts.verdicts.release_verified = false;
        let mut failed_gate_claims = token_claims(now);
        failed_gate_claims["jti"] = json!("release-gate-failure-jti");
        let failed_gate_token = fixture.token(failed_gate_claims);
        assert!(
            sign_offline_release_attempt(
                &failed_gate_token,
                &policy,
                CONFIG_SHA,
                &signer,
                &expected,
                &failed_gate_facts,
                statements.clone(),
                |bytes| Ok(Sha256::digest(bytes)
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect()),
            )
            .is_err()
        );
        assert!(
            read_ledger(&ledger_path(
                &signer.replay_directory,
                "release-gate-failure-jti"
            ))
            .unwrap()
            .is_none()
        );

        let mut changed = statements;
        changed[1]
            .predicate
            .insert("unexpected".to_owned(), json!(true));
        assert!(
            sign_offline_release_attempt(
                &token,
                &policy,
                CONFIG_SHA,
                &signer,
                &expected,
                &facts,
                changed,
                |bytes| {
                    Ok(Sha256::digest(bytes)
                        .iter()
                        .map(|byte| format!("{byte:02x}"))
                        .collect())
                },
            )
            .is_err(),
            "changed input under the same jti must be refused"
        );
    }

    #[test]
    #[trace("FR-111-AC-5")]
    fn receiver_expectations_hash_regular_artifact_files_and_refuse_links() {
        let directory = tempfile::tempdir().unwrap();
        let artifact = directory.path().join("release.zip");
        fs::write(&artifact, b"release bytes").unwrap();
        let expected = expected_release_subjects(
            CONFIG_SHA,
            directory.path(),
            std::slice::from_ref(&artifact),
        )
            .expect("receiver computes artifact subject");
        assert_eq!(expected.artifact_subjects[0].name, "release.zip");
        let digest = Sha256::digest(b"release bytes")
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        assert_eq!(expected.artifact_subjects[0].digest["sha256"], digest);
        assert!(
            expected_release_subjects(
                CONFIG_SHA,
                directory.path(),
                &[directory.path().join("missing")],
            )
            .is_err()
        );
        let nested = directory.path().join("windows/release.zip");
        let other = directory.path().join("linux/release.zip");
        fs::create_dir_all(nested.parent().unwrap()).unwrap();
        fs::create_dir_all(other.parent().unwrap()).unwrap();
        fs::write(&nested, b"windows").unwrap();
        fs::write(&other, b"linux").unwrap();
        assert!(expected_release_subjects(CONFIG_SHA, directory.path(), &[nested.clone()]).is_err(),
            "the caller cannot omit another file in the release root");
        let nested_set = expected_release_subjects(CONFIG_SHA, directory.path(), &[artifact, nested.clone(), other])
            .expect("nested artifacts with equal basenames remain distinct");
        assert_eq!(
            nested_set
                .artifact_subjects
                .iter()
                .map(|subject| subject.name.as_str())
                .collect::<Vec<_>>(),
            vec!["linux/release.zip", "release.zip", "windows/release.zip"]
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let linked_root = tempfile::tempdir().unwrap();
            fs::create_dir_all(linked_root.path().join("real")).unwrap();
            fs::write(linked_root.path().join("real/file"), b"linked parent").unwrap();
            symlink(linked_root.path().join("real"), linked_root.path().join("alias")).unwrap();
            assert!(release_artifact_subjects(linked_root.path()).is_err());
        }
    }

    #[test]
    #[trace("FR-111-AC-6")]
    fn identical_reserved_attempt_resumes_after_interruption_before_result_commit() {
        let fixture = Fixture::new();
        let (signer, _ssh_dir) = ssh_signer();
        let policy = fixture.policy();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let token = fixture.token(token_claims(now));
        let facts = summary_facts();
        let statements = release_statements();
        let expected = OfflineReleaseExpectations {
            commit_sha: CONFIG_SHA.to_owned(),
            artifact_subjects: statements[0].subject.clone(),
        };
        let assertion = verify_gitlab_release_token(&token, &policy, CONFIG_SHA, now).unwrap();
        let input_digest = attempt_input_digest(&assertion, &facts, &statements).unwrap();
        fs::create_dir_all(&signer.replay_directory).unwrap();
        let path = ledger_path(&signer.replay_directory, &assertion.jti);
        write_new_ledger(
            &path,
            &AttemptLedgerEntry {
                input_digest,
                assertion,
                result: None,
            },
        )
        .unwrap();
        let result = sign_offline_release_attempt(
            &token,
            &policy,
            CONFIG_SHA,
            &signer,
            &expected,
            &facts,
            statements,
            |bytes| {
                Ok(Sha256::digest(bytes)
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect())
            },
        )
        .expect("identical reservation resumes");
        assert_eq!(result.envelopes.len(), 4);
        assert!(read_ledger(&path).unwrap().unwrap().result.is_some());
    }

    #[test]
    #[trace("FR-111-AC-6")]
    fn concurrent_identical_attempts_return_the_same_complete_signed_set() {
        let fixture = Fixture::new();
        let (signer, _ssh_dir) = ssh_signer();
        let policy = fixture.policy();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let token = fixture.token(token_claims(now));
        let facts = summary_facts();
        let statements = release_statements();
        let expected = OfflineReleaseExpectations {
            commit_sha: CONFIG_SHA.to_owned(),
            artifact_subjects: statements[0].subject.clone(),
        };
        let results = std::thread::scope(|scope| {
            let first = scope.spawn(|| {
                sign_offline_release_attempt(
                    &token,
                    &policy,
                    CONFIG_SHA,
                    &signer,
                    &expected,
                    &facts,
                    statements.clone(),
                    |bytes| {
                        Ok(Sha256::digest(bytes)
                            .iter()
                            .map(|byte| format!("{byte:02x}"))
                            .collect())
                    },
                )
            });
            let second = scope.spawn(|| {
                sign_offline_release_attempt(
                    &token,
                    &policy,
                    CONFIG_SHA,
                    &signer,
                    &expected,
                    &facts,
                    statements.clone(),
                    |bytes| {
                        Ok(Sha256::digest(bytes)
                            .iter()
                            .map(|byte| format!("{byte:02x}"))
                            .collect())
                    },
                )
            });
            (first.join().unwrap(), second.join().unwrap())
        });
        let first = results.0.expect("first identical request signs");
        let second = results
            .1
            .expect("second identical request signs or returns saved result");
        assert_eq!(first, second);
        assert_eq!(first.envelopes.len(), 4);
    }

    fn token_claims(now: u64) -> serde_json::Value {
        json!({
            "iss":concat!("https:", "//gitlab.com"), "aud":"urn:agent-ix:ea-release",
            "exp":now + 300, "nbf":now - 1, "iat":now - 1, "jti":"gitlab-jti-transaction",
            "project_id":"42", "project_path":"agent-ix/demo", "sha":CONFIG_SHA,
            "ref_path":"refs/tags/v1.2.3", "ref_protected":"true",
            "pipeline_id":"501", "job_id":"7001",
            "ci_config_ref_uri":CONFIG_URI, "ci_config_sha":CONFIG_SHA
        })
    }

    fn summary_facts() -> crate::attestation_verify::SummaryFacts {
        use crate::attestation_verify::{ApprovalSource, ReleaseVerdicts};
        crate::attestation_verify::SummaryFacts {
            repository: "agent-ix/demo".to_owned(),
            tag: "v1.2.3".to_owned(),
            commit: CONFIG_SHA.to_owned(),
            policy_uri: concat!("https:", "//agent-ix.test/policy/release").to_owned(),
            verifier_id: "test".to_owned(),
            resource_uri: Some(
                concat!("https:", "//gitlab.com/agent-ix/demo/-/tree/v1.2.3").to_owned(),
            ),
            time_verified: "2026-12-21T20:00:00Z".to_owned(),
            verdicts: ReleaseVerdicts {
                release_verified: true,
                roles_satisfied: true,
                approval_source: ApprovalSource::SignedTag,
            },
        }
    }

    fn release_statements() -> [crate::attestation_signing::StatementV1; 3] {
        use crate::{
            attestation_signing::{STATEMENT_V1_TYPE, StatementV1, SubjectV1},
            attestation_verify::{
                CYCLONEDX_PREDICATE, PROVENANCE_PREDICATE, TEST_RESULT_PREDICATE,
            },
        };
        let subject = || SubjectV1 {
            name: "release.zip".to_owned(),
            digest: [("sha256".to_owned(), "a".repeat(64))].into(),
        };
        let statement = |predicate_type: &str, predicate| StatementV1 {
            type_: STATEMENT_V1_TYPE.to_owned(),
            subject: vec![subject()],
            predicate_type: predicate_type.to_owned(),
            predicate: serde_json::from_value(predicate).expect("fixture predicate"),
        };
        [
            statement(
                PROVENANCE_PREDICATE,
                json!({"buildType":concat!("https:", "//slsa.dev/buildType/test")}),
            ),
            statement(
                CYCLONEDX_PREDICATE,
                json!({"bomFormat":"CycloneDX","specVersion":"1.6"}),
            ),
            statement(TEST_RESULT_PREDICATE, json!({"result":"PASSED"})),
        ]
    }

    fn ssh_signer() -> (OfflineSignerConfig, TempDir) {
        let directory = tempfile::tempdir().expect("SSH fixture directory");
        let key_path = directory.path().join("release-key");
        let generated = Command::new("ssh-keygen")
            .args(["-q", "-t", "ed25519", "-N", "", "-f"])
            .arg(&key_path)
            .output()
            .expect("SSH fixture key generation");
        assert!(generated.status.success(), "SSH fixture key generated");
        let public = Command::new("ssh-keygen")
            .args(["-y", "-f"])
            .arg(&key_path)
            .output()
            .expect("SSH public key");
        assert!(public.status.success(), "SSH public key derived");
        let principal = "provider:42:501:7001";
        let allowed_signers_path = directory.path().join("allowed_signers");
        let public = String::from_utf8(public.stdout).expect("public key UTF-8");
        fs::write(&allowed_signers_path, format!("{principal} {public}"))
            .expect("allowed signer policy");
        (
            OfflineSignerConfig {
                private_key_path: key_path,
                allowed_signers_path,
                principal: principal.to_owned(),
                replay_directory: directory.path().join("replay"),
            },
            directory,
        )
    }

    fn sign_fixture_bytes(key: &Path, namespace: &str, bytes: &[u8]) -> String {
        let directory = tempfile::tempdir().unwrap();
        let payload = directory.path().join("payload.json");
        fs::write(&payload, bytes).unwrap();
        let output = Command::new("ssh-keygen")
            .args(["-Y", "sign", "-q", "-f"])
            .arg(key)
            .args(["-n", namespace])
            .arg(&payload)
            .output()
            .unwrap();
        assert!(output.status.success());
        fs::read_to_string(payload.with_extension("json.sig")).unwrap()
    }

    struct Fixture {
        _directory: TempDir,
        signing_key: EncodingKey,
        jwks_json: String,
    }

    impl Fixture {
        fn new() -> Self {
            let directory = tempfile::tempdir().expect("fixture directory");
            let key_path = directory.path().join("test-rsa.pem");
            let generated = Command::new("openssl")
                .args([
                    "genpkey",
                    "-algorithm",
                    "RSA",
                    "-pkeyopt",
                    "rsa_keygen_bits:2048",
                    "-out",
                ])
                .arg(&key_path)
                .output()
                .expect("OpenSSL fixture key generation");
            assert!(generated.status.success(), "OpenSSL generated fixture key");
            let modulus = Command::new("openssl")
                .args(["rsa", "-in"])
                .arg(&key_path)
                .args(["-noout", "-modulus"])
                .output()
                .expect("OpenSSL fixture public modulus");
            assert!(modulus.status.success(), "OpenSSL derived fixture modulus");
            let modulus = String::from_utf8(modulus.stdout).expect("fixture modulus UTF-8");
            let modulus_hex = modulus
                .trim()
                .strip_prefix("Modulus=")
                .expect("OpenSSL modulus output");
            let modulus_bytes = modulus_hex
                .as_bytes()
                .chunks_exact(2)
                .map(|pair| {
                    u8::from_str_radix(std::str::from_utf8(pair).expect("hex modulus byte"), 16)
                        .expect("valid hex modulus byte")
                })
                .collect::<Vec<_>>();
            use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
            let modulus = URL_SAFE_NO_PAD.encode(modulus_bytes);
            let exponent = URL_SAFE_NO_PAD.encode([1_u8, 0, 1]);
            let der_path = directory.path().join("test-rsa.der");
            let converted = Command::new("openssl")
                .args(["rsa", "-traditional", "-in"])
                .arg(&key_path)
                .args(["-outform", "DER", "-out"])
                .arg(&der_path)
                .output()
                .expect("OpenSSL fixture DER conversion");
            assert!(converted.status.success(), "OpenSSL converted fixture key");
            let key_bytes = fs::read(&der_path).expect("fixture DER key bytes");
            let signing_key = EncodingKey::from_rsa_der(&key_bytes);
            Self {
                _directory: directory,
                signing_key,
                jwks_json: serde_json::json!({"keys":[{
                    "kty":"RSA", "n":modulus, "e":exponent,
                    "alg":"RS256", "kid":"gitlab-fixture-key"
                }]})
                .to_string(),
            }
        }

        fn policy(&self) -> ProviderRunPolicy {
            ProviderRunPolicy {
                issuer: concat!("https:", "//gitlab.com").to_owned(),
                audience: "urn:agent-ix:ea-release".to_owned(),
                project_id: "42".to_owned(),
                project_path: "agent-ix/demo".to_owned(),
                protected_ref: "refs/tags/v1.2.3".to_owned(),
                config_uri: CONFIG_URI.to_owned(),
                config_sha: CONFIG_SHA.to_owned(),
                jwks_json: self.jwks_json.clone(),
            }
        }

        fn token(&self, claims: serde_json::Value) -> String {
            let mut header = Header::new(Algorithm::RS256);
            header.kid = Some("gitlab-fixture-key".to_owned());
            encode(&header, &claims, &self.signing_key).expect("signed fixture token")
        }
    }

    #[test]
    #[trace("FR-111-AC-4", "FR-111-AC-5")]
    fn production_entrypoint_runs_all_gates_and_constructs_statements_from_files() {
        let fixture = Fixture::new();
        let (signer, _signer_dir) = ssh_signer();
        let root = tempfile::tempdir().unwrap();
        let repository = root.path().join("repository");
        fs::create_dir_all(&repository).unwrap();
        let git = |args: &[&str]| {
            let output = Command::new("git")
                .arg("-C")
                .arg(&repository)
                .args(args)
                .output()
                .unwrap();
            assert!(output.status.success(), "git {args:?}");
            output
        };
        git(&["init", "-q"]);
        git(&["config", "user.name", "Fixture"]);
        git(&["config", "user.email", "fixture@example.test"]);
        fs::write(repository.join("README.md"), "release").unwrap();
        let sbom = repository.join("docs/sbom.cdx.json");
        fs::create_dir_all(sbom.parent().unwrap()).unwrap();
        let sbom_bytes = br#"{"bomFormat":"CycloneDX","specVersion":"1.6"}"#;
        fs::write(&sbom, sbom_bytes).unwrap();
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "release"]);
        git(&["tag", "v1.2.3"]);
        let commit = String::from_utf8(git(&["rev-parse", "HEAD"]).stdout)
            .unwrap()
            .trim()
            .to_owned();
        let release_gate_result = json!({
            "status":"released",
            "release_commit":commit,
            "release":{"id":"fixture","sbom_artifact":{
                "artifact_ref":"docs/sbom.cdx.json",
                "media_type":"application/vnd.cyclonedx+json",
                "digest":format!("sha256:{}", sha256_hex(sbom_bytes).unwrap())
            }}
        });
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let mut claims = token_claims(now);
        claims["sha"] = json!(commit);
        claims["jti"] = json!("production-entrypoint-jti");
        fs::create_dir_all(repository.join("release-artifacts")).unwrap();
        let artifact = repository.join("release-artifacts/release.zip");
        fs::write(&artifact, b"release artifact").unwrap();
        let test_result = root.path().join("test-result.json");
        let role_evidence_path = root.path().join("roles.json");
        let role_unsigned = json!({
            "protocol":"provider-role-evidence/v1",
            "project_id":"42", "project_path":"agent-ix/demo", "commit_sha":commit,
            "pipeline_id":"501", "job_id":"7001", "jti":"production-entrypoint-jti",
            "approval":{"principal":signer.principal,"role":"release","meaning":"approved",
                "timestamp":"2026-12-21T12:00:00Z","change_reference":"example-project/change-1"}
        });
        let role_signature = sign_fixture_bytes(
            &signer.private_key_path,
            "provider-role-approval-v1",
            &serde_json_canonicalizer::to_vec(&role_unsigned).unwrap(),
        );
        let role_evidence = json!({
            "protocol":"provider-role-evidence/v1",
            "project_id":"42", "project_path":"agent-ix/demo", "commit_sha":commit,
            "pipeline_id":"501", "job_id":"7001", "jti":"production-entrypoint-jti",
            "approvals":[{"principal":signer.principal,"role":"release","meaning":"approved",
                "timestamp":"2026-12-21T12:00:00Z","change_reference":"example-project/change-1",
                "signature":role_signature}]
        });
        fs::write(
            &role_evidence_path,
            serde_json::to_vec(&role_evidence).unwrap(),
        )
        .unwrap();
        let windows_artifact = repository.join("release-artifacts/windows/release.zip");
        fs::create_dir_all(windows_artifact.parent().unwrap()).unwrap();
        fs::write(&windows_artifact, b"windows release artifact").unwrap();
        let expected = expected_release_subjects(
            &commit,
            &repository.join("release-artifacts"),
            &[artifact.clone(), windows_artifact.clone()],
        )
        .unwrap();
        let test_statement = json!({
            "_type":crate::attestation_signing::STATEMENT_V1_TYPE,
            "subject":expected.artifact_subjects,
            "predicateType":crate::attestation_verify::TEST_RESULT_PREDICATE,
            "predicate":{"result":"PASSED","failedTests":[],"warnedTests":[]}
        });
        let test_unsigned = json!({
            "protocol":"provider-test-evidence/v1",
            "project_id":"42", "project_path":"agent-ix/demo", "commit_sha":commit,
            "pipeline_id":"501", "job_id":"7001", "jti":"production-entrypoint-jti",
            "statement":test_statement,"principal":signer.principal
        });
        let test_signature = sign_fixture_bytes(
            &signer.private_key_path,
            "provider-test-evidence-v1",
            &serde_json_canonicalizer::to_vec(&test_unsigned).unwrap(),
        );
        let test_evidence = json!({
            "protocol":"provider-test-evidence/v1",
            "project_id":"42", "project_path":"agent-ix/demo", "commit_sha":commit,
            "pipeline_id":"501", "job_id":"7001", "jti":"production-entrypoint-jti",
            "statement":test_statement,"principal":signer.principal,"signature":test_signature
        });
        fs::write(&test_result, serde_json::to_vec(&test_evidence).unwrap()).unwrap();
        let request = OfflineReleaseProductionRequest {
            protocol: OFFLINE_RELEASE_REQUEST_PROTOCOL.to_owned(),
            token: fixture.token(claims),
            repository,
            artifact_paths: vec![artifact, windows_artifact],
            sbom_path: sbom,
            test_result_path: test_result,
            role_evidence_path,
        };
        let receiver = OfflineReleaseReceiverConfig {
            run_policy: fixture.policy(),
            role_policy: crate::approval_gate::RolePolicy {
                protocol: crate::approval_gate::POLICY_PROTOCOL.to_owned(),
                required_roles: vec!["release".to_owned()],
                individuals: [(
                    "alice".to_owned(),
                    vec![crate::approval_gate::AccountRef {
                        source: "provider-local".to_owned(),
                        id: signer.principal.clone(),
                    }],
                )]
                .into(),
                roles: [("release".to_owned(), vec!["alice".to_owned()])].into(),
                agents: vec![],
            },
            test_evidence_principal: signer.principal.clone(),
            base_branch: "main".to_owned(),
            record_path: "docs/release.md".to_owned(),
            allowed_signers_path: signer.allowed_signers_path.clone(),
            identity_registry: None,
            signer: signer.clone(),
        };
        let mut called = Vec::new();
        let result = produce_offline_release_attempt_with_gates(
            &request,
            &receiver,
            |bytes| {
                Ok(Sha256::digest(bytes)
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect())
            },
            |name, _gate_request| {
                called.push(name.to_owned());
                assert_eq!(name, "release-verify");
                Ok(match name {
                    "release-verify" => release_gate_result.clone(),
                    _ => panic!("unexpected internal gate {name}"),
                })
            },
        )
        .expect("protected production route creates release set");
        assert!(verify_signed_release_sbom_binding(
            &release_gate_result,
            &request.repository,
            sbom_bytes
        )
        .is_ok());
        assert!(verify_signed_release_sbom_binding(
            &release_gate_result,
            &request.repository,
            br#"{"bomFormat":"CycloneDX","specVersion":"1.7"}"#
        )
        .is_err());
        assert!(verify_signed_release_sbom_binding(
            &json!({"status":"released","release_commit":commit,"release":{"id":"fixture"}}),
            &request.repository,
            sbom_bytes
        )
        .is_err());
        let mut mismatched_release = release_gate_result.clone();
        mismatched_release["release_commit"] = json!("f".repeat(40));
        assert!(
            produce_offline_release_attempt_with_gates(
                &request,
                &receiver,
                |bytes| Ok(Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()),
                |_, _| Ok(mismatched_release.clone()),
            )
            .is_err(),
            "the verified release commit must equal the admitted token and checkout commit"
        );
        let pending_ledger = AttemptLedgerEntry {
            input_digest: "0".repeat(64),
            assertion: result.envelopes[0].run.clone(),
            result: None,
        };
        assert_release_record_schema("ReleaseAttemptLedger", &pending_ledger);
        let completed_ledger = AttemptLedgerEntry {
            input_digest: "0".repeat(64),
            assertion: result.envelopes[0].run.clone(),
            result: Some(result.clone()),
        };
        assert_release_record_schema("ReleaseAttemptLedger", &completed_ledger);
        assert_release_record_schema("ProviderRunAssertion", &result.envelopes[0].run);
        assert_release_record_schema("OfflineReleaseEnvelope", &result.envelopes[0]);
        assert_eq!(called, ["release-verify"]);
        assert_eq!(result.envelopes.len(), 4);
        assert_eq!(
            result.envelopes[1].statement["predicate"]["bomFormat"],
            "CycloneDX"
        );
        assert_eq!(
            result.envelopes[2].statement["predicate"]["result"],
            "PASSED"
        );
        let provenance = &result.envelopes[0].statement["predicate"];
        assert_eq!(
            provenance["buildDefinition"]["buildType"],
            concat!("https:", "//schemas.agent-ix.org/agent-ix/engineering-assurance-release-build/v1")
        );
        assert_eq!(
            provenance["runDetails"]["metadata"]["invocationId"],
            "501:7001"
        );
        assert!(provenance["buildDefinition"]["externalParameters"]["source_commit"].is_string());
        assert_release_record_schema("SlsaProvenancePredicate", provenance);
        let mut after_2038 = result.envelopes[0].run.clone();
        after_2038.issued_at = 2_147_483_648;
        after_2038.admitted_at = 2_147_483_648;
        assert_release_record_schema("ProviderRunAssertion", &after_2038);
        let schema: serde_json::Value = serde_json::from_str(include_str!(
            "../engineering_assurance/schemas/release-records/ProviderRunAssertion.json"
        )).unwrap();
        let schema_validator = jsonschema::options()
            .with_retriever(ReleaseSchemaRetriever)
            .build(&schema).unwrap();
        let mut beyond_safe = serde_json::to_value(&after_2038).unwrap();
        beyond_safe["issued_at"] = json!(9_007_199_254_740_992_u64);
        assert!(!schema_validator.is_valid(&beyond_safe));
        std::thread::sleep(std::time::Duration::from_millis(1100));
        let retry_after_clock_tick = produce_offline_release_attempt_with_gates(
            &request,
            &receiver,
            |bytes| {
                Ok(Sha256::digest(bytes)
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect())
            },
            |_, _| Ok(release_gate_result.clone()),
        )
        .expect("production retry reuses its first admitted time after clock advances");
        assert_eq!(retry_after_clock_tick, result);

        let mut swapped_run_claims = token_claims(now);
        swapped_run_claims["sha"] = json!(commit);
        swapped_run_claims["jti"] = json!("production-entrypoint-jti");
        swapped_run_claims["pipeline_id"] = json!("502");
        swapped_run_claims["job_id"] = json!("7002");
        let mut swapped_run = request.clone();
        swapped_run.token = fixture.token(swapped_run_claims.clone());
        assert!(
            produce_offline_release_attempt_with_gates(
                &swapped_run,
                &receiver,
                |bytes| Ok(Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()),
                |_, _| Ok(release_gate_result.clone()),
            )
            .is_err(),
            "role evidence from the original pipeline/job cannot authorize a changed run"
        );
        let swapped_role_path = root.path().join("roles-swapped-run.json");
        let swapped_role_unsigned = json!({
            "protocol":"provider-role-evidence/v1",
            "project_id":"42", "project_path":"agent-ix/demo", "commit_sha":commit,
            "pipeline_id":"502", "job_id":"7002", "jti":"production-entrypoint-jti",
            "approval":{"principal":signer.principal,"role":"release","meaning":"approved",
                "timestamp":"2026-12-21T12:00:00Z","change_reference":"example-project/change-1"}
        });
        let swapped_role_signature = sign_fixture_bytes(
            &signer.private_key_path,
            "provider-role-approval-v1",
            &serde_json_canonicalizer::to_vec(&swapped_role_unsigned).unwrap(),
        );
        fs::write(&swapped_role_path, json!({
            "protocol":"provider-role-evidence/v1",
            "project_id":"42", "project_path":"agent-ix/demo", "commit_sha":commit,
            "pipeline_id":"502", "job_id":"7002", "jti":"production-entrypoint-jti",
            "approvals":[{"principal":signer.principal,"role":"release","meaning":"approved",
                "timestamp":"2026-12-21T12:00:00Z","change_reference":"example-project/change-1",
                "signature":swapped_role_signature}]
        }).to_string()).unwrap();
        swapped_run.role_evidence_path = swapped_role_path;
        assert!(
            produce_offline_release_attempt_with_gates(
                &swapped_run,
                &receiver,
                |bytes| Ok(Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()),
                |_, _| Ok(release_gate_result.clone()),
            )
            .is_err(),
            "test evidence from the original pipeline/job cannot be rebound to a changed run"
        );
        let mut replay_mismatch = request.clone();
        let mut changed_claims = token_claims(now);
        changed_claims["sha"] = json!(commit);
        changed_claims["jti"] = json!("production-evidence-mismatch");
        replay_mismatch.token = fixture.token(changed_claims);
        assert!(
            produce_offline_release_attempt_with_gates(
                &replay_mismatch,
                &receiver,
                |bytes| Ok(Sha256::digest(bytes)
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect()),
                |_, _| Ok(release_gate_result.clone()),
            )
            .is_err(),
            "signed retained evidence cannot be replayed under another token id"
        );
        let mut denied_request = request.clone();
        let mut denied_claims = token_claims(now);
        denied_claims["sha"] = json!(commit);
        denied_claims["jti"] = json!("production-release-gate-denial");
        denied_request.token = fixture.token(denied_claims);
        assert!(
            produce_offline_release_attempt_with_gates(
                &denied_request,
                &receiver,
                |bytes| Ok(Sha256::digest(bytes)
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect()),
                |name, _| {
                    assert_eq!(name, "release-verify");
                    Ok(json!({"status":"not_released"}))
                },
            )
            .is_err()
        );
        assert!(
            read_ledger(&ledger_path(
                &receiver.signer.replay_directory,
                "production-release-gate-denial",
            ))
            .unwrap()
            .is_none()
        );
    }
}
