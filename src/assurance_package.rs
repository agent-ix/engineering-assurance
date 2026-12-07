// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Bounded inventory validation for frozen release assurance packages.
//!
//! This module validates exact member bytes against the shared FR-096
//! manifest. It reads no filesystem: a host adapter walks the package tree,
//! reports each entry and supplies a reader for each file. It does not
//! authenticate producers or confer human approval; those checks belong to the
//! verifier and decision layers.

use std::{
    collections::{BTreeMap, BTreeSet},
    io::Read,
};

use ix_trace_rs::implements;
use sha2::{Digest, Sha256};
use thiserror::Error;

pub mod release;
pub mod request;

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

/// Package population expected while sealing or verifying a package.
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

/// What the host observed at one path below the package root, without
/// following a symbolic link.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PackageEntryKind {
    /// A real directory.
    Directory,
    /// A regular file of the given length.
    RegularFile {
        /// Length the host observed before reading.
        byte_length: u64,
    },
    /// A symbolic link or any other special file.
    LinkOrSpecial,
}

/// One inspection of a package tree against its manifest, fed one entry at a
/// time by the host that walks the tree.
///
/// For Handoff, the manifest and detached-signature files must be absent.
/// For Sealed, the canonical manifest must match manifest and the
/// detached-signature file must contain nonempty bytes. Signature
/// authentication remains a separate check.
#[derive(Debug)]
pub struct PackageTreeInspector<'manifest> {
    manifest: &'manifest PackageManifest,
    stage: PackageTreeStage,
    expected: BTreeMap<&'manifest str, (&'manifest str, u64)>,
    observed: BTreeSet<String>,
    total: u64,
    manifest_digest: String,
}

impl<'manifest> PackageTreeInspector<'manifest> {
    /// Start an inspection of the declared inventory.
    ///
    /// # Errors
    ///
    /// Rejects a manifest that the shared contract refuses or that declares an
    /// unsafe path.
    #[implements("FR-099-AC-7")]
    pub fn new(
        manifest: &'manifest PackageManifest,
        stage: PackageTreeStage,
    ) -> Result<Self, PackageTreeError> {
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
        let expected = manifest
            .members
            .iter()
            .map(|member| {
                (
                    member.path.as_str(),
                    (member.digest.as_str(), member.byte_length),
                )
            })
            .collect();
        Ok(Self {
            manifest,
            stage,
            expected,
            observed: BTreeSet::new(),
            total: 0,
            manifest_digest: String::new(),
        })
    }

    /// Check one entry. `path` is relative to the package root with `/`
    /// separators. `open` is called only for a regular file whose bytes the
    /// inventory needs.
    ///
    /// # Errors
    ///
    /// Returns a stable typed error for an unsafe path, a link or special file,
    /// an unlisted or mismatched file, a bound violation or a failed read.
    #[implements("FR-099-AC-7")]
    pub fn inspect_entry<R: Read>(
        &mut self,
        path: &str,
        kind: PackageEntryKind,
        open: impl FnOnce() -> std::io::Result<R>,
    ) -> Result<(), PackageTreeError> {
        if !is_safe_package_member_path(path) {
            return Err(PackageTreeError::PathInvalid);
        }
        let size = match kind {
            PackageEntryKind::Directory => return Ok(()),
            PackageEntryKind::LinkOrSpecial => return Err(PackageTreeError::FileKindInvalid),
            PackageEntryKind::RegularFile { byte_length } => byte_length,
        };
        if self.observed.len() >= MAX_PACKAGE_FILES {
            return Err(PackageTreeError::PopulationTooLarge);
        }
        if !self.observed.insert(path.to_owned()) {
            return Err(PackageTreeError::PathCollision);
        }
        if size > MAX_PACKAGE_MEMBER_BYTES {
            return Err(PackageTreeError::MemberTooLarge);
        }
        self.total = self
            .total
            .checked_add(size)
            .ok_or(PackageTreeError::PackageTooLarge)?;
        if self.total > MAX_PACKAGE_TOTAL_BYTES {
            return Err(PackageTreeError::PackageTooLarge);
        }
        self.verify_member_bytes(path, size, open)
    }

