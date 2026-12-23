// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Decision of whether a signed annotated tag approves one change-assurance
//! record (FR-041).
//!
//! The module is pure. It takes the `signature-verify` verdict for the tag
//! (FR-036, FR-037, FR-040), which owns every signature rule, and the values
//! the tag message's trailer block holds for the two record trailers, which the
//! `signature-verify` trailer reader extracts. It compares those values to the
//! request and decides the status. It reads no signature, certificate or
//! trailer text of its own.

use serde::{Deserialize, Serialize};

use crate::signature_grade::SignatureGrade;
use crate::signature_verify::{
    Mapping, Presence, Reason, SignatureKind, SignedAt, Status, Verdict,
};
use ix_trace_rs::implements;

/// Trailer naming the record the tag approves.
pub const RECORD_ID_TRAILER: &str = "Approved-Record-Id";
/// Trailer carrying the digest of the record the tag approves.
pub const RECORD_DIGEST_TRAILER: &str = "Approved-Record-Digest";

/// Trailer carrying the gesture the signer declared (FR-085).
pub const GESTURE_TRAILER: &str = "Signing-Gesture";

/// The per-signature gestures a caller may declare when it creates an approval
/// tag (FR-085). The value is the caller's declaration, never verified.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SigningGesture {
    /// A FIDO security-key SSH key.
    DeviceTouch,
    /// A key held by an agent that confirms each use (`ssh-add -c`).
    AgentConfirm,
    /// A `gitsign` login a person completes.
    OidcInteractive,
}

impl SigningGesture {
    /// The value as the request, the trailer and the results spell it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::DeviceTouch => "device_touch",
            Self::AgentConfirm => "agent_confirm",
            Self::OidcInteractive => "oidc_interactive",
        }
    }

    /// The gesture a trailer value names, `None` for any other value.
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        [Self::DeviceTouch, Self::AgentConfirm, Self::OidcInteractive]
            .into_iter()
            .find(|gesture| gesture.as_str() == value)
    }
}

/// What the tag's `Signing-Gesture` trailers declare (FR-086).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DeclaredGesture {
    /// One trailer holding `device_touch`.
    DeviceTouch,
    /// One trailer holding `agent_confirm`.
    AgentConfirm,
    /// One trailer holding `oidc_interactive`.
    OidcInteractive,
    /// A trailer holding another value, or the trailer repeated.
    Unrecognized,
    /// No such trailer.
    None,
}

/// The `gesture` member of an `approved` result (FR-086): the declaration only.
/// What the signature evidences is `signature.gesture.evidenced`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct GestureDeclaration {
    /// What the tag declares.
    pub declared: DeclaredGesture,
}

impl GestureDeclaration {
    /// The declaration the values of the `Signing-Gesture` trailers carry.
    #[must_use]
    pub fn from_trailer_values(values: &[String]) -> Self {
        let declared = match values {
            [] => DeclaredGesture::None,
            [only] => match SigningGesture::parse(only) {
                Some(SigningGesture::DeviceTouch) => DeclaredGesture::DeviceTouch,
                Some(SigningGesture::AgentConfirm) => DeclaredGesture::AgentConfirm,
                Some(SigningGesture::OidcInteractive) => DeclaredGesture::OidcInteractive,
                None => DeclaredGesture::Unrecognized,
            },
            _ => DeclaredGesture::Unrecognized,
        };
        Self { declared }
    }
}

/// Longest accepted `record_id` or `record_digest` in bytes.
pub const MAX_RECORD_VALUE_BYTES: usize = 256;

/// Whether `value` is an acceptable `record_id` or `record_digest`: not empty,
/// at most [`MAX_RECORD_VALUE_BYTES`] bytes, no control character, and not
/// option-like.
#[must_use]
pub fn is_record_value(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_RECORD_VALUE_BYTES
        && !value.starts_with('-')
        && !value.chars().any(char::is_control)
}

/// How one record trailer relates to the request.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Binding {
    /// Exactly one trailer, byte-equal to the request.
    Match,
    /// Exactly one trailer, different from the request.
    Mismatch,
    /// No such trailer.
    Missing,
    /// More than one such trailer, whatever their values.
    Repeated,
}

