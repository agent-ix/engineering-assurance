// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Closed wire contracts for frozen release assurance packages (FR-096).
//!
//! This pure module owns data shapes and local consistency checks. Signing,
//! filesystem access, report generation, producer interpretation, and trust
//! policy remain in their respective adapters.

use std::collections::{BTreeMap, BTreeSet};

use ix_trace_rs::implements;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use thiserror::Error;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

/// Evidence-set manifest protocol discriminator.
pub const EVIDENCE_SET_PROTOCOL: &str = "engineering-assurance.evidence-set/v1";
/// Software-subject protocol discriminator.
pub const SOFTWARE_SUBJECT_PROTOCOL: &str = "engineering-assurance.software-subject/v1";
/// Human-decision protocol discriminator.
pub const DECISION_PROTOCOL: &str = "engineering-assurance.decision/v1";
/// Final package-manifest protocol discriminator.
pub const PACKAGE_MANIFEST_PROTOCOL: &str = "engineering-assurance.package-manifest/v1";
/// Verification-receipt protocol discriminator.
pub const VERIFICATION_RECEIPT_PROTOCOL: &str = "engineering-assurance.verification-receipt/v1";

/// A lowercase SHA-256 digest encoded as exactly 64 hexadecimal characters.
#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Sha256Digest(String);

impl Sha256Digest {
    /// Parses the canonical lowercase hexadecimal representation.
    #[implements("FR-096-AC-2")]
    pub fn parse(value: String) -> Result<Self, ContractError> {
        if value.len() == 64
            && value
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        {
            Ok(Self(value))
        } else {
            Err(ContractError::new(ContractErrorCode::DigestInvalid))
        }
    }

    /// Returns the canonical lowercase hexadecimal digest.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for Sha256Digest {
    type Error = ContractError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::parse(value)
    }
}

impl From<Sha256Digest> for String {
    fn from(value: Sha256Digest) -> Self {
        value.0
    }
}

/// A named piece of software identified by its exact artifact digest.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SoftwareSubject {
    /// Must equal the software-subject protocol discriminator.
    pub protocol: String,
    /// Owned schema version, currently 1.
    pub schema_version: u32,
    /// Stable identifier within the evidence set.
    pub subject_id: String,
    /// Product or component name.
    pub name: String,
    /// Released version.
    pub version: String,
    /// Repository revision when known.
    pub source_revision: Option<String>,
    /// Exact released artifact name.
    pub artifact_name: String,
    /// SHA-256 of exact released artifact bytes.
    pub digest: Sha256Digest,
}

/// A reference to immutable retained bytes.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ContentReference {
    /// Stable identifier.
    pub id: String,
    /// Package-relative path or source URI.
    pub path: String,
    /// Digest of exact referenced bytes.
    pub digest: Sha256Digest,
}

/// Identity of a producer that created an evidence item.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ProducerIdentity {
    /// Stable producer identifier.
    pub producer_id: String,
    /// Producer name.
    pub name: String,
    /// Exact producer version.
    pub version: String,
    /// Invocation or workflow attempt identity.
    pub invocation_id: String,
}

/// One exact software subject referenced by an evidence item.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SubjectReference {
    /// Stable subject identifier declared in the frozen evidence set.
    pub subject_id: String,
    /// Exact subject digest addressed by the evidence item.
    pub digest: Sha256Digest,
}

/// One frozen evidence item and its production identity.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct EvidenceItem {
    /// Stable evidence identifier.
    pub evidence_id: String,
    /// Location of the retained original bytes.
    pub location: String,
    /// Digest of exact retained bytes.
    pub digest: Sha256Digest,
    /// Producer identity declared in the evidence set.
    pub producer_id: String,
    /// Software subject identifiers addressed by this evidence.
    pub subjects: Vec<SubjectReference>,
}

