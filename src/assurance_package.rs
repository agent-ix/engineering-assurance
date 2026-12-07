// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Bounded filesystem validation for frozen release assurance packages.
//!
//! This module validates exact member bytes against the shared FR-096
//! manifest. It does not authenticate producers or confer human approval;
//! those checks belong to the verifier and decision layers.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Read,
    path::{Path, PathBuf},
};

use ix_trace_rs::implements;
use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::{
    package_membership::is_safe_package_member_path,
    release_assurance_contracts::{PackageManifest, validate_package_manifest},
};

/// Maximum regular files accepted in one package tree.
pub const MAX_PACKAGE_FILES: usize = 65_536;
/// Maximum bytes accepted for one package member.
pub const MAX_PACKAGE_MEMBER_BYTES: u64 = 2_147_483_648;
/// Maximum expanded package bytes inspected in one operation.
pub const MAX_PACKAGE_TOTAL_BYTES: u64 = 17_179_869_184;
/// Maximum canonical manifest size retained in memory.
pub const MAX_PACKAGE_MANIFEST_BYTES: u64 = 1_048_576;
/// Maximum detached bundle size retained in memory.
pub const MAX_PACKAGE_SIGNATURE_BYTES: u64 = 16_777_216;

/// Filesystem population expected while sealing or verifying a package.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PackageTreeStage {
    /// The immutable handoff is present; the manifest and detached signature
    /// have not yet been written into the package root.
    Handoff,
    /// The final manifest and detached signature are present.
    Sealed,
}

/// Successful exact-byte inventory validation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageTreeInspection {
    /// Number of manifest members checked.
    pub member_count: usize,
    /// Total number of bytes hashed, including the manifest and signature in
    /// the sealed stage.
    pub byte_count: u64,
    /// SHA-256 digest of the canonical manifest bytes.
    pub manifest_sha256: String,
    /// Exact regular files observed in lexical order.
    pub observed_paths: Vec<String>,
}

/// Refusal to accept a package tree as the declared immutable inventory.
#[derive(Clone, Copy, Debug, Eq, Error, PartialEq)]
pub enum PackageTreeError {
    /// The selected root is not a real directory.
    #[error("assurance package root is not a regular directory")]
    RootInvalid,
    /// A file path is unsafe or escapes the selected root.
    #[error("assurance package contains an unsafe path")]
    PathInvalid,
    /// A symlink or special file is present.
    #[error("assurance package contains a symlink or special file")]
    FileKindInvalid,
    /// A file occurs where a directory is required or vice versa.
    #[error("assurance package contains a path collision")]
    PathCollision,
    /// The tree exceeds a fixed file population bound.
    #[error("assurance package file population exceeds its bound")]
    PopulationTooLarge,
    /// A package member exceeds a fixed byte bound.
    #[error("assurance package member exceeds its byte bound")]
    MemberTooLarge,
    /// The package exceeds the aggregate byte bound.
    #[error("assurance package exceeds its aggregate byte bound")]
    PackageTooLarge,
    /// A declared package member is absent or has unexpected bytes.
    #[error("assurance package member does not match its manifest")]
    MemberMismatch,
    /// A file exists that the manifest does not declare.
    #[error("assurance package contains an unlisted file")]
    UnlistedFile,
    /// Manifest bytes are absent, noncanonical, or differ from the supplied
    /// typed manifest.
    #[error("assurance package manifest bytes do not match the canonical manifest")]
    ManifestMismatch,
    /// Detached signature bytes are absent or empty in a sealed package.
    #[error("assurance package detached signature is missing")]
    SignatureMissing,
    /// The shared contract rejects the supplied manifest.
    #[error("assurance package manifest contract is invalid")]
    ContractInvalid,
    /// A file changed or could not be read while inspecting the tree.
    #[error("assurance package could not be read consistently")]
    ReadFailed,
}

impl PackageTreeError {
    /// Stable machine-readable error category.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::RootInvalid => "assurance_package_root_invalid",
            Self::PathInvalid => "assurance_package_path_invalid",
            Self::FileKindInvalid => "assurance_package_file_kind_invalid",
            Self::PathCollision => "assurance_package_path_collision",
            Self::PopulationTooLarge => "assurance_package_population_too_large",
            Self::MemberTooLarge => "assurance_package_member_too_large",
            Self::PackageTooLarge => "assurance_package_too_large",
            Self::MemberMismatch => "assurance_package_member_mismatch",
            Self::UnlistedFile => "assurance_package_unlisted_file",
            Self::ManifestMismatch => "assurance_package_manifest_mismatch",
            Self::SignatureMissing => "assurance_package_signature_missing",
            Self::ContractInvalid => "assurance_package_manifest_invalid",
            Self::ReadFailed => "assurance_package_read_failed",
        }
    }
}

