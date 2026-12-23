// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Closed platform selection for release tools (FR-111).

use std::io;

use ix_trace_rs::implements;
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Repository path of the reviewed release-tool registry document.
pub const REGISTRY_PATH: &str = "spec/release-tool-downloads.json";
const REGISTRY_JSON: &str = include_str!("../spec/release-tool-downloads.json");
const REGISTRY_PROTOCOL: &str = "engineering-assurance.release-tool-download-registry/v1";
const LINUX_URL: &str = concat!(
    "https:",
    "//github.com/anchore/syft/releases/download/v1.58.0/syft_1.58.0_linux_amd64.tar.gz"
);
const WINDOWS_URL: &str = concat!(
    "https:",
    "//github.com/anchore/syft/releases/download/v1.58.0/syft_1.58.0_windows_amd64.zip"
);
const MACOS_ARM64_URL: &str = concat!(
    "https:",
    "//github.com/anchore/syft/releases/download/v1.58.0/syft_1.58.0_darwin_arm64.tar.gz"
);
const MACOS_X86_64_URL: &str = concat!(
    "https:",
    "//github.com/anchore/syft/releases/download/v1.58.0/syft_1.58.0_darwin_amd64.tar.gz"
);
const LINUX_SHA256: &str = "8bf6b1b9f1cd0b9eaca595f8f4b45f5d2815850a5b0f78d31fac0023772d24e8";
const WINDOWS_SHA256: &str = "ded1dc54ffa38b527ec49d075ae3725ed1b772582c0388a848cfdaebbae73d5f";

const MACOS_ARM64_SHA256: &str = "24818be31c9473ad791e80802412e0942da8a2747facb53432b0c3053a699053";
const MACOS_X86_64_SHA256: &str =
    "2c9a9b71cc4437e3cf32a4f1ff05867cb4afc8a8f7fa93ee1dc4dcd6de632cc4";
/// The repository file that uses the Linux and Windows entries.
const WORKFLOW_CONSUMER: &str = ".github/workflows/release-attestation.yml";
/// The repository file that uses the macOS entries: no workflow runs on a Mac,
/// so only the installer does.
const INSTALLER_CONSUMER: &str = "src/release_tool_host.rs";

/// A validated release-tool registry entry.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ReleaseToolEntry {
    /// Stable registry identifier.
    pub id: String,
    /// Runner operating-system name.
    pub os: String,
    /// Runner architecture name.
    pub architecture: String,
    /// Release repository in `owner/name` form.
    pub source_repository: String,
    /// Upstream tool version.
    pub version: String,
    /// Upstream release tag.
    pub release_tag: String,
    /// Exact archive asset name.
    pub asset_name: String,
    /// Exact HTTPS asset URL.
    pub source_url: String,
    /// Expected SHA-256 digest of the archive bytes.
    pub artifact_sha256: String,
    /// Exact executable member extracted from the archive.
    pub archive_member: String,
    /// SPDX license identifier.
    pub license: String,
    /// Organization that owns the release asset.
    pub rights_owner: String,
    /// Repository path consuming this entry.
    pub consumer_path: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Registry {
    protocol: String,
    entries: Vec<ReleaseToolEntry>,
}

