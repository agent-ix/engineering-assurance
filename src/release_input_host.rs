// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! The inputs the release workflow checks before it uses them: the subject
//! list of the downloaded artifacts and the SBOM to sign (FR-066), and the
//! signed checksum file of the SBOM tool.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
};

use engineering_assurance::{
    attestation_signing::{BundleVerifier, TransparencyRequirement, WorkflowIdentityPolicy},
    identifiers::GITHUB_ACTIONS_ISSUER,
    release::{MAX_SBOM_BYTES, SbomArtifact},
};
use ix_trace_rs::implements;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::{receipt_host, release_host};

const SUBJECTS_REQUEST_PROTOCOL: &str = "engineering-assurance.artifact-subjects-request/v1";
const SUBJECTS_RESULT_PROTOCOL: &str = "engineering-assurance.artifact-subjects-result/v1";
const SIGNATURE_REQUEST_PROTOCOL: &str = "engineering-assurance.blob-signature-verify-request/v1";
const SIGNATURE_RESULT_PROTOCOL: &str = "engineering-assurance.blob-signature-verify-result/v1";
const EXPORT_REQUEST_PROTOCOL: &str = "engineering-assurance.release-sbom-export-request/v1";
const EXPORT_RESULT_PROTOCOL: &str = "engineering-assurance.release-sbom-export-result/v1";
const CHECK_REQUEST_PROTOCOL: &str = "engineering-assurance.release-inputs-check-request/v1";
const CHECK_RESULT_PROTOCOL: &str = "engineering-assurance.release-inputs-check-result/v1";
/// How many differing names a refusal lists.
const MAX_NAMED: usize = 10;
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
    #[error("the SBOM the release record names cannot be read at the release commit")]
    RecordSbomUnreadable,
    #[error("the downloaded artifacts are not the files the verification saw: {0}")]
    ArtifactsChanged(String),
    #[error("the built SBOM is not the one the SBOM job made from the verified files")]
    BuiltSbomChanged,
    #[error(
        "the {0} is not a CycloneDX document with bomFormat, specVersion and, in the release record, serialNumber"
    )]
    SbomInvalid(&'static str),
    #[error(
        "the SBOM of the release record and the SBOM of the built files list other components: {0}"
    )]
    SbomMismatch(String),
}

