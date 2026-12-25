// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Protected GitLab release production and verification at the binary boundary.

use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::OsStr,
    fs,
    io::{Read, Seek, Write},
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use engineering_assurance::{
    approval_gate, attestation_signing, attestation_verify,
    release::ApprovingMeanings,
    release_provenance::{
        OfflineReleaseEnvelope, OfflineReleaseProductionRequest, OfflineReleaseReceiverConfig,
        OfflineSignerConfig, ProviderRunAssertion, ProviderRunPolicy, ReleaseApprovingMeanings,
        RoleEvidenceRecord, SignedReleaseAttempt, SignedTestResultEvidence,
        verify_gitlab_release_token,
    },
};
use ix_trace_rs::implements;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{
    assurance_package_host::{digest_hex, hex},
    process_host::{self, CompletedProcess, ProcessLimits},
    release_host, release_input_host,
    signature_verify_host::judging_environment,
    verifier_tools::resolve_program,
};

const OFFLINE_RELEASE_REQUEST_PROTOCOL: &str = "release-sign-request/v1";
const ENVELOPE_NAMESPACE: &str = "ea-release-attestation-v1";
pub(crate) const MAX_SBOM_BYTES: usize = 64 * 1024 * 1024;
const RELEASE_TOOL_LIMITS: ProcessLimits = ProcessLimits {
    timeout: Duration::from_secs(120),
    max_output_bytes: 1024 * 1024,
};

fn run_tool(
    name: &str,
    arguments: &[&OsStr],
    limits: ProcessLimits,
) -> Result<CompletedProcess, OfflineReleaseError> {
    let (executable, search) = resolve_program(name).map_err(|_| OfflineReleaseError)?;
    process_host::watched(
        name,
        &[0],
        process_host::run_configured(
            executable.as_os_str(),
            arguments,
            None,
            &[(OsStr::new("PATH"), &search)],
            &[],
            limits,
        ),
    )
    .map_err(|_| OfflineReleaseError)
}

fn run_with_input(
    executable: &Path,
    arguments: &[&OsStr],
    environment: &[(&OsStr, &OsStr)],
    bytes: &[u8],
) -> Result<CompletedProcess, OfflineReleaseError> {
    let mut input = tempfile::tempfile().map_err(|_| OfflineReleaseError)?;
    input
        .write_all(bytes)
        .and_then(|()| input.rewind())
        .map_err(|_| OfflineReleaseError)?;
    process_host::watched(
        &executable.display().to_string(),
        &[0],
        process_host::run_configured_stdin(
            executable.as_os_str(),
            arguments,
            None,
            environment,
            &[],
            input,
            RELEASE_TOOL_LIMITS,
        ),
    )
    .map_err(|_| OfflineReleaseError)
}

/// Run all protected release gates and internally assemble/sign one release set.
/// The request contains no verdict booleans or caller-created in-toto statements.
#[implements(
    "FR-111-AC-4",
    "FR-111-AC-5",
    "FR-111-AC-6",
    "FR-111-AC-10",
    "FR-111-AC-11",
    "FR-111-AC-12",
    "FR-111-AC-15"
)]
pub(crate) fn produce_offline_release_attempt(
    request: &OfflineReleaseProductionRequest,
    receiver: &OfflineReleaseReceiverConfig,
) -> Result<SignedReleaseAttempt, ReleaseRefusal> {
    produce_offline_release_attempt_with_gates(request, receiver, run_release_gate)
}

/// The receiver's approving meanings, with a list for every required role.
#[implements("FR-111-AC-11")]
fn receiver_meanings(
    receiver: &OfflineReleaseReceiverConfig,
) -> Result<&ReleaseApprovingMeanings, ReleaseRefusal> {
    let missing = |entry: String| ReleaseRefusal::ApprovingMeaningsMissing { entry };
    let meanings = receiver
        .approving_meanings
        .as_ref()
        .ok_or_else(|| missing("approving_meanings".to_owned()))?;
    match receiver
        .role_policy
        .required_roles
        .iter()
        .find(|role| !meanings.roles.contains_key(*role))
    {
        Some(role) => Err(missing(role_entry(role))),
        None => Ok(meanings),
    }
}

/// The configuration entry that lists the approving meanings of `role`.
fn role_entry(role: &str) -> String {
    format!("approving_meanings.roles.{role}")
}

/// Verifies the role approvals and returns every one of them.
#[implements("FR-111-AC-4", "FR-111-AC-11")]
fn verify_gitlab_role_evidence(
    path: &Path,
    allowed_signers_path: &Path,
    policy: &approval_gate::RolePolicy,
    approving: &BTreeMap<String, ApprovingMeanings>,
    run: &ProviderRunAssertion,
) -> Result<Vec<approval_gate::Approval>, ReleaseRefusal> {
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
        || approval_gate::validate_policy(policy).is_err()
    {
        return Err(OfflineReleaseError.into());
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
            return Err(OfflineReleaseError.into());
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
        judge_signature(
            &bytes,
            &item.signature,
            allowed_signers_path,
            &item.principal,
            "provider-role-approval-v1",
        )?
        .admit(
            || format!("the approval of {} as {}", item.principal, item.role),
            "the same person has to approve again with a key that is valid now",
        )?;
        if !approving
            .get(&item.role)
            .is_some_and(|listed| listed.approve(&[&item.meaning]))
        {
            return Err(ReleaseRefusal::MeaningNotApproving {
                approval: format!("the approval of {} as {}", item.principal, item.role),
                meaning: format!("{:?}", item.meaning),
                entry: role_entry(&item.role),
            });
        }
        let account = approval_gate::AccountRef {
            source: "provider-local".to_owned(),
            id: item.principal.clone(),
        };
        account_types.insert(account.clone(), approval_gate::AccountType::Human);
        approvals.push(approval_gate::Approval {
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
                .or_insert(approval_gate::AccountType::Human);
        }
    }
    let result = approval_gate::evaluate(policy, &approvals, &account_types);
    if result.status != approval_gate::GateStatus::Satisfied {
        return Err(OfflineReleaseError.into());
    }
    Ok(approvals)
}

/// What the release was admitted on: the tag approval, each role approval and
/// how many tests the test evidence names.
#[implements("FR-111-AC-12")]
fn admission_byproducts(
    release: &serde_json::Value,
    approvals: &[approval_gate::Approval],
    test_signer: &str,
    test_predicate: &serde_json::Value,
) -> Result<Vec<serde_json::Value>, OfflineReleaseError> {
    let entry = |name: &str, annotations: serde_json::Value| serde_json::json!({"name": name, "annotations": annotations});
    let (Some(approver), Some(meaning)) = (release.get("approver"), release.get("meaning")) else {
        return Err(OfflineReleaseError);
    };
    let mut byproducts = vec![entry(
        "release-tag-approval",
        serde_json::json!({
            "approver": approver, "meaning": meaning, "claimed_time": release.get("signed_at"),
        }),
    )];
    byproducts.extend(approvals.iter().map(|approval| {
        entry(
            "role-approval",
            serde_json::json!({
                "approver": approval.account.id, "role": approval.role,
                "meaning": approval.meaning, "claimed_time": approval.timestamp,
                "change_reference": approval.pull_request,
            }),
        )
    }));
    let named = named_passed_tests(test_predicate)?;
    let mut tests = serde_json::json!({
        "signer": test_signer, "result": test_predicate.get("result"),
        "named_passed_tests": named,
    });
    if named == 0 {
        tests["note"] = "the test evidence names no test".into();
    }
    byproducts.push(entry("test-evidence", tests));
    Ok(byproducts)
}

/// How many passed tests a Test Result predicate names.
#[implements("FR-111-AC-12")]
fn named_passed_tests(predicate: &serde_json::Value) -> Result<usize, OfflineReleaseError> {
    let Some(passed) = predicate.get("passedTests") else {
        return Ok(0);
    };
    passed
        .as_array()
        .filter(|names| {
            names
                .iter()
                .all(|name| name.as_str().is_some_and(|name| !name.trim().is_empty()))
        })
        .map(Vec::len)
        .ok_or(OfflineReleaseError)
}

/// What `ssh-keygen` says about a signature for one principal.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum SignatureState {
    Valid,
    /// It verifies at a date the allowed-signers file names, but not now.
    KeyNotCurrent,
    Refused,
}

