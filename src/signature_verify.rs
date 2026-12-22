// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Classification of git's verdict on a signed commit or tag (FR-036) and of
//! `gitsign`'s verdict on a CMS-signed one (FR-040).
//!
//! The module is pure and performs no cryptography: git decides whether an SSH
//! signature is valid, `ssh-keygen` decides, for a tag git rejected, whether
//! the signature is intact, and `gitsign` decides for a CMS signature. A failed
//! check is `signed_bad` only when `ssh-keygen` also reads every trusted entry.
//! The
//! classifier maps their exit statuses and fixed signals to a [`Verdict`]. The `Signed-off-meaning:` trailer (FR-037) is read
//! from the output of `git interpret-trailers --parse`, never from raw message
//! text. The binary's git adapter runs the programs and builds the
//! observation.

use std::collections::BTreeMap;

use ix_trace_rs::implements;
use serde::{Deserialize, Serialize};

use crate::signature_grade::{GradeOutcome, Graded, SignatureGrade, SignatureGrading};

/// Longest accepted revision in bytes.
pub const MAX_REVISION_BYTES: usize = 256;

/// Name of the trailer that carries the approval meaning (FR-037).
pub const MEANING_TOKEN: &str = "Signed-off-meaning";
const SSH_BEGIN: &[u8] = b"-----BEGIN SSH SIGNATURE-----";
const CMS_BEGIN: &[u8] = b"-----BEGIN SIGNED MESSAGE-----";
const OTHER_BEGIN: [&[u8]; 2] = [
    b"-----BEGIN PGP SIGNATURE-----",
    b"-----BEGIN PGP MESSAGE-----",
];

/// Longest accepted `gitsign` request value in bytes.
pub const MAX_GITSIGN_VALUE_BYTES: usize = 256;

/// What the request asks to verify.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetKind {
    /// A commit object.
    Commit,
    /// An annotated tag object.
    Tag,
}

/// Outcome class of a verification.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// Git accepted the signature for a key the allowed-signers file names.
    SignedValid,
    /// A good signature by a key the allowed-signers file does not accept.
    SignedUntrusted,
    /// A signature that does not verify.
    SignedBad,
    /// The object carries no signature.
    Unsigned,
    /// No classification is possible.
    Unverifiable,
    /// A status grading puts in place of `signed_valid` (FR-097), written as
    /// the grade's own name.
    #[serde(untagged)]
    Graded(SignatureGrade),
}

/// Why a verdict is `unsigned` (lightweight tag) or `unverifiable`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    /// The tag is a ref directly to a commit and carries no signature itself.
    LightweightTag,
    /// Git could not be started.
    GitNotStarted,
    /// The directory is not a usable repository.
    RepositoryUnavailable,
    /// The revision does not resolve to an object of the requested kind.
    RevisionUnresolved,
    /// A process exceeded its wall-clock limit.
    Timeout,
    /// A process wrote more than the capture bound.
    OutputExceeded,
    /// Git could not check the signature (grade `E`).
    SignatureUnchecked,
    /// `ssh-keygen` was required and could not be started.
    SshKeygenNotStarted,
    /// The signature is not an SSH signature.
    UnsupportedSignatureFormat,
    /// The output matches no known outcome.
    UnrecognizedOutput,
    /// A signature check failed and `ssh-keygen` does not read some trusted
    /// allowed-signers entry, so the signature may never have been checked. A
    /// forgery is not ruled out.
    UnsupportedKeyType,
    /// A CMS-signed object was given no `gitsign` identity to verify against.
    GitsignIdentityMissing,
    /// `gitsign` could not be started.
    GitsignNotStarted,
    /// `gitsign` did not accept the signature, even with wildcard matchers, or
    /// exited with a status other than 0 or 1.
    GitsignVerificationFailed,
    /// The repository sets a `gitsign.*` configuration key.
    GitsignRepositoryConfig,
    /// The isolated tag snapshot could not be made.
    SnapshotUnavailable,
    /// The snapshot's stored tag object did not hash to the resolved id.
    SnapshotObjectMismatch,
    /// The snapshot's tag ref did not name the resolved id around a run.
    SnapshotRefChanged,
    /// No single success record named the key type of an accepted SSH
    /// signature (FR-097).
    KeyTypeUnobserved,
}

/// Which verifier a signature belongs to.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SignatureKind {
    /// An SSH signature, verified by git and `ssh-keygen`.
    Ssh,
    /// A CMS (X.509) signature, verified by `gitsign`.
    Gitsign,
}

/// Where a signer's person comes from.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SignerSource {
    /// The allowed-signers file (SSH).
    AllowedSigners,
    /// The identity registry read from a committed revision (gitsign, FR-040).
    GitsignRegistry,
}

/// How a `gitsign` identity or issuer differs from the request's.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Mismatch {
    /// Only the certificate identity differs.
    Identity,
    /// Only the OIDC issuer differs.
    Issuer,
    /// Both differ.
    IdentityAndIssuer,
}

/// The certificate identity and issuer `gitsign` accepted.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Certificate {
    /// The certificate identity, copied from the request.
    pub identity: String,
    /// The OIDC issuer, copied from the request.
    pub oidc_issuer: String,
}

/// The `gitsign` member of a request: who the signature must come from. It
/// carries no person's name; the identity registry names the person (FR-040).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GitsignIdentity {
    certificate_identity: String,
    certificate_oidc_issuer: String,
}

/// Whether `value` is a non-empty string of at most [`MAX_GITSIGN_VALUE_BYTES`]
/// bytes with no control character.
fn is_plain_value(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_GITSIGN_VALUE_BYTES
        && !value.chars().any(char::is_control)
}

/// A [`is_plain_value`] that does not begin with `-`, so it is never an option.
fn is_option_safe_value(value: &str) -> bool {
    is_plain_value(value) && !value.starts_with('-')
}