/// Immutable evidence and scope frozen before human decisions.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct EvidenceSetManifest {
    /// Must equal EVIDENCE_SET_PROTOCOL.
    pub protocol: String,
    /// Owned schema version, currently 1.
    pub version: u32,
    /// Stable evidence-set identity.
    pub evidence_set_id: String,
    /// Software subjects under assessment.
    pub subjects: Vec<SoftwareSubject>,
    /// Supplied intended-use and risk records, when applicable.
    pub intended_use: Option<ContentReference>,
    /// Verification scope and exclusions frozen before execution.
    pub scope: String,
    /// Required evidence population identifiers.
    pub required_population: Vec<String>,
    /// Evidence admitted to this frozen set.
    pub evidence: Vec<EvidenceItem>,
    /// Producers responsible for evidence items.
    pub producers: Vec<ProducerIdentity>,
    /// Captured policy and profile records.
    pub policies: Vec<ContentReference>,
    /// Creation time in RFC 3339 form.
    pub created_at: String,
}

/// Meaning of a named human decision.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DecisionKind {
    /// Review of frozen evidence.
    Review,
    /// Supplier authorization to release exact subjects.
    SupplierReleaseAuthorization,
    /// Customer acceptance for a stated intended use.
    CustomerIntendedUseAcceptance,
}

/// Explicit human decision stance.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DecisionOutcome {
    /// Accept the proposition stated by meaning.
    Accept,
    /// Reject the proposition stated by meaning.
    Reject,
}

/// An authenticated human decision bound to one frozen evidence set.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct HumanDecision {
    /// Must equal DECISION_PROTOCOL.
    pub protocol: String,
    /// Owned schema version, currently 1.
    pub version: u32,
    /// Stable decision identity.
    pub decision_id: String,
    /// Exact evidence-set digest covered.
    pub evidence_set_digest: Sha256Digest,
    /// Exact software subjects covered.
    pub subjects: Vec<SoftwareSubject>,
    /// Distinct human decision meaning.
    pub kind: DecisionKind,
    /// Explicit decision stance.
    pub outcome: DecisionOutcome,
    /// Authority under which the signer acts.
    pub authority: String,
    /// Human-readable meaning of the signature.
    pub meaning: String,
    /// Authenticated person's stable identity.
    pub signer_identity: String,
    /// Original signature bundle reference.
    pub signature: ContentReference,
    /// Decision time in RFC 3339 form.
    pub decided_at: String,
}

/// Purpose of one package member.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PackageMemberKind {
    /// Human-readable HTML report.
    HtmlReport,
    /// Machine-readable JSON report.
    JsonReport,
    /// Markdown report.
    MarkdownReport,
    /// Evidence or decision record.
    Evidence,
    /// A named person's review, supplier authorization, or customer acceptance.
    Decision,
    /// Exact released software archive; never rebuilt for packaging.
    SoftwareArchive,
    /// Captured policy or profile bytes.
    Policy,
    /// Original signed attestation bytes.
    Attestation,
    /// Original bundle bytes as received, without rewriting.
    OriginalBundle,
    /// Workflow summary.
    WorkflowSummary,
    /// Offline verification instructions.
    VerifyInstructions,
}

/// Event recorded in a package attempt history.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttemptKind {
    /// First verification attempt for a package lineage.
    Initial,
    /// Corrects an earlier attempt or package.
    Correction,
    /// Invalidates an earlier attempt or package.
    Invalidation,
    /// Withdraws an earlier attempt or package.
    Withdrawal,
    /// Supersedes an earlier attempt or package.
    Supersession,
}

/// Append-only package attempt history entry.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct VerificationAttempt {
    /// Must equal VERIFICATION_ATTEMPT_PROTOCOL.
    pub protocol: String,
    /// Owned schema version, currently 1.
    pub version: u32,
    /// Unique identity for this attempt or lifecycle event.
    pub attempt_id: String,
    /// Package associated with this entry.
    pub package_id: String,
    /// Lifecycle event represented by this entry.
    pub kind: AttemptKind,
    /// Earlier package in this lineage, absent only for the initial entry.
    pub predecessor: Option<ContentReference>,
    /// Required explanation for a non-initial event.
    pub reason: Option<String>,
    /// Actor responsible for the event.
    pub actor: String,
    /// Event time in RFC 3339 form.
    pub occurred_at: String,
    /// Exact retained predecessor receipt, when this is a later event.
    pub predecessor_receipt: Option<ContentReference>,
}

