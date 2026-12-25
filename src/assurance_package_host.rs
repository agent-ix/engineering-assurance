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

use crate::{
    package_tree_host::inspect_package_tree,
    quoin_release::{MissingCommand, QuoinCommand, reports_missing},
    release_input_host::ArtifactSubject,
};
use engineering_assurance::{
    assurance_package::{
        MAX_PACKAGE_MANIFEST_BYTES, MAX_PACKAGE_MEMBER_BYTES, MAX_PACKAGE_SIGNATURE_BYTES,
        MAX_PACKAGE_TOTAL_BYTES, PackageTreeStage,
        release::{
            ARCHIVE_ASSET, CONTEXT_ASSET, CONTEXT_SIGNATURE_ASSET, MANIFEST_ASSET,
            MANIFEST_SIGNATURE_ASSET, RECEIPT_ASSET, RELEASE_CONTEXT_PROTOCOL,
            RELEASE_VERIFY_RESULT_PROTOCOL, ReleaseContext, ReleaseVerifyResult,
            decode_release_context,
        },
        request::{
            ExpectedRelease, ExpectedSoftwareSubject, MAX_REQUEST_BYTES, PreparePayload,
            SignedStatement, SignedSubjectKind, SignerPolicy, StatementSubject, Transparency,
            VerifyPayload, VerifyRequest, VerifyStatement, decode_prepare_request,
            decode_release_verify_request, decode_verify_request,
        },
    },
    attestation_signing::{
        AuthenticatedRunClaims, BundleVerifier, ExpectedSubject, SigstoreBundleVerifier,
        SigstoreSigner, StatementV1, SubjectKind, SubjectV1, TransparencyRequirement,
        VerificationFailure, WorkflowIdentityPolicy, verify_statement,
    },
    record_sink::sink::Signer,
    release_assurance_contracts::{
        AttemptKind, CheckState, EvidenceSetManifest, PackageManifest, PackageMember,
        PackageMemberKind, Sha256Digest, VERIFICATION_RECEIPT_PROTOCOL, VerificationAttempt,
        VerificationCheck, VerificationCheckCode, VerificationOutcome, VerificationReceipt,
        canonical_evidence_set_digest, decode_evidence_set, decode_package_manifest,
        decode_verification_receipt, missing_required_evidence, validate_verification_attempt,
        validate_verification_receipt,
    },
};
use ix_trace_rs::implements;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use thiserror::Error;

const SEAL_REQUEST_PROTOCOL: &str = "engineering-assurance.assurance-package-request/v1";
const RESULT_PROTOCOL: &str = "engineering-assurance.assurance-package-result/v1";
const PACKAGE_PREDICATE: &str =
    "https://schemas.agent-ix.ai/attestation/release-assurance-package/v1";
const CONTEXT_PREDICATE: &str =
    "https://schemas.agent-ix.ai/attestation/release-assurance-context/v1";
const RELEASE_SIGNER_REPOSITORY: &str = "agent-ix/engineering-assurance";
const RELEASE_SIGNER_WORKFLOW: &str = ".github/workflows/release-attestation.yml";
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

/// The seal request. It is written by the sealing caller, not by a release
/// producer, so unlike prepare and verify it is not a library contract.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct SealRequest {
    protocol: String,
    operation: SealOperation,
    package_root: PathBuf,
    // `null` in the other operations' members is accepted and carries nothing.
    #[serde(default, skip_serializing)]
    #[expect(dead_code, reason = "accepted only so an explicit null is not refused")]
    prepare: Option<()>,
    seal: SealPayload,
    #[serde(default, skip_serializing)]
    #[expect(dead_code, reason = "accepted only so an explicit null is not refused")]
    verify: Option<()>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum SealOperation {
    Seal,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct SealPayload {
    manifest: PackageManifest,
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
    /// Names of the required population without an evidence item.
    #[error("the evidence set requires evidence that it does not hold: {0}")]
    RequiredEvidenceMissing(String),
    #[error("assurance-package expected identity or digest does not match")]
    ExpectedIdentity,
    #[error("assurance-package trust root or signer policy is invalid")]
    TrustPolicy,
    #[error("assurance-package statement could not be signed")]
    Signing,
    #[error("assurance-package result could not be encoded")]
    Encoding,
    #[error("selected installed Quoin renderer could not be verified or run")]
    Renderer,
    #[error(transparent)]
    RendererCommandMissing(MissingCommand),
}

impl AssurancePackageError {
    pub(crate) const fn code(&self) -> &'static str {
        match self {
            Self::Request => "assurance_package_request_invalid",
            Self::Package => "assurance_package_invalid",
            Self::RequiredEvidenceMissing(_) => "assurance_package_required_evidence_missing",
            Self::ExpectedIdentity => "assurance_package_expected_identity_mismatch",
            Self::TrustPolicy => "assurance_package_trust_policy_invalid",
            Self::Signing => "assurance_package_signing_unavailable",
            Self::Encoding => "assurance_package_result_encoding_failed",
            Self::Renderer => "assurance_package_renderer_failed",
            Self::RendererCommandMissing(_) => "assurance_package_renderer_command_missing",
        }
    }
}

/// Run the selected operation on its request bytes.
#[implements("FR-099-AC-1", "FR-099-AC-9", "FR-099-AC-10")]
pub(crate) fn execute(
    bytes: &[u8],
    expected_operation: &str,
) -> Result<(Vec<u8>, u8), AssurancePackageError> {
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > MAX_REQUEST_BYTES {
        return Err(AssurancePackageError::Request);
    }
    match expected_operation {
        "prepare" => {
            let request =
                decode_prepare_request(bytes).map_err(|_| AssurancePackageError::Request)?;
            require_absolute_root(&request.package_root)?;
            let result = prepare_package(&request.package_root, &request.prepare)?;
            let line = serde_json::to_vec(&result).map_err(|_| AssurancePackageError::Encoding)?;
            Ok((line, 0))
        }
        "seal" => {
            let request: SealRequest =
                serde_json::from_slice(bytes).map_err(|_| AssurancePackageError::Request)?;
            if request.protocol != SEAL_REQUEST_PROTOCOL {
                return Err(AssurancePackageError::Request);
            }
            require_absolute_root(&request.package_root)?;
            let result = seal_package(&request.package_root, &request.seal)?;
            let line = serde_json::to_vec(&result).map_err(|_| AssurancePackageError::Encoding)?;
            Ok((line, 0))
        }
        "verify" => {
            let request =
                decode_verify_request(bytes).map_err(|_| AssurancePackageError::Request)?;
            require_absolute_root(&request.package_root)?;
            let (receipt, exit_code) = verify_package(&request.package_root, &request.verify)?;
            let line = serde_json::to_vec(&ResultLine {
                protocol: RESULT_PROTOCOL.to_owned(),
                receipt,
            })
            .map_err(|_| AssurancePackageError::Encoding)?;
            Ok((line, exit_code))
        }
        "verify-release" => {
            let request =
                decode_release_verify_request(bytes).map_err(|_| AssurancePackageError::Request)?;
            require_absolute_root(&request.release_dir)?;
            let verifier = bundle_verifier(&request.trusted_root_path)?;
            let result = verify_release_assets(
                &request.release_dir,
                &request.signer,
                &request.expected,
                &verifier,
            )?;
            let line = serde_json::to_vec(&result).map_err(|_| AssurancePackageError::Encoding)?;
            Ok((line, 0))
        }
        _ => Err(AssurancePackageError::Request),
    }
}

