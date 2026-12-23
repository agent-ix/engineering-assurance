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
/// Package custody and publication declaration protocol.
pub const PACKAGE_CUSTODY_PROTOCOL: &str = "engineering-assurance.package-custody/v1";
/// Redacted package derivative lineage protocol.
pub const PACKAGE_DERIVATIVE_PROTOCOL: &str = "engineering-assurance.package-derivative/v1";

/// A lowercase SHA-256 digest encoded as exactly 64 hexadecimal characters.
#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Sha256Digest(String);

impl Sha256Digest {
    /// Parses the canonical lowercase hexadecimal representation.
    ///
    /// # Errors
    ///
    /// Returns [`ContractErrorCode::DigestInvalid`] unless `value` is exactly
    /// 64 lowercase hexadecimal characters.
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
    #[must_use]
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
    /// Must equal `EVIDENCE_SET_PROTOCOL`.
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
    /// Must equal `DECISION_PROTOCOL`.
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
    /// Must equal `VERIFICATION_ATTEMPT_PROTOCOL`.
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
    /// Must equal `PACKAGE_MANIFEST_PROTOCOL`.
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
    /// Required evidence population is complete.
    EvidenceComplete,
    /// Required evidence population is incomplete.
    EvidenceIncomplete,
    /// No factual verification result is negative or skipped.
    FactsPassed,
    /// One or more factual verification results are negative.
    FactsFailed,
    /// Selected policy evaluation did not accept the evidence.
    PolicyRejected,
    /// A human decision is absent, stale, invalid, or unauthenticated.
    DecisionInvalid,
    /// Evidence binds the exact software subject.
    SubjectVerified,
    /// Evidence does not bind the exact software subject.
    SubjectMismatch,
    /// Package inventory and member bytes match.
    PackageIntegrityVerified,
    /// Package inventory or member bytes fail integrity checks.
    PackageIntegrityFailure,
    /// The caller-selected trust policy loaded. It authenticates nothing.
    TrustPolicyLoaded,
    /// A signature satisfied the caller-selected trust policy.
    TrustEstablished,
    /// Signer or trust policy does not establish required trust.
    TrustUntrusted,
    /// Required verification could not be completed.
    VerificationUnavailable,
}

impl VerificationCheckCode {
    /// Whether this code states that its condition was established. Such a code
    /// accompanies [`CheckState::Satisfied`] and no other state.
    #[must_use]
    #[implements("FR-096-AC-8")]
    pub const fn reports_success(self) -> bool {
        match self {
            Self::EvidenceComplete
            | Self::FactsPassed
            | Self::SubjectVerified
            | Self::PackageIntegrityVerified
            | Self::TrustPolicyLoaded
            | Self::TrustEstablished => true,
            Self::EvidenceIncomplete
            | Self::FactsFailed
            | Self::PolicyRejected
            | Self::DecisionInvalid
            | Self::SubjectMismatch
            | Self::PackageIntegrityFailure
            | Self::TrustUntrusted
            | Self::VerificationUnavailable => false,
        }
    }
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
    /// Must equal `VERIFICATION_RECEIPT_PROTOCOL`.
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

/// Whether an explicitly inventoried package artifact may be published openly
/// or is restricted to an access-controlled destination.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PublicationVisibility {
    /// Artifact is approved for public distribution.
    Public,
    /// Artifact is available only through an access-controlled destination.
    Controlled,
}

/// One explicitly inventoried package artifact and its publication boundary.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct PublicationInventoryEntry {
    /// Exact package-relative path.
    pub path: String,
    /// Required audience boundary for publication.
    pub visibility: PublicationVisibility,
    /// Original bytes from which this separately stored derivative was made.
    pub derivative_of: Option<ContentReference>,
}