/// Compare every regular file in root with the exact paths and digests in the
/// shared manifest, rejecting links, special files, omitted members, and
/// unlisted files.
///
/// For Handoff, the manifest and detached-signature files must be absent.
/// For Sealed, the canonical manifest must match manifest and the
/// detached-signature file must contain nonempty bytes. Signature
/// authentication remains a separate check.
///
/// # Errors
///
/// Returns a stable typed error when the declared inventory, exact bytes, or
/// filesystem shape cannot be established within the fixed limits.
#[implements("FR-097-AC-7")]
pub fn inspect_package_tree(
    root: &Path,
    manifest: &PackageManifest,
    stage: PackageTreeStage,
) -> Result<PackageTreeInspection, PackageTreeError> {
    validate_package_manifest(manifest).map_err(|_| PackageTreeError::ContractInvalid)?;
    if !is_safe_package_member_path(&manifest.manifest_path)
        || !is_safe_package_member_path(&manifest.detached_signature_path)
        || manifest
            .members
            .iter()
            .any(|member| !is_safe_package_member_path(&member.path))
    {
        return Err(PackageTreeError::PathInvalid);
    }
    let metadata = fs::symlink_metadata(root).map_err(|_| PackageTreeError::RootInvalid)?;
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return Err(PackageTreeError::RootInvalid);
    }

    let expected: BTreeMap<&str, (&str, u64)> = manifest
        .members
        .iter()
        .map(|member| {
            (
                member.path.as_str(),
                (member.digest.as_str(), member.byte_length),
            )
        })
        .collect();
    let mut observed = BTreeSet::new();
    let mut stack = vec![PathBuf::new()];
    let mut total = 0_u64;
    let mut files = 0_usize;
    let mut manifest_digest = String::new();

    while let Some(relative_directory) = stack.pop() {
        let directory = root.join(&relative_directory);
        let entries = fs::read_dir(&directory).map_err(|_| PackageTreeError::ReadFailed)?;
        for entry in entries {
            let entry = entry.map_err(|_| PackageTreeError::ReadFailed)?;
            let path = entry.path();
            let relative = path
                .strip_prefix(root)
                .map_err(|_| PackageTreeError::PathInvalid)?;
            let relative_name = relative
                .to_str()
                .ok_or(PackageTreeError::PathInvalid)?
                .replace(std::path::MAIN_SEPARATOR, "/");
            if !is_safe_package_member_path(&relative_name) {
                return Err(PackageTreeError::PathInvalid);
            }
            let metadata = fs::symlink_metadata(&path).map_err(|_| PackageTreeError::ReadFailed)?;
            if metadata.file_type().is_symlink() {
                return Err(PackageTreeError::FileKindInvalid);
            }
            if metadata.is_dir() {
                stack.push(PathBuf::from(relative));
                continue;
            }
            if !metadata.is_file() {
                return Err(PackageTreeError::FileKindInvalid);
            }
            files = files
                .checked_add(1)
                .ok_or(PackageTreeError::PopulationTooLarge)?;
            if files > MAX_PACKAGE_FILES {
                return Err(PackageTreeError::PopulationTooLarge);
            }
            if !observed.insert(relative_name.clone()) {
                return Err(PackageTreeError::PathCollision);
            }
            let size = metadata.len();
            if size > MAX_PACKAGE_MEMBER_BYTES {
                return Err(PackageTreeError::MemberTooLarge);
            }
            total = total
                .checked_add(size)
                .ok_or(PackageTreeError::PackageTooLarge)?;
            if total > MAX_PACKAGE_TOTAL_BYTES {
                return Err(PackageTreeError::PackageTooLarge);
            }

            if let Some(digest) =
                verify_member_bytes(&path, &relative_name, size, manifest, stage, &expected)?
            {
                manifest_digest = digest;
            }
        }
    }

    finish_package_tree(manifest, stage, observed, total, manifest_digest)
}