impl GitsignIdentity {
    /// Builds an identity, or `None` when a value is empty, longer than
    /// [`MAX_GITSIGN_VALUE_BYTES`], holds a control character, or begins with `-`.
    #[must_use]
    pub fn new(certificate_identity: String, certificate_oidc_issuer: String) -> Option<Self> {
        (is_option_safe_value(&certificate_identity)
            && is_option_safe_value(&certificate_oidc_issuer))
        .then_some(Self {
            certificate_identity,
            certificate_oidc_issuer,
        })
    }

    /// The certificate identity the signature must carry.
    #[must_use]
    pub fn certificate_identity(&self) -> &str {
        &self.certificate_identity
    }

    /// The OIDC issuer the certificate must name.
    #[must_use]
    pub fn certificate_oidc_issuer(&self) -> &str {
        &self.certificate_oidc_issuer
    }
}

/// Protocol value of an identity registry document (FR-040).
pub const IDENTITY_REGISTRY_PROTOCOL: &str = "engineering-assurance.gitsign-identity-registry/v1";

/// Most entries an identity registry holds.
pub const MAX_REGISTRY_ENTRIES: usize = 4096;

/// One identity-registry entry: the person a certificate identity and OIDC
/// issuer belong to.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RegistryEntry {
    certificate_identity: String,
    certificate_oidc_issuer: String,
    principal: String,
}

impl RegistryEntry {
    /// Builds an entry, or `None` when the identity or issuer breaks the bounds
    /// of [`GitsignIdentity::new`] or the principal is empty, longer than
    /// [`MAX_GITSIGN_VALUE_BYTES`] or holds a control character.
    #[must_use]
    pub fn new(
        certificate_identity: String,
        certificate_oidc_issuer: String,
        principal: String,
    ) -> Option<Self> {
        (is_option_safe_value(&certificate_identity)
            && is_option_safe_value(&certificate_oidc_issuer)
            && is_plain_value(&principal))
        .then_some(Self {
            certificate_identity,
            certificate_oidc_issuer,
            principal,
        })
    }
}

/// The version-controlled map from a certificate identity and OIDC issuer to a
/// person's name (FR-040).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IdentityRegistry {
    entries: Vec<RegistryEntry>,
}

impl IdentityRegistry {
    /// Builds a registry, or `None` when it holds more than
    /// [`MAX_REGISTRY_ENTRIES`] entries or two entries with the same identity
    /// and issuer, whether or not their principals differ.
    #[must_use]
    pub fn new(entries: Vec<RegistryEntry>) -> Option<Self> {
        if entries.len() > MAX_REGISTRY_ENTRIES {
            return None;
        }
        let mut keys: Vec<(&str, &str)> = entries
            .iter()
            .map(|e| {
                (
                    e.certificate_identity.as_str(),
                    e.certificate_oidc_issuer.as_str(),
                )
            })
            .collect();
        keys.sort_unstable();
        if keys.windows(2).any(|pair| pair[0] == pair[1]) {
            return None;
        }
        Some(Self { entries })
    }

    /// The principal of the entry whose identity and issuer equal `identity`
    /// and `issuer` exactly: no pattern, prefix, case folding or partial match.
    #[must_use]
    pub fn principal(&self, identity: &str, issuer: &str) -> Option<&str> {
        self.entries
            .iter()
            .find(|e| e.certificate_identity == identity && e.certificate_oidc_issuer == issuer)
            .map(|e| e.principal.as_str())
    }
}

/// What a `gitsign` verification needs besides the object: the identity the
/// signature must carry and the registry that names the person.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GitsignTrust {
    identity: GitsignIdentity,
    registry: IdentityRegistry,
}

impl GitsignTrust {
    /// Pairs a request identity with the registry read for it.
    #[must_use]
    pub const fn new(identity: GitsignIdentity, registry: IdentityRegistry) -> Self {
        Self { identity, registry }
    }

    /// The identity the signature must carry.
    #[must_use]
    pub const fn identity(&self) -> &GitsignIdentity {
        &self.identity
    }
}

/// A trust source address `<rev>:<path>` split at its first `:` (FR-037).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TrustSourceAddress {
    revision: String,
    path: String,
}

/// Longest accepted trust source revision in bytes.
const MAX_SOURCE_REVISION_BYTES: usize = 256;
/// Longest accepted trust source path in bytes.
const MAX_SOURCE_PATH_BYTES: usize = 1024;

impl TrustSourceAddress {
    /// Splits `address` at the first `:`, or `None` when it is not well formed:
    /// an empty, over-long, control-bearing or `-`-leading revision, or an empty,
    /// over-long, control-bearing or `/`-leading path, or a path with an empty,
    /// `.` or `..` component.
    #[must_use]
    pub fn parse(address: &str) -> Option<Self> {
        let (revision, path) = address.split_once(':')?;
        let revision_ok = !revision.is_empty()
            && revision.len() <= MAX_SOURCE_REVISION_BYTES
            && !revision.chars().any(char::is_control)
            && !revision.starts_with('-');
        let path_ok = !path.is_empty()
            && path.len() <= MAX_SOURCE_PATH_BYTES
            && !path.chars().any(char::is_control)
            && !path.starts_with('/')
            && path.split('/').all(|part| !matches!(part, "" | "." | ".."));
        (revision_ok && path_ok).then(|| Self {
            revision: revision.to_owned(),
            path: path.to_owned(),
        })
    }

    /// The revision before the first `:`.
    #[must_use]
    pub fn revision(&self) -> &str {
        &self.revision
    }

    /// The repository-relative path after the first `:`.
    #[must_use]
    pub fn path(&self) -> &str {
        &self.path
    }
}