impl SignatureState {
    /// Refuses everything but a valid signature. `signed` names the signature
    /// and its principal, and `advice` how to continue when only the key is old.
    fn admit(
        self,
        signed: impl FnOnce() -> String,
        advice: &'static str,
    ) -> Result<(), ReleaseRefusal> {
        match self {
            Self::Valid => Ok(()),
            Self::KeyNotCurrent => Err(ReleaseRefusal::KeyNotCurrent {
                signed: signed(),
                advice,
            }),
            Self::Refused => Err(OfflineReleaseError.into()),
        }
    }
}

/// Judges a signature now and, when it fails, at each date that limits an entry
/// of the allowed-signers file. Every validity window holds one of its own
/// limits, so a key whose only fault is its window verifies at one of them.
#[implements("FR-111-AC-14")]
fn judge_signature(
    bytes: &[u8],
    signature: &str,
    allowed_signers_path: &Path,
    principal: &str,
    namespace: &str,
) -> Result<SignatureState, OfflineReleaseError> {
    let verifies_at = |time: Option<&str>| {
        signature_verifies(
            bytes,
            signature,
            allowed_signers_path,
            principal,
            namespace,
            time,
        )
    };
    if verifies_at(None)? {
        return Ok(SignatureState::Valid);
    }
    let listed = fs::read(allowed_signers_path).map_err(|_| OfflineReleaseError)?;
    for limit in validity_limits(&String::from_utf8_lossy(&listed)) {
        if verifies_at(Some(limit))? {
            return Ok(SignatureState::KeyNotCurrent);
        }
    }
    Ok(SignatureState::Refused)
}

/// The dates that `valid-after` and `valid-before` give in an allowed-signers
/// text, each once. OpenSSH reads option names without regard to case.
fn validity_limits(allowed_signers: &str) -> BTreeSet<&str> {
    let folded = allowed_signers.to_ascii_lowercase();
    let mut limits = BTreeSet::new();
    for option in ["valid-after=\"", "valid-before=\""] {
        limits.extend(folded.match_indices(option).filter_map(|(start, name)| {
            let value = allowed_signers.get(start + name.len()..)?;
            let (limit, _) = value.split_once('"')?;
            limit
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric())
                .then_some(limit)
        }));
    }
    limits
}

fn verify_ssh_signature_bytes(
    bytes: &[u8],
    signature: &str,
    allowed_signers_path: &Path,
    principal: &str,
    namespace: &str,
) -> Result<(), OfflineReleaseError> {
    signature_verifies(
        bytes,
        signature,
        allowed_signers_path,
        principal,
        namespace,
        None,
    )?
    .then_some(())
    .ok_or(OfflineReleaseError)
}

/// Whether `ssh-keygen` accepts the signature for `principal`, at `verify_time`
/// or else at the clock of the run.
fn signature_verifies(
    bytes: &[u8],
    signature: &str,
    allowed_signers_path: &Path,
    principal: &str,
    namespace: &str,
    verify_time: Option<&str>,
) -> Result<bool, OfflineReleaseError> {
    let directory = tempfile::tempdir().map_err(|_| OfflineReleaseError)?;
    let signature_path = directory.path().join("evidence.sig");
    fs::write(&signature_path, signature).map_err(|_| OfflineReleaseError)?;
    let (executable, search) = resolve_program("ssh-keygen").map_err(|_| OfflineReleaseError)?;
    let verify_time = verify_time.map(|time| format!("verify-time={time}"));
    let mut arguments = vec![OsStr::new("-Y"), OsStr::new("verify")];
    if let Some(verify_time) = &verify_time {
        arguments.extend([OsStr::new("-O"), OsStr::new(verify_time)]);
    }
    arguments.extend([
        OsStr::new("-f"),
        allowed_signers_path.as_os_str(),
        OsStr::new("-I"),
        OsStr::new(principal),
        OsStr::new("-n"),
        OsStr::new(namespace),
        OsStr::new("-s"),
        signature_path.as_os_str(),
    ]);
    let output = run_with_input(
        &executable,
        &arguments,
        &judging_environment(&search),
        bytes,
    )?;
    Ok(output.status.success())
}

#[implements("FR-111-AC-4")]
fn verify_gitlab_test_evidence(
    path: &Path,
    allowed_signers_path: &Path,
    expected_principal: &str,
    run: &ProviderRunAssertion,
    expected: &OfflineReleaseExpectations,
) -> Result<serde_json::Value, ReleaseRefusal> {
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
        return Err(OfflineReleaseError.into());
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
    judge_signature(
        &bytes,
        &evidence.signature,
        allowed_signers_path,
        expected_principal,
        "provider-test-evidence-v1",
    )?
    .admit(
        || format!("the test evidence of {expected_principal}"),
        "list a key for it that is valid now, and run the job again",
    )?;
    Ok(checked_test_predicate(&evidence.statement, expected)?)
}

#[allow(
    clippy::too_many_lines,
    reason = "one ordered sequence of release gates, kept whole for review"
)]
fn produce_offline_release_attempt_with_gates(
    request: &OfflineReleaseProductionRequest,
    receiver: &OfflineReleaseReceiverConfig,
    mut run_gate: impl FnMut(&serde_json::Value) -> Result<serde_json::Value, ReleaseRefusal>,
) -> Result<SignedReleaseAttempt, ReleaseRefusal> {
    if request.protocol != OFFLINE_RELEASE_REQUEST_PROTOCOL
        || !request.repository.is_absolute()
        || !request.repository.is_dir()
        || request.artifact_paths.is_empty()
        || request.artifact_paths.len() > 4096
        || request.token.len() > 128 * 1024
        || receiver.run_policy.jwks_json.len() > 1024 * 1024
        || receiver.record_path.is_empty()
    {
        return Err(OfflineReleaseError.into());
    }
    let approving = receiver_meanings(receiver)?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| OfflineReleaseError)?
        .as_secs();
    let claimed_tag = receiver
        .run_policy
        .protected_ref
        .strip_prefix("refs/tags/")
        .ok_or(OfflineReleaseError)?;
    let tag_ref = format!("refs/tags/{claimed_tag}^{{commit}}");
    let tag_commit = run_tool(
        "git",
        &[
            OsStr::new("-C"),
            request.repository.as_os_str(),
            OsStr::new("rev-parse"),
            OsStr::new("--verify"),
            OsStr::new("--end-of-options"),
            OsStr::new(&tag_ref),
        ],
        RELEASE_TOOL_LIMITS,
    )?;
    if !tag_commit.status.success() {
        return Err(OfflineReleaseError.into());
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
        "require_current_signer": true,
        "approving_meanings": approving.release_tag,
    });
    let release = run_gate(&release_request)?;
    let failed = |name: &str| {
        release
            .get("reasons")
            .and_then(serde_json::Value::as_array)
            .is_some_and(|reasons| reasons.iter().any(|reason| reason == name))
    };
    if failed("signer_not_current") {
        return Err(ReleaseRefusal::SignerNotCurrent);
    }
    if failed("meaning_not_approving") {
        return Err(ReleaseRefusal::MeaningNotApproving {
            approval: "the release tag".to_owned(),
            meaning: release["approval"]["meaning"].to_string(),
            entry: "approving_meanings.release_tag".to_owned(),
        });
    }
    let refusals = release_host::refusal_lines(&release);
    if !refusals.is_empty() {
        return Err(ReleaseRefusal::NotReleased(refusals.join(" ")));
    }
    if release.get("status").and_then(serde_json::Value::as_str) != Some("released")
        || release.get("release").is_none()
        || release
            .get("release_commit")
            .and_then(serde_json::Value::as_str)
            != Some(admitted.commit_sha.as_str())
        || checkout_commit != admitted.commit_sha
    {
        return Err(OfflineReleaseError.into());
    }
    let approvals = verify_gitlab_role_evidence(
        &request.role_evidence_path,
        &receiver.allowed_signers_path,
        &receiver.role_policy,
        &approving.roles,
        &admitted,
    )?;

    let expected = expected_release_subjects(
        &admitted.commit_sha,
        &request.repository.join("release-artifacts"),
        &request.artifact_paths,
    )?;
    let sbom_bytes = read_bounded(&request.sbom_path, MAX_SBOM_BYTES as u64)?;
    let sbom = verify_signed_release_sbom_binding(&release, &request.repository, &sbom_bytes)?;
    let test_predicate = verify_gitlab_test_evidence(
        &request.test_result_path,
        &receiver.allowed_signers_path,
        &receiver.test_evidence_principal,
        &admitted,
        &expected,
    )?;
    let byproducts = admission_byproducts(
        &release,
        &approvals,
        &receiver.test_evidence_principal,
        &test_predicate,
    )?;
    let subjects = expected.artifact_subjects.clone();
    let statement = |predicate_type: &str, predicate| attestation_signing::StatementV1 {
        type_: attestation_signing::STATEMENT_V1_TYPE.to_owned(),
        subject: subjects.clone(),
        predicate_type: predicate_type.to_owned(),
        predicate: serde_json::from_value(predicate).expect("JSON object predicate is valid"),
    };
    let source_statements = [
        statement(
            attestation_verify::PROVENANCE_PREDICATE,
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
                    "byproducts": byproducts
                }
            }),
        ),
        statement(attestation_verify::CYCLONEDX_PREDICATE, sbom),
        statement(attestation_verify::TEST_RESULT_PREDICATE, test_predicate),
    ];
    let facts = attestation_verify::SummaryFacts {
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
        verdicts: attestation_verify::ReleaseVerdicts {
            release_verified: true,
            roles_satisfied: true,
            approval_source: attestation_verify::ApprovalSource::PerPrStatements,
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
    )
}