fn require_absolute_root(root: &Path) -> Result<(), AssurancePackageError> {
    if root.is_absolute() {
        Ok(())
    } else {
        Err(AssurancePackageError::Request)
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

/// Seal, verify, and assemble an optional release package in the protected
/// workflow. The policy file is the protected-base request copied by the
/// caller's verification job; package identity is derived from workflow inputs.
#[implements("FR-070-AC-19", "FR-099-AC-13", "FR-099-AC-16", "FR-099-AC-21")]
#[allow(clippy::too_many_lines)]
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
    let policy_bytes = read_bounded(policy_path, MAX_REQUEST_BYTES)
        .map_err(|_| AssurancePackageError::TrustPolicy)?;
    if digest_hex(&policy_bytes) != expected_policy_sha256 {
        return Err(AssurancePackageError::TrustPolicy);
    }
    let mut verify = decode_verify_request(&policy_bytes)
        .map_err(|_| AssurancePackageError::TrustPolicy)?
        .verify;
    if verify.signer.repository != RELEASE_SIGNER_REPOSITORY
        || verify.signer.workflow_path != RELEASE_SIGNER_WORKFLOW
        || !valid_tooling_tag(tooling_tag)
        || !verify
            .signer
            .references
            .iter()
            .any(|reference| reference == &format!("refs/tags/{tooling_tag}"))
        || verify.expected_subjects.is_empty()
        || verify.signed_statements.is_empty()
        || resolve_statement_subjects(&verify.signed_statements, &verify.expected_subjects)
            .is_none()
    {
        return Err(AssurancePackageError::TrustPolicy);
    }
    let trusted_root_path = canonical_regular_file(trusted_root_path)
        .map_err(|_| AssurancePackageError::TrustPolicy)?;
    let subjects: Vec<ArtifactSubject> = read_typed(release_subjects_path)?;
    validate_release_inventory(&prepared.manifest, &verify.expected_subjects, &subjects)?;

    let seal = SealRequest {
        protocol: SEAL_REQUEST_PROTOCOL.to_owned(),
        operation: SealOperation::Seal,
        package_root: package_root.to_path_buf(),
        prepare: None,
        seal: SealPayload {
            manifest: prepared.manifest.clone(),
        },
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
    fill_release_values(
        &mut verify,
        &prepared.manifest,
        &subjects,
        release_commit,
        &invocation_uri,
    )?;
    // The release check accepts only a certificate at the tag of the tooling
    // that is writing the context.
    let context_signer = SignerPolicy {
        references: vec![format!("refs/tags/{tooling_tag}")],
        ..verify.signer.clone()
    };
    let context_verifier = bundle_verifier(&verify.trusted_root_path)?;
    let verify_request = VerifyRequest::new(package_root.to_path_buf(), verify);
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
        ReleaseContext {
            protocol: RELEASE_CONTEXT_PROTOCOL.to_owned(),
            repository: release_repository.to_owned(),
            tag: release_tag.to_owned(),
            commit: release_commit.to_owned(),
            run_id: run_id.to_owned(),
            run_attempt: run_attempt.to_owned(),
            tooling_tag: tooling_tag.to_owned(),
            package_id: result.receipt.package_id.clone(),
            manifest_sha256: result.receipt.manifest_digest.as_str().to_owned(),
            // Filled from the assets as they are written.
            manifest_signature_sha256: String::new(),
            receipt_sha256: String::new(),
            archive_sha256: String::new(),
            policy_sha256: expected_policy_sha256.to_owned(),
        },
        &ContextSealing {
            signer: &SigstoreSigner::new(),
            verifier: &context_verifier,
            signer_policy: &context_signer,
            server_url: github_server_url,
        },
    )
}

/// Replace the policy's per-release values. Each software subject's digest comes
/// from the subjects the verify job computed from the release artifact bytes,
/// so a statement bound to that subject cannot take its digest from the
/// producer handoff.
#[implements("FR-070-AC-19", "FR-099-AC-20")]
fn fill_release_values(
    verify: &mut VerifyPayload,
    manifest: &PackageManifest,
    subjects: &[ArtifactSubject],
    release_commit: &str,
    invocation_uri: &str,
) -> Result<(), AssurancePackageError> {
    for expected in &mut verify.expected_subjects {
        let archive = manifest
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
        statement.expected_run_invocation_uri = Some(invocation_uri.to_owned());
    }
    Ok(())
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
#[implements("FR-070-AC-19", "FR-099-AC-21")]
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
    let verify = decode_verify_request(&policy_bytes)
        .map_err(|_| AssurancePackageError::TrustPolicy)?
        .verify;
    let expected_reference = format!("refs/tags/{tooling_tag}");
    if verify.signer.repository != RELEASE_SIGNER_REPOSITORY
        || verify.signer.workflow_path != RELEASE_SIGNER_WORKFLOW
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
        || resolve_statement_subjects(&verify.signed_statements, &verify.expected_subjects)
            .is_none()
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

/// What signs the release context and then checks the assembled assets.
struct ContextSealing<'a> {
    signer: &'a dyn Signer,
    verifier: &'a dyn BundleVerifier,
    /// Protected signer policy narrowed to the tooling tag's reference.
    signer_policy: &'a SignerPolicy,
    server_url: &'a str,
}

#[implements("FR-070-AC-19", "FR-099-AC-16")]
fn assemble_release_package(
    package_root: &Path,
    output_dir: &Path,
    receipt: &VerificationReceipt,
    context: ReleaseContext,
    sealing: &ContextSealing<'_>,
) -> Result<String, AssurancePackageError> {
    if output_dir.exists() || !output_dir.is_absolute() {
        return Err(AssurancePackageError::Package);
    }
    fs::create_dir_all(output_dir).map_err(|_| AssurancePackageError::Package)?;
    let written = write_release_assets(package_root, output_dir, receipt, context, sealing);
    if written.is_err() {
        // A partial or unchecked asset set must not be left to be uploaded.
        fs::remove_dir_all(output_dir).map_err(|_| AssurancePackageError::Package)?;
    }
    written.map(|()| "sealed-assurance-package".to_owned())
}

#[implements("FR-099-AC-13", "FR-099-AC-16")]
fn write_release_assets(
    package_root: &Path,
    output_dir: &Path,
    receipt: &VerificationReceipt,
    mut context: ReleaseContext,
    sealing: &ContextSealing<'_>,
) -> Result<(), AssurancePackageError> {
    // The package tree is read again here, after `verify`. Everything taken
    // from it must be what the verified receipt covers.
    let manifest_bytes = read_bounded(
        &safe_package_path(package_root, "manifest.json")?,
        MAX_PACKAGE_MANIFEST_BYTES,
    )
    .map_err(|_| AssurancePackageError::Package)?;
    if digest_hex(&manifest_bytes) != receipt.manifest_digest.as_str() {
        return Err(AssurancePackageError::ExpectedIdentity);
    }
    let manifest =
        decode_package_manifest(&manifest_bytes).map_err(|_| AssurancePackageError::Package)?;
    let signature_bytes = read_bounded(
        &safe_package_path(package_root, &manifest.detached_signature_path)?,
        MAX_PACKAGE_SIGNATURE_BYTES,
    )
    .map_err(|_| AssurancePackageError::Package)?;
    let archive_path = output_dir.join(ARCHIVE_ASSET);
    write_package_archive(
        package_root,
        &archive_path,
        &manifest,
        &[
            (manifest.manifest_path.as_str(), &manifest_bytes),
            (manifest.detached_signature_path.as_str(), &signature_bytes),
        ],
    )?;
    context.archive_sha256 =
        digest_file(&archive_path, u64::MAX).map_err(|_| AssurancePackageError::Package)?;
    write_new_file(&output_dir.join(MANIFEST_ASSET), &manifest_bytes)
        .map_err(|_| AssurancePackageError::Package)?;
    write_new_file(&output_dir.join(MANIFEST_SIGNATURE_ASSET), &signature_bytes)
        .map_err(|_| AssurancePackageError::Package)?;
    context.manifest_signature_sha256 = digest_hex(&signature_bytes);
    let receipt_bytes =
        serde_json::to_vec_pretty(receipt).map_err(|_| AssurancePackageError::Encoding)?;
    context.receipt_sha256 = digest_hex(&receipt_bytes);
    write_new_file(&output_dir.join(RECEIPT_ASSET), &receipt_bytes)
        .map_err(|_| AssurancePackageError::Package)?;
    let context_bytes =
        serde_json::to_vec_pretty(&context).map_err(|_| AssurancePackageError::Encoding)?;
    write_new_file(&output_dir.join(CONTEXT_ASSET), &context_bytes)
        .map_err(|_| AssurancePackageError::Package)?;
    let signature = sealing
        .signer
        .sign_statement_without_public_log(&context_statement_bytes(&digest_hex(&context_bytes))?)
        .map_err(|_| AssurancePackageError::Signing)?;
    write_new_file(
        &output_dir.join(CONTEXT_SIGNATURE_ASSET),
        signature.as_bytes(),
    )
    .map_err(|_| AssurancePackageError::Package)?;
    let expected = ExpectedRelease {
        repository: context.repository,
        tag: context.tag,
        commit: context.commit,
        server_url: sealing.server_url.to_owned(),
        run_id: Some(context.run_id),
        run_attempt: Some(context.run_attempt),
        repository_id: None,
        policy_sha256: Some(context.policy_sha256),
    };
    verify_release_assets(
        output_dir,
        sealing.signer_policy,
        &expected,
        sealing.verifier,
    )?;
    Ok(())
}

#[implements("FR-099-AC-13", "FR-099-AC-14")]
fn context_statement_bytes(context_sha256: &str) -> Result<Vec<u8>, AssurancePackageError> {
    StatementV1 {
        type_: engineering_assurance::attestation_signing::STATEMENT_V1_TYPE.to_owned(),
        subject: vec![SubjectV1 {
            name: CONTEXT_ASSET.to_owned(),
            digest: BTreeMap::from([("sha256".to_owned(), context_sha256.to_owned())]),
        }],
        predicate_type: CONTEXT_PREDICATE.to_owned(),
        predicate: BTreeMap::from([(
            "protocol".to_owned(),
            Value::String("engineering-assurance.release-context-predicate/v1".to_owned()),
        )]),
    }
    .canonical_bytes()
    .map_err(|_| AssurancePackageError::Package)
}

#[implements("FR-099-AC-14")]
fn bundle_verifier(
    trusted_root_path: &Path,
) -> Result<SigstoreBundleVerifier, AssurancePackageError> {
    let bytes = read_bounded(trusted_root_path, MAX_TRUST_ROOT_BYTES)
        .map_err(|_| AssurancePackageError::TrustPolicy)?;
    let text = std::str::from_utf8(&bytes).map_err(|_| AssurancePackageError::TrustPolicy)?;
    let trusted_root = sigstore_verify::trust_root::TrustedRoot::from_json(text)
        .map_err(|_| AssurancePackageError::TrustPolicy)?;
    SigstoreBundleVerifier::new(&trusted_root).map_err(|_| AssurancePackageError::TrustPolicy)
}

/// Check the published assets of one release against what the consumer
/// expects. Only the six named assets are read.
#[implements("FR-099-AC-14", "FR-099-AC-15")]
fn verify_release_assets(
    release_dir: &Path,
    signer: &SignerPolicy,
    expected: &ExpectedRelease,
    verifier: &dyn BundleVerifier,
) -> Result<ReleaseVerifyResult, AssurancePackageError> {
    let asset = |name: &str, limit: u64| {
        read_bounded(&release_dir.join(name), limit).map_err(|_| AssurancePackageError::Package)
    };
    let signature = |name: &str| {
        String::from_utf8(asset(name, MAX_PACKAGE_SIGNATURE_BYTES)?)
            .map_err(|_| AssurancePackageError::Package)
    };
    let context_bytes = asset(CONTEXT_ASSET, MAX_REQUEST_BYTES)?;
    let context =
        decode_release_context(&context_bytes).map_err(|_| AssurancePackageError::Package)?;
    require_expected_release(&context, expected)?;

    let reference = format!("refs/tags/{}", context.tooling_tag);
    if signer.repository != RELEASE_SIGNER_REPOSITORY
        || signer.workflow_path != RELEASE_SIGNER_WORKFLOW
        || !valid_tooling_tag(&context.tooling_tag)
        || !signer.references.contains(&reference)
    {
        return Err(AssurancePackageError::TrustPolicy);
    }
    let policy = workflow_policy(&SignerPolicy {
        references: vec![reference],
        ..signer.clone()
    })?;
    let invocation_uri = release_invocation_uri(
        &expected.server_url,
        &expected.repository,
        &context.run_id,
        &context.run_attempt,
    )?;
    let authenticate = |statement: &[u8], bundle: &str| {
        let claims = verifier
            .verify_with_run_claims(statement, bundle, &policy)
            .map_err(|_| AssurancePackageError::TrustPolicy)?
            .ok_or(AssurancePackageError::TrustPolicy)?;
        require_release_claims(claims, expected, &invocation_uri)
    };
    let claimed = authenticate(
        &context_statement_bytes(&digest_hex(&context_bytes))?,
        &signature(CONTEXT_SIGNATURE_ASSET)?,
    )?;

    let receipt_bytes = asset(RECEIPT_ASSET, MAX_REPORT_BYTES)?;
    if digest_hex(&receipt_bytes) != context.receipt_sha256 {
        return Err(AssurancePackageError::ExpectedIdentity);
    }
    let receipt =
        decode_verification_receipt(&receipt_bytes).map_err(|_| AssurancePackageError::Package)?;
    let manifest_bytes = asset(MANIFEST_ASSET, MAX_PACKAGE_MANIFEST_BYTES)?;
    let manifest_signature = signature(MANIFEST_SIGNATURE_ASSET)?;
    if digest_hex(&manifest_bytes) != context.manifest_sha256
        || digest_hex(manifest_signature.as_bytes()) != context.manifest_signature_sha256
    {
        return Err(AssurancePackageError::ExpectedIdentity);
    }
    let manifest =
        decode_package_manifest(&manifest_bytes).map_err(|_| AssurancePackageError::Package)?;
    if receipt.current != VerificationOutcome::Satisfied
        || receipt.package_id != context.package_id
        || receipt.manifest_digest.as_str() != context.manifest_sha256
        || manifest.package_id != context.package_id
    {
        return Err(AssurancePackageError::ExpectedIdentity);
    }
    let manifest_statement = package_statement(&manifest, &context.manifest_sha256)
        .canonical_bytes()
        .map_err(|_| AssurancePackageError::Package)?;
    authenticate(&manifest_statement, &manifest_signature)?;
    let archive_sha256 = digest_file(
        &release_dir.join(ARCHIVE_ASSET),
        MAX_PACKAGE_TOTAL_BYTES.saturating_mul(2),
    )
    .map_err(|_| AssurancePackageError::Package)?;
    if archive_sha256 != context.archive_sha256 {
        return Err(AssurancePackageError::ExpectedIdentity);
    }
    Ok(ReleaseVerifyResult {
        protocol: RELEASE_VERIFY_RESULT_PROTOCOL.to_owned(),
        context,
        run_invocation_uri: invocation_uri,
        build_config_uri: claimed.build_config_uri,
        repository_id: claimed.repository_id,
        repository_owner_id: claimed.repository_owner_id,
    })
}

/// The context names the release the consumer asked about.
#[implements("FR-099-AC-14", "FR-099-AC-15")]
fn require_expected_release(
    context: &ReleaseContext,
    expected: &ExpectedRelease,
) -> Result<(), AssurancePackageError> {
    let pinned = |pin: &Option<String>, value: &str| pin.as_ref().is_none_or(|pin| pin == value);
    if context.repository == expected.repository
        && context.tag == expected.tag
        && context.commit == expected.commit
        && pinned(&expected.run_id, &context.run_id)
        && pinned(&expected.run_attempt, &context.run_attempt)
        && pinned(&expected.policy_sha256, &context.policy_sha256)
    {
        Ok(())
    } else {
        Err(AssurancePackageError::ExpectedIdentity)
    }
}

/// Certificate claims handed back to the consumer.
struct ReleaseClaims {
    build_config_uri: String,
    repository_id: Option<String>,
    repository_owner_id: Option<String>,
}

/// The certificate was issued to a push of the expected tag in the expected
/// repository. The signer identity alone does not say that: any repository
/// can call the release workflow.
#[implements("FR-099-AC-14", "FR-099-AC-15")]
fn require_release_claims(
    claims: AuthenticatedRunClaims,
    expected: &ExpectedRelease,
    invocation_uri: &str,
) -> Result<ReleaseClaims, AssurancePackageError> {
    let repository_uri = format!(
        "{}/{}",
        expected.server_url.trim_end_matches('/'),
        expected.repository
    );
    let source_ref = format!("refs/tags/{}", expected.tag);
    let workflow = claims.workflow;
    let build_config_uri = workflow
        .build_config_uri
        .filter(|uri| {
            uri.strip_prefix(&format!("{repository_uri}/.github/workflows/"))
                .and_then(|rest| rest.strip_suffix(&format!("@{source_ref}")))
                .is_some_and(|file| !file.is_empty() && !file.contains(['/', '@']))
        })
        .ok_or(AssurancePackageError::TrustPolicy)?;
    if workflow.source_repository_uri.as_deref() != Some(repository_uri.as_str())
        || workflow.source_repository_ref.as_deref() != Some(source_ref.as_str())
        || workflow.build_trigger.as_deref() != Some("push")
        || claims.source_repository_digest.as_deref() != Some(expected.commit.as_str())
        || claims.run_invocation_uri.as_deref() != Some(invocation_uri)
        || expected
            .repository_id
            .as_ref()
            .is_some_and(|pin| claims.source_repository_identifier.as_ref() != Some(pin))
    {
        return Err(AssurancePackageError::TrustPolicy);
    }
    Ok(ReleaseClaims {
        build_config_uri,
        repository_id: claims.source_repository_identifier,
        repository_owner_id: claims.source_repository_owner_identifier,
    })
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

/// Hashes the bytes a reader hands on.
struct HashingReader<R, H> {
    inner: R,
    hasher: H,
}

impl<R: Read, H: Digest> Read for HashingReader<R, H> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let count = self.inner.read(buffer)?;
        self.hasher.update(&buffer[..count]);
        Ok(count)
    }
}

