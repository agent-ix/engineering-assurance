// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Git, `ssh-keygen` and `gitsign` adapter for the `signature-verify` command
//! (FR-036, FR-040).
//!
//! A CMS-signed object is never given to git: the adapter checks that the
//! repository sets no `gitsign.*` key, then runs `gitsign verify` or
//! `gitsign verify-tag` in the exit-status procedure the classifier drives.
//!
//! The adapter reads the allowed-signers file, then runs `git verify-commit`,
//! `git log --format=%G?%x00%GF%x00%GS%x00%GG`, `git verify-tag`, `git
//! interpret-trailers --parse` and, for a tag, `ssh-keygen -Y find-principals`
//! (git accepted it) or `ssh-keygen -Y check-novalidate` (git rejected it),
//! and, after a failed check, `ssh-keygen -l` on the trusted entries, through
//! the shared process host. It reads exit statuses
//! and fixed signals only, hands them to the pure classifier, and never writes
//! to the repository.

use std::{
    cell::OnceCell,
    collections::{BTreeMap, BTreeSet},
    ffi::{OsStr, OsString},
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use engineering_assurance::second_signature::{
    Carrier, SECOND_SIGNATURE_NAMESPACE, armor, read_carrier,
};
use engineering_assurance::signature_grade::{
    ApprovalKind, EvaluationInstant, GradeInput, InstantSource, MAX_POLICY_BYTES, PolicyDocument,
    Primary, SecondEvidence, SshRecord, VerifierPolicy, grade_signatures,
};
use engineering_assurance::signature_verify::{
    AuthenticatorDeclaration, AuthenticatorEnrollment, CommitObservation, EvidencedGesture,
    GitGrade, GitsignIdentity, GitsignTrust, IDENTITY_REGISTRY_PROTOCOL, IdentityRegistry, Mapping,
    PrincipalLookup, Probe, Reason, RegistryEntry, Run, SignatureFormat, SignatureKind, SignedAt,
    SignerAuthority, SplitTag, SshCheck, SshVerificationObservation, Status, TagObservation,
    TargetKind, TrustSourceAddress, TrustedKeys, Verdict, classify_commit, classify_gitsign,
    classify_tag, commit_signature_format, config_sets_gitsign_key, is_plain_revision,
    is_ssh_sha256_fingerprint, names_tag, object_message, read_trusted_keys, signed_off_meaning,
    split_tag_object, tagger_signed_at, trailer_values, unchecked_reason,
};
use ix_trace_rs::implements;
use serde::{Deserialize, Deserializer, Serialize, de::IgnoredAny};
use thiserror::Error;

use crate::process_host::{self, CompletedProcess, ProcessError, ProcessLimits};
use crate::producer_identity::ProducerIdentity;
#[cfg(windows)]
use crate::verifier_tools::find_executable;
use crate::verifier_tools::{NULL_DEVICE, absolute_search_path, run_tool};

pub(crate) use crate::verifier_tools::{AllowedSignersSource, resolve_program};

const REQUEST_PROTOCOL: &str = "engineering-assurance.signature-verify-request/v1";
const RESULT_PROTOCOL: &str = "engineering-assurance.signature-verify-result/v1";
const MAX_OUTPUT_BYTES: usize = 8 * 1024 * 1024;
/// Largest accepted allowed-signers file in bytes.
const MAX_ALLOWED_SIGNERS_BYTES: u64 = 1024 * 1024;
pub(crate) const ENROLLMENT_SUFFIX: &str = ".enrollment.json";
pub(crate) const POLICY_SUFFIX: &str = ".verifier-policy.json";
const PROCESS_TIMEOUT: Duration = Duration::from_secs(60);
/// Largest accepted trust source (identity registry) in bytes.
const MAX_TRUST_SOURCE_BYTES: u64 = 1024 * 1024;

/// Repository-selecting and configuration variables git must not inherit.
pub(crate) const REMOVED_ENVIRONMENT: [&str; 12] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_EXTERNAL_DIFF",
    "GIT_DIFF_OPTS",
    "GIT_NAMESPACE",
    "GIT_COMMON_DIR",
    "GIT_CONFIG_PARAMETERS",
    "GIT_CONFIG_COUNT",
    "GIT_REPLACE_REF_BASE",
];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    protocol: String,
    repository: PathBuf,
    revision: String,
    kind: TargetKind,
    allowed_signers: String,
    gitsign: Option<GitsignRequest>,
    identity_registry: Option<String>,
    trailer_keys: Option<Vec<String>>,
    #[serde(default, deserialize_with = "present_kind")]
    approval_kind: Option<ApprovalKind>,
}

/// An `approval_kind` member that is present names a kind: `null` does not.
fn present_kind<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<ApprovalKind>, D::Error> {
    ApprovalKind::deserialize(deserializer).map(Some)
}

/// The `gitsign` member of a request, as the request documents spell it. It
/// names no person: a `principal` member is recognised only to be refused.
#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct GitsignRequest {
    pub(crate) certificate_identity: String,
    pub(crate) certificate_oidc_issuer: String,
    /// Whether the member carried a `principal`, of any type. The value is
    /// dropped as it is read, so it is never used or echoed (FR-040).
    #[serde(
        default,
        rename = "principal",
        deserialize_with = "member_present",
        skip_serializing
    )]
    principal_supplied: bool,
}

fn member_present<'de, D: Deserializer<'de>>(deserializer: D) -> Result<bool, D::Error> {
    IgnoredAny::deserialize(deserializer)?;
    Ok(true)
}

/// Why the `gitsign` and `identity_registry` members of a request are refused.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum GitsignInputError {
    /// The members are malformed, or only one of the two is present.
    Invalid,
    /// A request that otherwise validates names a person in `gitsign`.
    PrincipalRefused,
}

impl GitsignInputError {
    /// The refusal a capability reports: `invalid` for a request error and
    /// `principal` for a refused person's name.
    pub(crate) fn refusal<E>(self, invalid: E, principal: E) -> E {
        match self {
            Self::Invalid => invalid,
            Self::PrincipalRefused => principal,
        }
    }
}

/// A validated `gitsign` identity and the address of the registry that names
/// the person.
pub(crate) struct GitsignInput {
    identity: GitsignIdentity,
    address: TrustSourceAddress,
}

/// Validates the `gitsign` and `identity_registry` members together, before
/// anything is read: `identity_registry` is required with `gitsign` and refused
/// without it, and a `principal` is refused only after everything else is valid.
pub(crate) fn validate_gitsign(
    gitsign: Option<&GitsignRequest>,
    identity_registry: Option<&str>,
) -> Result<Option<GitsignInput>, GitsignInputError> {
    let (gitsign, registry) = match (gitsign, identity_registry) {
        (None, None) => return Ok(None),
        (Some(gitsign), Some(registry)) => (gitsign, registry),
        _ => return Err(GitsignInputError::Invalid),
    };
    let identity = GitsignIdentity::new(
        gitsign.certificate_identity.clone(),
        gitsign.certificate_oidc_issuer.clone(),
    )
    .ok_or(GitsignInputError::Invalid)?;
    let address = TrustSourceAddress::parse(registry).ok_or(GitsignInputError::Invalid)?;
    if gitsign.principal_supplied {
        return Err(GitsignInputError::PrincipalRefused);
    }
    Ok(Some(GitsignInput { identity, address }))
}

/// The `gitsign` trust of a run: the identity, the registry read for it and the
/// commit that registry was read from.
pub(crate) struct LoadedGitsign {
    trust: GitsignTrust,
    commit: String,
}

impl LoadedGitsign {
    /// The full commit id the registry revision resolved to.
    pub(crate) fn commit(&self) -> &str {
        &self.commit
    }
}

/// Why the identity registry could not be used.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RegistryFailure {
    /// The source is `invalid` (FR-037) or its content is not a usable registry.
    Invalid,
    /// Git could not answer (FR-037): the FR-036 reason for the failure.
    Git(Reason),
}

/// Reads the identity registry of `input` once, from the committed revision it
/// names, and validates its content (FR-037, FR-040).
pub(crate) fn load_gitsign(
    repository: &Path,
    input: GitsignInput,
) -> Result<LoadedGitsign, RegistryFailure> {
    let git = Git {
        repository,
        allowed_signers: PathBuf::from(NULL_DEVICE),
        keygen: None,
    };
    let (commit, content) = git.read_trust_source(&input.address)?;
    let registry = parse_registry(&content).ok_or(RegistryFailure::Invalid)?;
    Ok(LoadedGitsign {
        trust: GitsignTrust::new(input.identity, registry),
        commit,
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RegistryDocument {
    protocol: String,
    entries: Vec<RegistryEntryDocument>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RegistryEntryDocument {
    certificate_identity: String,
    certificate_oidc_issuer: String,
    principal: String,
}

/// The identity registry the UTF-8 JSON `content` holds, or `None`.
pub(crate) fn parse_registry(content: &str) -> Option<IdentityRegistry> {
    let document: RegistryDocument = serde_json::from_str(content).ok()?;
    if document.protocol != IDENTITY_REGISTRY_PROTOCOL {
        return None;
    }
    let entries = document
        .entries
        .into_iter()
        .map(|entry| {
            RegistryEntry::new(
                entry.certificate_identity,
                entry.certificate_oidc_issuer,
                entry.principal,
            )
        })
        .collect::<Option<Vec<_>>>()?;
    IdentityRegistry::new(entries)
}

#[derive(Serialize)]
struct ResultLine<'a> {
    protocol: &'static str,
    #[serde(flatten)]
    producer: ProducerIdentity,
    #[serde(flatten)]
    verdict: &'a Verdict,
    #[serde(skip_serializing_if = "Option::is_none")]
    trailers: Option<BTreeMap<String, Vec<String>>>,
}

struct CheckedMessage {
    verdict: Verdict,
    trailers: Option<String>,
}

/// Typed refusal that produces no verdict.
#[derive(Debug, Error)]
pub(crate) enum SignatureVerifyError {
    /// The request is not readable JSON.
    #[error("signature-verify request is not readable JSON")]
    Unreadable,
    /// The request is JSON that is not an exact request document.
    #[error("signature-verify request is not an exact signature-verify request")]
    Invalid,
    /// The revision is empty, too long, option-like or contains whitespace or controls.
    #[error("signature-verify revision is not a plain revision name")]
    Revision,
    /// The allowed-signers file is not a readable regular UTF-8 file of at most 1 MiB.
    #[error(
        "signature-verify allowed-signers file is not a readable UTF-8 regular file of at most 1 MiB"
    )]
    AllowedSigners,
    /// The temporary folder cannot hold the private copy of the signer list.
    #[error("signature-verify cannot write its temporary folder")]
    TemporaryFolder,
    /// The `gitsign` member names a person, which only the identity registry may do.
    #[error("signature-verify gitsign member must not carry a principal")]
    GitsignPrincipal,
    /// The identity registry source is invalid or its content is unusable.
    #[error("signature-verify identity registry is not a usable committed registry")]
    IdentityRegistry,
    /// The requested trailer keys are not a valid bounded set.
    #[error("signature-verify trailer_keys is not a valid bounded set of trailer keys")]
    TrailerKeys,
    /// The verdict cannot be encoded.
    #[error("signature-verify result cannot be encoded")]
    ResultEncoding,
}

impl SignatureVerifyError {
    /// Stable machine error code.
    pub(crate) const fn code(&self) -> &'static str {
        match self {
            Self::Unreadable => "signature_verify_request_unreadable",
            Self::Invalid => "signature_verify_request_invalid",
            Self::Revision => "signature_verify_revision_invalid",
            Self::AllowedSigners => "signature_verify_allowed_signers_invalid",
            Self::TemporaryFolder => "signature_verify_temporary_folder_unwritable",
            Self::GitsignPrincipal => "signature_verify_gitsign_principal_refused",
            Self::IdentityRegistry => "signature_verify_identity_registry_invalid",
            Self::TrailerKeys => "signature_verify_trailer_keys_invalid",
            Self::ResultEncoding => "signature_verify_result_encoding_failed",
        }
    }
}

/// Runs one request document and returns the result line.
pub(crate) fn execute(bytes: &[u8]) -> Result<Vec<u8>, SignatureVerifyError> {
    let producer = ProducerIdentity::sample().ok_or(SignatureVerifyError::ResultEncoding)?;
    let host_seconds = producer.generated_seconds();
    let value: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|_| SignatureVerifyError::Unreadable)?;
    validate_trailer_keys(value.get("trailer_keys"))?;
    let request: Request =
        serde_json::from_value(value).map_err(|_| SignatureVerifyError::Invalid)?;
    let trailer_keys = request.trailer_keys.as_deref();
    if request.protocol != REQUEST_PROTOCOL || !request.repository.is_absolute() {
        return Err(SignatureVerifyError::Invalid);
    }
    let source = AllowedSignersSource::parse(&request.allowed_signers)
        .ok_or(SignatureVerifyError::Invalid)?;
    if !is_plain_revision(&request.revision) {
        return Err(SignatureVerifyError::Revision);
    }
    let input = validate_gitsign(
        request.gitsign.as_ref(),
        request.identity_registry.as_deref(),
    )
    .map_err(|error| {
        error.refusal(
            SignatureVerifyError::Invalid,
            SignatureVerifyError::GitsignPrincipal,
        )
    })?;
    let allowed_signers = match capture_allowed_signers(&request.repository, &source) {
        Ok(snapshot) => snapshot,
        Err(CaptureFailure::Invalid) => return Err(SignatureVerifyError::AllowedSigners),
        Err(CaptureFailure::TemporaryFolder) => return Err(SignatureVerifyError::TemporaryFolder),
        // Git could not answer: a verdict, and no verifier is started.
        Err(CaptureFailure::Git(reason)) => {
            let verdict = Verdict::unverifiable(request.kind, reason);
            return encode_line(&verdict, None, producer);
        }
    };
    let gitsign = match input
        .map(|input| load_gitsign(&request.repository, input))
        .transpose()
    {
        Ok(gitsign) => gitsign,
        Err(RegistryFailure::Invalid) => return Err(SignatureVerifyError::IdentityRegistry),
        // Git could not answer: a verdict, and no verifier is started.
        Err(RegistryFailure::Git(reason)) => {
            let verdict = Verdict::unverifiable(request.kind, reason);
            return encode_line(&verdict, None, producer);
        }
    };
    let verifier = Verifier::new(
        &request.repository,
        &allowed_signers,
        gitsign.as_ref(),
        Grading {
            kind: request.approval_kind,
            host_seconds,
            log_time: None,
        },
    );
    let checked = match request.kind {
        TargetKind::Commit => verifier.commit_checked(&request.revision),
        TargetKind::Tag => {
            let checked = verifier.tag_checked(&request.revision);
            CheckedMessage {
                verdict: checked.verdict,
                trailers: checked.trailers,
            }
        }
    };
    let trailers = requested_trailers(checked.trailers.as_deref(), trailer_keys);
    encode_line(&checked.verdict, trailers, producer)
}

