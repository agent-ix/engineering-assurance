// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Adapter for the `release-verify` command (FR-047, FR-051).
//!
//! Everything about the tag's signature, trailers and meaning is the
//! `approval-verify` adapter's result, used unchanged. This adapter reads the
//! release record and the release commit's shape against the baseline commit
//! the record names, with the
//! `signature-verify` adapter's isolated git, hands the facts to the pure
//! decision, and renders the result. It starts no process of its own, writes
//! nothing and never reads the working tree. It checks the snapshot's presence
//! and matches a declared SBOM against the bytes in the same commit.

use std::path::{Path, PathBuf};

use engineering_assurance::approval_verify::{Approval, SigningTime, TrustedTime};
use engineering_assurance::change_report::ChangeReport;
use engineering_assurance::release::{
    ApprovingMeanings, Changes, Check, Facts, MAX_SBOM_BYTES, RELEASE_RECORD_DIGEST_PREFIX, Reason,
    ReleaseMeaningsFile, SBOM_MEDIA_TYPE, SbomArtifact, frontmatter, is_change_report_valid,
    is_repository_path, reasons,
};
use engineering_assurance::signature_grade::ApprovalKind;
use engineering_assurance::signature_verify::{
    SignerAuthority, TrustSourceAddress, is_plain_revision,
};
use ix_trace_rs::implements;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

use engineering_assurance::approval_verify::{one_line, report_lines};

use crate::approval_verify_host::{GitsignEcho, ResultLine as ApprovalLine, Trust, TrustReading};
use crate::process_host::CompletedProcess;
use crate::producer_identity::ProducerIdentity;
use crate::release_range_host::{RangeError, previous_release, range_is_empty};
use crate::release_report_host::{PreviousCommit, ReportSource, report_outcome};
use crate::signature_verify_host::{
    AllowedSignersSource, CaptureFailure, GitsignRequest, LoadedGitsign, RegistryFailure,
    capture_allowed_signers, committed_optional_file, git_version, load_gitsign,
    regular_file_object, run_git, validate_gitsign,
};

const REQUEST_PROTOCOL: &str = "engineering-assurance.release-verify-request/v1";
const RESULT_PROTOCOL: &str = "engineering-assurance.release-verify-result/v1";
pub(crate) const RELEASE_SCHEMA: &str =
    include_str!("../engineering_assurance/schemas/release-frontmatter.schema.json");

// The schema has already closed the document; only the members read are typed.
#[derive(Deserialize)]
pub(crate) struct ReleaseDocument {
    pub(crate) id: String,
    name: String,
    pub(crate) baseline_commit: String,
    pub(crate) snapshot_path: String,
    pub(crate) sbom_artifact: Option<SbomArtifact>,
    pub(crate) previous_release_tag: Option<String>,
    pub(crate) change_report_path: Option<String>,
    pub(crate) decision_owner: String,
    #[serde(default)]
    accepted_anomalies: Vec<String>,
}

impl ReleaseDocument {
    /// The path of the declared SBOM.
    pub(crate) fn sbom_path(&self) -> Option<&str> {
        self.sbom_artifact.as_ref().map(SbomArtifact::artifact_ref)
    }

    /// Whether the record is valid as the record at `record_path`: its paths
    /// are distinct and the optional SBOM and change report are declared as
    /// FR-047 and FR-103 require. Both verifiers decide this here.
    pub(crate) fn is_valid_at(&self, record_path: &str) -> bool {
        self.snapshot_path != record_path
            && self
                .sbom_artifact
                .as_ref()
                .is_none_or(|artifact| artifact.is_valid_for(record_path, &self.snapshot_path))
            && is_change_report_valid(
                self.previous_release_tag.as_deref(),
                self.change_report_path.as_deref(),
                (record_path, &self.snapshot_path, self.sbom_path()),
            )
    }
}

/// Git could not be run or its answer could not be read.
#[derive(Clone, Copy, Debug)]
pub(crate) struct GitFailure;

pub(crate) fn git(repository: &Path, arguments: &[&str]) -> Result<CompletedProcess, GitFailure> {
    let output = run_git(repository, arguments).map_err(|_| GitFailure)?;
    // 0 and 1 answer these reads; any other end is a failure with a reason.
    if output.status.code().is_none_or(|code| code > 1) {
        crate::process_host::report_failure("git", Ok(&output));
    }
    Ok(output)
}

/// The object id git resolves `expression` to, or `None` when it names nothing.
pub(crate) fn object_id(repository: &Path, expression: &str) -> Result<Option<String>, GitFailure> {
    let output = git(
        repository,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            "--end-of-options",
            expression,
        ],
    )?;
    match output.status.code() {
        Some(0) => {}
        // `--verify --quiet` exits 1 when the expression names nothing.
        Some(1) => return Ok(None),
        _ => return Err(GitFailure),
    }
    let text = String::from_utf8(output.stdout).map_err(|_| GitFailure)?;
    let id = text.trim_end_matches('\n');
    Ok((!id.is_empty() && id.bytes().all(|b| b.is_ascii_hexdigit())).then(|| id.to_owned()))
}