/// Writes the package tree as a gzip tar. `held` entries are written from the
/// bytes already in memory; every other file must be a manifest member and is
/// checked against its length and digest as it is copied into the archive.
#[implements("FR-070-AC-19", "FR-099-AC-18")]
fn write_package_archive(
    package_root: &Path,
    archive_path: &Path,
    manifest: &PackageManifest,
    held: &[(&str, &[u8])],
) -> Result<(), AssurancePackageError> {
    use flate2::{Compression, write::GzEncoder};
    use tar::{Builder, Header};

    let archive_file =
        fs::File::create(archive_path).map_err(|_| AssurancePackageError::Package)?;
    let encoder = GzEncoder::new(archive_file, Compression::default());
    let mut archive = Builder::new(encoder);
    let mut members: BTreeMap<&Path, &PackageMember> = manifest
        .members
        .iter()
        .map(|member| (Path::new(&member.path), member))
        .collect();
    let mut held: BTreeMap<&Path, &[u8]> = held
        .iter()
        .map(|(path, bytes)| (Path::new(*path), *bytes))
        .collect();
    let mut files = Vec::new();
    collect_regular_files(package_root, package_root, &mut files)?;
    files.sort();
    for path in files {
        let relative = path
            .strip_prefix(package_root)
            .map_err(|_| AssurancePackageError::Package)?;
        let mut header = Header::new_gnu();
        header.set_mode(0o644);
        if let Some(bytes) = held.remove(relative) {
            header.set_size(bytes.len() as u64);
            header.set_cksum();
            archive
                .append_data(&mut header, relative, bytes)
                .map_err(|_| AssurancePackageError::Package)?;
            continue;
        }
        let member = members
            .remove(relative)
            .ok_or(AssurancePackageError::ExpectedIdentity)?;
        let file = fs::File::open(&path).map_err(|_| AssurancePackageError::Package)?;
        let length = file
            .metadata()
            .map_err(|_| AssurancePackageError::Package)?
            .len();
        if length != member.byte_length {
            return Err(AssurancePackageError::ExpectedIdentity);
        }
        header.set_size(length);
        header.set_cksum();
        let mut reader = HashingReader {
            inner: file.take(length),
            hasher: Sha256::new(),
        };
        archive
            .append_data(&mut header, relative, &mut reader)
            .map_err(|_| AssurancePackageError::Package)?;
        if hex(&reader.hasher.finalize()) != member.digest.as_str() {
            return Err(AssurancePackageError::ExpectedIdentity);
        }
    }
    if !members.is_empty() || !held.is_empty() {
        return Err(AssurancePackageError::ExpectedIdentity);
    }
    archive
        .into_inner()
        .map_err(|_| AssurancePackageError::Package)?
        .finish()
        .map_err(|_| AssurancePackageError::Package)?;
    Ok(())
}

#[implements("FR-099-AC-2", "FR-099-AC-3", "FR-099-AC-27")]
fn prepare_package(
    root: &Path,
    request: &PreparePayload,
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
    let missing = missing_required_evidence(&evidence_set);
    if !missing.is_empty() {
        return Err(AssurancePackageError::RequiredEvidenceMissing(quoted(
            &missing,
        )));
    }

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
    request: &PreparePayload,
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
    let statements: Vec<_> = request
        .signed_statements
        .iter()
        .map(ProducerStatement::from)
        .collect();
    let producer_check = verify_producer_statements(
        root,
        &signed_members,
        &statements,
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
    request: &PreparePayload,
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
            "One or more original producer statements failed signature, predicate-type, subject or run-claim verification."
                .to_owned(),
        )
    } else if flags.untrusted {
        (
            CheckState::Failed,
            VerificationCheckCode::TrustUntrusted,
            "One or more original statements have a valid signature that the caller-selected trust policy does not accept: another workflow signed it, or a public repository signed without the public log."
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

/// One producer statement with the subjects it must name already resolved.
struct ProducerStatement<'a> {
    id: &'a str,
    payload_path: &'a str,
    bundle_path: &'a str,
    /// Required `predicateType`; a prepare request does not declare one.
    predicate_type: Option<&'a str>,
    subject_kind: SignedSubjectKind,
    /// The first digest the statement must name.
    subject: &'a str,
    /// Every further digest it must also name.
    other_subjects: Vec<&'a str>,
    expected_source_revision: Option<&'a str>,
    expected_run_invocation_uri: Option<&'a str>,
    signer: &'a SignerPolicy,
}

impl<'a> From<&'a SignedStatement> for ProducerStatement<'a> {
    fn from(statement: &'a SignedStatement) -> Self {
        Self {
            id: &statement.id,
            payload_path: &statement.payload_path,
            bundle_path: &statement.bundle_path,
            predicate_type: None,
            subject_kind: statement.subject_kind,
            subject: &statement.expected_subject,
            other_subjects: Vec::new(),
            expected_source_revision: statement.expected_source_revision.as_deref(),
            expected_run_invocation_uri: statement.expected_run_invocation_uri.as_deref(),
            signer: &statement.signer,
        }
    }
}

/// Turn each verify statement's subject form into the digests it must name.
/// `None` when a predicate type or fixed value is empty, a binding list is empty
/// or repeats an id, or a bound id does not select exactly one software subject
/// with an artifact name of its own.
#[implements("FR-099-AC-20", "FR-099-AC-21")]
fn resolve_statement_subjects<'a>(
    statements: &'a [VerifyStatement],
    expected: &'a [ExpectedSoftwareSubject],
) -> Option<Vec<ProducerStatement<'a>>> {
    let only = |matches: &dyn Fn(&ExpectedSoftwareSubject) -> bool| {
        let mut found = expected.iter().filter(|subject| matches(subject));
        found.next().filter(|_| found.next().is_none())
    };
    statements
        .iter()
        .map(|statement| {
            let (subject_kind, digests) = match &statement.subject {
                StatementSubject::Fixed(fixed) if fixed.value.trim().is_empty() => return None,
                StatementSubject::Fixed(fixed) => (fixed.kind, vec![fixed.value.as_str()]),
                StatementSubject::SoftwareSubjects(ids) => {
                    if ids.iter().collect::<BTreeSet<_>>().len() != ids.len() {
                        return None;
                    }
                    let digests = ids
                        .iter()
                        .map(|id| {
                            let subject = only(&|subject| subject.subject_id == *id)?;
                            only(&|other| other.artifact_name == subject.artifact_name)?;
                            Some(subject.digest.as_str())
                        })
                        .collect::<Option<Vec<_>>>()?;
                    (SignedSubjectKind::Sha256, digests)
                }
            };
            if statement.predicate_type.trim().is_empty() {
                return None;
            }
            let (first, others) = digests.split_first()?;
            Some(ProducerStatement {
                id: &statement.id,
                payload_path: &statement.payload_path,
                bundle_path: &statement.bundle_path,
                predicate_type: Some(&statement.predicate_type),
                subject_kind,
                subject: first,
                other_subjects: others.to_vec(),
                expected_source_revision: statement.expected_source_revision.as_deref(),
                expected_run_invocation_uri: statement.expected_run_invocation_uri.as_deref(),
                signer: &statement.signer,
            })
        })
        .collect()
}

