// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! The assets of a sealed release and what verifying them returns (FR-099).
//!
//! `release-seal` writes these assets and `verify-release` reads them. The
//! [`ReleaseContext`] binds the exact bytes of the other assets, and its
//! signature is the sixth asset. This module reads no files and checks no
//! signature.

use ix_trace_rs::implements;
use serde::{Deserialize, Serialize};

use super::request::{MAX_REQUEST_BYTES, RequestError};

/// Release-context protocol discriminator.
pub const RELEASE_CONTEXT_PROTOCOL: &str = "engineering-assurance.release-package-binding/v2";
/// Release-verify result protocol discriminator.
pub const RELEASE_VERIFY_RESULT_PROTOCOL: &str =
    "engineering-assurance.assurance-package-release-verify-result/v1";

/// Archive of the sealed package.
pub const ARCHIVE_ASSET: &str = "release-assurance-package.tar.gz";
/// Canonical package manifest.
pub const MANIFEST_ASSET: &str = "manifest.json";
/// Detached signature of the package manifest.
pub const MANIFEST_SIGNATURE_ASSET: &str = "package-manifest.sigstore.json";
/// Verification receipt of the sealed package.
pub const RECEIPT_ASSET: &str = "verification-receipt.json";
/// The release context.
pub const CONTEXT_ASSET: &str = "release-context.json";
/// Signature of the release context.
pub const CONTEXT_SIGNATURE_ASSET: &str = "release-context.sigstore.json";

/// What one release run sealed.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReleaseContext {
    /// Must equal [`RELEASE_CONTEXT_PROTOCOL`].
    pub protocol: String,
    /// Releasing repository as `owner/name`.
    pub repository: String,
    /// Release tag.
    pub tag: String,
    /// Released commit.
    pub commit: String,
    /// Release workflow run.
    pub run_id: String,
    /// Attempt of that run.
    pub run_attempt: String,
    /// Engineering Assurance tag whose tooling sealed the release.
    pub tooling_tag: String,
    /// Sealed package identity.
    pub package_id: String,
    /// SHA-256 of the [`MANIFEST_ASSET`] bytes.
    pub manifest_sha256: String,
    /// SHA-256 of the [`MANIFEST_SIGNATURE_ASSET`] bytes.
    pub manifest_signature_sha256: String,
    /// SHA-256 of the [`RECEIPT_ASSET`] bytes.
    pub receipt_sha256: String,
    /// SHA-256 of the [`ARCHIVE_ASSET`] bytes.
    pub archive_sha256: String,
    /// SHA-256 of the protected verify policy.
    pub policy_sha256: String,
}

/// Printed by `verify-release` when every check holds.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ReleaseVerifyResult {
    /// Must equal [`RELEASE_VERIFY_RESULT_PROTOCOL`].
    pub protocol: String,
    /// The authenticated release context.
    pub context: ReleaseContext,
    /// Run invocation URI claimed by the signing certificate.
    pub run_invocation_uri: String,
    /// Build configuration URI claimed by the signing certificate.
    pub build_config_uri: String,
    /// Repository identifier claimed by the signing certificate, if any.
    pub repository_id: Option<String>,
    /// Repository owner identifier claimed by the certificate, if any.
    pub repository_owner_id: Option<String>,
}

/// Decodes a release context of the declared protocol. This authenticates
/// nothing.
///
/// # Errors
///
/// Returns the [`RequestError`] that names why the bytes were refused.
#[implements("FR-099-AC-14")]
pub fn decode_release_context(bytes: &[u8]) -> Result<ReleaseContext, RequestError> {
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > MAX_REQUEST_BYTES {
        return Err(RequestError::TooLarge);
    }
    let context: ReleaseContext =
        serde_json::from_slice(bytes).map_err(|_| RequestError::Malformed)?;
    if context.protocol != RELEASE_CONTEXT_PROTOCOL {
        return Err(RequestError::VersionUnsupported);
    }
    Ok(context)
}