/// The commit `revision` peels to.
pub(crate) fn commit_of(repository: &Path, revision: &str) -> Result<Option<String>, GitFailure> {
    object_id(repository, &format!("{revision}^{{commit}}"))
}

/// The id of the object at `path` in `commit`.
fn object_at(repository: &Path, commit: &str, path: &str) -> Result<Option<String>, GitFailure> {
    object_id(repository, &format!("{commit}:{path}"))
}

/// The bytes of the blob `id`, or `None` when the object is not a blob.
fn blob(repository: &Path, id: &str) -> Result<Option<Vec<u8>>, GitFailure> {
    let kind = git(repository, &["cat-file", "-t", id])?;
    if !kind.status.success() {
        return Err(GitFailure);
    }
    if kind.stdout != b"blob\n" {
        return Ok(None);
    }
    let content = git(repository, &["cat-file", "blob", id])?;
    if content.status.success() {
        Ok(Some(content.stdout))
    } else {
        Err(GitFailure)
    }
}

fn is_valid(schema: &str, instance: &Value) -> bool {
    let Ok(schema) = serde_json::from_str::<Value>(schema) else {
        return false;
    };
    jsonschema::options()
        .offline()
        .should_validate_formats(true)
        .build(&schema)
        .is_ok_and(|validator| validator.is_valid(instance))
}

/// The frontmatter of a Markdown document that satisfies `schema`, as typed.
pub(crate) fn document<T: for<'de> Deserialize<'de>>(bytes: &[u8], schema: &str) -> Option<T> {
    let text = std::str::from_utf8(bytes).ok()?;
    let value = engineering_assurance::structured_yaml::parse_unambiguous_yaml_json(
        frontmatter(text)?.as_bytes(),
    )?;
    if !is_valid(schema, &value) {
        return None;
    }
    serde_json::from_value(value).ok()
}

/// Whether `path` exists at `commit`, with git object access (FR-051).
pub(crate) fn path_exists_at(
    repository: &Path,
    commit: &str,
    path: &str,
) -> Result<bool, GitFailure> {
    object_at(repository, commit, path).map(|id| id.is_some())
}

/// Lists one exact path using tree metadata. In particular, a gitlink can be
/// listed even if its referenced commit is absent from this repository.
fn tree_entry(repository: &Path, commit: &str, path: &str) -> Result<Vec<u8>, GitFailure> {
    let listing = git(
        repository,
        &[
            "--literal-pathspecs",
            "ls-tree",
            "-z",
            "--full-tree",
            commit,
            "--",
            path,
        ],
    )?;
    if !listing.status.success() {
        return Err(GitFailure);
    }
    Ok(listing.stdout)
}

/// Whether `path` can be added as a regular file. An existing path or its
/// nearest existing ancestor as a non-tree blocks the addition.
#[implements("FR-094-AC-10")]
pub(crate) fn can_add_file_at(
    repository: &Path,
    commit: &str,
    path: &str,
) -> Result<bool, GitFailure> {
    if !tree_entry(repository, commit, path)?.is_empty() {
        return Ok(false);
    }
    for (separator, _) in path.match_indices('/').rev() {
        let entry = tree_entry(repository, commit, &path[..separator])?;
        if !entry.is_empty() {
            return Ok(entry.starts_with(b"040000 tree "));
        }
    }
    Ok(true)
}

/// Whether the repository is a shallow clone, which shows a release commit with
/// no parent.
pub(crate) fn is_shallow(repository: &Path) -> Result<bool, GitFailure> {
    let output = git(repository, &["rev-parse", "--is-shallow-repository"])?;
    if !output.status.success() {
        return Err(GitFailure);
    }
    match output.stdout.as_slice() {
        b"true\n" => Ok(true),
        b"false\n" => Ok(false),
        _ => Err(GitFailure),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    protocol: String,
    repository: PathBuf,
    tag: String,
    record_path: String,
    allowed_signers: String,
    gitsign: Option<GitsignRequest>,
    identity_registry: Option<String>,
    /// Set by a caller that issues on the result.
    #[serde(default)]
    require_current_signer: bool,
    /// How long the signer must stay valid, for a caller whose later steps issue.
    current_signer_for_seconds: Option<u32>,
    /// Set by a caller that lets only some meanings approve.
    #[serde(default, deserialize_with = "present")]
    approving_meanings: Option<MeaningsSource>,
}

/// Where the approving meanings come from.
#[derive(Deserialize)]
#[serde(untagged)]
enum MeaningsSource {
    Listed(ApprovingMeanings),
    /// The `<rev>:<path>` address of a committed file.
    Committed(String),
}

/// A member that is there has a value; a `null` is not an absent member.
fn present<'de, D>(deserializer: D) -> Result<Option<MeaningsSource>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    MeaningsSource::deserialize(deserializer).map(Some)
}

