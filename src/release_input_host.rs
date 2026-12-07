// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! The two inputs the release workflow checks before it uses them: the subject
//! list of the downloaded artifacts (FR-066) and the signed checksum file of
//! the SBOM tool.

use std::{
    fs,
    path::{Path, PathBuf},
};

use engineering_assurance::{
    attestation_signing::{BundleVerifier, TransparencyRequirement, WorkflowIdentityPolicy},
    identifiers::GITHUB_ACTIONS_ISSUER,
};
use ix_trace_rs::implements;
use serde::{Deserialize, Serialize};
use serde_json::json;
use thiserror::Error;

use crate::{attestation_verify_host::sha256_file, receipt_host};

const SUBJECTS_REQUEST_PROTOCOL: &str = "engineering-assurance.artifact-subjects-request/v1";
const SUBJECTS_RESULT_PROTOCOL: &str = "engineering-assurance.artifact-subjects-result/v1";
const SIGNATURE_REQUEST_PROTOCOL: &str = "engineering-assurance.blob-signature-verify-request/v1";
const SIGNATURE_RESULT_PROTOCOL: &str = "engineering-assurance.blob-signature-verify-result/v1";
const MAX_REQUEST_BYTES: usize = 1024 * 1024;
const MAX_ARTIFACTS: usize = 10_000;
const MAX_SIGNED_FILE_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Debug, Error)]
pub(crate) enum ReleaseInputError {
    #[error("the request is invalid")]
    Request,
    #[error("the artifact directory is empty, unreadable or holds a symlink")]
    Subjects,
    #[error("the file does not verify under the named workflow identity")]
    Signature,
}

impl ReleaseInputError {
    pub(crate) const fn code(&self) -> &'static str {
        match self {
            Self::Request => "release_input_request_invalid",
            Self::Subjects => "release_artifact_subject_invalid",
            Self::Signature => "blob_signature_invalid",
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SubjectsRequest {
    protocol: String,
    directory: PathBuf,
    output_path: PathBuf,
}

/// One artifact file and its computed in-toto SHA-256 digest.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ArtifactSubject {
    /// Release-relative subject name.
    pub(crate) name: String,
    /// Structured in-toto digest object.
    pub(crate) digest: ArtifactSubjectDigest,
}

/// SHA-256 component of an in-toto subject digest.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ArtifactSubjectDigest {
    /// Lowercase SHA-256 digest.
    pub(crate) sha256: String,
}

/// Write the in-toto subject list of every file below the request's directory.
#[implements("FR-066-AC-9")]
pub(crate) fn artifact_subjects(bytes: &[u8]) -> Result<Vec<u8>, ReleaseInputError> {
    let request: SubjectsRequest = parse(bytes)?;
    if request.protocol != SUBJECTS_REQUEST_PROTOCOL {
        return Err(ReleaseInputError::Request);
    }
    let mut files = Vec::new();
    collect_files(&request.directory, &mut files)?;
    if files.is_empty() {
        return Err(ReleaseInputError::Subjects);
    }
    files.sort();
    let subjects = files
        .iter()
        .map(|file| {
            let name = file
                .strip_prefix(&request.directory)
                .ok()
                .and_then(Path::to_str)
                .ok_or(ReleaseInputError::Subjects)?;
            let digest = sha256_file(file).map_err(|()| ReleaseInputError::Subjects)?;
            Ok(ArtifactSubject {
                name: name.to_owned(),
                digest: ArtifactSubjectDigest { sha256: digest },
            })
        })
        .collect::<Result<Vec<_>, ReleaseInputError>>()?;
    let document = serde_json::to_vec(&subjects).map_err(|_| ReleaseInputError::Subjects)?;
    fs::write(&request.output_path, document).map_err(|_| ReleaseInputError::Subjects)?;
    line(&json!({
        "protocol": SUBJECTS_RESULT_PROTOCOL,
        "status": "written",
        "count": subjects.len(),
    }))
}