    fn verify_member_bytes<R: Read>(
        &mut self,
        path: &str,
        size: u64,
        open: impl FnOnce() -> std::io::Result<R>,
    ) -> Result<(), PackageTreeError> {
        let open = || open().map_err(|_| PackageTreeError::ReadFailed);
        if path == self.manifest.manifest_path {
            if self.stage == PackageTreeStage::Handoff {
                return Err(PackageTreeError::UnlistedFile);
            }
            let bytes = read_bounded(open, size, MAX_PACKAGE_MANIFEST_BYTES)?;
            let canonical = serde_json_canonicalizer::to_vec(self.manifest)
                .map_err(|_| PackageTreeError::ManifestMismatch)?;
            if bytes != canonical {
                return Err(PackageTreeError::ManifestMismatch);
            }
            self.manifest_digest = digest_hex(&bytes);
            return Ok(());
        }
        if path == self.manifest.detached_signature_path {
            if self.stage == PackageTreeStage::Handoff {
                return Err(PackageTreeError::UnlistedFile);
            }
            if size == 0 {
                return Err(PackageTreeError::SignatureMissing);
            }
            let _ = read_bounded(open, size, MAX_PACKAGE_SIGNATURE_BYTES)?;
            return Ok(());
        }

        let Some(&(expected_digest, expected_length)) = self.expected.get(path) else {
            return Err(PackageTreeError::UnlistedFile);
        };
        if size != expected_length || digest_reader(open()?, size)? != expected_digest {
            return Err(PackageTreeError::MemberMismatch);
        }
        Ok(())
    }

    /// Close the inspection after the host has reported every entry.
    ///
    /// # Errors
    ///
    /// Rejects an omitted member, an unlisted file, or a sealed package without
    /// its manifest or detached signature.
    #[implements("FR-099-AC-7")]
    pub fn finish(self) -> Result<PackageTreeInspection, PackageTreeError> {
        finish_package_tree(
            self.manifest,
            self.stage,
            self.observed,
            self.total,
            self.manifest_digest,
        )
    }
}

#[implements("FR-099-AC-7")]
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

fn read_bounded<R: Read>(
    open: impl FnOnce() -> Result<R, PackageTreeError>,
    declared: u64,
    maximum: u64,
) -> Result<Vec<u8>, PackageTreeError> {
    if declared > maximum {
        return Err(PackageTreeError::MemberTooLarge);
    }
    let capacity = usize::try_from(declared).map_err(|_| PackageTreeError::MemberTooLarge)?;
    let reader = open()?;
    let mut bytes = Vec::with_capacity(capacity);
    reader
        .take(declared.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|_| PackageTreeError::ReadFailed)?;
    if u64::try_from(bytes.len()).ok() != Some(declared) {
        return Err(PackageTreeError::ReadFailed);
    }
    Ok(bytes)
}

fn digest_reader(reader: impl Read, declared: u64) -> Result<String, PackageTreeError> {
    let mut bounded = reader.take(declared.saturating_add(1));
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
    use ix_trace_rs::trace;
    use serde_json::json;

    use super::*;

    const BYTES: &[u8] = b"fictional evidence";

    fn manifest() -> PackageManifest {
        serde_json::from_value(json!({
            "protocol": "engineering-assurance.package-manifest/v1",
            "version": 1,
            "packageId": "fixture-package-1",
            "evidenceSetDigest": "a".repeat(64),
            "members": [{
                "path": "evidence/run.json",
                "kind": "evidence",
                "byteLength": BYTES.len(),
                "digest": digest_hex(BYTES)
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

    fn file(bytes: &[u8]) -> PackageEntryKind {
        PackageEntryKind::RegularFile {
            byte_length: bytes.len() as u64,
        }
    }

    #[test]
    #[trace("FR-099-AC-7")]
    fn judges_reported_entries_against_the_manifest() {
        let manifest = manifest();
        let inspector =
            || PackageTreeInspector::new(&manifest, PackageTreeStage::Handoff).expect("inventory");
        let mut exact = inspector();
        exact
            .inspect_entry("evidence", PackageEntryKind::Directory, || Ok(BYTES))
            .expect("directory accepted");
        exact
            .inspect_entry("evidence/run.json", file(BYTES), || Ok(BYTES))
            .expect("member accepted");
        assert_eq!(
            exact.inspect_entry("evidence/run.json", file(BYTES), || Ok(BYTES)),
            Err(PackageTreeError::PathCollision)
        );

        for (path, kind, bytes, refusal) in [
            (
                "../escape",
                file(BYTES),
                BYTES,
                PackageTreeError::PathInvalid,
            ),
            (
                "evidence/run.json",
                PackageEntryKind::LinkOrSpecial,
                BYTES,
                PackageTreeError::FileKindInvalid,
            ),
            (
                "extra.txt",
                file(BYTES),
                BYTES,
                PackageTreeError::UnlistedFile,
            ),
            (
                "evidence/run.json",
                file(BYTES),
                b"fictional evidencf".as_slice(),
                PackageTreeError::MemberMismatch,
            ),
            // The reader returns fewer bytes than the host reported.
            (
                "evidence/run.json",
                file(BYTES),
                b"short".as_slice(),
                PackageTreeError::ReadFailed,
            ),
        ] {
            assert_eq!(
                inspector().inspect_entry(path, kind, || Ok(bytes)),
                Err(refusal),
                "{path}"
            );
        }
        assert_eq!(inspector().finish(), Err(PackageTreeError::MemberMismatch));
    }
}
