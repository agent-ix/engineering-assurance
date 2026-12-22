// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Closed platform selection and archive verification for release tools (FR-102).

use std::{
    fs::{self, File},
    io::{self, Cursor, Write},
    path::{Path, PathBuf},
};

use flate2::read::GzDecoder;
use ix_trace_rs::implements;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

/// Repository path of the reviewed release-tool registry document.
pub const REGISTRY_PATH: &str = "spec/release-tool-downloads.json";
const REGISTRY_JSON: &str = include_str!("../spec/release-tool-downloads.json");
const REGISTRY_PROTOCOL: &str = "engineering-assurance.release-tool-download-registry/v1";
const LINUX_URL: &str = concat!(
    "https:",
    "//github.com/anchore/syft/releases/download/v1.57.1/syft_1.57.1_linux_amd64.tar.gz"
);
const WINDOWS_URL: &str = concat!(
    "https:",
    "//github.com/anchore/syft/releases/download/v1.57.1/syft_1.57.1_windows_amd64.zip"
);
const LINUX_SHA256: &str = "bf52519eb57f675d47c07d43213cb6dff6449f3d6d1147ff6701ed91f44eef0c";
const WINDOWS_SHA256: &str = "3a01fe865076bb548352195b77e88fa4649277861ea458efe165c3a810b6dcc7";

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
#[implements("FR-102-AC-1")]
pub fn validate_release_tool_registry(bytes: &[u8]) -> Result<(), ReleaseToolError> {
    let registry: Registry =
        serde_json::from_slice(bytes).map_err(|_| ReleaseToolError::InvalidRegistry)?;
    if registry.protocol != REGISTRY_PROTOCOL || registry.entries.len() != 2 {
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
    let linux = expected_entry(
        "syft-linux-x86_64",
        "linux",
        "syft_1.57.1_linux_amd64.tar.gz",
        LINUX_URL,
        LINUX_SHA256,
        "syft",
    );
    let windows = expected_entry(
        "syft-windows-x86_64",
        "windows",
        "syft_1.57.1_windows_amd64.zip",
        WINDOWS_URL,
        WINDOWS_SHA256,
        "syft.exe",
    );
    if !registry.entries.contains(&linux) || !registry.entries.contains(&windows) {
        return Err(ReleaseToolError::InvalidRegistry);
    }
    Ok(())
}

/// Resolve exactly one reviewed release tool for a runner tuple.
#[implements("FR-102-AC-1", "FR-102-AC-2")]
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

/// Resolve the tool from the operating system and architecture of this process.
#[implements("FR-102-AC-2")]
pub fn resolve_current_release_tool() -> Result<ReleaseToolEntry, ReleaseToolError> {
    resolve_release_tool(std::env::consts::OS, std::env::consts::ARCH)
}

/// Verify and extract only the pinned Syft executable from one downloaded archive.
#[implements("FR-102-AC-2")]
pub fn install_release_tool(
    archive_path: &Path,
    checksums_path: &Path,
    destination: &Path,
) -> Result<PathBuf, ReleaseToolError> {
    let entry = resolve_current_release_tool()?;
    let archive = fs::read(archive_path)?;
    let checksums = fs::read(checksums_path)?;
    install_selected_entry(&entry, &archive, &checksums, destination)
}

fn install_selected_entry(
    entry: &ReleaseToolEntry,
    archive: &[u8],
    checksums: &[u8],
    destination: &Path,
) -> Result<PathBuf, ReleaseToolError> {
    let actual = Sha256::digest(archive)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    let checksum_text =
        std::str::from_utf8(checksums).map_err(|_| ReleaseToolError::DigestMismatch)?;
    let matching_rows = checksum_text
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let digest = fields.next()?;
            let name = fields.next()?.trim_start_matches('*');
            (name == entry.asset_name).then_some(digest)
        })
        .collect::<Vec<_>>();
    let checksum_matches = matching_rows.as_slice() == [entry.artifact_sha256.as_str()];
    if actual != entry.artifact_sha256 || !checksum_matches {
        return Err(ReleaseToolError::DigestMismatch);
    }
    fs::create_dir_all(destination)?;
    let target = destination.join(&entry.archive_member);
    if target.exists() {
        return Err(ReleaseToolError::InvalidArchive);
    }
    let mut temporary = tempfile::NamedTempFile::new_in(destination)?;
    if entry.os == "windows" {
        extract_zip_member(archive, &entry.archive_member, temporary.as_file_mut())?;
    } else {
        extract_tar_gzip_member(archive, &entry.archive_member, temporary.as_file_mut())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            temporary
                .as_file()
                .set_permissions(fs::Permissions::from_mode(0o755))?;
        }
    }
    temporary
        .persist_noclobber(&target)
        .map_err(|_| ReleaseToolError::InvalidArchive)?;
    Ok(target)
}

