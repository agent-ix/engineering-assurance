// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Adapter for the `approval-verify` command (FR-041).
//!
//! The request is checked, then the tag is verified by the `signature-verify`
//! adapter, which runs git, `ssh-keygen` and `gitsign` and reads the tag
//! message's trailer block. This adapter reads the two record trailers from
//! that block with the `signature-verify` trailer reader and hands the verdict
//! and the bindings to the pure decision. It starts no process of its own.

use std::{
    cell::OnceCell,
    path::{Path, PathBuf},
};

use engineering_assurance::approval_verify::{
    Approval, ApprovalStatus, Bindings, GESTURE_TRAILER, GestureDeclaration, RECORD_DIGEST_TRAILER,
    RECORD_ID_TRAILER, SigningTime, TrustedAtMissing, TrustedAtSource, TrustedTime,
    UnverifiableReason, bind, decide, is_record_value,
};
use engineering_assurance::signature_grade::ApprovalKind;
use engineering_assurance::signature_verify::{
    Reason, SignatureKind, SignedAt, Verdict, is_plain_revision, trailer_values,
};
use ix_signet::timestamp::{
    EvidenceMissing, InvalidTimestampTrust, TimestampEvidence, TimestampTrust,
};
use ix_trace_rs::implements;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::producer_identity::ProducerIdentity;
use crate::signature_verify_host::{
    AllowedSignersSnapshot, AllowedSignersSource, CaptureFailure, CheckedTag, GitsignInput,
    GitsignRequest, Grading, LoadedGitsign, RegistryFailure, capture_allowed_signers, check_tag,
    git_version, load_gitsign, validate_gitsign,
};

const REQUEST_PROTOCOL: &str = "engineering-assurance.approval-verify-request/v1";
const RESULT_PROTOCOL: &str = "engineering-assurance.approval-verify-result/v1";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    protocol: String,
    repository: PathBuf,
    tag: String,
    record_id: String,
    record_digest: String,
    allowed_signers: String,
    gitsign: Option<GitsignRequest>,
    identity_registry: Option<String>,
    timestamp_evidence: Option<TimestampRequest>,
}

/// Receiver-owned RFC 3161 evidence and trust-file locations shared by verify and trail.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TimestampRequest {
    directory: PathBuf,
    trusted_root: PathBuf,
}

impl TimestampRequest {
    #[implements("FR-041-AC-41")]
    pub(crate) fn is_absolute(&self) -> bool {
        self.directory.is_absolute() && self.trusted_root.is_absolute()
    }

    #[implements("FR-041-AC-41", "FR-043-AC-35")]
    pub(crate) fn capture(&self) -> Result<Timestamps, InvalidTimestampTrust> {
        TimestampTrust::read(&self.trusted_root).map(|trust| Timestamps {
            directory: self.directory.clone(),
            trust,
        })
    }
}

/// The detached proof location and the TSA authorities captured for one request.
pub(crate) struct Timestamps {
    directory: PathBuf,
    trust: TimestampTrust,
}

/// The trust input a verdict was made against: the request's members, the
/// identity of the bytes and the programs the run used, and the commit the
/// identity registry revision resolved to (FR-041).
#[derive(Clone, Copy, Serialize)]
pub(crate) struct Trust<'a> {
    pub(crate) allowed_signers: &'a str,
    pub(crate) allowed_signers_sha256: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) enrollment_sha256: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) allowed_signers_commit: Option<&'a str>,
    pub(crate) ea_version: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) git_version: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) gitsign: Option<&'a GitsignRequest>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) identity_registry: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) identity_registry_commit: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    timestamp_trusted_root_sha256: Option<&'a str>,
}

/// The `gitsign` trust of a request as the `trust` member echoes it.
#[derive(Clone, Copy)]
pub(crate) struct GitsignEcho<'a> {
    pub(crate) gitsign: Option<&'a GitsignRequest>,
    pub(crate) identity_registry: Option<&'a str>,
}

impl<'a> GitsignEcho<'a> {
    /// The `gitsign` and `identity_registry` members of a request.
    pub(crate) const fn new(
        gitsign: Option<&'a GitsignRequest>,
        identity_registry: Option<&'a str>,
    ) -> Self {
        Self {
            gitsign,
            identity_registry,
        }
    }
}