fn encode_line(
    verdict: &Verdict,
    trailers: Option<BTreeMap<String, Vec<String>>>,
    producer: ProducerIdentity,
) -> Result<Vec<u8>, SignatureVerifyError> {
    let mut line = serde_json::to_vec(&ResultLine {
        protocol: RESULT_PROTOCOL,
        producer,
        verdict,
        trailers,
    })
    .map_err(|_| SignatureVerifyError::ResultEncoding)?;
    line.push(b'\n');
    Ok(line)
}

fn validate_trailer_keys(
    value: Option<&serde_json::Value>,
) -> Result<Option<Vec<String>>, SignatureVerifyError> {
    let Some(value) = value else {
        return Ok(None);
    };
    let Some(values) = value.as_array() else {
        return Err(SignatureVerifyError::TrailerKeys);
    };
    if values.len() > 16 {
        return Err(SignatureVerifyError::TrailerKeys);
    }
    let mut keys = Vec::with_capacity(values.len());
    for value in values {
        let Some(key) = value.as_str() else {
            return Err(SignatureVerifyError::TrailerKeys);
        };
        let bytes = key.as_bytes();
        if bytes.is_empty()
            || bytes.len() > 64
            || !bytes[0].is_ascii_alphabetic()
            || !bytes
                .iter()
                .all(|byte| byte.is_ascii_alphabetic() || byte.is_ascii_digit() || *byte == b'-')
            || keys
                .iter()
                .any(|existing: &String| existing.eq_ignore_ascii_case(key))
        {
            return Err(SignatureVerifyError::TrailerKeys);
        }
        keys.push(key.to_owned());
    }
    Ok(Some(keys))
}

fn requested_trailers(
    parsed: Option<&str>,
    keys: Option<&[String]>,
) -> Option<BTreeMap<String, Vec<String>>> {
    let parsed = parsed?;
    let keys = keys.filter(|keys| !keys.is_empty())?;
    Some(
        keys.iter()
            .map(|key| (key.clone(), trailer_values(parsed, key)))
            .collect(),
    )
}

/// Why the allowed-signers source could not be captured.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum CaptureFailure {
    /// The source is `invalid` (FR-037): not a readable regular UTF-8 file of
    /// at most 1 MiB, or a committed source that is absent or unusable.
    Invalid,
    /// Git could not answer (FR-037): the FR-036 reason for the failure.
    Git(Reason),
    /// The private copy could not be stored in the temporary folder, so the
    /// source has not been judged (FR-037).
    TemporaryFolder,
}

/// Reads the allowed-signers source once, before git is started on the target,
/// digests exactly the bytes read, and writes them to a private temporary file
/// that is the only allowed-signers file `git` and `ssh-keygen` are given
/// (FR-037). Optional adjacent enrollment is captured and digest-bound to those
/// same bytes before verification (FR-095). A file git should not be given is
/// refused here: not regular, over 1 MiB, unreadable, or not UTF-8. Allowed-signers
/// grammar remains git's and `ssh-keygen`'s to read.
#[implements(
    "FR-037-AC-25",
    "FR-095-AC-3",
    "FR-095-AC-4",
    "FR-097-AC-2",
    "FR-097-AC-3"
)]
pub(crate) fn capture_allowed_signers(
    repository: &Path,
    source: &AllowedSignersSource,
) -> Result<AllowedSignersSnapshot, CaptureFailure> {
    let (bytes, commit, enrollment_bytes, policy_bytes) = match source {
        AllowedSignersSource::File(path) => (
            read_allowed_signers(path).ok_or(CaptureFailure::Invalid)?,
            None,
            read_optional_sibling(&sibling_path(path, ENROLLMENT_SUFFIX))?,
            read_optional_sibling(&sibling_path(path, POLICY_SUFFIX))?,
        ),
        AllowedSignersSource::Committed(address) => {
            let git = Git {
                repository,
                allowed_signers: PathBuf::from(NULL_DEVICE),
                keygen: None,
            };
            let (commit, content) =
                git.read_trust_source(address)
                    .map_err(|failure| match failure {
                        RegistryFailure::Invalid => CaptureFailure::Invalid,
                        RegistryFailure::Git(reason) => CaptureFailure::Git(reason),
                    })?;
            let enrollment = git.read_committed_sibling(&commit, address, ENROLLMENT_SUFFIX)?;
            let policy = git.read_committed_sibling(&commit, address, POLICY_SUFFIX)?;
            (content.into_bytes(), Some(commit), enrollment, policy)
        }
    };
    snapshot_allowed_signers(&bytes, commit, enrollment_bytes, policy_bytes, None)
}

#[cfg(feature = "guided-approval")]
pub(crate) fn snapshot_receiver(
    receiver: &ix_signet::enrollment::PublicEnrollment,
    keygen: &Path,
) -> Result<AllowedSignersSnapshot, CaptureFailure> {
    snapshot_allowed_signers(
        &receiver.allowed_signers(),
        None,
        None,
        None,
        Some(keygen.into()),
    )
}

#[implements("FR-037-AC-27")]
fn snapshot_allowed_signers(
    bytes: &[u8],
    commit: Option<String>,
    enrollment_bytes: Option<Vec<u8>>,
    policy_bytes: Option<Vec<u8>>,
    keygen: Option<PathBuf>,
) -> Result<AllowedSignersSnapshot, CaptureFailure> {
    let directory = tempfile::tempdir().map_err(|_| CaptureFailure::TemporaryFolder)?;
    let path = directory.path().join("allowed_signers");
    std::fs::write(&path, bytes).map_err(|_| CaptureFailure::TemporaryFolder)?;
    let sha256 = sigstore_verify::crypto::sha256(bytes);
    let sha256 = format!("sha256:{}", sha256.to_hex());
    let enrollment = enrollment_bytes
        .as_deref()
        .map(|bytes| capture_enrollment(bytes, &sha256))
        .transpose()?;
    let policy = policy_bytes
        .as_deref()
        .map(capture_policy)
        .transpose()?
        .unwrap_or_else(VerifierPolicy::built_in);
    // The captured files sit beside the private one, so that a child command
    // given that path reads this same snapshot.
    for (suffix, captured) in [
        (ENROLLMENT_SUFFIX, enrollment_bytes),
        (POLICY_SUFFIX, policy_bytes),
    ] {
        if let Some(captured) = captured {
            std::fs::write(sibling_path(&path, suffix), captured)
                .map_err(|_| CaptureFailure::TemporaryFolder)?;
        }
    }
    Ok(AllowedSignersSnapshot {
        trusted_keys: OnceCell::new(),
        enrollment,
        policy,
        sha256,
        commit,
        _directory: directory,
        path,
        keygen,
    })
}

#[implements("FR-095-AC-3", "FR-095-AC-4")]
fn capture_enrollment(
    bytes: &[u8],
    allowed_signers_sha256: &str,
) -> Result<(AuthenticatorEnrollment, String), CaptureFailure> {
    let document: AuthenticatorEnrollment =
        serde_json::from_slice(bytes).map_err(|_| CaptureFailure::Invalid)?;
    document
        .validate(allowed_signers_sha256)
        .map_err(|_| CaptureFailure::Invalid)?;
    let digest = sigstore_verify::crypto::sha256(bytes);
    Ok((document, format!("sha256:{}", digest.to_hex())))
}

/// Checks the captured policy bytes against the shared size bound and the
/// closed file format, and digests exactly those bytes.
#[implements("FR-097-AC-1", "FR-097-AC-2")]
fn capture_policy(bytes: &[u8]) -> Result<VerifierPolicy, CaptureFailure> {
    if bytes.len() > MAX_POLICY_BYTES {
        return Err(CaptureFailure::Invalid);
    }
    let document: PolicyDocument =
        serde_json::from_slice(bytes).map_err(|_| CaptureFailure::Invalid)?;
    let digest = sigstore_verify::crypto::sha256(bytes);
    VerifierPolicy::try_from_document(document, format!("sha256:{}", digest.to_hex()))
        .map_err(|_| CaptureFailure::Invalid)
}

/// The path of a file beside the allowed-signers file.
#[implements("FR-095-AC-4", "FR-097-AC-3")]
fn sibling_path(path: &Path, suffix: &str) -> PathBuf {
    let mut path = path.as_os_str().to_owned();
    path.push(suffix);
    PathBuf::from(path)
}

/// The bytes of an optional adjacent file; `None` only when nothing is there.
#[implements("FR-095-AC-2", "FR-095-AC-3", "FR-097-AC-2")]
fn read_optional_sibling(path: &Path) -> Result<Option<Vec<u8>>, CaptureFailure> {
    match std::fs::symlink_metadata(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err(CaptureFailure::Invalid),
        Ok(metadata) if !metadata.file_type().is_file() => Err(CaptureFailure::Invalid),
        Ok(_) => read_allowed_signers(path)
            .map(Some)
            .ok_or(CaptureFailure::Invalid),
    }
}

#[implements("FR-037-AC-25", "FR-095-AC-3")]
fn read_allowed_signers(path: &Path) -> Option<Vec<u8>> {
    // The type is checked before the open: opening a FIFO would block.
    let before = std::fs::metadata(path).ok()?;
    if !before.is_file() || before.len() > MAX_ALLOWED_SIGNERS_BYTES {
        return None;
    }
    let file = File::open(path).ok()?;
    let metadata = file.metadata().ok()?;
    if !metadata.is_file() || metadata.len() > MAX_ALLOWED_SIGNERS_BYTES {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(MAX_ALLOWED_SIGNERS_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if u64::try_from(bytes.len()).map_or(true, |len| len > MAX_ALLOWED_SIGNERS_BYTES)
        || std::str::from_utf8(&bytes).is_err()
    {
        return None;
    }
    Some(bytes)
}

/// Maps a process-mechanics failure to the reason it makes the object
/// unverifiable; `not_started` is the reason for a program that cannot start.
const fn mechanics_reason(error: &ProcessError, not_started: Reason) -> Reason {
    match error {
        ProcessError::Unavailable { .. } => not_started,
        ProcessError::TimedOut { .. } => Reason::Timeout,
        ProcessError::OutputTooLarge { .. } => Reason::OutputExceeded,
        ProcessError::PipeUnavailable { .. }
        | ProcessError::Observation { .. }
        | ProcessError::OutputUnreadable { .. } => Reason::UnrecognizedOutput,
    }
}

/// A tag's verdict and the trailer block its message was read to hold.
pub(crate) struct CheckedTag {
    /// The FR-036, FR-037 and FR-040 verdict.
    pub(crate) verdict: Verdict,
    /// The output of `git interpret-trailers --parse` for the tag message;
    /// `None` when the tag has no message to read or git could not read it.
    pub(crate) trailers: Option<String>,
    /// The UTC instant the tag's tagger line claims; `None` when the tag has no
    /// readable tagger line.
    pub(crate) tagger_signed_at: Option<SignedAt>,
    /// Immutable annotated tag object whose message and signature were checked.
    pub(crate) tag_object_id: Option<String>,
    /// The immutable object bytes from which the signature and trailers were
    /// checked, retained for FR-041's Rekor extraction.
    pub(crate) tag_object: Option<Vec<u8>>,
}

impl CheckedTag {
    /// A tag that was never read, because git could not answer while the
    /// identity registry was read (FR-037): `unverifiable` with `reason`.
    pub(crate) const fn unread(reason: Reason) -> Self {
        Self {
            verdict: Verdict::unverifiable(TargetKind::Tag, reason),
            trailers: None,
            tagger_signed_at: None,
            tag_object_id: None,
            tag_object: None,
        }
    }
}

/// Verifies the tag `revision` exactly as `signature-verify` does for kind
/// `tag`, and returns the parsed trailer block read for the same verdict.
#[implements("FR-095-AC-6")]
pub(crate) fn check_tag(
    repository: &Path,
    revision: &str,
    allowed_signers: &AllowedSignersSnapshot,
    gitsign: Option<&LoadedGitsign>,
    grading: Grading<'_>,
) -> CheckedTag {
    Verifier::new(repository, allowed_signers, gitsign, grading).tag_checked(revision)
}

/// Whether the second signature of the tag object just written verifies against
/// `snapshot`, by a key other than the tag signature's. An SSH tag signature
/// names the principal and its own key; a gitsign tag has neither here, so the
/// principal is the second key's. Anything but exactly one principal fails.
#[implements("FR-098-AC-8", "FR-098-AC-15")]
pub(crate) fn written_second_verifies(
    repository: &Path,
    snapshot: &AllowedSignersSnapshot,
    object: &[u8],
) -> bool {
    let git = Git {
        repository,
        allowed_signers: snapshot.path.clone(),
        keygen: snapshot.keygen.as_deref(),
    };
    let check = || -> Option<bool> {
        let split = split_tag_object(object)?;
        let Carrier::WellFormed {
            signed_payload,
            value,
        } = read_carrier(split.payload)
        else {
            return None;
        };
        let (principal, tag_key) = match split.format {
            SignatureFormat::Ssh => {
                let principal = git.only_principal(split.signature)?;
                let tagger_time = tagger_signed_at(split.payload);
                let (_, record) =
                    git.ssh_verification_observation(&split, &principal, tagger_time.as_ref());
                (principal, Some(record?.fingerprint))
            }
            SignatureFormat::Cms => (git.only_principal(armor(value).as_bytes())?, None),
            SignatureFormat::Other => return None,
        };
        let second = git.check_second(signed_payload, value, &principal, || {
            snapshot.trusted_keys(|path, timeout| list_key(path, timeout, git.keygen))
        });
        Some(matches!(second, SecondEvidence::Verified(record)
            if Some(&record.fingerprint) != tag_key.as_ref()))
    };
    check() == Some(true)
}

/// The allowed-signers bytes of one run, held as the private file the verifiers
/// are given, with the identity of what that file holds.
pub(crate) struct AllowedSignersSnapshot {
    enrollment: Option<(AuthenticatorEnrollment, String)>,
    /// The captured verifier policy, or the built-in one when there is none.
    policy: VerifierPolicy,
    _directory: tempfile::TempDir,
    pub(crate) path: PathBuf,
    /// A guided approval pins the selected executable across every SSH check.
    keygen: Option<PathBuf>,
    sha256: String,
    commit: Option<String>,
    /// Whether `ssh-keygen` reads the entries, once a failed check has asked.
    trusted_keys: OnceCell<TrustedKeys>,
}

impl AllowedSignersSnapshot {
    /// Whether every entry of these bytes is read, asked through `run` once:
    /// every failed check of a command shares one reading and its limits.
    #[implements("FR-036-AC-25")]
    fn trusted_keys(&self, run: impl FnMut(&Path, Duration) -> Run) -> TrustedKeys {
        *self
            .trusted_keys
            .get_or_init(|| read_snapshot_keys(&self.path, run))
    }

    /// Digest of the optional captured enrollment bytes.
    pub(crate) fn enrollment_sha256(&self) -> Option<&str> {
        self.enrollment.as_ref().map(|(_, digest)| digest.as_str())
    }

    #[implements("FR-095-AC-1", "FR-095-AC-2", "FR-095-AC-6")]
    fn authenticator(
        &self,
        verdict: &Verdict,
        fingerprint: Option<&str>,
    ) -> Option<AuthenticatorDeclaration> {
        if verdict.status != Status::SignedValid
            || verdict.signature_kind != Some(SignatureKind::Ssh)
        {
            return None;
        }
        let fingerprint = fingerprint.filter(|value| is_ssh_sha256_fingerprint(value))?;
        let (enrollment, digest) = self.enrollment.as_ref()?;
        let entry = enrollment
            .entries
            .iter()
            .find(|entry| entry.key_fingerprint == fingerprint)?;
        Some(AuthenticatorDeclaration {
            declared: entry.authenticator_class,
            role: entry.role,
            key_type: entry.key_type,
            key_fingerprint: fingerprint.to_owned(),
            enrollment_sha256: digest.clone(),
            allowed_signers_sha256: self.sha256.clone(),
            enrollment_commit: self.commit.clone(),
        })
    }

    /// Whether the signatures of the tag `object` verify for `principal` with
    /// the entries judged at `unix_seconds`, not at the date the tag claims. The
    /// caller has verified the tag at that date with the same entries, so a
    /// signature rejected here is one whose key is not valid at `unix_seconds`.
    #[implements(
        "FR-047-AC-30",
        "FR-047-AC-31",
        "FR-109-AC-10",
        "FR-109-AC-11",
        "FR-109-AC-13"
    )]
    pub(crate) fn authority_at(
        &self,
        object: &[u8],
        principal: &str,
        unix_seconds: u64,
    ) -> SignerAuthority {
        let Some(split) = split_tag_object(object) else {
            return SignerAuthority::Unchecked;
        };
        match split.format {
            SignatureFormat::Ssh => {}
            SignatureFormat::Cms => return SignerAuthority::WithoutEntry,
            SignatureFormat::Other => return SignerAuthority::Unchecked,
        }
        let instant = || {
            let seconds = i64::try_from(unix_seconds).ok()?;
            ssh_keygen_time(time::OffsetDateTime::from_unix_timestamp(seconds).ok()?)
        };
        let Some(verify_time) = instant() else {
            return SignerAuthority::Unchecked;
        };
        let authority = |signed: &SignedBytes<'_>| {
            let keygen = self.keygen.as_deref();
            match verify_for_principal(&self.path, keygen, signed, principal, Some(&verify_time)) {
                Ok(output) if output.status.success() => SignerAuthority::Current,
                Ok(output) if output.status.code().is_some() => SignerAuthority::NotCurrent,
                Ok(_) | Err(_) => SignerAuthority::Unchecked,
            }
        };
        let first = authority(&SignedBytes::of_tag(&split));
        match read_carrier(split.payload) {
            Carrier::WellFormed {
                signed_payload,
                value,
            } if first == SignerAuthority::Current => authority(&SignedBytes {
                signature: armor(value).as_bytes(),
                payload: signed_payload,
                namespace: SECOND_SIGNATURE_NAMESPACE,
            }),
            Carrier::Malformed if first == SignerAuthority::Current => SignerAuthority::Unchecked,
            _ => first,
        }
    }

    /// `sha256:` and 64 lowercase hexadecimal digits of the bytes the run used.
    pub(crate) fn sha256(&self) -> &str {
        &self.sha256
    }

    /// The full commit id a `<rev>:<path>` source resolved to; `None` for a file.
    pub(crate) fn commit(&self) -> Option<&str> {
        self.commit.as_deref()
    }
}