/// One `gitsign` invocation of the exit-status procedure.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Probe {
    /// The request's identity and issuer.
    Exact,
    /// Wildcard identity and wildcard issuer.
    AnyIdentityAnyIssuer,
    /// The request's identity and a wildcard issuer.
    ExactIdentityAnyIssuer,
    /// A wildcard identity and the request's issuer.
    AnyIdentityExactIssuer,
}

/// What was observed of one delegated run.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Run {
    /// The program ran to an exit status.
    Exit(i32),
    /// The program could not be started.
    NotStarted,
    /// The program exceeded its wall-clock limit.
    TimedOut,
    /// The program wrote more than the capture bound.
    CutShort,
    /// The program was ended by a signal and has no exit status.
    Signaled,
    /// The run could not be observed for another reason.
    Unobserved,
    /// The snapshot ref no longer named the resolved object around the run.
    SnapshotChanged,
}

/// Whether the allowed-signers file maps the signing key to a person.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Mapping {
    /// Git accepted the key for a principal named in the file.
    Mapped,
    /// Git did not accept the key for any principal in the file.
    Unmapped,
}

/// The person a signature is attributed to (FR-037).
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Signer {
    /// Where the person comes from.
    pub source: SignerSource,
    /// Whether the key is mapped.
    pub mapping: Mapping,
    /// The principal the trust source names; only when mapped.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub principal: Option<String>,
}

impl Signer {
    const fn unmapped(source: SignerSource) -> Self {
        Self {
            source,
            mapping: Mapping::Unmapped,
            principal: None,
        }
    }

    const fn mapped(source: SignerSource, principal: String) -> Self {
        Self {
            source,
            mapping: Mapping::Mapped,
            principal: Some(principal),
        }
    }
}

/// Whether a message carries a `Signed-off-meaning:` trailer.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Presence {
    /// At least one trailer is in the message's trailer block.
    Present,
    /// No such trailer is in the message's trailer block.
    Missing,
}

/// The meaning a signer recorded in `Signed-off-meaning:` trailers (FR-037),
/// as recorded text.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct SignedOffMeaning {
    /// Whether the trailer is present.
    pub presence: Presence,
    /// Every trailer value in order; empty when the trailer is missing.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub values: Vec<String>,
}

/// The result of verifying one object.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Verdict {
    /// Outcome class.
    pub status: Status,
    /// What was verified.
    pub kind: TargetKind,
    /// The canonical commit object id whose signature was checked. Always
    /// present after a commit revision resolves; absent for tags and before
    /// commit resolution succeeds.
    pub verified_commit_id: Option<String>,
    /// Which verifier the identified signature block belongs to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub signature_kind: Option<SignatureKind>,
    /// Signing key fingerprint exactly as git reports it; a commit only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key_fingerprint: Option<String>,
    /// Present only for a lightweight tag and for `unverifiable`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<Reason>,
    /// The mapped person; present only for `signed_valid` and `signed_untrusted`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub signer: Option<Signer>,
    /// The identity and issuer `gitsign` accepted; `signed_valid` gitsign only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub certificate: Option<Certificate>,
    /// How a gitsign signature differs; `signed_untrusted` gitsign only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mismatch: Option<Mismatch>,
    /// The recorded meaning, when the object's message was readable.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub signed_off_meaning: Option<SignedOffMeaning>,
    /// The full commit id the identity registry revision resolved to; present
    /// in every status of a request that names a registry whose revision
    /// resolved (FR-040).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub identity_registry_commit: Option<String>,
    /// The gesture the signature itself evidences (FR-084); `signed_valid` only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gesture: Option<GestureEvidence>,
    /// Caller-declared enrollment class of the actual verified key (FR-095).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub authenticator: Option<AuthenticatorDeclaration>,
    /// What grading rested on (FR-097); on every verdict grading reached.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grading: Option<SignatureGrading>,
}

/// Shared declaration metadata and canonical key fingerprint validation (FR-095).
pub use ix_signet::authenticator::{
    AUTHENTICATOR_ENROLLMENT_PROTOCOL, AuthenticatorClass, AuthenticatorDeclaration,
    AuthenticatorEnrollment, AuthenticatorEnrollmentEntry, is_ssh_sha256_fingerprint,
};
/// Shared key types, strength tiers and enrolled key roles (FR-095, FR-097).
pub use ix_signet::keys::{KeyRole, KeyType, Tier};
/// Shared successful OpenSSH observation and wire-compatible gesture evidence (FR-084).
pub use ix_signet::openssh::{EvidencedGesture, GestureEvidence, SshVerificationObservation};

impl Verdict {
    /// The verdict after grading a `signed_valid` signature with a mapped
    /// signer. A grade keeps who signed and drops what only an accepted
    /// signature carries; a grading that could not complete also drops the
    /// signer, and keeps the observed gesture only when the key type was
    /// unobserved.
    #[implements("FR-097-AC-14", "FR-097-AC-16", "FR-095-AC-5")]
    #[must_use]
    pub fn graded(mut self, graded: Graded) -> Self {
        match graded.outcome {
            GradeOutcome::SignedValid => {}
            GradeOutcome::Grade(grade) => {
                self.status = Status::Graded(grade);
                self.gesture = None;
                self.authenticator = None;
            }
            GradeOutcome::Unverifiable(reason) => {
                self.status = Status::Unverifiable;
                self.reason = Some(reason);
                self.signer = None;
                self.certificate = None;
                self.authenticator = None;
                if reason != Reason::KeyTypeUnobserved {
                    self.gesture = None;
                }
            }
        }
        self.grading = Some(graded.grading);
        self
    }
}

impl Verdict {
    /// The verdict with the gesture its signature evidences; only a
    /// `signed_valid` verdict carries one.
    #[must_use]
    pub const fn with_gesture(mut self, evidenced: EvidencedGesture) -> Self {
        if matches!(self.status, Status::SignedValid) {
            self.gesture = Some(GestureEvidence { evidenced });
        }
        self
    }
}

