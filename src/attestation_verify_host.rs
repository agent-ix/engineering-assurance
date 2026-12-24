// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Bounded command boundary for `attestation-verify` (FR-068).

use engineering_assurance::identifiers::{GITHUB_ORIGIN, github_url};
use std::{
    ffi::{OsStr, OsString},
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
    time::Duration,
};

use engineering_assurance::{
    attestation_signing::{
        BundleVerifier, SourceWorkflowPolicy, TransparencyRequirement, WorkflowIdentityDocument,
        WorkflowIdentityPolicy, WorkflowRole,
    },
    attestation_verify::{
        ApprovalSource, ArtifactSubject, AttestationVerificationError, ExpectedRelease,
        ReleaseInputs, ReleaseVerdicts, SignedStatement, TestRefusal, canonical_digest, policy_uri,
        verifier_id, verify_release_attestation_set,
    },
    producer_execution::private_git_store::HttpsGitDestinationResolver,
};
use ix_trace_rs::implements;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::{
    github_trust_root_host::TrustRootError,
    process_host::{self, ProcessLimits},
    receipt_host,
    release_roles_host::{self, ReleaseRolesError, RoleApproval, RoleOutcome, RoleSources},
};

const REQUEST_PROTOCOL: &str = "engineering-assurance.attestation-verify-request/v1";
const RESULT_PROTOCOL: &str = "engineering-assurance.attestation-verify-result/v1";
pub(crate) const MAX_DOCUMENT_BYTES: u64 = 16 * 1024 * 1024;
pub(crate) const MAX_ARTIFACT_BYTES: u64 = 2 * 1024 * 1024 * 1024;
pub(crate) const MAX_ARTIFACTS: usize = 64;
const PROCESS_TIMEOUT: Duration = Duration::from_secs(30);
const REMOVED_GIT_ENVIRONMENT: [&str; 12] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_EXTERNAL_DIFF",
    "GIT_DIFF_OPTS",
    "GIT_NAMESPACE",
    "GIT_COMMON_DIR",
    "GIT_CONFIG_PARAMETERS",
    "GIT_CONFIG_COUNT",
    "GIT_REPLACE_REF_BASE",
];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    protocol: String,
    github_repository: String,
    repository: PathBuf,
    tag: String,
    record_path: String,
    allowed_signers_path: String,
    base_branch: String,
    signer_repository: String,
    signer_workflow_path: String,
    signer_ref: String,
    transparency: String,
    artifacts: Vec<ArtifactRequest>,
    statements: StatementSetRequest,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ArtifactRequest {
    name: String,
    path: PathBuf,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StatementSetRequest {
    provenance: SignedStatementRequest,
    sbom: SignedStatementRequest,
    test_result: SignedStatementRequest,
    summary: SignedStatementRequest,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SignedStatementRequest {
    payload: PathBuf,
    bundle: PathBuf,
}

#[derive(Serialize)]
struct ResultLine {
    protocol: &'static str,
    status: &'static str,
    tag: String,
    commit: String,
    /// What the release tag states; it is not judged here.
    approval: TagApproval,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    role_approvals: Vec<RoleApproval>,
}

#[derive(Serialize)]
struct TagApproval {
    approver: serde_json::Value,
    meaning: serde_json::Value,
}

#[derive(Debug, Error)]
pub(crate) enum AttestationVerifyError {
    #[error("attestation-verify request is not readable JSON")]
    Unreadable,
    #[error("attestation-verify request is not an exact valid request")]
    Invalid,
    #[error("attestation-verify policy is not a valid protected policy document")]
    Policy,
    #[error("attestation-verify approval-statement source is unavailable")]
    RoleSourceUnavailable,
    #[error(transparent)]
    Roles(ReleaseRolesError),
    #[error("attestation-verify policy base branch is not protected")]
    Unprotected,
    #[error("attestation-verify release tag is not verified")]
    Release,
    #[error("attestation-verify statement set is invalid")]
    Statement,
    #[error(
        "attestation-verify verification summary names no approvalSource, as written before version 0.13.0"
    )]
    SummaryWithoutApprovalSource,
    #[error("attestation-verify signed test result is not a clean pass: {0}")]
    Tests(TestRefusal),
    #[error("attestation-verify result cannot be encoded")]
    Encoding,
    #[error(transparent)]
    TrustRoot(TrustRootError),
}