/// Registry, tuple, digest, or extraction failure.
#[derive(Debug, Error)]
pub enum ReleaseToolError {
    /// The registry is malformed, duplicated, unsupported, or changed.
    #[error("release tool registry is invalid")]
    InvalidRegistry,
    /// The runner operating system and architecture are not supported.
    #[error("no release tool is pinned for this operating system and architecture")]
    UnsupportedTuple,
    /// Downloaded archive bytes differ from the pinned registry digest.
    #[error("release tool archive digest does not match the pinned registry")]
    DigestMismatch,
    /// The archive is invalid or lacks the exact expected executable member.
    #[error("release tool archive is invalid or does not contain the expected member")]
    InvalidArchive,
    /// A filesystem operation failed while reading or extracting an archive.
    #[error("release tool filesystem operation failed")]
    Io(#[from] io::Error),
}

/// Validate the reviewed release tool registry as a closed, exact document.
///
/// # Errors
///
/// Returns an error if the registry is malformed, duplicated or differs from the reviewed entries.
#[implements("FR-111-AC-1")]
pub fn validate_release_tool_registry(bytes: &[u8]) -> Result<(), ReleaseToolError> {
    let registry: Registry =
        serde_json::from_slice(bytes).map_err(|_| ReleaseToolError::InvalidRegistry)?;
    if registry.protocol != REGISTRY_PROTOCOL || registry.entries.len() != 4 {
        return Err(ReleaseToolError::InvalidRegistry);
    }
    let mut tuples = std::collections::BTreeSet::new();
    let mut ids = std::collections::BTreeSet::new();
    for entry in &registry.entries {
        if !tuples.insert((entry.os.as_str(), entry.architecture.as_str()))
            || !ids.insert(entry.id.as_str())
        {
            return Err(ReleaseToolError::InvalidRegistry);
        }
    }
    let expected = [
        expected_entry(
            ("linux", "x86_64"),
            "syft_1.58.0_linux_amd64.tar.gz",
            LINUX_URL,
            LINUX_SHA256,
            WORKFLOW_CONSUMER,
        ),
        expected_entry(
            ("windows", "x86_64"),
            "syft_1.58.0_windows_amd64.zip",
            WINDOWS_URL,
            WINDOWS_SHA256,
            WORKFLOW_CONSUMER,
        ),
        expected_entry(
            ("macos", "aarch64"),
            "syft_1.58.0_darwin_arm64.tar.gz",
            MACOS_ARM64_URL,
            MACOS_ARM64_SHA256,
            INSTALLER_CONSUMER,
        ),
        expected_entry(
            ("macos", "x86_64"),
            "syft_1.58.0_darwin_amd64.tar.gz",
            MACOS_X86_64_URL,
            MACOS_X86_64_SHA256,
            INSTALLER_CONSUMER,
        ),
    ];
    if !expected
        .iter()
        .all(|entry| registry.entries.contains(entry))
    {
        return Err(ReleaseToolError::InvalidRegistry);
    }
    Ok(())
}

/// Resolve exactly one reviewed release tool for a runner tuple.
///
/// # Errors
///
/// Returns an error if the registry is invalid or the runner tuple is unsupported.
#[implements("FR-111-AC-1", "FR-111-AC-2", "FR-119-AC-2")]
pub fn resolve_release_tool(
    os: &str,
    architecture: &str,
) -> Result<ReleaseToolEntry, ReleaseToolError> {
    validate_release_tool_registry(REGISTRY_JSON.as_bytes())?;
    let registry: Registry =
        serde_json::from_str(REGISTRY_JSON).map_err(|_| ReleaseToolError::InvalidRegistry)?;
    registry
        .entries
        .into_iter()
        .find(|entry| entry.os == os && entry.architecture == architecture)
        .ok_or(ReleaseToolError::UnsupportedTuple)
}

fn expected_entry(
    (os, architecture): (&str, &str),
    asset_name: &str,
    source_url: &str,
    artifact_sha256: &str,
    consumer_path: &str,
) -> ReleaseToolEntry {
    let archive_member = if os == "windows" { "syft.exe" } else { "syft" };
    ReleaseToolEntry {
        id: format!("syft-{os}-{architecture}"),
        os: os.to_owned(),
        architecture: architecture.to_owned(),
        source_repository: "anchore/syft".to_owned(),
        version: "1.58.0".to_owned(),
        release_tag: "v1.58.0".to_owned(),
        asset_name: asset_name.to_owned(),
        source_url: source_url.to_owned(),
        artifact_sha256: artifact_sha256.to_owned(),
        archive_member: archive_member.to_owned(),
        license: "Apache-2.0".to_owned(),
        rights_owner: "Anchore".to_owned(),
        consumer_path: consumer_path.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ix_trace_rs::trace;

    #[test]
    #[trace("FR-111-AC-1", "FR-119-AC-2")]
    fn registry_is_closed_exact_and_covers_only_the_reviewed_platforms() {
        assert!(validate_release_tool_registry(REGISTRY_JSON.as_bytes()).is_ok());
        assert_eq!(
            resolve_release_tool("linux", "x86_64").unwrap().id,
            "syft-linux-x86_64"
        );
        assert_eq!(
            resolve_release_tool("windows", "x86_64").unwrap().id,
            "syft-windows-x86_64"
        );
        for (architecture, asset, digest) in [
            (
                "aarch64",
                "syft_1.58.0_darwin_arm64.tar.gz",
                "24818be31c9473ad791e80802412e0942da8a2747facb53432b0c3053a699053",
            ),
            (
                "x86_64",
                "syft_1.58.0_darwin_amd64.tar.gz",
                "2c9a9b71cc4437e3cf32a4f1ff05867cb4afc8a8f7fa93ee1dc4dcd6de632cc4",
            ),
        ] {
            let entry = resolve_release_tool("macos", architecture).unwrap();
            assert_eq!(entry.asset_name, asset);
            assert_eq!(entry.artifact_sha256, digest);
            assert_eq!(entry.archive_member, "syft");
        }
        assert!(matches!(
            resolve_release_tool("linux", "aarch64"),
            Err(ReleaseToolError::UnsupportedTuple)
        ));
        for (old, changed) in [
            ("1.58.0", "1.58.1"),
            ("v1.58.0", "v1.58.1"),
            ("x86_64", "arm64"),
            ("syft_1.58.0_linux_amd64.tar.gz", "syft_changed.tar.gz"),
            (
                concat!(
                    "https:",
                    "//github.com/anchore/syft/releases/download/v1.58.0/syft_1.58.0_linux_amd64.tar.gz"
                ),
                "https://example.invalid/changed",
            ),
            (
                "8bf6b1b9f1cd0b9eaca595f8f4b45f5d2815850a5b0f78d31fac0023772d24e8",
                "a",
            ),
            (
                "\"archive_member\": \"syft.exe\"",
                "\"archive_member\": \"changed.exe\"",
            ),
            ("Apache-2.0", "MIT"),
            ("Anchore", "Other"),
            ("release-attestation.yml", "other.yml"),
        ] {
            let changed = REGISTRY_JSON.replacen(old, changed, 1);
            assert!(validate_release_tool_registry(changed.as_bytes()).is_err());
        }
        let mut duplicate: serde_json::Value = serde_json::from_str(REGISTRY_JSON).unwrap();
        duplicate["entries"][1]["os"] = serde_json::json!("linux");
        assert!(validate_release_tool_registry(&serde_json::to_vec(&duplicate).unwrap()).is_err());
    }
}
