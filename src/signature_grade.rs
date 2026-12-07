// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Grading of a verified signature set under the receiver's verifier policy
//! (FR-097).
//!
//! The module is pure: it reads no clock, file or process and parses no key,
//! signature or certificate. The caller gives it what the verifying programs
//! reported, the captured enrollment and policy, and the evaluation instant.
//! Key types, tiers, rule checks, the cut-over step and the strength judgment
//! are the shared definitions of `ix-signet`; the policy file format, the
//! approval kinds and the identity steps of the grade machine are defined here.

use std::collections::BTreeMap;
use std::fmt;
use std::marker::PhantomData;

use ix_signet::authenticator::{AuthenticatorEnrollment, AuthenticatorEnrollmentEntry};
use ix_signet::grading::{
    AlgorithmRule, StrengthInput, StrengthOutcome, VerifierPolicy as SharedPolicy,
};
use ix_signet::keys::{KeyRole, KeyType, Tier};
use ix_signet::openssh::VerifyRecord;
use ix_trace_rs::implements;
use serde::de::value::MapAccessDeserializer;
use serde::de::{MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};

use crate::signature_verify::{Reason, SignatureKind, TargetKind, format_utc};

/// Protocol value of a verifier policy file.
pub const VERIFIER_POLICY_PROTOCOL: &str = "engineering-assurance.verifier-policy/v1";

/// Most bytes a verifier policy file may have: the shared bound.
pub const MAX_POLICY_BYTES: usize = SharedPolicy::MAX_BYTES;

/// What a verified signature is being used to accept.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalKind {
    /// Approval of one change-assurance record.
    ChangeApproval,
    /// The signed release tag.
    Release,
    /// A signed proof-integrity checkpoint tag.
    ProofCheckpoint,
    /// The signed commit of a feature risk rating.
    RiskRating,
}

/// A status grading puts in place of `signed_valid`. None of them accepts,
/// approves, releases, verifies or rates anything.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SignatureGrade {
    /// The second signature is malformed, rejected or made by the primary key.
    SecondSignatureBad,
    /// A key signed with another key type than its enrollment records.
    KeyTypeMismatch,
    /// A key signed for another principal or in another role than enrolled.
    RoleMismatch,
    /// The principal has an enrolled companion and the tag has no second
    /// signature.
    SecondSignatureMissing,
    /// The rule does not accept the key type of a valid signature.
    WeakAlgorithm,
    /// The set tier is below the rule's minimum.
    BelowPolicy,
    /// Post-quantum is required at the instant and absent.
    PostQuantumMissing,
}

impl SignatureGrade {
    /// Every grade, in the order of the grade machine.
    pub const ALL: [Self; 7] = [
        Self::SecondSignatureBad,
        Self::KeyTypeMismatch,
        Self::RoleMismatch,
        Self::SecondSignatureMissing,
        Self::WeakAlgorithm,
        Self::BelowPolicy,
        Self::PostQuantumMissing,
    ];

    /// The status name a result carries.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SecondSignatureBad => "second_signature_bad",
            Self::KeyTypeMismatch => "key_type_mismatch",
            Self::RoleMismatch => "role_mismatch",
            Self::SecondSignatureMissing => "second_signature_missing",
            Self::WeakAlgorithm => "weak_algorithm",
            Self::BelowPolicy => "below_policy",
            Self::PostQuantumMissing => "post_quantum_missing",
        }
    }
}

/// Reads `T` only from a JSON object, never from the array form that derived
/// structs also accept.
fn object_only<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    struct ObjectVisitor<T>(PhantomData<T>);

    impl<'de, T: Deserialize<'de>> Visitor<'de> for ObjectVisitor<T> {
        type Value = T;

        fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            formatter.write_str("an object")
        }

        fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<T, A::Error> {
            T::deserialize(MapAccessDeserializer::new(map))
        }
    }

    deserializer.deserialize_map(ObjectVisitor(PhantomData))
}

/// A string member that may be left out but is never `null`.
fn present_string<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    String::deserialize(deserializer).map(Some)
}

/// An [`AlgorithmRule`] written as an object.
#[derive(Deserialize)]
struct RuleObject(#[serde(deserialize_with = "object_only")] AlgorithmRule);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct KindRuleWire {
    kind: ApprovalKind,
    rule: RuleObject,
}