impl Verdict {
    /// An `unverifiable` verdict with the reason it could not be classified.
    #[must_use]
    pub const fn unverifiable(kind: TargetKind, reason: Reason) -> Self {
        Self {
            status: Status::Unverifiable,
            kind,
            verified_commit_id: None,
            signature_kind: None,
            key_fingerprint: None,
            reason: Some(reason),
            signer: None,
            certificate: None,
            mismatch: None,
            signed_off_meaning: None,
            identity_registry_commit: None,
            authenticator: None,
            grading: None,
            gesture: None,
        }
    }

    /// The verdict with the meaning read from the object's message.
    #[must_use]
    pub fn with_meaning(mut self, meaning: Option<SignedOffMeaning>) -> Self {
        self.signed_off_meaning = meaning;
        self
    }

    /// The verdict with the commit the identity registry revision resolved to.
    #[must_use]
    pub fn with_identity_registry_commit(mut self, commit: Option<String>) -> Self {
        self.identity_registry_commit = commit;
        self
    }

    /// The canonical commit object id whose signature was checked.
    #[must_use]
    pub fn with_verified_commit_id(mut self, id: Option<String>) -> Self {
        self.verified_commit_id = id;
        self
    }

    /// The verdict with the verifier of the identified signature block.
    #[must_use]
    pub const fn with_signature_kind(mut self, kind: Option<SignatureKind>) -> Self {
        self.signature_kind = kind;
        self
    }

    const fn plain(kind: TargetKind, status: Status) -> Self {
        Self {
            status,
            kind,
            verified_commit_id: None,
            signature_kind: None,
            key_fingerprint: None,
            reason: None,
            signer: None,
            certificate: None,
            mismatch: None,
            signed_off_meaning: None,
            identity_registry_commit: None,
            authenticator: None,
            grading: None,
            gesture: match status {
                Status::SignedValid => Some(GestureEvidence::NONE),
                _ => None,
            },
        }
    }

    fn signed(kind: TargetKind, status: Status, signer: Signer) -> Self {
        Self {
            signer: Some(signer),
            ..Self::plain(kind, status)
        }
    }
}

/// Format of the signature block an object carries.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SignatureFormat {
    /// An SSH signature.
    Ssh,
    /// A CMS (X.509) signature, which is what gitsign produces.
    Cms,
    /// Any other format (`OpenPGP`).
    Other,
}

impl SignatureFormat {
    /// The verifier of an identified SSH or CMS block.
    #[must_use]
    pub const fn signature_kind(self) -> Option<SignatureKind> {
        match self {
            Self::Ssh => Some(SignatureKind::Ssh),
            Self::Cms => Some(SignatureKind::Gitsign),
            Self::Other => None,
        }
    }
}

/// What git printed for a commit it was asked to grade.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GitGrade {
    /// Whether `git verify-commit` exited with status 0.
    pub verify_accepted: bool,
    /// The `%G?` grade code git printed.
    pub grade: char,
    /// The `%GF` code git printed, when it printed one.
    pub fingerprint: Option<String>,
    /// The `%GS` code git printed, the principal it matched, when it printed one.
    pub principal: Option<String>,
}

/// What was observed for a commit.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CommitObservation {
    /// Format of the commit's signature header; `None` when it has none.
    pub format: Option<SignatureFormat>,
    /// Git's grade, absent when git was not asked to grade the commit.
    pub git: Option<GitGrade>,
}

/// Outcome of the delegated `ssh-keygen -Y check-novalidate` run.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SshCheck {
    /// Exit status 0: the signature is intact.
    Accepted,
    /// Nonzero exit status: the signature does not verify.
    Rejected,
    /// `ssh-keygen` could not be started.
    NotStarted,
}

/// Outcome of the delegated `ssh-keygen -Y find-principals` run.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PrincipalLookup {
    /// The lookup was not run.
    NotRun,
    /// Exit status 0: the first line printed.
    Found(String),
    /// Nonzero exit status, or no usable line.
    Rejected,
    /// `ssh-keygen` could not be started.
    NotStarted,
}

/// What was observed for an annotated tag, or the lack of one.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TagObservation {
    /// The revision names a commit directly.
    Lightweight,
    /// The tag object carries no signature block of any format.
    NoSignature,
    /// The tag object carries a signature block.
    Signature {
        /// Format of the block.
        format: SignatureFormat,
        /// Whether `git verify-tag` exited with status 0.
        verify_accepted: bool,
        /// The delegated check, which only a tag git rejected is given.
        check: Option<SshCheck>,
        /// The principal lookup, which only a tag git accepted is given.
        principal: PrincipalLookup,
    },
}

/// Most `ssh-keygen` runs one reading of the trusted entries may take: one per
/// distinct candidate key.
pub const MAX_ENTRY_READ_RUNS: usize = 4096;

/// Whether the selected `ssh-keygen` reads the trusted allowed-signers
/// entries, which is asked only after a failed signature check. Each variant is
/// one guard of the signature verdict machine (FR-036).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TrustedKeys {
    /// Every entry was read.
    EveryEntryRead,
    /// Some entry was not read.
    EntryUnread,
    /// A read could not start.
    KeygenNotStarted,
    /// The reads reached their wall-clock or run limit.
    LimitReached,
    /// A read exceeded its capture bound.
    OutputBoundPassed,
    /// A read could not be prepared, or ended in no observable exit status.
    ReadUnobserved,
}