#[implements("FR-097-AC-7")]
fn finish_package_tree(
    manifest: &PackageManifest,
    stage: PackageTreeStage,
    observed: BTreeSet<String>,
    total: u64,
    mut manifest_digest: String,
) -> Result<PackageTreeInspection, PackageTreeError> {
    for member in &manifest.members {
        if !observed.contains(&member.path) {
            return Err(PackageTreeError::MemberMismatch);
        }
    }
    match stage {
        PackageTreeStage::Handoff => {
            if observed.len() != manifest.members.len() {
                return Err(PackageTreeError::UnlistedFile);
            }
            let canonical = serde_json_canonicalizer::to_vec(manifest)
                .map_err(|_| PackageTreeError::ManifestMismatch)?;
            manifest_digest = digest_hex(&canonical);
        }
        PackageTreeStage::Sealed => {
            if !observed.contains(&manifest.manifest_path) {
                return Err(PackageTreeError::ManifestMismatch);
            }
            if !observed.contains(&manifest.detached_signature_path) {
                return Err(PackageTreeError::SignatureMissing);
            }
            if observed.len() != manifest.members.len() + 2 {
                return Err(PackageTreeError::UnlistedFile);
            }
        }
    }

    Ok(PackageTreeInspection {
        member_count: manifest.members.len(),
        byte_count: total,
        manifest_sha256: manifest_digest,
        observed_paths: observed.into_iter().collect(),
    })
}

fn verify_member_bytes(
    path: &Path,
    relative_name: &str,
    size: u64,
    manifest: &PackageManifest,
    stage: PackageTreeStage,
    expected: &BTreeMap<&str, (&str, u64)>,
) -> Result<Option<String>, PackageTreeError> {
    if relative_name == manifest.manifest_path {
        if stage == PackageTreeStage::Handoff {
            return Err(PackageTreeError::UnlistedFile);
        }
        let bytes = read_bounded(path, size, MAX_PACKAGE_MANIFEST_BYTES)?;
        let canonical = serde_json_canonicalizer::to_vec(manifest)
            .map_err(|_| PackageTreeError::ManifestMismatch)?;
        if bytes != canonical {
            return Err(PackageTreeError::ManifestMismatch);
        }
        return Ok(Some(digest_hex(&bytes)));
    }
    if relative_name == manifest.detached_signature_path {
        if stage == PackageTreeStage::Handoff {
            return Err(PackageTreeError::UnlistedFile);
        }
        if size == 0 {
            return Err(PackageTreeError::SignatureMissing);
        }
        let _ = read_bounded(path, size, MAX_PACKAGE_SIGNATURE_BYTES)?;
        return Ok(None);
    }

    let Some((expected_digest, expected_length)) = expected.get(relative_name) else {
        return Err(PackageTreeError::UnlistedFile);
    };
    if size != *expected_length || digest_file(path, size)? != *expected_digest {
        return Err(PackageTreeError::MemberMismatch);
    }
    Ok(None)
}

fn read_bounded(path: &Path, declared: u64, maximum: u64) -> Result<Vec<u8>, PackageTreeError> {
    if declared > maximum {
        return Err(PackageTreeError::MemberTooLarge);
    }
    let capacity = usize::try_from(declared).map_err(|_| PackageTreeError::MemberTooLarge)?;
    let file = fs::File::open(path).map_err(|_| PackageTreeError::ReadFailed)?;
    let mut bytes = Vec::with_capacity(capacity);
    file.take(declared.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|_| PackageTreeError::ReadFailed)?;
    if u64::try_from(bytes.len()).ok() != Some(declared) {
        return Err(PackageTreeError::ReadFailed);
    }
    Ok(bytes)
}

fn digest_file(path: &Path, declared: u64) -> Result<String, PackageTreeError> {
    if declared > MAX_PACKAGE_MEMBER_BYTES {
        return Err(PackageTreeError::MemberTooLarge);
    }
    let file = fs::File::open(path).map_err(|_| PackageTreeError::ReadFailed)?;
    let mut bounded = file.take(declared.saturating_add(1));
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; 64 * 1024];
    let mut read = 0_u64;
    loop {
        let count = bounded
            .read(&mut buffer)
            .map_err(|_| PackageTreeError::ReadFailed)?;
        if count == 0 {
            break;
        }
        read = read
            .checked_add(u64::try_from(count).map_err(|_| PackageTreeError::ReadFailed)?)
            .ok_or(PackageTreeError::MemberTooLarge)?;
        if read > declared {
            return Err(PackageTreeError::ReadFailed);
        }
        hasher.update(&buffer[..count]);
    }
    if read != declared {
        return Err(PackageTreeError::ReadFailed);
    }
    Ok(digest_hex_from_digest(hasher.finalize()))
}