/// What `git --version` printed for the git a run used, as printed without its
/// final newline; `None` when git could not answer.
pub(crate) fn git_version(repository: &Path) -> Option<String> {
    let output = run_git(repository, &["--version"]).ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8(output.stdout).ok()?;
    let text = text.strip_suffix('\n').unwrap_or(&text);
    (!text.is_empty()).then(|| text.to_owned())
}

/// The refs under `refs/tags`, as `git for-each-ref` lists them.
pub(crate) struct TagListing {
    /// The refs in git's ref-name (byte) order, at most the limit.
    pub(crate) refs: Vec<ListedRef>,
    /// The names, without `refs/tags/`, of the refs git skipped as damaged.
    pub(crate) skipped: Vec<Vec<u8>>,
    /// Whether more than `limit` refs exist.
    pub(crate) truncated: bool,
}

/// One ref under `refs/tags`.
pub(crate) struct ListedRef {
    /// The name without `refs/tags/`, as git printed it.
    pub(crate) name: Vec<u8>,
    /// Whether the ref names an annotated tag object.
    pub(crate) annotated: bool,
}

/// The refs that git lists at or below a pattern.
pub(crate) struct RefListing {
    /// The full ref name and the value of the field asked for, in ref-name order.
    pub(crate) refs: Vec<(Vec<u8>, Vec<u8>)>,
    /// The full names of the refs that git skipped because they are damaged. Git
    /// ends with status 0 all the same, so a caller must not read `refs` as whole.
    pub(crate) skipped: Vec<Vec<u8>>,
}

/// What git writes before the name of a ref that it leaves out of a listing.
const SKIPPED_REF_MESSAGES: [&[u8]; 2] = [
    b"warning: ignoring broken ref ",
    b"warning: ignoring ref with broken name ",
];

/// Lists the refs at or below `pattern` with one `for-each-ref` field, through the
/// same isolated git as the verification; `count` 0 lists all. `None` when git
/// fails or says anything besides the names of the refs it skips, or when a ref
/// file cannot be read.
#[implements("FR-043-AC-36", "FR-043-AC-37", "FR-082-AC-16", "FR-076-AC-8")]
pub(crate) fn list_refs(
    repository: &Path,
    pattern: &str,
    field: &str,
    count: usize,
) -> Option<RefListing> {
    let output = run_git(
        repository,
        &[
            "for-each-ref",
            &format!("--count={count}"),
            &format!("--format=%(refname)%00%({field})"),
            pattern,
        ],
    )
    .ok()?;
    if !output.status.success() {
        return None;
    }
    let lines = |text: &[u8]| -> Vec<Vec<u8>> {
        text.split(|byte| *byte == b'\n')
            .filter(|line| !line.is_empty())
            .map(<[u8]>::to_vec)
            .collect()
    };
    let refs: Vec<(Vec<u8>, Vec<u8>)> = lines(&output.stdout)
        .iter()
        .map(|line| {
            let end = line.iter().position(|byte| *byte == 0)?;
            Some((line[..end].to_vec(), line[end + 1..].to_vec()))
        })
        .collect::<Option<_>>()?;
    let mut skipped: Vec<Vec<u8>> = lines(&output.stderr)
        .iter()
        .map(|line| {
            SKIPPED_REF_MESSAGES
                .iter()
                .find_map(|message| line.strip_prefix(*message))
                .map(<[u8]>::to_vec)
        })
        .collect::<Option<_>>()?;
    let listed: BTreeSet<&[u8]> = refs
        .iter()
        .map(|(name, _)| name.as_slice())
        .chain(skipped.iter().map(Vec::as_slice))
        .collect();
    let dangling = dangling_refs(repository, pattern, &listed)?;
    skipped.extend(dangling);
    skipped.sort();
    Some(RefListing { refs, skipped })
}

/// How many folders deep a ref file is looked for; a link to a folder above
/// ends here.
const MAX_REF_DEPTH: usize = 32;

/// The symbolic refs at or below `pattern` that name a ref which does not exist.
/// Git leaves them out of a listing without a message, so they are found from the
/// loose ref files. `listed` holds the names git did name.
#[implements("FR-043-AC-36", "FR-043-AC-37", "FR-082-AC-16", "FR-076-AC-8")]
fn dangling_refs(
    repository: &Path,
    pattern: &str,
    listed: &BTreeSet<&[u8]>,
) -> Option<Vec<Vec<u8>>> {
    let output = run_git(repository, &["rev-parse", "--git-common-dir"]).ok()?;
    if !output.status.success() {
        return None;
    }
    let common = String::from_utf8(output.stdout).ok()?;
    let common = repository.join(common.strip_suffix('\n').unwrap_or(&common));
    let mut pending = vec![(common.join(pattern), pattern.as_bytes().to_vec(), 0)];
    let mut dangling = Vec::new();
    while let Some((path, name, depth)) = pending.pop() {
        let entry = match std::fs::symlink_metadata(&path) {
            Ok(entry) => entry,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => return None,
        };
        if path.is_dir() {
            if depth == MAX_REF_DEPTH {
                return None;
            }
            for child in std::fs::read_dir(&path).ok()? {
                let child = child.ok()?;
                let mut full = name.clone();
                full.push(b'/');
                full.extend_from_slice(child.file_name().as_encoded_bytes());
                pending.push((child.path(), full, depth + 1));
            }
            continue;
        }
        // Git takes no ref name that ends so; a lock file is not a ref.
        if name.ends_with(b".lock") || listed.contains(name.as_slice()) {
            continue;
        }
        if !entry.is_symlink() && !std::fs::read(&path).ok()?.starts_with(b"ref:") {
            continue;
        }
        // A listing cut at its count leaves out refs that exist.
        let full = String::from_utf8_lossy(&name);
        let exists = run_git(repository, &["show-ref", "--verify", "--quiet", &full])
            .ok()?
            .status
            .success();
        if !exists {
            dangling.push(name);
        }
    }
    Some(dangling)
}

/// Lists up to `limit` refs under `refs/tags` in ref-name order, with the type
/// of the object each names, and names the refs that git skipped. `None` when the
/// repository cannot be listed.
pub(crate) fn list_tags(
    repository: &Path,
    allowed_signers: &Path,
    limit: usize,
) -> Option<TagListing> {
    let git = Git {
        repository,
        allowed_signers: allowed_signers.to_path_buf(),
        keygen: None,
    };
    git.require_repository().ok()?;
    let listing = list_refs(repository, "refs/tags", "objecttype", limit + 1)?;
    let name = |full: &[u8]| full.strip_prefix(b"refs/tags/").map(<[u8]>::to_vec);
    let refs = listing
        .refs
        .iter()
        .take(limit)
        .map(|(full, kind)| {
            Some(ListedRef {
                name: name(full)?,
                annotated: kind == b"tag",
            })
        })
        .collect::<Option<_>>()?;
    let skipped = listing
        .skipped
        .iter()
        .map(|full| name(full))
        .collect::<Option<_>>()?;
    Some(TagListing {
        refs,
        skipped,
        truncated: listing.refs.len() > limit,
    })
}

/// An annotated tag read but not yet verified.
pub(crate) struct LoadedTag {
    id: String,
    object: Vec<u8>,
    trailers: Option<String>,
}

impl LoadedTag {
    /// A tag object read without git. `trailers` is what
    /// `git interpret-trailers --parse` prints for its message.
    pub(crate) const fn new(id: String, object: Vec<u8>, trailers: Option<String>) -> Self {
        Self {
            id,
            object,
            trailers,
        }
    }

    /// The tag object id.
    pub(crate) fn id(&self) -> &str {
        &self.id
    }

    /// The output of `git interpret-trailers --parse` for the tag message;
    /// `None` when git could not read it.
    pub(crate) fn trailers(&self) -> Option<&str> {
        self.trailers.as_deref()
    }
}

/// Loads a tag name returned by `for-each-ref`; its fully qualified ref is
/// already known to be under `refs/tags`, so option-like names remain usable.
pub(crate) fn load_listed_tag(
    repository: &Path,
    name: &str,
    allowed_signers: &Path,
) -> Result<Option<LoadedTag>, Reason> {
    Git {
        repository,
        allowed_signers: allowed_signers.to_path_buf(),
        keygen: None,
    }
    .load_listed(name)
}

/// Loads one exact tag ref, retaining its immutable object and parsed trailers
/// so another host command can check the expected object id before delegating
/// signature verification.
pub(crate) fn load_tag_ref(
    repository: &Path,
    name: &str,
    allowed_signers: &Path,
) -> Result<Option<LoadedTag>, Reason> {
    Git {
        repository,
        allowed_signers: allowed_signers.to_path_buf(),
        keygen: None,
    }
    .load(&format!("refs/tags/{name}"))
}

/// Runs git in `repository` with the isolation the verification uses, for
/// object reads that decide nothing about a signature.
pub(crate) fn run_git(repository: &Path, arguments: &[&str]) -> Result<CompletedProcess, Reason> {
    Git {
        repository,
        allowed_signers: PathBuf::from(NULL_DEVICE),
        keygen: None,
    }
    .run(arguments)
}

/// The immutable id and contents of a regular committed trust file.
pub(crate) struct CommittedTrustBlob {
    pub(crate) id: String,
    pub(crate) content: String,
}

/// Reads a trust file from the caller's already resolved commit.
pub(crate) fn committed_trust_blob(
    repository: &Path,
    commit: &str,
    path: &str,
) -> Result<Option<CommittedTrustBlob>, RegistryFailure> {
    Git {
        repository,
        allowed_signers: PathBuf::from(NULL_DEVICE),
        keygen: None,
    }
    .read_optional_trust_blob(commit, path)
}

/// The text of the file that `address` names in its commit, or `None` when that
/// commit was read and has no entry at the path. Everything else is a failure:
/// a revision that does not resolve, an entry that is no regular file, and a
/// parent that is no directory, which git lists as if the path were free.
#[implements("FR-047-AC-29")]
pub(crate) fn committed_optional_file(
    repository: &Path,
    address: &TrustSourceAddress,
) -> Result<Option<String>, RegistryFailure> {
    let git = Git {
        repository,
        allowed_signers: PathBuf::from(NULL_DEVICE),
        keygen: None,
    };
    git.require_repository().map_err(RegistryFailure::Git)?;
    let commit = git
        .resolve(&format!("{}^{{commit}}", address.revision()))
        .map_err(RegistryFailure::Git)?;
    let path = address.path();
    if let Some(blob) = git.read_optional_trust_blob(&commit, path)? {
        return Ok(Some(blob.content));
    }
    for (end, _) in path.match_indices('/') {
        let folder = &path[..end];
        let listing = git
            .successful(&[
                "--literal-pathspecs",
                "ls-tree",
                "-z",
                "--full-tree",
                &commit,
                "--",
                folder,
            ])
            .map_err(RegistryFailure::Git)?;
        if listing.is_empty() {
            break;
        }
        if !listing.starts_with(b"040000 tree ") {
            return Err(RegistryFailure::Invalid);
        }
    }
    Ok(None)
}