/// Asks, through `run`, whether every entry of the allowed-signers bytes is
/// read.
///
/// `run` is given the contents of a public key file: a key type and a key, taken
/// from an entry as a field that begins with `AAAA` (as every base64 OpenSSH
/// public key does) and the field before it. Principals, options and comments
/// are left out, and nothing but the allowed-signers bytes reaches `run`. An
/// entry is read when one of its candidates is; an entry with none is not.
/// Blank and comment lines are not entries, each distinct candidate is run once
/// however many entries hold it, and the first unread entry ends the reading.
#[must_use]
#[implements("FR-036-AC-18", "FR-036-AC-20", "FR-036-AC-21")]
pub fn read_trusted_keys(allowed_signers: &str, mut run: impl FnMut(&str) -> Run) -> TrustedKeys {
    let mut answers = BTreeMap::new();
    for line in allowed_signers.split('\n') {
        let entry = line.trim();
        if entry.is_empty() || entry.starts_with('#') {
            continue;
        }
        let fields = entry.split_ascii_whitespace();
        let candidates = fields
            .clone()
            .zip(fields.skip(1))
            .filter(|(_, key)| key.starts_with("AAAA"));
        let mut read = false;
        for candidate in candidates {
            read = if let Some(&answer) = answers.get(&candidate) {
                answer
            } else {
                if answers.len() == MAX_ENTRY_READ_RUNS {
                    return TrustedKeys::LimitReached;
                }
                let (key_type, key) = candidate;
                let answer = match run(&format!("{key_type} {key}\n")) {
                    Run::Exit(status) => status == 0,
                    Run::NotStarted => return TrustedKeys::KeygenNotStarted,
                    Run::TimedOut => return TrustedKeys::LimitReached,
                    Run::CutShort => return TrustedKeys::OutputBoundPassed,
                    Run::Signaled | Run::Unobserved | Run::SnapshotChanged => {
                        return TrustedKeys::ReadUnobserved;
                    }
                };
                answers.insert(candidate, answer);
                answer
            };
            if read {
                break;
            }
        }
        if !read {
            return TrustedKeys::EntryUnread;
        }
    }
    TrustedKeys::EveryEntryRead
}

/// The verdict of a failed signature check: `bad` when the tool reads every
/// trusted entry, and otherwise `unverifiable`, because an `ssh-keygen` that
/// does not implement a key type fails the same way as for a forged signature.
#[implements("FR-036-AC-17", "FR-036-AC-18")]
fn failed_check(bad: Verdict, trusted_keys: TrustedKeys) -> Verdict {
    match unchecked_reason(trusted_keys) {
        None => bad,
        Some(reason) => Verdict::unverifiable(bad.kind, reason),
    }
}

/// Why a failed signature check decides nothing; `None` when the tool reads
/// every trusted entry, so the failure means the signature is bad.
#[implements("FR-036-AC-17", "FR-036-AC-18", "FR-098-AC-4")]
#[must_use]
pub const fn unchecked_reason(trusted_keys: TrustedKeys) -> Option<Reason> {
    match trusted_keys {
        TrustedKeys::EveryEntryRead => None,
        TrustedKeys::EntryUnread => Some(Reason::UnsupportedKeyType),
        TrustedKeys::KeygenNotStarted => Some(Reason::SshKeygenNotStarted),
        TrustedKeys::LimitReached => Some(Reason::Timeout),
        TrustedKeys::OutputBoundPassed => Some(Reason::OutputExceeded),
        TrustedKeys::ReadUnobserved => Some(Reason::UnrecognizedOutput),
    }
}

/// Classifies what was observed for a commit.
///
/// The grade code is the commit mechanism only. `G` counts as valid only when
/// `git verify-commit` agreed. `trusted_keys` is called only for a failed check
/// (grade `B`).
#[must_use]
#[implements("FR-036-AC-17", "FR-036-AC-19")]
pub fn classify_commit(
    observation: &CommitObservation,
    trusted_keys: impl FnOnce() -> TrustedKeys,
) -> Verdict {
    let verdict = classify_ssh_commit(observation, trusted_keys);
    if verdict.status == Status::Unsigned {
        return verdict;
    }
    let signature_kind = observation.format.and_then(SignatureFormat::signature_kind);
    verdict.with_signature_kind(signature_kind)
}

fn classify_ssh_commit(
    observation: &CommitObservation,
    trusted_keys: impl FnOnce() -> TrustedKeys,
) -> Verdict {
    let kind = TargetKind::Commit;
    match observation.format {
        Some(SignatureFormat::Other) => {
            return Verdict::unverifiable(kind, Reason::UnsupportedSignatureFormat);
        }
        // A CMS object is classified by `classify_gitsign`, never by git's grade.
        Some(SignatureFormat::Cms) => {
            return Verdict::unverifiable(kind, Reason::UnrecognizedOutput);
        }
        Some(SignatureFormat::Ssh) | None => {}
    }
    let Some(git) = &observation.git else {
        return Verdict::unverifiable(kind, Reason::UnrecognizedOutput);
    };
    let signed = |status, signer| Verdict {
        key_fingerprint: git.fingerprint.clone(),
        signer,
        ..Verdict::plain(kind, status)
    };
    match git.grade {
        'G' if git.verify_accepted => match git.principal.clone() {
            Some(principal) => signed(
                Status::SignedValid,
                Some(Signer::mapped(SignerSource::AllowedSigners, principal)),
            ),
            None => Verdict::unverifiable(kind, Reason::UnrecognizedOutput),
        },
        'U' => signed(
            Status::SignedUntrusted,
            Some(Signer::unmapped(SignerSource::AllowedSigners)),
        ),
        'B' => failed_check(signed(Status::SignedBad, None), trusted_keys()),
        'N' => Verdict::plain(kind, Status::Unsigned),
        'E' => Verdict::unverifiable(kind, Reason::SignatureUnchecked),
        _ => Verdict::unverifiable(kind, Reason::UnrecognizedOutput),
    }
}