#[derive(Deserialize)]
struct KindRuleObject(#[serde(deserialize_with = "object_only")] KindRuleWire);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PolicyWire {
    protocol: String,
    default_rule: RuleObject,
    #[serde(default)]
    kind_rules: Vec<KindRuleObject>,
    #[serde(default, deserialize_with = "present_string")]
    cut_over: Option<String>,
}

/// Unix seconds of a `YYYY-MM-DDTHH:MM:SSZ` instant of the years 1970 to 9999;
/// `None` for any other text, including a date the calendar does not have.
fn parse_utc(text: &str) -> Option<u64> {
    let bytes = text.as_bytes();
    if bytes.len() != 20 {
        return None;
    }
    let number = |range: std::ops::Range<usize>| {
        bytes[range].iter().try_fold(0_u64, |value, byte| {
            byte.is_ascii_digit()
                .then(|| value * 10 + u64::from(byte - b'0'))
        })
    };
    let (year, month, day) = (number(0..4)?, number(5..7)?, number(8..10)?);
    let (hour, minute, second) = (number(11..13)?, number(14..16)?, number(17..19)?);
    if year < 1970 || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    // A civil date to days since 1970-01-01, counting years from 1 March.
    let shifted = year - u64::from(month <= 2);
    let year_of_era = shifted % 400;
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = shifted / 400 * 146_097 + day_of_era - 719_468;
    let seconds = days * 86_400 + hour * 3_600 + minute * 60 + second;
    // Writing the instant back refuses every out-of-range field and separator.
    (format_utc(seconds) == text).then_some(seconds)
}

/// A decoded verifier policy file that has not been checked yet. Decoding it
/// refuses unknown and repeated members and every rule the shared checks
/// refuse; [`VerifierPolicy::try_from_document`] applies the rest.
#[derive(Deserialize)]
pub struct PolicyDocument(#[serde(deserialize_with = "object_only")] PolicyWire);

/// The rule a verifier policy file breaks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PolicyRefusal {
    /// Another protocol value.
    Protocol,
    /// Two kind rules for one kind.
    RepeatedKind,
    /// A rule accepts `mldsa87_p384`, which no OpenSSH that EA runs verifies.
    UnverifiableKeyType,
    /// A cut-over that is not a UTC instant of the years 1970 to 9999.
    CutOver,
    /// A cut-over in a policy that requires post-quantum nowhere.
    CutOverWithoutPostQuantum,
}

/// Where the policy of a run came from.
#[derive(Clone, Debug, Eq, PartialEq)]
enum PolicySource {
    BuiltIn,
    File { sha256: String },
}

/// The receiver's verifier policy.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VerifierPolicy {
    default_rule: AlgorithmRule,
    kind_rules: BTreeMap<ApprovalKind, AlgorithmRule>,
    cut_over: Option<u64>,
    source: PolicySource,
}

impl VerifierPolicy {
    /// The policy that applies when there is no policy file: the shared
    /// built-in default rule, no kind rules and no cut-over.
    #[implements("FR-097-AC-1", "FR-097-AC-19")]
    #[must_use]
    pub fn built_in() -> Self {
        Self {
            default_rule: SharedPolicy::built_in()
                .rule_in_force(None, 0)
                .in_force
                .rule()
                .clone(),
            kind_rules: BTreeMap::new(),
            cut_over: None,
            source: PolicySource::BuiltIn,
        }
    }

    /// Checks a decoded policy file. `sha256` is the digest of its exact bytes.
    ///
    /// # Errors
    ///
    /// Returns the first rule the document breaks.
    #[implements("FR-097-AC-2")]
    pub fn try_from_document(
        document: PolicyDocument,
        sha256: String,
    ) -> Result<Self, PolicyRefusal> {
        let wire = document.0;
        if wire.protocol != VERIFIER_POLICY_PROTOCOL {
            return Err(PolicyRefusal::Protocol);
        }
        let default_rule = wire.default_rule.0;
        let mut kind_rules = BTreeMap::new();
        for KindRuleObject(entry) in wire.kind_rules {
            if kind_rules.insert(entry.kind, entry.rule.0).is_some() {
                return Err(PolicyRefusal::RepeatedKind);
            }
        }
        let rules = || std::iter::once(&default_rule).chain(kind_rules.values());
        if rules().any(|rule| rule.accepted_key_types().contains(&KeyType::Mldsa87P384)) {
            return Err(PolicyRefusal::UnverifiableKeyType);
        }
        let cut_over = match wire.cut_over {
            None => None,
            Some(text) => {
                let instant = parse_utc(&text).ok_or(PolicyRefusal::CutOver)?;
                if !rules().any(AlgorithmRule::require_post_quantum) {
                    return Err(PolicyRefusal::CutOverWithoutPostQuantum);
                }
                Some(instant)
            }
        };
        Ok(Self {
            default_rule,
            kind_rules,
            cut_over,
            source: PolicySource::File { sha256 },
        })
    }