/// Verifies a tag read by [`load_listed_tag`] for the tag name `name`, exactly
/// as [`check_tag`] verifies it.
#[implements("FR-095-AC-6")]
pub(crate) fn verify_loaded_tag(
    repository: &Path,
    allowed_signers: &AllowedSignersSnapshot,
    gitsign: Option<&LoadedGitsign>,
    (name, loaded): (&str, LoadedTag),
    grading: Grading<'_>,
) -> CheckedTag {
    Verifier::new(repository, allowed_signers, gitsign, grading).verify_loaded(name, loaded)
}

struct Git<'a> {
    repository: &'a Path,
    allowed_signers: PathBuf,
    keygen: Option<&'a Path>,
}

/// Name of the verifier program for CMS signatures; never taken from input.
const GITSIGN_PROGRAM: &str = "gitsign";

/// The tag name gitsign verifies in the isolated snapshot repository.
const SNAPSHOT_TAG: &str = "verified";

/// An isolated, non-bare repository whose only tag ref is bound to one
/// resolved tag object id for the whole verification.
struct TagSnapshot {
    directory: tempfile::TempDir,
    object_id: String,
}

impl TagSnapshot {
    /// Whether `refs/tags/verified` still names exactly the resolved object.
    fn binds_object(&self) -> bool {
        let reference = self
            .directory
            .path()
            .join(".git/refs/tags")
            .join(SNAPSHOT_TAG);
        std::fs::read_to_string(reference).is_ok_and(|text| text.trim_end() == self.object_id)
    }
}

/// The environment of every `git` and `ssh-keygen` run that judges a signature
/// against an allowed-signers file. `ssh-keygen` reads a validity time without a
/// zone in the zone of the host, so the zone and the locale are fixed here and
/// not taken from the parent. The C library looks for a zone file before it
/// reads the rule `UTC0`, so `TZDIR` names a path that holds none. `search` is
/// the `PATH` of the run.
#[implements("FR-037-AC-28", "FR-098-AC-16", "FR-109-AC-12", "FR-111-AC-9")]
pub(crate) fn judging_environment(search: &OsStr) -> [(&OsStr, &OsStr); 4] {
    [
        (OsStr::new("PATH"), search),
        (OsStr::new("TZ"), OsStr::new("UTC0")),
        (OsStr::new("TZDIR"), OsStr::new(NULL_DEVICE)),
        (OsStr::new("LC_ALL"), OsStr::new("C")),
    ]
}

fn ssh_program(selected: Option<&Path>) -> Result<(PathBuf, OsString), ProcessError> {
    match selected {
        Some(path) => Ok((
            path.to_path_buf(),
            absolute_search_path(&std::env::var_os("PATH").unwrap_or_default()),
        )),
        None => resolve_program("ssh-keygen"),
    }
}

/// What the process host observed of a delegated run, as the classifier reads it.
fn observed(result: &Result<CompletedProcess, ProcessError>) -> Run {
    match result {
        Ok(output) => output.status.code().map_or(Run::Signaled, Run::Exit),
        Err(ProcessError::Unavailable { .. }) => Run::NotStarted,
        Err(ProcessError::TimedOut { .. }) => Run::TimedOut,
        Err(ProcessError::OutputTooLarge { .. }) => Run::CutShort,
        Err(
            ProcessError::PipeUnavailable { .. }
            | ProcessError::Observation { .. }
            | ProcessError::OutputUnreadable { .. },
        ) => Run::Unobserved,
    }
}

/// What a command fixes for grading before anything is verified (FR-097).
#[derive(Clone, Copy)]
pub(crate) struct Grading<'a> {
    /// The approval kind the command names; `None` for a `signature-verify`
    /// request without one.
    pub(crate) kind: Option<ApprovalKind>,
    /// The command's one host-clock sample, in Unix seconds.
    pub(crate) host_seconds: u64,
    /// The verified log time of a tag object, for a command that grades a
    /// gitsign tag at it.
    pub(crate) log_time: Option<LogTime<'a>>,
}

/// The verified log time of a tag object, in Unix seconds.
pub(crate) type LogTime<'a> = &'a dyn Fn(&[u8]) -> Option<u64>;

/// An annotated tag object as grading reads it.
#[derive(Clone, Copy)]
struct TagParts<'a> {
    object: &'a [u8],
    /// What the tag signature covers: the object without its signature block.
    payload: &'a [u8],
}

/// A tag's classification and what its principal-bound verify run reported.
pub(crate) struct TagReading {
    pub(crate) verdict: Verdict,
    pub(crate) record: Option<SshRecord>,
    pub(crate) fingerprint: Option<String>,
}

impl AllowedSignersSnapshot {
    /// Grades a `signed_valid` verdict with a mapped signer; every other
    /// verdict is returned as it is. `check_second` checks a well-formed second
    /// signature: its payload, its carrier value and the approving principal.
    #[implements("FR-097-AC-1", "FR-097-AC-15", "FR-098-AC-7", "FR-098-CON-1")]
    fn graded(
        &self,
        grading: Grading<'_>,
        verdict: Verdict,
        record: Option<SshRecord>,
        tag: Option<TagParts<'_>>,
        check_second: impl FnOnce(&[u8], &str, &str) -> SecondEvidence,
    ) -> Verdict {
        if verdict.status != Status::SignedValid {
            return verdict;
        }
        let Some(principal) = verdict
            .signer
            .as_ref()
            .filter(|signer| signer.mapping == Mapping::Mapped)
            .and_then(|signer| signer.principal.clone())
        else {
            return verdict;
        };
        let primary = if verdict.signature_kind == Some(SignatureKind::Gitsign) {
            Primary::Gitsign
        } else {
            Primary::Ssh(record)
        };
        let log_seconds = (primary == Primary::Gitsign)
            .then(|| grading.log_time.zip(tag))
            .flatten()
            .and_then(|(log_time, tag)| log_time(tag.object));
        let instant = log_seconds.map_or(
            EvaluationInstant {
                seconds: grading.host_seconds,
                source: InstantSource::HostClock,
            },
            |seconds| EvaluationInstant {
                seconds,
                source: InstantSource::TransparencyLog,
            },
        );
        // Only an annotated tag carries a second signature. It is checked over
        // the payload of the object whose signature was just accepted.
        let second = tag.map_or(SecondEvidence::Absent, |tag| {
            second_evidence(&primary, tag.payload, &principal, check_second)
        });
        let graded = grade_signatures(
            &GradeInput {
                target: verdict.kind,
                principal: &principal,
                primary,
                second,
                enrollment: self.enrollment.as_ref().map(|(enrollment, _)| enrollment),
            },
            &self.policy,
            grading.kind,
            instant,
        );
        verdict.graded(graded)
    }

    /// Completes a tag whose signature was read: its signed-off meaning, its
    /// grade and its authenticator, with the object kept for the caller.
    pub(crate) fn finish_tag(
        &self,
        grading: Grading<'_>,
        loaded: LoadedTag,
        reading: Result<TagReading, Reason>,
        check_second: impl FnOnce(&[u8], &str, &str) -> SecondEvidence,
    ) -> CheckedTag {
        let LoadedTag {
            id,
            object,
            trailers,
        } = loaded;
        let split = split_tag_object(&object);
        let payload = split.as_ref().map_or(object.as_slice(), |s| s.payload);
        let meaning = trailers.as_deref().map(signed_off_meaning);
        let format = split.as_ref().map(|s| s.format);
        let reading = reading.unwrap_or_else(|reason| TagReading {
            verdict: Verdict::unverifiable(TargetKind::Tag, reason)
                .with_signature_kind(format.and_then(SignatureFormat::signature_kind)),
            record: None,
            fingerprint: None,
        });
        let parts = TagParts {
            object: &object,
            payload,
        };
        let mut verdict = self.graded(
            grading,
            reading.verdict.with_meaning(meaning),
            reading.record,
            Some(parts),
            check_second,
        );
        verdict.authenticator = self.authenticator(&verdict, reading.fingerprint.as_deref());
        CheckedTag {
            verdict,
            trailers,
            tagger_signed_at: tagger_signed_at(payload),
            tag_object_id: Some(id),
            tag_object: Some(object),
        }
    }
}

/// What the tag's carrier shows for `principal`. A malformed carrier is not
/// checked, and neither is one beside an SSH signature whose key type was not
/// observed, which grading leaves undecided.
#[implements("FR-098-AC-3")]
fn second_evidence(
    primary: &Primary,
    payload: &[u8],
    principal: &str,
    check: impl FnOnce(&[u8], &str, &str) -> SecondEvidence,
) -> SecondEvidence {
    match read_carrier(payload) {
        Carrier::Absent => SecondEvidence::Absent,
        Carrier::Malformed => SecondEvidence::Malformed,
        Carrier::WellFormed { .. } if *primary == Primary::Ssh(None) => {
            SecondEvidence::Unchecked(Reason::KeyTypeUnobserved)
        }
        Carrier::WellFormed {
            signed_payload,
            value,
        } => check(signed_payload, value, principal),
    }
}

/// Verifies and grades against the one snapshot a command captured. It cannot
/// be built without one, so no signature is graded under a policy the command
/// did not capture.
struct Verifier<'a> {
    git: Git<'a>,
    snapshot: &'a AllowedSignersSnapshot,
    gitsign: Option<&'a LoadedGitsign>,
    grading: Grading<'a>,
}

impl<'a> Verifier<'a> {
    fn new(
        repository: &'a Path,
        snapshot: &'a AllowedSignersSnapshot,
        gitsign: Option<&'a LoadedGitsign>,
        grading: Grading<'a>,
    ) -> Self {
        Self {
            git: Git {
                repository,
                allowed_signers: snapshot.path.clone(),
                keygen: snapshot.keygen.as_deref(),
            },
            snapshot,
            gitsign,
            grading,
        }
    }

    /// Checks a second signature with the selected `ssh-keygen`.
    fn second(&self, payload: &[u8], value: &str, principal: &str) -> SecondEvidence {
        self.git
            .check_second(payload, value, principal, || self.trusted_keys())
    }

    /// The commit the identity registry was read from, when one was named.
    fn registry_commit(&self) -> Option<String> {
        self.gitsign.map(|gitsign| gitsign.commit.clone())
    }

    #[implements("FR-095-AC-1", "FR-095-AC-2")]
    fn commit_checked(&self, revision: &str) -> CheckedMessage {
        let (checked, record) = self.commit_checked_unlabelled(revision);
        let mut verdict = self.snapshot.graded(
            self.grading,
            checked.verdict,
            record,
            None,
            |payload, value, principal| self.second(payload, value, principal),
        );
        verdict.authenticator = self
            .snapshot
            .authenticator(&verdict, verdict.key_fingerprint.as_deref());
        CheckedMessage {
            verdict: verdict.with_identity_registry_commit(self.registry_commit()),
            trailers: checked.trailers,
        }
    }

    fn commit_checked_unlabelled(&self, revision: &str) -> (CheckedMessage, Option<SshRecord>) {
        let kind = TargetKind::Commit;
        let unread = |verdict: Verdict| {
            (
                CheckedMessage {
                    verdict,
                    trailers: None,
                },
                None,
            )
        };
        if let Err(reason) = self.git.require_repository() {
            return unread(Verdict::unverifiable(kind, reason));
        }
        let id = match self.git.resolve(&format!("{revision}^{{commit}}")) {
            Ok(id) => id,
            Err(reason) => return unread(Verdict::unverifiable(kind, reason)),
        };
        let object = match self.git.successful(&["cat-file", "commit", &id]) {
            Ok(object) => object,
            Err(reason) => {
                return unread(
                    Verdict::unverifiable(kind, reason).with_verified_commit_id(Some(id)),
                );
            }
        };
        let trailers = self.git.parsed_trailers(object_message(&object));
        let meaning = trailers.as_deref().map(signed_off_meaning);
        let format = commit_signature_format(&object);
        let (verdict, record) = self.commit_verdict(&id, format).unwrap_or_else(|reason| {
            (
                Verdict::unverifiable(kind, reason)
                    .with_signature_kind(format.and_then(SignatureFormat::signature_kind)),
                None,
            )
        });
        let verdict = verdict
            .with_meaning(meaning)
            .with_verified_commit_id(Some(id));
        (CheckedMessage { verdict, trailers }, record)
    }

    fn commit_verdict(
        &self,
        id: &str,
        format: Option<SignatureFormat>,
    ) -> Result<(Verdict, Option<SshRecord>), Reason> {
        let (git, record) = match format {
            Some(SignatureFormat::Cms) => {
                return Ok((self.gitsign_verdict(TargetKind::Commit, id)?, None));
            }
            Some(SignatureFormat::Other) => (None, None),
            Some(SignatureFormat::Ssh) | None => {
                let (git, record) = self.git.git_grade(id)?;
                (Some(git), record)
            }
        };
        let verdict = classify_commit(&CommitObservation { format, git }, || self.trusted_keys());
        Ok((verdict, record))
    }

    /// Delegates a CMS-signed object to `gitsign`; `target` is the commit id or
    /// immutable annotated-tag object id. Without a supplied identity nothing
    /// is started.
    fn gitsign_verdict(&self, kind: TargetKind, target: &str) -> Result<Verdict, Reason> {
        let Some(loaded) = self.gitsign else {
            // The classifier asks for no probe without an identity.
            return Ok(classify_gitsign(kind, None, false, |_| Run::Unobserved));
        };
        let identity = loaded.trust.identity();
        let sets_key = self.git.repository_sets_gitsign_key()?;
        if sets_key {
            return Ok(classify_gitsign(kind, Some(&loaded.trust), true, |_| {
                Run::Unobserved
            }));
        }
        let tag_snapshot = if kind == TargetKind::Tag {
            Some(self.git.snapshot_tag_repository(target)?)
        } else {
            None
        };
        let run_repository = tag_snapshot
            .as_ref()
            .map_or(self.git.repository, |snapshot| snapshot.directory.path());
        let run_target = if tag_snapshot.is_some() {
            SNAPSHOT_TAG
        } else {
            target
        };
        Ok(classify_gitsign(
            kind,
            Some(&loaded.trust),
            false,
            |probe| {
                // The ref must name the resolved object before and after the run;
                // anything else is a run that cannot be trusted.
                if tag_snapshot
                    .as_ref()
                    .is_some_and(|snapshot| !snapshot.binds_object())
                {
                    return Run::SnapshotChanged;
                }
                let run = Git::gitsign_run(identity, kind, run_target, run_repository, probe);
                if tag_snapshot
                    .as_ref()
                    .is_some_and(|snapshot| !snapshot.binds_object())
                {
                    Run::SnapshotChanged
                } else {
                    run
                }
            },
        ))
    }

