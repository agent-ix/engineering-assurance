// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! The inputs the release workflow checks before it uses them: the subject
//! list of the downloaded artifacts (FR-066), the SBOM it signs (FR-067) and the
//! signed checksum file of the SBOM tool.

use std::{
    ffi::OsStr,
    fs,
    io::Write as _,
    path::{Path, PathBuf},
    time::Duration,
};

use cyclonedx_bom::models::bom::Bom;
use engineering_assurance::{
    attestation_signing::{BundleVerifier, TransparencyRequirement, WorkflowIdentityPolicy},
    identifiers::GITHUB_ACTIONS_ISSUER,
    release::{MAX_SBOM_BYTES, SBOM_MEDIA_TYPE, SbomArtifact},
};
use ix_trace_rs::implements;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use thiserror::Error;

use crate::{process_host::ProcessLimits, receipt_host, verifier_tools::run_tool};

const SUBJECTS_REQUEST_PROTOCOL: &str = "engineering-assurance.artifact-subjects-request/v1";
const SUBJECTS_RESULT_PROTOCOL: &str = "engineering-assurance.artifact-subjects-result/v1";
const SIGNATURE_REQUEST_PROTOCOL: &str = "engineering-assurance.blob-signature-verify-request/v1";
const SIGNATURE_RESULT_PROTOCOL: &str = "engineering-assurance.blob-signature-verify-result/v1";
const RECORD_SBOM_REQUEST_PROTOCOL: &str = "engineering-assurance.release-record-sbom-request/v1";
const RECORD_SBOM_RESULT_PROTOCOL: &str = "engineering-assurance.release-record-sbom-result/v1";
const ATTEST_INPUTS_REQUEST_PROTOCOL: &str =
    "engineering-assurance.release-attest-inputs-request/v1";
const ATTEST_INPUTS_RESULT_PROTOCOL: &str = "engineering-assurance.release-attest-inputs-result/v1";
const SBOM_TOOL_TIMEOUT: Duration = Duration::from_secs(120);
const MAX_REQUEST_BYTES: usize = 1024 * 1024;
const MAX_SIGNED_FILE_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Debug, Error)]
pub(crate) enum ReleaseInputError {
    #[error("the request is invalid")]
    Request,
    #[error("the artifact directory is empty, unreadable or holds a symlink")]
    Subjects,
    #[error("the file does not verify under the named workflow identity")]
    Signature,
    #[error("a downloaded release file is not the file the verification listed")]
    SubjectsDiffer,
    #[error("the SBOM of the release record is absent or not the recorded bytes")]
    RecordSbom,
    #[error("the SBOM is not a CycloneDX JSON document")]
    Sbom,
    #[error("the generated SBOM cannot be read")]
    GeneratedSbom,
    #[error("the output file cannot be written")]
    Output,
}