    /// The kind rule for `kind` when there is one, else the default rule.
    #[implements("FR-097-AC-4", "FR-097-AC-17")]
    fn rule_for(&self, kind: Option<ApprovalKind>) -> (RuleName, &AlgorithmRule) {
        let replacing = kind.and_then(|kind| Some((kind, self.kind_rules.get(&kind)?)));
        match (replacing, &self.source) {
            (Some((kind, rule)), _) => (RuleName::Kind(kind), rule),
            (None, PolicySource::BuiltIn) => (RuleName::BuiltInDefault, &self.default_rule),
            (None, PolicySource::File { .. }) => (RuleName::ConfiguredDefault, &self.default_rule),
        }
    }
}

/// Which rule of the policy applied.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleName {
    /// The default rule of the built-in policy.
    BuiltInDefault,
    /// The default rule of the policy file.
    ConfiguredDefault,
    /// The kind rule of this kind, written as the kind.
    #[serde(untagged)]
    Kind(ApprovalKind),
}

/// Whether the policy was built in or read from a file.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PolicyOrigin {
    /// No policy file was present.
    BuiltIn,
    /// A policy file.
    File,
}

/// Where the evaluation instant came from.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InstantSource {
    /// The verifying host's clock.
    HostClock,
    /// The verified log time of a gitsign tag.
    TransparencyLog,
}

/// The instant compared with the cut-over. It is not a signing time.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EvaluationInstant {
    /// Unix seconds.
    pub seconds: u64,
    /// Where they came from.
    pub source: InstantSource,
}

/// The key one success record of a verifying run names.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SshRecord {
    /// Key type the record names.
    pub key_type: KeyType,
    /// Canonical SHA256 fingerprint the record names.
    pub fingerprint: String,
}

impl SshRecord {
    /// The key the one success record of a principal-bound verify run for
    /// `namespace` names; `None` when `output` holds no such record or more
    /// than one. The caller establishes that the run succeeded.
    #[implements("FR-097-AC-14")]
    #[must_use]
    pub fn from_success_output(output: &[u8], principal: &str, namespace: &str) -> Option<Self> {
        let record = VerifyRecord::parse(output, principal, namespace)?;
        Some(Self {
            key_type: *record.key_type().get(),
            fingerprint: record.fingerprint().get().clone(),
        })
    }
}

/// The accepted commit or tag signature.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Primary {
    /// An SSH signature; `None` when its run printed no single success record.
    Ssh(Option<SshRecord>),
    /// A gitsign signature, whose tier is fixed.
    Gitsign,
}

/// What is known about the second signature of an annotated tag (FR-098).
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SecondEvidence {
    /// No carrier, or a commit.
    Absent,
    /// A carrier that breaks the format rules.
    Malformed,
    /// A carrier that no completed check decided, with the reason.
    Unchecked(Reason),
    /// The verifier rejected the signature.
    Rejected,
    /// The verifier accepted the signature by this key.
    Verified(SshRecord),
}

/// The observations grading starts from: a signature already classified
/// `signed_valid` with a mapped signer.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GradeInput<'a> {
    /// What was signed.
    pub target: TargetKind,
    /// The mapped principal.
    pub principal: &'a str,
    /// The commit or tag signature.
    pub primary: Primary,
    /// The second signature; ignored for a commit.
    pub second: SecondEvidence,
    /// The captured enrollment.
    pub enrollment: Option<&'a AuthenticatorEnrollment>,
}

/// State of the second signature as reported.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SecondState {
    /// No carrier, or a commit.
    Absent,
    /// A different key's signature was accepted.
    Verified,
    /// Malformed, rejected or made by the primary key.
    Bad,
    /// A carrier that no check decided.
    Unverifiable,
}

/// A status as `status_after_cut_over` names it.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GradedStatus {
    /// Every check passed.
    SignedValid,
    /// No grade could be reached.
    Unverifiable,
    /// A grade, written as its own name.
    #[serde(untagged)]
    Grade(SignatureGrade),
}

/// Which signature of the set an entry describes.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SignatureRole {
    /// The commit or tag signature.
    Primary,
    /// The second signature.
    Second,
}