    fn tag_checked(&self, revision: &str) -> CheckedTag {
        let kind = TargetKind::Tag;
        let without_message = |verdict: Verdict| CheckedTag {
            verdict: verdict.with_identity_registry_commit(self.registry_commit()),
            trailers: None,
            tagger_signed_at: None,
            tag_object_id: None,
            tag_object: None,
        };
        match self.git.load(revision) {
            Ok(Some(loaded)) => {
                let name = revision.strip_prefix("refs/tags/").unwrap_or(revision);
                self.verify_loaded(name, loaded)
            }
            Ok(None) => without_message(classify_tag(&TagObservation::Lightweight, || {
                self.trusted_keys()
            })),
            Err(reason) => without_message(Verdict::unverifiable(kind, reason)),
        }
    }

    /// Verifies a loaded tag exactly as `tag_checked` does. `name` is the
    /// requested tag name without `refs/tags/`. It is compared with the object
    /// that was read by id and verified, so a ref that moves does not matter.
    #[implements("FR-036-AC-26", "FR-041-AC-42", "FR-047-AC-26")]
    fn verify_loaded(&self, name: &str, loaded: LoadedTag) -> CheckedTag {
        let split = split_tag_object(&loaded.object);
        let reading = self
            .tag_verdict(&loaded.id, split.as_ref())
            .and_then(|reading| {
                if reading.verdict.status == Status::SignedValid
                    && !names_tag(&loaded.object, &loaded.id, name)
                {
                    return Err(Reason::TagNameMismatch);
                }
                Ok(reading)
            });
        let mut checked = self.snapshot.finish_tag(
            self.grading,
            loaded,
            reading,
            |payload, value, principal| self.second(payload, value, principal),
        );
        checked.verdict = checked
            .verdict
            .with_identity_registry_commit(self.registry_commit());
        checked
    }

    #[implements(
        "FR-084-AC-2",
        "FR-084-AC-4",
        "FR-095-AC-1",
        "FR-095-AC-2",
        "FR-095-AC-5",
        "FR-095-AC-6"
    )]
    fn tag_verdict(&self, id: &str, split: Option<&SplitTag<'_>>) -> Result<TagReading, Reason> {
        let unobserved = |verdict| TagReading {
            verdict,
            record: None,
            fingerprint: None,
        };
        if split.is_some_and(|split| split.format == SignatureFormat::Cms) {
            return self.gitsign_verdict(TargetKind::Tag, id).map(unobserved);
        }
        let observation = match split {
            Some(split) => self.git.annotated_tag(id, split)?,
            None => TagObservation::NoSignature,
        };
        let verdict = classify_tag(&observation, || self.trusted_keys());
        // FR-084: only an accepted SSH tag signature can evidence a gesture.
        let principal = verdict.signer.as_ref().and_then(|s| s.principal.as_deref());
        Ok(match (verdict.status, split, principal) {
            (Status::SignedValid, Some(split), Some(principal)) => {
                let tagger_time = tagger_signed_at(split.payload);
                let (observation, record) =
                    self.git
                        .ssh_verification_observation(split, principal, tagger_time.as_ref());
                TagReading {
                    verdict: verdict.with_gesture(observation.gesture),
                    record,
                    fingerprint: observation.fingerprint,
                }
            }
            _ => unobserved(verdict),
        })
    }

    /// Whether the selected `ssh-keygen` reads the entries of the run's trusted
    /// bytes.
    fn trusted_keys(&self) -> TrustedKeys {
        self.snapshot
            .trusted_keys(|path, timeout| list_key(path, timeout, self.git.keygen))
    }
}