/// The meanings the request lets approve; `None` when it names none. Only a
/// commit that was read and has no such file gives the default list.
#[implements("FR-047-AC-29")]
fn approving_meanings(request: &Request) -> Result<Option<ApprovingMeanings>, ReleaseVerifyError> {
    let address = match &request.approving_meanings {
        None => return Ok(None),
        Some(MeaningsSource::Listed(listed)) => return Ok(Some(listed.clone())),
        Some(MeaningsSource::Committed(address)) => address,
    };
    if TrustSourceAddress::parse(address).is_none() {
        return Err(ReleaseVerifyError::Invalid);
    }
    let file = committed_meanings_file(&request.repository, address).map_err(|()| {
        ReleaseVerifyError::ApprovingMeanings {
            address: address.clone(),
        }
    })?;
    Ok(Some(
        file.map_or_else(ApprovingMeanings::without_a_file, |file| file.release_tag),
    ))
}

/// The meanings file at the `<rev>:<path>` address; `None` when the commit was
/// read and has no such file.
#[implements("FR-047-AC-29", "FR-067-AC-20")]
pub(crate) fn committed_meanings_file(
    repository: &Path,
    address: &str,
) -> Result<Option<ReleaseMeaningsFile>, ()> {
    let source = TrustSourceAddress::parse(address).ok_or(())?;
    let content = committed_optional_file(repository, &source).map_err(|_| ())?;
    let Some(content) = content else {
        return Ok(None);
    };
    // Serde also reads a struct from a list of its values.
    if !content.trim_start().starts_with('{') {
        return Err(());
    }
    serde_json::from_str::<ReleaseMeaningsFile>(&content)
        .map(Some)
        .map_err(|_| ())
}

/// The longest time a caller may ask a signer to stay valid: one day.
const MAX_CURRENT_SIGNER_SECONDS: u32 = 86_400;

/// Typed refusal that produces no verdict.
#[derive(Debug, Error)]
pub(crate) enum ReleaseVerifyError {
    /// The request is not readable JSON.
    #[error("release-verify request is not readable JSON")]
    Unreadable,
    /// The request is JSON that is not an exact release-verify request.
    #[error("release-verify request is not an exact release-verify request")]
    Invalid,
    /// The allowed-signers file is not a readable regular UTF-8 file of at most 1 MiB.
    #[error(
        "release-verify allowed-signers file is not a readable UTF-8 regular file of at most 1 MiB"
    )]
    AllowedSigners,
    /// The temporary folder cannot hold the private copy of the signer list.
    #[error("release-verify cannot write its temporary folder")]
    TemporaryFolder,
    /// Git could not answer a read the verdict needs.
    #[error("release-verify could not read the repository with git")]
    GitFailed,
    /// The `gitsign` member names a person, which only the identity registry may do.
    #[error("release-verify gitsign member must not carry a principal")]
    GitsignPrincipal,
    /// The identity registry source is invalid or its content is unusable.
    #[error("release-verify identity registry is not a usable committed registry")]
    IdentityRegistry,
    /// The committed list of approving meanings cannot be read or used.
    #[error(
        "release-verify cannot use `{address}`, the file that names the meanings that approve a release; it must be a regular file in a readable commit, a JSON object with exactly the members protocol (`engineering-assurance.release-meanings/v1`) and release_tag, a list of at least one meaning, and optionally roles, a list for each role"
    )]
    ApprovingMeanings {
        /// The address the request gives.
        address: String,
    },
    /// The repository is a shallow clone.
    #[error("release-verify repository is shallow")]
    Shallow,
    /// The result cannot be encoded.
    #[error("release-verify result cannot be encoded")]
    ResultEncoding,
}

impl ReleaseVerifyError {
    /// Stable machine error code.
    pub(crate) const fn code(&self) -> &'static str {
        match self {
            Self::Unreadable => "release_verify_request_unreadable",
            Self::Invalid => "release_verify_request_invalid",
            Self::AllowedSigners => "release_verify_allowed_signers_invalid",
            Self::TemporaryFolder => "release_verify_temporary_folder_unwritable",
            Self::GitFailed => "release_verify_git_failed",
            Self::GitsignPrincipal => "release_verify_gitsign_principal_refused",
            Self::IdentityRegistry => "release_verify_identity_registry_invalid",
            Self::ApprovingMeanings { .. } => "release_verify_approving_meanings_invalid",
            Self::Shallow => "release_verify_repository_shallow",
            Self::ResultEncoding => "release_verify_result_encoding_failed",
        }
    }
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
enum Status {
    Released,
    NotReleased,
}

#[derive(Serialize)]
struct ReleaseInfo<'a> {
    id: &'a str,
    name: &'a str,
    snapshot_path: &'a str,
    snapshot_contents: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    sbom_artifact: Option<&'a SbomArtifact>,
}