fn collect_files(directory: &Path, files: &mut Vec<PathBuf>) -> Result<(), ReleaseInputError> {
    let entries = fs::read_dir(directory).map_err(|_| ReleaseInputError::Subjects)?;
    for entry in entries {
        let entry = entry.map_err(|_| ReleaseInputError::Subjects)?;
        // The entry's own type: a symlink is never followed.
        let kind = entry.file_type().map_err(|_| ReleaseInputError::Subjects)?;
        if kind.is_dir() {
            collect_files(&entry.path(), files)?;
        } else if kind.is_file() && files.len() < MAX_ARTIFACTS {
            files.push(entry.path());
        } else {
            return Err(ReleaseInputError::Subjects);
        }
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SignatureRequest {
    protocol: String,
    file_path: PathBuf,
    bundle_path: PathBuf,
    repository: String,
    workflow_path: String,
    #[serde(rename = "ref")]
    reference: String,
}

pub(crate) fn blob_signature(bytes: &[u8]) -> Result<Vec<u8>, ReleaseInputError> {
    let verifier = receipt_host::sigstore_verifier(TransparencyRequirement::PublicLog)
        .map_err(|_| ReleaseInputError::Signature)?;
    blob_signature_with(bytes, &verifier)
}

/// Verify a file signed by a GitHub Actions workflow, as a publisher signs the
/// checksum file of a release, with a public-log Sigstore bundle.
#[implements("FR-070-AC-17")]
pub(crate) fn blob_signature_with(
    bytes: &[u8],
    verifier: &dyn BundleVerifier,
) -> Result<Vec<u8>, ReleaseInputError> {
    let request: SignatureRequest = parse(bytes)?;
    if request.protocol != SIGNATURE_REQUEST_PROTOCOL
        || !receipt_host::valid_github_repository(&request.repository)
        || !request.reference.starts_with("refs/")
    {
        return Err(ReleaseInputError::Request);
    }
    let payload = read_bounded(&request.file_path)?;
    let bundle = String::from_utf8(read_bounded(&request.bundle_path)?)
        .map_err(|_| ReleaseInputError::Signature)?;
    let signer = WorkflowIdentityPolicy {
        repository: request.repository,
        workflow_path: request.workflow_path,
        references: [request.reference].into(),
        reference_prefixes: std::collections::BTreeSet::new(),
        issuer: GITHUB_ACTIONS_ISSUER.to_owned(),
        transparency: TransparencyRequirement::PublicLog,
    };
    verifier
        .verify(&payload, &bundle, &signer)
        .map_err(|_| ReleaseInputError::Signature)?;
    line(&json!({"protocol": SIGNATURE_RESULT_PROTOCOL, "status": "verified"}))
}

fn read_bounded(path: &Path) -> Result<Vec<u8>, ReleaseInputError> {
    let metadata = fs::metadata(path).map_err(|_| ReleaseInputError::Signature)?;
    if metadata.len() > MAX_SIGNED_FILE_BYTES {
        return Err(ReleaseInputError::Signature);
    }
    fs::read(path).map_err(|_| ReleaseInputError::Signature)
}

fn parse<'a, T: Deserialize<'a>>(bytes: &'a [u8]) -> Result<T, ReleaseInputError> {
    if bytes.len() > MAX_REQUEST_BYTES {
        return Err(ReleaseInputError::Request);
    }
    serde_json::from_slice(bytes).map_err(|_| ReleaseInputError::Request)
}

fn line(value: &impl Serialize) -> Result<Vec<u8>, ReleaseInputError> {
    let mut line = serde_json::to_vec(value).map_err(|_| ReleaseInputError::Request)?;
    line.push(b'\n');
    Ok(line)
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use ix_trace_rs::trace;
    use serde_json::Value;

    use super::*;

    fn subjects_of(root: &Path) -> Result<Value, ReleaseInputError> {
        let output = root.join("subjects.json");
        let request = json!({
            "protocol": SUBJECTS_REQUEST_PROTOCOL,
            "directory": root.join("artifacts"),
            "output_path": output,
        });
        artifact_subjects(request.to_string().as_bytes())?;
        Ok(serde_json::from_slice(&fs::read(output).expect("subject list")).expect("JSON"))
    }

    #[trace("FR-066-AC-9")]
    #[test]
    fn subjects_are_every_file_by_relative_name_and_refuse_symlinks_and_empty_sets() {
        let root = tempfile::tempdir().expect("root");
        let artifacts = root.path().join("artifacts");
        fs::create_dir_all(artifacts.join("nested")).expect("directories");
        let refused = subjects_of(root.path()).expect_err("an empty set");
        assert_eq!(refused.code(), "release_artifact_subject_invalid");

        fs::write(artifacts.join("b.bin"), "b").expect("artifact");
        fs::write(artifacts.join("nested/a.bin"), "a").expect("artifact");
        assert_eq!(
            subjects_of(root.path()).expect("subjects"),
            json!([
                {"name": "b.bin", "digest": {"sha256":
                    "3e23e8160039594a33894f6564e1b1348bbd7a0088d42c4acb73eeaed59c009d"}},
                {"name": "nested/a.bin", "digest": {"sha256":
                    "ca978112ca1bbdcafac231b39a23dc4da786eff8147c4e72b9807785afee48bb"}},
            ])
        );

        symlink(artifacts.join("b.bin"), artifacts.join("link")).expect("symlink");
        let refused = subjects_of(root.path()).expect_err("a symlink");
        assert_eq!(refused.code(), "release_artifact_subject_invalid");
    }

    /// Anchore's signed Syft checksum file verifies, and a changed one does
    /// not. The caller downloads both; neither is committed here.
    #[trace("FR-070-AC-17")]
    #[test]
    #[ignore = "needs Anchore's checksum file and bundle in EA_SYFT_CHECKSUMS_DIR"]
    fn the_real_syft_checksum_file_verifies_and_a_changed_one_is_refused() {
        let directory = PathBuf::from(
            std::env::var_os("EA_SYFT_CHECKSUMS_DIR").expect("EA_SYFT_CHECKSUMS_DIR"),
        );
        let checksums = directory.join("syft_1.57.1_checksums.txt");
        let bundle = directory.join("syft_1.57.1_checksums.txt.sigstore.json");
        let verify = |file: &Path, workflow_path: &str| {
            let request = json!({
                "protocol": SIGNATURE_REQUEST_PROTOCOL,
                "file_path": file,
                "bundle_path": bundle,
                "repository": "anchore/syft",
                "workflow_path": workflow_path,
                "ref": "refs/heads/main",
            });
            blob_signature(request.to_string().as_bytes()).is_ok()
        };
        assert!(verify(&checksums, ".github/workflows/release.yaml"));
        assert!(!verify(&checksums, ".github/workflows/other.yaml"));
        let root = tempfile::tempdir().expect("root");
        let changed = root.path().join("checksums.txt");
        let mut bytes = fs::read(&checksums).expect("checksums");
        bytes.push(b'\n');
        fs::write(&changed, bytes).expect("changed copy");
        assert!(!verify(&changed, ".github/workflows/release.yaml"));
    }
}