fn digest_hex(bytes: &[u8]) -> String {
    digest_hex_from_digest(Sha256::digest(bytes))
}

fn digest_hex_from_digest(digest: impl AsRef<[u8]>) -> String {
    let bytes = digest.as_ref();
    let mut encoded = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        use std::fmt::Write as _;
        let _ = write!(encoded, "{byte:02x}");
    }
    encoded
}

#[cfg(test)]
mod tests {
    use std::{fs, path::Path};

    use ix_trace_rs::trace;
    use serde_json::json;

    use super::*;

    fn fixture(root: &Path) -> PackageManifest {
        fs::create_dir_all(root.join("evidence")).expect("fixture directory");
        let bytes = b"fictional evidence";
        fs::write(root.join("evidence/run.json"), bytes).expect("fixture evidence");
        serde_json::from_value(json!({
            "protocol": "engineering-assurance.package-manifest/v1",
            "version": 1,
            "packageId": "fixture-package-1",
            "evidenceSetDigest": "a".repeat(64),
            "members": [{
                "path": "evidence/run.json",
                "kind": "evidence",
                "byteLength": bytes.len(),
                "digest": digest_hex(bytes)
            }],
            "detachedSignaturePath": "manifest.sigstore.json",
            "manifestPath": "manifest.json",
            "attempt": {
                "protocol": "engineering-assurance.verification-attempt/v1",
                "version": 1,
                "attemptId": "fixture-attempt-1",
                "packageId": "fixture-package-1",
                "kind": "initial",
                "predecessor": null,
                "reason": null,
                "actor": "fixture-workflow",
                "occurredAt": "2026-12-06T00:00:00Z",
                "predecessorReceipt": null
            }
        }))
        .expect("fixture manifest")
    }

    #[test]
    #[trace("FR-097-AC-7")]
    fn accepts_exact_handoff_and_sealed_member_populations() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let manifest = fixture(directory.path());
        let handoff = inspect_package_tree(directory.path(), &manifest, PackageTreeStage::Handoff)
            .expect("exact handoff accepted");
        assert_eq!(handoff.member_count, 1);

        let canonical = serde_json_canonicalizer::to_vec(&manifest).expect("canonical manifest");
        fs::write(directory.path().join("manifest.json"), canonical).expect("manifest file");
        fs::write(
            directory.path().join("manifest.sigstore.json"),
            b"fictional detached bundle",
        )
        .expect("signature file");
        let sealed = inspect_package_tree(directory.path(), &manifest, PackageTreeStage::Sealed)
            .expect("exact sealed package accepted");
        assert_eq!(sealed.member_count, 1);
        assert_eq!(sealed.observed_paths.len(), 3);
    }

    #[test]
    #[trace("FR-097-AC-7")]
    fn rejects_unlisted_files_changed_bytes_and_links() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let manifest = fixture(directory.path());
        fs::write(directory.path().join("extra.txt"), b"extra").expect("extra member");
        assert_eq!(
            inspect_package_tree(directory.path(), &manifest, PackageTreeStage::Handoff),
            Err(PackageTreeError::UnlistedFile)
        );
        fs::remove_file(directory.path().join("extra.txt")).expect("remove extra");
        fs::write(directory.path().join("evidence/run.json"), b"changed").expect("change member");
        assert_eq!(
            inspect_package_tree(directory.path(), &manifest, PackageTreeStage::Handoff),
            Err(PackageTreeError::MemberMismatch)
        );
        fs::remove_file(directory.path().join("evidence/run.json")).expect("remove evidence");
        #[cfg(unix)]
        std::os::unix::fs::symlink("/etc/passwd", directory.path().join("link"))
            .expect("symlink fixture");
        #[cfg(unix)]
        assert_eq!(
            inspect_package_tree(directory.path(), &manifest, PackageTreeStage::Handoff),
            Err(PackageTreeError::FileKindInvalid)
        );
    }
}