/// Compares the values of one trailer to the requested value, byte for byte.
#[must_use]
pub fn bind(values: &[String], requested: &str) -> Binding {
    match values {
        [] => Binding::Missing,
        [only] if only == requested => Binding::Match,
        [_] => Binding::Mismatch,
        _ => Binding::Repeated,
    }
}

/// The bindings of both record trailers.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct Bindings {
    /// The `Approved-Record-Id` binding.
    pub record_id: Binding,
    /// The `Approved-Record-Digest` binding.
    pub record_digest: Binding,
}

impl Bindings {
    const fn both_match(self) -> bool {
        matches!(
            (self.record_id, self.record_digest),
            (Binding::Match, Binding::Match)
        )
    }
}

/// The approval status.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalStatus {
    /// A mapped signer approved exactly the requested record, with a meaning.
    Approved,
    /// A valid, mapped signature whose tag does not bind the requested record.
    WrongRecord,
    /// A good signature by a key or identity the trust input does not accept or
    /// does not name.
    UntrustedSigner,
    /// A valid, mapped, bound tag with no `Signed-off-meaning` trailer.
    MeaningMissing,
    /// A signature that does not verify.
    SignedBad,
    /// No signature, or not an annotated tag object.
    Unsigned,
    /// No decision is possible.
    Unverifiable,
    /// The signature was graded below acceptance (FR-097), written as the
    /// grade's own name.
    #[serde(untagged)]
    Graded(SignatureGrade),
}

/// The reason for an `unverifiable` approval.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(untagged)]
pub enum UnverifiableReason {
    /// The reason the `signature-verify` verdict carries.
    Signature(Reason),
    /// A validly signed tag whose message could not be read.
    Trailer(TrailerUnreadable),
}

/// The single value of the reason `trailer_unreadable`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TrailerUnreadable {
    /// The tag message could not be read.
    TrailerUnreadable,
}

/// Where the signing time comes from.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SignedAtSource {
    /// The tag's tagger line: inside the signed payload, and the signer's claim.
    TaggerDate,
}

/// Why an `approved` result has no signing time.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SignedAtMissing {
    /// The tag has no readable, well-formed tagger line.
    TaggerDateUnreadable,
}

/// The signing time of an approval, or the explicit statement that none is
/// obtainable. It is never defaulted to the verification time.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(untagged)]
pub enum SigningTime {
    /// A UTC instant and where it comes from.
    Known {
        /// The signing time, `YYYY-MM-DDTHH:MM:SSZ`.
        signed_at: SignedAt,
        /// Where the time comes from.
        signed_at_source: SignedAtSource,
    },
    /// No time is obtainable.
    Missing {
        /// Why there is no time.
        signed_at_missing: SignedAtMissing,
    },
}

impl SigningTime {
    fn from_tagger(tagger_signed_at: Option<SignedAt>) -> Self {
        match tagger_signed_at {
            Some(signed_at) => Self::Known {
                signed_at,
                signed_at_source: SignedAtSource::TaggerDate,
            },
            None => Self::Missing {
                signed_at_missing: SignedAtMissing::TaggerDateUnreadable,
            },
        }
    }
}

/// Why an `approved` result has no trusted time.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TrustedAtMissing {
    /// No timestamp evidence was requested for this SSH signature.
    SshSignature,
    /// No detached response exists for the immutable SSH tag object.
    #[serde(rename = "rfc3161_missing")]
    Rfc3161Missing,
    /// The detached RFC 3161 response could not be read or verified.
    #[serde(rename = "rfc3161_unverified")]
    Rfc3161Unverified,
    /// A gitsign signature with no embedded transparency-log entry.
    NoLogEntry,
    /// An embedded gitsign transparency-log entry did not verify into a
    /// trusted time.
    LogEntryUnverified,
}

/// Why a trusted time is missing, or the time an independent service attested.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(untagged)]
pub enum TrustedTime {
    /// A UTC instant attested by verified timestamp evidence.
    Known {
        /// The authenticated instant, formatted in UTC.
        trusted_at: String,
        /// The source of the trusted time.
        trusted_at_source: TrustedAtSource,
        /// Exact verified response digest, present for RFC 3161 evidence.
        #[serde(skip_serializing_if = "Option::is_none")]
        timestamp_response_sha256: Option<String>,
        /// Signed time minus trusted time, in seconds, when they differ.
        #[serde(skip_serializing_if = "Option::is_none")]
        time_skew: Option<i64>,
    },
    /// No trusted time can be reported.
    Missing {
        /// Why the trusted time is unavailable.
        trusted_at_missing: TrustedAtMissing,
    },
}