/// One signature of a graded set.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct GradedSignature {
    /// Which signature.
    pub role: SignatureRole,
    /// Which verifier it belongs to.
    pub signature_kind: SignatureKind,
    /// The verifying program accepted it for the signer's principal.
    pub valid: bool,
    /// Key type of the success record.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key_type: Option<KeyType>,
    /// Fingerprint of the same record.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key_fingerprint: Option<String>,
    /// Strength tier of a valid signature.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tier: Option<Tier>,
    /// Whether the rule in force lists the key type; never for gitsign.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub type_accepted: Option<bool>,
    /// Role of the enrollment entry for the fingerprint.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enrolled_role: Option<KeyRole>,
    /// Key type of that entry.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enrolled_key_type: Option<KeyType>,
    /// Principal of that entry.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enrolled_principal: Option<String>,
    /// On the second signature, the companion enrolled for the principal.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enrolled_companion_fingerprint: Option<String>,
}

/// The `grading` member of a verdict.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct SignatureGrading {
    /// The approval kind the command named.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<ApprovalKind>,
    /// Which rule applied.
    pub rule: RuleName,
    /// Built in or from a file.
    pub policy_source: PolicyOrigin,
    /// Digest of the captured policy bytes; for a file only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub policy_sha256: Option<String>,
    /// The evaluation instant in UTC.
    pub evaluated_at: String,
    /// Where it came from.
    pub evaluated_at_source: InstantSource,
    /// Whether a cut-over postponed the post-quantum requirement.
    pub post_quantum_deferred: bool,
    /// The status with the requirement applied; when deferred only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status_after_cut_over: Option<GradedStatus>,
    /// Highest tier among the valid signatures.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tier: Option<Tier>,
    /// State of the second signature.
    pub second_signature: SecondState,
    /// The primary, then the second signature when a check read one.
    pub signatures: Vec<GradedSignature>,
}

/// What the grade machine reached.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GradeOutcome {
    /// Every check passed: the only outcome a consumer may accept.
    SignedValid,
    /// A status in place of `signed_valid`.
    Grade(SignatureGrade),
    /// No grade could be reached.
    Unverifiable(Reason),
}

impl GradeOutcome {
    const fn status(self) -> GradedStatus {
        match self {
            Self::SignedValid => GradedStatus::SignedValid,
            Self::Grade(grade) => GradedStatus::Grade(grade),
            Self::Unverifiable(_) => GradedStatus::Unverifiable,
        }
    }
}

/// The outcome of grading and what it rests on.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Graded {
    /// The status reached.
    pub outcome: GradeOutcome,
    /// The `grading` member.
    pub grading: SignatureGrading,
}

/// A signature of the set with what the enrollment says about its key.
struct Member<'a> {
    role: SignatureRole,
    valid: bool,
    record: Option<&'a SshRecord>,
    entry: Option<&'a AuthenticatorEnrollmentEntry>,
    strength: Option<StrengthInput>,
}

impl<'a> Member<'a> {
    fn ssh(
        role: SignatureRole,
        valid: bool,
        record: Option<&'a SshRecord>,
        enrollment: Option<&'a AuthenticatorEnrollment>,
    ) -> Self {
        let entry = record.and_then(|record| {
            enrollment?
                .entries
                .iter()
                .find(|entry| entry.key_fingerprint == record.fingerprint)
        });
        let strength = record
            .filter(|_| valid)
            .map(|record| StrengthInput::Ssh(record.key_type));
        Self {
            role,
            valid,
            record,
            entry,
            strength,
        }
    }
}