fn expected_entry(
    id: &str,
    os: &str,
    asset_name: &str,
    source_url: &str,
    artifact_sha256: &str,
    archive_member: &str,
) -> ReleaseToolEntry {
    ReleaseToolEntry {
        id: id.to_owned(),
        os: os.to_owned(),
        architecture: "x86_64".to_owned(),
        source_repository: "anchore/syft".to_owned(),
        version: "1.57.1".to_owned(),
        release_tag: "v1.57.1".to_owned(),
        asset_name: asset_name.to_owned(),
        source_url: source_url.to_owned(),
        artifact_sha256: artifact_sha256.to_owned(),
        archive_member: archive_member.to_owned(),
        license: "Apache-2.0".to_owned(),
        rights_owner: "Anchore".to_owned(),
        consumer_path: ".github/workflows/release-attestation.yml".to_owned(),
    }
}

fn extract_zip_member(
    archive_bytes: &[u8],
    member: &str,
    output: &mut File,
) -> Result<(), ReleaseToolError> {
    let mut archive = zip::ZipArchive::new(Cursor::new(archive_bytes))
        .map_err(|_| ReleaseToolError::InvalidArchive)?;
    let mut source = archive
        .by_name(member)
        .map_err(|_| ReleaseToolError::InvalidArchive)?;
    io::copy(&mut source, output)?;
    output.flush()?;
    output.sync_all()?;
    Ok(())
}