/// The person, meaning and signing time of a released decision.
#[derive(Serialize)]
struct DecisionInfo<'a> {
    approver: &'a str,
    meaning: &'a [String],
    #[serde(flatten)]
    signing_time: &'a SigningTime,
    #[serde(flatten)]
    trusted_time: &'a TrustedTime,
}

#[derive(Serialize)]
struct ResultLine<'a> {
    protocol: &'static str,
    #[serde(flatten)]
    producer: ProducerIdentity,
    status: Status,
    tag: &'a str,
    /// The trust of the run, kept on every verdict, including one with no `approval`.
    trust: Trust<'a>,
    reasons: Vec<Reason>,
    #[serde(skip_serializing_if = "Option::is_none")]
    approval: Option<ApprovalLine<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    release: Option<ReleaseInfo<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    release_commit: Option<&'a str>,
    /// The placement and baseline check of the change report the record names.
    #[serde(skip_serializing_if = "Option::is_none")]
    change_report: Option<ChangeReport>,
    #[serde(skip_serializing_if = "Option::is_none")]
    baseline_commit: Option<&'a str>,
    #[serde(flatten)]
    decision: Option<DecisionInfo<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    accepted_anomalies: Option<&'a [String]>,
    /// The later time at which the signer is valid too, when the caller asked.
    #[serde(skip_serializing_if = "Option::is_none")]
    signer_current_until: Option<String>,
    /// The meanings the caller let approve.
    #[serde(skip_serializing_if = "Option::is_none")]
    approving_meanings: Option<&'a ApprovingMeanings>,
}

impl<'a> ResultLine<'a> {
    fn not_released(
        tag: &'a str,
        trust: Trust<'a>,
        reasons: Vec<Reason>,
        producer: ProducerIdentity,
    ) -> Self {
        Self {
            protocol: RESULT_PROTOCOL,
            status: Status::NotReleased,
            tag,
            trust,
            producer,
            reasons,
            approval: None,
            release: None,
            release_commit: None,
            change_report: None,
            baseline_commit: None,
            decision: None,
            accepted_anomalies: None,
            signer_current_until: None,
            approving_meanings: None,
        }
    }

    /// The members of a `released` result.
    #[implements("FR-047-AC-25", "FR-047-AC-23")]
    fn mark_released(
        &mut self,
        record: &'a ReleaseDocument,
        release_commit: &'a str,
        baseline_commit: &'a str,
        approved: &'a Approval,
    ) {
        self.status = Status::Released;
        self.release = Some(ReleaseInfo {
            id: &record.id,
            name: &record.name,
            snapshot_path: &record.snapshot_path,
            snapshot_contents: "not_read",
            sbom_artifact: record.sbom_artifact.as_ref(),
        });
        self.release_commit = Some(release_commit);
        self.baseline_commit = Some(baseline_commit);
        self.decision = Some(DecisionInfo {
            approver: &approved.approver,
            meaning: &approved.meaning,
            signing_time: &approved.signing_time,
            trusted_time: &approved.trusted_time,
        });
        self.accepted_anomalies = Some(&record.accepted_anomalies);
    }
}

/// Runs one request document and returns the result line.
#[implements("FR-047-AC-18")]
pub(crate) fn execute(bytes: &[u8]) -> Result<Vec<u8>, ReleaseVerifyError> {
    execute_with_report(bytes).map(|(line, _)| line)
}

/// What a reason about the signer means and what the reader can do.
fn explanation(reason: &str) -> Option<&'static str> {
    Some(match reason {
        "untrusted_signer" => {
            "the signer list does not list the key or identity that signed the release tag, or the key was outside its validity dates at the date the tag claims. Sign the release tag again with a listed key that is valid now."
        }
        "second_signature_bad" => {
            "the second signature of the release tag is malformed, or its key is not listed for the signer, was outside its validity dates at the date the tag claims, or also made the first signature. Sign the release tag again with two listed keys that are valid now."
        }
        "signer_not_current" => {
            "a key that signed the release tag is outside its validity dates now. Sign the release tag again with a key that is valid now."
        }
        "signer_expires_soon" => {
            "a key that signed the release tag is valid now, but it expires before the time until which the caller needs it; the release attestation workflow needs one hour. Sign the release tag again with a key or certificate that is valid for longer."
        }
        "signer_check_incomplete" => {
            "the check of the validity dates did not finish. This says nothing about the key. Run it again; if it does not finish again, check ssh-keygen and the temporary folder."
        }
        "gitsign_signer_not_accepted" => {
            "the release tag is signed with gitsign, whose signer has no entry in the signer list. Sign the release tag again with a listed SSH key that is valid now."
        }
        "meaning_not_approving" => {
            "the release tag states a meaning that is not in the list of approving meanings. If these words approve a release, add them to the list exactly as written."
        }
        _ => return None,
    })
}