/// The trusted time source.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TrustedAtSource {
    /// Rekor transparency log.
    TransparencyLog,
    /// An RFC 3161 timestamp authority.
    #[serde(rename = "rfc3161")]
    Rfc3161,
}

/// The trusted time of an approval: the explicit statement that none is
/// obtainable. It is never read from the local clock, the tagger date or an
/// unverified log entry.
impl TrustedTime {
    const fn of(kind: SignatureKind) -> Self {
        Self::Missing {
            trusted_at_missing: match kind {
                SignatureKind::Ssh => TrustedAtMissing::SshSignature,
                SignatureKind::Gitsign => TrustedAtMissing::LogEntryUnverified,
            },
        }
    }
}

/// The members only an `approved` result carries.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Approval {
    /// The principal the trust input names for the signer.
    pub approver: String,
    /// The `Signed-off-meaning` values in order.
    pub meaning: Vec<String>,
    /// Which verifier checked the signature.
    pub signature_kind: SignatureKind,
    /// When the approval was signed, or why that is not known.
    #[serde(flatten)]
    pub signing_time: SigningTime,
    /// The time an independent transparency log attested, or why there is none.
    #[serde(flatten)]
    pub trusted_time: TrustedTime,
}

/// The lines a text report states below an approval by a signed tag, as
/// label and value, in the order FR-114 gives. A meaning is shown as written
/// and nothing here judges it. A caller writes each value through
/// [`one_line`].
#[implements("FR-114-AC-19", "FR-047-AC-27")]
#[must_use]
pub fn report_lines(approval: &Approval) -> Vec<(&'static str, String)> {
    let claimed = match &approval.signing_time {
        SigningTime::Known {
            signed_at,
            signed_at_source: SignedAtSource::TaggerDate,
        } => format!("{} (tagger date, the signer's claim)", signed_at.as_str()),
        SigningTime::Missing {
            signed_at_missing: SignedAtMissing::TaggerDateUnreadable,
        } => "none (tagger_date_unreadable)".to_owned(),
    };
    let trusted = match &approval.trusted_time {
        TrustedTime::Known {
            trusted_at,
            trusted_at_source,
            ..
        } => {
            let source = match trusted_at_source {
                TrustedAtSource::TransparencyLog => "transparency_log",
                TrustedAtSource::Rfc3161 => "rfc3161",
            };
            format!("{trusted_at} ({source})")
        }
        TrustedTime::Missing { trusted_at_missing } => {
            let why = match trusted_at_missing {
                TrustedAtMissing::SshSignature => "ssh_signature",
                TrustedAtMissing::Rfc3161Missing => "rfc3161_missing",
                TrustedAtMissing::Rfc3161Unverified => "rfc3161_unverified",
                TrustedAtMissing::NoLogEntry => "no_log_entry",
                TrustedAtMissing::LogEntryUnverified => "log_entry_unverified",
            };
            format!("none ({why}); the claimed time is not attested")
        }
    };
    let meanings = approval.meaning.iter();
    [
        ("approval source", "signed tag".to_owned()),
        ("approver", approval.approver.clone()),
    ]
    .into_iter()
    .chain(meanings.map(|meaning| ("meaning", meaning.clone())))
    .chain([("claimed time", claimed), ("trusted time", trusted)])
    .collect()
}

/// A value on one line of the report: a character that is hidden or reorders
/// text, and a backslash, are written as escapes.
#[implements("FR-114-AC-16", "FR-047-AC-27")]
#[must_use]
pub fn one_line(value: &str) -> String {
    let mut line = String::with_capacity(value.len());
    for character in value.chars() {
        if is_unprintable(character) {
            line.extend(character.escape_unicode());
        } else if character == '\\' {
            line.push_str("\\\\");
        } else {
            line.push(character);
        }
    }
    line
}