impl Git<'_> {
    /// Whether the configuration `gitsign` will see sets any `gitsign.*` key,
    /// asked as gitsign asks it, `git config --get-regexp .*` with no setting
    /// added, in `gitsign`'s own environment, and read as gitsign reads it.
    #[implements("FR-120-AC-3")]
    fn repository_sets_gitsign_key(&self) -> Result<bool, Reason> {
        let arguments = ["config", "--get-regexp", ".*"].map(OsStr::new);
        // Status 1 is git's answer that nothing matches.
        let outcome = run_tool("git", &arguments, self.repository, limits());
        let output = process_host::watched("git", &[0, 1], outcome)
            .map_err(|error| mechanics_reason(&error, Reason::GitNotStarted))?;
        match output.status.code() {
            Some(0) => Ok(config_sets_gitsign_key(&output.stdout)),
            Some(1) => Ok(false),
            _ => Err(Reason::UnrecognizedOutput),
        }
    }

    /// One `gitsign` invocation of the procedure, as separate arguments and
    /// never through a shell.
    fn gitsign_run(
        identity: &GitsignIdentity,
        kind: TargetKind,
        target: &str,
        repository: &Path,
        probe: Probe,
    ) -> Run {
        let (identity_flag, identity_value) = match probe {
            Probe::Exact | Probe::ExactIdentityAnyIssuer => {
                ("--certificate-identity", identity.certificate_identity())
            }
            Probe::AnyIdentityAnyIssuer | Probe::AnyIdentityExactIssuer => {
                ("--certificate-identity-regexp", ".*")
            }
        };
        let (issuer_flag, issuer_value) = match probe {
            Probe::Exact | Probe::AnyIdentityExactIssuer => (
                "--certificate-oidc-issuer",
                identity.certificate_oidc_issuer(),
            ),
            Probe::AnyIdentityAnyIssuer | Probe::ExactIdentityAnyIssuer => {
                ("--certificate-oidc-issuer-regexp", ".*")
            }
        };
        let subcommand = match kind {
            TargetKind::Commit => "verify",
            TargetKind::Tag => "verify-tag",
        };
        let arguments = [
            subcommand,
            identity_flag,
            identity_value,
            issuer_flag,
            issuer_value,
            "--",
            target,
        ]
        .map(OsStr::new);
        // The exact probe is the verification, so its failure is explained; the
        // wider probes after it read status 1 as an answer.
        let expected: &[i32] = match probe {
            Probe::Exact => &[0],
            _ => &[0, 1],
        };
        let outcome = run_tool(GITSIGN_PROGRAM, &arguments, repository, limits());
        observed(&process_host::watched(GITSIGN_PROGRAM, expected, outcome))
    }

    /// Makes an ordinary, non-bare repository whose sole tag ref,
    /// `refs/tags/verified`, names the already-resolved tag object, stored in
    /// the snapshot as a loose object. gitsign needs a tag ref and a normal
    /// `.git` layout, and its git library cannot read packed objects through an
    /// alternate, so the snapshot holds the object itself. The source repository
    /// is neither read nor reachable during verification, and a moved source ref
    /// or changed source configuration cannot affect it.
    #[implements("FR-040-AC-21", "FR-040-AC-22", "FR-040-AC-24", "FR-041-AC-18")]
    fn snapshot_tag_repository(&self, id: &str) -> Result<TagSnapshot, Reason> {
        let object = self.successful(&["cat-file", "tag", id])?;
        let directory = tempfile::tempdir().map_err(|_| Reason::SnapshotUnavailable)?;
        let git_directory = directory.path().join(".git");
        let unavailable = |_| Reason::SnapshotUnavailable;
        std::fs::create_dir_all(git_directory.join("objects")).map_err(unavailable)?;
        std::fs::create_dir_all(git_directory.join("refs/tags")).map_err(unavailable)?;
        std::fs::write(
            git_directory.join("config"),
            "[core]\n\trepositoryformatversion = 0\n\tbare = false\n",
        )
        .map_err(unavailable)?;
        std::fs::write(
            git_directory.join("HEAD"),
            format!("ref: refs/tags/{SNAPSHOT_TAG}\n"),
        )
        .map_err(unavailable)?;
        std::fs::write(
            git_directory.join("refs/tags").join(SNAPSHOT_TAG),
            format!("{id}\n"),
        )
        .map_err(unavailable)?;
        let object_path = git_directory.join("tag-object");
        std::fs::write(&object_path, &object).map_err(unavailable)?;
        let stdin = File::open(&object_path).map_err(unavailable)?;
        let stored = self.run_with_stdin(
            &["hash-object", "--literally", "-t", "tag", "-w", "--stdin"],
            Some(stdin),
            Some(directory.path()),
        )?;
        std::fs::remove_file(&object_path).map_err(unavailable)?;
        // The stored bytes must hash to the resolved id, or nothing is verified.
        if !stored.status.success() {
            return Err(Reason::SnapshotUnavailable);
        }
        if String::from_utf8_lossy(&stored.stdout).trim_end() != id {
            return Err(Reason::SnapshotObjectMismatch);
        }
        let snapshot = TagSnapshot {
            directory,
            object_id: id.to_owned(),
        };
        if !snapshot.binds_object() {
            return Err(Reason::SnapshotUnavailable);
        }
        Ok(snapshot)
    }

    /// Reads a trust source `<rev>:<path>` from the committed git object, once,
    /// as FR-037 defines: the revision is resolved to a full commit id (an
    /// annotated tag peeled, replace refs and grafts ignored) and the content is
    /// the blob at the path in that commit's tree, never the working tree or the
    /// index. Returns the commit id and the content.
    #[implements("FR-037-AC-24", "FR-095-AC-4")]
    fn read_trust_source(
        &self,
        address: &TrustSourceAddress,
    ) -> Result<(String, String), RegistryFailure> {
        let git_failed = RegistryFailure::Git;
        self.require_repository().map_err(git_failed)?;
        let commit = match self.resolve(&format!("{}^{{commit}}", address.revision())) {
            Ok(commit) => commit,
            Err(Reason::RevisionUnresolved) => return Err(RegistryFailure::Invalid),
            Err(reason) => return Err(git_failed(reason)),
        };
        let content = self
            .read_optional_trust_blob(&commit, address.path())?
            .ok_or(RegistryFailure::Invalid)?
            .content;
        Ok((commit, content))
    }

    /// An optional blob beside the trust source, at the commit already
    /// resolved for it; `None` only when the tree has no entry there.
    #[implements("FR-095-AC-3", "FR-097-AC-2", "FR-097-AC-3")]
    fn read_committed_sibling(
        &self,
        commit: &str,
        address: &TrustSourceAddress,
        suffix: &str,
    ) -> Result<Option<Vec<u8>>, CaptureFailure> {
        let path = format!("{}{suffix}", address.path());
        let content =
            self.read_optional_trust_blob(commit, &path)
                .map_err(|failure| match failure {
                    RegistryFailure::Invalid | RegistryFailure::Git(Reason::UnrecognizedOutput) => {
                        CaptureFailure::Invalid
                    }
                    RegistryFailure::Git(reason) => CaptureFailure::Git(reason),
                })?;
        Ok(content.map(|blob| blob.content.into_bytes()))
    }

    #[implements("FR-095-AC-3", "FR-095-AC-4")]
    fn read_optional_trust_blob(
        &self,
        commit: &str,
        path: &str,
    ) -> Result<Option<CommittedTrustBlob>, RegistryFailure> {
        let git_failed = RegistryFailure::Git;
        let listing = self
            .successful(&[
                "--literal-pathspecs",
                "ls-tree",
                "-z",
                "--full-tree",
                commit,
                "--",
                path,
            ])
            .map_err(git_failed)?;
        if listing.is_empty() {
            return Ok(None);
        }
        let object = regular_file_object(&listing, path).ok_or(RegistryFailure::Invalid)?;
        let size = self
            .successful(&["cat-file", "-s", &object])
            .map_err(git_failed)?;
        let size: u64 = std::str::from_utf8(&size)
            .ok()
            .and_then(|text| text.trim_end().parse().ok())
            .ok_or(RegistryFailure::Git(Reason::UnrecognizedOutput))?;
        if size > MAX_TRUST_SOURCE_BYTES {
            return Err(RegistryFailure::Invalid);
        }
        let bytes = self
            .successful(&["cat-file", "blob", &object])
            .map_err(git_failed)?;
        if u64::try_from(bytes.len()).map_or(true, |len| len > MAX_TRUST_SOURCE_BYTES) {
            return Err(RegistryFailure::Invalid);
        }
        let content = String::from_utf8(bytes).map_err(|_| RegistryFailure::Invalid)?;
        Ok(Some(CommittedTrustBlob {
            id: object,
            content,
        }))
    }

    /// What git reports for a commit, and the key its success record names:
    /// the one record of `%GG` for the principal `%GS`, when git accepted the
    /// signature and the record's fingerprint is `%GF`.
    #[implements("FR-097-AC-14")]
    fn git_grade(&self, id: &str) -> Result<(GitGrade, Option<SshRecord>), Reason> {
        let verify_accepted = self.run(&["verify-commit", id])?.status.success();
        let log = self.successful(&[
            "log",
            "-1",
            "--no-show-signature",
            "--format=%G?%x00%GF%x00%GS%x00%GG",
            id,
        ])?;
        let text = String::from_utf8(log).map_err(|_| Reason::UnrecognizedOutput)?;
        let mut fields = text.trim_end_matches('\n').splitn(4, '\0');
        let (Some(grade), Some(fingerprint), Some(principal), Some(output)) =
            (fields.next(), fields.next(), fields.next(), fields.next())
        else {
            return Err(Reason::UnrecognizedOutput);
        };
        let mut codes = grade.chars();
        let (Some(grade), None) = (codes.next(), codes.next()) else {
            return Err(Reason::UnrecognizedOutput);
        };
        let record = (grade == 'G' && verify_accepted)
            .then(|| SshRecord::from_success_output(output.as_bytes(), principal, "git"))
            .flatten()
            .filter(|record| record.fingerprint == fingerprint);
        let git = GitGrade {
            verify_accepted,
            grade,
            fingerprint: (!fingerprint.is_empty()).then(|| fingerprint.to_owned()),
            principal: (!principal.is_empty()).then(|| principal.to_owned()),
        };
        Ok((git, record))
    }

    /// Resolves the tag `revision` and reads its object and trailer block;
    /// `None` for a lightweight tag.
    fn load(&self, revision: &str) -> Result<Option<LoadedTag>, Reason> {
        let Some((id, object)) = self.load_tag(revision, false)? else {
            return Ok(None);
        };
        Ok(Some(self.loaded(id, object)))
    }

    fn load_listed(&self, name: &str) -> Result<Option<LoadedTag>, Reason> {
        let revision = format!("refs/tags/{name}");
        let Some((id, object)) = self.load_tag(&revision, true)? else {
            return Ok(None);
        };
        Ok(Some(self.loaded(id, object)))
    }

    fn loaded(&self, id: String, object: Vec<u8>) -> LoadedTag {
        let split = split_tag_object(&object);
        let payload = split.as_ref().map_or(object.as_slice(), |s| s.payload);
        let trailers = self.parsed_trailers(object_message(payload));
        LoadedTag {
            id,
            object,
            trailers,
        }
    }

    /// The id and object of an annotated tag; `None` for a lightweight tag.
    fn load_tag(
        &self,
        revision: &str,
        listed_ref: bool,
    ) -> Result<Option<(String, Vec<u8>)>, Reason> {
        self.require_repository()?;
        if !listed_ref && !self.names_tag_ref(revision)? {
            return Err(Reason::RevisionUnresolved);
        }
        let id = self.resolve(revision)?;
        let kind = self.successful(&["cat-file", "-t", &id])?;
        match kind.as_slice() {
            b"commit\n" => Ok(None),
            b"tag\n" => {
                let object = self.successful(&["cat-file", "tag", &id])?;
                Ok(Some((id, object)))
            }
            _ => Err(Reason::RevisionUnresolved),
        }
    }

    /// Observes flags on stderr independently of a successful-verification
    /// record on stdout. The tag's signature block is passed as extracted and
    /// never parsed; a run that fails or cannot start evidences nothing.
    #[implements(
        "FR-037-AC-23",
        "FR-041-AC-31",
        "FR-041-AC-36",
        "FR-084-AC-2",
        "FR-084-AC-4",
        "FR-095-AC-5",
        "FR-097-AC-14"
    )]
    fn ssh_verification_observation(
        &self,
        split: &SplitTag<'_>,
        principal: &str,
        tagger_time: Option<&SignedAt>,
    ) -> (SshVerificationObservation, Option<SshRecord>) {
        let verify_time = tagger_time.and_then(ssh_keygen_verify_time);
        let run = || -> Option<(SshVerificationObservation, Option<SshRecord>)> {
            let output = verify_for_principal(
                &self.allowed_signers,
                self.keygen,
                &SignedBytes::of_tag(split),
                principal,
                verify_time.as_deref(),
            )
            .ok()?;
            output.status.success().then(|| {
                let observation = SshVerificationObservation::from_successful_output(
                    &output.stdout,
                    &output.stderr,
                    principal,
                );
                let record = SshRecord::from_success_output(&output.stdout, principal, "git");
                (observation, record)
            })
        };
        run().unwrap_or((
            SshVerificationObservation {
                gesture: EvidencedGesture::None,
                fingerprint: None,
            },
            None,
        ))
    }

    /// Whether `revision` names a ref under `refs/tags/`.
    fn names_tag_ref(&self, revision: &str) -> Result<bool, Reason> {
        // A full refs/tags name can contain an option-like short name even
        // though the revision itself does not begin with `-`.
        if revision
            .strip_prefix("refs/tags/")
            .unwrap_or(revision)
            .starts_with('-')
        {
            return Ok(false);
        }
        let output = self.run(&["rev-parse", "--symbolic-full-name", revision])?;
        Ok(output.status.success() && output.stdout.starts_with(b"refs/tags/"))
    }

    #[implements("FR-037-AC-23", "FR-041-AC-31", "FR-041-AC-36")]
    fn annotated_tag(&self, id: &str, split: &SplitTag<'_>) -> Result<TagObservation, Reason> {
        if split.format == SignatureFormat::Other {
            return Ok(TagObservation::Signature {
                format: SignatureFormat::Other,
                verify_accepted: false,
                check: None,
                principal: PrincipalLookup::NotRun,
            });
        }
        let tagger_time = tagger_signed_at(split.payload);
        let verify_accepted = self.run(&["verify-tag", id])?.status.success();
        let (check, principal) = if verify_accepted {
            (
                None,
                self.find_principal(split.signature, tagger_time.as_ref())?,
            )
        } else {
            (
                Some(ssh_check(split.signature, split.payload, self.keygen)?),
                PrincipalLookup::NotRun,
            )
        };
        Ok(TagObservation::Signature {
            format: SignatureFormat::Ssh,
            verify_accepted,
            check,
            principal,
        })
    }

    /// The first principal `ssh-keygen -Y find-principals` prints for `signature`.
    #[implements("FR-037-AC-23", "FR-041-AC-31", "FR-041-AC-36")]
    fn find_principal(
        &self,
        signature: &[u8],
        tagger_time: Option<&SignedAt>,
    ) -> Result<PrincipalLookup, Reason> {
        let verify_time = tagger_time.and_then(ssh_keygen_verify_time);
        match self.find_principals_at_time(signature, verify_time.as_deref())? {
            Some(principals) => Ok(principals
                .into_iter()
                .next()
                .map_or(PrincipalLookup::Rejected, PrincipalLookup::Found)),
            None => Ok(PrincipalLookup::NotStarted),
        }
    }

    /// Every principal `ssh-keygen -Y find-principals` prints for `signature`,
    /// none when it refuses; `None` when it cannot start.
    fn find_principals(&self, signature: &[u8]) -> Result<Option<Vec<String>>, Reason> {
        self.find_principals_at_time(signature, None)
    }

    /// Finds principals at the tagger date when a signed tag supplied one.
    #[implements("FR-037-AC-23", "FR-041-AC-31", "FR-041-AC-36")]
    fn find_principals_at_time(
        &self,
        signature: &[u8],
        verify_time: Option<&OsStr>,
    ) -> Result<Option<Vec<String>>, Reason> {
        let directory = tempfile::tempdir().map_err(|_| Reason::UnrecognizedOutput)?;
        let signature_path = directory.path().join("signature");
        std::fs::write(&signature_path, signature).map_err(|_| Reason::UnrecognizedOutput)?;
        let mut owned_arguments = vec![OsString::from("-Y"), OsString::from("find-principals")];
        if let Some(verify_time) = verify_time {
            owned_arguments.extend([
                OsString::from("-O"),
                OsString::from(format!("verify-time={}", verify_time.to_string_lossy())),
            ]);
        }
        owned_arguments.extend([
            OsString::from("-s"),
            signature_path.as_os_str().to_owned(),
            OsString::from("-f"),
            self.allowed_signers.as_os_str().to_owned(),
        ]);
        let arguments: Vec<&OsStr> = owned_arguments.iter().map(OsString::as_os_str).collect();
        let result = ssh_program(self.keygen).and_then(|(executable, path)| {
            process_host::run_configured(
                executable.as_os_str(),
                &arguments,
                Some(directory.path()),
                &judging_environment(&path),
                &[],
                limits(),
            )
        });
        let result = process_host::watched("ssh-keygen", &[0, 255], result);
        match result {
            Ok(output) if output.status.success() => Ok(Some(
                std::str::from_utf8(&output.stdout)
                    .unwrap_or_default()
                    .lines()
                    .take_while(|line| !line.is_empty())
                    .map(str::to_owned)
                    .collect(),
            )),
            Ok(_) => Ok(Some(Vec::new())),
            Err(ProcessError::Unavailable { .. }) => Ok(None),
            Err(error) => Err(mechanics_reason(&error, Reason::UnrecognizedOutput)),
        }
    }

    /// The one principal the trusted entries give the key of `signature`.
    fn only_principal(&self, signature: &[u8]) -> Option<String> {
        let mut principals = self.find_principals(signature).ok()??;
        principals.sort();
        principals.dedup();
        match principals.as_slice() {
            [_] => principals.pop(),
            _ => None,
        }
    }

    /// Verifies a second signature for `principal` over `signed_payload` with
    /// `ssh-keygen -Y verify` at the date the tag claims, and takes its key from
    /// the one success record. The carrier value is only rewrapped; nothing here
    /// reads inside it.
    #[implements("FR-098-AC-2", "FR-098-AC-4", "FR-098-AC-10", "FR-098-AC-17")]
    fn check_second(
        &self,
        signed_payload: &[u8],
        value: &str,
        principal: &str,
        trusted_keys: impl FnOnce() -> TrustedKeys,
    ) -> SecondEvidence {
        let claimed = tagger_signed_at(signed_payload);
        let verify_time = claimed.as_ref().and_then(ssh_keygen_verify_time);
        let armored = armor(value);
        let signed = SignedBytes {
            signature: armored.as_bytes(),
            payload: signed_payload,
            namespace: SECOND_SIGNATURE_NAMESPACE,
        };
        match verify_for_principal(
            &self.allowed_signers,
            self.keygen,
            &signed,
            principal,
            verify_time.as_deref(),
        ) {
            Ok(output) => match output.status.code() {
                Some(0) => SshRecord::from_success_output(
                    &output.stdout,
                    principal,
                    SECOND_SIGNATURE_NAMESPACE,
                )
                .map_or(
                    SecondEvidence::Unchecked(Reason::UnrecognizedOutput),
                    SecondEvidence::Verified,
                ),
                Some(_) => unchecked_reason(trusted_keys())
                    .map_or(SecondEvidence::Rejected, SecondEvidence::Unchecked),
                None => SecondEvidence::Unchecked(Reason::UnrecognizedOutput),
            },
            Err(reason) => SecondEvidence::Unchecked(reason),
        }
    }

    /// The output of `git interpret-trailers --parse --no-divider` for
    /// `message`, read in the isolated directory `meaning` describes; `None` when
    /// git could not read it.
    fn parsed_trailers(&self, message: &[u8]) -> Option<String> {
        let directory = tempfile::tempdir().ok()?;
        let path = directory.path().join("message");
        if message.contains(&0) {
            return None;
        }
        std::fs::write(&path, message).ok()?;
        let output = self
            .run_with_stdin(
                &["interpret-trailers", "--parse", "--no-divider"],
                Some(File::open(&path).ok()?),
                Some(directory.path()),
            )
            .ok()?;
        if !output.status.success() {
            return None;
        }
        String::from_utf8(output.stdout).ok()
    }

    fn require_repository(&self) -> Result<(), Reason> {
        if !self.repository.is_dir() {
            return Err(Reason::RepositoryUnavailable);
        }
        if self.run(&["rev-parse", "--git-dir"])?.status.success() {
            Ok(())
        } else {
            Err(Reason::RepositoryUnavailable)
        }
    }

    /// Resolves `expression` to a full object id.
    fn resolve(&self, expression: &str) -> Result<String, Reason> {
        let output = self.run(&[
            "rev-parse",
            "--verify",
            "--quiet",
            "--end-of-options",
            expression,
        ])?;
        let id = output
            .status
            .success()
            .then(|| String::from_utf8(output.stdout).ok())
            .flatten()
            .map(|text| text.trim_end_matches('\n').to_owned())
            .filter(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_hexdigit()));
        id.ok_or(Reason::RevisionUnresolved)
    }

    /// Standard output of a git command that must exit with status 0.
    fn successful(&self, arguments: &[&str]) -> Result<Vec<u8>, Reason> {
        let output = self.run(arguments)?;
        if output.status.success() {
            Ok(output.stdout)
        } else {
            Err(Reason::UnrecognizedOutput)
        }
    }

    /// Runs git with only the allowed-signers setting from the request.
    fn run(&self, arguments: &[&str]) -> Result<CompletedProcess, Reason> {
        self.run_with_stdin(arguments, None, None)
    }

    /// Runs git with `stdin` as standard input when given. With `isolated`, git
    /// runs in that directory and, with the ceiling on its parent, cannot
    /// discover a repository there or above it (git ignores a ceiling equal to
    /// the working directory itself).
    #[implements("FR-040-AC-32")]
    fn run_with_stdin(
        &self,
        arguments: &[&str],
        stdin: Option<File>,
        isolated: Option<&Path>,
    ) -> Result<CompletedProcess, Reason> {
        let (git, path) = resolve_program("git").map_err(|error| {
            process_host::report_failure("git", Err(&error));
            mechanics_reason(&error, Reason::GitNotStarted)
        })?;
        let mut setting = OsString::from("gpg.ssh.allowedSignersFile=");
        setting.push(self.allowed_signers.as_os_str());
        let mut ssh_setting = OsString::from("gpg.ssh.program=");
        #[cfg(windows)]
        let local_keygen = find_executable("ssh-keygen", &path);
        #[cfg(windows)]
        let default_keygen = local_keygen
            .as_deref()
            .map_or(OsStr::new(NULL_DEVICE), Path::as_os_str);
        #[cfg(not(windows))]
        let default_keygen = OsStr::new("ssh-keygen");
        ssh_setting.push(self.keygen.map_or(default_keygen, Path::as_os_str));
        let mut all: Vec<&OsStr> = vec![
            OsStr::new("-c"),
            &setting,
            OsStr::new("-c"),
            &ssh_setting,
            OsStr::new("-c"),
            OsStr::new("gpg.program=false"),
            OsStr::new("-c"),
            OsStr::new("gpg.openpgp.program=false"),
            OsStr::new("-c"),
            OsStr::new("gpg.x509.program=false"),
            OsStr::new("-c"),
            OsStr::new("trailer.separators=:"),
        ];
        #[cfg(windows)]
        all.extend([
            OsStr::new("-c"),
            OsStr::new("advice.graftFileDeprecated=false"),
        ]);
        all.extend(arguments.iter().map(OsStr::new));
        let removed: Vec<&OsStr> = REMOVED_ENVIRONMENT.iter().map(OsStr::new).collect();
        let mut environment: Vec<(&OsStr, &OsStr)> = judging_environment(&path).to_vec();
        environment.extend([
            (OsStr::new("GIT_CONFIG_NOSYSTEM"), OsStr::new("1")),
            (OsStr::new("GIT_CONFIG_GLOBAL"), OsStr::new(NULL_DEVICE)),
            (OsStr::new("GIT_OPTIONAL_LOCKS"), OsStr::new("0")),
            // The attributes file of the system never reaches a comparison.
            (OsStr::new("GIT_ATTR_NOSYSTEM"), OsStr::new("1")),
            // Neither a replace ref nor a graft may change what an object id names.
            (OsStr::new("GIT_NO_REPLACE_OBJECTS"), OsStr::new("1")),
            #[cfg(windows)]
            (OsStr::new("GIT_GRAFT_FILE"), OsStr::new(NULL_DEVICE)),
            #[cfg(not(windows))]
            (
                OsStr::new("GIT_GRAFT_FILE"),
                OsStr::new("/nonexistent/grafts"),
            ),
        ]);
        if let Some(parent) = isolated.and_then(Path::parent) {
            environment.push((OsStr::new("GIT_CEILING_DIRECTORIES"), parent.as_os_str()));
        }
        let directory = isolated.unwrap_or(self.repository);
        let outcome = match stdin {
            Some(stdin) => process_host::run_configured_stdin(
                git.as_os_str(),
                &all,
                Some(directory),
                &environment,
                &removed,
                stdin,
                limits(),
            ),
            None => process_host::run_configured(
                git.as_os_str(),
                &all,
                Some(directory),
                &environment,
                &removed,
                limits(),
            ),
        };
        // Status 1 is git's answer that a ref or a signature does not hold.
        process_host::watched("git", &[0, 1], outcome)
            .map_err(|error| mechanics_reason(&error, Reason::GitNotStarted))
    }
}