/// Classifies what was observed for a tag, in the order the tag is graded:
/// no signature block, a non-SSH block, `git verify-tag`, then the delegated
/// signature check. `trusted_keys` is called only for a failed check.
#[must_use]
#[implements("FR-036-AC-17", "FR-036-AC-19")]
pub fn classify_tag(
    observation: &TagObservation,
    trusted_keys: impl FnOnce() -> TrustedKeys,
) -> Verdict {
    let verdict = classify_ssh_tag(observation, trusted_keys);
    match observation {
        TagObservation::Signature { format, .. } => {
            verdict.with_signature_kind(format.signature_kind())
        }
        TagObservation::Lightweight | TagObservation::NoSignature => verdict,
    }
}

fn classify_ssh_tag(
    observation: &TagObservation,
    trusted_keys: impl FnOnce() -> TrustedKeys,
) -> Verdict {
    let kind = TargetKind::Tag;
    match observation {
        TagObservation::Lightweight => Verdict {
            reason: Some(Reason::LightweightTag),
            ..Verdict::plain(kind, Status::Unsigned)
        },
        TagObservation::NoSignature => Verdict::plain(kind, Status::Unsigned),
        TagObservation::Signature {
            format: SignatureFormat::Other,
            ..
        } => Verdict::unverifiable(kind, Reason::UnsupportedSignatureFormat),
        // A CMS object is classified by `classify_gitsign`, never by git.
        TagObservation::Signature {
            format: SignatureFormat::Cms,
            ..
        } => Verdict::unverifiable(kind, Reason::UnrecognizedOutput),
        TagObservation::Signature {
            verify_accepted: true,
            principal,
            ..
        } => match principal {
            PrincipalLookup::Found(name) => Verdict::signed(
                kind,
                Status::SignedValid,
                Signer::mapped(SignerSource::AllowedSigners, name.clone()),
            ),
            PrincipalLookup::NotStarted => Verdict::unverifiable(kind, Reason::SshKeygenNotStarted),
            PrincipalLookup::NotRun | PrincipalLookup::Rejected => {
                Verdict::unverifiable(kind, Reason::UnrecognizedOutput)
            }
        },
        TagObservation::Signature { check, .. } => match check {
            Some(SshCheck::Accepted) => Verdict::signed(
                kind,
                Status::SignedUntrusted,
                Signer::unmapped(SignerSource::AllowedSigners),
            ),
            Some(SshCheck::Rejected) => {
                failed_check(Verdict::plain(kind, Status::SignedBad), trusted_keys())
            }
            Some(SshCheck::NotStarted) => Verdict::unverifiable(kind, Reason::SshKeygenNotStarted),
            None => Verdict::unverifiable(kind, Reason::UnrecognizedOutput),
        },
    }
}

/// A tag object split at its signature block header line.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SplitTag<'a> {
    /// The tag object with the signature block removed.
    pub payload: &'a [u8],
    /// The signature block, starting at its header line.
    pub signature: &'a [u8],
    /// Format named by the header line.
    pub format: SignatureFormat,
}

/// Splits a tag object at its signature block header line.
///
/// Git reads the last line that starts with a header of any format as the start
/// of the signature, so earlier message text that looks like a header stays in
/// the payload.
/// Returns `None` for an object with no signature block of any format.
#[must_use]
pub fn split_tag_object(object: &[u8]) -> Option<SplitTag<'_>> {
    let mut found = None;
    let mut start = 0;
    while start < object.len() {
        let rest = &object[start..];
        if let Some(format) = header_format(rest) {
            found = Some((start, format));
        }
        start += rest
            .iter()
            .position(|b| *b == b'\n')
            .map_or(rest.len(), |n| n + 1);
    }
    found.map(|(start, format)| SplitTag {
        payload: &object[..start],
        signature: &object[start..],
        format,
    })
}

/// Format of the signature headers of a commit object.
///
/// Git verifies one of the `gpgsig` headers depending on the repository's hash
/// algorithm, so the commit counts as SSH-signed (or CMS-signed) only when every
/// signature header is of that one format; a mix is [`SignatureFormat::Other`].
#[must_use]
pub fn commit_signature_format(object: &[u8]) -> Option<SignatureFormat> {
    let mut found: Option<SignatureFormat> = None;
    for line in object.split(|b| *b == b'\n') {
        if line.is_empty() {
            break;
        }
        let value = line
            .strip_prefix(b"gpgsig ")
            .or_else(|| line.strip_prefix(b"gpgsig-sha256 "));
        if let Some(value) = value {
            let format = header_format(value).unwrap_or(SignatureFormat::Other);
            if format == SignatureFormat::Other || found.is_some_and(|seen| seen != format) {
                return Some(SignatureFormat::Other);
            }
            found = Some(format);
        }
    }
    found
}

/// Format named by a line that starts with a signature header, as git's own
/// signature split reads it: the header is a prefix, not the whole line.
fn header_format(line: &[u8]) -> Option<SignatureFormat> {
    let is_header = |header: &[u8]| line.starts_with(header);
    if is_header(SSH_BEGIN) {
        Some(SignatureFormat::Ssh)
    } else if is_header(CMS_BEGIN) {
        Some(SignatureFormat::Cms)
    } else if OTHER_BEGIN.iter().any(|header| is_header(header)) {
        Some(SignatureFormat::Other)
    } else {
        None
    }
}

/// Whether the output of `git config --get-regexp .*` holds a `gitsign.` key,
/// or a key that `gitsign` might read as one.
///
/// `gitsign` reads that output line by line and takes the text before the first
/// space of each line as a key, so a value that holds a newline can inject a
/// key. It compares the `gitsign.` prefix with Unicode simple case folding, so
/// `gitſign.` (long s) and a Kelvin sign fold to ASCII letters. This does not
/// implement that folding: it fails closed and counts a line whose key, up to
/// its first `.`, holds a non-ASCII byte, besides the ASCII case-insensitive
/// `gitsign.` prefix.
#[must_use]
pub fn config_sets_gitsign_key(output: &[u8]) -> bool {
    const PREFIX: &[u8] = b"gitsign.";
    output.split(|b| *b == b'\n').any(|line| {
        let key = line.split(|b| *b == b' ').next().unwrap_or_default();
        let section = key.split(|b| *b == b'.').next().unwrap_or_default();
        !section.is_ascii()
            || (key.len() >= PREFIX.len() && key[..PREFIX.len()].eq_ignore_ascii_case(PREFIX))
    })
}

