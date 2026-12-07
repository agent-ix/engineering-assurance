// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Bounded CLI adapter for offline assurance-package verification (EA-230).

use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::{OsStr, OsString},
    fs,
    io::Read,
    path::{Path, PathBuf},
    time::Duration,
};

use crate::{package_tree_host::inspect_package_tree, release_input_host::ArtifactSubject};
use engineering_assurance::{
    assurance_package::{
        MAX_PACKAGE_MANIFEST_BYTES, MAX_PACKAGE_MEMBER_BYTES, MAX_PACKAGE_SIGNATURE_BYTES,
        PackageTreeStage,
    },
    attestation_signing::{
        BundleVerifier, ExpectedSubject, SigstoreBundleVerifier, SigstoreSigner, StatementV1,
        SubjectKind, SubjectV1, TransparencyRequirement, VerificationFailure,
        WorkflowIdentityPolicy, verify_statement,
    },
    record_sink::sink::Signer,
    release_assurance_contracts::{
        AttemptKind, CheckState, EvidenceSetManifest, PackageManifest, PackageMember,
        PackageMemberKind, Sha256Digest, VERIFICATION_RECEIPT_PROTOCOL, VerificationAttempt,
        VerificationCheck, VerificationCheckCode, VerificationOutcome, VerificationReceipt,
        canonical_evidence_set_digest, decode_evidence_set, decode_package_manifest,
        decode_verification_receipt, validate_verification_attempt, validate_verification_receipt,
    },
};
use ix_trace_rs::implements;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use thiserror::Error;

const REQUEST_PROTOCOL: &str = "engineering-assurance.assurance-package-request/v1";
const RESULT_PROTOCOL: &str = "engineering-assurance.assurance-package-result/v1";
const PACKAGE_PREDICATE: &str =
    "https://schemas.agent-ix.ai/attestation/release-assurance-package/v1";