impl AttestationVerifyError {
    pub(crate) const fn code(&self) -> &'static str {
        match self {
            Self::Unreadable => "attestation_verify_request_unreadable",
            Self::Invalid => "attestation_verify_request_invalid",
            Self::Policy => "attestation_verify_policy_invalid",
            Self::RoleSourceUnavailable => "release_roles_source_unavailable",
            Self::Roles(error) => error.code(),
            Self::Unprotected => "policy_branch_unprotected",
            Self::Release => "release_not_verified",
            Self::Statement => "attestation_set_invalid",
            Self::SummaryWithoutApprovalSource => "release_summary_approval_source_missing",
            Self::Tests(_) => "release_tests_not_passed",
            Self::Encoding => "attestation_verify_result_encoding_failed",
            Self::TrustRoot(error) => error.code(),
        }
    }
}

/// Verify one release-attestation set and the signed release tag it describes.
pub(crate) fn execute(bytes: &[u8]) -> Result<Vec<u8>, AttestationVerifyError> {
    let resolver = HttpsGitDestinationResolver::new(GITHUB_ORIGIN)
        .map_err(|_| AttestationVerifyError::RoleSourceUnavailable)?;
    execute_with(
        bytes,
        &RoleSources {
            gh: OsStr::new("gh"),
            resolver: &resolver,
            verifier_for: &|transparency| {
                receipt_host::sigstore_verifier(transparency)
                    .map(|verifier| Box::new(verifier) as Box<dyn BundleVerifier>)
            },
        },
    )
}

#[implements(
    "FR-067-AC-9",
    "FR-068-AC-1",
    "FR-068-AC-8",
    "FR-068-AC-9",
    "FR-068-AC-10"
)]
pub(crate) fn execute_with(
    bytes: &[u8],
    sources: &RoleSources<'_>,
) -> Result<Vec<u8>, AttestationVerifyError> {
    let request = parse_request(bytes)?;
    validate_request(&request)?;
    if !checkout_matches_repository(&request.repository, &request.github_repository)? {
        return Err(AttestationVerifyError::Invalid);
    }
    let base_commit = protected_base_commit(
        sources.gh,
        &request.github_repository,
        &request.repository,
        &request.base_branch,
    )?;
    let policies = load_verification_policies(&request, &base_commit)?;
    let (commit, approval) = verify_release_tag(&request, &base_commit)?;
    let release_verified = true;
    let (approval_source, role_approvals) =
        match verify_role_statements(&request, &commit, sources)? {
            RoleOutcome::Satisfied(found) => (ApprovalSource::PerPrStatements, found.approvals),
            RoleOutcome::NotRetained => (ApprovalSource::SignedTag, Vec::new()),
        };
    let attestations = read_attestations(&request)?;
    let expected = expected_release(
        &request,
        &commit,
        attestations.artifacts.clone(),
        attestations.input_digests.clone(),
        approval_source,
    );
    let verifier =
        (sources.verifier_for)(policies.transparency).map_err(AttestationVerifyError::TrustRoot)?;
    verify_release_attestation_set(
        verifier.as_ref(),
        &policies.signer,
        &policies.source,
        &expected,
        ReleaseVerdicts {
            release_verified,
            roles_satisfied: true,
            approval_source,
        },
        attestations.inputs(),
        attestations.summary.signed(),
    )
    .map_err(|error| match error {
        AttestationVerificationError::TestsNotPassed(tests) => AttestationVerifyError::Tests(tests),
        AttestationVerificationError::SummaryWithoutApprovalSource => {
            AttestationVerifyError::SummaryWithoutApprovalSource
        }
        _ => AttestationVerifyError::Statement,
    })?;
    encode_result(request.tag, commit, approval, role_approvals)
}

struct VerificationPolicies {
    signer: WorkflowIdentityPolicy,
    source: SourceWorkflowPolicy,
    transparency: TransparencyRequirement,
}