fn ssh_keygen_verify_time(signed_at: &SignedAt) -> Option<OsString> {
    let timestamp = time::OffsetDateTime::parse(
        signed_at.as_str(),
        &time::format_description::well_known::Rfc3339,
    )
    .ok()?;
    ssh_keygen_time(timestamp)
}

/// An instant as `ssh-keygen` reads it in the judging environment.
fn ssh_keygen_time(utc: time::OffsetDateTime) -> Option<OsString> {
    let format =
        time::format_description::parse_borrowed::<3>("[year][month][day][hour][minute][second]")
            .ok()?;
    Some(OsString::from(utc.format(&format).ok()?))
}

/// An armored SSH signature with the bytes and the namespace it covers.
struct SignedBytes<'a> {
    signature: &'a [u8],
    payload: &'a [u8],
    namespace: &'static str,
}

impl<'a> SignedBytes<'a> {
    /// The signature git made for a tag.
    const fn of_tag(split: &SplitTag<'a>) -> Self {
        Self {
            signature: split.signature,
            payload: split.payload,
            namespace: "git",
        }
    }
}

/// `ssh-keygen -Y verify` of `signed` for `principal` against the trusted
/// entries, judged at `verify_time` or else at the clock of the run. An error
/// when the run could not be prepared or completed.
fn verify_for_principal(
    allowed_signers: &Path,
    keygen: Option<&Path>,
    signed: &SignedBytes<'_>,
    principal: &str,
    verify_time: Option<&OsStr>,
) -> Result<CompletedProcess, Reason> {
    let unprepared = |_| Reason::UnrecognizedOutput;
    let directory = tempfile::tempdir().map_err(unprepared)?;
    let signature_path = directory.path().join("signature");
    let payload_path = directory.path().join("payload");
    std::fs::write(&signature_path, signed.signature).map_err(unprepared)?;
    std::fs::write(&payload_path, signed.payload).map_err(unprepared)?;
    let stdin = File::open(&payload_path).map_err(unprepared)?;
    let mut owned_arguments = vec![
        OsString::from("-Y"),
        OsString::from("verify"),
        OsString::from("-vv"),
    ];
    if let Some(verify_time) = verify_time {
        owned_arguments.extend([
            OsString::from("-O"),
            OsString::from(format!("verify-time={}", verify_time.to_string_lossy())),
        ]);
    }
    owned_arguments.extend([
        OsString::from("-f"),
        allowed_signers.as_os_str().to_owned(),
        OsString::from("-I"),
        OsString::from(principal),
        OsString::from("-n"),
        OsString::from(signed.namespace),
        OsString::from("-s"),
        signature_path.as_os_str().to_owned(),
    ]);
    let arguments: Vec<&OsStr> = owned_arguments.iter().map(OsString::as_os_str).collect();
    let outcome = ssh_program(keygen).and_then(|(executable, path)| {
        process_host::run_configured_stdin(
            executable.as_os_str(),
            &arguments,
            Some(directory.path()),
            &judging_environment(&path),
            &[],
            stdin,
            limits(),
        )
    });
    process_host::watched("ssh-keygen", &[0], outcome)
        .map_err(|error| mechanics_reason(&error, Reason::SshKeygenNotStarted))
}

/// The object id of the one regular-file entry (mode 100644 or 100755) that
/// `git ls-tree -z` listed for `path`, or `None` when the path is absent or is a
/// symbolic link, submodule or tree.
pub(crate) fn regular_file_object(listing: &[u8], path: &str) -> Option<String> {
    regular_file_entry(listing, path).map(|(_, object)| object)
}

/// The mode and object id of the entry that [`regular_file_object`] accepts.
pub(crate) fn regular_file_entry(listing: &[u8], path: &str) -> Option<(String, String)> {
    let mut entries = listing
        .split(|byte| *byte == 0)
        .filter(|entry| !entry.is_empty());
    let entry = std::str::from_utf8(entries.next()?).ok()?;
    if entries.next().is_some() {
        return None;
    }
    let (header, name) = entry.split_once('\t')?;
    let mut fields = header.split(' ');
    let (mode, kind, object) = (fields.next()?, fields.next()?, fields.next()?);
    (name == path && kind == "blob" && matches!(mode, "100644" | "100755"))
        .then(|| (mode.to_owned(), object.to_owned()))
}

const fn limits() -> ProcessLimits {
    ProcessLimits {
        timeout: PROCESS_TIMEOUT,
        max_output_bytes: MAX_OUTPUT_BYTES,
    }
}

/// Checks `signature` over `payload` with `ssh-keygen -Y check-novalidate`,
/// passing both parts unchanged.
fn ssh_check(signature: &[u8], payload: &[u8], keygen: Option<&Path>) -> Result<SshCheck, Reason> {
    let directory = tempfile::tempdir().map_err(|_| Reason::UnrecognizedOutput)?;
    let signature_path = directory.path().join("signature");
    let payload_path = directory.path().join("payload");
    std::fs::write(&signature_path, signature).map_err(|_| Reason::UnrecognizedOutput)?;
    std::fs::write(&payload_path, payload).map_err(|_| Reason::UnrecognizedOutput)?;
    let stdin = File::open(&payload_path).map_err(|_| Reason::UnrecognizedOutput)?;
    let arguments = [
        OsStr::new("-Y"),
        OsStr::new("check-novalidate"),
        OsStr::new("-n"),
        OsStr::new("git"),
        OsStr::new("-s"),
        signature_path.as_os_str(),
    ];
    let result = ssh_program(keygen).and_then(|(executable, path)| {
        process_host::run_configured_stdin(
            executable.as_os_str(),
            &arguments,
            Some(directory.path()),
            &judging_environment(&path),
            &[],
            stdin,
            limits(),
        )
    });
    // Status 255 is the answer that this is no signature over the payload.
    let result = process_host::watched("ssh-keygen", &[0, 255], result);
    match result {
        Ok(output) if output.status.success() => Ok(SshCheck::Accepted),
        Ok(_) => Ok(SshCheck::Rejected),
        Err(ProcessError::Unavailable { .. }) => Ok(SshCheck::NotStarted),
        Err(error) => Err(mechanics_reason(&error, Reason::UnrecognizedOutput)),
    }
}

/// Reads the entries of the allowed-signers file, giving `run` one key file at a
/// time in a private directory that holds nothing else, with what is left of one
/// wall-clock limit. Nothing from a signature or a signed object is in reach.
#[implements("FR-036-AC-18", "FR-036-AC-20")]
fn read_snapshot_keys(
    allowed_signers: &Path,
    mut run: impl FnMut(&Path, Duration) -> Run,
) -> TrustedKeys {
    let (Ok(allowed_signers), Ok(directory)) = (
        std::fs::read_to_string(allowed_signers),
        tempfile::tempdir(),
    ) else {
        return TrustedKeys::ReadUnobserved;
    };
    let path = directory.path().join("key");
    let deadline = Instant::now() + PROCESS_TIMEOUT;
    read_trusted_keys(&allowed_signers, |key| {
        let timeout = deadline.saturating_duration_since(Instant::now());
        if timeout.is_zero() {
            Run::TimedOut
        } else if std::fs::write(&path, key).is_err() {
            Run::Unobserved
        } else {
            run(&path, timeout)
        }
    })
}

/// `ssh-keygen -l` on the public key file at `path`, in its directory.
#[implements("FR-036-AC-22")]
fn list_key(path: &Path, timeout: Duration, keygen: Option<&Path>) -> Run {
    let arguments = [OsStr::new("-l"), OsStr::new("-f"), path.as_os_str()];
    let outcome = ssh_program(keygen).and_then(|(executable, search)| {
        process_host::run_configured(
            executable.as_os_str(),
            &arguments,
            path.parent(),
            &judging_environment(&search),
            &[],
            ProcessLimits {
                timeout,
                max_output_bytes: MAX_OUTPUT_BYTES,
            },
        )
    });
    // Status 255 says that the line holds no key.
    observed(&process_host::watched("ssh-keygen", &[0, 255], outcome))
}

#[cfg(test)]
mod tests {
    use ix_trace_rs::trace;

    use super::*;
    use crate::offline_ssh::ssh_key_fixture::TestKey;

    #[test]
    #[trace("FR-109-AC-10", "FR-109-AC-11")]
    fn the_authority_of_a_signer_follows_the_given_time_and_not_the_tagger_date() {
        // 2025-02-03T03:34:20Z, inside the window below.
        const TAGGED: u64 = 1_738_553_660;
        const WINDOW: &str = "valid-after=\"20250203033419Z\",valid-before=\"20250203033421Z\" ";
        let key = TestKey::ed25519(1);
        let payload = format!(
            "object {}\ntype commit\ntag t\ntagger A <a@example.invalid> {TAGGED} +0000\n\nmessage\n",
            "a".repeat(40)
        );
        let object = [
            payload.as_bytes(),
            key.sign("git", payload.as_bytes()).as_bytes(),
        ]
        .concat();
        let snapshot = |options: &str| {
            let line = format!("alice {options}{}\n", key.public_line());
            snapshot_allowed_signers(line.as_bytes(), None, None, None, None).expect("snapshot")
        };
        let limited = snapshot(WINDOW);
        for (seconds, authority) in [
            (TAGGED - 2, SignerAuthority::NotCurrent),
            (TAGGED - 1, SignerAuthority::Current),
            (TAGGED, SignerAuthority::Current),
            (TAGGED + 1, SignerAuthority::Current),
            (TAGGED + 2, SignerAuthority::NotCurrent),
            (u64::MAX, SignerAuthority::Unchecked),
        ] {
            assert_eq!(
                limited.authority_at(&object, "alice", seconds),
                authority,
                "{seconds}"
            );
        }
        assert_eq!(
            limited.authority_at(&object, "bob", TAGGED),
            SignerAuthority::NotCurrent
        );
        assert_eq!(
            limited.authority_at(payload.as_bytes(), "alice", TAGGED),
            SignerAuthority::Unchecked
        );
        assert_eq!(
            snapshot("").authority_at(&object, "alice", TAGGED * 2),
            SignerAuthority::Current
        );
        let gitsign = format!(
            "{payload}-----BEGIN SIGNED MESSAGE-----\nAAAA\n-----END SIGNED MESSAGE-----\n"
        );
        assert_eq!(
            limited.authority_at(gitsign.as_bytes(), "alice", TAGGED),
            SignerAuthority::WithoutEntry
        );
    }

    #[test]
    #[trace("FR-040-AC-23")]
    fn the_snapshot_binds_only_while_its_ref_names_the_resolved_object() {
        let id = "a".repeat(40);
        let directory = tempfile::tempdir().expect("tempdir");
        let tags = directory.path().join(".git/refs/tags");
        std::fs::create_dir_all(&tags).expect("tags");
        let snapshot = TagSnapshot {
            directory,
            object_id: id.clone(),
        };
        // No ref at all, as when it is deleted.
        assert!(!snapshot.binds_object());
        std::fs::write(tags.join(SNAPSHOT_TAG), format!("{id}\n")).expect("ref");
        assert!(snapshot.binds_object());
        std::fs::write(tags.join(SNAPSHOT_TAG), format!("{}\n", "b".repeat(40))).expect("moved");
        assert!(!snapshot.binds_object());
        std::fs::write(tags.join(SNAPSHOT_TAG), format!("{id}{id}\n")).expect("longer");
        assert!(!snapshot.binds_object());
    }

    #[test]
    #[trace("FR-040-AC-7")]
    fn gitsign_process_failures_are_observed_as_runs() {
        use engineering_assurance::signature_verify::Run;
        let failure = |error| observed(&Err(error));
        assert_eq!(
            failure(ProcessError::TimedOut {
                timeout: PROCESS_TIMEOUT
            }),
            Run::TimedOut
        );
        assert_eq!(
            failure(ProcessError::OutputTooLarge {
                stream: "stdout",
                limit: MAX_OUTPUT_BYTES
            }),
            Run::CutShort
        );
        assert_eq!(
            failure(ProcessError::Unavailable {
                detail: "missing".to_owned()
            }),
            Run::NotStarted
        );
        #[cfg(unix)]
        {
            use std::os::unix::process::ExitStatusExt;
            let killed = CompletedProcess {
                status: std::process::ExitStatus::from_raw(9),
                stdout: Vec::new(),
                stderr: Vec::new(),
            };
            assert_eq!(observed(&Ok(killed)), Run::Signaled);
        }
        assert_eq!(
            failure(ProcessError::PipeUnavailable { stream: "stdout" }),
            Run::Unobserved
        );
    }

    #[test]
    #[trace("FR-036-AC-6")]
    fn timeout_and_oversized_output_are_unverifiable_reasons() {
        let timed_out = mechanics_reason(
            &ProcessError::TimedOut {
                timeout: PROCESS_TIMEOUT,
            },
            Reason::GitNotStarted,
        );
        assert_eq!(timed_out, Reason::Timeout);
        let oversized = mechanics_reason(
            &ProcessError::OutputTooLarge {
                stream: "stdout",
                limit: MAX_OUTPUT_BYTES,
            },
            Reason::GitNotStarted,
        );
        assert_eq!(oversized, Reason::OutputExceeded);
        let not_started = mechanics_reason(
            &ProcessError::Unavailable {
                detail: "missing".to_owned(),
            },
            Reason::GitNotStarted,
        );
        assert_eq!(not_started, Reason::GitNotStarted);
    }
}

#[cfg(test)]
pub(crate) mod enrollment_tests {
    use super::*;
    use engineering_assurance::signature_verify::{
        AUTHENTICATOR_ENROLLMENT_PROTOCOL, AuthenticatorClass, AuthenticatorEnrollmentEntry,
        KeyRole, KeyType,
    };
    use engineering_assurance::signature_verify::{Signer, SignerSource};
    use ix_trace_rs::trace;
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;

    /// The file names and the key file of one entry read.
    fn read_input(path: &Path) -> (Vec<OsString>, String) {
        let directory = path.parent().expect("directory");
        let names = std::fs::read_dir(directory)
            .expect("read directory")
            .map(|entry| entry.expect("entry").file_name())
            .collect();
        (names, std::fs::read_to_string(path).expect("key file"))
    }

