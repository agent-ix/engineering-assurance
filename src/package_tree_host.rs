// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Filesystem adapter for assurance-package inventory inspection (FR-099).
//!
//! This module walks the package root and opens files. Every inventory rule is
//! the library's [`PackageTreeInspector`].

use std::{
    fs,
    path::{Path, PathBuf},
};

use engineering_assurance::{
    assurance_package::{
        PackageEntryKind, PackageTreeError, PackageTreeInspection, PackageTreeInspector,
        PackageTreeStage,
    },
    release_assurance_contracts::PackageManifest,
};
use ix_trace_rs::implements;

/// Compare every regular file in root with the exact paths and digests in the
/// shared manifest, rejecting links, special files, omitted members, and
/// unlisted files.
///
/// # Errors
///
/// Returns a stable typed error when the declared inventory, exact bytes, or
/// filesystem shape cannot be established within the fixed limits.
#[implements("FR-099-AC-7")]
pub(crate) fn inspect_package_tree(
    root: &Path,
    manifest: &PackageManifest,
    stage: PackageTreeStage,
) -> Result<PackageTreeInspection, PackageTreeError> {
    let mut inspector = PackageTreeInspector::new(manifest, stage)?;
    let metadata = fs::symlink_metadata(root).map_err(|_| PackageTreeError::RootInvalid)?;
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return Err(PackageTreeError::RootInvalid);
    }

    let mut stack = vec![PathBuf::new()];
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
            let metadata = fs::symlink_metadata(&path).map_err(|_| PackageTreeError::ReadFailed)?;
            let kind = if metadata.is_dir() {
                PackageEntryKind::Directory
            } else if metadata.is_file() {
                PackageEntryKind::RegularFile {
                    byte_length: metadata.len(),
                }
            } else {
                PackageEntryKind::LinkOrSpecial
            };
            inspector.inspect_entry(&relative_name, kind, || fs::File::open(&path))?;
            if kind == PackageEntryKind::Directory {
                stack.push(PathBuf::from(relative));
            }
        }
    }

    inspector.finish()
}

#[cfg(test)]
mod tests {
    use std::{fs, path::Path};

    use ix_trace_rs::trace;
    use serde_json::json;
    use sha2::{Digest, Sha256};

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
                "digest": format!("{:x}", Sha256::digest(bytes))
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
    #[trace("FR-099-AC-7")]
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
    #[trace("FR-099-AC-7")]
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