struct AttestationSet {
    artifacts: Vec<ArtifactSubject>,
    input_digests: [String; 3],
    provenance: ReadStatement,
    sbom: ReadStatement,
    test_result: ReadStatement,
    summary: ReadStatement,
}

fn parse_request(bytes: &[u8]) -> Result<Request, AttestationVerifyError> {
    let value: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|_| AttestationVerifyError::Unreadable)?;
    serde_json::from_value(value).map_err(|_| AttestationVerifyError::Invalid)
}

fn load_verification_policies(
    request: &Request,
    base_commit: &str,
) -> Result<VerificationPolicies, AttestationVerifyError> {
    let identity_bytes = git_show_base_file(
        &request.repository,
        base_commit,
        ".engineering-assurance/workflow-identities.json",
        MAX_DOCUMENT_BYTES,
    )
    .map_err(|()| AttestationVerifyError::Policy)?;
    let identities = WorkflowIdentityDocument::parse(&identity_bytes)
        .map_err(|_| AttestationVerifyError::Policy)?;
    let transparency = match request.transparency.as_str() {
        "public_log" => TransparencyRequirement::PublicLog,
        "timestamp_only" => TransparencyRequirement::TimestampOnly,
        _ => return Err(AttestationVerifyError::Invalid),
    };
    let signer = identities
        .signer_policy(
            WorkflowRole::ReleaseAttester,
            &request.signer_repository,
            &request.signer_workflow_path,
            &request.signer_ref,
            transparency,
        )
        .ok_or(AttestationVerifyError::Policy)?;
    let source = identities
        .source_policy(
            WorkflowRole::ReleaseAttester,
            &request.signer_repository,
            &request.signer_workflow_path,
            &request.signer_ref,
        )
        .ok_or(AttestationVerifyError::Policy)?;
    Ok(VerificationPolicies {
        signer,
        source,
        transparency,
    })
}

/// The `release-verify` request for the tag. Its trust source is the committed
/// file at the protected base commit, so the enrollment and the verifier
/// policy beside it are captured with it (FR-095, FR-097).
#[implements("FR-067-AC-3", "FR-067-AC-12")]
fn release_request(request: &Request, base_commit: &str) -> serde_json::Value {
    serde_json::json!({
        "protocol": "engineering-assurance.release-verify-request/v1",
        "repository": &request.repository,
        "tag": &request.tag,
        "record_path": &request.record_path,
        "allowed_signers": format!("{base_commit}:{}", request.allowed_signers_path),
    })
}

fn verify_release_tag(
    request: &Request,
    base_commit: &str,
) -> Result<(String, TagApproval), AttestationVerifyError> {
    let release_request = release_request(request, base_commit);
    let release_output = crate::release_host::execute(release_request.to_string().as_bytes())
        .map_err(|error| match error {
            crate::release_host::ReleaseVerifyError::AllowedSigners => {
                AttestationVerifyError::Policy
            }
            _ => AttestationVerifyError::Release,
        })?;
    let release_value: serde_json::Value =
        serde_json::from_slice(&release_output).map_err(|_| AttestationVerifyError::Release)?;
    if release_value
        .get("status")
        .and_then(serde_json::Value::as_str)
        != Some("released")
    {
        return Err(AttestationVerifyError::Release);
    }
    let member = |name: &str| {
        release_value
            .get(name)
            .cloned()
            .ok_or(AttestationVerifyError::Release)
    };
    let approval = TagApproval {
        approver: member("approver")?,
        meaning: member("meaning")?,
    };
    Ok((
        resolve_tag_commit(&request.repository, &request.tag)?,
        approval,
    ))
}