/// Verification-attempt history protocol discriminator.
pub const VERIFICATION_ATTEMPT_PROTOCOL: &str = "engineering-assurance.verification-attempt/v1";

/// One exact member of the final package.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct PackageMember {
    /// Package-relative path.
    pub path: String,
    /// Purpose of this member.
    pub kind: PackageMemberKind,
    /// Exact byte length.
    pub byte_length: u64,
    /// Digest of exact member bytes.
    pub digest: Sha256Digest,
}

/// Final inventory signed by a detached package attestation.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct PackageManifest {
    /// Must equal PACKAGE_MANIFEST_PROTOCOL.
    pub protocol: String,
    /// Owned schema version, currently 1.
    pub version: u32,
    /// Stable package identity.
    pub package_id: String,
    /// Frozen evidence-set digest.
    pub evidence_set_digest: Sha256Digest,
    /// Every package member except this manifest and its detached signature.
    pub members: Vec<PackageMember>,
    /// Detached signature path, excluded from members to avoid a digest cycle.
    pub detached_signature_path: String,
    /// Manifest path, excluded from members to avoid a digest cycle.
    pub manifest_path: String,
    /// Linked attempt/history entry represented by this package.
    pub attempt: VerificationAttempt,
}

/// State of a typed verification check.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckState {
    /// Required condition was established.
    Satisfied,
    /// Check completed with a negative result.
    Failed,
    /// Required evidence or execution is incomplete.
    Incomplete,
    /// Required verification could not be performed.
    Unavailable,
    /// Input or integrity is invalid.
    Invalid,
}

/// Stable verification check identifiers owned by this protocol version.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerificationCheckCode {
    /// Required evidence population is incomplete.
    EvidenceIncomplete,
    /// One or more factual verification results are negative.
    FactsFailed,
    /// Selected policy evaluation did not accept the evidence.
    PolicyRejected,
    /// A human decision is absent, stale, invalid, or unauthenticated.
    DecisionInvalid,
    /// Evidence does not bind the exact software subject.
    SubjectMismatch,
    /// Package inventory and member bytes match.
    PackageIntegrityVerified,
    /// Package inventory or member bytes fail integrity checks.
    PackageIntegrityFailure,
    /// Signer or trust policy does not establish required trust.
    TrustUntrusted,
    /// Required verification could not be completed.
    VerificationUnavailable,
}

/// One stable, typed verification finding.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct VerificationCheck {
    /// Stable identity for this check within the receipt.
    pub check_id: String,
    /// Stable machine-readable code.
    pub code: VerificationCheckCode,
    /// Result of this check.
    pub state: CheckState,
    /// Human-readable explanation.
    pub message: String,
    /// Related package or evidence paths.
    pub paths: Vec<String>,
}

/// Overall verification result without a universal approval flag.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerificationOutcome {
    /// Every required condition was satisfied.
    Satisfied,
    /// Verification completed with negative or incomplete assurance.
    NegativeOrIncomplete,
    /// Required verification was invalid, unsupported, or unavailable.
    InvalidOrUnavailable,
}

/// Detailed package verification result.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct VerificationReceipt {
    /// Must equal VERIFICATION_RECEIPT_PROTOCOL.
    pub protocol: String,
    /// Owned schema version, currently 1.
    pub version: u32,
    /// Package identity checked.
    pub package_id: String,
    /// Manifest digest checked.
    pub manifest_digest: Sha256Digest,
    /// Historical result retained with the package, when supplied.
    pub historical: Option<VerificationOutcome>,
    /// Result under the current verifier and caller-selected trust policy.
    pub current: VerificationOutcome,
    /// Detailed checks.
    pub checks: Vec<VerificationCheck>,
    /// Check identities declared required by the verification request.
    pub required_check_ids: Vec<String>,
    /// Verification time in RFC 3339 form.
    pub verified_at: String,
}