/// Grades one signature set by the steps of the grade machine, in order: the
/// primary's key type, the second signature, the enrolled key types and roles,
/// the completeness of the set and the rule in force. It reads no clock.
#[implements(
    "FR-097-AC-5",
    "FR-097-AC-6",
    "FR-097-AC-7",
    "FR-097-AC-8",
    "FR-097-AC-9",
    "FR-097-AC-10",
    "FR-097-AC-11",
    "FR-097-AC-12",
    "FR-097-AC-14"
)]
#[must_use]
pub fn grade_signatures(
    input: &GradeInput<'_>,
    policy: &VerifierPolicy,
    kind: Option<ApprovalKind>,
    instant: EvaluationInstant,
) -> Graded {
    let (rule_name, rule) = policy.rule_for(kind);
    let in_force = rule.in_force(policy.cut_over, instant.seconds);
    let second = match input.target {
        TargetKind::Commit => &SecondEvidence::Absent,
        TargetKind::Tag => &input.second,
    };

    let primary = match &input.primary {
        Primary::Ssh(record) => Member::ssh(
            SignatureRole::Primary,
            true,
            record.as_ref(),
            input.enrollment,
        ),
        Primary::Gitsign => Member {
            role: SignatureRole::Primary,
            valid: true,
            record: None,
            entry: None,
            strength: Some(StrengthInput::FixedTier(Tier::Classical256)),
        },
    };
    let unobserved = matches!(input.primary, Primary::Ssh(None));

    let (second_state, second_member, second_outcome) =
        second_signature(second, &primary, unobserved, input.enrollment);

    let companion = input.enrollment.and_then(|enrollment| {
        enrollment
            .entries
            .iter()
            .find(|entry| entry.role == KeyRole::Companion && entry.principal == input.principal)
    });
    let primary_tier = primary.strength.map(tier_of);
    let members: Vec<Member<'_>> = std::iter::once(primary).chain(second_member).collect();
    let strengths: Vec<StrengthInput> = members
        .iter()
        .filter(|member| member.valid)
        .filter(|member| {
            member.role == SignatureRole::Primary
                // A second signature by the primary key adds nothing to the set.
                || (second_state == SecondState::Verified
                    && enters_judgment(member, primary_tier, rule, companion))
        })
        .filter_map(|member| member.strength)
        .collect();
    let strength = in_force.judge(&strengths);

    let early = if unobserved {
        Some(GradeOutcome::Unverifiable(Reason::KeyTypeUnobserved))
    } else {
        second_outcome
            .or_else(|| enrollment_outcome(&members, input.principal, companion))
            .or_else(|| {
                (companion.is_some()
                    && input.target == TargetKind::Tag
                    && *second == SecondEvidence::Absent)
                    .then_some(GradeOutcome::Grade(SignatureGrade::SecondSignatureMissing))
            })
    };
    let outcome = early.unwrap_or_else(|| strength_outcome(strength.outcome));
    let status_after_cut_over = strength
        .outcome_after_cut_over
        .map(|after| early.unwrap_or_else(|| strength_outcome(after)).status());

    let signatures = members
        .iter()
        .map(|member| graded_signature(member, rule, &input.primary, companion))
        .collect();
    Graded {
        outcome,
        grading: SignatureGrading {
            kind,
            rule: rule_name,
            policy_source: match &policy.source {
                PolicySource::BuiltIn => PolicyOrigin::BuiltIn,
                PolicySource::File { .. } => PolicyOrigin::File,
            },
            policy_sha256: match &policy.source {
                PolicySource::BuiltIn => None,
                PolicySource::File { sha256 } => Some(sha256.clone()),
            },
            evaluated_at: format_utc(instant.seconds),
            evaluated_at_source: instant.source,
            post_quantum_deferred: in_force.post_quantum_deferred(),
            status_after_cut_over,
            tier: strength.tier,
            second_signature: second_state,
            signatures,
        },
    }
}

/// Whether a verified second signature enters the strength judgment. Under
/// every rule only the principal's enrolled companion raises the tier above the
/// primary's, so a key listed for many principals gives none of them more
/// strength. A key type the rule does not accept always enters, because that
/// can only refuse the set.
#[implements("FR-097-AC-21")]
fn enters_judgment(
    second: &Member<'_>,
    primary_tier: Option<Tier>,
    rule: &AlgorithmRule,
    companion: Option<&AuthenticatorEnrollmentEntry>,
) -> bool {
    let enrolled = second
        .record
        .zip(companion)
        .is_some_and(|(record, companion)| record.fingerprint == companion.key_fingerprint);
    let unaccepted = matches!(second.strength,
        Some(StrengthInput::Ssh(key_type)) if !rule.accepted_key_types().contains(&key_type));
    enrolled || unaccepted || second.strength.map(tier_of) <= primary_tier
}

/// The tier a signature brings to the judgment.
const fn tier_of(strength: StrengthInput) -> Tier {
    match strength {
        StrengthInput::Ssh(key_type) => key_type.tier(),
        StrengthInput::FixedTier(tier) => tier,
    }
}