fn read_attestations(request: &Request) -> Result<AttestationSet, AttestationVerifyError> {
    let artifacts = request
        .artifacts
        .iter()
        .map(|artifact| {
            let path = absolute_file(&artifact.path, MAX_ARTIFACT_BYTES)
                .map_err(|()| AttestationVerifyError::Invalid)?;
            Ok(ArtifactSubject {
                name: artifact.name.clone(),
                sha256: sha256_file(&path).map_err(|()| AttestationVerifyError::Statement)?,
            })
        })
        .collect::<Result<Vec<_>, AttestationVerifyError>>()?;
    let provenance = read_signed_statement(&request.statements.provenance)?;
    let sbom = read_signed_statement(&request.statements.sbom)?;
    let test_result = read_signed_statement(&request.statements.test_result)?;
    let summary = read_signed_statement(&request.statements.summary)?;
    let input_digests = [
        canonical_digest(&provenance.payload, sha256_canonical_bytes)
            .map_err(|_| AttestationVerifyError::Statement)?,
        canonical_digest(&sbom.payload, sha256_canonical_bytes)
            .map_err(|_| AttestationVerifyError::Statement)?,
        canonical_digest(&test_result.payload, sha256_canonical_bytes)
            .map_err(|_| AttestationVerifyError::Statement)?,
    ];
    Ok(AttestationSet {
        artifacts,
        input_digests,
        provenance,
        sbom,
        test_result,
        summary,
    })
}

fn expected_release(
    request: &Request,
    commit: &str,
    artifacts: Vec<ArtifactSubject>,
    input_digests: [String; 3],
    approval_source: ApprovalSource,
) -> ExpectedRelease {
    let repository = request.github_repository.clone();
    let verifier_id = verifier_id(
        &request.signer_repository,
        &request.signer_workflow_path,
        &request.signer_ref,
    );
    let policy_uri = policy_uri(&repository, &request.base_branch);
    ExpectedRelease {
        repository,
        tag: request.tag.clone(),
        commit: commit.to_owned(),
        policy_uri,
        verifier_id,
        artifacts,
        input_digests,
        approval_source,
    }
}

impl AttestationSet {
    fn inputs(&self) -> ReleaseInputs<'_> {
        ReleaseInputs {
            provenance: self.provenance.signed(),
            sbom: self.sbom.signed(),
            test_result: self.test_result.signed(),
        }
    }
}

impl ReadStatement {
    fn signed(&self) -> SignedStatement<'_> {
        SignedStatement {
            payload: &self.payload,
            bundle_json: &self.bundle,
        }
    }
}

fn encode_result(
    tag: String,
    commit: String,
    approval: TagApproval,
    role_approvals: Vec<RoleApproval>,
) -> Result<Vec<u8>, AttestationVerifyError> {
    let mut result = serde_json::to_vec(&ResultLine {
        protocol: RESULT_PROTOCOL,
        status: "verified",
        tag,
        commit,
        approval,
        role_approvals,
    })
    .map_err(|_| AttestationVerifyError::Encoding)?;
    result.push(b'\n');
    Ok(result)
}

/// Require role coverage from the shared FR-067 role evaluation. A caller's own
/// verdict or statements are never inputs.
#[implements("FR-067-AC-1", "FR-067-AC-9")]
fn verify_role_statements(
    request: &Request,
    commit: &str,
    sources: &RoleSources<'_>,
) -> Result<RoleOutcome, AttestationVerifyError> {
    release_roles_host::evaluate(
        &release_roles_host::Request {
            protocol: release_roles_host::REQUEST_PROTOCOL.to_owned(),
            repository: request.repository.clone(),
            github_repository: request.github_repository.clone(),
            base_branch: request.base_branch.clone(),
            tag: request.tag.clone(),
            commit: commit.to_owned(),
        },
        sources,
    )
    .map_err(AttestationVerifyError::Roles)
}

struct ReadStatement {
    payload: Vec<u8>,
    bundle: String,
}