/// What a run read of the allowed-signers source, and the git it ran.
#[derive(Clone, Copy)]
pub(crate) struct TrustReading<'a> {
    /// The request's `allowed_signers` value, as requested.
    pub(crate) requested: &'a str,
    /// The bytes the run used.
    pub(crate) snapshot: &'a AllowedSignersSnapshot,
    /// What `git --version` printed.
    pub(crate) git_version: Option<&'a str>,
}

impl<'a> Trust<'a> {
    /// The trust of a run that read `reading` and `loaded`, or no registry
    /// commit when the revision did not resolve or no registry was named.
    #[implements("FR-095-AC-6")]
    pub(crate) fn new(
        reading: TrustReading<'a>,
        echo: GitsignEcho<'a>,
        loaded: Option<&'a LoadedGitsign>,
    ) -> Self {
        Self {
            allowed_signers: reading.requested,
            allowed_signers_sha256: reading.snapshot.sha256(),
            enrollment_sha256: reading.snapshot.enrollment_sha256(),
            allowed_signers_commit: reading.snapshot.commit(),
            ea_version: env!("CARGO_PKG_VERSION"),
            git_version: reading.git_version,
            gitsign: echo.gitsign,
            identity_registry: echo.identity_registry,
            identity_registry_commit: loaded.map(LoadedGitsign::commit),
            timestamp_trusted_root_sha256: None,
        }
    }

    #[implements("FR-041-AC-40", "FR-043-AC-35")]
    pub(crate) fn with_timestamps(mut self, timestamps: Option<&'a Timestamps>) -> Self {
        self.timestamp_trusted_root_sha256 = timestamps.map(|snapshot| snapshot.trust.sha256());
        self
    }
}

/// The FR-041 result for one tag, less the members that echo the request.
#[derive(Serialize)]
pub(crate) struct Assessment {
    status: ApprovalStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<UnverifiableReason>,
    signature: Verdict,
    #[serde(flatten)]
    approval: Option<Approval>,
    #[serde(skip_serializing_if = "Option::is_none")]
    binding: Option<Bindings>,
    /// The declared gesture of an `approved` result (FR-086).
    #[serde(skip_serializing_if = "Option::is_none")]
    gesture: Option<GestureDeclaration>,
}

impl Assessment {
    pub(crate) const fn status(&self) -> ApprovalStatus {
        self.status
    }

    pub(crate) const fn reason(&self) -> Option<UnverifiableReason> {
        self.reason
    }

    pub(crate) const fn approval(&self) -> Option<&Approval> {
        self.approval.as_ref()
    }

    #[implements("FR-041-AC-40", "FR-043-AC-35")]
    pub(crate) fn attach_timestamp(
        &mut self,
        checked: &CheckedTag,
        timestamps: Option<&Timestamps>,
    ) {
        let Some((approval, timestamps)) = self
            .approval
            .as_mut()
            .filter(|approval| approval.signature_kind == SignatureKind::Ssh)
            .zip(timestamps)
        else {
            return;
        };
        let Some((object, bytes)) = checked
            .tag_object_id
            .as_deref()
            .zip(checked.tag_object.as_deref())
        else {
            approval.trusted_time = timestamp_missing(TrustedAtMissing::Rfc3161Unverified);
            return;
        };
        let path = timestamps.directory.join(format!("{object}.tsr"));
        let evidence = timestamps.trust.verify(&path, bytes);
        approval.trusted_time = match evidence {
            TimestampEvidence::Verified(verified) => {
                let trusted_seconds = time::OffsetDateTime::parse(
                    &verified.trusted_at,
                    &time::format_description::well_known::Rfc3339,
                )
                .ok()
                .map(time::OffsetDateTime::unix_timestamp);
                let time_skew = trusted_seconds.and_then(|seconds| match &approval.signing_time {
                    SigningTime::Known { signed_at, .. } => skew(seconds, signed_at),
                    SigningTime::Missing { .. } => None,
                });
                TrustedTime::Known {
                    trusted_at: verified.trusted_at,
                    trusted_at_source: TrustedAtSource::Rfc3161,
                    timestamp_response_sha256: Some(verified.timestamp_response_sha256),
                    time_skew,
                }
            }
            TimestampEvidence::Missing { trusted_at_missing } => {
                timestamp_missing(match trusted_at_missing {
                    EvidenceMissing::Missing => TrustedAtMissing::Rfc3161Missing,
                    EvidenceMissing::Unverified => TrustedAtMissing::Rfc3161Unverified,
                })
            }
        };
    }
}