/// Configured custody responsibilities and explicit publication inventory.
///
/// This declaration does not choose a universal retention period or claim that
/// a destination retains, controls access to, retrieves, or restores objects.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct PackageCustodyPlan {
    /// Must equal [`PACKAGE_CUSTODY_PROTOCOL`].
    pub protocol: String,
    /// Owned schema version, currently 1.
    pub version: u32,
    /// Team or role accountable for the retained record.
    pub record_owner: String,
    /// Caller-owned retention policy identifier; absent means no policy was
    /// supplied and establishes no duration.
    pub retention_policy_reference: Option<String>,
    /// Caller-owned access policy identifier; absent means no
    /// caller-supplied access-policy reference was provided.
    pub access_policy_reference: Option<String>,
    /// Configured destination identifier or URI, interpreted by the publication
    /// workflow. This field alone establishes no persistence behavior.
    pub archive_destination: String,
    /// Role or team responsible for granting and reviewing access.
    pub access_responsibility: String,
    /// Role or team responsible for retrieving retained objects.
    pub retrieval_responsibility: String,
    /// Role or team responsible for recovery and restore procedures.
    pub recovery_responsibility: String,
    /// Exact publication allowlist. An empty list means publish no members.
    pub publication_inventory: Vec<PublicationInventoryEntry>,
    /// Exact retained verification receipts and trust material references.
    pub historical_verification_references: Vec<ContentReference>,
}

/// Lineage record for a separately identified transformed or redacted package
/// derivative. It references the original and never rewrites its bytes.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct PackageDerivativeLineage {
    /// Must equal [`PACKAGE_DERIVATIVE_PROTOCOL`].
    pub protocol: String,
    /// Owned schema version, currently 1.
    pub version: u32,
    /// New identity for this derivative.
    pub derivative_id: String,
    /// Exact original object reference and digest.
    pub source: ContentReference,
    /// Declared transformation, such as a redaction profile identifier.
    pub transformation: String,
    /// Actor responsible for producing the derivative.
    pub actor: String,
    /// RFC 3339 transformation time.
    pub occurred_at: String,
    /// Required evidence withheld from this derivative, if any.
    pub withheld_required_evidence: Vec<String>,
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
    /// A publication path is not a safe package-relative path.
    #[error("package_path_invalid")]
    PackagePathInvalid,
    /// Amendment record lacks a reason, actor, or time.
    #[error("package_history_incomplete")]
    PackageHistoryIncomplete,
    /// Receipt summary does not match its detailed checks.
    #[error("verification_receipt_outcome_mismatch")]
    ReceiptOutcomeMismatch,
    /// A check carries a code that contradicts its state.
    #[error("verification_check_code_state_mismatch")]
    CheckCodeStateMismatch,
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
///
/// # Errors
///
/// Returns the stable contract error for malformed JSON, an unsupported
/// protocol, or an inconsistent evidence set.
#[implements("FR-096-AC-1", "FR-096-AC-2")]
pub fn decode_evidence_set(bytes: &[u8]) -> Result<EvidenceSetManifest, ContractError> {
    deserialize_contract(bytes).and_then(|manifest| {
        validate_evidence_set(&manifest)?;
        Ok(manifest)
    })
}

/// Deserializes and validates a decision against the exact supplied evidence set.
///
/// # Errors
///
/// Returns the stable contract error for malformed JSON or a decision that
/// does not match the supplied evidence set.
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
///
/// # Errors
///
/// Returns the stable contract error for malformed JSON or an invalid package
/// manifest or attempt link.
#[implements("FR-096-AC-4", "FR-096-AC-5")]
pub fn decode_package_manifest(bytes: &[u8]) -> Result<PackageManifest, ContractError> {
    deserialize_contract(bytes).and_then(|manifest| {
        validate_package_manifest(&manifest)?;
        Ok(manifest)
    })
}

/// Deserializes and validates a verification attempt history entry.
///
/// # Errors
///
/// Returns the stable contract error for malformed JSON or invalid attempt
/// history metadata.
#[implements("FR-096-AC-1", "FR-096-AC-5")]
pub fn decode_verification_attempt(bytes: &[u8]) -> Result<VerificationAttempt, ContractError> {
    deserialize_contract(bytes).and_then(|attempt| {
        validate_verification_attempt(&attempt)?;
        Ok(attempt)
    })
}