/// Whether `c` is hidden or reorders text when printed: a control character, a
/// Unicode format character (bidirectional controls, zero-width characters,
/// joiners, the byte-order mark and tag characters), or a line or paragraph
/// separator.
#[must_use]
pub fn is_unprintable(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{ad}'
                | '\u{600}'..='\u{605}'
                | '\u{61c}'
                | '\u{6dd}'
                | '\u{70f}'
                | '\u{180e}'
                | '\u{200b}'..='\u{200f}'
                | '\u{2028}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}'
                | '\u{feff}'
                | '\u{fff9}'..='\u{fffb}'
                | '\u{e0001}'
                | '\u{e0020}'..='\u{e007f}'
        )
}

/// What the status decision yields.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Decision {
    /// The approval status.
    pub status: ApprovalStatus,
    /// Present only for `unverifiable`.
    pub reason: Option<UnverifiableReason>,
    /// Present only for `approved`.
    pub approval: Option<Approval>,
}

impl Decision {
    const fn status(status: ApprovalStatus) -> Self {
        Self {
            status,
            reason: None,
            approval: None,
        }
    }

    const fn unverifiable(reason: UnverifiableReason) -> Self {
        Self {
            status: ApprovalStatus::Unverifiable,
            reason: Some(reason),
            approval: None,
        }
    }
}

/// Decides the status from the signature verdict and the bindings, in order:
/// the signature status, then the record binding, then the meaning. `bindings`
/// is `None` when the tag message could not be read. `tagger_signed_at` is the
/// UTC instant the tag's tagger line claims, or `None` when it has none; it
/// only fills the signing time of an `approved` result and never changes a
/// status.
#[implements("FR-097-AC-16")]
#[must_use]
pub fn decide(
    verdict: &Verdict,
    bindings: Option<Bindings>,
    tagger_signed_at: Option<SignedAt>,
) -> Decision {
    match verdict.status {
        Status::Unsigned => Decision::status(ApprovalStatus::Unsigned),
        Status::SignedBad => Decision::status(ApprovalStatus::SignedBad),
        Status::Graded(grade) => Decision::status(ApprovalStatus::Graded(grade)),
        Status::Unverifiable => verdict.reason.map_or_else(
            || Decision::status(ApprovalStatus::Unverifiable),
            |reason| Decision::unverifiable(UnverifiableReason::Signature(reason)),
        ),
        Status::SignedUntrusted => Decision::status(ApprovalStatus::UntrustedSigner),
        // An approval is by a named person: a valid signature whose signer the
        // trust input does not name (a gitsign identity no registry entry names)
        // is an untrusted signer.
        Status::SignedValid
            if verdict
                .signer
                .as_ref()
                .is_some_and(|signer| signer.mapping == Mapping::Unmapped) =>
        {
            Decision::status(ApprovalStatus::UntrustedSigner)
        }
        Status::SignedValid => decide_valid(verdict, bindings, tagger_signed_at),
    }
}

fn decide_valid(
    verdict: &Verdict,
    bindings: Option<Bindings>,
    tagger_signed_at: Option<SignedAt>,
) -> Decision {
    let Some(bindings) = bindings else {
        return Decision::unverifiable(UnverifiableReason::Trailer(
            TrailerUnreadable::TrailerUnreadable,
        ));
    };
    if !bindings.both_match() {
        return Decision::status(ApprovalStatus::WrongRecord);
    }
    let Some(meaning) = verdict.signed_off_meaning.as_ref().filter(|meaning| {
        meaning.presence == Presence::Present
            && meaning.values.iter().all(|value| !value.trim().is_empty())
    }) else {
        return Decision::status(ApprovalStatus::MeaningMissing);
    };
    let approver = verdict
        .signer
        .as_ref()
        .and_then(|signer| signer.principal.clone());
    match (approver, verdict.signature_kind) {
        (Some(approver), Some(signature_kind)) => Decision {
            approval: Some(Approval {
                approver,
                meaning: meaning.values.clone(),
                signature_kind,
                signing_time: SigningTime::from_tagger(tagger_signed_at),
                trusted_time: TrustedTime::of(signature_kind),
            }),
            ..Decision::status(ApprovalStatus::Approved)
        },
        // A valid verdict always names a mapped principal and its verifier.
        _ => Decision::unverifiable(UnverifiableReason::Signature(Reason::UnrecognizedOutput)),
    }
}