#[implements("FR-111-AC-4", "FR-111-AC-5")]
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
    let object = format!("{commit}:{artifact_ref}");
    let committed = run_tool(
        "git",
        &[
            OsStr::new("-C"),
            repository.as_os_str(),
            OsStr::new("show"),
            OsStr::new("--no-ext-diff"),
            OsStr::new(&object),
        ],
        ProcessLimits {
            max_output_bytes: MAX_SBOM_BYTES,
            ..RELEASE_TOOL_LIMITS
        },
    )?;
    if !committed.status.success() || committed.stdout != supplied_bytes {
        return Err(OfflineReleaseError);
    }
    let actual_digest = format!("sha256:{}", digest_hex(supplied_bytes));
    if digest != actual_digest {
        return Err(OfflineReleaseError);
    }
    let sbom: serde_json::Value =
        serde_json::from_slice(supplied_bytes).map_err(|_| OfflineReleaseError)?;
    if !release_input_host::is_cyclonedx_document(supplied_bytes) {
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
    let mut bytes =
        Vec::with_capacity(usize::try_from(opened.len()).map_err(|_| OfflineReleaseError)?);
    file.take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| OfflineReleaseError)?;
    if bytes.len() as u64 > limit {
        return Err(OfflineReleaseError);
    }
    Ok(bytes)
}

#[implements("FR-111-AC-4", "FR-111-AC-5")]
fn run_release_gate(request: &serde_json::Value) -> Result<serde_json::Value, ReleaseRefusal> {
    let bytes = serde_json::to_vec(request).map_err(|_| OfflineReleaseError)?;
    let output = release_host::execute(&bytes)
        .map_err(|error| ReleaseRefusal::NotReleased(format!("{}: {error}", error.code())))?;
    serde_json::from_slice(&output).map_err(|_| OfflineReleaseError.into())
}

fn checked_test_predicate(
    statement: &serde_json::Value,
    expected: &OfflineReleaseExpectations,
) -> Result<serde_json::Value, OfflineReleaseError> {
    let predicate = if statement.get("predicateType").is_some() {
        if statement.get("_type").and_then(serde_json::Value::as_str)
            != Some(attestation_signing::STATEMENT_V1_TYPE)
            || statement
                .get("predicateType")
                .and_then(serde_json::Value::as_str)
                != Some(attestation_verify::TEST_RESULT_PREDICATE)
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
    attestation_verify::check_test_result(|name| predicate.get(name))
        .map_err(|_| OfflineReleaseError)?;
    Ok(predicate)
}

/// Receiver-owned release subjects expected from independently supplied files.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct OfflineReleaseExpectations {
    /// Exact release source commit admitted by receiver policy.
    pub(crate) commit_sha: String,
    /// Exact artifact names and SHA-256 digests computed at the receiver.
    pub(crate) artifact_subjects: Vec<attestation_signing::SubjectV1>,
}

/// Compute receiver-owned expected subjects directly from regular artifact files.
#[implements("FR-111-AC-5")]
pub(crate) fn expected_release_subjects(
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
        .collect::<Result<BTreeSet<_>, _>>()?;
    let discovered_names = discovered
        .iter()
        .map(|subject| subject.name.clone())
        .collect();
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
pub(crate) fn release_artifact_subjects(
    artifact_root: &Path,
) -> Result<Vec<attestation_signing::SubjectV1>, OfflineReleaseError> {
    use attestation_signing::SubjectV1;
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
        if metadata.file_type().is_symlink()
            || !metadata.is_file()
            || metadata.len() > MAX_ARTIFACT_BYTES
        {
            return Err(OfflineReleaseError);
        }
        let relative = path
            .strip_prefix(artifact_root)
            .map_err(|_| OfflineReleaseError)?;
        let name = release_relative_name(relative)?;
        let mut file = fs::File::open(&path).map_err(|_| OfflineReleaseError)?;
        if !file.metadata().map_err(|_| OfflineReleaseError)?.is_file() {
            return Err(OfflineReleaseError);
        }
        let mut hasher = Sha256::new();
        let mut buffer = vec![0_u8; 64 * 1024];
        loop {
            let count = file.read(&mut buffer).map_err(|_| OfflineReleaseError)?;
            if count == 0 {
                break;
            }
            hasher.update(&buffer[..count]);
        }
        let digest = hex(&hasher.finalize());
        subjects.push(SubjectV1 {
            name,
            digest: [("sha256".to_owned(), digest)].into(),
        });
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
        if kind.is_symlink() {
            return Err(OfflineReleaseError);
        }
        if kind.is_dir() {
            collect_release_files(&entry.path(), files)?;
        } else if kind.is_file() {
            files.push(entry.path());
            if files.len() > 10_000 {
                return Err(OfflineReleaseError);
            }
        } else {
            return Err(OfflineReleaseError);
        }
    }
    Ok(())
}

/// The private release transaction failed or refused its input.
#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
#[error("offline release attestation transaction failed")]
pub(crate) struct OfflineReleaseError;