/// Stable validation error codes.
#[derive(Clone, Copy, Debug, Eq, Error, PartialEq)]
pub enum ContractErrorCode {
    /// Digest is not 64 lowercase hexadecimal characters.
    #[error("digest_invalid")]
    DigestInvalid,
    /// Protocol discriminator or version is unsupported.
    #[error("contract_version_unsupported")]
    VersionUnsupported,
    /// A required identifier or description is empty.
    #[error("contract_field_empty")]
    FieldEmpty,
    /// An identity occurs more than once.
    #[error("contract_identity_duplicate")]
    IdentityDuplicate,
    /// An identity is repeated with different immutable content.
    #[error("contract_identity_conflict")]
    IdentityConflict,
    /// A required reference is unresolved.
    #[error("contract_reference_unresolved")]
    ReferenceUnresolved,
    /// A required timestamp is not RFC 3339.
    #[error("contract_timestamp_invalid")]
    TimestampInvalid,
    /// A JSON contract is malformed or contains an unknown field.
    #[error("contract_deserialization_invalid")]
    DeserializationInvalid,
    /// Canonical JSON encoding failed.
    #[error("contract_canonicalization_invalid")]
    CanonicalizationInvalid,
    /// Evidence references a different digest than the frozen software subject.
    #[error("evidence_subject_digest_mismatch")]
    SubjectDigestMismatch,
    /// Decision does not bind the exact evidence set and subjects.
    #[error("decision_evidence_set_mismatch")]
    DecisionEvidenceSetMismatch,
    /// A package path duplicates or collides with an excluded path.
    #[error("package_path_conflict")]
    PackagePathConflict,
    /// Amendment record lacks a reason, actor, or time.
    #[error("package_history_incomplete")]
    PackageHistoryIncomplete,
    /// Receipt summary does not match its detailed checks.
    #[error("verification_receipt_outcome_mismatch")]
    ReceiptOutcomeMismatch,
}

/// Typed contract validation error.
#[derive(Clone, Copy, Debug, Eq, Error, PartialEq)]
#[error("{code}")]
pub struct ContractError {
    /// Stable machine-readable code.
    pub code: ContractErrorCode,
}

impl ContractError {
    fn new(code: ContractErrorCode) -> Self {
        Self { code }
    }
}

/// Deserializes and validates a frozen evidence set.
#[implements("FR-096-AC-1", "FR-096-AC-2")]
pub fn decode_evidence_set(bytes: &[u8]) -> Result<EvidenceSetManifest, ContractError> {
    deserialize_contract(bytes).and_then(|manifest| {
        validate_evidence_set(&manifest)?;
        Ok(manifest)
    })
}

/// Deserializes and validates a decision against the exact supplied evidence set.
#[implements("FR-096-AC-3")]
pub fn decode_human_decision(
    bytes: &[u8],
    evidence_set: &EvidenceSetManifest,
) -> Result<HumanDecision, ContractError> {
    deserialize_contract(bytes).and_then(|decision| {
        validate_decision_for_evidence_set(&decision, evidence_set)?;
        Ok(decision)
    })
}

/// Deserializes and validates a final package manifest and its attempt link.
#[implements("FR-096-AC-4", "FR-096-AC-5")]
pub fn decode_package_manifest(bytes: &[u8]) -> Result<PackageManifest, ContractError> {
    deserialize_contract(bytes).and_then(|manifest| {
        validate_package_manifest(&manifest)?;
        Ok(manifest)
    })
}

/// Deserializes and validates a verification attempt history entry.
#[implements("FR-096-AC-1", "FR-096-AC-5")]
pub fn decode_verification_attempt(bytes: &[u8]) -> Result<VerificationAttempt, ContractError> {
    deserialize_contract(bytes).and_then(|attempt| {
        validate_verification_attempt(&attempt)?;
        Ok(attempt)
    })
}

/// Deserializes and validates a verification receipt and its required checks.
#[implements("FR-096-AC-6")]
pub fn decode_verification_receipt(bytes: &[u8]) -> Result<VerificationReceipt, ContractError> {
    deserialize_contract(bytes).and_then(|receipt| {
        validate_verification_receipt(&receipt)?;
        Ok(receipt)
    })
}