/// One line for each reason of a `release-verify` result: the reason and, when it
/// is about the signer, its explanation.
#[implements("FR-047-AC-32", "FR-067-AC-17", "FR-111-AC-15")]
pub(crate) fn refusal_lines(result: &Value) -> Vec<String> {
    result["reasons"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|reason| {
            explanation(reason).map_or_else(
                || reason.to_owned(),
                |explanation| format!("{reason}: {explanation}"),
            )
        })
        .collect()
}

/// Runs one request and returns its machine line and report from the same typed verdict.
#[implements("FR-047-AC-20", "FR-047-AC-35")]
pub(crate) fn execute_with_report(bytes: &[u8]) -> Result<(Vec<u8>, String), ReleaseVerifyError> {
    let producer = ProducerIdentity::sample().ok_or(ReleaseVerifyError::ResultEncoding)?;
    let value: Value = serde_json::from_slice(bytes).map_err(|_| ReleaseVerifyError::Unreadable)?;
    let request: Request =
        serde_json::from_value(value).map_err(|_| ReleaseVerifyError::Invalid)?;
    if request.protocol != REQUEST_PROTOCOL
        || !request.repository.is_absolute()
        || !is_plain_revision(&request.tag)
        || !is_repository_path(&request.record_path)
        || request.record_path.starts_with('-')
        || request.current_signer_for_seconds.is_some_and(|seconds| {
            !request.require_current_signer || !(1..=MAX_CURRENT_SIGNER_SECONDS).contains(&seconds)
        })
    {
        return Err(ReleaseVerifyError::Invalid);
    }
    let source =
        AllowedSignersSource::parse(&request.allowed_signers).ok_or(ReleaseVerifyError::Invalid)?;

    let input = validate_gitsign(
        request.gitsign.as_ref(),
        request.identity_registry.as_deref(),
    )
    .map_err(|error| {
        error.refusal(
            ReleaseVerifyError::Invalid,
            ReleaseVerifyError::GitsignPrincipal,
        )
    })?;
    if let Some(MeaningsSource::Committed(address)) = &request.approving_meanings
        && TrustSourceAddress::parse(address).is_none()
    {
        return Err(ReleaseVerifyError::Invalid);
    }
    let allowed_signers =
        capture_allowed_signers(&request.repository, &source).map_err(|failure| match failure {
            CaptureFailure::Invalid => ReleaseVerifyError::AllowedSigners,
            CaptureFailure::TemporaryFolder => ReleaseVerifyError::TemporaryFolder,
            CaptureFailure::Git(_) => ReleaseVerifyError::GitFailed,
        })?;
    let git_version = git_version(&request.repository);
    let reading = TrustReading {
        requested: &request.allowed_signers,
        snapshot: &allowed_signers,
        git_version: git_version.as_deref(),
    };
    let gitsign = input
        .map(|input| load_gitsign(&request.repository, input))
        .transpose()
        .map_err(|failure| match failure {
            RegistryFailure::Invalid => ReleaseVerifyError::IdentityRegistry,
            RegistryFailure::Git(_) => ReleaseVerifyError::GitFailed,
        })?;
    if is_shallow(&request.repository).map_err(|_| ReleaseVerifyError::GitFailed)? {
        return Err(ReleaseVerifyError::Shallow);
    }
    let approving = approving_meanings(&request)?;
    let (mut line, report) = match verify(
        &request,
        reading,
        gitsign.as_ref(),
        approving.as_ref(),
        producer,
    ) {
        Ok(line) => line,
        Err(VerifyError::Git) => return Err(ReleaseVerifyError::GitFailed),
        Err(VerifyError::Encoding) => return Err(ReleaseVerifyError::ResultEncoding),
    };
    line.push(b'\n');
    Ok((line, report))
}

pub(crate) enum VerifyError {
    Git,
    Encoding,
}

impl From<GitFailure> for VerifyError {
    fn from(_: GitFailure) -> Self {
        Self::Git
    }
}