/// Why `gitlab-release-sign` signed nothing.
#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub(crate) enum ReleaseRefusal {
    /// The signer of the release tag may not authorize anything now.
    #[error(
        "a key that signed the release tag is outside its validity dates now; sign the release tag again with a key that is valid now"
    )]
    SignerNotCurrent,
    /// `release-verify` gave another reason, or ended with an error.
    #[error("the release tag is not verified as a release; {0}")]
    NotReleased(String),
    /// A key that signs during the run may not sign anything now.
    #[error(
        "the key that signed {signed} is outside its validity dates now; nothing is issued: {advice}"
    )]
    KeyNotCurrent {
        /// The signature and its principal.
        signed: String,
        /// How to continue.
        advice: &'static str,
    },
    /// The receiver does not say which meanings approve.
    #[error(
        "the receiver configuration has no `{entry}`; add the meanings that approve for you there, for example \"approved for release\""
    )]
    ApprovingMeaningsMissing {
        /// The missing entry of the configuration.
        entry: String,
    },
    /// An approval states a meaning that the receiver does not list.
    #[error(
        "{approval} states the meaning {meaning}, which `{entry}` of the receiver configuration does not list; nothing is signed. If these words approve for you, add them there exactly as written; if not, the approval has to be given again"
    )]
    MeaningNotApproving {
        /// Whose approval it is.
        approval: String,
        /// The stated meaning, quoted.
        meaning: String,
        /// The entry of the configuration that lists the approving meanings.
        entry: String,
    },
    /// Another gate, or the transaction, failed.
    #[error(transparent)]
    Failed(#[from] OfflineReleaseError),
}