impl ReleaseInputError {
    pub(crate) const fn code(&self) -> &'static str {
        match self {
            Self::Request => "release_input_request_invalid",
            Self::Subjects => "release_artifact_subject_invalid",
            Self::Signature => "blob_signature_invalid",
            Self::SubjectsDiffer => "release_artifact_subjects_differ",
            Self::RecordSbom => "release_record_sbom_invalid",
            Self::Sbom => "release_sbom_invalid",
            Self::GeneratedSbom => "release_generated_sbom_unreadable",
            Self::Output => "release_input_output_unwritable",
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
#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ArtifactSubject {
    /// Release-relative subject name.
    pub(crate) name: String,
    /// Structured in-toto digest object.
    pub(crate) digest: ArtifactSubjectDigest,
}

/// SHA-256 component of an in-toto subject digest.
#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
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
    let subjects = subjects_below(&request.directory)?;
    let document = serde_json::to_vec(&subjects).map_err(|_| ReleaseInputError::Subjects)?;
    fs::write(&request.output_path, document).map_err(|_| ReleaseInputError::Subjects)?;
    line(&json!({
        "protocol": SUBJECTS_RESULT_PROTOCOL,
        "status": "written",
        "count": subjects.len(),
    }))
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

/// Whether `bytes` are a `CycloneDX` JSON document of a specification version the
/// product reads (1.3 to 1.7), as the media type of a release SBOM declares.
#[implements("FR-094-AC-15", "FR-067-AC-22", "FR-067-AC-23", "FR-111-AC-4")]
pub(crate) fn is_cyclonedx_document(bytes: &[u8]) -> bool {
    let Ok(mut document) = serde_json::from_slice::<Value>(bytes) else {
        return false;
    };
    // The schema makes the document's own `version` optional from 1.5, with the
    // value 1 when absent; the parser requires it.
    if let Some(members) = document.as_object_mut()
        && matches!(
            members.get("specVersion").and_then(Value::as_str),
            Some("1.5" | "1.6" | "1.7")
        )
    {
        members.entry("version").or_insert_with(|| json!(1));
    }
    Bom::parse_json_value(document).is_ok()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RecordSbomRequest {
    protocol: String,
    repository: PathBuf,
    commit: String,
    sbom_artifact: SbomArtifact,
    output_path: PathBuf,
}

/// Write the SBOM that a verified release record binds: the bytes at the
/// release commit, only when they have the recorded digest and are a `CycloneDX`
/// document.
#[implements("FR-067-AC-22")]
pub(crate) fn record_sbom(bytes: &[u8]) -> Result<Vec<u8>, ReleaseInputError> {
    let request: RecordSbomRequest = parse(bytes)?;
    if request.protocol != RECORD_SBOM_REQUEST_PROTOCOL
        || !matches!(request.commit.len(), 40 | 64)
        || !request.commit.bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        return Err(ReleaseInputError::Request);
    }
    let artifact = &request.sbom_artifact;
    let object = format!("{}:{}", request.commit, artifact.artifact_ref());
    let blob = run_tool(
        "git",
        &[
            OsStr::new("cat-file"),
            OsStr::new("blob"),
            OsStr::new(&object),
        ],
        &request.repository,
        ProcessLimits {
            timeout: SBOM_TOOL_TIMEOUT,
            max_output_bytes: usize::try_from(MAX_SBOM_BYTES)
                .map_err(|_| ReleaseInputError::RecordSbom)?,
        },
    )
    .map_err(|_| ReleaseInputError::RecordSbom)?;
    if !blob.status.success()
        || !artifact.matches_bytes(artifact.artifact_ref(), SBOM_MEDIA_TYPE, &blob.stdout)
    {
        return Err(ReleaseInputError::RecordSbom);
    }
    if !is_cyclonedx_document(&blob.stdout) {
        return Err(ReleaseInputError::Sbom);
    }
    write_new(&request.output_path, &blob.stdout)?;
    line(&json!({
        "protocol": RECORD_SBOM_RESULT_PROTOCOL,
        "status": "written",
        "digest": artifact.digest(),
    }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AttestInputsRequest {
    protocol: String,
    artifacts_directory: PathBuf,
    subjects_path: PathBuf,
    /// Empty when the release record binds no SBOM.
    record_sbom_digest: String,
    record_sbom_path: PathBuf,
    generated_sbom_path: PathBuf,
    output_path: PathBuf,
}

/// Check the files of the signing job against what the verification retained,
/// and write the one SBOM to sign: the recorded one when the record binds one.
#[implements("FR-067-AC-23", "FR-067-AC-24", "FR-066-AC-5")]
pub(crate) fn attest_inputs(bytes: &[u8]) -> Result<Vec<u8>, ReleaseInputError> {
    let request: AttestInputsRequest = parse(bytes)?;
    if request.protocol != ATTEST_INPUTS_REQUEST_PROTOCOL {
        return Err(ReleaseInputError::Request);
    }
    let mut retained: Vec<ArtifactSubject> = read_bounded(&request.subjects_path)
        .ok()
        .and_then(|list| serde_json::from_slice(&list).ok())
        .ok_or(ReleaseInputError::SubjectsDiffer)?;
    let mut downloaded = subjects_below(&request.artifacts_directory)?;
    retained.sort();
    downloaded.sort();
    if retained != downloaded {
        return Err(ReleaseInputError::SubjectsDiffer);
    }
    let (source, sbom) = if request.record_sbom_digest.is_empty() {
        let sbom = read_bounded(&request.generated_sbom_path)
            .map_err(|_| ReleaseInputError::GeneratedSbom)?;
        if !is_cyclonedx_document(&sbom) {
            return Err(ReleaseInputError::Sbom);
        }
        ("generated", sbom)
    } else {
        let sbom =
            read_bounded(&request.record_sbom_path).map_err(|_| ReleaseInputError::RecordSbom)?;
        if ix_signet::grading::sha256_digest(&sbom) != request.record_sbom_digest {
            return Err(ReleaseInputError::RecordSbom);
        }
        ("release_record", sbom)
    };
    write_new(&request.output_path, &sbom)?;
    line(&json!({
        "protocol": ATTEST_INPUTS_RESULT_PROTOCOL,
        "status": "written",
        "sbom_source": source,
    }))
}

/// Writes `bytes` to a path that holds nothing yet, making its folder.
fn write_new(path: &Path, bytes: &[u8]) -> Result<(), ReleaseInputError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|_| ReleaseInputError::Output)?;
    }
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .and_then(|mut file| file.write_all(bytes))
        .map_err(|_| ReleaseInputError::Output)
}

fn subjects_below(directory: &Path) -> Result<Vec<ArtifactSubject>, ReleaseInputError> {
    crate::release_provenance_host::release_artifact_subjects(directory)
        .map_err(|_| ReleaseInputError::Subjects)?
        .into_iter()
        .map(|subject| {
            let sha256 = subject
                .digest
                .get("sha256")
                .cloned()
                .ok_or(ReleaseInputError::Subjects)?;
            Ok(ArtifactSubject {
                name: subject.name,
                digest: ArtifactSubjectDigest { sha256 },
            })
        })
        .collect()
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

    #[trace("FR-067-AC-22", "FR-094-AC-15")]
    #[test]
    fn a_document_without_the_optional_version_member_is_cyclonedx() {
        for spec_version in ["1.5", "1.6", "1.7"] {
            let document = json!({"bomFormat": "CycloneDX", "specVersion": spec_version});
            assert!(
                is_cyclonedx_document(document.to_string().as_bytes()),
                "{spec_version}"
            );
        }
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