    #[test]
    #[trace("FR-036-AC-20", "FR-036-AC-25")]
    fn entry_reads_get_only_trusted_keys_and_run_once_for_a_snapshot() {
        let directory = tempfile::tempdir().expect("directory");
        let signers = directory.path().join("allowed");
        std::fs::write(
            &signers,
            "\"A Signer\" namespaces=\"git\" ssh-ed25519 AAAAfictional1 a comment\n\
             bob@example.invalid ssh-ed25519 AAAAfictional1\n\
             carol@example.invalid cert-authority ssh-rsa AAAAfictional2\n",
        )
        .expect("signers");
        let snapshot =
            capture_allowed_signers(directory.path(), &AllowedSignersSource::File(signers))
                .expect("snapshot");
        let mut inputs = Vec::new();
        let answer = snapshot.trusted_keys(|path, _| {
            inputs.push(read_input(path));
            Run::Exit(0)
        });
        assert_eq!(answer, TrustedKeys::EveryEntryRead);
        let only_key = |text: &str| (vec![OsString::from("key")], text.to_owned());
        assert_eq!(
            inputs,
            [
                only_key("ssh-ed25519 AAAAfictional1\n"),
                only_key("ssh-rsa AAAAfictional2\n"),
            ]
        );
        // A later failed check of the same command starts no read.
        let again = snapshot.trusted_keys(|_, _| panic!("the entries were read twice"));
        assert_eq!(again, answer);
    }

    #[cfg(unix)]
    #[test]
    #[trace("FR-120-AC-3")]
    fn a_failed_ssh_keygen_verification_shows_its_reason() {
        let directory = tempfile::tempdir().expect("directory");
        let keygen = crate::process_host::failing_program(directory.path());
        let signers = directory.path().join("allowed");
        std::fs::write(&signers, "").expect("signers");
        let signed = SignedBytes {
            signature: b"signature",
            payload: b"payload",
            namespace: "git",
        };
        crate::process_host::take_reports();
        verify_for_principal(&signers, Some(&keygen), &signed, "a", None).expect("ran");
        assert!(crate::process_host::take_reports().contains("stand-in-program-reason"));
        assert!(ssh_check(b"signature", b"payload", Some(&keygen)).is_ok());
        assert!(crate::process_host::take_reports().contains("stand-in-program-reason"));

        crate::process_host::broken_repository(directory.path());
        assert!(run_git(directory.path(), &["rev-parse", "HEAD"]).is_ok());
        assert!(crate::process_host::take_reports().contains("stand-in-git-dir"));
    }

    #[test]
    #[trace("FR-036-AC-18")]
    fn a_reading_that_cannot_be_prepared_is_unobserved() {
        let directory = tempfile::tempdir().expect("directory");
        let answer = read_snapshot_keys(&directory.path().join("absent"), |_, _| {
            panic!("nothing can be read")
        });
        assert_eq!(answer, TrustedKeys::ReadUnobserved);
    }

    #[test]
    #[trace("FR-095-AC-4", "FR-095-AC-2")]
    fn enrollment_absolute_snapshot_retains_both_original_inputs() {
        let directory = tempfile::tempdir().expect("directory");
        let signers = directory.path().join("allowed");
        let original = b"fixture signer bytes\n";
        std::fs::write(&signers, original).expect("signers");
        let fingerprint = format!("SHA256:{}", "A".repeat(43));
        let metadata = AuthenticatorEnrollment {
            protocol: AUTHENTICATOR_ENROLLMENT_PROTOCOL.into(),
            allowed_signers_sha256: format!(
                "sha256:{}",
                sigstore_verify::crypto::sha256(original).to_hex()
            ),
            entries: vec![AuthenticatorEnrollmentEntry {
                principal: "signer@example.invalid".into(),
                role: KeyRole::Primary,
                key_type: KeyType::Ed25519,
                key_fingerprint: fingerprint.clone(),
                authenticator_class: AuthenticatorClass::Software,
            }],
        };
        let metadata = serde_json::to_vec(&metadata).expect("metadata");
        std::fs::write(sibling_path(&signers, ENROLLMENT_SUFFIX), &metadata).expect("metadata");
        let snapshot = capture_allowed_signers(
            directory.path(),
            &AllowedSignersSource::File(signers.clone()),
        )
        .expect("snapshot");
        std::fs::write(&signers, "replacement").expect("replace signers");
        std::fs::write(
            sibling_path(&signers, ENROLLMENT_SUFFIX),
            "invalid replacement",
        )
        .expect("replace metadata");
        assert_eq!(std::fs::read(&snapshot.path).expect("captured"), original);
        assert_eq!(
            snapshot.enrollment_sha256(),
            Some(
                format!(
                    "sha256:{}",
                    sigstore_verify::crypto::sha256(&metadata).to_hex()
                )
                .as_str()
            )
        );
        let mut verdict = Verdict::unverifiable(TargetKind::Tag, Reason::UnrecognizedOutput);
        verdict.status = Status::SignedValid;
        verdict.signature_kind = Some(SignatureKind::Ssh);
        let declaration = snapshot
            .authenticator(&verdict, Some(&fingerprint))
            .expect("declaration");
        assert_eq!(declaration.declared, AuthenticatorClass::Software);
        assert_eq!(declaration.enrollment_commit, None);
        verdict.signature_kind = Some(SignatureKind::Gitsign);
        assert_eq!(snapshot.authenticator(&verdict, Some(&fingerprint)), None);
    }

    #[cfg(unix)]
    #[test]
    #[trace("FR-095-AC-3", "FR-095-AC-2")]
    fn enrollment_absence_is_distinct_from_unreadable_and_dangling_sources() {
        let directory = tempfile::tempdir().expect("directory");
        let path = directory.path().join("metadata");
        assert_eq!(read_optional_sibling(&path).expect("absent"), None);
        std::fs::write(&path, "{}").expect("present");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).expect("mode");
        assert!(matches!(
            read_optional_sibling(&path),
            Err(CaptureFailure::Invalid)
        ));
        std::fs::remove_file(&path).expect("remove");
        std::os::unix::fs::symlink("absent", &path).expect("dangling link");
        assert!(matches!(
            read_optional_sibling(&path),
            Err(CaptureFailure::Invalid)
        ));
    }

    /// A `signed_valid` gitsign tag verdict mapped to a person.
    pub(crate) fn mapped_gitsign_tag() -> Verdict {
        let mut verdict = Verdict::unverifiable(TargetKind::Tag, Reason::UnrecognizedOutput)
            .with_signature_kind(Some(SignatureKind::Gitsign));
        verdict.status = Status::SignedValid;
        verdict.reason = None;
        verdict.signer = Some(Signer {
            source: SignerSource::GitsignRegistry,
            mapping: Mapping::Mapped,
            principal: Some("signer@example.invalid".to_owned()),
        });
        verdict
    }

    #[test]
    #[trace("FR-097-AC-13", "FR-097-AC-12")]
    fn a_gitsign_tag_is_graded_at_its_verified_log_time() {
        use crate::approval_rekor::tests::{
            VERIFIED_TAG, fixture_trusted_root, verify_without_sct,
        };
        use crate::approval_verify_host::LogLookup;

        // A host clock later than every cut-over used here.
        const LATE_CLOCK: u64 = 40_000_000_000;
        let root = fixture_trusted_root();
        let logged = LogLookup::new(&root, verify_without_sct)
            .integrated_seconds(VERIFIED_TAG)
            .expect("the fixture entry verifies");
        let directory = tempfile::tempdir().expect("tempdir");
        let allowed = directory.path().join("allowed_signers");
        std::fs::write(&allowed, "").expect("allowed signers");
        let graded = |cut_over: &str, trusted_root: &str| {
            let policy = serde_json::json!({
                "protocol": "engineering-assurance.verifier-policy/v1",
                "default_rule": {
                    "accepted_key_types": ["ed25519", "mldsa44_ed25519"],
                    "minimum_tier": "classical_256",
                    "require_post_quantum": true,
                },
                "cut_over": cut_over,
            });
            std::fs::write(
                directory
                    .path()
                    .join("allowed_signers.verifier-policy.json"),
                policy.to_string(),
            )
            .expect("policy");
            let Ok(snapshot) = capture_allowed_signers(
                directory.path(),
                &AllowedSignersSource::File(allowed.clone()),
            ) else {
                panic!("snapshot");
            };
            let log = LogLookup::new(trusted_root, verify_without_sct);
            let log_time = |object: &[u8]| log.integrated_seconds(object);
            let verdict = snapshot.graded(
                Grading {
                    kind: Some(ApprovalKind::ChangeApproval),
                    host_seconds: LATE_CLOCK,
                    log_time: Some(&log_time),
                },
                mapped_gitsign_tag(),
                None,
                Some(TagParts {
                    object: VERIFIED_TAG,
                    payload: b"tag approval\n\napprove\n",
                }),
                |_, _, _| panic!("the fixture tag has no second signature"),
            );
            serde_json::to_value(verdict).expect("verdict")
        };

        let before = graded("2999-01-01T00:00:00Z", &root);
        assert_eq!(before["status"], "signed_valid", "{before}");
        assert_eq!(before["grading"]["evaluated_at_source"], "transparency_log");
        assert_eq!(before["grading"]["post_quantum_deferred"], true);
        let evaluated = before["grading"]["evaluated_at"].as_str().expect("instant");
        assert_eq!(
            time::OffsetDateTime::parse(evaluated, &time::format_description::well_known::Rfc3339)
                .expect("UTC")
                .unix_timestamp(),
            i64::try_from(logged).expect("seconds")
        );

        let after = graded("2001-01-01T00:00:00Z", &root);
        assert_eq!(after["status"], "post_quantum_missing", "{after}");
        assert_eq!(after["grading"]["evaluated_at_source"], "transparency_log");

        // An entry that does not verify leaves the host clock.
        let unverified = graded(
            "2999-01-01T00:00:00Z",
            sigstore_verify::trust_root::SIGSTORE_PRODUCTION_TRUSTED_ROOT,
        );
        assert_eq!(unverified["status"], "post_quantum_missing", "{unverified}");
        assert_eq!(unverified["grading"]["evaluated_at_source"], "host_clock");
    }

    #[test]
    #[trace("FR-041-AC-11", "FR-041-AC-21", "FR-047-AC-10")]
    fn log_time_and_release_kind_change_only_what_the_equalities_name() {
        use crate::approval_rekor::tests::{
            VERIFIED_TAG, fixture_trusted_root, verify_without_sct,
        };
        use crate::approval_verify_host::LogLookup;

        const LATE_CLOCK: u64 = 40_000_000_000;
        let root = fixture_trusted_root();
        let directory = tempfile::tempdir().expect("tempdir");
        let allowed = directory.path().join("allowed_signers");
        std::fs::write(&allowed, "").expect("allowed signers");
        let graded = |cut_over: &str, kind: ApprovalKind, at_log_time: bool| {
            let rule = serde_json::json!({
                "accepted_key_types": ["ed25519", "mldsa44_ed25519"],
                "minimum_tier": "classical_256",
                "require_post_quantum": true,
            });
            let policy = serde_json::json!({
                "protocol": "engineering-assurance.verifier-policy/v1",
                "default_rule": rule,
                "kind_rules": [
                    {"kind": "change_approval", "rule": rule},
                    {"kind": "release", "rule": rule},
                ],
                "cut_over": cut_over,
            });
            std::fs::write(
                directory
                    .path()
                    .join("allowed_signers.verifier-policy.json"),
                policy.to_string(),
            )
            .expect("policy");
            let Ok(snapshot) = capture_allowed_signers(
                directory.path(),
                &AllowedSignersSource::File(allowed.clone()),
            ) else {
                panic!("snapshot");
            };
            let log = LogLookup::new(&root, verify_without_sct);
            let log_time = |object: &[u8]| log.integrated_seconds(object);
            let verdict = snapshot.graded(
                Grading {
                    kind: Some(kind),
                    host_seconds: LATE_CLOCK,
                    log_time: if at_log_time { Some(&log_time) } else { None },
                },
                mapped_gitsign_tag(),
                None,
                Some(TagParts {
                    object: VERIFIED_TAG,
                    payload: b"tag approval\n\napprove\n",
                }),
                |_, _, _| panic!("the fixture tag has no second signature"),
            );
            serde_json::to_value(verdict).expect("verdict")
        };
        let without = |mut verdict: serde_json::Value, members: &[&str]| {
            let grading = verdict["grading"].as_object_mut().expect("grading");
            for member in members {
                grading.remove(*member);
            }
            verdict
        };
        let instant = ["evaluated_at", "evaluated_at_source"];

        // A cut-over before both instants: only the instant itself differs.
        let approval = graded("2001-01-01T00:00:00Z", ApprovalKind::ChangeApproval, true);
        let plain = graded("2001-01-01T00:00:00Z", ApprovalKind::ChangeApproval, false);
        assert_eq!(
            approval["grading"]["evaluated_at_source"],
            "transparency_log"
        );
        assert_eq!(plain["grading"]["evaluated_at_source"], "host_clock");
        assert_eq!(without(approval, &instant), without(plain, &instant));

        // A cut-over between them: the status and the deferral differ too.
        let approval = graded("2999-01-01T00:00:00Z", ApprovalKind::ChangeApproval, true);
        let plain = graded("2999-01-01T00:00:00Z", ApprovalKind::ChangeApproval, false);
        assert_eq!(approval["status"], "signed_valid", "{approval}");
        assert_eq!(plain["status"], "post_quantum_missing", "{plain}");
        let decided = [
            "evaluated_at",
            "evaluated_at_source",
            "post_quantum_deferred",
            "status_after_cut_over",
        ];
        let mut approval = without(approval, &decided);
        let mut plain = without(plain, &decided);
        for side in [&mut approval, &mut plain] {
            side.as_object_mut().expect("verdict").remove("status");
        }
        assert_eq!(approval, plain);

        // The release kind at log time, with the same rule.
        let approval = graded("2999-01-01T00:00:00Z", ApprovalKind::ChangeApproval, true);
        let release = graded("2999-01-01T00:00:00Z", ApprovalKind::Release, true);
        assert_eq!(release["grading"]["kind"], "release");
        assert_eq!(release["grading"]["rule"], "release");
        assert_eq!(
            without(release, &["kind", "rule"]),
            without(approval, &["kind", "rule"])
        );
    }
}

#[cfg(all(test, unix))]
mod gitsign_config_reason_tests {
    use ix_trace_rs::trace;

    use super::*;
    use crate::process_host::{broken_repository, take_reports};

    #[trace("FR-120-AC-3")]
    #[test]
    fn a_failed_git_config_run_of_the_gitsign_path_shows_gits_reason() {
        let directory = tempfile::tempdir().expect("directory");
        broken_repository(directory.path());
        take_reports();
        let git = Git {
            repository: directory.path(),
            allowed_signers: PathBuf::from(NULL_DEVICE),
            keygen: None,
        };
        assert!(git.repository_sets_gitsign_key().is_err());
        let reports = take_reports();
        assert!(reports.contains("stand-in-git-dir"), "{reports}");
    }
}