/// Deserializes one closed contract through stable typed error codes.
///
/// Contract-specific public decoders perform semantic validation after this
/// wire conversion. Malformed digest values retain `DigestInvalid`; other
/// malformed JSON or unknown fields map to `DeserializationInvalid`.
fn deserialize_contract<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, ContractError> {
    let value: serde_json::Value = serde_json::from_slice(bytes)
        .map_err(|_| ContractError::new(ContractErrorCode::DeserializationInvalid))?;
    validate_digest_values(&value)?;
    serde_json::from_value(value)
        .map_err(|_| ContractError::new(ContractErrorCode::DeserializationInvalid))
}

fn validate_digest_values(value: &serde_json::Value) -> Result<(), ContractError> {
    match value {
        serde_json::Value::Object(fields) => {
            for (name, value) in fields {
                if matches!(
                    name.as_str(),
                    "digest" | "evidenceSetDigest" | "manifestDigest"
                ) {
                    let Some(digest) = value.as_str() else {
                        return Err(ContractError::new(ContractErrorCode::DigestInvalid));
                    };
                    Sha256Digest::parse(digest.to_owned())?;
                }
                validate_digest_values(value)?;
            }
        }
        serde_json::Value::Array(items) => {
            for item in items {
                validate_digest_values(item)?;
            }
        }
        _ => {}
    }
    Ok(())
}

/// Returns the digest of the RFC 8785 canonical frozen evidence-set bytes.
#[implements("FR-096-AC-3")]
pub fn canonical_evidence_set_digest(
    manifest: &EvidenceSetManifest,
) -> Result<Sha256Digest, ContractError> {
    validate_evidence_set(manifest)?;
    let bytes = serde_json_canonicalizer::to_vec(manifest)
        .map_err(|_| ContractError::new(ContractErrorCode::CanonicalizationInvalid))?;
    Sha256Digest::parse(format!("{:x}", Sha256::digest(bytes)))
}

/// Validates protocol, identity uniqueness, and evidence-to-subject/producer joins.
#[implements("FR-096-AC-1", "FR-096-AC-2")]
pub fn validate_evidence_set(manifest: &EvidenceSetManifest) -> Result<(), ContractError> {
    if manifest.protocol != EVIDENCE_SET_PROTOCOL || manifest.version != 1 {
        return Err(ContractError::new(ContractErrorCode::VersionUnsupported));
    }
    if empty(&manifest.evidence_set_id) || empty(&manifest.scope) || manifest.subjects.is_empty() {
        return Err(ContractError::new(ContractErrorCode::FieldEmpty));
    }
    if OffsetDateTime::parse(&manifest.created_at, &Rfc3339).is_err() {
        return Err(ContractError::new(ContractErrorCode::TimestampInvalid));
    }

    let mut subject_ids = BTreeMap::new();
    for subject in &manifest.subjects {
        if subject.protocol != SOFTWARE_SUBJECT_PROTOCOL || subject.schema_version != 1 {
            return Err(ContractError::new(ContractErrorCode::VersionUnsupported));
        }
        if empty(&subject.subject_id) || empty(&subject.name) || empty(&subject.version) {
            return Err(ContractError::new(ContractErrorCode::FieldEmpty));
        }
        if let Some(previous) = subject_ids.insert(subject.subject_id.as_str(), subject) {
            let code = if previous == subject {
                ContractErrorCode::IdentityDuplicate
            } else {
                ContractErrorCode::IdentityConflict
            };
            return Err(ContractError::new(code));
        }
    }
    let mut producer_ids = BTreeSet::new();
    for producer in &manifest.producers {
        if empty(&producer.producer_id)
            || empty(&producer.name)
            || empty(&producer.version)
            || empty(&producer.invocation_id)
        {
            return Err(ContractError::new(ContractErrorCode::FieldEmpty));
        }
        if !producer_ids.insert(producer.producer_id.as_str()) {
            return Err(ContractError::new(ContractErrorCode::IdentityDuplicate));
        }
    }
    let mut evidence_ids = BTreeSet::new();
    for item in &manifest.evidence {
        if empty(&item.evidence_id) || empty(&item.location) {
            return Err(ContractError::new(ContractErrorCode::FieldEmpty));
        }
        if !evidence_ids.insert(item.evidence_id.as_str()) {
            return Err(ContractError::new(ContractErrorCode::IdentityDuplicate));
        }
        if !producer_ids.contains(item.producer_id.as_str()) {
            return Err(ContractError::new(ContractErrorCode::ReferenceUnresolved));
        }
        for subject in &item.subjects {
            let Some(declared) = subject_ids.get(subject.subject_id.as_str()) else {
                return Err(ContractError::new(ContractErrorCode::ReferenceUnresolved));
            };
            if declared.digest != subject.digest {
                return Err(ContractError::new(ContractErrorCode::SubjectDigestMismatch));
            }
        }
    }
    unique_non_empty(&manifest.required_population)
}

