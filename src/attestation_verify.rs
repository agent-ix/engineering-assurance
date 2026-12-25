// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Verification of the fixed release-attestation set (FR-066, FR-068).
//!
//! Signature and certificate work is delegated to the shared EA-106 verifier.
//! This module checks the authenticated statements' exact subjects and the
//! standard verification-summary predicate; it implements no cryptography.

use crate::identifiers::github_url;
use std::collections::{BTreeMap, BTreeSet};

use ix_trace_rs::implements;

use serde::Deserialize;

use crate::attestation_signing::{
    BundleVerifier, ExpectedSubject, SourceWorkflowPolicy, StatementV1, SubjectKind, SubjectV1,
    VerificationFailure, VerificationStatus, WorkflowIdentityPolicy, verify_statement_with_source,
};

pub use crate::identifiers::{
    CYCLONEDX_PREDICATE, PROVENANCE_PREDICATE, TEST_RESULT_PREDICATE,
    VERIFICATION_SUMMARY_PREDICATE,
};

/// A signed in-toto statement and its Sigstore bundle.
#[derive(Clone, Copy, Debug)]
pub struct SignedStatement<'a> {
    /// The statement payload bytes authenticated by the bundle.
    pub payload: &'a [u8],
    /// The Sigstore bundle JSON.
    pub bundle_json: &'a str,
}

/// One artifact name and its computed SHA-256 subject digest.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ArtifactSubject {
    /// The in-toto subject name.
    pub name: String,
    /// The lowercase SHA-256 digest computed by the caller.
    pub sha256: String,
}

/// The three fixed input attestations, in provenance, SBOM, Test Result order.
#[derive(Clone, Copy, Debug)]
pub struct ReleaseInputs<'a> {
    /// The SLSA Provenance v1 statement.
    pub provenance: SignedStatement<'a>,
    /// The `CycloneDX` statement.
    pub sbom: SignedStatement<'a>,
    /// The Test Result v0.1 statement.
    pub test_result: SignedStatement<'a>,
}

/// Expected release identity and content.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExpectedRelease {
    /// The source repository in `owner/name` form.
    pub repository: String,
    /// The signed tag name, without `refs/tags/`.
    pub tag: String,
    /// The release commit named by the tag.
    pub commit: String,
    /// The protected role-policy URI named by the summary.
    pub policy_uri: String,
    /// The expected identity URI of the reusable verifier workflow.
    pub verifier_id: String,
    /// Each artifact file and its computed digest.
    pub artifacts: Vec<ArtifactSubject>,
    /// RFC 8785 digests of provenance, SBOM and Test Result statement bytes.
    pub input_digests: [String; 3],
    /// The approval source the summary must record.
    pub approval_source: ApprovalSource,
}

/// Result of evaluating the three required conditions for `PASSED`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VerificationConditions {
    /// `release-verify` reported `released`.
    pub release_verified: bool,
    /// The role evaluation was satisfied.
    pub roles_satisfied: bool,
    /// All three input attestations verified.
    pub inputs_verified: bool,
}

/// Where the approval of a release came from (FR-068).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalSource {
    /// Only the signed release tag: the baseline tier, where per-pull-request
    /// approval statements are not retained.
    SignedTag,
    /// Retained per-pull-request approval statements that satisfied the roles.
    PerPrStatements,
}

impl ApprovalSource {
    /// The value as the summary spells it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SignedTag => "signed_tag",
            Self::PerPrStatements => "per_pr_statements",
        }
    }
}

/// What the release verification and the role evaluation reported.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ReleaseVerdicts {
    /// `release-verify` reported `released`.
    pub release_verified: bool,
    /// The role condition held: the roles were satisfied, or the role step
    /// reported `not_retained` and the signed tag is the approval.
    pub roles_satisfied: bool,
    /// The source of the approval the summary records.
    pub approval_source: ApprovalSource,
}

/// The standard SLSA verification result.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VerificationResult {
    /// Every verification condition held.
    Passed,
    /// At least one verification condition failed.
    Failed,
}

/// Error returned when a signed release-attestation set is invalid.
#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub enum AttestationVerificationError {
    /// A signed statement is not valid under the delegated signer policy.
    #[error("statement signature or signer verification failed")]
    Signature(#[from] VerificationFailure),
    /// A statement does not use the required standard predicate.
    #[error("attestation predicate is invalid")]
    PredicateInvalid,
    /// The statement subjects differ from the expected release artifacts.
    #[error("attestation subjects do not match the release")]
    WrongSubject,
    /// The summary predicate does not match its expected release facts.
    #[error("verification summary does not match the release")]
    SummaryInvalid,
    /// The summary names no approval source. Versions before 0.13.0 wrote such
    /// summaries; they are not accepted.
    #[error("verification summary names no approval source, as written before version 0.13.0")]
    SummaryWithoutApprovalSource,
    /// The configured SHA-256 provider could not digest canonical statement bytes.
    #[error("canonical statement digest provider failed")]
    DigestUnavailable,
    /// The release did not satisfy all conditions required for PASSED.
    #[error("release verification conditions are not all satisfied")]
    NotPassed,
    /// The signed Test Result is not a clean pass.
    #[error("the signed test result is not a clean pass: {0}")]
    TestsNotPassed(TestRefusal),
}

const MAX_REFUSED_TESTS: usize = 20;
const MAX_TEST_NAME_CHARS: usize = 200;

/// What a Test Result states that is not a clean pass, as labels and values.
/// The number of values and their length are bounded. A value is otherwise as
/// signed, so a caller writes it on one line; [`std::fmt::Display`] does.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TestRefusal(Vec<(&'static str, String)>);