fn validate_request(request: &Request) -> Result<(), AttestationVerifyError> {
    if request.protocol != REQUEST_PROTOCOL
        || !valid_repository(&request.github_repository)
        || !request.repository.is_absolute()
        || !is_plain_ref_part(&request.tag)
        || !engineering_assurance::release::is_repository_path(&request.record_path)
        || !engineering_assurance::release::is_repository_path(&request.allowed_signers_path)
        || request.allowed_signers_path.starts_with('-')
        || !is_plain_ref_part(&request.base_branch)
        || !valid_repository(&request.signer_repository)
        || !valid_workflow_path(&request.signer_workflow_path)
        || !request.signer_ref.starts_with("refs/tags/")
        || !valid_ref(&request.signer_ref)
        || request.artifacts.is_empty()
        || request.artifacts.len() > MAX_ARTIFACTS
    {
        return Err(AttestationVerifyError::Invalid);
    }
    let mut names = std::collections::BTreeSet::new();
    if request.artifacts.iter().any(|artifact| {
        artifact.name.is_empty()
            || artifact.name.len() > 1024
            || !artifact.path.is_absolute()
            || !names.insert(artifact.name.as_str())
    }) {
        return Err(AttestationVerifyError::Invalid);
    }
    Ok(())
}

fn read_signed_statement(
    request: &SignedStatementRequest,
) -> Result<ReadStatement, AttestationVerifyError> {
    let payload = read_bounded(&request.payload, MAX_DOCUMENT_BYTES)
        .map_err(|()| AttestationVerifyError::Statement)?;
    let bundle = read_bounded(&request.bundle, MAX_DOCUMENT_BYTES)
        .map_err(|()| AttestationVerifyError::Statement)?;
    let bundle = String::from_utf8(bundle).map_err(|_| AttestationVerifyError::Statement)?;
    Ok(ReadStatement { payload, bundle })
}

#[implements("FR-066-AC-9", "FR-068-AC-1")]
pub(crate) fn sha256_file(path: &Path) -> Result<String, ()> {
    let mut file = File::open(path).map_err(|_| ())?;
    let mut digest = Sha256::new();
    let mut buffer = vec![0_u8; 65_536].into_boxed_slice();
    loop {
        let bytes_read = file.read(&mut buffer).map_err(|_| ())?;
        if bytes_read == 0 {
            break;
        }
        digest.update(&buffer[..bytes_read]);
    }
    lower_hex(&digest.finalize())
}

/// Digests the bytes in memory, so that no temporary folder can make a good
/// statement read as invalid.
#[implements("FR-114-AC-18")]
pub(crate) fn sha256_canonical_bytes(canonical: &[u8]) -> Result<String, ()> {
    lower_hex(&Sha256::digest(canonical))
}

fn lower_hex(bytes: &[u8]) -> Result<String, ()> {
    use std::fmt::Write as _;

    let mut output = String::with_capacity(64);
    for byte in bytes {
        write!(output, "{byte:02x}").map_err(|_| ())?;
    }
    Ok(output)
}

pub(crate) fn absolute_file(path: &Path, max_bytes: u64) -> Result<PathBuf, ()> {
    if !path.is_absolute() {
        return Err(());
    }
    let metadata = fs::metadata(path).map_err(|_| ())?;
    if !metadata.is_file() || metadata.len() > max_bytes {
        return Err(());
    }
    Ok(path.to_path_buf())
}

pub(crate) fn read_bounded(path: &Path, max_bytes: u64) -> Result<Vec<u8>, ()> {
    absolute_file(path, max_bytes)?;
    let file = File::open(path).map_err(|_| ())?;
    let mut bytes = Vec::new();
    file.take(max_bytes + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| ())?;
    if u64::try_from(bytes.len()).map_or(true, |len| len > max_bytes) {
        return Err(());
    }
    Ok(bytes)
}

fn resolve_tag_commit(repository: &Path, tag: &str) -> Result<String, AttestationVerifyError> {
    let revision = OsString::from(format!("{tag}^{{commit}}"));
    let args = [
        OsStr::new("-C"),
        repository.as_os_str(),
        OsStr::new("rev-parse"),
        OsStr::new("--verify"),
        OsStr::new("--end-of-options"),
        revision.as_os_str(),
    ];
    let output = run_git(&args, 1024).map_err(|_| AttestationVerifyError::Release)?;
    if !output.status.success() {
        return Err(AttestationVerifyError::Release);
    }
    let commit = String::from_utf8(output.stdout)
        .map_err(|_| AttestationVerifyError::Release)?
        .trim()
        .to_owned();
    if !(commit.len() == 40 || commit.len() == 64)
        || !commit
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
    {
        return Err(AttestationVerifyError::Release);
    }
    Ok(commit)
}