impl ReleaseInputError {
    pub(crate) const fn code(&self) -> &'static str {
        match self {
            Self::Request => "release_input_request_invalid",
            Self::Subjects => "release_artifact_subject_invalid",
            Self::Signature => "blob_signature_invalid",
            Self::RecordSbomUnreadable => "release_sbom_unreadable",
            Self::ArtifactsChanged(_) => "release_artifacts_changed",
            Self::BuiltSbomChanged => "release_built_sbom_changed",
            Self::SbomInvalid(_) => "release_sbom_invalid",
            Self::SbomMismatch(_) => "release_sbom_mismatch",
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
    let subjects = subjects_below(&request.directory)?;
    let document = serde_json::to_vec(&subjects).map_err(|_| ReleaseInputError::Subjects)?;
    fs::write(&request.output_path, document).map_err(|_| ReleaseInputError::Subjects)?;
    line(&json!({
        "protocol": SUBJECTS_RESULT_PROTOCOL,
        "status": "written",
        "count": subjects.len(),
    }))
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ExportRequest {
    protocol: String,
    repository: PathBuf,
    release_result_path: PathBuf,
    output_path: PathBuf,
}

/// The members read from the line `release-verify` wrote.
#[derive(Deserialize)]
struct VerifiedRelease {
    status: String,
    release_commit: String,
    release: VerifiedRecord,
}

#[derive(Deserialize)]
struct VerifiedRecord {
    sbom_artifact: Option<SbomArtifact>,
}

/// Write the bytes of the SBOM a released record names, as the release commit
/// holds them. Without a named SBOM nothing is written.
#[implements("FR-066-AC-11")]
pub(crate) fn release_sbom_export(bytes: &[u8]) -> Result<Vec<u8>, ReleaseInputError> {
    let request: ExportRequest = parse(bytes)?;
    if request.protocol != EXPORT_REQUEST_PROTOCOL {
        return Err(ReleaseInputError::Request);
    }
    let verified: VerifiedRelease = fs::read(&request.release_result_path)
        .ok()
        .and_then(|result| serde_json::from_slice(&result).ok())
        .filter(|result: &VerifiedRelease| result.status == "released")
        .ok_or(ReleaseInputError::Request)?;
    let Some(artifact) = verified.release.sbom_artifact else {
        return line(&json!({"protocol": EXPORT_RESULT_PROTOCOL, "status": "none"}));
    };
    let object = format!("{}:{}", verified.release_commit, artifact.artifact_ref());
    let committed = release_host::git(&request.repository, &["cat-file", "blob", &object])
        .ok()
        .filter(|output| {
            output.status.success()
                && artifact.matches_bytes(
                    artifact.artifact_ref(),
                    artifact.media_type(),
                    &output.stdout,
                )
        })
        .ok_or(ReleaseInputError::RecordSbomUnreadable)?;
    fs::write(&request.output_path, committed.stdout)
        .map_err(|_| ReleaseInputError::RecordSbomUnreadable)?;
    line(&json!({"protocol": EXPORT_RESULT_PROTOCOL, "status": "written"}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CheckRequest {
    protocol: String,
    artifact_directory: PathBuf,
    verified_subjects_path: PathBuf,
    scanned_subjects_sha256: String,
    built_sbom_path: PathBuf,
    built_sbom_sha256: String,
    /// The export of the `verify` job; no file there means the record names none.
    record_sbom_path: PathBuf,
    output_sbom_path: PathBuf,
}

/// Compare what the signing job downloaded with what was verified, and write
/// the SBOM it is to sign: the record's when it names one, else the built one.
#[implements("FR-066-AC-10", "FR-066-AC-11")]
pub(crate) fn release_inputs_check(bytes: &[u8]) -> Result<Vec<u8>, ReleaseInputError> {
    let request: CheckRequest = parse(bytes)?;
    if request.protocol != CHECK_REQUEST_PROTOCOL {
        return Err(ReleaseInputError::Request);
    }
    let verified =
        fs::read(&request.verified_subjects_path).map_err(|_| ReleaseInputError::Subjects)?;
    compare_subjects(&request.artifact_directory, &verified)?;
    if sha256_hex(&verified) != request.scanned_subjects_sha256 {
        return Err(ReleaseInputError::BuiltSbomChanged);
    }
    let built = read_sbom(&request.built_sbom_path)
        .map_err(|_| ReleaseInputError::SbomInvalid("built SBOM"))?;
    if sha256_hex(&built) != request.built_sbom_sha256 {
        return Err(ReleaseInputError::BuiltSbomChanged);
    }
    let (source, signed) = match read_sbom(&request.record_sbom_path) {
        Ok(record) => {
            compare_components(&record, &built)?;
            ("release_record", record)
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => ("workflow", built),
        Err(_) => return Err(ReleaseInputError::SbomInvalid("SBOM of the release record")),
    };
    fs::write(&request.output_sbom_path, signed).map_err(|_| ReleaseInputError::Request)?;
    line(&json!({"protocol": CHECK_RESULT_PROTOCOL, "status": "checked", "sbom_source": source}))
}

fn compare_subjects(directory: &Path, verified: &[u8]) -> Result<(), ReleaseInputError> {
    let verified: Vec<ArtifactSubject> =
        serde_json::from_slice(verified).map_err(|_| ReleaseInputError::Subjects)?;
    let verified: BTreeMap<String, String> = verified
        .into_iter()
        .map(|subject| (subject.name, subject.digest.sha256))
        .collect();
    let found: BTreeMap<String, String> = subjects_below(directory)?
        .into_iter()
        .map(|subject| (subject.name, subject.digest.sha256))
        .collect();
    let changed: BTreeSet<&String> = verified
        .keys()
        .chain(found.keys())
        .filter(|name| verified.get(*name) != found.get(*name))
        .collect();
    if changed.is_empty() {
        Ok(())
    } else {
        Err(ReleaseInputError::ArtifactsChanged(named(changed.iter())))
    }
}

fn read_sbom(path: &Path) -> io::Result<Vec<u8>> {
    if fs::metadata(path)?.len() > MAX_SBOM_BYTES {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    fs::read(path)
}

/// `type`, `name`, `version` and `purl` of a component.
type Component = [String; 4];

fn compare_components(record: &[u8], built: &[u8]) -> Result<(), ReleaseInputError> {
    let record = components(record, true)
        .ok_or(ReleaseInputError::SbomInvalid("SBOM of the release record"))?;
    let built = components(built, false).ok_or(ReleaseInputError::SbomInvalid("built SBOM"))?;
    if record == built {
        return Ok(());
    }
    let shown = |only: Vec<&Component>| {
        named(
            only.iter()
                .map(|[_, name, version, _]| format!("{name} {version}")),
        )
    };
    Err(ReleaseInputError::SbomMismatch(format!(
        "only in the record [{}], only in the built files [{}]",
        shown(record.difference(&built).collect()),
        shown(built.difference(&record).collect()),
    )))
}

/// The attestation action signs no `CycloneDX` document without a serial
/// number, so the record's needs one before anything is signed.
fn components(document: &[u8], signed: bool) -> Option<BTreeSet<Component>> {
    let document: Value = serde_json::from_slice(document).ok()?;
    let stated = |member: &str| {
        document[member]
            .as_str()
            .is_some_and(|text| !text.is_empty())
    };
    if document["bomFormat"] != "CycloneDX"
        || !stated("specVersion")
        || (signed && !stated("serialNumber"))
    {
        return None;
    }
    let mut found = BTreeSet::new();
    let mut pending = vec![document.get("components")];
    while let Some(list) = pending.pop() {
        let Some(list) = list else { continue };
        for component in list.as_array()? {
            let text = |member: &str| match component.get(member) {
                None => Some(String::new()),
                Some(value) => value.as_str().map(str::to_owned),
            };
            let entry = [
                text("type")?,
                text("name")?,
                text("version")?,
                text("purl")?,
            ];
            if entry[0] != "file" {
                found.insert(entry);
            }
            pending.push(component.get("components"));
        }
    }
    Some(found)
}

fn named(names: impl Iterator<Item = impl std::fmt::Display>) -> String {
    let mut names: Vec<String> = names.map(|name| name.to_string()).collect();
    let more = names.len().saturating_sub(MAX_NAMED);
    names.truncate(MAX_NAMED);
    if more > 0 {
        names.push(format!("and {more} more"));
    }
    names.join(", ")
}

fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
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