const fn timestamp_missing(trusted_at_missing: TrustedAtMissing) -> TrustedTime {
    TrustedTime::Missing { trusted_at_missing }
}

/// The verification of one extracted log entry against a trust root.
pub(crate) type EntryCheck = fn(&sigstore_types::Bundle, &[u8], &str) -> Option<i64>;

/// The one transparency-log lookup of a tag (FR-041). Its first result is kept
/// with the tag object it was read from, so the instant a gitsign tag is graded
/// at and its trusted-time members agree, and no other object is given it.
pub(crate) struct LogLookup<'r> {
    trusted_root_json: &'r str,
    verify: EntryCheck,
    found: OnceCell<(Vec<u8>, Result<i64, TrustedAtMissing>)>,
}

impl<'r> LogLookup<'r> {
    /// A lookup that verifies entries with `verify` against `trusted_root_json`.
    pub(crate) const fn new(trusted_root_json: &'r str, verify: EntryCheck) -> Self {
        Self {
            trusted_root_json,
            verify,
            found: OnceCell::new(),
        }
    }

    /// The lookup every command uses.
    pub(crate) const fn production() -> LogLookup<'static> {
        LogLookup::new(
            sigstore_verify::trust_root::SIGSTORE_PRODUCTION_TRUSTED_ROOT,
            crate::approval_rekor::verify,
        )
    }

    /// The verified integrated time of the entry `tag_object` embeds, or why
    /// there is none.
    fn read(&self, tag_object: &[u8]) -> Result<i64, TrustedAtMissing> {
        let (object, found) = self
            .found
            .get_or_init(|| (tag_object.to_vec(), self.look_up(tag_object)));
        if object.as_slice() == tag_object {
            *found
        } else {
            self.look_up(tag_object)
        }
    }

    fn look_up(&self, tag_object: &[u8]) -> Result<i64, TrustedAtMissing> {
        match crate::approval_rekor::extract(tag_object) {
            crate::approval_rekor::EmbeddedEntry::Missing => Err(TrustedAtMissing::NoLogEntry),
            crate::approval_rekor::EmbeddedEntry::Invalid => {
                Err(TrustedAtMissing::LogEntryUnverified)
            }
            crate::approval_rekor::EmbeddedEntry::Bundle { artifact, bundle } => {
                (self.verify)(&bundle, &artifact, self.trusted_root_json)
                    .ok_or(TrustedAtMissing::LogEntryUnverified)
            }
        }
    }

    /// The verified log time in Unix seconds, the instant FR-097 grades a
    /// gitsign tag at; `None` when no entry verifies.
    #[implements("FR-097-AC-13")]
    pub(crate) fn integrated_seconds(&self, tag_object: &[u8]) -> Option<u64> {
        self.read(tag_object)
            .ok()
            .and_then(|seconds| u64::try_from(seconds).ok())
    }
}

