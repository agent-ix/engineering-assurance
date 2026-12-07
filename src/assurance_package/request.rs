// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! The requests a producer or consumer writes for `assurance-package` (FR-099).
//!
//! A release producer writes a [`PrepareRequest`]. A repository writes a
//! [`VerifyRequest`] to state what it expects of a sealed package, including as
//! the file named by the release workflow's `assurance_package_policy_path`.
//! The command reads these same types. This module decodes shape, protocol and
//! version only: paths, digests and signer rules are checked by the command.
//!
//! Field names are part of the contract and differ by object. The request
//! envelope, [`VerifyPayload`] and [`SignerPolicy`] use `snake_case`.
//! [`PreparePayload`], [`MemberDeclaration`], [`SignedStatement`],
//! [`VerifyStatement`], [`StatementSubject`], [`ExpectedSoftwareSubject`] and
//! [`VerificationAttempt`] use `camelCase`.
//! A [`ReleaseVerifyRequest`] is `snake_case` throughout.

use std::path::PathBuf;

use ix_trace_rs::implements;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use thiserror::Error;

use crate::release_assurance_contracts::{PackageMemberKind, VerificationAttempt};

/// Prepare-request protocol discriminator.
pub const PREPARE_REQUEST_PROTOCOL: &str =
    "engineering-assurance.assurance-package-prepare-request/v1";
/// Verify-request protocol discriminator.
pub const VERIFY_REQUEST_PROTOCOL: &str =
    "engineering-assurance.assurance-package-verify-request/v2";
/// Schema version of a verify request.
pub const VERIFY_REQUEST_VERSION: u32 = 2;
/// Release-verify-request protocol discriminator.
pub const RELEASE_VERIFY_REQUEST_PROTOCOL: &str =
    "engineering-assurance.assurance-package-release-verify-request/v1";
/// Schema version of a prepare or release-verify request.
pub const REQUEST_VERSION: u32 = 1;
/// Maximum encoded size of one request.
pub const MAX_REQUEST_BYTES: u64 = 1_048_576;

/// Refusal to read bytes as an assurance-package request.
#[derive(Clone, Copy, Debug, Eq, Error, PartialEq)]
pub enum RequestError {
    /// The request exceeds [`MAX_REQUEST_BYTES`].
    #[error("assurance-package request exceeds its byte bound")]
    TooLarge,
    /// The bytes are not the closed request shape.
    #[error("assurance-package request is malformed")]
    Malformed,
    /// The protocol or version is not the one this type declares.
    #[error("assurance-package request protocol or version is unsupported")]
    VersionUnsupported,
}

/// The `operation` value of a [`PrepareRequest`].
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrepareOperation {
    /// Prepare a package handoff.
    Prepare,
}

/// The `operation` value of a [`VerifyRequest`].
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerifyOperation {
    /// Verify a sealed package.
    Verify,
}

/// Request read by `assurance-package prepare`.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrepareRequest {
    /// Must equal [`PREPARE_REQUEST_PROTOCOL`].
    pub protocol: String,
    /// Must equal [`REQUEST_VERSION`].
    pub version: u32,
    /// Always `prepare`.
    pub operation: PrepareOperation,
    /// Absolute, symlink-free directory holding the package members.
    pub package_root: PathBuf,
    /// What to check and render.
    pub prepare: PreparePayload,
}

impl PrepareRequest {
    /// A request carrying the current protocol and version.
    #[implements("FR-099-AC-9")]
    #[must_use]
    pub fn new(package_root: PathBuf, prepare: PreparePayload) -> Self {
        Self {
            protocol: PREPARE_REQUEST_PROTOCOL.to_owned(),
            version: REQUEST_VERSION,
            operation: PrepareOperation::Prepare,
            package_root,
            prepare,
        }
    }
}

/// Request read by `assurance-package verify` and, as a protected policy file,
/// by `release-preflight` and `release-seal`.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VerifyRequest {
    /// Must equal [`VERIFY_REQUEST_PROTOCOL`].
    pub protocol: String,
    /// Must equal [`VERIFY_REQUEST_VERSION`].
    pub version: u32,
    /// Always `verify`.
    pub operation: VerifyOperation,
    /// Absolute directory holding the sealed package.
    pub package_root: PathBuf,
    /// The caller's expectations.
    pub verify: VerifyPayload,
}

impl VerifyRequest {
    /// A request carrying the current protocol and version.
    #[implements("FR-099-AC-9")]
    #[must_use]
    pub fn new(package_root: PathBuf, verify: VerifyPayload) -> Self {
        Self {
            protocol: VERIFY_REQUEST_PROTOCOL.to_owned(),
            version: VERIFY_REQUEST_VERSION,
            operation: VerifyOperation::Verify,
            package_root,
            verify,
        }
    }
}

/// The `operation` value of a [`ReleaseVerifyRequest`].
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReleaseVerifyOperation {
    /// Check the published assets of one release.
    VerifyRelease,
}