/// Classifies a CMS-signed object by delegating to `gitsign` through `run`.
///
/// `run` performs one [`Probe`] and reports only what was observed; the
/// classifier asks for at most four, each only when the earlier exit statuses
/// require it, and reads nothing but exit statuses. Without a `trust` no probe
/// runs and the object is never valid. With `repository_sets_key`, the
/// repository could choose the roots that verify it, so no probe runs. The
/// person of an accepted identity comes only from the trust's registry.
#[must_use]
pub fn classify_gitsign(
    kind: TargetKind,
    trust: Option<&GitsignTrust>,
    repository_sets_key: bool,
    mut run: impl FnMut(Probe) -> Run,
) -> Verdict {
    let verdict = |reason| Verdict::unverifiable(kind, reason);
    let Some(trust) = trust else {
        return verdict(Reason::GitsignIdentityMissing)
            .with_signature_kind(Some(SignatureKind::Gitsign));
    };
    let outcome = if repository_sets_key {
        Err(Reason::GitsignRepositoryConfig)
    } else {
        probe_gitsign(kind, trust, &mut run)
    };
    outcome
        .unwrap_or_else(verdict)
        .with_signature_kind(Some(SignatureKind::Gitsign))
}

/// Classify an in-process CMS verification after the caller has authenticated
/// the exact signed attributes, Rekor proof, certificate and receiver policy.
///
/// This constructor keeps the established domain result shape while avoiding
/// an external `gitsign` probe in the offline adapter.
#[implements("FR-102-AC-5")]
#[must_use]
pub fn classify_verified_gitsign(kind: TargetKind, trust: &GitsignTrust) -> Verdict {
    let identity = &trust.identity;
    let signer = trust
        .registry
        .principal(
            &identity.certificate_identity,
            &identity.certificate_oidc_issuer,
        )
        .map_or_else(
            || Signer::unmapped(SignerSource::GitsignRegistry),
            |principal| Signer::mapped(SignerSource::GitsignRegistry, principal.to_owned()),
        );
    Verdict {
        certificate: Some(Certificate {
            identity: identity.certificate_identity.clone(),
            oidc_issuer: identity.certificate_oidc_issuer.clone(),
        }),
        ..Verdict::signed(kind, Status::SignedValid, signer)
    }
    .with_signature_kind(Some(SignatureKind::Gitsign))
}

fn probe_gitsign(
    kind: TargetKind,
    trust: &GitsignTrust,
    run: &mut impl FnMut(Probe) -> Run,
) -> Result<Verdict, Reason> {
    let mut accepted = |probe| match run(probe) {
        Run::Exit(0) => Ok(true),
        Run::Exit(1) => Ok(false),
        Run::Exit(_) | Run::Signaled => Err(Reason::GitsignVerificationFailed),
        Run::NotStarted => Err(Reason::GitsignNotStarted),
        Run::TimedOut => Err(Reason::Timeout),
        Run::CutShort => Err(Reason::OutputExceeded),
        Run::Unobserved => Err(Reason::UnrecognizedOutput),
        Run::SnapshotChanged => Err(Reason::SnapshotRefChanged),
    };
    let identity = &trust.identity;
    if accepted(Probe::Exact)? {
        let signer = trust
            .registry
            .principal(
                &identity.certificate_identity,
                &identity.certificate_oidc_issuer,
            )
            .map_or_else(
                || Signer::unmapped(SignerSource::GitsignRegistry),
                |principal| Signer::mapped(SignerSource::GitsignRegistry, principal.to_owned()),
            );
        return Ok(Verdict {
            certificate: Some(Certificate {
                identity: identity.certificate_identity.clone(),
                oidc_issuer: identity.certificate_oidc_issuer.clone(),
            }),
            ..Verdict::signed(kind, Status::SignedValid, signer)
        });
    }
    if !accepted(Probe::AnyIdentityAnyIssuer)? {
        return Err(Reason::GitsignVerificationFailed);
    }
    let mismatch = if accepted(Probe::ExactIdentityAnyIssuer)? {
        Mismatch::Issuer
    } else if accepted(Probe::AnyIdentityExactIssuer)? {
        Mismatch::Identity
    } else {
        Mismatch::IdentityAndIssuer
    };
    Ok(Verdict {
        mismatch: Some(mismatch),
        ..Verdict::signed(
            kind,
            Status::SignedUntrusted,
            Signer::unmapped(SignerSource::GitsignRegistry),
        )
    })
}

/// The message of a commit or tag object: everything after its header block.
///
/// Git ends the headers at the first blank line, and a signature header
/// continues on lines that start with a space, so the first `\n\n` is the end.
#[must_use]
pub fn object_message(object: &[u8]) -> &[u8] {
    object
        .windows(2)
        .position(|pair| pair == b"\n\n")
        .map_or(&[], |at| &object[at + 2..])
}

/// Latest accepted tagger time in seconds since the epoch, 9999-12-31T23:59:59Z.
const MAX_TAGGER_EPOCH: u64 = 253_402_300_799;

/// A signing time in UTC (`YYYY-MM-DDTHH:MM:SSZ`) that [`tagger_signed_at`]
/// read from a tagger line. Only that parser builds one.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(transparent)]
pub struct SignedAt(String);