/// Decides the FR-041 result for a tag already verified by `check_tag`, with
/// the trusted time of an `approved` gitsign tag.
#[implements("FR-043-AC-27", "FR-041-AC-28")]
pub(crate) fn assess(
    checked: &CheckedTag,
    record_id: &str,
    record_digest: &str,
    log: &LogLookup<'_>,
) -> Assessment {
    let bindings = checked.trailers.as_deref().map(|trailers| Bindings {
        record_id: bind(&trailer_values(trailers, RECORD_ID_TRAILER), record_id),
        record_digest: bind(
            &trailer_values(trailers, RECORD_DIGEST_TRAILER),
            record_digest,
        ),
    });
    let mut decision = decide(&checked.verdict, bindings, checked.tagger_signed_at.clone());
    if let Some(approval) = decision
        .approval
        .as_mut()
        .filter(|approval| approval.signature_kind == SignatureKind::Gitsign)
    {
        let found = checked
            .tag_object
            .as_deref()
            .map_or(Err(TrustedAtMissing::LogEntryUnverified), |object| {
                log.read(object)
            });
        approval.trusted_time = match found {
            Ok(seconds) => trusted_time(
                seconds,
                match &approval.signing_time {
                    SigningTime::Known { signed_at, .. } => Some(signed_at),
                    SigningTime::Missing { .. } => None,
                },
            ),
            Err(trusted_at_missing) => TrustedTime::Missing { trusted_at_missing },
        };
    }
    let gesture = (decision.status == ApprovalStatus::Approved)
        .then(|| {
            checked.trailers.as_deref().map(|trailers| {
                GestureDeclaration::from_trailer_values(&trailer_values(trailers, GESTURE_TRAILER))
            })
        })
        .flatten();
    Assessment {
        status: decision.status,
        reason: decision.reason,
        signature: checked.verdict.clone(),
        approval: decision.approval,
        binding: bindings,
        gesture,
    }
}

/// The FR-041 result for one tag.
#[derive(Serialize)]
pub(crate) struct ResultLine<'a> {
    protocol: &'static str,
    tag: &'a str,
    record_id: &'a str,
    record_digest: &'a str,
    #[serde(flatten)]
    producer: ProducerIdentity,
    /// Absent only when git failed while the allowed-signers `<rev>:<path>`
    /// source was read, so no digest, commit or versions were established.
    #[serde(skip_serializing_if = "Option::is_none")]
    trust: Option<Trust<'a>>,
    tag_object_id: Option<String>,
    #[serde(flatten)]
    assessment: Assessment,
}

impl<'a> ResultLine<'a> {
    /// Whether this approval was evaluated against the captured tag object.
    pub(crate) fn refers_to_object(&self, object_id: &str) -> bool {
        self.tag_object_id.as_deref() == Some(object_id)
    }

    #[cfg(feature = "guided-approval")]
    pub(crate) fn confirms_device_touch(&self, object_id: &str, principal: &str) -> bool {
        use engineering_assurance::approval_verify::DeclaredGesture;
        use engineering_assurance::signature_verify::EvidencedGesture;

        self.refers_to_object(object_id)
            && self.assessment.status() == ApprovalStatus::Approved
            && self
                .assessment
                .approval()
                .is_some_and(|approval| approval.approver == principal)
            && self
                .assessment
                .gesture
                .is_some_and(|gesture| gesture.declared == DeclaredGesture::DeviceTouch)
            && self
                .assessment
                .signature
                .gesture
                .is_some_and(|gesture| gesture.evidenced == EvidencedGesture::DeviceTouch)
    }

    /// Verifies `tag` of `repository` against the record and the trust input.
    #[implements("FR-041-AC-28", "FR-041-AC-40", "FR-097-AC-4")]
    #[allow(
        clippy::too_many_arguments,
        reason = "each argument is one input a command fixes before verifying"
    )]
    pub(crate) fn verify(
        repository: &Path,
        tag: &'a str,
        record: (&'a str, &'a str),
        reading: TrustReading<'a>,
        echo: GitsignEcho<'a>,
        loaded: Option<&'a LoadedGitsign>,
        producer: ProducerIdentity,
        kind: ApprovalKind,
        timestamps: Option<&'a Timestamps>,
    ) -> Self {
        let log = LogLookup::production();
        let log_time = |object: &[u8]| log.integrated_seconds(object);
        let grading = Grading {
            kind: Some(kind),
            host_seconds: producer.generated_seconds(),
            log_time: Some(&log_time),
        };
        let checked = check_tag(repository, tag, reading.snapshot, loaded, grading);
        Self::from_checked(
            &checked,
            tag,
            record,
            Some(Trust::new(reading, echo, loaded).with_timestamps(timestamps)),
            producer,
            &log,
            timestamps,
        )
    }

    /// The result for a tag that was checked, or never read.
    pub(crate) fn from_checked(
        checked: &CheckedTag,
        tag: &'a str,
        record: (&'a str, &'a str),
        trust: Option<Trust<'a>>,
        producer: ProducerIdentity,
        log: &LogLookup<'_>,
        timestamps: Option<&Timestamps>,
    ) -> Self {
        let (record_id, record_digest) = record;
        let mut assessment = assess(checked, record_id, record_digest, log);
        assessment.attach_timestamp(checked, timestamps);
        Self {
            protocol: RESULT_PROTOCOL,
            tag: tag.strip_prefix("refs/tags/").unwrap_or(tag),
            record_id,
            record_digest,
            producer,
            trust,
            tag_object_id: checked.tag_object_id.clone(),
            assessment,
        }
    }

    /// The decision part of the result.
    pub(crate) const fn assessment(&self) -> &Assessment {
        &self.assessment
    }
}