fn git_show_base_file(
    repository: &Path,
    commit: &str,
    path: &str,
    max_bytes: u64,
) -> Result<Vec<u8>, ()> {
    if !is_commit_id(commit) {
        return Err(());
    }
    let object = OsString::from(format!("{commit}:{path}"));
    let args = [
        OsStr::new("-C"),
        repository.as_os_str(),
        OsStr::new("show"),
        OsStr::new("--no-ext-diff"),
        OsStr::new("--no-textconv"),
        object.as_os_str(),
    ];
    let output =
        run_git(&args, usize::try_from(max_bytes).unwrap_or(usize::MAX)).map_err(|_| ())?;
    if !output.status.success()
        || u64::try_from(output.stdout.len()).map_or(true, |size| size > max_bytes)
    {
        return Err(());
    }
    Ok(output.stdout)
}

fn run_git(
    arguments: &[&OsStr],
    max_output_bytes: usize,
) -> Result<crate::process_host::CompletedProcess, crate::process_host::ProcessError> {
    let removed = REMOVED_GIT_ENVIRONMENT.map(OsStr::new);
    process_host::watched(
        "git",
        &[0],
        process_host::run_configured(
            OsStr::new("/usr/bin/git"),
            arguments,
            None,
            &[],
            &removed,
            ProcessLimits {
                timeout: PROCESS_TIMEOUT,
                max_output_bytes,
            },
        ),
    )
}

fn protected_base_commit(
    gh: &OsStr,
    repository: &str,
    repository_path: &Path,
    branch: &str,
) -> Result<String, AttestationVerifyError> {
    let response = receipt_host::gh_api_json_with(gh, &github_branch_endpoint(repository, branch))
        .map_err(|()| AttestationVerifyError::Unprotected)?;
    if response
        .get("protected")
        .and_then(serde_json::Value::as_bool)
        != Some(true)
    {
        return Err(AttestationVerifyError::Unprotected);
    }
    let protected_commit = response
        .pointer("/commit/sha")
        .and_then(serde_json::Value::as_str)
        .filter(|commit| is_commit_id(commit))
        .ok_or(AttestationVerifyError::Unprotected)?;
    let local_commit = local_base_commit(repository_path, branch)?;
    if protected_commit != local_commit {
        return Err(AttestationVerifyError::Unprotected);
    }
    Ok(protected_commit.to_owned())
}

fn local_base_commit(repository: &Path, branch: &str) -> Result<String, AttestationVerifyError> {
    let revision = OsString::from(format!("refs/remotes/origin/{branch}^{{commit}}"));
    let args = [
        OsStr::new("-C"),
        repository.as_os_str(),
        OsStr::new("rev-parse"),
        OsStr::new("--verify"),
        OsStr::new("--end-of-options"),
        revision.as_os_str(),
    ];
    let output = run_git(&args, 1024).map_err(|_| AttestationVerifyError::Unprotected)?;
    if !output.status.success() {
        return Err(AttestationVerifyError::Unprotected);
    }
    let commit = String::from_utf8(output.stdout)
        .map_err(|_| AttestationVerifyError::Unprotected)?
        .trim()
        .to_owned();
    if !is_commit_id(&commit) {
        return Err(AttestationVerifyError::Unprotected);
    }
    Ok(commit)
}

fn is_commit_id(value: &str) -> bool {
    (value.len() == 40 || value.len() == 64)
        && value
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}

fn github_branch_endpoint(repository: &str, branch: &str) -> String {
    let encoded_branch = branch.replace('/', "%2F");
    format!("repos/{repository}/branches/{encoded_branch}")
}