/// Ensures a human decision covers one exact frozen evidence set and subject list.
#[implements("FR-096-AC-3")]
pub fn validate_decision_for_evidence_set(
    decision: &HumanDecision,
    evidence_set: &EvidenceSetManifest,
) -> Result<(), ContractError> {
    if decision.protocol != DECISION_PROTOCOL || decision.version != 1 {
        return Err(ContractError::new(ContractErrorCode::VersionUnsupported));
    }
    if empty(&decision.decision_id)
        || empty(&decision.authority)
        || empty(&decision.meaning)
        || empty(&decision.signer_identity)
    {
        return Err(ContractError::new(ContractErrorCode::FieldEmpty));
    }
    if OffsetDateTime::parse(&decision.decided_at, &Rfc3339).is_err() {
        return Err(ContractError::new(ContractErrorCode::TimestampInvalid));
    }
    let evidence_set_digest = canonical_evidence_set_digest(evidence_set)?;
    if decision.evidence_set_digest != evidence_set_digest
        || decision.subjects != evidence_set.subjects
    {
        return Err(ContractError::new(
            ContractErrorCode::DecisionEvidenceSetMismatch,
        ));
    }
    Ok(())
}

/// Checks detached-signature exclusions and append-only amendment metadata.
#[implements("FR-096-AC-4", "FR-096-AC-5")]
pub fn validate_package_manifest(manifest: &PackageManifest) -> Result<(), ContractError> {
    if manifest.protocol != PACKAGE_MANIFEST_PROTOCOL || manifest.version != 1 {
        return Err(ContractError::new(ContractErrorCode::VersionUnsupported));
    }
    if empty(&manifest.package_id)
        || empty(&manifest.manifest_path)
        || empty(&manifest.detached_signature_path)
        || manifest.manifest_path == manifest.detached_signature_path
    {
        return Err(ContractError::new(ContractErrorCode::FieldEmpty));
    }
    let mut paths = BTreeSet::new();
    for member in &manifest.members {
        if empty(&member.path)
            || member.path == manifest.manifest_path
            || member.path == manifest.detached_signature_path
            || !paths.insert(member.path.as_str())
        {
            return Err(ContractError::new(ContractErrorCode::PackagePathConflict));
        }
    }
    if manifest.attempt.package_id != manifest.package_id {
        return Err(ContractError::new(ContractErrorCode::IdentityConflict));
    }
    validate_verification_attempt(&manifest.attempt)
}

/// Validates identity, protocol, and append-only history metadata for an attempt.
#[implements("FR-096-AC-1", "FR-096-AC-5")]
pub fn validate_verification_attempt(attempt: &VerificationAttempt) -> Result<(), ContractError> {
    if attempt.protocol != VERIFICATION_ATTEMPT_PROTOCOL || attempt.version != 1 {
        return Err(ContractError::new(ContractErrorCode::VersionUnsupported));
    }
    if empty(&attempt.attempt_id) || empty(&attempt.package_id) || empty(&attempt.actor) {
        return Err(ContractError::new(ContractErrorCode::FieldEmpty));
    }
    if OffsetDateTime::parse(&attempt.occurred_at, &Rfc3339).is_err() {
        return Err(ContractError::new(ContractErrorCode::TimestampInvalid));
    }
    if empty(&attempt.actor) {
        return Err(ContractError::new(ContractErrorCode::FieldEmpty));
    }
    match (
        attempt.kind,
        &attempt.predecessor,
        &attempt.reason,
        &attempt.predecessor_receipt,
    ) {
        (AttemptKind::Initial, None, None, None) => Ok(()),
        (AttemptKind::Initial, _, _, _) => Err(ContractError::new(
            ContractErrorCode::PackageHistoryIncomplete,
        )),
        (_, Some(previous), Some(reason), Some(receipt))
            if !empty(&previous.id)
                && !empty(reason)
                && !empty(&receipt.id)
                && !empty(&receipt.path) =>
        {
            Ok(())
        }
        _ => Err(ContractError::new(
            ContractErrorCode::PackageHistoryIncomplete,
        )),
    }
}