fn trusted_time(trusted_seconds: i64, signed_at: Option<&SignedAt>) -> TrustedTime {
    let Ok(format) = time::format_description::parse_borrowed::<2>(
        "[year]-[month]-[day]T[hour]:[minute]:[second]Z",
    ) else {
        return TrustedTime::Missing {
            trusted_at_missing: TrustedAtMissing::LogEntryUnverified,
        };
    };
    let Ok(utc) = time::OffsetDateTime::from_unix_timestamp(trusted_seconds) else {
        return TrustedTime::Missing {
            trusted_at_missing: TrustedAtMissing::LogEntryUnverified,
        };
    };
    let Ok(formatted) = utc.format(&format) else {
        return TrustedTime::Missing {
            trusted_at_missing: TrustedAtMissing::LogEntryUnverified,
        };
    };
    TrustedTime::Known {
        trusted_at: formatted,
        trusted_at_source: TrustedAtSource::TransparencyLog,
        timestamp_response_sha256: None,
        time_skew: signed_at.and_then(|signed| skew(trusted_seconds, signed)),
    }
}

fn skew(trusted_seconds: i64, signed_at: &SignedAt) -> Option<i64> {
    let parsed = time::OffsetDateTime::parse(
        signed_at.as_str(),
        &time::format_description::well_known::Rfc3339,
    )
    .ok()?;
    let difference = parsed.unix_timestamp().checked_sub(trusted_seconds)?;
    (difference != 0).then_some(difference)
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    reason = "in a test, a panic IS the failure report; the production lints stand"
)]
mod tests {
    use super::{LogLookup, assess, trusted_time};
    use crate::approval_rekor::tests::{VERIFIED_TAG, fixture_trusted_root, verify_without_sct};
    use crate::signature_verify_host::CheckedTag;
    use engineering_assurance::signature_verify::{SignedAt, tagger_signed_at};
    use ix_trace_rs::trace;

    fn signed_at(epoch: &str) -> SignedAt {
        let object = format!(
            "object 0000000000000000000000000000000000000000\ntype commit\ntag verified\ntagger Alice <alice@example.test> {epoch} +0000\n\nmessage\n"
        );
        tagger_signed_at(object.as_bytes()).expect("fixture tagger date is valid")
    }

    #[test]
    #[trace("FR-097-AC-13", "FR-041-AC-28")]
    fn a_log_lookup_never_gives_one_object_the_time_of_another() {
        let root = fixture_trusted_root();
        let other: &[u8] = b"object 0\n\nunsigned\n";
        let without_entry = LogLookup::new(&root, verify_without_sct).integrated_seconds(other);
        assert_eq!(without_entry, None);

        let log = LogLookup::new(&root, verify_without_sct);
        let logged = log.integrated_seconds(VERIFIED_TAG);
        assert!(logged.is_some());
        assert_eq!(log.integrated_seconds(other), None);
        assert_eq!(log.integrated_seconds(VERIFIED_TAG), logged);

        let log = LogLookup::new(&root, verify_without_sct);
        assert_eq!(log.integrated_seconds(other), None);
        assert_eq!(log.integrated_seconds(VERIFIED_TAG), logged);
    }