impl SignedAt {
    /// The instant as `YYYY-MM-DDTHH:MM:SSZ`.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The time the tag's tagger line claims, as a UTC instant
/// (`YYYY-MM-DDTHH:MM:SSZ`), read from the header block of a tag object.
///
/// The tagger line is `tagger <name> <email> <epoch> <zone>`. The epoch counts
/// seconds since 1970-01-01T00:00:00Z whatever the zone, so the instant is the
/// epoch formatted in UTC and the zone only records the signer's local offset.
/// Only the header block is read (never message text), the object must have
/// exactly one `tagger` header, the epoch must be 1 to 12 ASCII digits no later
/// than year 9999, and the zone must be a sign and four digits with minutes
/// below 60. Anything else yields `None`, and no time is guessed.
///
/// The tagger line is part of the payload the signature covers, so a validly
/// signed tag cannot have it altered; it is still the signer's own claim.
#[must_use]
pub fn tagger_signed_at(tag_payload: &[u8]) -> Option<SignedAt> {
    let headers = tag_payload
        .windows(2)
        .position(|pair| pair == b"\n\n")
        .map_or(tag_payload, |at| &tag_payload[..at]);
    let mut taggers = headers
        .split(|b| *b == b'\n')
        .filter_map(|line| line.strip_prefix(b"tagger "));
    let line = taggers.next()?;
    if taggers.next().is_some() {
        return None;
    }
    let after_email = &line[line.iter().rposition(|b| *b == b'>')? + 1..];
    let text = std::str::from_utf8(after_email).ok()?;
    let mut fields = text.strip_prefix(' ')?.split(' ');
    let (epoch, zone) = (fields.next()?, fields.next()?);
    if fields.next().is_some() {
        return None;
    }
    let zone = zone.as_bytes();
    let zone_ok = zone.len() == 5
        && matches!(zone[0], b'+' | b'-')
        && zone[1..].iter().all(u8::is_ascii_digit)
        && zone[3] < b'6';
    let epoch_ok = (1..=12).contains(&epoch.len()) && epoch.bytes().all(|b| b.is_ascii_digit());
    if !zone_ok || !epoch_ok {
        return None;
    }
    let seconds: u64 = epoch.parse().ok().filter(|s| *s <= MAX_TAGGER_EPOCH)?;
    Some(SignedAt(format_utc(seconds)))
}

/// Formats seconds since the epoch as `YYYY-MM-DDTHH:MM:SSZ` (proleptic
/// Gregorian calendar, years 1970 to 9999).
pub(crate) fn format_utc(seconds: u64) -> String {
    let (days, rest) = (seconds / 86_400, seconds % 86_400);
    // Days since 1970-01-01 to a civil date, counting years from 1 March.
    let shifted = days + 719_468;
    let era = shifted / 146_097;
    let day_of_era = shifted % 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + u64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest / 3_600,
        rest % 3_600 / 60,
        rest % 60
    )
}

/// Reads the `Signed-off-meaning:` trailers from the output of
/// `git interpret-trailers --parse`, which prints one `token: value` line per
/// trailer of the message's trailer block.
#[must_use]
pub fn signed_off_meaning(parsed_trailers: &str) -> SignedOffMeaning {
    let values = trailer_values(parsed_trailers, MEANING_TOKEN);
    SignedOffMeaning {
        presence: if values.is_empty() {
            Presence::Missing
        } else {
            Presence::Present
        },
        values,
    }
}

/// Every value of the trailers named `token` in the output of
/// `git interpret-trailers --parse`, in order.
///
/// That output is one unfolded `token: value` line per trailer. The token
/// matches ASCII case-insensitively and exactly, and the value is trimmed of
/// ASCII whitespace only, as git trims it.
#[must_use]
pub fn trailer_values(parsed_trailers: &str, token: &str) -> Vec<String> {
    const SPACE: [char; 6] = [' ', '\t', '\n', '\r', '\x0b', '\x0c'];
    parsed_trailers
        .lines()
        .filter_map(|line| line.split_once(':'))
        .filter(|(name, _)| name.eq_ignore_ascii_case(token))
        .map(|(_, value)| value.trim_matches(SPACE).to_owned())
        .collect()
}

/// Whether `revision` is a plain revision name: not empty, at most
/// [`MAX_REVISION_BYTES`] bytes, not option-like, and free of whitespace and
/// control characters.
#[must_use]
pub fn is_plain_revision(revision: &str) -> bool {
    !revision.is_empty()
        && revision.len() <= MAX_REVISION_BYTES
        && !revision.starts_with('-')
        && !revision
            .chars()
            .any(|c| c.is_control() || c.is_whitespace())
}

#[cfg(test)]
mod offline_tests {
    use super::{
        GitsignIdentity, GitsignTrust, IdentityRegistry, RegistryEntry, Status, TargetKind,
        classify_verified_gitsign,
    };
    use ix_trace_rs::trace;

    #[test]
    #[trace("FR-102-AC-5")]
    fn tc_offline_verified_gitsign_preserves_domain_certificate_and_principal() {
        let identity = GitsignIdentity::new(
            "https://github.com/fictional/repo/.github/workflows/release.yml@refs/tags/v1".into(),
            "https://token.actions.githubusercontent.com".into(),
        )
        .expect("valid receiver identity");
        let registry = IdentityRegistry::new(vec![
            RegistryEntry::new(
                identity.certificate_identity().to_owned(),
                identity.certificate_oidc_issuer().to_owned(),
                "Example Reviewer".into(),
            )
            .expect("valid receiver principal mapping"),
        ])
        .expect("unique receiver registry entry");
        let trust = GitsignTrust::new(identity, registry);

        let verdict = classify_verified_gitsign(TargetKind::Tag, &trust);

        assert_eq!(verdict.status, Status::SignedValid);
        assert_eq!(
            verdict
                .signer
                .as_ref()
                .and_then(|signer| signer.principal.as_deref()),
            Some("Example Reviewer")
        );
        assert_eq!(
            verdict
                .certificate
                .as_ref()
                .map(|certificate| certificate.oidc_issuer.as_str()),
            Some("https://token.actions.githubusercontent.com")
        );
    }
}