#[implements("FR-047-AC-20", "FR-047-AC-35")]
fn encode_with_report(result: &ResultLine<'_>) -> Result<(Vec<u8>, String), VerifyError> {
    use std::fmt::Write as _;

    let line = serde_json::to_vec(result).map_err(|_| VerifyError::Encoding)?;
    let mut report = String::new();
    let status = match result.status {
        Status::Released => "released",
        Status::NotReleased => "not_released",
    };
    writeln!(report, "Engineering Assurance release verification")
        .map_err(|_| VerifyError::Encoding)?;
    writeln!(report, "Tag: {}", one_line(result.tag)).map_err(|_| VerifyError::Encoding)?;
    writeln!(report, "Verdict: {status}").map_err(|_| VerifyError::Encoding)?;
    writeln!(report, "Generated at: {}", result.producer.generated_at())
        .map_err(|_| VerifyError::Encoding)?;
    let approval = result.approval.as_ref();
    let approval = approval.and_then(|line| line.assessment().approval());
    for (label, value) in approval.into_iter().flat_map(report_lines) {
        let (first, rest) = label.split_at(1);
        let first = first.to_ascii_uppercase();
        writeln!(report, "{first}{rest}: {}", one_line(&value))
            .map_err(|_| VerifyError::Encoding)?;
    }
    if let Some(release) = &result.release {
        writeln!(
            report,
            "Release snapshot: {} (contents not read)",
            one_line(release.snapshot_path)
        )
        .map_err(|_| VerifyError::Encoding)?;
    }
    if result.reasons.is_empty() {
        writeln!(report, "Failure reasons: none").map_err(|_| VerifyError::Encoding)?;
    } else {
        writeln!(report, "Failure reasons:").map_err(|_| VerifyError::Encoding)?;
        for reason in &result.reasons {
            writeln!(
                report,
                "- {}",
                serde_json::to_string(reason).map_err(|_| VerifyError::Encoding)?
            )
            .map_err(|_| VerifyError::Encoding)?;
        }
    }
    writeln!(
        report,
        "This report records the verifier result; it is not an additional decision."
    )
    .map_err(|_| VerifyError::Encoding)?;
    Ok((line, report))
}

/// The changes a commit makes against its first parent, as `(status, path bytes)`.
fn changes(
    repository: &Path,
    commit: &str,
    first_parent: Option<&str>,
) -> Result<Vec<(u8, Vec<u8>)>, GitFailure> {
    let mut arguments = vec![
        "diff-tree",
        "-r",
        "-z",
        "--raw",
        "--no-renames",
        "--no-commit-id",
    ];
    match first_parent {
        Some(parent) => arguments.extend([parent, commit]),
        None => arguments.extend(["--root", commit]),
    }
    let output = git(repository, &arguments)?;
    if !output.status.success() {
        return Err(GitFailure);
    }
    let mut parts = output
        .stdout
        .split(|byte| *byte == 0)
        .filter(|part| !part.is_empty());
    let mut found = Vec::new();
    while let Some(meta) = parts.next() {
        let status = *meta.last().ok_or(GitFailure)?;
        let path = parts.next().ok_or(GitFailure)?;
        found.push((status, path.to_vec()));
    }
    Ok(found)
}

/// What git says about the release commit against the baseline commit.
struct Shape {
    child_of_baseline: Option<bool>,
    changes: Changes,
    snapshot_present_at_baseline: Option<bool>,
    sbom_added: bool,
    report_added: bool,
    /// The one parent of the release commit; `None` for a root or merge commit.
    parent: Option<String>,
}

/// The paths a release commit may add.
struct ReleasePaths<'a> {
    record: &'a str,
    snapshot: &'a str,
    sbom: Option<&'a str>,
    change_report: Option<&'a str>,
}

#[implements("FR-047-AC-6", "FR-051-AC-3", "FR-103-AC-4")]
fn commit_shape(
    repository: &Path,
    release_commit: &str,
    baseline_commit: Option<&str>,
    paths: &ReleasePaths<'_>,
) -> Result<Shape, VerifyError> {
    let ReleasePaths {
        record: record_path,
        snapshot: snapshot_path,
        sbom: sbom_path,
        change_report: report_path,
    } = *paths;
    let parents = git(
        repository,
        &[
            "rev-list",
            "--parents",
            "-n",
            "1",
            "--end-of-options",
            release_commit,
        ],
    )?;
    if !parents.status.success() {
        return Err(VerifyError::Git);
    }
    let parents = String::from_utf8(parents.stdout).map_err(|_| GitFailure)?;
    let parents: Vec<&str> = parents.split_whitespace().skip(1).collect();
    let changed = changes(repository, release_commit, parents.first().copied())?;
    let added = |path: &str| {
        changed
            .iter()
            .any(|(status, name)| *status == b'A' && name == path.as_bytes())
    };
    let snapshot_present_at_baseline = baseline_commit
        .map(|commit| object_at(repository, commit, snapshot_path).map(|id| id.is_some()))
        .transpose()?;
    Ok(Shape {
        child_of_baseline: baseline_commit.map(|commit| parents == [commit]),
        changes: Changes {
            only_record_and_snapshot: changed.iter().all(|(_, name)| {
                name == record_path.as_bytes()
                    || name == snapshot_path.as_bytes()
                    || sbom_path.is_some_and(|path| name == path.as_bytes())
                    || report_path.is_some_and(|path| name == path.as_bytes())
            }),
            record_added: added(record_path),
            snapshot_added: added(snapshot_path),
        },
        snapshot_present_at_baseline,
        sbom_added: sbom_path.is_some_and(added),
        report_added: report_path.is_some_and(added),
        parent: match parents.as_slice() {
            [parent] => Some((*parent).to_owned()),
            _ => None,
        },
    })
}

/// The Git objects of a repository, read with git processes.
struct GitObjects<'a>(&'a Path);