/// Request read by `assurance-package verify-release`.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReleaseVerifyRequest {
    /// Must equal [`RELEASE_VERIFY_REQUEST_PROTOCOL`].
    pub protocol: String,
    /// Must equal [`REQUEST_VERSION`].
    pub version: u32,
    /// Always `verify_release`.
    pub operation: ReleaseVerifyOperation,
    /// Absolute directory holding the downloaded release assets.
    pub release_dir: PathBuf,
    /// Sigstore trusted-root file.
    pub trusted_root_path: PathBuf,
    /// Identity that must have signed the manifest and the release context.
    pub signer: SignerPolicy,
    /// What the consumer independently expects of the release.
    pub expected: ExpectedRelease,
}

impl ReleaseVerifyRequest {
    /// A request carrying the current protocol and version.
    #[must_use]
    #[implements("FR-099-AC-15")]
    pub fn new(
        release_dir: PathBuf,
        trusted_root_path: PathBuf,
        signer: SignerPolicy,
        expected: ExpectedRelease,
    ) -> Self {
        Self {
            protocol: RELEASE_VERIFY_REQUEST_PROTOCOL.to_owned(),
            version: REQUEST_VERSION,
            operation: ReleaseVerifyOperation::VerifyRelease,
            release_dir,
            trusted_root_path,
            signer,
            expected,
        }
    }
}

/// The release a consumer means to check, from a source other than the assets.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExpectedRelease {
    /// Releasing repository as `owner/name`.
    pub repository: String,
    /// Release tag.
    pub tag: String,
    /// Commit the tag releases.
    pub commit: String,
    /// HTTPS origin of the server that ran the release.
    pub server_url: String,
    /// Pin on the release workflow run, together with `run_attempt`.
    #[serde(default)]
    pub run_id: Option<String>,
    /// Pin on the run attempt, together with `run_id`.
    #[serde(default)]
    pub run_attempt: Option<String>,
    /// Pin on the server's numeric repository identifier.
    #[serde(default)]
    pub repository_id: Option<String>,
    /// Pin on the SHA-256 of the protected verify policy.
    #[serde(default)]
    pub policy_sha256: Option<String>,
}

/// The `prepare` object of a [`PrepareRequest`].
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct PreparePayload {
    /// Package-relative path of the evidence-set manifest.
    pub evidence_set_path: String,
    /// Absolute path of the report renderer's request file.
    pub report_request_path: PathBuf,
    /// SHA-256 of that file, 64 lowercase hexadecimal characters.
    pub report_request_sha256: String,
    /// Absolute path of the installed report renderer.
    pub renderer_executable: PathBuf,
    /// SHA-256 of the renderer executable.
    pub renderer_sha256: String,
    /// Absolute path of the release checkout, which the renderer must be
    /// outside.
    pub release_checkout: PathBuf,
    /// Sigstore trusted-root file used to verify the signed statements.
    pub trusted_root_path: PathBuf,
    /// Original producer statements in the package.
    pub signed_statements: Vec<SignedStatement>,
    /// Identifiers that `signed_statements` must cover exactly.
    pub required_statement_ids: Vec<String>,
    /// Every file in the package after rendering.
    pub expected_members: Vec<MemberDeclaration>,
    /// The initial attempt entry of this package.
    pub attempt: VerificationAttempt,
}

/// One declared package file.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct MemberDeclaration {
    /// Package-relative path.
    pub path: String,
    /// Purpose of the file.
    pub kind: PackageMemberKind,
}

/// The `verify` object of a [`VerifyRequest`].
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VerifyPayload {
    /// Expected package identity.
    pub expected_package_id: String,
    /// Expected SHA-256 of the canonical package manifest.
    pub expected_manifest_sha256: String,
    /// Expected canonical evidence-set digest.
    pub expected_evidence_set_sha256: String,
    /// Package-relative path of the evidence-set manifest.
    pub evidence_set_path: String,
    /// Sigstore trusted-root file.
    pub trusted_root_path: PathBuf,
    /// Identity that must have signed the package manifest.
    pub signer: SignerPolicy,
    /// Every software subject the evidence set must name.
    pub expected_subjects: Vec<ExpectedSoftwareSubject>,
    /// Original producer statements to verify again.
    pub signed_statements: Vec<VerifyStatement>,
    /// Identifiers that `signed_statements` must cover exactly.
    pub required_statement_ids: Vec<String>,
}

/// One signed statement in the package and who must have signed it.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SignedStatement {
    /// Identifier, unique within the request.
    pub id: String,
    /// Package-relative path of the statement bytes.
    pub payload_path: String,
    /// Package-relative path of the Sigstore bundle.
    pub bundle_path: String,
    /// How the statement names its subject.
    pub subject_kind: SignedSubjectKind,
    /// The subject the statement must name.
    pub expected_subject: String,
    /// Source revision the signing certificate must claim, when set.
    #[serde(default)]
    pub expected_source_revision: Option<String>,
    /// Run invocation URI the signing certificate must claim, when set.
    #[serde(default)]
    pub expected_run_invocation_uri: Option<String>,
    /// Workflow identity that must have signed the statement.
    pub signer: SignerPolicy,
}