/// Returns the process status assigned to a completed verification outcome.
#[implements("FR-096-AC-6")]
pub const fn verification_exit_code(outcome: VerificationOutcome) -> u8 {
    match outcome {
        VerificationOutcome::Satisfied => 0,
        VerificationOutcome::NegativeOrIncomplete => 1,
        VerificationOutcome::InvalidOrUnavailable => 2,
    }
}

/// Validates receipt protocol and consistency between the summary and checks.
#[implements("FR-096-AC-6")]
pub fn validate_verification_receipt(receipt: &VerificationReceipt) -> Result<(), ContractError> {
    if receipt.protocol != VERIFICATION_RECEIPT_PROTOCOL || receipt.version != 1 {
        return Err(ContractError::new(ContractErrorCode::VersionUnsupported));
    }
    if empty(&receipt.package_id) || receipt.checks.is_empty() {
        return Err(ContractError::new(ContractErrorCode::FieldEmpty));
    }
    if OffsetDateTime::parse(&receipt.verified_at, &Rfc3339).is_err() {
        return Err(ContractError::new(ContractErrorCode::TimestampInvalid));
    }

    let mut check_states = BTreeMap::new();
    for check in &receipt.checks {
        if empty(&check.check_id) || empty(&check.message) {
            return Err(ContractError::new(ContractErrorCode::FieldEmpty));
        }
        if check_states
            .insert(check.check_id.as_str(), check.state)
            .is_some()
        {
            return Err(ContractError::new(ContractErrorCode::IdentityDuplicate));
        }
    }
    unique_non_empty(&receipt.required_check_ids)?;
    if receipt.required_check_ids.is_empty() {
        return Err(ContractError::new(ContractErrorCode::FieldEmpty));
    }
    let required_states = receipt
        .required_check_ids
        .iter()
        .map(|required| {
            check_states
                .get(required.as_str())
                .copied()
                .ok_or_else(|| ContractError::new(ContractErrorCode::ReferenceUnresolved))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let has_negative = required_states
        .iter()
        .any(|state| matches!(state, CheckState::Failed | CheckState::Incomplete));
    let has_invalid = required_states
        .iter()
        .any(|state| matches!(state, CheckState::Invalid | CheckState::Unavailable));
    if required_states.is_empty() {
        return Err(ContractError::new(ContractErrorCode::ReferenceUnresolved));
    }
    let consistent = match (has_negative, has_invalid, receipt.current) {
        (false, false, VerificationOutcome::Satisfied) => true,
        (true, false, VerificationOutcome::NegativeOrIncomplete) => true,
        (_, true, VerificationOutcome::InvalidOrUnavailable) => true,
        _ => false,
    };
    if consistent {
        Ok(())
    } else {
        Err(ContractError::new(
            ContractErrorCode::ReceiptOutcomeMismatch,
        ))
    }
}

fn unique_non_empty(values: &[String]) -> Result<(), ContractError> {
    let mut unique = BTreeSet::new();
    for value in values {
        if empty(value) {
            return Err(ContractError::new(ContractErrorCode::FieldEmpty));
        }
        if !unique.insert(value.as_str()) {
            return Err(ContractError::new(ContractErrorCode::IdentityDuplicate));
        }
    }
    Ok(())
}

fn empty(value: &str) -> bool {
    value.trim().is_empty()
}
