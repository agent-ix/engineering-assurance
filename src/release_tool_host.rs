// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Verify and install pinned release tools at the binary boundary.

use std::{
    fs::{self, File},
    io::{self, Cursor, Write},
    path::{Path, PathBuf},
};

use engineering_assurance::release_tool_registry::{
    ReleaseToolEntry, ReleaseToolError, resolve_release_tool,
};
use flate2::read::GzDecoder;
use ix_trace_rs::implements;

use crate::assurance_package_host::digest_hex;

/// Resolve the tool from the operating system and architecture of this process.
#[implements("FR-111-AC-2")]
pub(crate) fn resolve_current_release_tool() -> Result<ReleaseToolEntry, ReleaseToolError> {
    resolve_release_tool(std::env::consts::OS, std::env::consts::ARCH)
}

/// Verify and extract only the pinned Syft executable from one downloaded archive.
#[implements("FR-111-AC-2")]
pub(crate) fn install_release_tool(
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
    let actual = digest_hex(archive);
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
    use ix_trace_rs::trace;
    use tempfile::tempdir;

    use super::*;

    #[test]
    #[trace("FR-111-AC-2")]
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
        entry.artifact_sha256 = digest_hex(&fs::read(&archive).unwrap());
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

    /// The published Syft archives for macOS install here as far as a Linux run
    /// can show: the pinned digest, the checksum row and the member. The caller
    /// downloads the files; none is committed.
    #[test]
    #[trace("FR-119-AC-2")]
    #[ignore = "needs the Syft macOS archives and checksum file in EA_SYFT_CHECKSUMS_DIR"]
    fn the_published_macos_archives_install_a_syft_of_their_architecture() {
        let directory = PathBuf::from(
            std::env::var_os("EA_SYFT_CHECKSUMS_DIR").expect("EA_SYFT_CHECKSUMS_DIR"),
        );
        let checksums = fs::read(directory.join("syft_1.57.1_checksums.txt")).unwrap();
        // The CPU types of a 64-bit Mach-O header.
        for (architecture, cpu_type) in [("aarch64", 0x0100_000c_u32), ("x86_64", 0x0100_0007)] {
            let entry = resolve_release_tool("macos", architecture).unwrap();
            let mut archive = fs::read(directory.join(&entry.asset_name)).unwrap();
            let destination = tempdir().unwrap();
            let installed =
                install_selected_entry(&entry, &archive, &checksums, destination.path()).unwrap();
            let program = fs::read(installed).unwrap();
            assert_eq!(program[..4], [0xcf, 0xfa, 0xed, 0xfe], "{architecture}");
            assert_eq!(program[4..8], cpu_type.to_le_bytes(), "{architecture}");

            let last = archive.len() - 1;
            archive[last] ^= 1;
            let refused = tempdir().unwrap();
            assert!(matches!(
                install_selected_entry(&entry, &archive, &checksums, refused.path()),
                Err(ReleaseToolError::DigestMismatch)
            ));
        }
    }

    #[test]
    #[trace("FR-111-AC-2")]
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
    #[trace("FR-111-AC-2")]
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
        let digest = digest_hex(&archive);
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
    #[trace("FR-111-AC-2")]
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