/// One signed statement a [`VerifyRequest`] expects, and who must have signed
/// it.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct VerifyStatement {
    /// Identifier, unique within the request.
    pub id: String,
    /// Package-relative path of the statement bytes.
    pub payload_path: String,
    /// Package-relative path of the Sigstore bundle.
    pub bundle_path: String,
    /// The in-toto `predicateType` the statement must carry.
    pub predicate_type: String,
    /// The subjects the statement must name.
    pub subject: StatementSubject,
    /// Source revision the signing certificate must claim. Required for a
    /// [`StatementSubject::SoftwareSubjects`] statement.
    #[serde(default)]
    pub expected_source_revision: Option<String>,
    /// Run invocation URI the signing certificate must claim. Required for a
    /// [`StatementSubject::SoftwareSubjects`] statement.
    #[serde(default)]
    pub expected_run_invocation_uri: Option<String>,
    /// Workflow identity that must have signed the statement.
    pub signer: SignerPolicy,
}

/// How a [`VerifyStatement`] states its expected subjects. Exactly one form is
/// written, as `{"fixed": {...}}` or `{"softwareSubjects": [...]}`.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StatementSubject {
    /// A subject known when the request is written.
    Fixed(FixedSubject),
    /// `subjectId` values of [`VerifyPayload::expected_subjects`]. The
    /// statement must name the SHA-256 digest of every one.
    SoftwareSubjects(Vec<String>),
}

/// A subject written into the request.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FixedSubject {
    /// How the statement names its subject.
    pub kind: SignedSubjectKind,
    /// The digest the statement must name.
    pub value: String,
}

/// Form of a statement subject.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SignedSubjectKind {
    /// A Git commit.
    Commit,
    /// A Git tree.
    Tree,
    /// A SHA-256 content digest.
    Sha256,
}

/// A workflow identity a signature must come from.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignerPolicy {
    /// Repository as `owner/name`.
    pub repository: String,
    /// Workflow file under `.github/workflows/`.
    pub workflow_path: String,
    /// Accepted `refs/heads/` or `refs/tags/` references.
    pub references: Vec<String>,
    /// Expected OIDC issuer.
    pub issuer: String,
    /// Required transparency evidence.
    pub transparency: Transparency,
}

/// Transparency evidence required of a signature.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Transparency {
    /// An entry in the public transparency log.
    PublicLog,
    /// A signed timestamp, without a public log entry.
    TimestampOnly,
}

/// One software subject the verifier expects.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ExpectedSoftwareSubject {
    /// Subject identifier in the evidence set.
    pub subject_id: String,
    /// Product or component name.
    pub name: String,
    /// Released version.
    pub version: String,
    /// Source revision recorded in the evidence set.
    pub source_revision: Option<String>,
    /// Released artifact file name.
    pub artifact_name: String,
    /// SHA-256 of the artifact bytes.
    pub digest: String,
}

/// Decodes a prepare request of the declared protocol and version.
///
/// # Errors
///
/// Returns the [`RequestError`] that names why the bytes were refused.
#[implements("FR-099-AC-9", "FR-099-AC-10")]
pub fn decode_prepare_request(bytes: &[u8]) -> Result<PrepareRequest, RequestError> {
    let request: PrepareRequest = decode(bytes)?;
    require_version(
        (&request.protocol, request.version),
        (PREPARE_REQUEST_PROTOCOL, REQUEST_VERSION),
    )?;
    Ok(request)
}

/// Decodes a verify request of the declared protocol and version.
///
/// # Errors
///
/// Returns the [`RequestError`] that names why the bytes were refused.
#[implements("FR-099-AC-9", "FR-099-AC-10")]
pub fn decode_verify_request(bytes: &[u8]) -> Result<VerifyRequest, RequestError> {
    let request: VerifyRequest = decode(bytes)?;
    require_version(
        (&request.protocol, request.version),
        (VERIFY_REQUEST_PROTOCOL, VERIFY_REQUEST_VERSION),
    )?;
    Ok(request)
}

/// Decodes a release-verify request of the declared protocol and version.
///
/// # Errors
///
/// Returns the [`RequestError`] that names why the bytes were refused. A run
/// id without a run attempt, or the reverse, is [`RequestError::Malformed`].
#[implements("FR-099-AC-15")]
pub fn decode_release_verify_request(bytes: &[u8]) -> Result<ReleaseVerifyRequest, RequestError> {
    let request: ReleaseVerifyRequest = decode(bytes)?;
    require_version(
        (&request.protocol, request.version),
        (RELEASE_VERIFY_REQUEST_PROTOCOL, REQUEST_VERSION),
    )?;
    if request.expected.run_id.is_some() != request.expected.run_attempt.is_some() {
        return Err(RequestError::Malformed);
    }
    Ok(request)
}

#[implements("FR-099-AC-10")]
fn decode<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, RequestError> {
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > MAX_REQUEST_BYTES {
        return Err(RequestError::TooLarge);
    }
    serde_json::from_slice(bytes).map_err(|_| RequestError::Malformed)
}

#[implements("FR-099-AC-10")]
fn require_version(declared: (&str, u32), expected: (&str, u32)) -> Result<(), RequestError> {
    if declared == expected {
        Ok(())
    } else {
        Err(RequestError::VersionUnsupported)
    }
}