/// The statement names the declared predicate type and every further subject.
/// Call only after the signature over these bytes and the first subject verify.
#[implements("FR-099-AC-20")]
fn statement_covers(payload: &[u8], expected: &ProducerStatement<'_>) -> bool {
    let Ok(statement) = serde_json::from_slice::<StatementV1>(payload) else {
        return false;
    };
    let digest_name = match expected.subject_kind {
        SignedSubjectKind::Commit => "gitCommit",
        SignedSubjectKind::Tree => "gitTree",
        SignedSubjectKind::Sha256 => "sha256",
    };
    expected
        .predicate_type
        .is_none_or(|predicate| statement.predicate_type == predicate)
        && expected.other_subjects.iter().all(|wanted| {
            statement.subject.iter().any(|candidate| {
                candidate
                    .digest
                    .get(digest_name)
                    .is_some_and(|actual| actual == wanted)
            })
        })
}

#[implements("FR-099-AC-2", "FR-099-AC-5")]
fn verify_producer_statements(
    root: &Path,
    members: &[PackageMember],
    statements: &[ProducerStatement<'_>],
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
            || !ids.insert(statement.id)
            || !paths.insert(statement.payload_path)
            || !paths.insert(statement.bundle_path)
            || statement.subject.trim().is_empty()
        {
            return Err(AssurancePackageError::Request);
        }
        let statement_flags = verify_one_producer_statement(root, members, statement, verifier)?;
        flags.untrusted |= statement_flags.untrusted;
        flags.invalid |= statement_flags.invalid;
        flags.wrong_subject |= statement_flags.wrong_subject;
        flags.unavailable |= statement_flags.unavailable;
        checked_paths.push(statement.payload_path.to_owned());
        checked_paths.push(statement.bundle_path.to_owned());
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

#[implements("FR-099-AC-2", "FR-099-AC-5", "FR-099-AC-24")]
fn verify_one_producer_statement(
    root: &Path,
    members: &[PackageMember],
    statement: &ProducerStatement<'_>,
    verifier: &dyn BundleVerifier,
) -> Result<ProducerVerificationFlags, AssurancePackageError> {
    for path in [statement.payload_path, statement.bundle_path] {
        if !members.iter().any(|member| {
            member.path == path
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
    let payload_path = safe_package_path(root, statement.payload_path)?;
    let bundle_path = safe_package_path(root, statement.bundle_path)?;
    let payload = read_bounded(&payload_path, MAX_REPORT_BYTES)
        .map_err(|_| AssurancePackageError::Package)?;
    let bundle = read_bounded(&bundle_path, MAX_PACKAGE_SIGNATURE_BYTES)
        .map_err(|_| AssurancePackageError::Package)?;
    let bundle = std::str::from_utf8(&bundle).map_err(|_| AssurancePackageError::Package)?;
    let policy = workflow_policy(statement.signer)?;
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
            value: statement.subject,
        },
    );
    let mut flags = ProducerVerificationFlags::default();
    match verification {
        Ok(_) => {
            flags.wrong_subject = !statement_covers(&payload, statement);
            let pinned = statement.expected_source_revision.is_some()
                || statement.expected_run_invocation_uri.is_some();
            // A public repository can log its signature publicly, so its
            // producer statements may not skip the log.
            let unlogged = statement.signer.transparency == Transparency::TimestampOnly;
            if pinned || unlogged {
                match verifier.verify_with_run_claims(&payload, bundle, &policy) {
                    Ok(Some(claims)) => {
                        flags.untrusted = unlogged
                            && claims.source_repository_visibility_at_signing.as_deref()
                                == Some("public");
                        if statement.expected_source_revision.is_some_and(|expected| {
                            claims.source_repository_digest.as_deref() != Some(expected)
                        }) || statement
                            .expected_run_invocation_uri
                            .is_some_and(|expected| {
                                claims.run_invocation_uri.as_deref() != Some(expected)
                            })
                        {
                            flags.wrong_subject = true;
                        }
                    }
                    Ok(None) => flags.unavailable = pinned,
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

/// Renders the report with the command that the program has. Quoin has `dossier
/// assurance-report` up to 0.46.0; Dossier has it as `assurance-report`. A
/// program that reports the first as not found has done nothing yet, so the
/// second call is the only one that renders.
#[implements("FR-099-AC-2", "FR-099-AC-25", "FR-099-AC-32")]
fn run_report_renderer(
    executable: &Path,
    request: &Path,
    package_root: &Path,
) -> Result<(), AssurancePackageError> {
    let removed_names = renderer_environment_names_to_remove(std::env::vars_os());
    let removed_environment: Vec<_> = removed_names.iter().map(OsStr::new).collect();
    let run = |command: &[&str]| {
        let mut arguments: Vec<_> = command.iter().map(OsStr::new).collect();
        arguments.extend([OsStr::new("--request"), request.as_os_str()]);
        crate::process_host::run_configured(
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
    };
    let mut outcome = run(&["dossier", "assurance-report"]);
    if let Ok(output) = &outcome
        && let Some(missing) = MissingCommand::from_output(
            executable.display().to_string(),
            QuoinCommand::AssuranceReport,
            output,
        )
    {
        let of_dossier = ["assurance-report"];
        outcome = run(&of_dossier);
        if let Ok(output) = &outcome
            && reports_missing(output, &of_dossier)
        {
            return Err(AssurancePackageError::RendererCommandMissing(missing));
        }
    }
    // Only the call that was to render is reported, not the one that looked for
    // the command.
    let output = crate::process_host::watched(&executable.display().to_string(), &[0], outcome)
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
    request: &SealPayload,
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
        .map_err(|_| AssurancePackageError::Signing)?;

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

#[implements("FR-099-AC-5", "FR-099-AC-6", "FR-099-AC-21", "FR-099-AC-22")]
fn verify_package(
    root: &Path,
    request: &VerifyPayload,
) -> Result<(VerificationReceipt, u8), AssurancePackageError> {
    // A binding is only as good as its run pins: without them an older
    // attestation of the same bytes would pass.
    if request.signed_statements.iter().any(|statement| {
        matches!(statement.subject, StatementSubject::SoftwareSubjects(_))
            && (statement.expected_source_revision.is_none()
                || statement.expected_run_invocation_uri.is_none())
    }) {
        return Err(AssurancePackageError::Request);
    }
    let statements =
        resolve_statement_subjects(&request.signed_statements, &request.expected_subjects)
            .ok_or(AssurancePackageError::Request)?;
    // This also matches each caller-supplied software subject, whose digest a
    // bound statement takes, to the evidence set and the archive bytes.
    let data = load_verification_data(root, request)?;
    let trust = verify_package_trust(root, request, &statements, &data.manifest)?;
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
    request: &VerifyPayload,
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

/// Verifies a sealed package with the receiver's request and trusted root file.
#[implements("FR-114-AC-8")]
pub(crate) fn verify_offline_package(
    root: &Path,
    request: &VerifyPayload,
) -> Result<VerificationReceipt, AssurancePackageError> {
    verify_package(root, request).map(|(receipt, _)| receipt)
}

#[implements("FR-099-AC-5")]
fn verify_package_trust(
    root: &Path,
    request: &VerifyPayload,
    statements: &[ProducerStatement<'_>],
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
        statements,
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

/// Names as a list of quoted, escaped texts.
fn quoted(names: &[&str]) -> String {
    names
        .iter()
        .map(|name| format!("{name:?}"))
        .collect::<Vec<_>>()
        .join(", ")
}

#[implements("FR-099-AC-3", "FR-099-AC-6", "FR-099-AC-28")]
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
    let missing = missing_required_evidence(evidence_set);
    let declared_complete = value
        .get("populationCompleteness")
        .and_then(|population| population.get("state"))
        .and_then(Value::as_str)
        == Some("complete");
    let (fact_state, fact_message) = report_facts(&value)?;
    Ok(ReportCheck {
        complete: declared_complete && missing.is_empty(),
        message: if !missing.is_empty() {
            format!(
                "The evidence set requires evidence that it does not hold: {}.",
                quoted(&missing)
            )
        } else if declared_complete {
            "The report protocol, schema, evidence-set identity, and subject identities agree, and the evidence set holds each required evidence."
                .to_owned()
        } else {
            "The report is internally consistent but records an incomplete evidence population."
                .to_owned()
        },
        paths: vec![report.path.clone()],
        fact_state,
        fact_message: fact_message.to_owned(),
        fact_paths: vec![report.path.clone()],
    })
}

/// The state of the test outcomes in a report, with the reason for a reader.
#[implements("FR-099-AC-6", "FR-099-AC-28")]
fn report_facts(report: &Value) -> Result<(CheckState, &'static str), AssurancePackageError> {
    let activities = report
        .get("testActivities")
        .and_then(Value::as_array)
        .ok_or(AssurancePackageError::Package)?;
    let mut failed = false;
    let mut skipped = false;
    let mut without_result = activities.is_empty();
    for activity in activities {
        let entries = activity
            .get("record")
            .and_then(|record| record.get("entries"))
            .and_then(Value::as_array)
            .ok_or(AssurancePackageError::Package)?;
        without_result |= entries.is_empty();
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
        (
            CheckState::Failed,
            "The authenticated report records one or more failed or errored test outcomes.",
        )
    } else if without_result {
        (
            CheckState::Incomplete,
            "The authenticated report has no test activity, or a test activity with no test result.",
        )
    } else if skipped {
        (
            CheckState::Incomplete,
            "The authenticated report records skipped test outcomes.",
        )
    } else {
        (
            CheckState::Satisfied,
            "The authenticated report records test results and no failed or skipped one.",
        )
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

pub(crate) fn workflow_policy(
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
    Ok(hex(&hasher.finalize()))
}

/// The lower-case hexadecimal SHA-256 of `bytes`.
pub(crate) fn digest_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

/// `digest` as lower-case hexadecimal.
pub(crate) fn hex(digest: &[u8]) -> String {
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

    use engineering_assurance::assurance_package::request::VERIFY_REQUEST_PROTOCOL;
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

    /// Stands for the signer: the bundle is the statement it signed, so the
    /// fixture verifier can tell whether a bundle covers the bytes in hand.
    struct EchoSigner;

    impl Signer for EchoSigner {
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
            String::from_utf8(statement.to_vec()).map_err(|_| SigningFailed)
        }

        fn signed_payload(&self, bundle: &str) -> Result<Vec<u8>, SigningFailed> {
            Ok(bundle.as_bytes().to_vec())
        }
    }

    /// Stands for an unavailable signing service.
    struct RefusingSigner;

    impl Signer for RefusingSigner {
        fn sign_for_public_log(
            &self,
            _proof: &PublicPathProof<'_>,
        ) -> Result<String, SigningFailed> {
            Err(SigningFailed)
        }

        fn sign_without_public_log(&self, _canonical: &[u8]) -> Result<String, SigningFailed> {
            Err(SigningFailed)
        }

        fn signed_payload(&self, _bundle: &str) -> Result<Vec<u8>, SigningFailed> {
            Err(SigningFailed)
        }
    }

    /// Accepts an [`EchoSigner`] bundle over exactly these bytes, from a
    /// certificate at `signer_reference` with `claims`.
    struct ClaimsVerifier {
        signer_reference: String,
        claims: Option<AuthenticatedRunClaims>,
    }

    impl BundleVerifier for ClaimsVerifier {
        fn verify(
            &self,
            payload: &[u8],
            bundle_json: &str,
            policy: &WorkflowIdentityPolicy,
        ) -> Result<(), VerificationFailure> {
            if bundle_json.as_bytes() != payload {
                return Err(VerificationFailure::InvalidSignature);
            }
            if policy.references != BTreeSet::from([self.signer_reference.clone()]) {
                return Err(VerificationFailure::UntrustedSigner);
            }
            Ok(())
        }

        fn verify_with_run_claims(
            &self,
            payload: &[u8],
            bundle_json: &str,
            policy: &WorkflowIdentityPolicy,
        ) -> Result<Option<AuthenticatedRunClaims>, VerificationFailure> {
            self.verify(payload, bundle_json, policy)?;
            Ok(self.claims.clone())
        }
    }

    const RELEASE_ASSETS: [&str; 6] = [
        ARCHIVE_ASSET,
        MANIFEST_ASSET,
        MANIFEST_SIGNATURE_ASSET,
        RECEIPT_ASSET,
        CONTEXT_ASSET,
        CONTEXT_SIGNATURE_ASSET,
    ];

    fn server_url() -> String {
        ["https", "://", "git.example.test"].concat()
    }

    fn release_expected(tag: &str, commit: &str) -> ExpectedRelease {
        ExpectedRelease {
            repository: "example/widget".to_owned(),
            tag: tag.to_owned(),
            commit: commit.to_owned(),
            server_url: server_url(),
            run_id: None,
            run_attempt: None,
            repository_id: None,
            policy_sha256: None,
        }
    }

    fn release_claims(tag: &str, commit: &str) -> AuthenticatedRunClaims {
        let repository = format!("{}/example/widget", server_url());
        let mut claims = AuthenticatedRunClaims::default();
        claims.workflow.source_repository_uri = Some(repository.clone());
        claims.workflow.source_repository_ref = Some(format!("refs/tags/{tag}"));
        claims.workflow.build_config_uri = Some(format!(
            "{repository}/.github/workflows/release.yml@refs/tags/{tag}"
        ));
        claims.workflow.build_trigger = Some("push".to_owned());
        claims.source_repository_digest = Some(commit.to_owned());
        claims.run_invocation_uri = Some(format!("{repository}/actions/runs/41/attempts/2"));
        claims.source_repository_identifier = Some("1001".to_owned());
        claims.source_repository_owner_identifier = Some("2002".to_owned());
        // A public repository: the manifest and context signatures are
        // `timestamp_only` and stay accepted.
        claims.source_repository_visibility_at_signing = Some("public".to_owned());
        claims
    }

    fn release_signer() -> SignerPolicy {
        SignerPolicy {
            repository: RELEASE_SIGNER_REPOSITORY.to_owned(),
            workflow_path: RELEASE_SIGNER_WORKFLOW.to_owned(),
            references: vec!["refs/tags/v9.0.0".to_owned()],
            issuer: "fictional-issuer".to_owned(),
            transparency: Transparency::TimestampOnly,
        }
    }

    fn release_verifier(tag: &str, commit: &str) -> ClaimsVerifier {
        ClaimsVerifier {
            signer_reference: "refs/tags/v9.0.0".to_owned(),
            claims: Some(release_claims(tag, commit)),
        }
    }

    /// Assemble a fictional release under `root/output`.
    fn assemble_fixture_release(
        root: &Path,
        tag: &str,
        commit: &str,
        signer: &dyn Signer,
        verifier: &dyn BundleVerifier,
    ) -> (PathBuf, Result<String, AssurancePackageError>) {
        assemble_changed_release(root, tag, commit, signer, verifier, &|_| {})
    }

    /// Assembles a release after `change` has altered the package that the
    /// receipt was made for.
    fn assemble_changed_release(
        root: &Path,
        tag: &str,
        commit: &str,
        signer: &dyn Signer,
        verifier: &dyn BundleVerifier,
        change: &dyn Fn(&Path),
    ) -> (PathBuf, Result<String, AssurancePackageError>) {
        let package = root.join("package");
        let output = root.join("output");
        fs::create_dir_all(package.join("attestations")).expect("package directories");
        let manifest: PackageManifest = serde_json::from_value(json!({
            "protocol": "engineering-assurance.package-manifest/v1",
            "version": 1,
            "packageId": format!("widget-{tag}"),
            "evidenceSetDigest": "b".repeat(64),
            "members": [{
                "path": "widget.tar.gz", "kind": "software_archive",
                "byteLength": 6, "digest": digest_hex(tag.as_bytes())
            }],
            "manifestPath": "manifest.json",
            "detachedSignaturePath": "attestations/package-manifest.sigstore.json",
            "attempt": {
                "protocol": "engineering-assurance.verification-attempt/v1", "version": 1,
                "attemptId": "attempt-1", "packageId": format!("widget-{tag}"),
                "kind": "initial", "predecessor": null, "reason": null,
                "actor": "producer", "occurredAt": "2026-12-06T00:00:00Z",
                "predecessorReceipt": null
            }
        }))
        .expect("manifest fixture");
        let manifest_bytes = serde_json_canonicalizer::to_vec(&manifest).expect("canonical");
        let manifest_sha256 = digest_hex(&manifest_bytes);
        let statement = package_statement(&manifest, &manifest_sha256)
            .canonical_bytes()
            .expect("manifest statement");
        fs::write(package.join("manifest.json"), &manifest_bytes).expect("manifest");
        fs::write(
            package.join("attestations/package-manifest.sigstore.json"),
            statement,
        )
        .expect("detached signature");
        fs::write(package.join("widget.tar.gz"), tag).expect("package member");
        let receipt = VerificationReceipt {
            protocol: VERIFICATION_RECEIPT_PROTOCOL.to_owned(),
            version: 1,
            package_id: manifest.package_id.clone(),
            manifest_digest: Sha256Digest::parse(manifest_sha256.clone()).expect("digest"),
            historical: None,
            current: VerificationOutcome::Satisfied,
            checks: vec![check(
                "package_inventory",
                VerificationCheckCode::TrustEstablished,
                CheckState::Satisfied,
                "fictional check".to_owned(),
                Vec::new(),
            )],
            required_check_ids: vec!["package_inventory".to_owned()],
            verified_at: "2026-12-06T00:00:00Z".to_owned(),
        };
        let context = ReleaseContext {
            protocol: RELEASE_CONTEXT_PROTOCOL.to_owned(),
            repository: "example/widget".to_owned(),
            tag: tag.to_owned(),
            commit: commit.to_owned(),
            run_id: "41".to_owned(),
            run_attempt: "2".to_owned(),
            tooling_tag: "v9.0.0".to_owned(),
            package_id: manifest.package_id.clone(),
            manifest_sha256,
            manifest_signature_sha256: String::new(),
            receipt_sha256: String::new(),
            archive_sha256: String::new(),
            policy_sha256: "b".repeat(64),
        };
        change(&package);
        let result = assemble_release_package(
            &package,
            &output,
            &receipt,
            context,
            &ContextSealing {
                signer,
                verifier,
                signer_policy: &release_signer(),
                server_url: &server_url(),
            },
        );
        (output, result)
    }

    fn sealed_release(root: &Path, tag: &str, commit: &str) -> PathBuf {
        let verifier = release_verifier(tag, commit);
        let (output, result) = assemble_fixture_release(root, tag, commit, &EchoSigner, &verifier);
        result.expect("release assembly succeeds");
        output
    }

    fn check_release(
        directory: &Path,
        signer: &SignerPolicy,
        expected: &ExpectedRelease,
        verifier: &ClaimsVerifier,
    ) -> Result<ReleaseVerifyResult, &'static str> {
        verify_release_assets(directory, signer, expected, verifier).map_err(|error| error.code())
    }

    fn check_unchanged(directory: &Path) -> Result<ReleaseVerifyResult, &'static str> {
        check_release(
            directory,
            &release_signer(),
            &release_expected("v1.0.0", "commit-one"),
            &release_verifier("v1.0.0", "commit-one"),
        )
    }

    #[test]
    #[trace("FR-070-AC-19", "FR-099-AC-13")]
    fn release_assembly_signs_a_context_binding_every_asset() {
        let workspace = tempfile::tempdir().expect("temporary release workspace");
        let output = sealed_release(workspace.path(), "v1.0.0", "commit-one");
        for name in RELEASE_ASSETS {
            assert!(output.join(name).is_file(), "missing returned asset {name}");
        }
        let digest = |name: &str| digest_file(&output.join(name), u64::MAX).expect("digest");
        let context_bytes = fs::read(output.join(CONTEXT_ASSET)).expect("context");
        let context = decode_release_context(&context_bytes).expect("version 2 context");
        assert_eq!(context.tooling_tag, "v9.0.0");
        assert_eq!(context.receipt_sha256, digest(RECEIPT_ASSET));
        assert_eq!(context.manifest_sha256, digest(MANIFEST_ASSET));
        assert_eq!(
            context.manifest_signature_sha256,
            digest(MANIFEST_SIGNATURE_ASSET)
        );
        assert_eq!(context.archive_sha256, digest(ARCHIVE_ASSET));
        let signed: Value = serde_json::from_slice(
            &fs::read(output.join(CONTEXT_SIGNATURE_ASSET)).expect("context signature"),
        )
        .expect("fixture bundle is the statement");
        assert_eq!(signed["subject"][0]["name"], CONTEXT_ASSET);
        assert_eq!(
            signed["subject"][0]["digest"]["sha256"],
            digest_hex(&context_bytes)
        );
        assert_eq!(signed["predicateType"], CONTEXT_PREDICATE);
    }

    #[test]
    #[trace("FR-099-AC-14")]
    fn release_check_ignores_other_files_and_refuses_any_changed_asset() {
        let workspace = tempfile::tempdir().expect("temporary release workspace");
        let output = sealed_release(&workspace.path().join("one"), "v1.0.0", "commit-one");
        let other = sealed_release(&workspace.path().join("two"), "v2.0.0", "commit-two");
        fs::write(output.join("widget-linux"), b"unrelated release binary").expect("extra file");
        check_unchanged(&output).expect("unchanged assets are accepted");

        for name in RELEASE_ASSETS {
            let path = output.join(name);
            let original = fs::read(&path).expect("asset");

            let mut altered = original.clone();
            altered.push(b' ');
            fs::write(&path, altered).expect("altered asset");
            assert!(check_unchanged(&output).is_err(), "altered {name}");

            fs::copy(other.join(name), &path).expect("asset of another release");
            assert!(check_unchanged(&output).is_err(), "swapped {name}");

            fs::remove_file(&path).expect("remove asset");
            assert_eq!(
                check_unchanged(&output).err(),
                Some("assurance_package_invalid"),
                "missing {name}"
            );

            fs::create_dir(&path).expect("directory in the asset's place");
            assert!(check_unchanged(&output).is_err(), "non-regular {name}");
            fs::remove_dir(&path).expect("remove directory");

            #[cfg(unix)]
            {
                let target = workspace.path().join("link-target");
                fs::write(&target, &original).expect("link target");
                std::os::unix::fs::symlink(&target, &path).expect("symlinked asset");
                assert!(check_unchanged(&output).is_err(), "symlinked {name}");
                fs::remove_file(&path).expect("remove link");
            }

            fs::write(&path, original).expect("restore asset");
        }
        check_unchanged(&output).expect("restored assets are accepted");

        assert!(
            check_unchanged(&other).is_err(),
            "a whole genuine set of another release"
        );
    }

    #[test]
    #[trace("FR-099-AC-14")]
    fn release_check_refuses_old_forms_other_signers_and_other_claims() {
        type Change = fn(&mut AuthenticatedRunClaims);

        let workspace = tempfile::tempdir().expect("temporary release workspace");
        let output = sealed_release(workspace.path(), "v1.0.0", "commit-one");
        let expected = release_expected("v1.0.0", "commit-one");
        let refused = |signer: &SignerPolicy, verifier: &ClaimsVerifier| {
            check_release(&output, signer, &expected, verifier).err()
        };
        let trusted = release_verifier("v1.0.0", "commit-one");

        let mut other_signer = release_signer();
        other_signer.references = vec!["refs/tags/v8.0.0".to_owned()];
        assert!(refused(&other_signer, &trusted).is_some(), "tag not listed");
        let mut other_repository = release_signer();
        other_repository.repository = "example/other".to_owned();
        assert!(refused(&other_repository, &trusted).is_some());
        let mut other_workflow = release_signer();
        other_workflow.workflow_path = ".github/workflows/other.yml".to_owned();
        assert!(refused(&other_workflow, &trusted).is_some());
        let mut two_references = release_signer();
        two_references
            .references
            .push("refs/tags/v8.0.0".to_owned());
        assert_eq!(
            refused(
                &two_references,
                &ClaimsVerifier {
                    signer_reference: "refs/tags/v8.0.0".to_owned(),
                    claims: trusted.claims.clone(),
                }
            ),
            Some("assurance_package_trust_policy_invalid"),
            "a listed certificate tag that is not the context's tooling tag"
        );

        let changes: [(&str, Change); 8] = [
            ("repository", |claims| {
                claims.workflow.source_repository_uri = Some("elsewhere".to_owned());
            }),
            ("source ref", |claims| {
                claims.workflow.source_repository_ref = Some("refs/heads/main".to_owned());
            }),
            ("trigger", |claims| {
                claims.workflow.build_trigger = Some("workflow_dispatch".to_owned());
            }),
            ("build config ref", |claims| {
                claims.workflow.build_config_uri = claims
                    .workflow
                    .build_config_uri
                    .as_ref()
                    .map(|uri| uri.replace("refs/tags/v1.0.0", "refs/heads/main"));
            }),
            ("build config repository", |claims| {
                claims.workflow.build_config_uri =
                    Some("elsewhere/.github/workflows/release.yml@refs/tags/v1.0.0".to_owned());
            }),
            ("commit", |claims| {
                claims.source_repository_digest = Some("commit-two".to_owned());
            }),
            ("run", |claims| {
                claims.run_invocation_uri = Some("another run".to_owned());
            }),
            ("absent run", |claims| claims.run_invocation_uri = None),
        ];
        for (name, change) in changes {
            let mut verifier = release_verifier("v1.0.0", "commit-one");
            change(verifier.claims.as_mut().expect("claims"));
            assert_eq!(
                refused(&release_signer(), &verifier),
                Some("assurance_package_trust_policy_invalid"),
                "{name}"
            );
        }
        let no_claims = ClaimsVerifier {
            claims: None,
            ..release_verifier("v1.0.0", "commit-one")
        };
        assert!(refused(&release_signer(), &no_claims).is_some());

        let context = fs::read_to_string(output.join(CONTEXT_ASSET)).expect("context");
        let version_one = context.replace(
            RELEASE_CONTEXT_PROTOCOL,
            "engineering-assurance.release-package-binding/v1",
        );
        fs::write(output.join(CONTEXT_ASSET), &version_one).expect("version 1 context");
        fs::write(
            output.join(CONTEXT_SIGNATURE_ASSET),
            context_statement_bytes(&digest_hex(version_one.as_bytes())).expect("statement"),
        )
        .expect("signature over the version 1 context");
        assert_eq!(
            refused(&release_signer(), &trusted),
            Some("assurance_package_invalid"),
            "signed version 1 context"
        );
        fs::write(output.join(CONTEXT_ASSET), context).expect("restore context");
        fs::write(output.join(CONTEXT_SIGNATURE_ASSET), b"").expect("empty signature");
        assert_eq!(
            refused(&release_signer(), &trusted),
            Some("assurance_package_trust_policy_invalid"),
            "unsigned context"
        );
    }

    #[test]
    #[trace("FR-099-AC-15", "FR-099-AC-24")]
    fn release_check_enforces_expectations_and_pins_and_returns_certificate_claims() {
        type Change = fn(&mut ExpectedRelease);

        let workspace = tempfile::tempdir().expect("temporary release workspace");
        let output = sealed_release(workspace.path(), "v1.0.0", "commit-one");
        let verifier = release_verifier("v1.0.0", "commit-one");
        let pinned = ExpectedRelease {
            run_id: Some("41".to_owned()),
            run_attempt: Some("2".to_owned()),
            repository_id: Some("1001".to_owned()),
            policy_sha256: Some("b".repeat(64)),
            ..release_expected("v1.0.0", "commit-one")
        };

        let result = check_release(&output, &release_signer(), &pinned, &verifier)
            .expect("matching pins are accepted");
        let claims = release_claims("v1.0.0", "commit-one");
        assert_eq!(Some(result.run_invocation_uri), claims.run_invocation_uri);
        assert_eq!(
            Some(result.build_config_uri),
            claims.workflow.build_config_uri
        );
        assert_eq!(result.repository_id.as_deref(), Some("1001"));
        assert_eq!(result.repository_owner_id.as_deref(), Some("2002"));

        let changes: [(&str, Change); 7] = [
            ("repository", |e| e.repository = "example/other".to_owned()),
            ("tag", |e| e.tag = "v2.0.0".to_owned()),
            ("commit", |e| e.commit = "commit-two".to_owned()),
            ("run id", |e| e.run_id = Some("40".to_owned())),
            ("run attempt", |e| e.run_attempt = Some("1".to_owned())),
            ("repository id", |e| e.repository_id = Some("9".to_owned())),
            ("policy", |e| e.policy_sha256 = Some("c".repeat(64))),
        ];
        for (name, change) in changes {
            let mut expected = pinned.clone();
            change(&mut expected);
            assert!(
                check_release(&output, &release_signer(), &expected, &verifier).is_err(),
                "{name}"
            );
        }
    }

    #[test]
    #[trace("FR-099-AC-16")]
    fn release_assembly_leaves_no_output_when_signing_or_its_own_check_fails() {
        let signing = tempfile::tempdir().expect("temporary release workspace");
        let verifier = release_verifier("v1.0.0", "commit-one");
        let (output, result) = assemble_fixture_release(
            signing.path(),
            "v1.0.0",
            "commit-one",
            &RefusingSigner,
            &verifier,
        );
        assert_eq!(
            result.expect_err("signing fails").code(),
            "assurance_package_signing_unavailable"
        );
        assert!(!output.exists());

        // The certificate does not carry the tooling tag the context names.
        let checking = tempfile::tempdir().expect("temporary release workspace");
        let mismatched = ClaimsVerifier {
            signer_reference: "refs/tags/v8.0.0".to_owned(),
            ..release_verifier("v1.0.0", "commit-one")
        };
        let (output, result) = assemble_fixture_release(
            checking.path(),
            "v1.0.0",
            "commit-one",
            &EchoSigner,
            &mismatched,
        );
        assert_eq!(
            result.expect_err("own check fails").code(),
            "assurance_package_trust_policy_invalid"
        );
        assert!(!output.exists());
    }

    #[test]
    #[trace("FR-099-AC-18")]
    fn release_assembly_refuses_a_package_changed_after_verification() {
        type Change = fn(&Path);

        let changes: [(&str, Change); 5] = [
            ("member bytes", |package| {
                fs::write(package.join("widget.tar.gz"), "v6.6.6").expect("change");
            }),
            ("member length", |package| {
                fs::write(package.join("widget.tar.gz"), "v1.0.0 and more").expect("change");
            }),
            ("member removed", |package| {
                fs::remove_file(package.join("widget.tar.gz")).expect("remove");
            }),
            ("file added", |package| {
                fs::write(package.join("extra.txt"), "extra").expect("add");
            }),
            ("manifest", |package| {
                fs::write(package.join("manifest.json"), "{}").expect("change");
            }),
        ];
        for (name, change) in changes {
            let workspace = tempfile::tempdir().expect("temporary release workspace");
            let verifier = release_verifier("v1.0.0", "commit-one");
            let (output, result) = assemble_changed_release(
                workspace.path(),
                "v1.0.0",
                "commit-one",
                &EchoSigner,
                &verifier,
                &change,
            );
            assert_eq!(
                result.expect_err(name).code(),
                "assurance_package_expected_identity_mismatch",
                "{name}"
            );
            assert!(!output.exists(), "{name}");
        }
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
            "protocol": VERIFY_REQUEST_PROTOCOL,
            "version": 2,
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
            "protocol": VERIFY_REQUEST_PROTOCOL,
            "version": 1,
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
        let oversized =
            vec![b' '; usize::try_from(MAX_REQUEST_BYTES + 1).expect("request limit fits usize")];
        assert_eq!(
            execute(&oversized, "verify")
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
    #[trace("FR-099-AC-6", "FR-099-AC-28")]
    fn report_fact_checks_preserve_negative_and_incomplete_results() {
        let failed = json!({
            "testActivities": [{"record": {"entries": [{"outcome": "fail"}]}}]
        });
        assert_eq!(
            report_facts(&failed).expect("valid negative report").0,
            CheckState::Failed
        );
        let skipped = json!({
            "testActivities": [{"record": {"entries": [{"outcome": "skip"}]}}]
        });
        assert_eq!(
            report_facts(&skipped).expect("valid incomplete report").0,
            CheckState::Incomplete
        );
        let malformed = json!({
            "testActivities": [{"record": {"entries": [{"outcome": "unknown"}]}}]
        });
        assert!(report_facts(&malformed).is_err());
        let failed_and_empty = json!({
            "testActivities": [
                {"record": {"entries": [{"outcome": "fail"}]}},
                {"record": {"entries": []}}
            ]
        });
        assert_eq!(
            report_facts(&failed_and_empty)
                .expect("valid negative report")
                .0,
            CheckState::Failed
        );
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
    #[trace("FR-099-AC-4", "FR-099-AC-16")]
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
        assert_eq!(
            seal_package_with_signer(directory.path(), &manifest, &RefusingSigner)
                .err()
                .map(|error| error.code()),
            Some("assurance_package_signing_unavailable")
        );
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

    /// Puts `bytes` in place of a release asset and seals a context that records
    /// their digest, so only the check of the asset itself can refuse it.
    fn reseal(directory: &Path, asset: &str, bytes: &[u8]) {
        let path = directory.join(asset);
        let old = digest_file(&path, u64::MAX).expect("digest");
        fs::write(&path, bytes).expect("asset");
        let context = fs::read_to_string(directory.join(CONTEXT_ASSET)).expect("context");
        assert!(context.contains(&old), "the context records {asset}");
        let context = context.replace(&old, &digest_hex(bytes));
        fs::write(directory.join(CONTEXT_ASSET), &context).expect("context");
        let signed = context_statement_bytes(&digest_hex(context.as_bytes())).expect("statement");
        fs::write(directory.join(CONTEXT_SIGNATURE_ASSET), signed).expect("context signature");
    }

    #[test]
    #[trace("FR-099-AC-14")]
    fn a_release_with_a_bad_manifest_signature_or_an_unsatisfied_receipt_is_refused() {
        let workspace = tempfile::tempdir().expect("temporary release workspace");
        let output = sealed_release(workspace.path(), "v1.0.0", "commit-one");
        assert!(check_unchanged(&output).is_ok());
        reseal(&output, MANIFEST_SIGNATURE_ASSET, b"not the signature");
        assert_eq!(
            check_unchanged(&output).err(),
            Some("assurance_package_trust_policy_invalid")
        );

        let workspace = tempfile::tempdir().expect("temporary release workspace");
        let output = sealed_release(workspace.path(), "v1.0.0", "commit-one");
        let receipt = fs::read(output.join(RECEIPT_ASSET)).expect("receipt");
        let mut receipt: Value = serde_json::from_slice(&receipt).expect("receipt JSON");
        assert_eq!(receipt["current"], "satisfied");
        receipt["current"] =
            serde_json::to_value(VerificationOutcome::NegativeOrIncomplete).expect("outcome");
        let required = receipt["requiredCheckIds"][0].clone();
        for check in receipt["checks"].as_array_mut().expect("checks") {
            if check["checkId"] == required {
                check["state"] = json!("incomplete");
                check["code"] = json!("verification_unavailable");
            }
        }
        let unsatisfied = serde_json::to_vec_pretty(&receipt).expect("receipt bytes");
        reseal(&output, RECEIPT_ASSET, &unsatisfied);
        assert_eq!(
            check_unchanged(&output).err(),
            Some("assurance_package_expected_identity_mismatch")
        );
    }

    #[test]
    #[trace("FR-099-AC-5")]
    fn a_statement_without_the_run_claims_asked_for_is_not_satisfied() {
        let flags = ProducerVerificationFlags {
            unavailable: true,
            ..ProducerVerificationFlags::default()
        };
        let (state, code, _) = classify_producer_statements(&flags, true, 1);
        assert_eq!(state, CheckState::Unavailable);
        assert_eq!(code, VerificationCheckCode::VerificationUnavailable);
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
        let request = SignedStatement {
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
            &[ProducerStatement::from(&request)],
            &["release-provenance".to_owned()],
            &AcceptingVerifier,
        )
        .expect("statement check");
        assert_eq!(checked.state, CheckState::Satisfied);

        let omitted = verify_producer_statements(
            directory.path(),
            &members,
            &[ProducerStatement::from(&request)],
            &["release-provenance".to_owned(), "test-result".to_owned()],
            &AcceptingVerifier,
        )
        .expect("omission result");
        assert_eq!(omitted.state, CheckState::Incomplete);

        let wrong_subject = SignedStatement {
            expected_subject: "d".repeat(64),
            ..request
        };
        let mismatch = verify_producer_statements(
            directory.path(),
            &members,
            &[ProducerStatement::from(&wrong_subject)],
            &["release-provenance".to_owned()],
            &AcceptingVerifier,
        )
        .expect("subject mismatch result");
        assert_eq!(mismatch.state, CheckState::Invalid);
    }

    /// Accepts every signature and reports the run its certificate claims.
    struct ClaimingVerifier {
        revision: String,
        invocation_uri: String,
    }

    impl BundleVerifier for ClaimingVerifier {
        fn verify(
            &self,
            _payload: &[u8],
            _bundle_json: &str,
            _policy: &WorkflowIdentityPolicy,
        ) -> Result<(), VerificationFailure> {
            Ok(())
        }

        fn verify_with_run_claims(
            &self,
            _payload: &[u8],
            _bundle_json: &str,
            _policy: &WorkflowIdentityPolicy,
        ) -> Result<Option<AuthenticatedRunClaims>, VerificationFailure> {
            Ok(Some(AuthenticatedRunClaims {
                source_repository_digest: Some(self.revision.clone()),
                run_invocation_uri: Some(self.invocation_uri.clone()),
                ..AuthenticatedRunClaims::default()
            }))
        }
    }

    const PROVENANCE: &str = "https://slsa.dev/provenance/v1";
    const RUN_URI: &str = "https://git.example.test/example/widget/actions/runs/41/attempts/2";

    fn software_subject(id: &str, artifact_name: &str) -> ExpectedSoftwareSubject {
        ExpectedSoftwareSubject {
            subject_id: id.to_owned(),
            name: "widget".to_owned(),
            version: "1.2.3".to_owned(),
            source_revision: None,
            artifact_name: artifact_name.to_owned(),
            digest: String::new(),
        }
    }

    fn bound_statement(ids: &[&str]) -> VerifyStatement {
        VerifyStatement {
            id: "build".to_owned(),
            payload_path: "statement.json".to_owned(),
            bundle_path: "bundle.json".to_owned(),
            predicate_type: PROVENANCE.to_owned(),
            subject: StatementSubject::SoftwareSubjects(
                ids.iter().map(|id| (*id).to_owned()).collect(),
            ),
            expected_source_revision: None,
            expected_run_invocation_uri: None,
            signer: SignerPolicy {
                repository: "example/widget".to_owned(),
                workflow_path: ".github/workflows/build.yml".to_owned(),
                references: vec!["refs/tags/v1.2.3".to_owned()],
                issuer: "https://token.actions.githubusercontent.com".to_owned(),
                transparency: Transparency::PublicLog,
            },
        }
    }

    /// A policy as committed: it names the subjects and holds no digest.
    fn bound_policy() -> VerifyPayload {
        VerifyPayload {
            expected_package_id: String::new(),
            expected_manifest_sha256: String::new(),
            expected_evidence_set_sha256: String::new(),
            evidence_set_path: "evidence/set.json".to_owned(),
            trusted_root_path: PathBuf::from("trusted-root.json"),
            signer: SignerPolicy {
                repository: RELEASE_SIGNER_REPOSITORY.to_owned(),
                workflow_path: RELEASE_SIGNER_WORKFLOW.to_owned(),
                references: vec!["refs/tags/v1.2.3".to_owned()],
                issuer: "https://token.actions.githubusercontent.com".to_owned(),
                transparency: Transparency::TimestampOnly,
            },
            expected_subjects: vec![
                software_subject("linux", "widget-linux.tar.gz"),
                software_subject("macos", "widget-macos.tar.gz"),
            ],
            signed_statements: vec![bound_statement(&["linux", "macos"])],
            required_statement_ids: vec!["build".to_owned()],
        }
    }

    fn handoff_manifest(archives: &[(&str, &str)]) -> PackageManifest {
        serde_json::from_value(json!({
            "protocol": "engineering-assurance.package-manifest/v1", "version": 1,
            "packageId": "widget-1", "evidenceSetDigest": "b".repeat(64),
            "members": archives.iter().map(|(path, digest)| json!({
                "path": path, "kind": "software_archive", "byteLength": 1, "digest": digest
            })).collect::<Vec<_>>(),
            "manifestPath": "manifest.json",
            "detachedSignaturePath": "attestations/package-manifest.sigstore.json",
            "attempt": {
                "protocol": "engineering-assurance.verification-attempt/v1", "version": 1,
                "attemptId": "attempt-1", "packageId": "widget-1", "kind": "initial",
                "predecessor": null, "reason": null, "actor": "producer",
                "occurredAt": "2026-12-06T00:00:00Z", "predecessorReceipt": null
            }
        }))
        .expect("manifest")
    }

    /// Check one producer statement naming `digests` against resolved statements.
    fn check_statement(
        statements: &[ProducerStatement<'_>],
        predicate_type: &str,
        digests: &[&str],
        verifier: &dyn BundleVerifier,
    ) -> CheckState {
        let directory = tempfile::tempdir().expect("package root");
        let payload = serde_json::to_vec(&json!({
            "_type": engineering_assurance::attestation_signing::STATEMENT_V1_TYPE,
            "subject": digests.iter().map(|digest| json!({
                "name": "unrelated-name", "digest": {"sha256": digest}
            })).collect::<Vec<_>>(),
            "predicateType": predicate_type,
            "predicate": {}
        }))
        .expect("statement JSON");
        fs::write(directory.path().join("statement.json"), &payload).expect("statement");
        fs::write(directory.path().join("bundle.json"), b"bundle").expect("bundle");
        let member = |path: &str, kind, bytes: &[u8]| PackageMember {
            path: path.to_owned(),
            kind,
            byte_length: bytes.len() as u64,
            digest: Sha256Digest::parse(digest_hex(bytes)).expect("digest"),
        };
        let members = [
            member("statement.json", PackageMemberKind::Attestation, &payload),
            member("bundle.json", PackageMemberKind::OriginalBundle, b"bundle"),
        ];
        verify_producer_statements(
            directory.path(),
            &members,
            statements,
            &["build".to_owned()],
            verifier,
        )
        .expect("statement check")
        .state
    }

    #[test]
    #[trace("FR-099-AC-20")]
    fn a_binding_written_before_the_build_takes_the_computed_release_digests() {
        let mut policy = bound_policy();

        // The artifacts come into being after the policy: their bytes carry a
        // value that did not exist when it was written.
        let release = tempfile::tempdir().expect("release artifacts");
        let built = format!("{:?}", std::time::SystemTime::now());
        for name in [
            "widget-linux.tar.gz",
            "widget-macos.tar.gz",
            "checksums.txt",
        ] {
            fs::write(release.path().join(name), format!("{name} {built}")).expect("artifact");
        }
        let listing = tempfile::tempdir().expect("subject list");
        let listing = listing.path().join("subjects.json");
        crate::release_input_host::artifact_subjects(
            &serde_json::to_vec(&json!({
                "protocol": "engineering-assurance.artifact-subjects-request/v1",
                "directory": release.path(), "output_path": listing
            }))
            .expect("request"),
        )
        .expect("computed subjects");
        let subjects: Vec<ArtifactSubject> = read_typed(&listing).expect("subjects");
        let digest =
            |name: &str| digest_hex(&fs::read(release.path().join(name)).expect("artifact bytes"));
        let (linux, macos, extra) = (
            digest("widget-linux.tar.gz"),
            digest("widget-macos.tar.gz"),
            digest("checksums.txt"),
        );

        // A producer handoff that declares another digest is refused.
        let declared = "d".repeat(64);
        assert!(
            fill_release_values(
                &mut policy.clone(),
                &handoff_manifest(&[
                    ("widget-linux.tar.gz", &declared),
                    ("widget-macos.tar.gz", &macos),
                ]),
                &subjects,
                "c0ffee",
                RUN_URI,
            )
            .is_err()
        );

        fill_release_values(
            &mut policy,
            &handoff_manifest(&[
                ("widget-linux.tar.gz", &linux),
                ("widget-macos.tar.gz", &macos),
            ]),
            &subjects,
            "c0ffee",
            RUN_URI,
        )
        .expect("release values");
        let statements =
            resolve_statement_subjects(&policy.signed_statements, &policy.expected_subjects)
                .expect("resolved bindings");
        let signed_by = |revision: &str, invocation_uri: &str| ClaimingVerifier {
            revision: revision.to_owned(),
            invocation_uri: invocation_uri.to_owned(),
        };
        let this_run = signed_by("c0ffee", RUN_URI);
        let check = |predicate: &str, digests: &[&str], verifier: &ClaimingVerifier| {
            check_statement(&statements, predicate, digests, verifier)
        };

        assert_eq!(
            check(PROVENANCE, &[&extra, &macos, &linux], &this_run),
            CheckState::Satisfied
        );
        for missing_one in [[&linux, &extra], [&macos, &extra]] {
            assert_eq!(
                check(PROVENANCE, &missing_one.map(String::as_str), &this_run),
                CheckState::Invalid
            );
        }
        assert_eq!(
            check("https://cyclonedx.org/bom", &[&linux, &macos], &this_run),
            CheckState::Invalid
        );
        let earlier_attempt = RUN_URI.replace("attempts/2", "attempts/1");
        for other in [
            signed_by("c0ffee", &earlier_attempt),
            signed_by("decade", RUN_URI),
        ] {
            assert_eq!(
                check(PROVENANCE, &[&linux, &macos], &other),
                CheckState::Invalid
            );
        }
    }

    /// Policies whose statement subjects cannot be resolved.
    fn unresolvable_policies() -> Vec<(&'static str, VerifyPayload)> {
        let with = |change: &dyn Fn(&mut VerifyPayload)| {
            let mut policy = bound_policy();
            change(&mut policy);
            policy
        };
        let fixed = |value: &str| {
            StatementSubject::Fixed(
                engineering_assurance::assurance_package::request::FixedSubject {
                    kind: SignedSubjectKind::Sha256,
                    value: value.to_owned(),
                },
            )
        };
        vec![
            (
                "empty predicate type",
                with(&|policy| policy.signed_statements[0].predicate_type = " ".to_owned()),
            ),
            (
                "empty fixed value",
                with(&|policy| policy.signed_statements[0].subject = fixed("")),
            ),
            (
                "empty list",
                with(&|policy| policy.signed_statements = vec![bound_statement(&[])]),
            ),
            (
                "repeated id",
                with(&|policy| {
                    policy.signed_statements = vec![bound_statement(&["linux", "linux"])];
                }),
            ),
            (
                "missing subject",
                with(&|policy| policy.signed_statements = vec![bound_statement(&["windows"])]),
            ),
            (
                "subject id used twice",
                with(&|policy| policy.expected_subjects[1].subject_id = "linux".to_owned()),
            ),
            (
                "artifact name used twice",
                with(&|policy| {
                    policy.expected_subjects[1].artifact_name = "widget-linux.tar.gz".to_owned();
                }),
            ),
        ]
    }

    #[test]
    #[trace("FR-099-AC-21")]
    fn release_seal_and_verify_refuse_an_unresolvable_binding_before_anything_is_signed() {
        let valid = bound_policy();
        assert!(
            resolve_statement_subjects(&valid.signed_statements, &valid.expected_subjects)
                .is_some()
        );
        for (name, policy) in unresolvable_policies() {
            assert!(
                resolve_statement_subjects(&policy.signed_statements, &policy.expected_subjects)
                    .is_none(),
                "{name}"
            );
            let workspace = tempfile::tempdir().expect("workspace");
            let root = workspace.path();
            let package = root.join("package");
            fs::create_dir_all(&package).expect("package");
            let manifest = handoff_manifest(&[("widget-linux.tar.gz", &"a".repeat(64))]);
            let prepared = root.join("prepare-result.json");
            fs::write(
                &prepared,
                serde_json::to_vec(&PrepareResultLine {
                    protocol: RESULT_PROTOCOL.to_owned(),
                    package_id: manifest.package_id.clone(),
                    evidence_set_sha256: "b".repeat(64),
                    manifest,
                })
                .expect("encode"),
            )
            .expect("prepare result");
            let policy_path = root.join("policy.json");
            let policy_bytes =
                serde_json::to_vec(&VerifyRequest::new(package.clone(), policy.clone()))
                    .expect("encode");
            fs::write(&policy_path, &policy_bytes).expect("policy");

            let refused = seal_release_handoff(&ReleaseHandoffRequest {
                package_root: &package,
                prepare_result_path: &prepared,
                policy_path: &policy_path,
                trusted_root_path: &root.join("trusted-root.json"),
                release_subjects_path: &root.join("subjects.json"),
                release_repository: "example/widget",
                github_server_url: "https://git.example.test",
                release_tag: "v1.2.3",
                tooling_tag: "v1.2.3",
                release_commit: "c0ffee",
                run_id: "41",
                run_attempt: "1",
                expected_policy_sha256: &digest_hex(&policy_bytes),
                output_dir: &root.join("out"),
            })
            .expect_err(name);

            assert_eq!(
                refused.code(),
                "assurance_package_trust_policy_invalid",
                "{name}"
            );
            assert_eq!(
                fs::read_dir(&package).expect("package").count(),
                0,
                "{name}"
            );

            // The same binding is a bad request to `verify`, once its run pins
            // are present.
            let mut pinned = policy;
            for statement in &mut pinned.signed_statements {
                statement.expected_source_revision = Some("c0ffee".to_owned());
                statement.expected_run_invocation_uri = Some(RUN_URI.to_owned());
            }
            assert_eq!(
                verify_package(&package, &pinned).expect_err(name).code(),
                "assurance_package_request_invalid",
                "{name}"
            );
        }
    }

    /// Accepts every signature and reports one source repository visibility.
    struct VisibilityVerifier(Option<&'static str>);

    impl BundleVerifier for VisibilityVerifier {
        fn verify(
            &self,
            _payload: &[u8],
            _bundle_json: &str,
            _policy: &WorkflowIdentityPolicy,
        ) -> Result<(), VerificationFailure> {
            Ok(())
        }

        fn verify_with_run_claims(
            &self,
            _payload: &[u8],
            _bundle_json: &str,
            _policy: &WorkflowIdentityPolicy,
        ) -> Result<Option<AuthenticatedRunClaims>, VerificationFailure> {
            Ok(Some(AuthenticatedRunClaims {
                source_repository_visibility_at_signing: self.0.map(str::to_owned),
                ..AuthenticatedRunClaims::default()
            }))
        }
    }

    #[test]
    #[trace("FR-099-AC-24")]
    fn a_public_repository_producer_statement_needs_the_public_log() {
        let digest = "c".repeat(64);
        let statement = |transparency| {
            let mut statement = bound_statement(&["linux"]);
            statement.signer.transparency = transparency;
            statement
        };
        let subjects = [ExpectedSoftwareSubject {
            digest: digest.clone(),
            ..software_subject("linux", "widget-linux.tar.gz")
        }];
        let state = |transparency, verifier: &dyn BundleVerifier| {
            let statements = [statement(transparency)];
            let resolved = resolve_statement_subjects(&statements, &subjects).expect("resolved");
            check_statement(&resolved, PROVENANCE, &[&digest], verifier)
        };

        assert_eq!(
            state(
                Transparency::TimestampOnly,
                &VisibilityVerifier(Some("public"))
            ),
            CheckState::Failed
        );
        assert_eq!(
            state(Transparency::PublicLog, &VisibilityVerifier(Some("public"))),
            CheckState::Satisfied
        );
        for claim in [Some("private"), Some("internal"), None] {
            assert_eq!(
                state(Transparency::TimestampOnly, &VisibilityVerifier(claim)),
                CheckState::Satisfied,
                "{claim:?}"
            );
        }
        // A verifier that exposes no claims has none to constrain.
        assert_eq!(
            state(Transparency::TimestampOnly, &AcceptingVerifier),
            CheckState::Satisfied
        );
    }
}

#[cfg(test)]
mod child_reason_tests {
    use ix_trace_rs::trace;

    use super::*;
    use crate::process_host::{failing_program, take_reports};

    #[trace("FR-120-AC-4")]
    #[test]
    fn a_failed_report_renderer_shows_its_reason() {
        let directory = tempfile::tempdir().expect("directory");
        take_reports();
        let program = failing_program(directory.path());
        let request = directory.path().join("request.json");
        assert!(run_report_renderer(&program, &request, directory.path()).is_err());
        let reports = take_reports();
        assert!(reports.contains("stand-in-program-reason"), "{reports}");
    }
}