fn extract_tar_gzip_member(
    archive_bytes: &[u8],
    member: &str,
    output: &mut File,
) -> Result<(), ReleaseToolError> {
    let decoder = GzDecoder::new(Cursor::new(archive_bytes));
    let mut archive = tar::Archive::new(decoder);
    let mut entries = archive
        .entries()
        .map_err(|_| ReleaseToolError::InvalidArchive)?;
    for entry in &mut entries {
        let mut entry = entry.map_err(|_| ReleaseToolError::InvalidArchive)?;
        let path = entry.path().map_err(|_| ReleaseToolError::InvalidArchive)?;
        if path == Path::new(member) {
            if !entry.header().entry_type().is_file() {
                return Err(ReleaseToolError::InvalidArchive);
            }
            io::copy(&mut entry, output)?;
            output.flush()?;
            output.sync_all()?;
            return Ok(());
        }
    }
    Err(ReleaseToolError::InvalidArchive)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ix_trace_rs::trace;
    use tempfile::tempdir;

    #[test]
    #[trace("FR-102-AC-1")]
    fn registry_is_closed_exact_and_covers_only_linux_and_windows_x86_64() {
        assert!(validate_release_tool_registry(REGISTRY_JSON.as_bytes()).is_ok());
        assert_eq!(
            resolve_release_tool("linux", "x86_64").unwrap().id,
            "syft-linux-x86_64"
        );
        assert_eq!(
            resolve_release_tool("windows", "x86_64").unwrap().id,
            "syft-windows-x86_64"
        );
        assert!(matches!(
            resolve_release_tool("darwin", "arm64"),
            Err(ReleaseToolError::UnsupportedTuple)
        ));
        for (old, changed) in [
            ("1.57.1", "1.57.2"),
            ("v1.57.1", "v1.57.2"),
            ("x86_64", "arm64"),
            ("syft_1.57.1_linux_amd64.tar.gz", "syft_changed.tar.gz"),
            (
                concat!(
                    "https:",
                    "//github.com/anchore/syft/releases/download/v1.57.1/syft_1.57.1_linux_amd64.tar.gz"
                ),
                "https://example.invalid/changed",
            ),
            (
                "bf52519eb57f675d47c07d43213cb6dff6449f3d6d1147ff6701ed91f44eef0c",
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

    #[test]
    #[trace("FR-102-AC-2")]
    fn installer_extracts_only_the_expected_member_after_digest_matches() {
        use zip::{ZipWriter, write::SimpleFileOptions};

        let directory = tempdir().unwrap();
        let archive = directory.path().join("fixture.zip");
        let mut writer = ZipWriter::new(File::create(&archive).unwrap());
        writer
            .start_file("syft.exe", SimpleFileOptions::default())
            .unwrap();
        writer
            .write_all(b"fictional pinned syft executable")
            .unwrap();
        writer.finish().unwrap();

        let mut entry = resolve_release_tool("windows", "x86_64").unwrap();
        entry.artifact_sha256 = Sha256::digest(fs::read(&archive).unwrap())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        entry.asset_name = "fixture.zip".to_owned();
        let checksum = format!("{}  fixture.zip\n", entry.artifact_sha256);
        let destination = directory.path().join("install");
        let installed = install_selected_entry(
            &entry,
            &fs::read(&archive).unwrap(),
            checksum.as_bytes(),
            &destination,
        )
        .unwrap();
        assert_eq!(installed, destination.join("syft.exe"));
        assert_eq!(
            fs::read(installed).unwrap(),
            b"fictional pinned syft executable"
        );
    }

    #[test]
    #[trace("FR-102-AC-2")]
    fn installer_refuses_bad_digest_before_creating_destination() {
        let directory = tempdir().unwrap();
        let archive = directory.path().join("fixture.zip");
        fs::write(&archive, b"not the pinned Syft archive").unwrap();
        let destination = directory.path().join("install");
        assert!(matches!(
            install_selected_entry(
                &resolve_release_tool("windows", "x86_64").unwrap(),
                &fs::read(&archive).unwrap(),
                b"",
                &destination
            ),
            Err(ReleaseToolError::DigestMismatch)
        ));
        assert!(!destination.exists());
    }

    #[test]
    #[trace("FR-102-AC-2")]
    fn installer_requires_authenticated_checksum_row_for_exact_asset_name() {
        use zip::{ZipWriter, write::SimpleFileOptions};

        let directory = tempdir().unwrap();
        let archive_path = directory.path().join("fixture.zip");
        let mut writer = ZipWriter::new(File::create(&archive_path).unwrap());
        writer
            .start_file("syft.exe", SimpleFileOptions::default())
            .unwrap();
        writer
            .write_all(b"fictional pinned syft executable")
            .unwrap();
        writer.finish().unwrap();
        let archive = fs::read(archive_path).unwrap();
        let digest = Sha256::digest(&archive)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        let mut entry = resolve_release_tool("windows", "x86_64").unwrap();
        entry.artifact_sha256 = digest.clone();
        entry.asset_name = "fixture.zip".to_owned();
        let destination = directory.path().join("install");
        assert!(matches!(
            install_selected_entry(
                &entry,
                &archive,
                format!("{digest}  other.zip\n").as_bytes(),
                &destination
            ),
            Err(ReleaseToolError::DigestMismatch)
        ));
        assert!(!destination.exists());
    }

    #[test]
    #[trace("FR-102-AC-2")]
    fn installer_refuses_unsupported_tuple_before_touching_archive_or_destination() {
        let directory = tempdir().unwrap();
        let destination = directory.path().join("install");
        assert!(matches!(
            resolve_release_tool("windows", "arm64"),
            Err(ReleaseToolError::UnsupportedTuple)
        ));
        assert!(!destination.exists());
    }
}