fn checkout_matches_repository(
    repository_path: &Path,
    expected_repository: &str,
) -> Result<bool, AttestationVerifyError> {
    let args = [
        OsStr::new("-C"),
        repository_path.as_os_str(),
        OsStr::new("remote"),
        OsStr::new("get-url"),
        OsStr::new("origin"),
    ];
    let output = run_git(&args, 2048).map_err(|_| AttestationVerifyError::Invalid)?;
    if !output.status.success() {
        return Ok(false);
    }
    let origin = std::str::from_utf8(&output.stdout)
        .map_err(|_| AttestationVerifyError::Invalid)?
        .trim();
    let repository = origin
        .strip_prefix(&github_url(""))
        .or_else(|| origin.strip_prefix("http://github.com/"))
        .or_else(|| origin.strip_prefix("git@github.com:"))
        .or_else(|| origin.strip_prefix("ssh://git@github.com/"))
        .map(|path| path.strip_suffix(".git").unwrap_or(path));
    Ok(repository.is_some_and(|repository| repository.eq_ignore_ascii_case(expected_repository)))
}

fn is_plain_ref_part(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 255
        && !value.starts_with('-')
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'/'))
        && !value.contains("..")
        && !value.contains("//")
}

fn valid_repository(value: &str) -> bool {
    let mut parts = value.split('/');
    parts.next().is_some_and(is_component)
        && parts.next().is_some_and(is_component)
        && parts.next().is_none()
}

fn is_component(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
        && value != "."
        && value != ".."
}

fn valid_workflow_path(value: &str) -> bool {
    value.starts_with(".github/workflows/")
        && value.len() > ".github/workflows/".len()
        && !value.contains("..")
        && !value.ends_with('/')
        && !value.bytes().any(|byte| byte.is_ascii_control())
}