impl TestRefusal {
    /// The stated result, then each failed and each warned test.
    #[must_use]
    pub fn lines(&self) -> &[(&'static str, String)] {
        &self.0
    }
}

impl std::fmt::Display for TestRefusal {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (index, (label, value)) in self.0.iter().enumerate() {
            let separator = if index == 0 { "" } else { ", " };
            write!(formatter, "{separator}{label} {value:?}")?;
        }
        Ok(())
    }
}

/// Decide whether a Test Result predicate is a clean pass: it states `PASSED`
/// and names no failed and no warned test. `member` reads one member of the
/// predicate. This is the one rule for signing and for verifying a release.
///
/// # Errors
///
/// Returns what the predicate states when it is anything else, also when it
/// contradicts itself, has no result, or has a list that is not one.
#[implements("FR-068-AC-8")]
pub fn check_test_result<'a>(
    member: impl Fn(&str) -> Option<&'a serde_json::Value>,
) -> Result<(), TestRefusal> {
    let result = member("result");
    let mut clean = result.and_then(serde_json::Value::as_str) == Some("PASSED");
    let mut lines = vec![(
        "test result",
        result.map_or_else(|| "none stated".to_owned(), bounded),
    )];
    for (name, label) in [
        ("failedTests", "failed test"),
        ("warnedTests", "warned test"),
    ] {
        match member(name) {
            None => {}
            Some(serde_json::Value::Array(tests)) => {
                clean &= tests.is_empty();
                let shown = tests.iter().take(MAX_REFUSED_TESTS);
                lines.extend(shown.map(|test| (label, bounded(test))));
                if let Some(more) = tests.len().checked_sub(MAX_REFUSED_TESTS + 1) {
                    lines.push((label, format!("{} more not shown", more + 1)));
                }
            }
            Some(other) => {
                clean = false;
                lines.push((label, format!("not a list: {}", bounded(other))));
            }
        }
    }
    if clean {
        Ok(())
    } else {
        Err(TestRefusal(lines))
    }
}