impl ReleaseRefusal {
    /// Stable machine error code.
    pub(crate) const fn code(&self) -> &'static str {
        match self {
            Self::SignerNotCurrent => "gitlab_release_sign_signer_not_current",
            Self::NotReleased(_) => "gitlab_release_sign_not_released",
            Self::KeyNotCurrent { .. } => "gitlab_release_sign_key_not_current",
            Self::ApprovingMeaningsMissing { .. } => {
                "gitlab_release_sign_approving_meanings_missing"
            }
            Self::MeaningNotApproving { .. } => "gitlab_release_sign_meaning_not_approving",
            Self::Failed(_) => "gitlab_release_sign_refused",
        }
    }
}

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
#[allow(
    clippy::too_many_lines,
    reason = "one transaction: admit, sign, verify and retain the statement set"
)]
fn sign_offline_release_attempt(
    token: &str,
    run_policy: &ProviderRunPolicy,
    checkout_commit: &str,
    signer: &OfflineSignerConfig,
    expected: &OfflineReleaseExpectations,
    facts: &attestation_verify::SummaryFacts,
    source_statements: [attestation_signing::StatementV1; 3],
) -> Result<SignedReleaseAttempt, ReleaseRefusal> {
    use attestation_verify::{ReleaseInputs, SignedStatement, build_verification_summary_with};

    if !facts.verdicts.release_verified || !facts.verdicts.roles_satisfied {
        return Err(OfflineReleaseError.into());
    }
    if expected.commit_sha != checkout_commit
        || expected.artifact_subjects.is_empty()
        || source_statements
            .iter()
            .any(|statement| statement.subject != expected.artifact_subjects)
    {
        return Err(OfflineReleaseError.into());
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
        return Err(OfflineReleaseError.into());
    }
    if signer.principal != derive_principal(&admitted) {
        return Err(OfflineReleaseError.into());
    }
    ensure_ed25519_private_key(&signer.private_key_path)?;
    let input_digest = attempt_input_digest(&admitted, facts, &source_statements)?;
    fs::create_dir_all(&signer.replay_directory).map_err(|_| OfflineReleaseError)?;
    let ledger_path = ledger_path(&signer.replay_directory, &admitted.jti);
    let mut ledger = match read_ledger(&ledger_path)? {
        Some(entry) if entry.input_digest != input_digest => return Err(OfflineReleaseError.into()),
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
        return Err(OfflineReleaseError.into());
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
    let private_facts = attestation_verify::SummaryFacts {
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
        verdicts: facts.verdicts,
    };
    let summary = build_verification_summary_with(
        &private_facts,
        inputs,
        |canonical| Ok(digest_hex(canonical)),
        |document, predicate_type| {
            let envelope: OfflineReleaseEnvelope = serde_json::from_str(document.bundle_json)
                .map_err(|_| attestation_verify::AttestationVerificationError::PredicateInvalid)?;
            let statement: attestation_signing::StatementV1 =
                serde_json::from_slice(document.payload).map_err(|_| {
                    attestation_verify::AttestationVerificationError::PredicateInvalid
                })?;
            if statement.predicate_type != predicate_type || envelope.run != run {
                return Err(attestation_verify::AttestationVerificationError::PredicateInvalid);
            }
            verify_envelope(document.payload, &envelope, signer)
                .map_err(|_| attestation_verify::AttestationVerificationError::PredicateInvalid)?;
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
pub(crate) fn verify_offline_release_attempt(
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
    use attestation_verify::{
        CYCLONEDX_PREDICATE, PROVENANCE_PREDICATE, TEST_RESULT_PREDICATE,
        VERIFICATION_SUMMARY_PREDICATE,
    };
    let statements = envelopes
        .iter()
        .map(|envelope| {
            serde_json::from_value::<attestation_signing::StatementV1>(envelope.statement.clone())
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
        if statement.type_ != attestation_signing::STATEMENT_V1_TYPE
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
    attestation_verify::check_test_result(|name| statements[2].predicate.get(name))
        .map_err(|_| OfflineReleaseError)?;
    let summary = &statements[3];
    let mut expected_summary_subjects = expected_artifacts.clone();
    expected_summary_subjects.push(attestation_signing::SubjectV1 {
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
        let digest = digest_hex(&bytes);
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
    facts: &attestation_verify::SummaryFacts,
    statements: &[attestation_signing::StatementV1; 3],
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
    Ok(digest_hex(&bytes))
}

fn ledger_path(directory: &Path, jti: &str) -> PathBuf {
    let id = digest_hex(jti.as_bytes());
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
    let output = run_tool(
        "ssh-keygen",
        &[OsStr::new("-y"), OsStr::new("-f"), path.as_os_str()],
        RELEASE_TOOL_LIMITS,
    )?;
    if !output.status.success() || !output.stdout.starts_with(b"ssh-ed25519 ") {
        return Err(OfflineReleaseError);
    }
    Ok(())
}

fn sign_envelope(
    statement: &attestation_signing::StatementV1,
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
    let output = run_tool(
        "ssh-keygen",
        &[
            OsStr::new("-Y"),
            OsStr::new("sign"),
            OsStr::new("-q"),
            OsStr::new("-f"),
            signer.private_key_path.as_os_str(),
            OsStr::new("-n"),
            OsStr::new(ENVELOPE_NAMESPACE),
            path.as_os_str(),
        ],
        RELEASE_TOOL_LIMITS,
    )?;
    if !output.status.success() {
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
) -> Result<(), ReleaseRefusal> {
    let statement: attestation_signing::StatementV1 =
        serde_json::from_value(envelope.statement.clone()).map_err(|_| OfflineReleaseError)?;
    if statement
        .canonical_bytes()
        .map_err(|_| OfflineReleaseError)?
        != payload
    {
        return Err(OfflineReleaseError.into());
    }
    judge_signature(
        &envelope_bytes(envelope)?,
        &envelope.signature,
        &signer.allowed_signers_path,
        &signer.principal,
        ENVELOPE_NAMESPACE,
    )?
    .admit(
        || format!("the release statement of {}", signer.principal),
        "list a key for it that is valid now, and run the job again",
    )
}

fn verify_envelope_with_policy(
    envelope: &OfflineReleaseEnvelope,
    allowed_signers_path: &Path,
    principal: &str,
) -> Result<(), OfflineReleaseError> {
    verify_ssh_signature_bytes(
        &envelope_bytes(envelope)?,
        &envelope.signature,
        allowed_signers_path,
        principal,
        ENVELOPE_NAMESPACE,
    )
}

/// The bytes the signature of an envelope covers.
fn envelope_bytes(envelope: &OfflineReleaseEnvelope) -> Result<Vec<u8>, OfflineReleaseError> {
    if envelope.protocol != "release-envelope/v1" {
        return Err(OfflineReleaseError);
    }
    let unsigned = UnsignedEnvelope {
        protocol: "release-envelope/v1",
        statement: &envelope.statement,
        run: &envelope.run,
    };
    serde_json_canonicalizer::to_vec(&unsigned).map_err(|_| OfflineReleaseError)
}

#[cfg(test)]
mod evidence_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
    use ix_trace_rs::trace;
    use jsonschema::{Retrieve, Uri};
    use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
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
                "ArtifactSubject.json" => include_str!(
                    "../engineering_assurance/schemas/release-records/ArtifactSubject.json"
                ),
                "AttestationStatement.json" => include_str!(
                    "../engineering_assurance/schemas/release-records/AttestationStatement.json"
                ),
                "OfflineReleaseEnvelope.json" => include_str!(
                    "../engineering_assurance/schemas/release-records/OfflineReleaseEnvelope.json"
                ),
                "SignedReleaseAttempt.json" => include_str!(
                    "../engineering_assurance/schemas/release-records/SignedReleaseAttempt.json"
                ),
                "ProviderRunAssertion.json" => include_str!(
                    "../engineering_assurance/schemas/release-records/ProviderRunAssertion.json"
                ),
                "SlsaProvenancePredicate.json" => include_str!(
                    "../engineering_assurance/schemas/release-records/SlsaProvenancePredicate.json"
                ),
                "SlsaBuilder.json" => include_str!(
                    "../engineering_assurance/schemas/release-records/SlsaBuilder.json"
                ),
                "SlsaBuildDefinition.json" => include_str!(
                    "../engineering_assurance/schemas/release-records/SlsaBuildDefinition.json"
                ),
                "SlsaResourceDescriptor.json" => include_str!(
                    "../engineering_assurance/schemas/release-records/SlsaResourceDescriptor.json"
                ),
                "SlsaRunDetails.json" => include_str!(
                    "../engineering_assurance/schemas/release-records/SlsaRunDetails.json"
                ),
                "SlsaRunMetadata.json" => include_str!(
                    "../engineering_assurance/schemas/release-records/SlsaRunMetadata.json"
                ),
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
            "SlsaBuilder" => serde_json::from_str(include_str!(
                "../engineering_assurance/schemas/release-records/SlsaBuilder.json"
            )),
            "SlsaBuildDefinition" => serde_json::from_str(include_str!(
                "../engineering_assurance/schemas/release-records/SlsaBuildDefinition.json"
            )),
            "SlsaResourceDescriptor" => serde_json::from_str(include_str!(
                "../engineering_assurance/schemas/release-records/SlsaResourceDescriptor.json"
            )),
            "SlsaRunDetails" => serde_json::from_str(include_str!(
                "../engineering_assurance/schemas/release-records/SlsaRunDetails.json"
            )),
            "SlsaRunMetadata" => serde_json::from_str(include_str!(
                "../engineering_assurance/schemas/release-records/SlsaRunMetadata.json"
            )),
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
        assert!(
            validator.is_valid(&instance),
            "{schema:?} rejects {instance:#}"
        );
    }

    #[test]
    #[trace("FR-111-AC-4")]
    fn gitlab_token_is_authenticated_and_reduced_to_non_secret_run_claims() {
        let fixture = Fixture::new();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock after epoch")
            .as_secs();
        let token = fixture.token(&json!({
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
    #[trace("FR-111-AC-17")]
    fn a_token_outside_its_time_is_not_admitted() {
        let fixture = Fixture::new();
        let now = 1_900_000_000_u64;
        let admitted = |exp: u64, nbf: u64, iat: u64| {
            let token = fixture.token(&json!({
                "iss":concat!("https:", "//gitlab.com"), "aud":"urn:agent-ix:ea-release",
                "exp":exp, "nbf":nbf, "iat":iat, "jti":"gitlab-jti-fixture",
                "project_id":"42", "project_path":"agent-ix/demo", "sha":CONFIG_SHA,
                "ref_path":"refs/tags/v1.2.3", "ref_protected":"true", "pipeline_id":"501",
                "job_id":"7001", "ci_config_ref_uri":CONFIG_URI, "ci_config_sha":CONFIG_SHA
            }));
            verify_gitlab_release_token(&token, &fixture.policy(), CONFIG_SHA, now).is_ok()
        };
        assert!(admitted(now + 1, now, now));
        assert!(!admitted(now, now, now), "expired");
        assert!(!admitted(now + 1, now + 1, now), "not yet valid");
        assert!(!admitted(now + 1, now, now + 1), "issued in the future");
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
            let token = fixture.token(&json!({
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
    #[allow(
        clippy::too_many_lines,
        reason = "one replay ledger carried through every refused and accepted attempt"
    )]
    fn offline_signing_is_one_atomic_four_statement_replay_unit() {
        let fixture = Fixture::new();
        let (signer, ssh_dir) = ssh_signer();
        let policy = fixture.policy();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock after epoch")
            .as_secs();
        let token = fixture.token(&token_claims(now));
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
                attestation_verify::PROVENANCE_PREDICATE,
                attestation_verify::CYCLONEDX_PREDICATE,
                attestation_verify::TEST_RESULT_PREDICATE,
                attestation_verify::VERIFICATION_SUMMARY_PREDICATE,
            ]
        );
        for envelope in &first.envelopes[..3] {
            assert_eq!(
                envelope.statement["subject"],
                serde_json::to_value(&expected.artifact_subjects).unwrap()
            );
        }
        let private_facts = attestation_verify::SummaryFacts {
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
            verdicts: facts.verdicts,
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
        let shared_contract = attestation_verify::build_verification_summary_with(
            &private_facts,
            attestation_verify::ReleaseInputs {
                provenance: attestation_verify::SignedStatement {
                    payload: &payloads[0],
                    bundle_json: &private_bundles[0],
                },
                sbom: attestation_verify::SignedStatement {
                    payload: &payloads[1],
                    bundle_json: &private_bundles[1],
                },
                test_result: attestation_verify::SignedStatement {
                    payload: &payloads[2],
                    bundle_json: &private_bundles[2],
                },
            },
            |canonical| Ok(digest_hex(canonical)),
            |document, predicate| {
                let envelope: OfflineReleaseEnvelope = serde_json::from_str(document.bundle_json)
                    .map_err(|_| {
                    attestation_verify::AttestationVerificationError::PredicateInvalid
                })?;
                let statement: attestation_signing::StatementV1 =
                    serde_json::from_slice(document.payload).map_err(|_| {
                        attestation_verify::AttestationVerificationError::PredicateInvalid
                    })?;
                if statement.predicate_type != predicate
                    || verify_envelope(document.payload, &envelope, &signer).is_err()
                {
                    return Err(attestation_verify::AttestationVerificationError::PredicateInvalid);
                }
                Ok(statement)
            },
        )
        .expect("shared summary verifies signed statements under explicit fixture trust");
        let private_summary: attestation_signing::StatementV1 =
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
        assert_only_a_clean_test_result_is_accepted(&first, &expected);
        let retry = sign_offline_release_attempt(
            &token,
            &policy,
            CONFIG_SHA,
            &signer,
            &expected,
            &facts,
            statements.clone(),
        )
        .expect("identical replay returns complete set");
        assert_eq!(retry, first);

        let mut different_job_claims = token_claims(now);
        different_job_claims["pipeline_id"] = json!("502");
        different_job_claims["job_id"] = json!("7002");
        let different_job_token = fixture.token(&different_job_claims);
        assert!(
            sign_offline_release_attempt(
                &different_job_token,
                &policy,
                CONFIG_SHA,
                &signer,
                &expected,
                &facts,
                statements.clone(),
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
        let empty_signers = ssh_dir.path().join("empty-allowed-signers");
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
        failed_signer.private_key_path = ssh_dir.path().join("missing-key");
        let mut failed_claims = token_claims(now);
        failed_claims["jti"] = json!("signer-failure-jti");
        let failed_token = fixture.token(&failed_claims);
        assert!(
            sign_offline_release_attempt(
                &failed_token,
                &policy,
                CONFIG_SHA,
                &failed_signer,
                &expected,
                &facts,
                statements.clone(),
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
        let failed_gate_token = fixture.token(&failed_gate_claims);
        assert!(
            sign_offline_release_attempt(
                &failed_gate_token,
                &policy,
                CONFIG_SHA,
                &signer,
                &expected,
                &failed_gate_facts,
                statements.clone(),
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
                &token, &policy, CONFIG_SHA, &signer, &expected, &facts, changed,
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
        let digest = digest_hex(b"release bytes");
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
        assert!(
            expected_release_subjects(CONFIG_SHA, directory.path(), std::slice::from_ref(&nested))
                .is_err(),
            "the caller cannot omit another file in the release root"
        );
        let nested_set = expected_release_subjects(
            CONFIG_SHA,
            directory.path(),
            &[artifact, nested.clone(), other],
        )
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
            symlink(
                linked_root.path().join("real"),
                linked_root.path().join("alias"),
            )
            .unwrap();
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
        let token = fixture.token(&token_claims(now));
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
            &token, &policy, CONFIG_SHA, &signer, &expected, &facts, statements,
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
        let token = fixture.token(&token_claims(now));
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

    fn summary_facts() -> attestation_verify::SummaryFacts {
        use attestation_verify::{ApprovalSource, ReleaseVerdicts};
        attestation_verify::SummaryFacts {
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

    fn release_statements() -> [attestation_signing::StatementV1; 3] {
        use engineering_assurance::{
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

    /// The set with another test result, under a summary that states `PASSED`
    /// and names it.
    fn assert_only_a_clean_test_result_is_accepted(
        set: &SignedReleaseAttempt,
        expected: &OfflineReleaseExpectations,
    ) {
        let check = |tests: &serde_json::Value| {
            let mut set = set.clone();
            set.envelopes[2].statement["predicate"] = tests.clone();
            let canonical = serde_json_canonicalizer::to_vec(&set.envelopes[2].statement).unwrap();
            let summary = &mut set.envelopes[3].statement["predicate"];
            assert_eq!(summary["verificationResult"], "PASSED");
            summary["inputAttestations"][2]["digest"]["sha256"] = json!(digest_hex(&canonical));
            validate_release_content(&set.envelopes, &set.envelopes[0].run, expected)
        };
        assert!(check(&json!({"result":"PASSED","failedTests":[],"warnedTests":[]})).is_ok());
        let mut failed_summary = set.clone();
        failed_summary.envelopes[3].statement["predicate"]["verificationResult"] = json!("FAILED");
        assert!(
            validate_release_content(
                &failed_summary.envelopes,
                &failed_summary.envelopes[0].run,
                expected
            )
            .is_err(),
            "a FAILED summary"
        );
        for (tests, _) in crate::offline_evidence::unclean_tests() {
            assert!(check(&tests).is_err(), "{tests}");
        }
    }

    #[test]
    #[trace("FR-068-AC-8")]
    fn provider_test_evidence_that_is_no_clean_pass_is_not_signed() {
        let expected = OfflineReleaseExpectations {
            commit_sha: CONFIG_SHA.to_owned(),
            artifact_subjects: release_statements()[2].subject.clone(),
        };
        let mut statement = serde_json::to_value(&release_statements()[2]).unwrap();
        assert!(checked_test_predicate(&statement, &expected).is_ok());
        for (tests, _) in crate::offline_evidence::unclean_tests() {
            statement["predicate"] = tests;
            assert!(checked_test_predicate(&statement, &expected).is_err());
        }
    }

    #[test]
    #[trace("FR-111-AC-4", "FR-111-AC-5")]
    fn release_gate_preserves_a_large_verified_result() {
        let (signer, _signer_directory) = ssh_signer();
        let repository = tempfile::tempdir().expect("release repository");
        let git =
            |arguments: &[&str]| crate::test_support::run_in("git", repository.path(), arguments);
        let commit = |message| {
            git(&["add", "."]);
            git(&[
                "-c",
                "user.name=Release fixture",
                "-c",
                "user.email=fixture@example.test",
                "commit",
                "--quiet",
                "-m",
                message,
            ]);
            String::from_utf8(git(&["rev-parse", "HEAD"]))
                .expect("commit ID")
                .trim()
                .to_owned()
        };
        git(&["init", "--quiet"]);
        fs::write(repository.path().join("README.md"), "Baseline\n").expect("baseline file");
        let baseline = commit("baseline");

        let anomaly = "x".repeat(1024 * 1024 + 1);
        let record = json!({
            "id": "REL-1",
            "title": "Release one",
            "type": "Release",
            "name": "Release one",
            "baseline_commit": baseline,
            "snapshot_path": "snapshot.json",
            "decision_owner": signer.principal,
            "accepted_anomalies": [&anomaly],
        });
        fs::write(
            repository.path().join("release.md"),
            format!("---\n{record}\n---\n"),
        )
        .expect("release record");
        fs::write(repository.path().join("snapshot.json"), "{}\n").expect("release snapshot");
        let release_commit = commit("release");
        let record_id =
            String::from_utf8(git(&["rev-parse", "HEAD:release.md"])).expect("record ID");
        let approval = format!(
            "Release one\n\nApproved-Record-Id: REL-1\nApproved-Record-Digest: git-blob:{}\nSigned-off-meaning: approved for release",
            record_id.trim(),
        );
        let key = format!("user.signingkey={}", signer.private_key_path.display());
        git(&[
            "-c",
            "user.name=Release fixture",
            "-c",
            "user.email=fixture@example.test",
            "-c",
            "gpg.format=ssh",
            "-c",
            &key,
            "tag",
            "-s",
            "-m",
            &approval,
            "v1.2.3",
        ]);

        let result = run_release_gate(&json!({
            "protocol": "engineering-assurance.release-verify-request/v1",
            "repository": repository.path(),
            "tag": "v1.2.3",
            "record_path": "release.md",
            "allowed_signers": signer.allowed_signers_path,
        }))
        .expect("production release gate accepts the full verifier response");
        assert_eq!(
            result["status"], "released",
            "signed release passes the gate"
        );
        assert_eq!(result["release_commit"], release_commit);
        assert!(
            result["accepted_anomalies"][0].as_str() == Some(anomaly.as_str()),
            "the gate retains the complete anomaly larger than 1 MiB"
        );
    }

    #[test]
    #[trace("FR-111-AC-9")]
    fn the_zone_of_the_host_does_not_move_the_limit_of_an_evidence_signer() {
        // Judged in a child process, because the zone is part of its environment.
        for zone in ["UTC0", "PST8", "JST-9"] {
            let output = Command::new(std::env::current_exe().expect("test executable"))
                .args([
                    "--exact",
                    "release_provenance_host::tests::judge_evidence_signer_limits",
                    "--ignored",
                ])
                .env("TZ", zone)
                .output()
                .expect("test executable launches");
            assert!(output.status.success(), "{zone}: {output:?}");
            assert!(String::from_utf8_lossy(&output.stdout).contains("running 1 test"));
        }
    }

    #[test]
    #[ignore = "run in several zones by the test above"]
    fn judge_evidence_signer_limits() {
        const NAMESPACE: &str = "provider-test-evidence-v1";
        let (signer, _signer_directory) = ssh_signer();
        let listed = fs::read_to_string(&signer.allowed_signers_path).expect("signer list");
        let signature = sign_fixture_bytes(&signer.private_key_path, NAMESPACE, b"record");
        for (hours, accepted) in [(-1, false), (1, true)] {
            let limit = time::OffsetDateTime::now_utc() + time::Duration::hours(hours);
            let limit = format!(
                "{}{:02}{:02}{:02}{:02}{:02}",
                limit.year(),
                u8::from(limit.month()),
                limit.day(),
                limit.hour(),
                limit.minute(),
                limit.second()
            );
            for suffix in ["", "Z"] {
                let option = format!(" valid-before=\"{limit}{suffix}\" ");
                fs::write(
                    &signer.allowed_signers_path,
                    listed.replacen(' ', &option, 1),
                )
                .expect("limited signer list");
                let verified = verify_ssh_signature_bytes(
                    b"record",
                    &signature,
                    &signer.allowed_signers_path,
                    &signer.principal,
                    NAMESPACE,
                );
                assert_eq!(verified.is_ok(), accepted, "{option}");
            }
        }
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
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| {
                    u8::from_str_radix(std::str::from_utf8(pair).expect("hex modulus byte"), 16)
                        .expect("valid hex modulus byte")
                })
                .collect::<Vec<_>>();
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

        fn token(&self, claims: &serde_json::Value) -> String {
            let mut header = Header::new(Algorithm::RS256);
            header.kid = Some("gitlab-fixture-key".to_owned());
            encode(&header, claims, &self.signing_key).expect("signed fixture token")
        }
    }

    #[test]
    #[trace("FR-111-AC-4")]
    fn a_bound_sbom_that_is_not_a_cyclonedx_document_is_not_signed() {
        let root = TempDir::new().unwrap();
        let git = |args: &[&str]| {
            let output = std::process::Command::new("git")
                .arg("-C")
                .arg(root.path())
                .args(args)
                .output()
                .unwrap();
            assert!(output.status.success(), "git {args:?}");
            String::from_utf8(output.stdout).unwrap().trim().to_owned()
        };
        git(&["init", "-q"]);
        git(&["config", "user.name", "Fixture"]);
        git(&["config", "user.email", "fixture@example.test"]);
        let sbom = br#"{"bomFormat":"CycloneDX","specVersion":"1.6","components":5}"#;
        fs::write(root.path().join("sbom.cdx.json"), sbom).unwrap();
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "release"]);
        let release = json!({
            "release_commit": git(&["rev-parse", "HEAD"]),
            "release": {"sbom_artifact": {
                "artifact_ref": "sbom.cdx.json",
                "media_type": "application/vnd.cyclonedx+json",
                "digest": format!("sha256:{}", digest_hex(sbom)),
            }},
        });
        assert!(verify_signed_release_sbom_binding(&release, root.path(), sbom).is_err());
    }

    #[test]
    #[trace("FR-111-AC-4", "FR-111-AC-5", "FR-066-AC-6")]
    #[allow(
        clippy::too_many_lines,
        reason = "one repository fixture carried through every gate outcome"
    )]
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
        let snapshot_marker = "fixture-release-evidence-snapshot";
        fs::write(repository.join("docs/snapshot.json"), snapshot_marker).unwrap();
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
            "approver":"alice", "meaning":["approved for release"],
            "signed_at":"2026-12-21T12:00:00Z",
            "release":{"id":"fixture","sbom_artifact":{
                "artifact_ref":"docs/sbom.cdx.json",
                "media_type":"application/vnd.cyclonedx+json",
                "digest":format!("sha256:{}", digest_hex(sbom_bytes))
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
            "_type":attestation_signing::STATEMENT_V1_TYPE,
            "subject":expected.artifact_subjects,
            "predicateType":attestation_verify::TEST_RESULT_PREDICATE,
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
            token: fixture.token(&claims),
            repository,
            artifact_paths: vec![artifact, windows_artifact],
            sbom_path: sbom,
            test_result_path: test_result,
            role_evidence_path,
        };
        let receiver = OfflineReleaseReceiverConfig {
            run_policy: fixture.policy(),
            role_policy: approval_gate::RolePolicy {
                protocol: approval_gate::POLICY_PROTOCOL.to_owned(),
                required_roles: vec!["release".to_owned()],
                individuals: [(
                    "alice".to_owned(),
                    vec![approval_gate::AccountRef {
                        source: "provider-local".to_owned(),
                        id: signer.principal.clone(),
                    }],
                )]
                .into(),
                roles: [("release".to_owned(), vec!["alice".to_owned()])].into(),
                agents: vec![],
            },
            approving_meanings: Some(ReleaseApprovingMeanings {
                release_tag: ApprovingMeanings::without_a_file(),
                roles: [(
                    "release".to_owned(),
                    vec!["approved".to_owned()].try_into().expect("one meaning"),
                )]
                .into(),
            }),
            test_evidence_principal: signer.principal.clone(),
            base_branch: "main".to_owned(),
            record_path: "docs/release.md".to_owned(),
            allowed_signers_path: signer.allowed_signers_path.clone(),
            identity_registry: None,
            signer: signer.clone(),
        };
        let mut called = 0;
        // Evidence signed by a key the receiver does not list, or changed after
        // it was signed, signs nothing (FR-111).
        let (unlisted, _unlisted_dir) = ssh_signer();
        for (path, good, unsigned, namespace) in [
            (
                &request.role_evidence_path,
                &role_evidence,
                &role_unsigned,
                "provider-role-approval-v1",
            ),
            (
                &request.test_result_path,
                &test_evidence,
                &test_unsigned,
                "provider-test-evidence-v1",
            ),
        ] {
            let signature = json!(sign_fixture_bytes(
                &unlisted.private_key_path,
                namespace,
                &serde_json_canonicalizer::to_vec(unsigned).unwrap(),
            ));
            let mut foreign = good.clone();
            let mut invalid = good.clone();
            if namespace == "provider-role-approval-v1" {
                foreign["approvals"][0]["signature"] = signature;
                invalid["approvals"][0]["change_reference"] = json!("example-project/change-2");
            } else {
                foreign["signature"] = signature;
                invalid["statement"]["predicate"]["passedTests"] = json!(["added"]);
            }
            for (case, evidence) in [("unlisted key", foreign), ("invalid signature", invalid)] {
                fs::write(path, serde_json::to_vec(&evidence).unwrap()).unwrap();
                assert!(
                    produce_offline_release_attempt_with_gates(&request, &receiver, |_| Ok(
                        release_gate_result.clone()
                    ))
                    .is_err(),
                    "{namespace}: {case} was signed"
                );
            }
            fs::write(path, serde_json::to_vec(good).unwrap()).unwrap();
        }
        let result =
            produce_offline_release_attempt_with_gates(&request, &receiver, |gate_request| {
                called += 1;
                assert_eq!(
                    gate_request["protocol"],
                    "engineering-assurance.release-verify-request/v1"
                );
                assert_eq!(gate_request["require_current_signer"], true);
                assert_eq!(
                    gate_request["approving_meanings"],
                    json!(["approved for release"])
                );
                Ok(release_gate_result.clone())
            })
            .expect("protected production route creates release set");
        assert!(
            verify_signed_release_sbom_binding(
                &release_gate_result,
                &request.repository,
                sbom_bytes
            )
            .is_ok()
        );
        assert!(
            verify_signed_release_sbom_binding(
                &release_gate_result,
                &request.repository,
                br#"{"bomFormat":"CycloneDX","specVersion":"1.7"}"#
            )
            .is_err()
        );
        assert!(
            verify_signed_release_sbom_binding(
                &json!({"status":"released","release_commit":commit,"release":{"id":"fixture"}}),
                &request.repository,
                sbom_bytes
            )
            .is_err()
        );
        let mut mismatched_release = release_gate_result.clone();
        mismatched_release["release_commit"] = json!("f".repeat(40));
        assert!(
            produce_offline_release_attempt_with_gates(&request, &receiver, |_| Ok(
                mismatched_release.clone()
            ))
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
        assert_eq!(called, 1);
        assert_eq!(result.envelopes.len(), 4);
        assert_eq!(
            result
                .envelopes
                .iter()
                .map(|envelope| envelope.statement["predicateType"].clone())
                .collect::<Vec<_>>(),
            [
                attestation_verify::PROVENANCE_PREDICATE,
                attestation_verify::CYCLONEDX_PREDICATE,
                attestation_verify::TEST_RESULT_PREDICATE,
                attestation_verify::VERIFICATION_SUMMARY_PREDICATE,
            ]
        );
        for envelope in &result.envelopes[..3] {
            assert_eq!(
                envelope.statement["subject"],
                json!(expected.artifact_subjects)
            );
        }
        for envelope in &result.envelopes {
            assert!(!envelope.statement.to_string().contains(snapshot_marker));
        }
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
            concat!(
                "https:",
                "//schemas.agent-ix.org/agent-ix/engineering-assurance-release-build/v1"
            )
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
        ))
        .unwrap();
        let schema_validator = jsonschema::options()
            .with_retriever(ReleaseSchemaRetriever)
            .build(&schema)
            .unwrap();
        let mut beyond_safe = serde_json::to_value(&after_2038).unwrap();
        beyond_safe["issued_at"] = json!(9_007_199_254_740_992_u64);
        assert!(!schema_validator.is_valid(&beyond_safe));
        std::thread::sleep(std::time::Duration::from_millis(1100));
        let retry_after_clock_tick =
            produce_offline_release_attempt_with_gates(&request, &receiver, |_| {
                Ok(release_gate_result.clone())
            })
            .expect("production retry reuses its first admitted time after clock advances");
        assert_eq!(retry_after_clock_tick, result);

        let mut swapped_run_claims = token_claims(now);
        swapped_run_claims["sha"] = json!(commit);
        swapped_run_claims["jti"] = json!("production-entrypoint-jti");
        swapped_run_claims["pipeline_id"] = json!("502");
        swapped_run_claims["job_id"] = json!("7002");
        let mut swapped_run = request.clone();
        swapped_run.token = fixture.token(&swapped_run_claims);
        assert!(
            produce_offline_release_attempt_with_gates(&swapped_run, &receiver, |_| Ok(
                release_gate_result.clone()
            ))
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
            produce_offline_release_attempt_with_gates(&swapped_run, &receiver, |_| Ok(
                release_gate_result.clone()
            ))
            .is_err(),
            "test evidence from the original pipeline/job cannot be rebound to a changed run"
        );
        let mut replay_mismatch = request.clone();
        let mut changed_claims = token_claims(now);
        changed_claims["sha"] = json!(commit);
        changed_claims["jti"] = json!("production-evidence-mismatch");
        replay_mismatch.token = fixture.token(&changed_claims);
        assert!(
            produce_offline_release_attempt_with_gates(&replay_mismatch, &receiver, |_| Ok(
                release_gate_result.clone()
            ))
            .is_err(),
            "signed retained evidence cannot be replayed under another token id"
        );
        let mut denied_request = request.clone();
        let mut denied_claims = token_claims(now);
        denied_claims["sha"] = json!(commit);
        denied_claims["jti"] = json!("production-release-gate-denial");
        denied_request.token = fixture.token(&denied_claims);
        assert!(
            produce_offline_release_attempt_with_gates(&denied_request, &receiver, |_| Ok(
                json!({"status":"not_released"})
            ))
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

    #[test]
    #[trace("FR-111-AC-16")]
    fn a_signed_set_is_checked_against_the_files_policy_signer_and_commit() {
        use crate::release_input_host::{ReleaseInputError, gitlab_release_verify};

        let fixture = Fixture::new();
        let (signer, ssh_dir) = ssh_signer();
        let policy = fixture.policy();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock after epoch")
            .as_secs();
        let artifacts = tempfile::tempdir().expect("artifact directory");
        let root = artifacts.path().canonicalize().expect("artifact root");
        let binary = root.join("tool-macos");
        fs::write(&binary, b"release bytes").unwrap();
        let subjects = release_artifact_subjects(&root).expect("subjects");
        let mut statements = release_statements();
        for statement in &mut statements {
            statement.subject.clone_from(&subjects);
        }
        // An SBOM that signing admits and that makes the set larger than 16 MiB.
        statements[1]
            .predicate
            .insert("padding".to_owned(), json!("x".repeat(17 * 1024 * 1024)));
        let expected = OfflineReleaseExpectations {
            commit_sha: CONFIG_SHA.to_owned(),
            artifact_subjects: subjects,
        };
        let release_set = sign_offline_release_attempt(
            &fixture.token(&token_claims(now)),
            &policy,
            CONFIG_SHA,
            &signer,
            &expected,
            &summary_facts(),
            statements,
        )
        .expect("signed set");
        let set_path = ssh_dir.path().join("release-set.json");
        fs::write(&set_path, serde_json::to_vec(&release_set).unwrap()).unwrap();
        let request = json!({
            "protocol": "engineering-assurance.gitlab-release-verify-request/v1",
            "set_path": set_path,
            "run_policy": policy,
            "allowed_signers_path": signer.allowed_signers_path,
            "principal": signer.principal,
            "commit_sha": CONFIG_SHA,
            "artifact_root": root,
        });
        let check =
            |request: &serde_json::Value| gitlab_release_verify(request.to_string().as_bytes());
        let refused = |request: &serde_json::Value| {
            assert!(
                matches!(check(request), Err(ReleaseInputError::ReleaseSet)),
                "{request}"
            );
        };

        let line = check(&request).expect("the signed set verifies");
        let result: serde_json::Value = serde_json::from_slice(&line).unwrap();
        assert_eq!(result["status"], "verified");

        let empty_signers = ssh_dir.path().join("empty-allowed-signers");
        fs::write(&empty_signers, "").unwrap();
        for (field, value) in [
            ("principal", json!("provider:42:1:1")),
            (
                "commit_sha",
                json!("fedcba9876543210fedcba9876543210fedcba98"),
            ),
            ("allowed_signers_path", json!(empty_signers)),
        ] {
            let mut other = request.clone();
            other[field] = value;
            refused(&other);
        }
        let mut other_project = request.clone();
        other_project["run_policy"]["project_id"] = json!("43");
        refused(&other_project);

        let mut altered = serde_json::to_value(&release_set).unwrap();
        altered["envelopes"][0]["statement"]["predicate"] = json!({"altered": true});
        let altered_path = ssh_dir.path().join("altered-set.json");
        fs::write(&altered_path, altered.to_string()).unwrap();
        let mut other = request.clone();
        other["set_path"] = json!(altered_path);
        refused(&other);

        fs::write(&binary, b"release byteZ").unwrap();
        refused(&request);
        fs::write(&binary, b"release bytes").unwrap();
        fs::write(root.join("added"), b"x").unwrap();
        refused(&request);
        fs::remove_file(root.join("added")).unwrap();
        check(&request).expect("the restored files verify");
        fs::remove_file(&binary).unwrap();
        refused(&request);
    }
}

#[cfg(test)]
mod child_reason_tests {
    use ix_trace_rs::trace;

    use super::*;
    use crate::process_host::{broken_repository, failing_program, take_reports};

    #[trace("FR-120-AC-3")]
    #[test]
    fn a_failed_tool_of_the_release_attestation_shows_its_reason() {
        let directory = tempfile::tempdir().expect("directory");
        take_reports();
        broken_repository(directory.path());
        let arguments = [
            OsStr::new("-C"),
            directory.path().as_os_str(),
            OsStr::new("status"),
        ];
        let status = run_tool("git", &arguments, RELEASE_TOOL_LIMITS);
        assert!(status.is_ok());
        let reports = take_reports();
        assert!(reports.contains("stand-in-git-dir"), "{reports}");
        let program = failing_program(directory.path());
        assert!(run_with_input(&program, &[], &[], b"").is_ok());
        let reports = take_reports();
        assert!(reports.contains("stand-in-program-reason"), "{reports}");
    }
}