impl ReportSource for GitObjects<'_> {
    type File = String;
    type Failure = VerifyError;

    fn is_present_at(&self, commit: &str, path: &str) -> Result<bool, VerifyError> {
        Ok(object_at(self.0, commit, path)?.is_some())
    }

    fn regular_file(&self, commit: &str, path: &str) -> Result<Option<String>, VerifyError> {
        let listing = tree_entry(self.0, commit, path)?;
        Ok(regular_file_object(&listing, path))
    }

    fn read(&self, file: &String) -> Result<Vec<u8>, VerifyError> {
        blob(self.0, file)?.ok_or(VerifyError::Git)
    }

    fn previous_release(&self, tag: &str) -> Result<Option<PreviousCommit>, VerifyError> {
        match previous_release(self.0, tag) {
            Ok(previous) => Ok(Some(previous)),
            Err(RangeError::TagUnknown | RangeError::NotReleaseCommit) => Ok(None),
            Err(_) => Err(VerifyError::Git),
        }
    }

    fn follows(&self, baseline: &str, previous: &str) -> Result<bool, VerifyError> {
        match range_is_empty(self.0, baseline, Some(previous)) {
            Ok(_) => Ok(true),
            Err(RangeError::NotAncestor | RangeError::NotOnFirstParent) => Ok(false),
            Err(_) => Err(VerifyError::Git),
        }
    }
}

/// Matches the declared SBOM against the regular Git blob at the same commit
/// as the Release record and snapshot. A symlink is a blob with a different mode.
#[implements("FR-047-AC-25", "FR-047-AC-22")]
fn sbom_matches(
    repository: &Path,
    release_commit: &str,
    artifact: &SbomArtifact,
) -> Result<bool, VerifyError> {
    let path = artifact.artifact_ref();
    let listing = tree_entry(repository, release_commit, path)?;
    let Some(object) = regular_file_object(&listing, path) else {
        return Ok(false);
    };
    let size = git(repository, &["cat-file", "-s", &object])?;
    if !size.status.success() {
        return Err(VerifyError::Git);
    }
    let size = std::str::from_utf8(&size.stdout)
        .ok()
        .and_then(|text| text.trim_end().parse::<u64>().ok())
        .ok_or(VerifyError::Git)?;
    if size > MAX_SBOM_BYTES {
        return Ok(false);
    }
    let bytes = git(repository, &["cat-file", "blob", &object])?;
    if !bytes.status.success() {
        return Err(VerifyError::Git);
    }
    Ok(artifact.matches_bytes(path, SBOM_MEDIA_TYPE, &bytes.stdout))
}

/// What the signatures of the tag say about its signer at the clock sample of
/// this run, as the managed signer gate asks it, and `for_seconds` later.
#[implements("FR-047-AC-27", "FR-047-AC-30", "FR-047-AC-31", "FR-047-AC-33")]
fn signer_authority(
    repository: &Path,
    tag_object: &str,
    reading: TrustReading<'_>,
    approved: &Approval,
    unix_seconds: u64,
    for_seconds: Option<u32>,
) -> Result<SignerAuthority, GitFailure> {
    let object = git(repository, &["cat-file", "tag", tag_object])?;
    if !object.status.success() {
        return Err(GitFailure);
    }
    let authority_at = |unix_seconds| {
        reading
            .snapshot
            .authority_at(&object.stdout, &approved.approver, unix_seconds)
    };
    let now = authority_at(unix_seconds);
    let Some(seconds) = for_seconds.filter(|_| now == SignerAuthority::Current) else {
        return Ok(now);
    };
    Ok(
        match authority_at(unix_seconds.saturating_add(u64::from(seconds))) {
            SignerAuthority::NotCurrent => SignerAuthority::ExpiresSoon,
            later => later,
        },
    )
}