/// Deserializes and validates a verification receipt and its required checks.
///
/// # Errors
///
/// Returns the stable contract error for malformed JSON or an inconsistent
/// verification receipt.
#[implements("FR-096-AC-6")]
pub fn decode_verification_receipt(bytes: &[u8]) -> Result<VerificationReceipt, ContractError> {
    deserialize_contract(bytes).and_then(|receipt| {
        validate_verification_receipt(&receipt)?;
        Ok(receipt)
    })
}

/// Deserializes and validates a package custody plan.
///
/// # Errors
///
/// Returns the stable contract error for malformed JSON or invalid custody
/// and publication declarations.
#[implements("FR-100-AC-1", "FR-100-AC-2")]
pub fn decode_package_custody_plan(bytes: &[u8]) -> Result<PackageCustodyPlan, ContractError> {
    deserialize_contract(bytes).and_then(|plan| {
        validate_package_custody_plan(&plan)?;
        Ok(plan)
    })
}

/// Deserializes and validates a package derivative lineage record.
///
/// # Errors
///
/// Returns the stable contract error for malformed JSON or invalid derivative
/// lineage metadata.
#[implements("FR-100-AC-3")]
pub fn decode_package_derivative(bytes: &[u8]) -> Result<PackageDerivativeLineage, ContractError> {
    deserialize_contract(bytes).and_then(|derivative| {
        validate_package_derivative(&derivative)?;
        Ok(derivative)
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
///
/// # Errors
///
/// Returns the stable contract error if the manifest is invalid or cannot be
/// canonically serialized.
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
///
/// # Errors
///
/// Returns the stable contract error for unsupported protocol versions,
/// malformed fields, duplicate identities, or unresolved and mismatched
/// references.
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

/// The names of `required_population` that no evidence item of the set has as its
/// `evidence_id`, in the order of the set. An item that names no subject is about
/// no software of the set and meets no name.
#[implements("FR-099-AC-27", "FR-099-AC-28")]
#[must_use]
pub fn missing_required_evidence(manifest: &EvidenceSetManifest) -> Vec<&str> {
    let present: BTreeSet<&str> = manifest
        .evidence
        .iter()
        .filter(|item| !item.subjects.is_empty())
        .map(|item| item.evidence_id.as_str())
        .collect();
    manifest
        .required_population
        .iter()
        .map(String::as_str)
        .filter(|name| !present.contains(name))
        .collect()
}

/// Ensures a human decision covers one exact frozen evidence set and subject list.
///
/// # Errors
///
/// Returns the stable contract error for an invalid decision or when its
/// evidence-set digest or subject list differs from the supplied set.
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
///
/// # Errors
///
/// Returns the stable contract error for an invalid package manifest or
/// attempt link.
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
///
/// # Errors
///
/// Returns the stable contract error for unsupported protocol versions,
/// malformed fields, or an inconsistent predecessor history.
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

/// Validates configured custody responsibilities and the explicit publication
/// allowlist without assigning a retention duration or archive capability.
///
/// # Errors
///
/// Returns the stable contract error for invalid custody responsibilities,
/// unsafe or duplicate publication paths, or unresolved historical references.
#[implements("FR-100-AC-1", "FR-100-AC-2")]
pub fn validate_package_custody_plan(plan: &PackageCustodyPlan) -> Result<(), ContractError> {
    if plan.protocol != PACKAGE_CUSTODY_PROTOCOL || plan.version != 1 {
        return Err(ContractError::new(ContractErrorCode::VersionUnsupported));
    }
    if empty(&plan.record_owner)
        || empty(&plan.archive_destination)
        || empty(&plan.access_responsibility)
        || empty(&plan.retrieval_responsibility)
        || empty(&plan.recovery_responsibility)
        || plan
            .retention_policy_reference
            .as_deref()
            .is_some_and(empty)
        || plan.access_policy_reference.as_deref().is_some_and(empty)
    {
        return Err(ContractError::new(ContractErrorCode::FieldEmpty));
    }
    let mut publication_paths = BTreeSet::new();
    for item in &plan.publication_inventory {
        if !crate::package_membership::is_safe_package_member_path(&item.path) {
            return Err(ContractError::new(ContractErrorCode::PackagePathInvalid));
        }
        if !publication_paths.insert(item.path.as_str()) {
            return Err(ContractError::new(ContractErrorCode::PackagePathConflict));
        }
        if item
            .derivative_of
            .as_ref()
            .is_some_and(|source| empty(&source.id) || empty(&source.path))
        {
            return Err(ContractError::new(ContractErrorCode::ReferenceUnresolved));
        }
    }
    if plan.historical_verification_references.is_empty() {
        return Err(ContractError::new(ContractErrorCode::ReferenceUnresolved));
    }
    let historical_ids = plan
        .historical_verification_references
        .iter()
        .map(|reference| reference.id.clone())
        .collect::<Vec<_>>();
    unique_non_empty(&historical_ids)?;
    for reference in &plan.historical_verification_references {
        if empty(&reference.id) || empty(&reference.path) {
            return Err(ContractError::new(ContractErrorCode::ReferenceUnresolved));
        }
    }
    Ok(())
}

/// Validates a separately identified derivative and its required-evidence
/// withholding disclosure.
///
/// # Errors
///
/// Returns the stable contract error for invalid derivative identity,
/// provenance, time, or withheld-evidence declarations.
#[implements("FR-100-AC-3")]
pub fn validate_package_derivative(
    derivative: &PackageDerivativeLineage,
) -> Result<(), ContractError> {
    if derivative.protocol != PACKAGE_DERIVATIVE_PROTOCOL || derivative.version != 1 {
        return Err(ContractError::new(ContractErrorCode::VersionUnsupported));
    }
    if empty(&derivative.derivative_id)
        || empty(&derivative.source.id)
        || empty(&derivative.source.path)
        || empty(&derivative.transformation)
        || empty(&derivative.actor)
    {
        return Err(ContractError::new(ContractErrorCode::FieldEmpty));
    }
    if derivative.derivative_id == derivative.source.id {
        return Err(ContractError::new(ContractErrorCode::IdentityConflict));
    }
    if OffsetDateTime::parse(&derivative.occurred_at, &Rfc3339).is_err() {
        return Err(ContractError::new(ContractErrorCode::TimestampInvalid));
    }
    unique_non_empty(&derivative.withheld_required_evidence)
}

/// Returns the process status assigned to a completed verification outcome.
#[must_use]
#[implements("FR-096-AC-6")]
pub const fn verification_exit_code(outcome: VerificationOutcome) -> u8 {
    match outcome {
        VerificationOutcome::Satisfied => 0,
        VerificationOutcome::NegativeOrIncomplete => 1,
        VerificationOutcome::InvalidOrUnavailable => 2,
    }
}

/// Validates receipt protocol and consistency between the summary and checks.
///
/// # Errors
///
/// Returns the stable contract error for an unsupported protocol, malformed
/// receipt, duplicate or unresolved check, code/state mismatch, or outcome
/// inconsistency.
#[implements("FR-096-AC-6", "FR-096-AC-8")]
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
        if check.code.reports_success() != (check.state == CheckState::Satisfied) {
            return Err(ContractError::new(
                ContractErrorCode::CheckCodeStateMismatch,
            ));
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
    let consistent = matches!(
        (has_negative, has_invalid, receipt.current),
        (false, false, VerificationOutcome::Satisfied)
            | (true, false, VerificationOutcome::NegativeOrIncomplete)
            | (_, true, VerificationOutcome::InvalidOrUnavailable)
    );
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