/// The second signature: its state, the member it adds and any outcome it
/// decides by itself. An unobserved primary leaves a carrier unchecked.
fn second_signature<'a>(
    second: &'a SecondEvidence,
    primary: &Member<'_>,
    unobserved: bool,
    enrollment: Option<&'a AuthenticatorEnrollment>,
) -> (SecondState, Option<Member<'a>>, Option<GradeOutcome>) {
    let bad = Some(GradeOutcome::Grade(SignatureGrade::SecondSignatureBad));
    match second {
        _ if unobserved && *second != SecondEvidence::Absent => {
            (SecondState::Unverifiable, None, None)
        }
        SecondEvidence::Absent => (SecondState::Absent, None, None),
        SecondEvidence::Malformed => (SecondState::Bad, None, bad),
        SecondEvidence::Unchecked(reason) => (
            SecondState::Unverifiable,
            None,
            Some(GradeOutcome::Unverifiable(*reason)),
        ),
        SecondEvidence::Rejected => (
            SecondState::Bad,
            Some(Member::ssh(SignatureRole::Second, false, None, None)),
            bad,
        ),
        SecondEvidence::Verified(record) => {
            let member = Member::ssh(SignatureRole::Second, true, Some(record), enrollment);
            if primary
                .record
                .is_some_and(|primary| primary.fingerprint == record.fingerprint)
            {
                (SecondState::Bad, Some(member), bad)
            } else {
                (SecondState::Verified, Some(member), None)
            }
        }
    }
}

/// The key-type comparison, then the role comparison, over the valid members.
fn enrollment_outcome(
    members: &[Member<'_>],
    principal: &str,
    companion: Option<&AuthenticatorEnrollmentEntry>,
) -> Option<GradeOutcome> {
    let valid = || members.iter().filter(|member| member.valid);
    let type_mismatch = valid().any(|member| {
        matches!((member.record, member.entry), (Some(record), Some(entry))
            if record.key_type != entry.key_type)
    });
    if type_mismatch {
        return Some(GradeOutcome::Grade(SignatureGrade::KeyTypeMismatch));
    }
    let role_mismatch = valid().any(|member| {
        let wrong_entry = member.entry.is_some_and(|entry| {
            entry.principal != principal
                || entry.role
                    != match member.role {
                        SignatureRole::Primary => KeyRole::Primary,
                        SignatureRole::Second => KeyRole::Companion,
                    }
        });
        let not_the_companion = member.role == SignatureRole::Second
            && companion.is_some_and(|companion| {
                member
                    .record
                    .is_none_or(|record| record.fingerprint != companion.key_fingerprint)
            });
        wrong_entry || not_the_companion
    });
    role_mismatch.then_some(GradeOutcome::Grade(SignatureGrade::RoleMismatch))
}

const fn strength_outcome(outcome: StrengthOutcome) -> GradeOutcome {
    match outcome {
        StrengthOutcome::Met => GradeOutcome::SignedValid,
        StrengthOutcome::WeakAlgorithm => GradeOutcome::Grade(SignatureGrade::WeakAlgorithm),
        StrengthOutcome::BelowPolicy => GradeOutcome::Grade(SignatureGrade::BelowPolicy),
        StrengthOutcome::PostQuantumMissing => {
            GradeOutcome::Grade(SignatureGrade::PostQuantumMissing)
        }
    }
}

fn graded_signature(
    member: &Member<'_>,
    rule: &AlgorithmRule,
    primary: &Primary,
    companion: Option<&AuthenticatorEnrollmentEntry>,
) -> GradedSignature {
    let second = member.role == SignatureRole::Second;
    let signature_kind = if !second && *primary == Primary::Gitsign {
        SignatureKind::Gitsign
    } else {
        SignatureKind::Ssh
    };
    let key_type = member.record.map(|record| record.key_type);
    GradedSignature {
        role: member.role,
        signature_kind,
        valid: member.valid,
        key_type,
        key_fingerprint: member.record.map(|record| record.fingerprint.clone()),
        tier: member.strength.map(|strength| match strength {
            StrengthInput::Ssh(key_type) => key_type.tier(),
            StrengthInput::FixedTier(tier) => tier,
        }),
        type_accepted: key_type.map(|key_type| rule.accepted_key_types().contains(&key_type)),
        enrolled_role: member.entry.map(|entry| entry.role),
        enrolled_key_type: member.entry.map(|entry| entry.key_type),
        enrolled_principal: member.entry.map(|entry| entry.principal.clone()),
        enrolled_companion_fingerprint: companion
            .filter(|_| second)
            .map(|entry| entry.key_fingerprint.clone()),
    }
}