#[implements(
    "FR-047-AC-5",
    "FR-047-AC-25",
    "FR-047-AC-22",
    "FR-047-AC-24",
    "FR-047-AC-27",
    "FR-047-AC-28"
)]
#[allow(
    clippy::too_many_lines,
    reason = "the release checks run in one fixed order over one reading"
)]
fn verify(
    request: &Request,
    reading: TrustReading<'_>,
    gitsign: Option<&LoadedGitsign>,
    approving: Option<&ApprovingMeanings>,
    producer: ProducerIdentity,
) -> Result<(Vec<u8>, String), VerifyError> {
    let echo = GitsignEcho::new(
        request.gitsign.as_ref(),
        request.identity_registry.as_deref(),
    );
    let trust = Trust::new(reading, echo, gitsign);
    let repository = request.repository.as_path();
    let tag = request
        .tag
        .strip_prefix("refs/tags/")
        .unwrap_or(&request.tag);
    let early = |check| {
        let reasons = vec![Reason::Check(check)];
        let mut result = ResultLine::not_released(tag, trust, reasons, producer.clone());
        result.approving_meanings = approving;
        encode_with_report(&result)
    };
    let Some(tag_object) = object_id(repository, &request.tag)? else {
        return early(Check::RecordUnreadable);
    };
    let Some(release_commit) = commit_of(repository, &tag_object)? else {
        return early(Check::RecordUnreadable);
    };
    let Some(record_object) = object_at(repository, &release_commit, &request.record_path)? else {
        return early(Check::RecordUnreadable);
    };
    let Some(record_bytes) = blob(repository, &record_object)? else {
        return early(Check::RecordUnreadable);
    };
    let Some(record) = document::<ReleaseDocument>(&record_bytes, RELEASE_SCHEMA)
        .filter(|record| record.is_valid_at(&request.record_path))
    else {
        return early(Check::RecordInvalid);
    };

    let digest = format!("{RELEASE_RECORD_DIGEST_PREFIX}{record_object}");
    let approval = ApprovalLine::verify(
        repository,
        &request.tag,
        (&record.id, &digest),
        reading,
        echo,
        gitsign,
        producer.clone(),
        ApprovalKind::Release,
        None,
    );
    let status = approval.assessment().status();
    let approved = approval.assessment().approval().cloned();

    let baseline_commit = commit_of(repository, &record.baseline_commit)?;
    let shape = commit_shape(
        repository,
        &release_commit,
        baseline_commit.as_deref(),
        &ReleasePaths {
            record: &request.record_path,
            snapshot: &record.snapshot_path,
            sbom: record
                .sbom_artifact
                .as_ref()
                .map(SbomArtifact::artifact_ref),
            change_report: record.change_report_path.as_deref(),
        },
    )?;
    let change_report = match (&record.change_report_path, &record.previous_release_tag) {
        (None, _) => Some(ChangeReport::Absent),
        (Some(path), Some(tag)) => shape
            .parent
            .as_deref()
            .map(|parent| {
                report_outcome(
                    &GitObjects(repository),
                    &release_commit,
                    parent,
                    (path, tag),
                    shape.report_added,
                )
            })
            .transpose()?
            .map(|outcome| ChangeReport::Named {
                path: path.clone(),
                outcome,
            }),
        (Some(_), None) => None,
    };
    let sbom_valid = if let Some(artifact) = &record.sbom_artifact {
        let in_baseline = baseline_commit
            .as_deref()
            .map(|commit| object_at(repository, commit, artifact.artifact_ref()))
            .transpose()?
            .flatten()
            .is_some();
        Some(
            !in_baseline
                && shape.sbom_added
                && sbom_matches(repository, &release_commit, artifact)?,
        )
    } else {
        None
    };
    let signer_authority = approved
        .as_ref()
        .filter(|_| request.require_current_signer)
        .map(|approved| {
            signer_authority(
                repository,
                &tag_object,
                reading,
                approved,
                producer.generated_seconds(),
                request.current_signer_for_seconds,
            )
        })
        .transpose()?;
    let facts = Facts {
        approval: status,
        approver_is_decision_owner: approved
            .as_ref()
            .is_some_and(|approval| approval.approver == record.decision_owner),
        child_of_baseline: shape.child_of_baseline,
        changes: shape.changes,
        snapshot_present_at_baseline: shape.snapshot_present_at_baseline,
        tag_object_matches: approval.refers_to_object(&tag_object),
        sbom_valid,
        change_report: match &change_report {
            Some(ChangeReport::Named { outcome, .. }) => outcome.failed_check(),
            _ => None,
        },
        signer_authority,
        meaning_approves: approved
            .as_ref()
            .zip(approving)
            .map(|(approved, approving)| approving.approve(&approved.meaning)),
    };
    let failed = reasons(&facts);
    let released = failed.is_empty();
    let signer_current_until = request
        .current_signer_for_seconds
        .filter(|_| released)
        .map(|seconds| producer.time_after(seconds).ok_or(VerifyError::Encoding))
        .transpose()?;
    let mut result = ResultLine::not_released(tag, trust, failed, producer);
    if released
        && let (Some(approved), Some(baseline_commit)) =
            (approved.as_ref(), baseline_commit.as_deref())
    {
        result.mark_released(&record, &release_commit, baseline_commit, approved);
    }
    result.approval = Some(approval);
    result.change_report = change_report;
    result.signer_current_until = signer_current_until;
    result.approving_meanings = approving;
    encode_with_report(&result)
}

#[cfg(test)]
mod child_reason_tests {
    use ix_trace_rs::trace;

    use super::*;
    use crate::process_host::{broken_repository, take_reports};

    #[trace("FR-120-AC-3")]
    #[test]
    fn a_failed_git_read_of_release_verify_shows_gits_reason() {
        let directory = tempfile::tempdir().expect("directory");
        take_reports();
        broken_repository(directory.path());
        assert!(git(directory.path(), &["rev-parse", "HEAD"]).is_ok());
        let reports = take_reports();
        assert!(reports.contains("stand-in-git-dir"), "{reports}");
    }
}