    #[test]
    #[trace("FR-043-AC-27", "FR-041-AC-28")]
    fn an_approved_gitsign_assessment_carries_the_verified_log_time() {
        let mut verdict = crate::signature_verify_host::enrollment_tests::mapped_gitsign_tag();
        verdict.signed_off_meaning =
            Some(engineering_assurance::signature_verify::signed_off_meaning(
                "Signed-off-meaning: reviewed\n",
            ));
        let mut checked =
            CheckedTag::unread(engineering_assurance::signature_verify::Reason::UnrecognizedOutput);
        checked.verdict = verdict;
        checked.trailers =
            Some("Approved-Record-Id: record\nApproved-Record-Digest: digest\n".to_owned());
        checked.tag_object = Some(VERIFIED_TAG.to_vec());
        let root = fixture_trusted_root();
        let assessment = assess(
            &checked,
            "record",
            "digest",
            &LogLookup::new(&root, verify_without_sct),
        );
        let value = serde_json::to_value(&assessment).expect("assessment");
        assert_eq!(value["status"], "approved", "{value}");
        assert_eq!(value["trusted_at_source"], "transparency_log", "{value}");
        assert!(value["trusted_at"].is_string(), "{value}");
    }

    #[trace("FR-041-AC-28")]
    #[test]
    fn trusted_time_is_utc_and_time_skew_is_signed_minus_integrated_time() {
        let later = trusted_time(1_700_000_000, Some(&signed_at("1700000010")));
        let later = serde_json::to_value(later).expect("trusted time serializes");
        assert_eq!(later["trusted_at"], "2023-11-14T22:13:20Z");
        assert_eq!(later["trusted_at_source"], "transparency_log");
        assert_eq!(later["time_skew"], 10);

        let equal = trusted_time(1_700_000_000, Some(&signed_at("1700000000")));
        let equal = serde_json::to_value(equal).expect("trusted time serializes");
        assert_eq!(equal["trusted_at"], "2023-11-14T22:13:20Z");
        assert!(equal.get("time_skew").is_none());

        let earlier = trusted_time(1_700_000_000, Some(&signed_at("1699999990")));
        let earlier = serde_json::to_value(earlier).expect("trusted time serializes");
        assert_eq!(earlier["time_skew"], -10);
    }
}

/// Typed refusal that produces no verdict.
#[derive(Debug, Error)]
pub(crate) enum ApprovalVerifyError {
    /// The request is not readable JSON.
    #[error("approval-verify request is not readable JSON")]
    Unreadable,
    /// The request is JSON that is not an exact approval-verify request.
    #[error("approval-verify request is not an exact approval-verify request")]
    Invalid,
    /// The allowed-signers file is not a readable regular UTF-8 file of at most 1 MiB.
    #[error(
        "approval-verify allowed-signers file is not a readable UTF-8 regular file of at most 1 MiB"
    )]
    AllowedSigners,
    /// The temporary folder cannot hold the private copy of the signer list.
    #[error("approval-verify cannot write its temporary folder")]
    TemporaryFolder,
    /// The `gitsign` member names a person, which only the identity registry may do.
    #[error("approval-verify gitsign member must not carry a principal")]
    GitsignPrincipal,
    /// The identity registry source is invalid or its content is unusable.
    #[error("approval-verify identity registry is not a usable committed registry")]
    IdentityRegistry,
    /// The supplied TSA trust root is unavailable or invalid.
    #[error(transparent)]
    TimestampTrust(InvalidTimestampTrust),
    /// The result cannot be encoded.
    #[error("approval-verify result cannot be encoded")]
    ResultEncoding,
}

impl ApprovalVerifyError {
    /// Stable machine error code.
    pub(crate) const fn code(&self) -> &'static str {
        match self {
            Self::Unreadable => "approval_verify_request_unreadable",
            Self::Invalid => "approval_verify_request_invalid",
            Self::AllowedSigners => "approval_verify_allowed_signers_invalid",
            Self::TemporaryFolder => "approval_verify_temporary_folder_unwritable",
            Self::GitsignPrincipal => "approval_verify_gitsign_principal_refused",
            Self::IdentityRegistry => "approval_verify_identity_registry_invalid",
            Self::TimestampTrust(_) => "approval_verify_timestamp_trust_invalid",
            Self::ResultEncoding => "approval_verify_result_encoding_failed",
        }
    }
}

/// What reading the identity registry of a request yielded.
enum Registry {
    /// The registry was read, or the request names none.
    Loaded(Option<LoadedGitsign>),
    /// Git could not answer while the registry was read.
    GitFailed(Reason),
}