const MAX_REQUEST_BYTES: u64 = 1_048_576;
const MAX_TRUST_ROOT_BYTES: u64 = 8_388_608;
const MAX_EVIDENCE_SET_BYTES: u64 = 8_388_608;
const MAX_REPORT_BYTES: u64 = 33_554_432;
const MAX_RENDERER_BYTES: u64 = 268_435_456;
const PROCESS_TIMEOUT: Duration = Duration::from_secs(120);
const PROCESS_OUTPUT_BYTES: usize = 8_388_608;
const SAFE_RENDERER_ENVIRONMENT: [&str; 10] = [
    "HOME",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "TMPDIR",
    "TMP",
    "TEMP",
    "SYSTEMROOT",
    "USERPROFILE",
    "HOMEDRIVE",
];

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Request {
    protocol: String,
    operation: Operation,
    package_root: PathBuf,
    prepare: Option<PrepareRequest>,
    seal: Option<SealRequest>,
    verify: Option<VerifyRequest>,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Operation {
    Prepare,
    Seal,
    Verify,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct PrepareRequest {
    evidence_set_path: String,
    report_request_path: PathBuf,
    report_request_sha256: String,
    renderer_executable: PathBuf,
    renderer_sha256: String,
    release_checkout: PathBuf,
    trusted_root_path: PathBuf,
    signed_statements: Vec<SignedStatementRequest>,
    required_statement_ids: Vec<String>,
    expected_members: Vec<MemberDeclaration>,
    attempt: VerificationAttempt,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct MemberDeclaration {
    path: String,
    kind: PackageMemberKind,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct SealRequest {
    manifest: PackageManifest,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct VerifyRequest {
    expected_package_id: String,
    expected_manifest_sha256: String,
    expected_evidence_set_sha256: String,
    evidence_set_path: String,
    trusted_root_path: PathBuf,
    signer: SignerPolicy,
    expected_subjects: Vec<ExpectedSoftwareSubject>,
    signed_statements: Vec<SignedStatementRequest>,
    required_statement_ids: Vec<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct SignedStatementRequest {
    id: String,
    payload_path: String,
    bundle_path: String,
    subject_kind: SignedSubjectKind,
    expected_subject: String,
    #[serde(default)]
    expected_source_revision: Option<String>,
    #[serde(default)]
    expected_run_invocation_uri: Option<String>,
    signer: SignerPolicy,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum SignedSubjectKind {
    Commit,
    Tree,
    Sha256,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct SignerPolicy {
    repository: String,
    workflow_path: String,
    references: Vec<String>,
    issuer: String,
    transparency: Transparency,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Transparency {
    PublicLog,
    TimestampOnly,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct ExpectedSoftwareSubject {
    subject_id: String,
    name: String,
    version: String,
    source_revision: Option<String>,
    artifact_name: String,
    digest: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct ResultLine {
    protocol: String,
    receipt: VerificationReceipt,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct SealResultLine {
    protocol: String,
    package_id: String,
    manifest_sha256: String,
    detached_signature_path: String,
}

#[derive(Debug, Error)]
pub(crate) enum AssurancePackageError {
    #[error("assurance-package request is unreadable or malformed")]
    Request,
    #[error("assurance-package package is invalid or unavailable")]
    Package,
    #[error("assurance-package expected identity or digest does not match")]
    ExpectedIdentity,
    #[error("assurance-package trust root or signer policy is invalid")]
    TrustPolicy,
    #[error("assurance-package result could not be encoded")]
    Encoding,
    #[error("selected installed Quoin renderer could not be verified or run")]
    Renderer,
}

impl AssurancePackageError {
    pub(crate) const fn code(&self) -> &'static str {
        match self {
            Self::Request => "assurance_package_request_invalid",
            Self::Package => "assurance_package_invalid",
            Self::ExpectedIdentity => "assurance_package_expected_identity_mismatch",
            Self::TrustPolicy => "assurance_package_trust_policy_invalid",
            Self::Encoding => "assurance_package_result_encoding_failed",
            Self::Renderer => "assurance_package_renderer_failed",
        }
    }
}

/// Verify one sealed package against caller-selected identity and trust roots.
pub(crate) fn execute(
    bytes: &[u8],
    expected_operation: &str,
) -> Result<(Vec<u8>, u8), AssurancePackageError> {
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > MAX_REQUEST_BYTES {
        return Err(AssurancePackageError::Request);
    }
    let request: Request =
        serde_json::from_slice(bytes).map_err(|_| AssurancePackageError::Request)?;
    if request.protocol != REQUEST_PROTOCOL || !request.package_root.is_absolute() {
        return Err(AssurancePackageError::Request);
    }
    let operation = match request.operation {
        Operation::Prepare => "prepare",
        Operation::Seal => "seal",
        Operation::Verify => "verify",
    };
    if operation != expected_operation {
        return Err(AssurancePackageError::Request);
    }
    match request.operation {
        Operation::Prepare => {
            let prepare = request.prepare.ok_or(AssurancePackageError::Request)?;
            if request.seal.is_some() || request.verify.is_some() {
                return Err(AssurancePackageError::Request);
            }
            let result = prepare_package(&request.package_root, &prepare)?;
            let line = serde_json::to_vec(&result).map_err(|_| AssurancePackageError::Encoding)?;
            Ok((line, 0))
        }
        Operation::Seal => {
            let seal = request.seal.ok_or(AssurancePackageError::Request)?;
            if request.prepare.is_some() || request.verify.is_some() {
                return Err(AssurancePackageError::Request);
            }
            let result = seal_package(&request.package_root, &seal)?;
            let line = serde_json::to_vec(&result).map_err(|_| AssurancePackageError::Encoding)?;
            Ok((line, 0))
        }
        Operation::Verify => {
            let verification = request.verify.ok_or(AssurancePackageError::Request)?;
            if request.prepare.is_some() || request.seal.is_some() {
                return Err(AssurancePackageError::Request);
            }
            let (receipt, exit_code) = verify_package(&request.package_root, &verification)?;
            let line = serde_json::to_vec(&ResultLine {
                protocol: RESULT_PROTOCOL.to_owned(),
                receipt,
            })
            .map_err(|_| AssurancePackageError::Encoding)?;
            Ok((line, exit_code))
        }
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct PrepareResultLine {
    protocol: String,
    package_id: String,
    evidence_set_sha256: String,
    manifest: PackageManifest,
}

/// Files and workflow identities bound by the protected release-package job.
pub(crate) struct ReleaseHandoffRequest<'a> {
    /// Producer package tree from the immutable workflow artifact.
    pub(crate) package_root: &'a Path,
    /// Typed EA prepare-result output from the same handoff.
    pub(crate) prepare_result_path: &'a Path,
    /// Protected-base verify request copied by the preflight job.
    pub(crate) policy_path: &'a Path,
    /// Protected trust root copied by the preflight job.
    pub(crate) trusted_root_path: &'a Path,
    /// Inventory of every file in the release artifact.
    pub(crate) release_subjects_path: &'a Path,
    /// Repository derived from the GitHub workflow context.
    pub(crate) release_repository: &'a str,
    /// GitHub server URL derived from the protected workflow runner context.
    pub(crate) github_server_url: &'a str,
    /// Release tag checked against the triggering GitHub ref.
    pub(crate) release_tag: &'a str,
    /// EA tooling tag selected by the protected workflow caller.
    pub(crate) tooling_tag: &'a str,
    /// Release commit resolved by the protected verify job.
    pub(crate) release_commit: &'a str,
    /// GitHub workflow run id.
    pub(crate) run_id: &'a str,
    /// GitHub workflow run attempt.
    pub(crate) run_attempt: &'a str,
    /// Policy digest emitted by the protected-base preflight job.
    pub(crate) expected_policy_sha256: &'a str,
    /// Directory where publication assets are assembled.
    pub(crate) output_dir: &'a Path,
}

#[derive(Serialize)]
#[serde(deny_unknown_fields)]
struct ReleasePackageBinding<'a> {
    protocol: &'static str,
    repository: &'a str,
    tag: &'a str,
    commit: &'a str,
    run_id: &'a str,
    run_attempt: &'a str,
    package_id: String,
    manifest_sha256: String,
    archive_sha256: String,
    policy_sha256: String,
}

/// Seal, verify, and assemble an optional release package in the protected
/// workflow. The policy file is the protected-base request copied by the
/// caller's verification job; package identity is derived from workflow inputs.
#[implements("FR-070-AC-19")]
pub(crate) fn seal_release_handoff(
    input: &ReleaseHandoffRequest<'_>,
) -> Result<String, AssurancePackageError> {
    let ReleaseHandoffRequest {
        package_root,
        prepare_result_path,
        policy_path,
        trusted_root_path,
        release_subjects_path,
        release_repository,
        github_server_url,
        release_tag,
        tooling_tag,
        release_commit,
        run_id,
        run_attempt,
        expected_policy_sha256,
        output_dir,
    } = *input;
    // Validate the protected workflow run binding before package sealing can
    // request a signature. A malformed invocation must never leave behind a
    // signed package that the workflow will later refuse to publish.
    let invocation_uri =
        release_invocation_uri(github_server_url, release_repository, run_id, run_attempt)?;
    let prepared: PrepareResultLine = read_typed_with_limit(
        prepare_result_path,
        MAX_PACKAGE_MANIFEST_BYTES.saturating_add(MAX_REQUEST_BYTES),
    )?;
    validate_prepared_handoff(&prepared)?;
    let policy: Request = read_typed(policy_path)?;
    if digest_file(policy_path, MAX_REQUEST_BYTES)
        .map_err(|_| AssurancePackageError::TrustPolicy)?
        != expected_policy_sha256
    {
        return Err(AssurancePackageError::TrustPolicy);
    }
    if policy.protocol != REQUEST_PROTOCOL || !matches!(policy.operation, Operation::Verify) {
        return Err(AssurancePackageError::TrustPolicy);
    }
    let mut verify = policy.verify.ok_or(AssurancePackageError::TrustPolicy)?;
    if policy.seal.is_some() || policy.prepare.is_some() {
        return Err(AssurancePackageError::TrustPolicy);
    }
    if verify.signer.repository != "agent-ix/engineering-assurance"
        || verify.signer.workflow_path != ".github/workflows/release-attestation.yml"
        || !valid_tooling_tag(tooling_tag)
        || !verify
            .signer
            .references
            .iter()
            .any(|reference| reference == &format!("refs/tags/{tooling_tag}"))
        || verify.expected_subjects.is_empty()
        || verify.signed_statements.is_empty()
    {
        return Err(AssurancePackageError::TrustPolicy);
    }
    let trusted_root_path = canonical_regular_file(trusted_root_path)
        .map_err(|_| AssurancePackageError::TrustPolicy)?;
    let subjects: Vec<ArtifactSubject> = read_typed(release_subjects_path)?;
    validate_release_inventory(&prepared.manifest, &verify.expected_subjects, &subjects)?;

    let seal = Request {
        protocol: REQUEST_PROTOCOL.to_owned(),
        operation: Operation::Seal,
        package_root: package_root.to_path_buf(),
        prepare: None,
        seal: Some(SealRequest {
            manifest: prepared.manifest.clone(),
        }),
        verify: None,
    };
    let seal_bytes = serde_json::to_vec(&seal).map_err(|_| AssurancePackageError::Encoding)?;
    let (seal_output, seal_status) = execute(&seal_bytes, "seal")?;
    if seal_status != 0 {
        return Err(AssurancePackageError::TrustPolicy);
    }
    let sealed: SealResultLine =
        serde_json::from_slice(&seal_output).map_err(|_| AssurancePackageError::Encoding)?;
    if sealed.protocol != RESULT_PROTOCOL
        || sealed.package_id != prepared.package_id
        || sealed.detached_signature_path != prepared.manifest.detached_signature_path
    {
        return Err(AssurancePackageError::ExpectedIdentity);
    }
    verify.expected_package_id = prepared.package_id;
    verify.expected_manifest_sha256 = sealed.manifest_sha256;
    prepared
        .manifest
        .evidence_set_digest
        .as_str()
        .clone_into(&mut verify.expected_evidence_set_sha256);
    verify.trusted_root_path = trusted_root_path;
    for expected in &mut verify.expected_subjects {
        let archive = prepared
            .manifest
            .members
            .iter()
            .find(|member| {
                member.kind == PackageMemberKind::SoftwareArchive
                    && Path::new(&member.path)
                        .file_name()
                        .and_then(|name| name.to_str())
                        == Some(expected.artifact_name.as_str())
            })
            .ok_or(AssurancePackageError::ExpectedIdentity)?;
        let release_subject = subjects
            .iter()
            .find(|subject| {
                Path::new(&subject.name)
                    .file_name()
                    .and_then(|name| name.to_str())
                    == Some(expected.artifact_name.as_str())
            })
            .ok_or(AssurancePackageError::ExpectedIdentity)?;
        expected.source_revision = Some(release_commit.to_owned());
        expected.digest.clone_from(&release_subject.digest.sha256);
        if archive.digest.as_str() != expected.digest {
            return Err(AssurancePackageError::ExpectedIdentity);
        }
    }
    for statement in &mut verify.signed_statements {
        statement.expected_source_revision = Some(release_commit.to_owned());
        statement.expected_run_invocation_uri = Some(invocation_uri.clone());
    }
    let verify_request = Request {
        protocol: REQUEST_PROTOCOL.to_owned(),
        operation: Operation::Verify,
        package_root: package_root.to_path_buf(),
        prepare: None,
        seal: None,
        verify: Some(verify),
    };
    let verify_bytes =
        serde_json::to_vec(&verify_request).map_err(|_| AssurancePackageError::Encoding)?;
    let (verify_output, verify_status) = execute(&verify_bytes, "verify")?;
    if verify_status != 0 {
        return Err(AssurancePackageError::TrustPolicy);
    }
    let result: ResultLine =
        serde_json::from_slice(&verify_output).map_err(|_| AssurancePackageError::Encoding)?;
    if result.protocol != RESULT_PROTOCOL
        || result.receipt.current != VerificationOutcome::Satisfied
    {
        return Err(AssurancePackageError::TrustPolicy);
    }
    assemble_release_package(
        package_root,
        output_dir,
        &result.receipt,
        ReleasePackageBinding {
            protocol: "engineering-assurance.release-package-binding/v1",
            repository: release_repository,
            tag: release_tag,
            commit: release_commit,
            run_id,
            run_attempt,
            package_id: result.receipt.package_id.clone(),
            manifest_sha256: result.receipt.manifest_digest.as_str().to_owned(),
            archive_sha256: String::new(),
            policy_sha256: digest_file(policy_path, MAX_REQUEST_BYTES)
                .map_err(|_| AssurancePackageError::TrustPolicy)?,
        },
    )
}

#[implements("FR-070-AC-19")]
fn release_invocation_uri(
    server_url: &str,
    repository: &str,
    run_id: &str,
    run_attempt: &str,
) -> Result<String, AssurancePackageError> {
    let normalized_server_url = server_url.trim_end_matches('/');
    let https_prefix = ["https", "://"].concat();
    let authority = normalized_server_url
        .strip_prefix(&https_prefix)
        .ok_or(AssurancePackageError::ExpectedIdentity)?;
    if authority.is_empty()
        || authority.contains('/')
        || authority.contains('@')
        || authority.contains('?')
        || authority.contains('#')
        || authority.chars().any(char::is_whitespace)
        || repository.is_empty()
        || repository.contains('@')
        || repository.contains('?')
        || repository.contains('#')
        || repository.chars().any(char::is_whitespace)
        || run_id.is_empty()
        || !run_id.bytes().all(|byte| byte.is_ascii_digit())
        || run_attempt.is_empty()
        || !run_attempt.bytes().all(|byte| byte.is_ascii_digit())
    {
        return Err(AssurancePackageError::ExpectedIdentity);
    }
    Ok(format!(
        "{normalized_server_url}/{repository}/actions/runs/{run_id}/attempts/{run_attempt}"
    ))
}

/// Validate an optional producer handoff against policy and trust data read
/// from the protected-base checkout, then copy those protected inputs forward.
#[implements("FR-070-AC-19")]
pub(crate) fn preflight_release_handoff(
    artifact_name: &str,
    handoff_dir: &Path,
    protected_base: &Path,
    policy_relative_path: &str,
    tooling_tag: &str,
    output_dir: &Path,
) -> Result<Option<String>, AssurancePackageError> {
    if artifact_name.is_empty() && policy_relative_path.is_empty() {
        return Ok(None);
    }
    if artifact_name.is_empty() || policy_relative_path.is_empty() {
        return Err(AssurancePackageError::Request);
    }
    if !safe_relative_path(policy_relative_path) || !valid_tooling_tag(tooling_tag) {
        return Err(AssurancePackageError::TrustPolicy);
    }
    let base = protected_base
        .canonicalize()
        .map_err(|_| AssurancePackageError::TrustPolicy)?;
    let handoff = handoff_dir
        .canonicalize()
        .map_err(|_| AssurancePackageError::Package)?;
    let entries = fs::read_dir(&handoff).map_err(|_| AssurancePackageError::Package)?;
    let names: Result<BTreeSet<_>, _> = entries
        .map(|entry| entry.map(|item| item.file_name()))
        .collect();
    if names.map_err(|_| AssurancePackageError::Package)?
        != BTreeSet::from(["package".into(), "prepare-result.json".into()])
    {
        return Err(AssurancePackageError::Package);
    }
    let package_root = handoff.join("package");
    let metadata =
        fs::symlink_metadata(&package_root).map_err(|_| AssurancePackageError::Package)?;
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return Err(AssurancePackageError::Package);
    }
    let prepared_path = handoff.join("prepare-result.json");
    let prepared: PrepareResultLine = read_typed_with_limit(
        &prepared_path,
        MAX_PACKAGE_MANIFEST_BYTES.saturating_add(MAX_REQUEST_BYTES),
    )?;
    validate_prepared_handoff(&prepared)?;
    let protected_policy_path = protected_file(&base, policy_relative_path)?;
    let policy_bytes = read_bounded(&protected_policy_path, MAX_REQUEST_BYTES)
        .map_err(|_| AssurancePackageError::TrustPolicy)?;
    let policy: Request =
        serde_json::from_slice(&policy_bytes).map_err(|_| AssurancePackageError::TrustPolicy)?;
    let verify = policy
        .verify
        .as_ref()
        .ok_or(AssurancePackageError::TrustPolicy)?;
    let expected_reference = format!("refs/tags/{tooling_tag}");
    if policy.protocol != REQUEST_PROTOCOL
        || !matches!(policy.operation, Operation::Verify)
        || policy.seal.is_some()
        || policy.prepare.is_some()
        || verify.signer.repository != "agent-ix/engineering-assurance"
        || verify.signer.workflow_path != ".github/workflows/release-attestation.yml"
        || !verify
            .signer
            .references
            .iter()
            .any(|reference| reference == &expected_reference)
        || verify.expected_subjects.len()
            != prepared
                .manifest
                .members
                .iter()
                .filter(|member| member.kind == PackageMemberKind::SoftwareArchive)
                .count()
        || verify.expected_subjects.is_empty()
        || verify.signed_statements.is_empty()
    {
        return Err(AssurancePackageError::TrustPolicy);
    }
    let trust_root = protected_file(
        &base,
        verify
            .trusted_root_path
            .to_str()
            .ok_or(AssurancePackageError::TrustPolicy)?,
    )?;
    let trust_bytes = read_bounded(&trust_root, MAX_TRUST_ROOT_BYTES)
        .map_err(|_| AssurancePackageError::TrustPolicy)?;
    fs::create_dir_all(output_dir).map_err(|_| AssurancePackageError::Package)?;
    let policy_output = output_dir.join("assurance-package-verify-policy.json");
    let trust_output = output_dir.join("assurance-package-trusted-root.json");
    write_new_file(&policy_output, &policy_bytes).map_err(|_| AssurancePackageError::Package)?;
    if write_new_file(&trust_output, &trust_bytes).is_err() {
        let _ = fs::remove_file(&policy_output);
        return Err(AssurancePackageError::Package);
    }
    let digest = digest_hex(&policy_bytes);
    if let Some(output) = std::env::var_os("GITHUB_OUTPUT") {
        use std::io::Write as _;
        let result = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(output)
            .and_then(|mut file| writeln!(file, "policy_sha256={digest}"));
        if result.is_err() {
            let _ = fs::remove_file(&policy_output);
            let _ = fs::remove_file(&trust_output);
            return Err(AssurancePackageError::Package);
        }
    }
    Ok(Some(digest))
}

#[implements("FR-070-AC-19")]
fn safe_relative_path(path: &str) -> bool {
    !path.is_empty()
        && Path::new(path)
            .components()
            .all(|component| matches!(component, std::path::Component::Normal(_)))
}

#[implements("FR-070-AC-19")]
fn valid_tooling_tag(tag: &str) -> bool {
    let Some(version) = tag.strip_prefix('v') else {
        return false;
    };
    let components: Vec<_> = version.split('.').collect();
    components.len() == 3
        && components.iter().all(|component| {
            !component.is_empty() && component.bytes().all(|byte| byte.is_ascii_digit())
        })
}

#[implements("FR-070-AC-19")]
fn protected_file(base: &Path, relative: &str) -> Result<PathBuf, AssurancePackageError> {
    if !safe_relative_path(relative) {
        return Err(AssurancePackageError::TrustPolicy);
    }
    let mut current = base.to_path_buf();
    for component in Path::new(relative).components() {
        current.push(component.as_os_str());
        let metadata =
            fs::symlink_metadata(&current).map_err(|_| AssurancePackageError::TrustPolicy)?;
        if metadata.file_type().is_symlink() {
            return Err(AssurancePackageError::TrustPolicy);
        }
    }
    let canonical = current
        .canonicalize()
        .map_err(|_| AssurancePackageError::TrustPolicy)?;
    if !canonical.starts_with(base)
        || !fs::metadata(&canonical)
            .map_err(|_| AssurancePackageError::TrustPolicy)?
            .is_file()
    {
        return Err(AssurancePackageError::TrustPolicy);
    }
    Ok(canonical)
}

#[implements("FR-070-AC-19")]
fn read_typed<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<T, AssurancePackageError> {
    read_typed_with_limit(path, MAX_REQUEST_BYTES)
}

#[implements("FR-070-AC-19")]
fn read_typed_with_limit<T: for<'de> Deserialize<'de>>(
    path: &Path,
    limit: u64,
) -> Result<T, AssurancePackageError> {
    let metadata = fs::symlink_metadata(path).map_err(|_| AssurancePackageError::Request)?;
    if metadata.file_type().is_symlink() || !metadata.is_file() || metadata.len() > limit {
        return Err(AssurancePackageError::Request);
    }
    let bytes = read_bounded(path, limit).map_err(|_| AssurancePackageError::Request)?;
    serde_json::from_slice(&bytes).map_err(|_| AssurancePackageError::Request)
}

#[implements("FR-070-AC-19")]
fn validate_prepared_handoff(prepared: &PrepareResultLine) -> Result<(), AssurancePackageError> {
    if prepared.protocol != RESULT_PROTOCOL
        || prepared.package_id != prepared.manifest.package_id
        || prepared.evidence_set_sha256 != prepared.manifest.evidence_set_digest.as_str()
        || prepared.manifest.attempt.kind != AttemptKind::Initial
        || !prepared
            .manifest
            .members
            .iter()
            .any(|member| member.kind == PackageMemberKind::SoftwareArchive)
    {
        return Err(AssurancePackageError::ExpectedIdentity);
    }
    Ok(())
}

#[implements("FR-070-AC-19")]
fn validate_release_inventory(
    manifest: &PackageManifest,
    expected: &[ExpectedSoftwareSubject],
    release: &[ArtifactSubject],
) -> Result<(), AssurancePackageError> {
    let archives: Vec<_> = manifest
        .members
        .iter()
        .filter(|member| member.kind == PackageMemberKind::SoftwareArchive)
        .collect();
    if archives.is_empty() || archives.len() != expected.len() {
        return Err(AssurancePackageError::ExpectedIdentity);
    }
    let mut names = BTreeSet::new();
    let mut expected_names = BTreeSet::new();
    for subject in expected {
        if !expected_names.insert(subject.artifact_name.as_str()) {
            return Err(AssurancePackageError::ExpectedIdentity);
        }
    }
    for archive in archives {
        let name = Path::new(&archive.path)
            .file_name()
            .and_then(|part| part.to_str())
            .ok_or(AssurancePackageError::Package)?;
        if !names.insert(name) {
            return Err(AssurancePackageError::ExpectedIdentity);
        }
        if !expected_names.contains(name) {
            return Err(AssurancePackageError::ExpectedIdentity);
        }
        let matching_release: Vec<_> = release
            .iter()
            .filter(|subject| {
                Path::new(&subject.name)
                    .file_name()
                    .and_then(|part| part.to_str())
                    == Some(name)
            })
            .collect();
        if matching_release.len() != 1 {
            return Err(AssurancePackageError::ExpectedIdentity);
        }
        let release_subject = matching_release[0];
        if release_subject.digest.sha256 != archive.digest.as_str() {
            return Err(AssurancePackageError::ExpectedIdentity);
        }
    }
    Ok(())
}

#[implements("FR-070-AC-19")]
fn assemble_release_package(
    package_root: &Path,
    output_dir: &Path,
    receipt: &VerificationReceipt,
    mut binding: ReleasePackageBinding<'_>,
) -> Result<String, AssurancePackageError> {
    use flate2::{Compression, write::GzEncoder};
    use tar::{Builder, Header};

    if output_dir.exists() || !output_dir.is_absolute() {
        return Err(AssurancePackageError::Package);
    }
    fs::create_dir_all(output_dir).map_err(|_| AssurancePackageError::Package)?;
    let archive_path = output_dir.join("release-assurance-package.tar.gz");
    let archive_file =
        fs::File::create(&archive_path).map_err(|_| AssurancePackageError::Package)?;
    let encoder = GzEncoder::new(archive_file, Compression::default());
    let mut archive = Builder::new(encoder);
    let mut files = Vec::new();
    collect_regular_files(package_root, package_root, &mut files)?;
    files.sort();
    for path in files {
        let relative = path
            .strip_prefix(package_root)
            .map_err(|_| AssurancePackageError::Package)?;
        let mut header = Header::new_gnu();
        let metadata = fs::metadata(&path).map_err(|_| AssurancePackageError::Package)?;
        header.set_size(metadata.len());
        header.set_mode(0o644);
        header.set_cksum();
        archive
            .append_data(
                &mut header,
                relative,
                fs::File::open(&path).map_err(|_| AssurancePackageError::Package)?,
            )
            .map_err(|_| AssurancePackageError::Package)?;
    }
    archive
        .into_inner()
        .map_err(|_| AssurancePackageError::Package)?
        .finish()
        .map_err(|_| AssurancePackageError::Package)?;
    binding.archive_sha256 =
        digest_file(&archive_path, u64::MAX).map_err(|_| AssurancePackageError::Package)?;
    copy_package_member(
        package_root,
        "manifest.json",
        &output_dir.join("manifest.json"),
    )?;
    copy_package_member(
        package_root,
        "attestations/package-manifest.sigstore.json",
        &output_dir.join("package-manifest.sigstore.json"),
    )?;
    write_new_file(
        &output_dir.join("verification-receipt.json"),
        &serde_json::to_vec_pretty(receipt).map_err(|_| AssurancePackageError::Encoding)?,
    )
    .map_err(|_| AssurancePackageError::Package)?;
    write_new_file(
        &output_dir.join("release-context.json"),
        &serde_json::to_vec_pretty(&binding).map_err(|_| AssurancePackageError::Encoding)?,
    )
    .map_err(|_| AssurancePackageError::Package)?;
    Ok("sealed-assurance-package".to_owned())
}

#[implements("FR-070-AC-19")]
fn collect_regular_files(
    root: &Path,
    current: &Path,
    output: &mut Vec<PathBuf>,
) -> Result<(), AssurancePackageError> {
    for entry in fs::read_dir(current).map_err(|_| AssurancePackageError::Package)? {
        let entry = entry.map_err(|_| AssurancePackageError::Package)?;
        let kind = entry
            .file_type()
            .map_err(|_| AssurancePackageError::Package)?;
        if kind.is_symlink() {
            return Err(AssurancePackageError::Package);
        }
        if kind.is_dir() {
            collect_regular_files(root, &entry.path(), output)?;
        } else if kind.is_file() {
            output.push(entry.path());
        } else {
            return Err(AssurancePackageError::Package);
        }
    }
    let _ = root;
    Ok(())
}

#[implements("FR-070-AC-19")]
fn copy_package_member(
    root: &Path,
    relative: &str,
    destination: &Path,
) -> Result<(), AssurancePackageError> {
    let source = safe_package_path(root, relative)?;
    let bytes = read_bounded(&source, MAX_PACKAGE_MEMBER_BYTES)
        .map_err(|_| AssurancePackageError::Package)?;
    write_new_file(destination, &bytes).map_err(|_| AssurancePackageError::Package)
}

#[implements("FR-099-AC-2", "FR-099-AC-3")]
fn prepare_package(
    root: &Path,
    request: &PrepareRequest,
) -> Result<PrepareResultLine, AssurancePackageError> {
    validate_root(root)?;
    if !request.report_request_path.is_absolute()
        || !request.renderer_executable.is_absolute()
        || !request.release_checkout.is_absolute()
    {
        return Err(AssurancePackageError::Request);
    }
    validate_attempt_for_prepare(&request.attempt)?;
    let evidence_path = safe_package_path(root, &request.evidence_set_path)?;
    let evidence_bytes = read_bounded(&evidence_path, MAX_EVIDENCE_SET_BYTES)
        .map_err(|_| AssurancePackageError::Package)?;
    let evidence_set =
        decode_evidence_set(&evidence_bytes).map_err(|_| AssurancePackageError::Package)?;
    let evidence_digest =
        canonical_evidence_set_digest(&evidence_set).map_err(|_| AssurancePackageError::Package)?;

    let checkout = canonical_directory(&request.release_checkout)?;
    let renderer = canonical_regular_file(&request.renderer_executable)?;
    if renderer.starts_with(&checkout) || renderer.starts_with(root) {
        return Err(AssurancePackageError::Renderer);
    }
    if digest_file(&renderer, MAX_RENDERER_BYTES).map_err(|_| AssurancePackageError::Renderer)?
        != request.renderer_sha256
    {
        return Err(AssurancePackageError::Renderer);
    }
    let renderer_request = canonical_regular_file(&request.report_request_path)?;
    let report_request_bytes = read_bounded(&renderer_request, MAX_REQUEST_BYTES)
        .map_err(|_| AssurancePackageError::Renderer)?;
    if digest_hex(&report_request_bytes) != request.report_request_sha256 {
        return Err(AssurancePackageError::Renderer);
    }
    let required_report_members =
        validate_report_request(&report_request_bytes, &renderer_request, root)?;

    let trusted_root_bytes = read_bounded(&request.trusted_root_path, MAX_TRUST_ROOT_BYTES)
        .map_err(|_| AssurancePackageError::TrustPolicy)?;
    let trusted_root_text =
        std::str::from_utf8(&trusted_root_bytes).map_err(|_| AssurancePackageError::TrustPolicy)?;
    let trusted_root = sigstore_verify::trust_root::TrustedRoot::from_json(trusted_root_text)
        .map_err(|_| AssurancePackageError::TrustPolicy)?;
    let verifier = SigstoreBundleVerifier::new(&trusted_root)
        .map_err(|_| AssurancePackageError::TrustPolicy)?;
    verify_prepare_statement_population(root, request, &verifier)?;
    run_report_renderer(&renderer, &renderer_request, root)?;

    let members = collect_prepared_members(root, request, &evidence_set, &required_report_members)?;
    let manifest = PackageManifest {
        protocol: engineering_assurance::release_assurance_contracts::PACKAGE_MANIFEST_PROTOCOL
            .to_owned(),
        version: 1,
        package_id: request.attempt.package_id.clone(),
        evidence_set_digest: evidence_digest.clone(),
        members,
        detached_signature_path: "attestations/package-manifest.sigstore.json".to_owned(),
        manifest_path: "manifest.json".to_owned(),
        attempt: request.attempt.clone(),
    };
    inspect_package_tree(root, &manifest, PackageTreeStage::Handoff)
        .map_err(|_| AssurancePackageError::Package)?;
    verify_report(root, &manifest, &evidence_set)?;
    Ok(PrepareResultLine {
        protocol: RESULT_PROTOCOL.to_owned(),
        package_id: manifest.package_id.clone(),
        evidence_set_sha256: evidence_digest.as_str().to_owned(),
        manifest,
    })
}

#[implements("FR-099-AC-2")]
fn verify_prepare_statement_population(
    root: &Path,
    request: &PrepareRequest,
    verifier: &dyn BundleVerifier,
) -> Result<(), AssurancePackageError> {
    let signed_paths: BTreeSet<_> = request
        .signed_statements
        .iter()
        .flat_map(|statement| {
            [
                statement.payload_path.as_str(),
                statement.bundle_path.as_str(),
            ]
        })
        .collect();
    let signed_members = request
        .expected_members
        .iter()
        .filter(|member| signed_paths.contains(member.path.as_str()))
        .map(|declaration| {
            let path = safe_package_path(root, &declaration.path)?;
            let metadata =
                fs::symlink_metadata(&path).map_err(|_| AssurancePackageError::Package)?;
            if !metadata.is_file() || metadata.len() > MAX_PACKAGE_MEMBER_BYTES {
                return Err(AssurancePackageError::Package);
            }
            Ok(PackageMember {
                path: declaration.path.clone(),
                kind: declaration.kind,
                byte_length: metadata.len(),
                digest: Sha256Digest::parse(
                    digest_file(&path, MAX_PACKAGE_MEMBER_BYTES)
                        .map_err(|_| AssurancePackageError::Package)?,
                )
                .map_err(|_| AssurancePackageError::Package)?,
            })
        })
        .collect::<Result<Vec<_>, AssurancePackageError>>()?;
    let producer_check = verify_producer_statements(
        root,
        &signed_members,
        &request.signed_statements,
        &request.required_statement_ids,
        verifier,
    )?;
    if producer_check.state != CheckState::Satisfied {
        return Err(AssurancePackageError::TrustPolicy);
    }
    Ok(())
}

#[implements("FR-099-AC-3")]
fn collect_prepared_members(
    root: &Path,
    request: &PrepareRequest,
    evidence_set: &EvidenceSetManifest,
    required_report_members: &[(String, PackageMemberKind)],
) -> Result<Vec<PackageMember>, AssurancePackageError> {
    let mut paths = BTreeSet::new();
    let mut members = Vec::with_capacity(request.expected_members.len());
    for declaration in &request.expected_members {
        if !engineering_assurance::package_membership::is_safe_package_member_path(
            &declaration.path,
        ) || !paths.insert(declaration.path.as_str())
        {
            return Err(AssurancePackageError::Package);
        }
        let path = safe_package_path(root, &declaration.path)?;
        let metadata = fs::symlink_metadata(&path).map_err(|_| AssurancePackageError::Package)?;
        if !metadata.is_file() || metadata.len() > MAX_PACKAGE_MEMBER_BYTES {
            return Err(AssurancePackageError::Package);
        }
        let digest = digest_file(&path, MAX_PACKAGE_MEMBER_BYTES)
            .map_err(|_| AssurancePackageError::Package)?;
        members.push(PackageMember {
            path: declaration.path.clone(),
            kind: declaration.kind,
            byte_length: metadata.len(),
            digest: Sha256Digest::parse(digest).map_err(|_| AssurancePackageError::Package)?,
        });
    }
    for (path, kind) in required_report_members {
        if !request
            .expected_members
            .iter()
            .any(|member| member.path == *path && member.kind == *kind)
        {
            return Err(AssurancePackageError::Package);
        }
    }
    if !members.iter().any(|member| {
        member.path == request.evidence_set_path && member.kind == PackageMemberKind::Evidence
    }) {
        return Err(AssurancePackageError::Package);
    }
    for evidence in &evidence_set.evidence {
        if !paths.contains(evidence.location.as_str()) {
            return Err(AssurancePackageError::Package);
        }
    }
    verify_evidence_bytes(root, &members, evidence_set)?;
    verify_software_archives(root, &members, evidence_set)?;
    members.sort_by(|left, right| left.path.cmp(&right.path));
    Ok(members)
}

fn validate_attempt_for_prepare(
    attempt: &VerificationAttempt,
) -> Result<(), AssurancePackageError> {
    validate_verification_attempt(attempt).map_err(|_| AssurancePackageError::Request)?;
    if attempt.kind != AttemptKind::Initial {
        return Err(AssurancePackageError::Request);
    }
    Ok(())
}

fn validate_root(root: &Path) -> Result<(), AssurancePackageError> {
    if !root.is_absolute() {
        return Err(AssurancePackageError::Package);
    }
    let metadata = fs::symlink_metadata(root).map_err(|_| AssurancePackageError::Package)?;
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return Err(AssurancePackageError::Package);
    }
    if root
        .canonicalize()
        .map_err(|_| AssurancePackageError::Package)?
        != root
    {
        return Err(AssurancePackageError::Package);
    }
    Ok(())
}

fn canonical_directory(path: &Path) -> Result<PathBuf, AssurancePackageError> {
    let canonical = path
        .canonicalize()
        .map_err(|_| AssurancePackageError::Renderer)?;
    let metadata = fs::symlink_metadata(&canonical).map_err(|_| AssurancePackageError::Renderer)?;
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return Err(AssurancePackageError::Renderer);
    }
    Ok(canonical)
}

fn canonical_regular_file(path: &Path) -> Result<PathBuf, AssurancePackageError> {
    let canonical = path
        .canonicalize()
        .map_err(|_| AssurancePackageError::Renderer)?;
    let metadata = fs::symlink_metadata(&canonical).map_err(|_| AssurancePackageError::Renderer)?;
    if !metadata.is_file() || metadata.file_type().is_symlink() {
        return Err(AssurancePackageError::Renderer);
    }
    Ok(canonical)
}

#[implements("FR-099-AC-3")]
fn validate_report_request(
    bytes: &[u8],
    request_path: &Path,
    package_root: &Path,
) -> Result<Vec<(String, PackageMemberKind)>, AssurancePackageError> {
    let value: Value =
        serde_json::from_slice(bytes).map_err(|_| AssurancePackageError::Renderer)?;
    if value.get("protocol").and_then(Value::as_str) != Some("quoin.assurance-report-request/v1")
        || value.get("schemaVersion").and_then(Value::as_u64) != Some(1)
        || value.get("operation").and_then(Value::as_str) != Some("generate")
    {
        return Err(AssurancePackageError::Renderer);
    }
    let base = request_path
        .parent()
        .ok_or(AssurancePackageError::Renderer)?;
    let input = value
        .get("inputRoot")
        .and_then(Value::as_str)
        .ok_or(AssurancePackageError::Renderer)?;
    let output = value
        .get("outputDirectory")
        .and_then(Value::as_str)
        .ok_or(AssurancePackageError::Renderer)?;
    let input = if Path::new(input).is_absolute() {
        PathBuf::from(input)
    } else {
        base.join(input)
    }
    .canonicalize()
    .map_err(|_| AssurancePackageError::Renderer)?;
    let output = {
        let output_path = PathBuf::from(output);
        if output_path.is_absolute() {
            output_path
        } else {
            base.join(output_path)
        }
    };
    let output_parent = output
        .parent()
        .ok_or(AssurancePackageError::Renderer)?
        .canonicalize()
        .map_err(|_| AssurancePackageError::Renderer)?;
    let output = output_parent.join(output.file_name().ok_or(AssurancePackageError::Renderer)?);
    if !input.starts_with(package_root)
        || !output.starts_with(package_root)
        || output.starts_with(&input)
        || fs::symlink_metadata(&output).is_ok()
    {
        return Err(AssurancePackageError::Renderer);
    }
    let output_relative = output
        .strip_prefix(package_root)
        .map_err(|_| AssurancePackageError::Renderer)?;
    let output_name = output_relative
        .to_str()
        .ok_or(AssurancePackageError::Renderer)?
        .replace(std::path::MAIN_SEPARATOR, "/");
    let report_path = |name: &str| {
        if output_name.is_empty() {
            name.to_owned()
        } else {
            format!("{output_name}/{name}")
        }
    };
    Ok(vec![
        (report_path("index.html"), PackageMemberKind::HtmlReport),
        (
            report_path("assurance-report.json"),
            PackageMemberKind::JsonReport,
        ),
        (
            report_path("assurance-report.md"),
            PackageMemberKind::MarkdownReport,
        ),
        (
            report_path("workflow-summary.md"),
            PackageMemberKind::WorkflowSummary,
        ),
        (report_path("manifest.json"), PackageMemberKind::Evidence),
    ])
}

fn verify_software_archives(
    root: &Path,
    members: &[PackageMember],
    evidence_set: &EvidenceSetManifest,
) -> Result<(), AssurancePackageError> {
    for subject in &evidence_set.subjects {
        let matching: Vec<_> = members
            .iter()
            .filter(|member| member.kind == PackageMemberKind::SoftwareArchive)
            .filter(|member| {
                Path::new(&member.path)
                    .file_name()
                    .and_then(|name| name.to_str())
                    == Some(subject.artifact_name.as_str())
            })
            .collect();
        if matching.len() != 1 || matching[0].digest != subject.digest {
            return Err(AssurancePackageError::ExpectedIdentity);
        }
        let path = safe_package_path(root, &matching[0].path)?;
        if digest_file(&path, MAX_PACKAGE_MEMBER_BYTES)
            .map_err(|_| AssurancePackageError::Package)?
            != subject.digest.as_str()
        {
            return Err(AssurancePackageError::ExpectedIdentity);
        }
    }
    Ok(())
}

struct ProducerAttestationCheck {
    state: CheckState,
    code: VerificationCheckCode,
    message: String,
    paths: Vec<String>,
}

#[derive(Default)]
#[allow(clippy::struct_excessive_bools)] // Independent statements can produce multiple failure classes.
struct ProducerVerificationFlags {
    untrusted: bool,
    invalid: bool,
    wrong_subject: bool,
    unavailable: bool,
}

#[implements("FR-096-AC-8", "FR-099-AC-5")]
fn classify_producer_statements(
    flags: &ProducerVerificationFlags,
    population_complete: bool,
    statement_count: usize,
) -> (CheckState, VerificationCheckCode, String) {
    if flags.invalid || flags.wrong_subject {
        (
            CheckState::Invalid,
            if flags.wrong_subject {
                VerificationCheckCode::SubjectMismatch
            } else {
                VerificationCheckCode::PackageIntegrityFailure
            },
            "One or more original producer statements failed signature or subject verification."
                .to_owned(),
        )
    } else if flags.untrusted {
        (
            CheckState::Failed,
            VerificationCheckCode::TrustUntrusted,
            "One or more original statements have a valid signature from a workflow outside the caller-selected trust policy."
                .to_owned(),
        )
    } else if flags.unavailable {
        (
            CheckState::Unavailable,
            VerificationCheckCode::VerificationUnavailable,
            "The selected verifier did not expose authenticated run or source-revision claims required by the request."
                .to_owned(),
        )
    } else if !population_complete {
        (
            CheckState::Incomplete,
            VerificationCheckCode::EvidenceIncomplete,
            "The selected signed statements do not cover the caller-declared required statement population."
                .to_owned(),
        )
    } else {
        (
            CheckState::Satisfied,
            VerificationCheckCode::TrustEstablished,
            format!(
                "All {statement_count} selected original producer statements verify against their independently supplied signer policies.",
            ),
        )
    }
}

#[implements("FR-099-AC-2", "FR-099-AC-5")]
fn verify_producer_statements(
    root: &Path,
    members: &[PackageMember],
    statements: &[SignedStatementRequest],
    required_ids: &[String],
    verifier: &dyn BundleVerifier,
) -> Result<ProducerAttestationCheck, AssurancePackageError> {
    if statements.is_empty()
        || statements.len() > 256
        || required_ids.is_empty()
        || required_ids.len() > 256
    {
        return Ok(ProducerAttestationCheck {
            state: CheckState::Incomplete,
            code: VerificationCheckCode::EvidenceIncomplete,
            message:
                "No original signed producer statements were selected for independent verification."
                    .to_owned(),
            paths: Vec::new(),
        });
    }
    let mut ids = BTreeSet::new();
    let mut paths = BTreeSet::new();
    let mut flags = ProducerVerificationFlags::default();
    let mut checked_paths = Vec::new();
    for statement in statements {
        if statement.id.trim().is_empty()
            || !ids.insert(statement.id.as_str())
            || !paths.insert(statement.payload_path.as_str())
            || !paths.insert(statement.bundle_path.as_str())
            || statement.expected_subject.trim().is_empty()
        {
            return Err(AssurancePackageError::Request);
        }
        let statement_flags = verify_one_producer_statement(root, members, statement, verifier)?;
        flags.untrusted |= statement_flags.untrusted;
        flags.invalid |= statement_flags.invalid;
        flags.wrong_subject |= statement_flags.wrong_subject;
        flags.unavailable |= statement_flags.unavailable;
        checked_paths.push(statement.payload_path.clone());
        checked_paths.push(statement.bundle_path.clone());
    }
    let required_set: BTreeSet<_> = required_ids.iter().map(String::as_str).collect();
    let population_complete = required_set.len() == required_ids.len() && required_set == ids;
    let (state, code, message) =
        classify_producer_statements(&flags, population_complete, statements.len());
    Ok(ProducerAttestationCheck {
        state,
        code,
        message,
        paths: checked_paths,
    })
}

#[implements("FR-099-AC-2", "FR-099-AC-5")]
fn verify_one_producer_statement(
    root: &Path,
    members: &[PackageMember],
    statement: &SignedStatementRequest,
    verifier: &dyn BundleVerifier,
) -> Result<ProducerVerificationFlags, AssurancePackageError> {
    for path in [&statement.payload_path, &statement.bundle_path] {
        if !members.iter().any(|member| {
            member.path == *path
                && matches!(
                    member.kind,
                    PackageMemberKind::Attestation
                        | PackageMemberKind::OriginalBundle
                        | PackageMemberKind::Evidence
                )
        }) {
            return Err(AssurancePackageError::Package);
        }
    }
    let payload_path = safe_package_path(root, &statement.payload_path)?;
    let bundle_path = safe_package_path(root, &statement.bundle_path)?;
    let payload = read_bounded(&payload_path, MAX_REPORT_BYTES)
        .map_err(|_| AssurancePackageError::Package)?;
    let bundle = read_bounded(&bundle_path, MAX_PACKAGE_SIGNATURE_BYTES)
        .map_err(|_| AssurancePackageError::Package)?;
    let bundle = std::str::from_utf8(&bundle).map_err(|_| AssurancePackageError::Package)?;
    let policy = workflow_policy(&statement.signer)?;
    let kind = match statement.subject_kind {
        SignedSubjectKind::Commit => SubjectKind::Commit,
        SignedSubjectKind::Tree => SubjectKind::Tree,
        SignedSubjectKind::Sha256 => SubjectKind::Sha256,
    };
    let verification = verify_statement(
        verifier,
        &payload,
        bundle,
        &policy,
        ExpectedSubject {
            kind,
            value: &statement.expected_subject,
        },
    );
    let mut flags = ProducerVerificationFlags::default();
    match verification {
        Ok(_) => {
            if statement.expected_source_revision.is_some()
                || statement.expected_run_invocation_uri.is_some()
            {
                match verifier.verify_with_run_claims(&payload, bundle, &policy) {
                    Ok(Some(claims)) => {
                        if statement
                            .expected_source_revision
                            .as_deref()
                            .is_some_and(|expected| {
                                claims.source_repository_digest.as_deref() != Some(expected)
                            })
                            || statement
                                .expected_run_invocation_uri
                                .as_deref()
                                .is_some_and(|expected| {
                                    claims.run_invocation_uri.as_deref() != Some(expected)
                                })
                        {
                            flags.wrong_subject = true;
                        }
                    }
                    Ok(None) => flags.unavailable = true,
                    Err(VerificationFailure::UntrustedSigner) => flags.untrusted = true,
                    Err(_) => flags.invalid = true,
                }
            }
        }
        Err(VerificationFailure::UntrustedSigner) => flags.untrusted = true,
        Err(VerificationFailure::WrongSubject) => flags.wrong_subject = true,
        Err(_) => flags.invalid = true,
    }
    Ok(flags)
}

#[implements("FR-099-AC-2")]
fn run_report_renderer(
    executable: &Path,
    request: &Path,
    package_root: &Path,
) -> Result<(), AssurancePackageError> {
    let removed_names = renderer_environment_names_to_remove(std::env::vars_os());
    let removed_environment: Vec<_> = removed_names.iter().map(OsStr::new).collect();
    let arguments = [
        OsStr::new("dossier"),
        OsStr::new("assurance-report"),
        OsStr::new("--request"),
        request.as_os_str(),
    ];
    let output = crate::process_host::run_configured(
        executable.as_os_str(),
        &arguments,
        Some(package_root),
        &[],
        &removed_environment,
        crate::process_host::ProcessLimits {
            timeout: PROCESS_TIMEOUT,
            max_output_bytes: PROCESS_OUTPUT_BYTES,
        },
    )
    .map_err(|_| AssurancePackageError::Renderer)?;
    if output.status.success() && output.stdout.len() <= PROCESS_OUTPUT_BYTES {
        Ok(())
    } else {
        Err(AssurancePackageError::Renderer)
    }
}

#[implements("FR-099-AC-2")]
fn renderer_environment_names_to_remove(
    inherited: impl IntoIterator<Item = (OsString, OsString)>,
) -> Vec<OsString> {
    inherited
        .into_iter()
        .map(|(name, _)| name)
        .filter(|name| {
            !SAFE_RENDERER_ENVIRONMENT
                .iter()
                .any(|safe| name == OsStr::new(safe))
        })
        .collect()
}

#[implements("FR-099-AC-4")]
fn seal_package(
    root: &Path,
    request: &SealRequest,
) -> Result<SealResultLine, AssurancePackageError> {
    let signer = SigstoreSigner::new();
    seal_package_with_signer(root, &request.manifest, &signer)
}

#[implements("FR-099-AC-4")]
fn seal_package_with_signer(
    root: &Path,
    manifest: &PackageManifest,
    signer: &dyn Signer,
) -> Result<SealResultLine, AssurancePackageError> {
    if manifest.manifest_path != "manifest.json"
        || manifest.detached_signature_path != "attestations/package-manifest.sigstore.json"
    {
        return Err(AssurancePackageError::Package);
    }
    let inspection = inspect_package_tree(root, manifest, PackageTreeStage::Handoff)
        .map_err(|_| AssurancePackageError::Package)?;
    let manifest_bytes =
        serde_json_canonicalizer::to_vec(manifest).map_err(|_| AssurancePackageError::Package)?;
    if manifest_bytes.len() as u64 > MAX_PACKAGE_MANIFEST_BYTES {
        return Err(AssurancePackageError::Package);
    }
    let statement = package_statement(manifest, &inspection.manifest_sha256);
    let statement_bytes = statement
        .canonical_bytes()
        .map_err(|_| AssurancePackageError::Package)?;
    let signature = signer
        .sign_statement_without_public_log(&statement_bytes)
        .map_err(|_| AssurancePackageError::TrustPolicy)?;

    let manifest_path = create_output_path(root, &manifest.manifest_path)?;
    let signature_path = create_output_path(root, &manifest.detached_signature_path)?;
    let signature_created = write_new_file(&signature_path, signature.as_bytes());
    if signature_created.is_err() {
        return Err(AssurancePackageError::Package);
    }
    if write_new_file(&manifest_path, &manifest_bytes).is_err() {
        let _ = fs::remove_file(&signature_path);
        return Err(AssurancePackageError::Package);
    }
    if inspect_package_tree(root, manifest, PackageTreeStage::Sealed).is_err() {
        let _ = fs::remove_file(&manifest_path);
        let _ = fs::remove_file(&signature_path);
        return Err(AssurancePackageError::Package);
    }
    Ok(SealResultLine {
        protocol: RESULT_PROTOCOL.to_owned(),
        package_id: manifest.package_id.clone(),
        manifest_sha256: inspection.manifest_sha256,
        detached_signature_path: manifest.detached_signature_path.clone(),
    })
}

#[implements("FR-099-AC-5", "FR-099-AC-6")]
fn verify_package(
    root: &Path,
    request: &VerifyRequest,
) -> Result<(VerificationReceipt, u8), AssurancePackageError> {
    let data = load_verification_data(root, request)?;
    let trust = verify_package_trust(root, request, &data.manifest)?;
    let checks = assemble_verification_checks(&data, &trust, &request.evidence_set_path);
    let required_check_ids = vec![
        "package_inventory".to_owned(),
        "frozen_evidence_set".to_owned(),
        "report_consistency".to_owned(),
        "factual_outcomes".to_owned(),
        "subject_identity".to_owned(),
        "producer_attestations".to_owned(),
        "trust_policy".to_owned(),
        "package_signature".to_owned(),
    ];
    let current = classify_required_checks(&checks, &required_check_ids);
    let manifest_sha256 = serde_json_canonicalizer::to_vec(&data.manifest)
        .map(|bytes| digest_hex(&bytes))
        .map_err(|_| AssurancePackageError::Package)?;
    let receipt = VerificationReceipt {
        protocol: VERIFICATION_RECEIPT_PROTOCOL.to_owned(),
        version: 1,
        package_id: data.manifest.package_id,
        manifest_digest: Sha256Digest::parse(manifest_sha256)
            .map_err(|_| AssurancePackageError::Package)?,
        historical: data.historical,
        current,
        checks,
        required_check_ids,
        verified_at: time::OffsetDateTime::now_utc()
            .format(&time::format_description::well_known::Rfc3339)
            .map_err(|_| AssurancePackageError::Encoding)?,
    };
    validate_verification_receipt(&receipt).map_err(|_| AssurancePackageError::Package)?;
    let exit_code = match receipt.current {
        VerificationOutcome::Satisfied => 0,
        VerificationOutcome::NegativeOrIncomplete => 1,
        VerificationOutcome::InvalidOrUnavailable => 2,
    };
    Ok((receipt, exit_code))
}

struct VerificationData {
    manifest: PackageManifest,
    inspection: engineering_assurance::assurance_package::PackageTreeInspection,
    evidence_digest: Sha256Digest,
    historical: Option<VerificationOutcome>,
    report: ReportCheck,
}

#[implements("FR-099-AC-5")]
fn load_verification_data(
    root: &Path,
    request: &VerifyRequest,
) -> Result<VerificationData, AssurancePackageError> {
    let manifest_path = root.join("manifest.json");
    let manifest_bytes = read_bounded(&manifest_path, MAX_PACKAGE_MANIFEST_BYTES)
        .map_err(|_| AssurancePackageError::Package)?;
    let manifest =
        decode_package_manifest(&manifest_bytes).map_err(|_| AssurancePackageError::Package)?;
    if manifest.manifest_path != "manifest.json" {
        return Err(AssurancePackageError::Package);
    }
    if manifest.package_id != request.expected_package_id
        || digest_hex(&manifest_bytes) != request.expected_manifest_sha256
        || manifest.evidence_set_digest.as_str() != request.expected_evidence_set_sha256
    {
        return Err(AssurancePackageError::ExpectedIdentity);
    }
    let inspection = inspect_package_tree(root, &manifest, PackageTreeStage::Sealed)
        .map_err(|_| AssurancePackageError::Package)?;
    let evidence_path = safe_package_path(root, &request.evidence_set_path)?;
    let evidence_bytes = read_bounded(&evidence_path, MAX_EVIDENCE_SET_BYTES)
        .map_err(|_| AssurancePackageError::Package)?;
    let evidence_set =
        decode_evidence_set(&evidence_bytes).map_err(|_| AssurancePackageError::Package)?;
    if !manifest.members.iter().any(|member| {
        member.path == request.evidence_set_path && member.kind == PackageMemberKind::Evidence
    }) {
        return Err(AssurancePackageError::Package);
    }
    let evidence_digest =
        canonical_evidence_set_digest(&evidence_set).map_err(|_| AssurancePackageError::Package)?;
    if evidence_digest != manifest.evidence_set_digest {
        return Err(AssurancePackageError::ExpectedIdentity);
    }
    compare_expected_subjects(&evidence_set, &request.expected_subjects)?;
    verify_evidence_bytes(root, &manifest.members, &evidence_set)?;
    verify_software_archives(root, &manifest.members, &evidence_set)?;
    let report = verify_report(root, &manifest, &evidence_set)?;
    let historical = load_historical_result(root, &manifest)?;
    Ok(VerificationData {
        manifest,
        inspection,
        evidence_digest,
        historical,
        report,
    })
}

#[implements("FR-099-AC-6")]
fn load_historical_result(
    root: &Path,
    manifest: &PackageManifest,
) -> Result<Option<VerificationOutcome>, AssurancePackageError> {
    if manifest.attempt.kind == AttemptKind::Initial {
        return Ok(None);
    }
    let predecessor = manifest
        .attempt
        .predecessor
        .as_ref()
        .ok_or(AssurancePackageError::Package)?;
    let reference = manifest
        .attempt
        .predecessor_receipt
        .as_ref()
        .ok_or(AssurancePackageError::Package)?;
    if !manifest.members.iter().any(|member| {
        member.path == reference.path
            && member.digest == reference.digest
            && member.kind == PackageMemberKind::Evidence
    }) {
        return Err(AssurancePackageError::Package);
    }
    let path = safe_package_path(root, &reference.path)?;
    let bytes =
        read_bounded(&path, MAX_REPORT_BYTES).map_err(|_| AssurancePackageError::Package)?;
    if digest_hex(&bytes) != reference.digest.as_str() {
        return Err(AssurancePackageError::ExpectedIdentity);
    }
    let receipt =
        decode_verification_receipt(&bytes).map_err(|_| AssurancePackageError::Package)?;
    if receipt.package_id != predecessor.id || receipt.manifest_digest != predecessor.digest {
        return Err(AssurancePackageError::ExpectedIdentity);
    }
    Ok(Some(receipt.current))
}

struct PackageTrustChecks {
    producer: ProducerAttestationCheck,
    trust_policy: String,
    package_signature: VerificationCheck,
}

#[implements("FR-096-AC-8", "FR-099-AC-5")]
fn package_signature_check(
    result: Result<(), VerificationFailure>,
    signature_path: &str,
) -> VerificationCheck {
    let paths = || vec![signature_path.to_owned()];
    match result {
        Ok(()) => check(
            "package_signature",
            VerificationCheckCode::TrustEstablished,
            CheckState::Satisfied,
            "The detached Sigstore statement authenticates the canonical package manifest digest and selected workflow identity."
                .to_owned(),
            paths(),
        ),
        Err(VerificationFailure::UntrustedSigner) => check(
            "package_signature",
            VerificationCheckCode::TrustUntrusted,
            CheckState::Failed,
            "The signature is valid, but its signer does not satisfy the caller-selected trust policy."
                .to_owned(),
            paths(),
        ),
        Err(VerificationFailure::WrongSubject) => check(
            "package_signature",
            VerificationCheckCode::SubjectMismatch,
            CheckState::Invalid,
            "The signed package statement names a different manifest digest.".to_owned(),
            paths(),
        ),
        Err(error) => check(
            "package_signature",
            VerificationCheckCode::PackageIntegrityFailure,
            CheckState::Invalid,
            format!("Detached package attestation verification failed: {}", error.as_str()),
            paths(),
        ),
    }
}

#[implements("FR-099-AC-5")]
fn verify_package_trust(
    root: &Path,
    request: &VerifyRequest,
    manifest: &PackageManifest,
) -> Result<PackageTrustChecks, AssurancePackageError> {
    let trust_root_bytes = read_bounded(&request.trusted_root_path, MAX_TRUST_ROOT_BYTES)
        .map_err(|_| AssurancePackageError::TrustPolicy)?;
    let trust_root_text =
        std::str::from_utf8(&trust_root_bytes).map_err(|_| AssurancePackageError::TrustPolicy)?;
    let trusted_root = sigstore_verify::trust_root::TrustedRoot::from_json(trust_root_text)
        .map_err(|_| AssurancePackageError::TrustPolicy)?;
    let signer_policy = workflow_policy(&request.signer)?;
    let verifier = SigstoreBundleVerifier::new(&trusted_root)
        .map_err(|_| AssurancePackageError::TrustPolicy)?;
    let producer_attestations = verify_producer_statements(
        root,
        &manifest.members,
        &request.signed_statements,
        &request.required_statement_ids,
        &verifier,
    )?;

    let signature_path = safe_package_path(root, &manifest.detached_signature_path)?;
    let signature_bytes = read_bounded(&signature_path, MAX_PACKAGE_SIGNATURE_BYTES)
        .map_err(|_| AssurancePackageError::Package)?;
    let signature =
        std::str::from_utf8(&signature_bytes).map_err(|_| AssurancePackageError::Package)?;
    let canonical_manifest =
        serde_json_canonicalizer::to_vec(&manifest).map_err(|_| AssurancePackageError::Package)?;
    let manifest_sha256 = digest_hex(&canonical_manifest);
    let statement = package_statement(manifest, &manifest_sha256);
    let statement_bytes = statement
        .canonical_bytes()
        .map_err(|_| AssurancePackageError::Package)?;
    let signature_result = verify_statement(
        &verifier,
        &statement_bytes,
        signature,
        &signer_policy,
        ExpectedSubject {
            kind: SubjectKind::Sha256,
            value: &manifest_sha256,
        },
    );
    let package_signature = package_signature_check(
        signature_result.map(|_| ()),
        &manifest.detached_signature_path,
    );
    Ok(PackageTrustChecks {
        producer: producer_attestations,
        trust_policy: format!(
            "Current trust root sha256:{}; expected identity {} {} at {:?}; issuer {}; transparency {:?}.",
            digest_hex(&trust_root_bytes),
            request.signer.repository,
            request.signer.workflow_path,
            request.signer.references,
            request.signer.issuer,
            request.signer.transparency
        ),
        package_signature,
    })
}

#[implements("FR-096-AC-8", "FR-099-AC-6")]
fn assemble_verification_checks(
    data: &VerificationData,
    trust: &PackageTrustChecks,
    evidence_set_path: &str,
) -> Vec<VerificationCheck> {
    let manifest = &data.manifest;
    let report = &data.report;
    let mut checks = vec![
        check(
            "package_inventory",
            VerificationCheckCode::PackageIntegrityVerified,
            CheckState::Satisfied,
            format!(
                "Exact inventory matched: {} declared members and {} bytes inspected.",
                data.inspection.member_count, data.inspection.byte_count
            ),
            vec![manifest.manifest_path.clone()],
        ),
        check(
            "frozen_evidence_set",
            VerificationCheckCode::SubjectVerified,
            CheckState::Satisfied,
            format!(
                "Evidence-set digest {} matches the package and caller expectation.",
                data.evidence_digest.as_str()
            ),
            vec![evidence_set_path.to_owned()],
        ),
        check(
            "report_consistency",
            if report.complete {
                VerificationCheckCode::EvidenceComplete
            } else {
                VerificationCheckCode::EvidenceIncomplete
            },
            if report.complete {
                CheckState::Satisfied
            } else {
                CheckState::Incomplete
            },
            report.message.clone(),
            report.paths.clone(),
        ),
        check(
            "factual_outcomes",
            if report.fact_state == CheckState::Satisfied {
                VerificationCheckCode::FactsPassed
            } else {
                VerificationCheckCode::FactsFailed
            },
            report.fact_state,
            report.fact_message.clone(),
            report.fact_paths.clone(),
        ),
        check(
            "subject_identity",
            VerificationCheckCode::SubjectVerified,
            CheckState::Satisfied,
            "Every frozen subject matches the caller-supplied identity and exact digest."
                .to_owned(),
            Vec::new(),
        ),
        check(
            "producer_attestations",
            trust.producer.code,
            trust.producer.state,
            trust.producer.message.clone(),
            trust.producer.paths.clone(),
        ),
        check(
            "trust_policy",
            VerificationCheckCode::TrustPolicyLoaded,
            CheckState::Satisfied,
            trust.trust_policy.clone(),
            Vec::new(),
        ),
    ];
    checks.push(trust.package_signature.clone());
    checks.push(check(
        "human_decision",
        VerificationCheckCode::DecisionInvalid,
        CheckState::Incomplete,
        "Package signature verification does not establish human review, supplier authorization, or customer acceptance."
            .to_owned(),
        Vec::new(),
    ));
    checks.push(check(
        "live_status",
        VerificationCheckCode::VerificationUnavailable,
        CheckState::Incomplete,
        "Offline verification did not repeat live revocation or current-service checks.".to_owned(),
        Vec::new(),
    ));

    checks
}

#[implements("FR-099-AC-6")]
fn classify_required_checks(
    checks: &[VerificationCheck],
    required: &[String],
) -> VerificationOutcome {
    let has_invalid = checks.iter().any(|check| {
        required.contains(&check.check_id)
            && matches!(check.state, CheckState::Invalid | CheckState::Unavailable)
    });
    if has_invalid {
        return VerificationOutcome::InvalidOrUnavailable;
    }
    let has_negative = checks.iter().any(|check| {
        required.contains(&check.check_id)
            && matches!(check.state, CheckState::Failed | CheckState::Incomplete)
    });
    if has_negative {
        VerificationOutcome::NegativeOrIncomplete
    } else {
        VerificationOutcome::Satisfied
    }
}

struct ReportCheck {
    complete: bool,
    message: String,
    paths: Vec<String>,
    fact_state: CheckState,
    fact_message: String,
    fact_paths: Vec<String>,
}

#[implements("FR-099-AC-3", "FR-099-AC-6")]
fn verify_report(
    root: &Path,
    manifest: &PackageManifest,
    evidence_set: &EvidenceSetManifest,
) -> Result<ReportCheck, AssurancePackageError> {
    let reports: Vec<_> = manifest
        .members
        .iter()
        .filter(|member| member.kind == PackageMemberKind::JsonReport)
        .collect();
    if reports.len() != 1 {
        return Err(AssurancePackageError::Package);
    }
    let report = &reports[0];
    let path = safe_package_path(root, &report.path)?;
    let bytes =
        read_bounded(&path, MAX_REPORT_BYTES).map_err(|_| AssurancePackageError::Package)?;
    let value: Value =
        serde_json::from_slice(&bytes).map_err(|_| AssurancePackageError::Package)?;
    if value.get("protocol").and_then(Value::as_str) != Some("quoin.assurance-report/v1")
        || value.get("schemaVersion").and_then(Value::as_u64) != Some(1)
        || value.get("evidenceSetId").and_then(Value::as_str) != Some(&evidence_set.evidence_set_id)
    {
        return Err(AssurancePackageError::Package);
    }
    let report_subjects = value
        .get("subjects")
        .and_then(Value::as_array)
        .ok_or(AssurancePackageError::Package)?;
    if report_subjects.len() != evidence_set.subjects.len() {
        return Err(AssurancePackageError::Package);
    }
    for subject in &evidence_set.subjects {
        let matches = report_subjects.iter().any(|report_subject| {
            report_subject.get("subjectId").and_then(Value::as_str) == Some(&subject.subject_id)
                && report_subject.get("name").and_then(Value::as_str) == Some(&subject.name)
                && report_subject.get("version").and_then(Value::as_str) == Some(&subject.version)
                && report_subject.get("artifactName").and_then(Value::as_str)
                    == Some(&subject.artifact_name)
                && report_subject.get("sha256").and_then(Value::as_str)
                    == Some(subject.digest.as_str())
                && report_subject.get("sourceRevision").and_then(Value::as_str)
                    == subject.source_revision.as_deref()
        });
        if !matches {
            return Err(AssurancePackageError::ExpectedIdentity);
        }
    }
    verify_report_manifest(
        root,
        manifest,
        &report.path,
        &value,
        &bytes,
        &evidence_set.evidence_set_id,
    )?;
    let complete = value
        .get("populationCompleteness")
        .and_then(|population| population.get("state"))
        .and_then(Value::as_str)
        == Some("complete");
    let fact_state = report_fact_state(&value)?;
    Ok(ReportCheck {
        complete,
        message: if complete {
            "The report protocol, schema, evidence-set identity, and subject identities agree."
                .to_owned()
        } else {
            "The report is internally consistent but records an incomplete evidence population."
                .to_owned()
        },
        paths: vec![report.path.clone()],
        fact_state,
        fact_message: match fact_state {
            CheckState::Failed => {
                "The authenticated report records one or more failed or errored test outcomes."
                    .to_owned()
            }
            CheckState::Incomplete => {
                "The authenticated report records skipped test outcomes.".to_owned()
            }
            _ => "The authenticated report records no failed or skipped test outcomes.".to_owned(),
        },
        fact_paths: vec![report.path.clone()],
    })
}

#[implements("FR-099-AC-6")]
fn report_fact_state(report: &Value) -> Result<CheckState, AssurancePackageError> {
    let activities = report
        .get("testActivities")
        .and_then(Value::as_array)
        .ok_or(AssurancePackageError::Package)?;
    let mut failed = false;
    let mut skipped = false;
    for activity in activities {
        let entries = activity
            .get("record")
            .and_then(|record| record.get("entries"))
            .and_then(Value::as_array)
            .ok_or(AssurancePackageError::Package)?;
        for entry in entries {
            match entry.get("outcome").and_then(Value::as_str) {
                Some("fail" | "error") => failed = true,
                Some("skip") => skipped = true,
                Some("pass") => {}
                _ => return Err(AssurancePackageError::Package),
            }
        }
    }
    Ok(if failed {
        CheckState::Failed
    } else if skipped {
        CheckState::Incomplete
    } else {
        CheckState::Satisfied
    })
}

fn verify_report_manifest(
    root: &Path,
    package: &PackageManifest,
    report_path: &str,
    report: &Value,
    report_bytes: &[u8],
    evidence_set_id: &str,
) -> Result<(), AssurancePackageError> {
    let prefix = report_path
        .strip_suffix("assurance-report.json")
        .ok_or(AssurancePackageError::Package)?;
    let manifest_path = format!("{prefix}manifest.json");
    let report_manifest_member = package
        .members
        .iter()
        .find(|member| member.path == manifest_path && member.kind == PackageMemberKind::Evidence)
        .ok_or(AssurancePackageError::Package)?;
    let path = safe_package_path(root, &report_manifest_member.path)?;
    let bytes = read_bounded(&path, MAX_PACKAGE_MANIFEST_BYTES)
        .map_err(|_| AssurancePackageError::Package)?;
    let report_manifest: Value =
        serde_json::from_slice(&bytes).map_err(|_| AssurancePackageError::Package)?;
    if report_manifest.get("protocol").and_then(Value::as_str)
        != Some("quoin.assurance-report-manifest/v1")
        || report_manifest.get("schemaVersion").and_then(Value::as_u64) != Some(1)
        || report_manifest.get("evidenceSetId").and_then(Value::as_str) != Some(evidence_set_id)
        || report_manifest.get("modelSha256").and_then(Value::as_str)
            != Some(digest_hex(report_bytes).as_str())
    {
        return Err(AssurancePackageError::Package);
    }
    let outputs = report_manifest
        .get("outputs")
        .and_then(Value::as_object)
        .ok_or(AssurancePackageError::Package)?;
    let expected_outputs = [
        ("index.html", PackageMemberKind::HtmlReport),
        ("assurance-report.json", PackageMemberKind::JsonReport),
        ("assurance-report.md", PackageMemberKind::MarkdownReport),
        ("workflow-summary.md", PackageMemberKind::WorkflowSummary),
    ];
    if outputs.len() != expected_outputs.len() {
        return Err(AssurancePackageError::Package);
    }
    for (name, kind) in expected_outputs {
        let digest = outputs
            .get(name)
            .and_then(Value::as_str)
            .ok_or(AssurancePackageError::Package)?;
        let path = format!("{prefix}{name}");
        let member = package
            .members
            .iter()
            .find(|member| member.path == path && member.kind == kind)
            .ok_or(AssurancePackageError::Package)?;
        if member.digest.as_str() != digest {
            return Err(AssurancePackageError::Package);
        }
    }
    let inputs = report_manifest
        .get("inputs")
        .and_then(Value::as_object)
        .ok_or(AssurancePackageError::Package)?;
    let sources = report
        .get("sources")
        .and_then(Value::as_array)
        .ok_or(AssurancePackageError::Package)?;
    if inputs.len() != sources.len() {
        return Err(AssurancePackageError::Package);
    }
    let mut source_ids = BTreeSet::new();
    for source in sources {
        let id = source
            .get("id")
            .and_then(Value::as_str)
            .ok_or(AssurancePackageError::Package)?;
        let digest = source
            .get("sha256")
            .and_then(Value::as_str)
            .ok_or(AssurancePackageError::Package)?;
        if !source_ids.insert(id)
            || inputs.get(id).and_then(Value::as_str) != Some(digest)
            || !package.members.iter().any(|member| {
                member.digest.as_str() == digest
                    && matches!(
                        member.kind,
                        PackageMemberKind::Evidence
                            | PackageMemberKind::Attestation
                            | PackageMemberKind::OriginalBundle
                            | PackageMemberKind::Policy
                            | PackageMemberKind::SoftwareArchive
                    )
            })
        {
            return Err(AssurancePackageError::Package);
        }
    }
    let _ = report_manifest_member;
    Ok(())
}

fn verify_evidence_bytes(
    root: &Path,
    members: &[PackageMember],
    evidence_set: &EvidenceSetManifest,
) -> Result<(), AssurancePackageError> {
    for evidence in &evidence_set.evidence {
        if !engineering_assurance::package_membership::is_safe_package_member_path(
            &evidence.location,
        ) {
            return Err(AssurancePackageError::Package);
        }
        if !members.iter().any(|member| {
            member.path == evidence.location
                && matches!(
                    member.kind,
                    PackageMemberKind::Evidence
                        | PackageMemberKind::Attestation
                        | PackageMemberKind::OriginalBundle
                        | PackageMemberKind::WorkflowSummary
                )
        }) {
            return Err(AssurancePackageError::Package);
        }
        let path = safe_package_path(root, &evidence.location)?;
        if digest_file(&path, MAX_PACKAGE_MEMBER_BYTES)
            .map_err(|_| AssurancePackageError::Package)?
            != evidence.digest.as_str()
        {
            return Err(AssurancePackageError::ExpectedIdentity);
        }
    }
    for reference in evidence_set
        .intended_use
        .iter()
        .chain(evidence_set.policies.iter())
    {
        if !engineering_assurance::package_membership::is_safe_package_member_path(&reference.path)
            || !members.iter().any(|member| {
                member.path == reference.path
                    && matches!(
                        member.kind,
                        PackageMemberKind::Policy | PackageMemberKind::Evidence
                    )
            })
        {
            return Err(AssurancePackageError::Package);
        }
        let path = safe_package_path(root, &reference.path)?;
        if digest_file(&path, MAX_PACKAGE_MEMBER_BYTES)
            .map_err(|_| AssurancePackageError::Package)?
            != reference.digest.as_str()
        {
            return Err(AssurancePackageError::ExpectedIdentity);
        }
    }
    Ok(())
}

#[implements("FR-099-AC-5")]
fn compare_expected_subjects(
    evidence_set: &EvidenceSetManifest,
    expected: &[ExpectedSoftwareSubject],
) -> Result<(), AssurancePackageError> {
    if expected.len() != evidence_set.subjects.len() {
        return Err(AssurancePackageError::ExpectedIdentity);
    }
    let mut expected_ids = BTreeSet::new();
    for expected_subject in expected {
        if expected_subject.subject_id.trim().is_empty()
            || !expected_ids.insert(expected_subject.subject_id.as_str())
        {
            return Err(AssurancePackageError::ExpectedIdentity);
        }
        let Some(subject) = evidence_set
            .subjects
            .iter()
            .find(|subject| subject.subject_id == expected_subject.subject_id)
        else {
            return Err(AssurancePackageError::ExpectedIdentity);
        };
        if subject.name != expected_subject.name
            || subject.version != expected_subject.version
            || subject.source_revision != expected_subject.source_revision
            || subject.artifact_name != expected_subject.artifact_name
            || subject.digest.as_str() != expected_subject.digest
        {
            return Err(AssurancePackageError::ExpectedIdentity);
        }
    }
    Ok(())
}

fn workflow_policy(
    request: &SignerPolicy,
) -> Result<WorkflowIdentityPolicy, AssurancePackageError> {
    let repository_parts: Vec<_> = request.repository.split('/').collect();
    if request.repository.trim().is_empty()
        || repository_parts.len() != 2
        || repository_parts.iter().any(|part| part.is_empty())
        || request.workflow_path.trim().is_empty()
        || !request.workflow_path.starts_with(".github/workflows/")
        || request.workflow_path.contains("..")
        || request.workflow_path.ends_with('/')
        || request.issuer.trim().is_empty()
        || request.references.is_empty()
        || request.references.iter().collect::<BTreeSet<_>>().len() != request.references.len()
        || request.references.iter().any(|reference| {
            !(reference.starts_with("refs/heads/") || reference.starts_with("refs/tags/"))
                || reference.bytes().any(|byte| byte.is_ascii_control())
        })
    {
        return Err(AssurancePackageError::TrustPolicy);
    }
    Ok(WorkflowIdentityPolicy {
        repository: request.repository.clone(),
        workflow_path: request.workflow_path.clone(),
        references: request.references.iter().cloned().collect::<BTreeSet<_>>(),
        reference_prefixes: BTreeSet::new(),
        issuer: request.issuer.clone(),
        transparency: match request.transparency {
            Transparency::PublicLog => TransparencyRequirement::PublicLog,
            Transparency::TimestampOnly => TransparencyRequirement::TimestampOnly,
        },
    })
}

fn package_statement(manifest: &PackageManifest, manifest_sha256: &str) -> StatementV1 {
    StatementV1 {
        type_: engineering_assurance::attestation_signing::STATEMENT_V1_TYPE.to_owned(),
        subject: vec![SubjectV1 {
            name: manifest.manifest_path.clone(),
            digest: BTreeMap::from([("sha256".to_owned(), manifest_sha256.to_owned())]),
        }],
        predicate_type: PACKAGE_PREDICATE.to_owned(),
        predicate: BTreeMap::from([
            (
                "protocol".to_owned(),
                Value::String("engineering-assurance.package-predicate/v1".to_owned()),
            ),
            (
                "packageId".to_owned(),
                Value::String(manifest.package_id.clone()),
            ),
            (
                "manifestSha256".to_owned(),
                Value::String(manifest_sha256.to_owned()),
            ),
            (
                "evidenceSetSha256".to_owned(),
                Value::String(manifest.evidence_set_digest.as_str().to_owned()),
            ),
        ]),
    }
}

fn check(
    check_id: &str,
    code: VerificationCheckCode,
    state: CheckState,
    message: String,
    paths: Vec<String>,
) -> VerificationCheck {
    VerificationCheck {
        check_id: check_id.to_owned(),
        code,
        state,
        message,
        paths,
    }
}

fn safe_package_path(root: &Path, relative: &str) -> Result<PathBuf, AssurancePackageError> {
    if !engineering_assurance::package_membership::is_safe_package_member_path(relative) {
        return Err(AssurancePackageError::Package);
    }
    let mut current = root.to_owned();
    for component in Path::new(relative).components() {
        let std::path::Component::Normal(name) = component else {
            return Err(AssurancePackageError::Package);
        };
        current.push(name);
        let metadata =
            fs::symlink_metadata(&current).map_err(|_| AssurancePackageError::Package)?;
        if metadata.file_type().is_symlink() {
            return Err(AssurancePackageError::Package);
        }
    }
    Ok(current)
}

fn create_output_path(root: &Path, relative: &str) -> Result<PathBuf, AssurancePackageError> {
    if !engineering_assurance::package_membership::is_safe_package_member_path(relative) {
        return Err(AssurancePackageError::Package);
    }
    let target = root.join(relative);
    let parent = target.parent().ok_or(AssurancePackageError::Package)?;
    let relative_parent = parent
        .strip_prefix(root)
        .map_err(|_| AssurancePackageError::Package)?;
    let mut current = root.to_owned();
    for component in relative_parent.components() {
        let std::path::Component::Normal(name) = component else {
            return Err(AssurancePackageError::Package);
        };
        current.push(name);
        match fs::symlink_metadata(&current) {
            Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_dir() => {
                return Err(AssurancePackageError::Package);
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                fs::create_dir(&current).map_err(|_| AssurancePackageError::Package)?;
            }
            Err(_) => return Err(AssurancePackageError::Package),
        }
    }
    if fs::symlink_metadata(&target).is_ok() {
        return Err(AssurancePackageError::Package);
    }
    Ok(target)
}

fn write_new_file(path: &Path, bytes: &[u8]) -> Result<(), std::io::Error> {
    use std::io::Write as _;
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

fn read_bounded(path: &Path, maximum: u64) -> Result<Vec<u8>, std::io::Error> {
    let metadata = fs::symlink_metadata(path)?;
    if metadata.file_type().is_symlink() || !metadata.is_file() || metadata.len() > maximum {
        return Err(std::io::Error::other("bounded regular file required"));
    }
    let file = fs::File::open(path)?;
    let mut bytes = Vec::with_capacity(usize::try_from(metadata.len()).unwrap_or(0));
    file.take(maximum.saturating_add(1))
        .read_to_end(&mut bytes)?;
    if u64::try_from(bytes.len()).ok() != Some(metadata.len()) {
        return Err(std::io::Error::other("file changed while reading"));
    }
    Ok(bytes)
}

fn digest_file(path: &Path, maximum: u64) -> Result<String, std::io::Error> {
    let metadata = fs::symlink_metadata(path)?;
    if metadata.file_type().is_symlink() || !metadata.is_file() || metadata.len() > maximum {
        return Err(std::io::Error::other("bounded regular file required"));
    }
    let file = fs::File::open(path)?;
    let mut bounded = file.take(maximum.saturating_add(1));
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; 64 * 1024];
    let mut total = 0_u64;
    loop {
        let count = bounded.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        total = total
            .checked_add(u64::try_from(count).unwrap_or(u64::MAX))
            .ok_or_else(|| std::io::Error::other("file length overflow"))?;
        if total > metadata.len() {
            return Err(std::io::Error::other("file changed while reading"));
        }
        hasher.update(&buffer[..count]);
    }
    if total != metadata.len() {
        return Err(std::io::Error::other("file changed while reading"));
    }
    let mut output = String::with_capacity(64);
    for byte in hasher.finalize() {
        use std::fmt::Write as _;
        let _ = write!(output, "{byte:02x}");
    }
    Ok(output)
}

fn digest_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut output = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(output, "{byte:02x}");
    }
    output
}

#[cfg(test)]
mod tests {
    use std::{ffi::OsString, fs, sync::Mutex};

    use ix_trace_rs::trace;
    use serde_json::json;

    use engineering_assurance::record_sink::{
        leak::PublicPathProof,
        sink::{Signer, SigningFailed},
    };

    use super::*;

    #[test]
    #[trace("FR-070-AC-19")]
    fn release_invocation_uri_accepts_public_and_enterprise_origins_and_rejects_other_urls() {
        let github = ["https", "://", "github.com"].concat();
        let enterprise = ["https", "://", "git.example.test/"].concat();
        assert_eq!(
            release_invocation_uri(&github, "agent-ix/engineering-assurance", "41", "2")
                .expect("GitHub origin"),
            format!("{github}/agent-ix/engineering-assurance/actions/runs/41/attempts/2")
        );
        assert_eq!(
            release_invocation_uri(&enterprise, "org/assurance", "9", "1")
                .expect("enterprise origin"),
            format!(
                "{}/org/assurance/actions/runs/9/attempts/1",
                enterprise.trim_end_matches('/')
            )
        );

        for invalid in [
            ["http", "://", "github.com"].concat(),
            ["https", "://"].concat(),
            ["https", "://", "user@github.com"].concat(),
            ["https", "://", "github.com/path"].concat(),
            ["https", "://", "github.com?query"].concat(),
            ["https", "://", "github.com#fragment"].concat(),
        ] {
            assert!(
                release_invocation_uri(&invalid, "org/repo", "41", "2").is_err(),
                "accepted malformed origin {invalid:?}"
            );
        }
    }

    #[test]
    #[trace("FR-070-AC-19")]
    fn release_handoff_rejects_invalid_invocation_before_reading_or_sealing_package() {
        let missing = std::env::temp_dir().join("ea-241-missing-release-handoff-input");
        let invalid_server_url = ["http", "://", "github.com"].concat();
        let request = ReleaseHandoffRequest {
            package_root: &missing,
            prepare_result_path: &missing,
            policy_path: &missing,
            trusted_root_path: &missing,
            release_subjects_path: &missing,
            release_repository: "agent-ix/quoin",
            github_server_url: &invalid_server_url,
            release_tag: "v1.0.0",
            tooling_tag: "v0.15.0",
            release_commit: "0123456789abcdef",
            run_id: "41",
            run_attempt: "1",
            expected_policy_sha256: "sha256:00",
            output_dir: &missing,
        };

        assert_eq!(
            seal_release_handoff(&request)
                .expect_err("an invalid runtime URL must fail before any package I/O")
                .code(),
            "assurance_package_expected_identity_mismatch"
        );
    }

    #[test]
    #[trace("FR-070-AC-19")]
    fn release_inventory_binds_every_archive_and_allows_unrelated_release_assets() {
        let digest = "a".repeat(64);
        let manifest = PackageManifest {
            protocol: engineering_assurance::release_assurance_contracts::PACKAGE_MANIFEST_PROTOCOL.to_owned(),
            version: 1,
            package_id: "package-1".to_owned(),
            evidence_set_digest: Sha256Digest::parse("b".repeat(64)).expect("evidence digest"),
            members: vec![PackageMember {
                path: "archives/product.tar.gz".to_owned(),
                kind: PackageMemberKind::SoftwareArchive,
                byte_length: 1,
                digest: Sha256Digest::parse(digest.clone()).expect("archive digest"),
            }],
            detached_signature_path: "attestations/package-manifest.sigstore.json".to_owned(),
            manifest_path: "manifest.json".to_owned(),
            attempt: VerificationAttempt {
                protocol: engineering_assurance::release_assurance_contracts::VERIFICATION_ATTEMPT_PROTOCOL.to_owned(),
                version: 1,
                attempt_id: "attempt-1".to_owned(),
                package_id: "package-1".to_owned(),
                kind: AttemptKind::Initial,
                predecessor: None,
                reason: None,
                actor: "producer".to_owned(),
                occurred_at: "2026-12-06T00:00:00Z".to_owned(),
                predecessor_receipt: None,
            },
        };
        let prepared = PrepareResultLine {
            protocol: RESULT_PROTOCOL.to_owned(),
            package_id: manifest.package_id.clone(),
            evidence_set_sha256: "c".repeat(64),
            manifest: manifest.clone(),
        };
        assert_eq!(
            validate_prepared_handoff(&prepared).unwrap_err().code(),
            "assurance_package_expected_identity_mismatch"
        );
        let expected = vec![ExpectedSoftwareSubject {
            subject_id: "release".to_owned(),
            name: "Product".to_owned(),
            version: "1".to_owned(),
            source_revision: None,
            artifact_name: "product.tar.gz".to_owned(),
            digest: "0".repeat(64),
        }];
        let release = vec![
            ArtifactSubject {
                name: "product.tar.gz".to_owned(),
                digest: crate::release_input_host::ArtifactSubjectDigest { sha256: digest },
            },
            ArtifactSubject {
                name: "checksums.txt".to_owned(),
                digest: crate::release_input_host::ArtifactSubjectDigest {
                    sha256: "c".repeat(64),
                },
            },
        ];
        assert!(validate_release_inventory(&manifest, &expected, &release).is_ok());
        assert!(validate_release_inventory(&manifest, &expected, &release[..1]).is_ok());
        let swapped = vec![ArtifactSubject {
            name: "product.tar.gz".to_owned(),
            digest: crate::release_input_host::ArtifactSubjectDigest {
                sha256: "d".repeat(64),
            },
        }];
        assert!(validate_release_inventory(&manifest, &expected, &swapped).is_err());
    }

    #[test]
    #[trace("FR-070-AC-19")]
    fn release_package_assembly_returns_the_five_publication_assets() {
        let workspace = tempfile::tempdir().expect("temporary release package workspace");
        let package = workspace.path().join("package");
        let output = workspace.path().join("output");
        fs::create_dir_all(package.join("attestations")).expect("package directories");
        fs::write(package.join("manifest.json"), b"manifest").expect("manifest file");
        fs::write(
            package.join("attestations/package-manifest.sigstore.json"),
            b"signature",
        )
        .expect("detached signature");
        fs::write(package.join("report.md"), b"report").expect("package member");
        let manifest_sha256 = digest_hex(b"manifest");
        let receipt = VerificationReceipt {
            protocol: VERIFICATION_RECEIPT_PROTOCOL.to_owned(),
            version: 1,
            package_id: "package-1".to_owned(),
            manifest_digest: Sha256Digest::parse(manifest_sha256.clone()).expect("manifest digest"),
            historical: None,
            current: VerificationOutcome::Satisfied,
            checks: Vec::new(),
            required_check_ids: Vec::new(),
            verified_at: "2026-12-06T00:00:00Z".to_owned(),
        };
        let binding = ReleasePackageBinding {
            protocol: "engineering-assurance.release-package-binding/v1",
            repository: "example/repository",
            tag: "v1.2.3",
            commit: "0123456789abcdef0123456789abcdef01234567",
            run_id: "41",
            run_attempt: "2",
            package_id: "package-1".to_owned(),
            manifest_sha256: manifest_sha256.clone(),
            archive_sha256: String::new(),
            policy_sha256: "b".repeat(64),
        };
        assemble_release_package(&package, &output, &receipt, binding)
            .expect("release package assembly succeeds");
        for name in [
            "release-assurance-package.tar.gz",
            "manifest.json",
            "package-manifest.sigstore.json",
            "verification-receipt.json",
            "release-context.json",
        ] {
            assert!(output.join(name).is_file(), "missing returned asset {name}");
        }
        assert_eq!(fs::read(output.join("manifest.json")).unwrap(), b"manifest");
        assert_eq!(
            fs::read(output.join("package-manifest.sigstore.json")).unwrap(),
            b"signature"
        );
        let context: Value =
            serde_json::from_slice(&fs::read(output.join("release-context.json")).unwrap())
                .unwrap();
        assert_eq!(context["package_id"], "package-1");
        assert_eq!(context["manifest_sha256"], manifest_sha256);
        assert_eq!(
            context["archive_sha256"],
            digest_file(&output.join("release-assurance-package.tar.gz"), u64::MAX).unwrap()
        );
    }

    #[test]
    #[trace("FR-099-AC-2")]
    fn renderer_environment_removes_unlisted_credentials() {
        let inherited = [
            (OsString::from("HOME"), OsString::from("/fixture/home")),
            (OsString::from("LANG"), OsString::from("C")),
            (
                OsString::from("GIT_ASKPASS"),
                OsString::from("fixture-helper"),
            ),
            (
                OsString::from("CARGO_REGISTRIES_CRATES_IO_TOKEN"),
                OsString::from("fictional-secret"),
            ),
            (
                OsString::from("AWS_SESSION_TOKEN"),
                OsString::from("fictional-secret"),
            ),
        ];
        let removed = renderer_environment_names_to_remove(inherited);
        assert!(removed.contains(&OsString::from("GIT_ASKPASS")));
        assert!(removed.contains(&OsString::from("CARGO_REGISTRIES_CRATES_IO_TOKEN")));
        assert!(removed.contains(&OsString::from("AWS_SESSION_TOKEN")));
        assert!(!removed.contains(&OsString::from("HOME")));
        assert!(!removed.contains(&OsString::from("LANG")));
    }

    #[test]
    #[trace("FR-099-AC-6")]
    fn verification_preserves_the_exact_predecessor_result() {
        let directory = tempfile::tempdir().expect("temporary package root");
        fs::create_dir_all(directory.path().join("history")).expect("history directory");
        let predecessor_manifest_digest = "c".repeat(64);
        let predecessor_receipt = VerificationReceipt {
            protocol: VERIFICATION_RECEIPT_PROTOCOL.to_owned(),
            version: 1,
            package_id: "package-prior".to_owned(),
            manifest_digest: Sha256Digest::parse(predecessor_manifest_digest.clone())
                .expect("prior manifest digest"),
            historical: None,
            current: VerificationOutcome::NegativeOrIncomplete,
            checks: vec![check(
                "evidence_complete",
                VerificationCheckCode::EvidenceIncomplete,
                CheckState::Incomplete,
                "Fixture predecessor omitted required evidence.".to_owned(),
                Vec::new(),
            )],
            required_check_ids: vec!["evidence_complete".to_owned()],
            verified_at: "2026-12-06T00:00:00Z".to_owned(),
        };
        let receipt_bytes = serde_json::to_vec(&predecessor_receipt).expect("receipt JSON");
        let receipt_digest = digest_hex(&receipt_bytes);
        fs::write(
            directory.path().join("history/verification-receipt.json"),
            &receipt_bytes,
        )
        .expect("retained predecessor receipt");
        let manifest = PackageManifest {
            protocol: engineering_assurance::release_assurance_contracts::PACKAGE_MANIFEST_PROTOCOL
                .to_owned(),
            version: 1,
            package_id: "package-corrected".to_owned(),
            evidence_set_digest: Sha256Digest::parse("a".repeat(64)).expect("evidence digest"),
            members: vec![PackageMember {
                path: "history/verification-receipt.json".to_owned(),
                kind: PackageMemberKind::Evidence,
                byte_length: receipt_bytes.len() as u64,
                digest: Sha256Digest::parse(receipt_digest.clone()).expect("receipt digest"),
            }],
            detached_signature_path: "attestations/package.sigstore.json".to_owned(),
            manifest_path: "manifest.json".to_owned(),
            attempt: VerificationAttempt {
                protocol:
                    engineering_assurance::release_assurance_contracts::VERIFICATION_ATTEMPT_PROTOCOL
                        .to_owned(),
                version: 1,
                attempt_id: "attempt-corrected".to_owned(),
                package_id: "package-corrected".to_owned(),
                kind: AttemptKind::Correction,
                predecessor: Some(engineering_assurance::release_assurance_contracts::ContentReference {
                    id: "package-prior".to_owned(),
                    path: "history/manifest-prior.json".to_owned(),
                    digest: Sha256Digest::parse(predecessor_manifest_digest)
                        .expect("prior manifest digest"),
                }),
                reason: Some("Retain omitted producer attempt evidence.".to_owned()),
                actor: "fixture-verifier".to_owned(),
                occurred_at: "2026-12-06T00:01:00Z".to_owned(),
                predecessor_receipt: Some(
                    engineering_assurance::release_assurance_contracts::ContentReference {
                        id: "receipt-prior".to_owned(),
                        path: "history/verification-receipt.json".to_owned(),
                        digest: Sha256Digest::parse(receipt_digest).expect("receipt digest"),
                    },
                ),
            },
        };
        assert_eq!(
            load_historical_result(directory.path(), &manifest)
                .expect("valid historical receipt")
                .expect("historical outcome present"),
            VerificationOutcome::NegativeOrIncomplete
        );

        let mut modified_reference = manifest;
        modified_reference
            .attempt
            .predecessor_receipt
            .as_mut()
            .expect("predecessor receipt ref")
            .digest = Sha256Digest::parse("d".repeat(64)).expect("different digest");
        assert!(load_historical_result(directory.path(), &modified_reference).is_err());
    }

    #[test]
    #[trace("FR-099-AC-1")]
    fn operation_requests_are_closed_and_match_the_selected_command() {
        let root = tempfile::tempdir().expect("temporary package root");
        let valid = serde_json::to_vec(&json!({
            "protocol": REQUEST_PROTOCOL,
            "operation": "verify",
            "package_root": root.path(),
            "verify": {
                "expected_package_id": "fixture-package",
                "expected_manifest_sha256": "a".repeat(64),
                "expected_evidence_set_sha256": "b".repeat(64),
                "evidence_set_path": "evidence/set.json",
                "trusted_root_path": "/tmp/trusted-root.json",
                "signer": {
                    "repository": "agent-ix/fixture",
                    "workflow_path": ".github/workflows/release.yml",
                    "references": ["refs/heads/main"],
                    "issuer": "https://token.actions.githubusercontent.com",
                    "transparency": "timestamp_only"
                },
                "expected_subjects": [],
                "signed_statements": [],
                "required_statement_ids": []
            }
        }))
        .expect("request JSON");
        assert_eq!(
            execute(&valid, "seal")
                .expect_err("operation must match command")
                .code(),
            "assurance_package_request_invalid"
        );

        let unknown = serde_json::to_vec(&json!({
            "protocol": REQUEST_PROTOCOL,
            "operation": "verify",
            "package_root": root.path(),
            "unexpected": true
        }))
        .expect("request JSON");
        assert_eq!(
            execute(&unknown, "verify")
                .expect_err("unknown fields rejected")
                .code(),
            "assurance_package_request_invalid"
        );
        assert_eq!(
            execute(&vec![b' '; (MAX_REQUEST_BYTES + 1) as usize], "verify")
                .expect_err("oversized request rejected")
                .code(),
            "assurance_package_request_invalid"
        );
    }

    #[test]
    #[trace("FR-099-AC-5")]
    fn caller_subject_expectations_bind_every_frozen_subject_field() {
        let digest = "a".repeat(64);
        let evidence_set = EvidenceSetManifest {
            protocol: engineering_assurance::release_assurance_contracts::EVIDENCE_SET_PROTOCOL
                .to_owned(),
            version: 1,
            evidence_set_id: "fixture-evidence-set".to_owned(),
            subjects: vec![engineering_assurance::release_assurance_contracts::SoftwareSubject {
                protocol: engineering_assurance::release_assurance_contracts::SOFTWARE_SUBJECT_PROTOCOL
                    .to_owned(),
                schema_version: 1,
                subject_id: "fixture-subject".to_owned(),
                name: "fixture".to_owned(),
                version: "1.2.3".to_owned(),
                source_revision: Some("0123456789abcdef".to_owned()),
                artifact_name: "fixture.tar.gz".to_owned(),
                digest: Sha256Digest::parse(digest.clone()).expect("subject digest"),
            }],
            intended_use: None,
            scope: "fictional test scope".to_owned(),
            required_population: Vec::new(),
            evidence: Vec::new(),
            producers: Vec::new(),
            policies: Vec::new(),
            created_at: "2026-12-06T00:00:00Z".to_owned(),
        };
        let expected = ExpectedSoftwareSubject {
            subject_id: "fixture-subject".to_owned(),
            name: "fixture".to_owned(),
            version: "1.2.3".to_owned(),
            source_revision: Some("0123456789abcdef".to_owned()),
            artifact_name: "fixture.tar.gz".to_owned(),
            digest: digest.clone(),
        };
        assert!(compare_expected_subjects(&evidence_set, &[expected]).is_ok());
        let changed_revision = ExpectedSoftwareSubject {
            source_revision: Some("fedcba9876543210".to_owned()),
            ..ExpectedSoftwareSubject {
                subject_id: "fixture-subject".to_owned(),
                name: "fixture".to_owned(),
                version: "1.2.3".to_owned(),
                source_revision: None,
                artifact_name: "fixture.tar.gz".to_owned(),
                digest,
            }
        };
        assert!(compare_expected_subjects(&evidence_set, &[changed_revision]).is_err());
    }

    #[test]
    #[trace("FR-099-AC-6")]
    fn required_negative_outcomes_survive_valid_signatures_and_optional_checks() {
        let required = vec![
            "producer_attestations".to_owned(),
            "package_signature".to_owned(),
        ];
        let checks = vec![
            check(
                "producer_attestations",
                VerificationCheckCode::FactsFailed,
                CheckState::Failed,
                "The authentic producer statement records a negative result.".to_owned(),
                Vec::new(),
            ),
            check(
                "package_signature",
                VerificationCheckCode::TrustEstablished,
                CheckState::Satisfied,
                "The package signature is valid.".to_owned(),
                Vec::new(),
            ),
            check(
                "human_decision",
                VerificationCheckCode::DecisionInvalid,
                CheckState::Incomplete,
                "No human decision is claimed.".to_owned(),
                Vec::new(),
            ),
        ];
        assert_eq!(
            classify_required_checks(&checks, &required),
            VerificationOutcome::NegativeOrIncomplete
        );

        let mut integrity_failure = checks.clone();
        integrity_failure[0].state = CheckState::Invalid;
        assert_eq!(
            classify_required_checks(&integrity_failure, &required),
            VerificationOutcome::InvalidOrUnavailable
        );
    }

    #[test]
    #[trace("FR-096-AC-8")]
    fn every_emitted_check_code_agrees_with_its_state() {
        let mut emitted = Vec::new();
        for bits in 0_u8..32 {
            let flags = ProducerVerificationFlags {
                untrusted: bits & 1 != 0,
                invalid: bits & 2 != 0,
                wrong_subject: bits & 4 != 0,
                unavailable: bits & 8 != 0,
            };
            let (state, code, message) = classify_producer_statements(&flags, bits & 16 != 0, 1);
            emitted.push(check(
                "producer_attestations",
                code,
                state,
                message,
                Vec::new(),
            ));
        }
        // The early return for a request that selects no statements.
        let none = verify_producer_statements(Path::new("."), &[], &[], &[], &AcceptingVerifier)
            .expect("empty selection result");
        emitted.push(check(
            "producer_attestations",
            none.code,
            none.state,
            none.message,
            none.paths,
        ));
        for result in [
            Ok(()),
            Err(VerificationFailure::InvalidSignature),
            Err(VerificationFailure::UntrustedSigner),
            Err(VerificationFailure::WrongSubject),
            Err(VerificationFailure::InvalidStatement),
        ] {
            emitted.push(package_signature_check(result, "manifest.sigstore.json"));
        }
        for complete in [true, false] {
            for fact_state in [
                CheckState::Satisfied,
                CheckState::Failed,
                CheckState::Incomplete,
            ] {
                emitted.extend(assembled_checks(complete, fact_state));
            }
        }

        for check in &emitted {
            assert_eq!(
                check.code.reports_success(),
                check.state == CheckState::Satisfied,
                "{check:?}"
            );
        }
        for check in assembled_checks(true, CheckState::Satisfied) {
            let expected = match check.check_id.as_str() {
                "package_inventory" => VerificationCheckCode::PackageIntegrityVerified,
                "frozen_evidence_set" | "subject_identity" => {
                    VerificationCheckCode::SubjectVerified
                }
                "report_consistency" => VerificationCheckCode::EvidenceComplete,
                "factual_outcomes" => VerificationCheckCode::FactsPassed,
                "producer_attestations" | "package_signature" => {
                    VerificationCheckCode::TrustEstablished
                }
                "trust_policy" => VerificationCheckCode::TrustPolicyLoaded,
                "human_decision" => VerificationCheckCode::DecisionInvalid,
                "live_status" => VerificationCheckCode::VerificationUnavailable,
                other => panic!("unexpected check {other}"),
            };
            assert_eq!(check.code, expected, "{}", check.check_id);
        }
        // Trust is established by a satisfied signature check and nothing else.
        for check in &emitted {
            if check.code == VerificationCheckCode::TrustEstablished {
                assert!(
                    matches!(
                        check.check_id.as_str(),
                        "producer_attestations" | "package_signature"
                    ),
                    "{check:?}"
                );
            }
        }
    }

    /// The assembled receipt checks for a package whose signatures verify.
    fn assembled_checks(complete: bool, fact_state: CheckState) -> Vec<VerificationCheck> {
        let digest = Sha256Digest::parse("a".repeat(64)).expect("fixture digest");
        let (state, code, message) =
            classify_producer_statements(&ProducerVerificationFlags::default(), true, 1);
        let data = VerificationData {
            manifest: PackageManifest {
                protocol: "engineering-assurance.package-manifest/v1".to_owned(),
                version: 1,
                package_id: "fixture-package".to_owned(),
                evidence_set_digest: digest.clone(),
                members: Vec::new(),
                detached_signature_path: "manifest.sigstore.json".to_owned(),
                manifest_path: "manifest.json".to_owned(),
                attempt: serde_json::from_value(json!({
                    "protocol": "engineering-assurance.verification-attempt/v1",
                    "version": 1,
                    "attemptId": "fixture-attempt",
                    "packageId": "fixture-package",
                    "kind": "initial",
                    "predecessor": null,
                    "reason": null,
                    "actor": "fixture-workflow",
                    "occurredAt": "2026-12-06T00:00:00Z",
                    "predecessorReceipt": null
                }))
                .expect("fixture attempt"),
            },
            inspection: engineering_assurance::assurance_package::PackageTreeInspection {
                member_count: 0,
                byte_count: 0,
                manifest_sha256: "a".repeat(64),
                observed_paths: Vec::new(),
            },
            evidence_digest: digest,
            historical: None,
            report: ReportCheck {
                complete,
                message: "Fixture report consistency.".to_owned(),
                paths: Vec::new(),
                fact_state,
                fact_message: "Fixture facts.".to_owned(),
                fact_paths: Vec::new(),
            },
        };
        let trust = PackageTrustChecks {
            producer: ProducerAttestationCheck {
                state,
                code,
                message,
                paths: Vec::new(),
            },
            trust_policy: "Fixture trust policy.".to_owned(),
            package_signature: package_signature_check(Ok(()), "manifest.sigstore.json"),
        };
        assemble_verification_checks(&data, &trust, "evidence-set.json")
    }

    #[test]
    #[trace("FR-099-AC-6")]
    fn report_fact_checks_preserve_negative_and_incomplete_results() {
        let failed = json!({
            "testActivities": [{"record": {"entries": [{"outcome": "fail"}]}}]
        });
        assert_eq!(
            report_fact_state(&failed).expect("valid negative report"),
            CheckState::Failed
        );
        let skipped = json!({
            "testActivities": [{"record": {"entries": [{"outcome": "skip"}]}}]
        });
        assert_eq!(
            report_fact_state(&skipped).expect("valid incomplete report"),
            CheckState::Incomplete
        );
        let malformed = json!({
            "testActivities": [{"record": {"entries": [{"outcome": "unknown"}]}}]
        });
        assert!(report_fact_state(&malformed).is_err());
    }

    #[test]
    #[trace("FR-099-AC-3")]
    fn report_invocation_is_confined_to_the_package_tree() {
        let work = tempfile::tempdir().expect("temporary work directory");
        let package_directory = work.path().join("package");
        fs::create_dir_all(package_directory.join("frozen")).expect("input root");
        fs::create_dir_all(package_directory.join("reports")).expect("output parent");
        let package = package_directory
            .canonicalize()
            .expect("canonical package root");
        let report_request = work.path().join("report-request.json");
        let request = json!({
            "protocol": "quoin.assurance-report-request/v1",
            "schemaVersion": 1,
            "operation": "generate",
            "inputRoot": package.join("frozen"),
            "outputDirectory": package.join("reports/assurance"),
        });
        let bytes = serde_json::to_vec(&request).expect("request JSON");
        let expected = validate_report_request(&bytes, &report_request, &package)
            .expect("confined request accepted");
        assert_eq!(expected.len(), 5);
        assert!(expected.iter().any(|(path, kind)| {
            path == "reports/assurance/assurance-report.json"
                && *kind == PackageMemberKind::JsonReport
        }));

        let outside = json!({
            "protocol": "quoin.assurance-report-request/v1",
            "schemaVersion": 1,
            "operation": "generate",
            "inputRoot": package.join("frozen"),
            "outputDirectory": work.path().join("outside-report"),
        });
        let outside_bytes = serde_json::to_vec(&outside).expect("outside request JSON");
        assert!(validate_report_request(&outside_bytes, &report_request, &package).is_err());
    }

    struct FixtureSigner {
        payload: Mutex<Vec<u8>>,
    }

    impl Signer for FixtureSigner {
        fn sign_for_public_log(
            &self,
            _proof: &PublicPathProof<'_>,
        ) -> Result<String, SigningFailed> {
            Err(SigningFailed)
        }

        fn sign_without_public_log(&self, _canonical: &[u8]) -> Result<String, SigningFailed> {
            Err(SigningFailed)
        }

        fn sign_statement_without_public_log(
            &self,
            statement: &[u8],
        ) -> Result<String, SigningFailed> {
            *self.payload.lock().map_err(|_| SigningFailed)? = statement.to_vec();
            Ok("{\"fixture\":\"detached\"}".to_owned())
        }

        fn signed_payload(&self, _bundle: &str) -> Result<Vec<u8>, SigningFailed> {
            self.payload
                .lock()
                .map(|payload| payload.clone())
                .map_err(|_| SigningFailed)
        }
    }

    #[test]
    #[trace("FR-099-AC-4")]
    fn seal_signs_canonical_manifest_and_refuses_replacement() {
        let directory = tempfile::tempdir().expect("temporary package root");
        let content = b"exact released bytes";
        fs::write(directory.path().join("release.bin"), content).expect("release member");
        let manifest: PackageManifest = serde_json::from_value(json!({
            "protocol": "engineering-assurance.package-manifest/v1",
            "version": 1,
            "packageId": "fixture-package-2",
            "evidenceSetDigest": "b".repeat(64),
            "members": [{
                "path": "release.bin",
                "kind": "software_archive",
                "byteLength": content.len(),
                "digest": digest_hex(content)
            }],
            "detachedSignaturePath": "attestations/package-manifest.sigstore.json",
            "manifestPath": "manifest.json",
            "attempt": {
                "protocol": "engineering-assurance.verification-attempt/v1",
                "version": 1,
                "attemptId": "fixture-attempt-2",
                "packageId": "fixture-package-2",
                "kind": "initial",
                "predecessor": null,
                "reason": null,
                "actor": "fixture-workflow",
                "occurredAt": "2026-12-06T00:00:00Z",
                "predecessorReceipt": null
            }
        }))
        .expect("fixture manifest");
        let signer = FixtureSigner {
            payload: Mutex::new(Vec::new()),
        };

        let result = seal_package_with_signer(directory.path(), &manifest, &signer)
            .expect("fixture package sealed");
        let canonical =
            serde_json_canonicalizer::to_vec(&manifest).expect("canonical manifest bytes");
        let signed_statement = signer
            .signed_payload("{\"fixture\":\"detached\"}")
            .expect("captured signature input");
        let statement: Value =
            serde_json::from_slice(&signed_statement).expect("signed statement JSON");
        assert_eq!(
            statement["predicate"]["manifestSha256"],
            digest_hex(&canonical)
        );
        assert_eq!(result.manifest_sha256, digest_hex(&canonical));
        assert_eq!(
            fs::read(directory.path().join("manifest.json")).expect("manifest bytes"),
            canonical
        );
        assert_eq!(
            inspect_package_tree(directory.path(), &manifest, PackageTreeStage::Sealed)
                .expect("sealed bytes verified")
                .member_count,
            1
        );
        assert!(matches!(
            seal_package_with_signer(directory.path(), &manifest, &signer),
            Err(AssurancePackageError::Package)
        ));
    }

    struct AcceptingVerifier;

    impl BundleVerifier for AcceptingVerifier {
        fn verify(
            &self,
            _payload: &[u8],
            _bundle_json: &str,
            _policy: &WorkflowIdentityPolicy,
        ) -> Result<(), VerificationFailure> {
            Ok(())
        }
    }

    #[test]
    #[trace("FR-099-AC-2")]
    fn producer_statement_checks_cover_the_declared_population_and_subject() {
        let directory = tempfile::tempdir().expect("temporary package root");
        let expected_subject = "c".repeat(64);
        let payload = serde_json::to_vec(&json!({
            "_type": engineering_assurance::attestation_signing::STATEMENT_V1_TYPE,
            "subject": [{
                "name": "release.tar.gz",
                "digest": {"sha256": expected_subject}
            }],
            "predicateType": "https://example.invalid/test",
            "predicate": {}
        }))
        .expect("statement JSON");
        fs::write(directory.path().join("statement.json"), &payload).expect("statement");
        fs::write(directory.path().join("bundle.json"), b"fixture bundle").expect("bundle");
        let members = vec![
            PackageMember {
                path: "statement.json".to_owned(),
                kind: PackageMemberKind::Attestation,
                byte_length: payload.len() as u64,
                digest: Sha256Digest::parse(digest_hex(&payload)).expect("statement digest"),
            },
            PackageMember {
                path: "bundle.json".to_owned(),
                kind: PackageMemberKind::OriginalBundle,
                byte_length: 14,
                digest: Sha256Digest::parse(digest_hex(b"fixture bundle")).expect("bundle digest"),
            },
        ];
        let request = SignedStatementRequest {
            id: "release-provenance".to_owned(),
            payload_path: "statement.json".to_owned(),
            bundle_path: "bundle.json".to_owned(),
            subject_kind: SignedSubjectKind::Sha256,
            expected_subject: expected_subject.clone(),
            expected_source_revision: None,
            expected_run_invocation_uri: None,
            signer: SignerPolicy {
                repository: "agent-ix/quoin".to_owned(),
                workflow_path: ".github/workflows/release.yml".to_owned(),
                references: vec!["refs/tags/v1.2.3".to_owned()],
                issuer: "https://token.actions.githubusercontent.com".to_owned(),
                transparency: Transparency::PublicLog,
            },
        };
        let checked = verify_producer_statements(
            directory.path(),
            &members,
            std::slice::from_ref(&request),
            &["release-provenance".to_owned()],
            &AcceptingVerifier,
        )
        .expect("statement check");
        assert_eq!(checked.state, CheckState::Satisfied);

        let omitted = verify_producer_statements(
            directory.path(),
            &members,
            std::slice::from_ref(&request),
            &["release-provenance".to_owned(), "test-result".to_owned()],
            &AcceptingVerifier,
        )
        .expect("omission result");
        assert_eq!(omitted.state, CheckState::Incomplete);

        let wrong_subject = SignedStatementRequest {
            expected_subject: "d".repeat(64),
            ..request
        };
        let mismatch = verify_producer_statements(
            directory.path(),
            &members,
            std::slice::from_ref(&wrong_subject),
            &["release-provenance".to_owned()],
            &AcceptingVerifier,
        )
        .expect("subject mismatch result");
        assert_eq!(mismatch.state, CheckState::Invalid);
    }
}