/// The text of a signed value, cut to a length a report can hold.
fn bounded(value: &serde_json::Value) -> String {
    let text = value
        .as_str()
        .map_or_else(|| value.to_string().into(), std::borrow::Cow::Borrowed);
    match text.char_indices().nth(MAX_TEST_NAME_CHARS) {
        Some((end, _)) => format!("{}...", &text[..end]),
        None => text.into_owned(),
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct VerificationSummaryStatement {
    #[serde(rename = "_type")]
    pub(crate) type_: String,
    pub(crate) subject: Vec<SummarySubject>,
    #[serde(rename = "predicateType")]
    pub(crate) predicate_type: String,
    pub(crate) predicate: VerificationSummaryPredicate,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SummarySubject {
    pub(crate) name: String,
    pub(crate) digest: BTreeMap<String, String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct VerificationSummaryPredicate {
    pub(crate) verifier: VerifierIdentity,
    #[serde(rename = "timeVerified")]
    pub(crate) time_verified: String,
    #[serde(rename = "resourceUri")]
    pub(crate) resource_uri: String,
    pub(crate) policy: PolicyIdentity,
    #[serde(rename = "inputAttestations")]
    pub(crate) input_attestations: Vec<InputAttestation>,
    #[serde(rename = "verificationResult")]
    pub(crate) verification_result: String,
    #[serde(rename = "verifiedLevels")]
    pub(crate) verified_levels: Vec<serde_json::Value>,
    /// Present on a release summary; a receipt summary has none.
    #[serde(default, rename = "approvalSource")]
    pub(crate) approval_source: Option<ApprovalSource>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct VerifierIdentity {
    pub(crate) id: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PolicyIdentity {
    pub(crate) uri: String,
}

#[derive(Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd)]
#[serde(deny_unknown_fields)]
pub(crate) struct InputAttestation {
    pub(crate) uri: String,
    pub(crate) digest: InputDigest,
}

#[derive(Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd)]
#[serde(deny_unknown_fields)]
pub(crate) struct InputDigest {
    pub(crate) sha256: String,
}

/// The identity URI of a reusable verifier workflow at its pinned ref.
#[must_use]
pub fn verifier_id(signer_repository: &str, workflow_path: &str, signer_ref: &str) -> String {
    github_url(format_args!(
        "{signer_repository}/{workflow_path}@{signer_ref}",
    ))
}

/// The role-policy URI a release summary names.
#[must_use]
pub fn policy_uri(repository: &str, base_branch: &str) -> String {
    github_url(format_args!(
        "{repository}/blob/{base_branch}/.engineering-assurance/approval-policy.json",
    ))
}

/// The release facts a verification summary states, apart from what it reads
/// from the three signed input statements.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SummaryFacts {
    /// The source repository in `owner/name` form.
    pub repository: String,
    /// The signed tag name, without `refs/tags/`.
    pub tag: String,
    /// The release commit named by the tag.
    pub commit: String,
    /// The protected role-policy URI.
    pub policy_uri: String,
    /// The identity URI of the reusable verifier workflow.
    pub verifier_id: String,
    /// Provider-native release resource URI. When absent, the existing GitHub
    /// tag URI is used for the GitHub workflow contract.
    pub resource_uri: Option<String>,
    /// When the verification ran, as RFC 3339.
    pub time_verified: String,
    /// What the release and role checks reported.
    pub verdicts: ReleaseVerdicts,
}

/// Build the SLSA Verification Summary statement of one release (FR-068).
///
/// Each input must be signed by `signer_policy` and all three must name the
/// same artifact files; those files and the release commit are the summary's
/// subjects. The result is `PASSED` only when the release is released, the
/// roles are satisfied, the inputs verified and the Test Result passed.
///
/// # Errors
///
/// Returns a typed failure, and no statement, when an input is not a verified
/// statement of its predicate type over the same artifacts.
#[implements("FR-066-AC-1", "FR-068-AC-2", "FR-068-AC-4", "FR-068-AC-6")]
pub fn build_verification_summary(
    verifier: &dyn BundleVerifier,
    signer_policy: &WorkflowIdentityPolicy,
    facts: &SummaryFacts,
    inputs: ReleaseInputs<'_>,
    digest_canonical_bytes: impl Fn(&[u8]) -> Result<String, ()>,
) -> Result<StatementV1, AttestationVerificationError> {
    build_verification_summary_with(
        facts,
        inputs,
        digest_canonical_bytes,
        |document, predicate_type| {
            let statement = parse_statement(document.payload)?;
            if statement.predicate_type != predicate_type {
                return Err(AttestationVerificationError::PredicateInvalid);
            }
            verifier.verify(document.payload, document.bundle_json, signer_policy)?;
            Ok(statement)
        },
    )
}

/// Build the same verification summary while delegating input-envelope
/// authentication to a caller-selected verifier. Provider adapters use this
/// to preserve the summary contract when their signature format is not the
/// GitHub Sigstore bundle format.
///
/// # Errors
///
/// Returns a typed failure when an input is not an authenticated statement of
/// its required predicate type over the same artifacts.
#[implements("FR-111-AC-5")]
pub fn build_verification_summary_with(
    facts: &SummaryFacts,
    inputs: ReleaseInputs<'_>,
    digest_canonical_bytes: impl Fn(&[u8]) -> Result<String, ()>,
    mut verify_document: impl FnMut(
        SignedStatement<'_>,
        &str,
    ) -> Result<StatementV1, AttestationVerificationError>,
) -> Result<StatementV1, AttestationVerificationError> {
    let required = [
        (inputs.provenance, PROVENANCE_PREDICATE),
        (inputs.sbom, CYCLONEDX_PREDICATE),
        (inputs.test_result, TEST_RESULT_PREDICATE),
    ];
    let mut artifacts: Option<Vec<ArtifactSubject>> = None;
    let mut input_attestations = Vec::with_capacity(required.len());
    let mut test_passed = false;
    for (document, predicate_type) in required {
        let statement = verify_document(document, predicate_type)?;
        if statement.predicate_type != predicate_type {
            return Err(AttestationVerificationError::PredicateInvalid);
        }
        match &artifacts {
            Some(expected) => check_artifact_subjects(&statement, expected)?,
            None => artifacts = Some(artifact_subjects(&statement)?),
        }
        if predicate_type == TEST_RESULT_PREDICATE {
            test_passed = check_test_result(|name| statement.predicate.get(name)).is_ok();
        }
        input_attestations.push(serde_json::json!({
            "uri": predicate_type,
            "digest": {"sha256": canonical_digest(document.payload, &digest_canonical_bytes)?},
        }));
    }
    let mut subject = artifacts
        .ok_or(AttestationVerificationError::WrongSubject)?
        .into_iter()
        .map(|artifact| SubjectV1 {
            name: artifact.name,
            digest: [("sha256".to_owned(), artifact.sha256)].into(),
        })
        .collect::<Vec<_>>();
    subject.push(SubjectV1 {
        name: "git-commit".to_owned(),
        digest: [("gitCommit".to_owned(), facts.commit.clone())].into(),
    });
    let passed = result_for(VerificationConditions {
        release_verified: facts.verdicts.release_verified,
        roles_satisfied: facts.verdicts.roles_satisfied,
        // Reached only after every input above verified.
        inputs_verified: true,
    }) == VerificationResult::Passed
        && test_passed;
    let predicate = [
        ("verifier", serde_json::json!({"id": facts.verifier_id})),
        ("timeVerified", serde_json::json!(facts.time_verified)),
        (
            "resourceUri",
            serde_json::json!(
                facts
                    .resource_uri
                    .clone()
                    .unwrap_or_else(|| { resource_uri(&facts.repository, &facts.tag) })
            ),
        ),
        ("policy", serde_json::json!({"uri": facts.policy_uri})),
        ("inputAttestations", input_attestations.into()),
        (
            "approvalSource",
            serde_json::json!(facts.verdicts.approval_source.as_str()),
        ),
        (
            "verificationResult",
            serde_json::json!(if passed { "PASSED" } else { "FAILED" }),
        ),
        ("verifiedLevels", serde_json::json!([])),
    ]
    .into_iter()
    .map(|(name, value)| (name.to_owned(), value))
    .collect();
    Ok(StatementV1 {
        type_: crate::attestation_signing::STATEMENT_V1_TYPE.to_owned(),
        subject,
        predicate_type: VERIFICATION_SUMMARY_PREDICATE.to_owned(),
        predicate,
    })
}

fn resource_uri(repository: &str, tag: &str) -> String {
    github_url(format_args!("{repository}/tree/{tag}"))
}

fn artifact_subjects(
    statement: &StatementV1,
) -> Result<Vec<ArtifactSubject>, AttestationVerificationError> {
    let subjects = statement
        .subject
        .iter()
        .map(|subject| {
            subject
                .digest
                .get("sha256")
                .map(|sha256| ArtifactSubject {
                    name: subject.name.clone(),
                    sha256: sha256.clone(),
                })
                .ok_or(AttestationVerificationError::WrongSubject)
        })
        .collect::<Result<Vec<_>, _>>()?;
    if subjects.is_empty() {
        return Err(AttestationVerificationError::WrongSubject);
    }
    Ok(subjects)
}

/// Return `PASSED` only when all three required checks succeeded.
#[must_use]
pub const fn result_for(conditions: VerificationConditions) -> VerificationResult {
    if conditions.release_verified && conditions.roles_satisfied && conditions.inputs_verified {
        VerificationResult::Passed
    } else {
        VerificationResult::Failed
    }
}

/// Verify the three input statements, their artifact subjects, and a signed
/// SLSA Verification Summary against the release and signer policies.
///
/// The canonical statement digests in `expected` are calculated by the caller
/// using its approved SHA-256 provider. Every signature and workflow claim is
/// authenticated by `verifier`, which must be the shared EA-106 verifier.
///
/// # Errors
///
/// Returns a typed failure for invalid predicates or subjects, an untrusted
/// source workflow, a Test Result that is not a clean pass, an invalid summary,
/// or an unmet release condition.
#[implements("FR-068-AC-8")]
pub fn verify_release_attestation_set(
    verifier: &dyn BundleVerifier,
    signer_policy: &WorkflowIdentityPolicy,
    source_policy: &SourceWorkflowPolicy,
    expected: &ExpectedRelease,
    verdicts: ReleaseVerdicts,
    inputs: ReleaseInputs<'_>,
    summary: SignedStatement<'_>,
) -> Result<VerificationStatus, AttestationVerificationError> {
    if !(verdicts.release_verified && verdicts.roles_satisfied) {
        return Err(AttestationVerificationError::NotPassed);
    }

    let required = [
        (inputs.provenance, PROVENANCE_PREDICATE),
        (inputs.sbom, CYCLONEDX_PREDICATE),
        (inputs.test_result, TEST_RESULT_PREDICATE),
    ];
    for (document, predicate_type) in required {
        let statement = parse_statement(document.payload)?;
        if statement.predicate_type != predicate_type {
            return Err(AttestationVerificationError::PredicateInvalid);
        }
        check_artifact_subjects(&statement, &expected.artifacts)?;
        for artifact in &expected.artifacts {
            verify_statement_with_source(
                verifier,
                document.payload,
                document.bundle_json,
                signer_policy,
                Some(source_policy),
                ExpectedSubject {
                    kind: SubjectKind::Sha256,
                    value: &artifact.sha256,
                },
            )?;
        }
        // The summary is not asked: it can state `PASSED` over any result.
        if predicate_type == TEST_RESULT_PREDICATE {
            check_test_result(|name| statement.predicate.get(name))
                .map_err(AttestationVerificationError::TestsNotPassed)?;
        }
    }

    let summary_statement: VerificationSummaryStatement =
        serde_json::from_slice(summary.payload)
            .map_err(|_| AttestationVerificationError::PredicateInvalid)?;
    if summary_statement.type_ != crate::attestation_signing::STATEMENT_V1_TYPE
        || summary_statement.predicate_type != VERIFICATION_SUMMARY_PREDICATE
    {
        return Err(AttestationVerificationError::PredicateInvalid);
    }
    check_summary_subjects(&summary_statement.subject, expected)?;
    verify_statement_with_source(
        verifier,
        summary.payload,
        summary.bundle_json,
        signer_policy,
        Some(source_policy),
        ExpectedSubject {
            kind: SubjectKind::Commit,
            value: &expected.commit,
        },
    )?;
    validate_summary(&summary_statement.predicate, expected)?;
    Ok(VerificationStatus::Verified)
}

fn parse_statement(payload: &[u8]) -> Result<StatementV1, AttestationVerificationError> {
    let statement: StatementV1 = serde_json::from_slice(payload)
        .map_err(|_| AttestationVerificationError::PredicateInvalid)?;
    if statement.type_ != crate::attestation_signing::STATEMENT_V1_TYPE {
        return Err(AttestationVerificationError::PredicateInvalid);
    }
    Ok(statement)
}

/// Return the SHA-256 digest of an in-toto statement's RFC 8785 canonical bytes.
///
/// `digest_canonical_bytes` is the caller's approved SHA-256 provider. It
/// receives only the canonical statement bytes and must return a lowercase
/// hexadecimal digest.
///
/// # Errors
///
/// Returns [`AttestationVerificationError::PredicateInvalid`] when the input
/// is not a valid in-toto Statement v1 or cannot be canonically serialized.
pub fn canonical_digest(
    payload: &[u8],
    digest_canonical_bytes: impl FnOnce(&[u8]) -> Result<String, ()>,
) -> Result<String, AttestationVerificationError> {
    let statement = parse_statement(payload)?;
    let canonical = statement
        .canonical_bytes()
        .map_err(|_| AttestationVerificationError::PredicateInvalid)?;
    let digest = digest_canonical_bytes(&canonical)
        .map_err(|()| AttestationVerificationError::DigestUnavailable)?;
    if digest.len() != 64
        || !digest
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err(AttestationVerificationError::DigestUnavailable);
    }
    Ok(digest)
}

fn check_artifact_subjects(
    statement: &StatementV1,
    expected: &[ArtifactSubject],
) -> Result<(), AttestationVerificationError> {
    let actual: BTreeSet<(&str, &str)> = statement
        .subject
        .iter()
        .filter_map(|subject| {
            subject
                .digest
                .get("sha256")
                .map(|digest| (subject.name.as_str(), digest.as_str()))
        })
        .collect();
    let expected: BTreeSet<(&str, &str)> = expected
        .iter()
        .map(|subject| (subject.name.as_str(), subject.sha256.as_str()))
        .collect();
    if actual != expected || statement.subject.len() != expected.len() {
        return Err(AttestationVerificationError::WrongSubject);
    }
    Ok(())
}

fn check_summary_subjects(
    actual: &[SummarySubject],
    expected: &ExpectedRelease,
) -> Result<(), AttestationVerificationError> {
    let wanted: BTreeSet<(String, BTreeMap<String, String>)> = expected
        .artifacts
        .iter()
        .map(|artifact| {
            (
                artifact.name.clone(),
                [("sha256".to_owned(), artifact.sha256.clone())].into(),
            )
        })
        .collect();
    let commit_subjects: Vec<&SummarySubject> = actual
        .iter()
        .filter(|subject| {
            subject.digest.len() == 1 && subject.digest.get("gitCommit") == Some(&expected.commit)
        })
        .collect();
    if commit_subjects.len() != 1 {
        return Err(AttestationVerificationError::WrongSubject);
    }
    let artifact_subjects: Vec<&SummarySubject> = actual
        .iter()
        .filter(|subject| subject.digest.contains_key("sha256"))
        .collect();
    let observed: BTreeSet<(String, BTreeMap<String, String>)> = artifact_subjects
        .iter()
        .map(|subject| (subject.name.clone(), subject.digest.clone()))
        .collect();
    if artifact_subjects.len() != expected.artifacts.len()
        || observed != wanted
        || actual.len() != artifact_subjects.len() + 1
    {
        return Err(AttestationVerificationError::WrongSubject);
    }
    Ok(())
}

fn validate_summary(
    predicate: &VerificationSummaryPredicate,
    expected: &ExpectedRelease,
) -> Result<(), AttestationVerificationError> {
    let expected_resource = resource_uri(&expected.repository, &expected.tag);
    if predicate.approval_source.is_none() {
        return Err(AttestationVerificationError::SummaryWithoutApprovalSource);
    }
    if predicate.verifier.id != expected.verifier_id
        || predicate.time_verified.is_empty()
        || predicate.resource_uri != expected_resource
        || predicate.policy.uri != expected.policy_uri
        || predicate.verification_result != "PASSED"
        || !predicate.verified_levels.is_empty()
        || predicate.approval_source != Some(expected.approval_source)
    {
        return Err(AttestationVerificationError::SummaryInvalid);
    }
    let mut wanted: Vec<InputAttestation> = [
        (PROVENANCE_PREDICATE, &expected.input_digests[0]),
        (CYCLONEDX_PREDICATE, &expected.input_digests[1]),
        (TEST_RESULT_PREDICATE, &expected.input_digests[2]),
    ]
    .into_iter()
    .map(|(name, digest)| InputAttestation {
        uri: name.to_owned(),
        digest: InputDigest {
            sha256: digest.clone(),
        },
    })
    .collect();
    let mut observed = predicate.input_attestations.iter().collect::<Vec<_>>();
    wanted.sort();
    observed.sort();
    if observed.len() != wanted.len()
        || observed
            .iter()
            .zip(wanted.iter())
            .any(|(actual, expected)| **actual != *expected)
    {
        return Err(AttestationVerificationError::SummaryInvalid);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ix_trace_rs::trace;
    use serde_json::json;

    fn expected() -> ExpectedRelease {
        ExpectedRelease {
            repository: "fictional/release".to_owned(),
            tag: "v1.2.3".to_owned(),
            commit: "0123456789012345678901234567890123456789".to_owned(),
            policy_uri: "fictional-policy".to_owned(),
            verifier_id: "fictional-workflow".to_owned(),
            artifacts: vec![ArtifactSubject {
                name: "release.tar.gz".to_owned(),
                sha256: "a".repeat(64),
            }],
            input_digests: ["b".repeat(64), "c".repeat(64), "d".repeat(64)],
            approval_source: ApprovalSource::PerPrStatements,
        }
    }

    fn summary_json(input_digests: &[String; 3]) -> serde_json::Value {
        json!({
            "_type": crate::attestation_signing::STATEMENT_V1_TYPE,
            "subject": [
                {"name":"release.tar.gz", "digest":{"sha256":"a".repeat(64)}},
                {
                    "name":"release-tag",
                    "digest":{"gitCommit":"0123456789012345678901234567890123456789"}
                }
            ],
            "predicateType": VERIFICATION_SUMMARY_PREDICATE,
            "predicate": {
                "verifier": {"id":"fictional-workflow"},
                "timeVerified":"2026-11-13T10:00:00Z",
                "resourceUri":"https://github.com/fictional/release/tree/v1.2.3",
                "policy":{"uri":"fictional-policy"},
                "inputAttestations":[
                    {"uri":PROVENANCE_PREDICATE, "digest":{"sha256":input_digests[0]}},
                    {"uri":CYCLONEDX_PREDICATE, "digest":{"sha256":input_digests[1]}},
                    {"uri":TEST_RESULT_PREDICATE, "digest":{"sha256":input_digests[2]}}
                ],
                "verificationResult":"PASSED",
                "verifiedLevels":[],
                "approvalSource":"per_pr_statements"
            }
        })
    }

    #[test]
    #[trace("FR-068-AC-2")]
    fn tc_673_passed_requires_all_three_conditions() {
        for release_verified in [false, true] {
            for roles_satisfied in [false, true] {
                for inputs_verified in [false, true] {
                    let all = release_verified && roles_satisfied && inputs_verified;
                    assert_eq!(
                        result_for(VerificationConditions {
                            release_verified,
                            roles_satisfied,
                            inputs_verified,
                        }) == VerificationResult::Passed,
                        all
                    );
                }
            }
        }
    }

    #[test]
    #[trace("FR-068-AC-4")]
    fn tc_674_summary_binds_three_input_statements_by_canonical_digest() {
        let input_payloads = [
            r#"{"predicateType":"https://slsa.dev/provenance/v1","subject":[],"predicate":{"build":1},"_type":"https://in-toto.io/Statement/v1"}"#
            .as_bytes(),
            r#"{ "_type":"https://in-toto.io/Statement/v1", "subject":[], "predicateType":"https://cyclonedx.org/bom", "predicate":{"serial":"bom-1"} }"#
            .as_bytes(),
            r#"{"predicate":{"passedTests":3,"result":"PASSED"},"predicateType":"https://in-toto.io/attestation/test-result/v0.1","subject":[],"_type":"https://in-toto.io/Statement/v1"}"#
            .as_bytes(),
        ];
        let input_digests = input_payloads.map(|payload| {
            canonical_digest(payload, |bytes| Ok(sha256_canonical_bytes_for_test(bytes)))
                .expect("input statement canonical digest")
        });
        let expected = ExpectedRelease {
            input_digests: input_digests.clone(),
            ..expected()
        };
        let statement: VerificationSummaryStatement =
            serde_json::from_value(summary_json(&input_digests)).expect("closed summary fixture");
        assert_eq!(validate_summary(&statement.predicate, &expected), Ok(()));

        let changed_payload = r#"{"predicate":{"build":2},"predicateType":"https://slsa.dev/provenance/v1","subject":[],"_type":"https://in-toto.io/Statement/v1"}"#
        .as_bytes();
        let changed_digest = canonical_digest(changed_payload, |bytes| {
            Ok(sha256_canonical_bytes_for_test(bytes))
        })
        .expect("changed statement canonical digest");
        assert_ne!(changed_digest, input_digests[0]);
        let changed_expected = ExpectedRelease {
            input_digests: [
                changed_digest,
                input_digests[1].clone(),
                input_digests[2].clone(),
            ],
            ..expected
        };
        let statement: VerificationSummaryStatement = serde_json::from_value(summary_json(&[
            input_digests[0].clone(),
            input_digests[1].clone(),
            input_digests[2].clone(),
        ]))
        .expect("schema remains valid");
        assert_eq!(
            validate_summary(&statement.predicate, &changed_expected),
            Err(AttestationVerificationError::SummaryInvalid)
        );
    }

    #[test]
    fn hosted_summary_accepts_authentic_raw_payload_json_ordering() {
        let subjects = r#"[{"name":"release.tar.gz","digest":{"sha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}}]"#;
        let payloads = [
            format!(
                r#"{{"predicate":{{"build":1}},"predicateType":"{PROVENANCE_PREDICATE}","subject":{subjects},"_type":"{}"}}"#,
                crate::attestation_signing::STATEMENT_V1_TYPE
            ),
            format!(
                r#"{{"predicate":{{"bomFormat":"CycloneDX"}},"predicateType":"{CYCLONEDX_PREDICATE}","subject":{subjects},"_type":"{}"}}"#,
                crate::attestation_signing::STATEMENT_V1_TYPE
            ),
            format!(
                r#"{{"predicate":{{"result":"PASSED"}},"predicateType":"{TEST_RESULT_PREDICATE}","subject":{subjects},"_type":"{}"}}"#,
                crate::attestation_signing::STATEMENT_V1_TYPE
            ),
        ];
        let result = build_verification_summary_with(
            &SummaryFacts {
                repository: "fictional/project".to_owned(),
                tag: "v1.0.0".to_owned(),
                commit: "b".repeat(40),
                policy_uri: "fictional-policy".to_owned(),
                verifier_id: "fictional".to_owned(),
                resource_uri: None,
                time_verified: "2026-12-21T00:00:00Z".to_owned(),
                verdicts: ReleaseVerdicts {
                    release_verified: true,
                    roles_satisfied: true,
                    approval_source: ApprovalSource::SignedTag,
                },
            },
            ReleaseInputs {
                provenance: SignedStatement {
                    payload: payloads[0].as_bytes(),
                    bundle_json: "raw",
                },
                sbom: SignedStatement {
                    payload: payloads[1].as_bytes(),
                    bundle_json: "raw",
                },
                test_result: SignedStatement {
                    payload: payloads[2].as_bytes(),
                    bundle_json: "raw",
                },
            },
            |bytes| Ok(sha256_canonical_bytes_for_test(bytes)),
            |document, expected_predicate| {
                let statement: StatementV1 = serde_json::from_slice(document.payload)
                    .map_err(|_| AttestationVerificationError::PredicateInvalid)?;
                if statement.predicate_type != expected_predicate {
                    return Err(AttestationVerificationError::PredicateInvalid);
                }
                Ok(statement)
            },
        );
        assert!(
            result.is_ok(),
            "raw payload ordering is covered by the signature and canonicalized only for its digest"
        );
    }

    #[test]
    #[trace("FR-068-AC-5", "FR-068-AC-6")]
    fn tc_675_summary_binds_tag_commit_and_closed_empty_levels() {
        let expected = expected();
        let statement: VerificationSummaryStatement =
            serde_json::from_value(summary_json(&expected.input_digests))
                .expect("closed summary fixture");
        check_summary_subjects(&statement.subject, &expected).expect("release commit subject");
        assert_eq!(
            statement.predicate.verified_levels,
            [] as [serde_json::Value; 0]
        );

        let mut changed_commit = summary_json(&expected.input_digests);
        changed_commit["subject"][1]["digest"]["gitCommit"] = json!("other-commit");
        let statement: VerificationSummaryStatement =
            serde_json::from_value(changed_commit).expect("schema remains valid");
        assert_eq!(
            check_summary_subjects(&statement.subject, &expected),
            Err(AttestationVerificationError::WrongSubject)
        );

        let mut changed_resource = summary_json(&expected.input_digests);
        changed_resource["predicate"]["resourceUri"] =
            json!("https://github.com/fictional/release/tree/v9.9.9");
        let statement: VerificationSummaryStatement =
            serde_json::from_value(changed_resource).expect("schema remains valid");
        assert_eq!(
            validate_summary(&statement.predicate, &expected),
            Err(AttestationVerificationError::SummaryInvalid)
        );

        let mut extra = summary_json(&expected.input_digests);
        extra["predicate"]["unexpected"] = json!(true);
        assert!(serde_json::from_value::<VerificationSummaryStatement>(extra).is_err());
    }

    #[test]
    #[trace("FR-068-AC-11")]
    fn a_summary_that_states_failed_is_refused() {
        let expected = ExpectedRelease {
            approval_source: ApprovalSource::SignedTag,
            ..expected()
        };
        for (stated, verdict) in [
            ("PASSED", Ok(())),
            ("FAILED", Err(AttestationVerificationError::SummaryInvalid)),
        ] {
            let mut value = summary_json(&expected.input_digests);
            value["predicate"]["approvalSource"] = json!("signed_tag");
            value["predicate"]["verificationResult"] = json!(stated);
            let statement: VerificationSummaryStatement =
                serde_json::from_value(value).expect("schema remains valid");
            assert_eq!(
                validate_summary(&statement.predicate, &expected),
                verdict,
                "{stated}"
            );
        }
    }

    #[test]
    #[trace("FR-068-AC-7", "FR-068-AC-10")]
    fn the_summary_records_the_approval_source_and_the_verifier_expects_one() {
        let expected = expected();
        let baseline = ReleaseVerdicts {
            release_verified: true,
            roles_satisfied: true,
            approval_source: ApprovalSource::SignedTag,
        };
        let summary = summarize(baseline, "PASSED", &"a".repeat(64), "signed")
            .expect("a not_retained release builds a summary");
        assert_eq!(summary.predicate["verificationResult"], "PASSED");
        assert_eq!(summary.predicate["approvalSource"], "signed_tag");

        let mut value = summary_json(&expected.input_digests);
        value["predicate"]["approvalSource"] = json!("signed_tag");
        let statement: VerificationSummaryStatement =
            serde_json::from_value(value).expect("schema remains valid");
        assert_eq!(
            validate_summary(&statement.predicate, &expected),
            Err(AttestationVerificationError::SummaryInvalid)
        );
        let tier = ExpectedRelease {
            approval_source: ApprovalSource::SignedTag,
            ..expected
        };
        assert_eq!(validate_summary(&statement.predicate, &tier), Ok(()));

        let mut missing = summary_json(&tier.input_digests);
        missing["predicate"]
            .as_object_mut()
            .expect("predicate")
            .remove("approvalSource");
        let statement: VerificationSummaryStatement =
            serde_json::from_value(missing).expect("receipt summaries carry no source");
        assert_eq!(
            validate_summary(&statement.predicate, &tier),
            Err(AttestationVerificationError::SummaryWithoutApprovalSource)
        );
    }

    #[test]
    #[trace("FR-066-AC-2")]
    fn tc_531_summary_with_a_fifth_input_predicate_is_rejected() {
        let expected = expected();
        let mut value = summary_json(&expected.input_digests);
        value["predicate"]["inputAttestations"]
            .as_array_mut()
            .expect("summary input attestations")
            .push(json!({
                "uri": VERIFICATION_SUMMARY_PREDICATE,
                "digest": {"sha256": "e".repeat(64)}
            }));
        let statement: VerificationSummaryStatement =
            serde_json::from_value(value).expect("closed summary schema remains valid");

        assert_eq!(
            validate_summary(&statement.predicate, &expected),
            Err(AttestationVerificationError::SummaryInvalid)
        );
    }

    #[test]
    #[trace("FR-066-AC-5")]
    fn tc_534_changed_artifact_bytes_change_the_expected_subject_digest() {
        let original = expected();
        let statement: StatementV1 = serde_json::from_value(json!({
            "_type": crate::attestation_signing::STATEMENT_V1_TYPE,
            "subject": [{
                "name": "release.tar.gz",
                "digest": {"sha256": "a".repeat(64)}
            }],
            "predicateType": PROVENANCE_PREDICATE,
            "predicate": {}
        }))
        .expect("provenance statement fixture");

        assert_eq!(
            check_artifact_subjects(&statement, &original.artifacts),
            Ok(())
        );

        let changed = ExpectedRelease {
            artifacts: vec![ArtifactSubject {
                name: "release.tar.gz".to_owned(),
                sha256: "f".repeat(64),
            }],
            ..original
        };
        assert_eq!(
            check_artifact_subjects(&statement, &changed.artifacts),
            Err(AttestationVerificationError::WrongSubject)
        );
    }

    fn sha256_canonical_bytes_for_test(canonical: &[u8]) -> String {
        sigstore_verify::crypto::sha256(canonical).to_hex()
    }

    struct AcceptingVerifier;

    impl BundleVerifier for AcceptingVerifier {
        fn verify(
            &self,
            _: &[u8],
            bundle: &str,
            _: &WorkflowIdentityPolicy,
        ) -> Result<(), VerificationFailure> {
            if bundle == "signed" {
                Ok(())
            } else {
                Err(VerificationFailure::InvalidSignature)
            }
        }
    }

    /// Build a summary over three inputs; `change` edits one case.
    fn summarize(
        verdicts: ReleaseVerdicts,
        test_result: &str,
        sbom_digest: &str,
        sbom_bundle: &str,
    ) -> Result<StatementV1, AttestationVerificationError> {
        let statement = |predicate_type: &str, digest: &str| {
            json!({
                "_type": crate::attestation_signing::STATEMENT_V1_TYPE,
                "subject": [{"name": "release.tar.gz", "digest": {"sha256": digest}}],
                "predicateType": predicate_type,
                "predicate": {"result": test_result}
            })
            .to_string()
        };
        let digest = "a".repeat(64);
        let provenance = statement(PROVENANCE_PREDICATE, &digest);
        let sbom = statement(CYCLONEDX_PREDICATE, sbom_digest);
        let tests = statement(TEST_RESULT_PREDICATE, &digest);
        build_verification_summary(
            &AcceptingVerifier,
            &WorkflowIdentityPolicy {
                repository: "fictional/ea".to_owned(),
                workflow_path: ".github/workflows/attest.yml".to_owned(),
                references: ["refs/tags/v1".to_owned()].into(),
                reference_prefixes: std::collections::BTreeSet::new(),
                issuer: "fictional".to_owned(),
                transparency: crate::attestation_signing::TransparencyRequirement::PublicLog,
            },
            &SummaryFacts {
                repository: "fictional/release".to_owned(),
                tag: "v1.2.3".to_owned(),
                commit: expected().commit,
                policy_uri: "fictional-policy".to_owned(),
                verifier_id: "fictional-workflow".to_owned(),
                resource_uri: None,
                time_verified: "2026-11-13T10:00:00Z".to_owned(),
                verdicts,
            },
            ReleaseInputs {
                provenance: SignedStatement {
                    payload: provenance.as_bytes(),
                    bundle_json: "signed",
                },
                sbom: SignedStatement {
                    payload: sbom.as_bytes(),
                    bundle_json: sbom_bundle,
                },
                test_result: SignedStatement {
                    payload: tests.as_bytes(),
                    bundle_json: "signed",
                },
            },
            |bytes| Ok(sha256_canonical_bytes_for_test(bytes)),
        )
    }

    #[test]
    #[trace("FR-068-AC-2", "FR-068-AC-6")]
    fn summary_passes_only_when_verdicts_and_the_test_result_pass() {
        let digest = "a".repeat(64);
        for release_verified in [false, true] {
            for roles_satisfied in [false, true] {
                for test_result in ["PASSED", "WARNED", "FAILED"] {
                    let summary = summarize(
                        ReleaseVerdicts {
                            release_verified,
                            roles_satisfied,
                            approval_source: ApprovalSource::PerPrStatements,
                        },
                        test_result,
                        &digest,
                        "signed",
                    )
                    .expect("verified inputs build a summary");
                    let passed = release_verified && roles_satisfied && test_result == "PASSED";
                    assert_eq!(
                        summary.predicate["verificationResult"],
                        if passed { "PASSED" } else { "FAILED" }
                    );
                    assert_eq!(summary.predicate["verifiedLevels"], json!([]));
                    assert_eq!(summary.predicate["approvalSource"], "per_pr_statements");
                }
            }
        }
    }

    #[test]
    #[trace("FR-068-AC-8")]
    fn only_a_passed_result_without_failed_or_warned_tests_is_clean() {
        let check = |predicate: serde_json::Value| check_test_result(|name| predicate.get(name));
        for clean in [
            json!({"result": "PASSED"}),
            json!({"result": "PASSED", "failedTests": [], "warnedTests": []}),
            json!({"result": "PASSED", "passedTests": ["one"], "configuration": {}}),
        ] {
            assert_eq!(check(clean), Ok(()));
        }
        for refused in [
            json!({}),
            json!({"result": null}),
            json!({"result": ["PASSED"]}),
            json!({"result": "PASSED "}),
            json!({"result": "FAILED"}),
            json!({"result": "FAILED", "failedTests": ["one"]}),
            json!({"result": "PASSED", "failedTests": ["one"]}),
            json!({"result": "PASSED", "failedTests": [null]}),
            json!({"result": "PASSED", "failedTests": {}}),
            json!({"result": "PASSED", "warnedTests": ["one"]}),
            json!({"result": "PASSED", "warnedTests": "one"}),
            json!({"result": "WARNED"}),
        ] {
            assert!(check(refused.clone()).is_err(), "{refused}");
        }
    }

    #[test]
    #[trace("FR-068-AC-8")]
    fn a_test_refusal_is_bounded_and_its_text_has_no_control_character() {
        let names: Vec<String> = (0..25).map(|index| format!("test-{index}")).collect();
        let predicate = json!({"result": "FAILED", "failedTests": names});
        let refusal = check_test_result(|name| predicate.get(name)).unwrap_err();
        let lines = refusal.lines();
        assert_eq!(lines[0], ("test result", "FAILED".to_owned()));
        assert_eq!(lines[1], ("failed test", "test-0".to_owned()));
        assert_eq!(lines[20], ("failed test", "test-19".to_owned()));
        assert_eq!(lines[21], ("failed test", "5 more not shown".to_owned()));
        assert_eq!(lines.len(), 22);

        let predicate = json!({
            "result": "r".repeat(500),
            "failedTests": ["\u{e9}".repeat(500), "a\nb\u{1b}[2K\u{202e}c"]
        });
        let refusal = check_test_result(|name| predicate.get(name)).unwrap_err();
        assert_eq!(refusal.lines()[0].1, format!("{}...", "r".repeat(200)));
        assert_eq!(refusal.lines()[1].1, format!("{}...", "\u{e9}".repeat(200)));
        let text = refusal.to_string();
        assert!(text.contains(r"a\nb\u{1b}[2K\u{202e}c"), "{text}");
        assert!(!text.contains(['\n', '\u{1b}', '\u{202e}']));
    }

    #[test]
    #[trace("FR-066-AC-5", "FR-068-AC-4")]
    fn no_summary_is_built_over_other_subjects_or_an_unverified_input() {
        let verdicts = ReleaseVerdicts {
            release_verified: true,
            roles_satisfied: true,
            approval_source: ApprovalSource::PerPrStatements,
        };
        assert_eq!(
            summarize(verdicts, "PASSED", &"f".repeat(64), "signed"),
            Err(AttestationVerificationError::WrongSubject)
        );
        assert_eq!(
            summarize(verdicts, "PASSED", &"a".repeat(64), "forged"),
            Err(AttestationVerificationError::Signature(
                VerificationFailure::InvalidSignature
            ))
        );
    }
}