fn load_registry(
    repository: &Path,
    input: Option<GitsignInput>,
) -> Result<Registry, ApprovalVerifyError> {
    match input
        .map(|input| load_gitsign(repository, input))
        .transpose()
    {
        Ok(loaded) => Ok(Registry::Loaded(loaded)),
        Err(RegistryFailure::Invalid) => Err(ApprovalVerifyError::IdentityRegistry),
        Err(RegistryFailure::Git(reason)) => Ok(Registry::GitFailed(reason)),
    }
}

/// Runs one request document and returns the result line.
#[implements("FR-041-AC-41")]
pub(crate) fn execute(bytes: &[u8]) -> Result<Vec<u8>, ApprovalVerifyError> {
    let producer = ProducerIdentity::sample().ok_or(ApprovalVerifyError::ResultEncoding)?;
    let value: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|_| ApprovalVerifyError::Unreadable)?;
    let request: Request =
        serde_json::from_value(value).map_err(|_| ApprovalVerifyError::Invalid)?;
    if request.protocol != REQUEST_PROTOCOL
        || !request.repository.is_absolute()
        || !is_plain_revision(&request.tag)
        || !is_record_value(&request.record_id)
        || !is_record_value(&request.record_digest)
        || request
            .timestamp_evidence
            .as_ref()
            .is_some_and(|timestamp| !timestamp.is_absolute())
    {
        return Err(ApprovalVerifyError::Invalid);
    }
    let source = AllowedSignersSource::parse(&request.allowed_signers)
        .ok_or(ApprovalVerifyError::Invalid)?;
    let timestamps = request
        .timestamp_evidence
        .as_ref()
        .map(TimestampRequest::capture)
        .transpose()
        .map_err(ApprovalVerifyError::TimestampTrust)?;
    let input = validate_gitsign(
        request.gitsign.as_ref(),
        request.identity_registry.as_deref(),
    )
    .map_err(|error| {
        error.refusal(
            ApprovalVerifyError::Invalid,
            ApprovalVerifyError::GitsignPrincipal,
        )
    })?;
    let record = (request.record_id.as_str(), request.record_digest.as_str());
    let allowed_signers = match capture_allowed_signers(&request.repository, &source) {
        Ok(snapshot) => snapshot,
        Err(CaptureFailure::Invalid) => return Err(ApprovalVerifyError::AllowedSigners),
        Err(CaptureFailure::TemporaryFolder) => return Err(ApprovalVerifyError::TemporaryFolder),
        // Git could not answer while the source was read: no verifier starts,
        // and no trust identity was established.
        Err(CaptureFailure::Git(reason)) => {
            let result = ResultLine::from_checked(
                &CheckedTag::unread(reason),
                &request.tag,
                record,
                None,
                producer,
                &LogLookup::production(),
                None,
            );
            return encode(&result);
        }
    };
    let registry = load_registry(&request.repository, input)?;
    let git_version = git_version(&request.repository);
    let reading = TrustReading {
        requested: &request.allowed_signers,
        snapshot: &allowed_signers,
        git_version: git_version.as_deref(),
    };
    let echo = GitsignEcho::new(
        request.gitsign.as_ref(),
        request.identity_registry.as_deref(),
    );
    let result = match &registry {
        Registry::Loaded(loaded) => ResultLine::verify(
            &request.repository,
            &request.tag,
            record,
            reading,
            echo,
            loaded.as_ref(),
            producer.clone(),
            ApprovalKind::ChangeApproval,
            timestamps.as_ref(),
        ),
        // Git could not answer while the registry was read: no verifier starts.
        Registry::GitFailed(reason) => ResultLine::from_checked(
            &CheckedTag::unread(*reason),
            &request.tag,
            record,
            Some(Trust::new(reading, echo, None).with_timestamps(timestamps.as_ref())),
            producer,
            &LogLookup::production(),
            None,
        ),
    };
    encode(&result)
}

pub(crate) fn encode(result: &ResultLine<'_>) -> Result<Vec<u8>, ApprovalVerifyError> {
    let mut line = serde_json::to_vec(result).map_err(|_| ApprovalVerifyError::ResultEncoding)?;
    line.push(b'\n');
    Ok(line)
}