fn valid_ref(value: &str) -> bool {
    let mut parts = value.split('/');
    matches!(parts.next(), Some("refs"))
        && parts
            .next()
            .is_some_and(|part| matches!(part, "heads" | "tags"))
        && parts.all(is_component)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ix_trace_rs::trace;

    fn request_json() -> serde_json::Value {
        serde_json::json!({
            "protocol": REQUEST_PROTOCOL,
            "github_repository": "fictional/project",
            "repository": "/tmp/fictional-project",
            "tag": "v1.2.3",
            "record_path": "records/release.md",
            "allowed_signers_path": ".engineering-assurance/allowed_signers",
            "base_branch": "main",
            "signer_repository": "agent-ix/engineering-assurance",
            "signer_workflow_path": ".github/workflows/release-attestation.yml",
            "signer_ref": "refs/tags/v0.9.0",
            "transparency": "public_log",
            "artifacts": [{"name":"release.tar.gz", "path":"/tmp/release.tar.gz"}],
            "statements": {
                "provenance":{"payload":"/tmp/provenance.json", "bundle":"/tmp/provenance.bundle"},
                "sbom":{"payload":"/tmp/sbom.json", "bundle":"/tmp/sbom.bundle"},
                "test_result":{"payload":"/tmp/test-result.json", "bundle":"/tmp/test-result.bundle"},
                "summary":{"payload":"/tmp/summary.json", "bundle":"/tmp/summary.bundle"}
            }
        })
    }

    #[trace("FR-068-AC-1", "FR-068-AC-3")]
    #[test]
    fn attestation_verify_request_rejects_unknown_members_before_io() {
        let mut request = request_json();
        request["unexpected"] = serde_json::Value::Bool(true);
        let error = execute(request.to_string().as_bytes()).expect_err("closed request rejected");
        assert!(matches!(error, AttestationVerifyError::Invalid));
    }

    #[trace("FR-055-AC-5", "FR-068-AC-1")]
    #[test]
    fn policy_bytes_come_from_the_named_base_ref_not_the_worktree() {
        let root = tempfile::tempdir().expect("temporary repository");
        let repository = root.path();
        run_git(
            &[
                OsStr::new("-C"),
                repository.as_os_str(),
                OsStr::new("init"),
                OsStr::new("--initial-branch=main"),
            ],
            1024,
        )
        .expect("git init launches");
        let policy_path = repository.join(".engineering-assurance/allowed_signers");
        fs::create_dir_all(policy_path.parent().expect("policy parent")).expect("policy directory");
        fs::write(&policy_path, b"protected base policy\n").expect("base policy");
        run_git(
            &[
                OsStr::new("-C"),
                repository.as_os_str(),
                OsStr::new("add"),
                OsStr::new(".engineering-assurance/allowed_signers"),
            ],
            1024,
        )
        .expect("git add launches");
        run_git(
            &[
                OsStr::new("-C"),
                repository.as_os_str(),
                OsStr::new("-c"),
                OsStr::new("user.name=fixture"),
                OsStr::new("-c"),
                OsStr::new("user.email=fixture@example.invalid"),
                OsStr::new("commit"),
                OsStr::new("-m"),
                OsStr::new("base policy"),
            ],
            1024,
        )
        .expect("git commit launches");
        run_git(
            &[
                OsStr::new("-C"),
                repository.as_os_str(),
                OsStr::new("update-ref"),
                OsStr::new("refs/remotes/origin/main"),
                OsStr::new("HEAD"),
            ],
            1024,
        )
        .expect("base ref fixture");
        let commit = local_base_commit(repository, "main").expect("base commit resolves");
        fs::write(&policy_path, b"untrusted worktree replacement\n")
            .expect("candidate replacement");
        assert_eq!(
            git_show_base_file(
                repository,
                &commit,
                ".engineering-assurance/allowed_signers",
                1024,
            )
            .expect("base policy reads"),
            b"protected base policy\n"
        );
    }

    #[trace("FR-067-AC-12", "FR-067-AC-14", "FR-067-AC-3")]
    #[test]
    fn release_verify_is_given_the_committed_source_of_the_base_commit() {
        let request: Request = serde_json::from_value(request_json()).expect("request");
        let commit = "a".repeat(40);
        let request = release_request(&request, &commit);
        assert_eq!(
            request["allowed_signers"],
            format!("{commit}:.engineering-assurance/allowed_signers")
        );
        // It issues nothing, so an attested release stays verifiable after the
        // key of its signer has expired.
        assert!(request.get("require_current_signer").is_none(), "{request}");
        assert!(request.get("approving_meanings").is_none(), "{request}");
    }

    #[trace("FR-055-AC-6", "FR-068-AC-1")]
    #[test]
    fn branch_protection_endpoint_encodes_branch_slashes() {
        assert_eq!(
            github_branch_endpoint("fictional/project", "release/v1"),
            "repos/fictional/project/branches/release%2Fv1"
        );
    }

    #[trace("FR-068-AC-1")]
    #[test]
    fn policy_source_repository_must_match_checkout_origin() {
        let root = tempfile::tempdir().expect("temporary repository");
        let repository = root.path();
        run_git(
            &[OsStr::new("-C"), repository.as_os_str(), OsStr::new("init")],
            1024,
        )
        .expect("git init launches");
        run_git(
            &[
                OsStr::new("-C"),
                repository.as_os_str(),
                OsStr::new("remote"),
                OsStr::new("add"),
                OsStr::new("origin"),
                OsStr::new("https://github.com/fictional/project.git"),
            ],
            1024,
        )
        .expect("origin fixture");
        assert!(
            checkout_matches_repository(repository, "fictional/project")
                .expect("repository identity reads")
        );
        assert!(
            !checkout_matches_repository(repository, "other/project")
                .expect("mismatched identity reads")
        );
    }

    #[test]
    #[trace("FR-120-AC-3")]
    fn a_failed_git_run_of_attestation_verification_shows_its_reason() {
        let directory = tempfile::tempdir().expect("directory");
        crate::process_host::broken_repository(directory.path());
        crate::process_host::take_reports();
        assert!(resolve_tag_commit(directory.path(), "v1").is_err());
        assert!(crate::process_host::take_reports().contains("stand-in-git-dir"));
    }

    #[test]
    #[trace("FR-066-AC-5")]
    fn a_request_cannot_give_the_digest_of_an_artifact() {
        let artifact = serde_json::json!({ "name": "one.tar.gz", "path": "one.tar.gz" });
        assert!(serde_json::from_value::<ArtifactRequest>(artifact.clone()).is_ok());
        for member in ["digest", "sha256"] {
            let mut with_digest = artifact.clone();
            with_digest[member] = serde_json::json!("a".repeat(64));
            assert!(
                serde_json::from_value::<ArtifactRequest>(with_digest).is_err(),
                "{member}"
            );
        }
    }
}
